use std::io::Cursor;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{after, bounded, never, select, Receiver, Sender, TryRecvError};
use rodio::{Decoder, OutputStream, OutputStreamBuilder, Sink};
use tj_core::{ClipId, EarconKind, Priority, VoicePackId, VoiceRequest};

use crate::earcon_synth::earcon_lead_in_ms;
use crate::pack_loader::{
    load_earcons, CachedVariant, LoadedEarcons, LoadedVoicePack, PcmClip, VoicePackLoader,
};
use crate::queue::{should_preempt, PreemptAction, PriorityAudioQueue, VariantSelector};
use crate::types::{
    perceptual_gain, AudioCommand, AudioConfig, AudioDeviceState, AudioStatus, VoiceOutput,
};
use crate::wasapi_watch::{DeviceEvent, WasapiWatcher};

const VOICE_CHANNEL_CAP: usize = 32;
const CMD_CHANNEL_CAP: usize = 64;
const DEVICE_EVENT_CAP: usize = 8;
const PACK_LOAD_CAP: usize = 4;
const DEVICE_DEBOUNCE: Duration = Duration::from_millis(250);
const SPEAKING_POLL_INTERVAL: Duration = Duration::from_millis(15);
const LAZY_RECONNECT_COOLDOWN: Duration = Duration::from_secs(5);
const EARCON_GAIN_RATIO: f32 = 0.42;

type PackLoadResult = (u64, Result<Arc<LoadedVoicePack>, String>);

fn sanitize_volume(volume: f32) -> f32 {
    if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        0.85
    }
}

/// Live dual-`Sink` `rodio` 0.21 voice engine running on a dedicated `T3 Audio` thread.
pub struct RodioVoiceOutput {
    voice_tx: Sender<VoiceRequest>,
    cmd_tx: Sender<AudioCommand>,
    shutdown_tx: Mutex<Option<Sender<()>>>,
    status: Arc<Mutex<AudioStatus>>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl RodioVoiceOutput {
    /// Spawn the dedicated audio worker thread and initialize the initial voicepack + WASAPI watcher.
    pub fn spawn(config: AudioConfig) -> Self {
        let (voice_tx, voice_rx) = bounded(VOICE_CHANNEL_CAP);
        let (cmd_tx, cmd_rx) = bounded(CMD_CHANNEL_CAP);
        let (shutdown_tx, shutdown_rx) = bounded::<()>(1);
        let status = Arc::new(Mutex::new(AudioStatus {
            active_pack: config.initial_pack,
            pack_loading: true,
            device_state: AudioDeviceState::Reconnecting,
            muted: config.muted,
            volume: sanitize_volume(config.volume),
            earcon_enabled: config.earcon_enabled,
            ..AudioStatus::default()
        }));

        let status_bg = Arc::clone(&status);
        let worker = thread::Builder::new()
            .name("tj-audio".to_string())
            .spawn(move || {
                let mut engine =
                    AudioEngine::new(config, status_bg, voice_rx, cmd_rx, shutdown_rx);
                engine.run();
            })
            .expect("failed to spawn tj-audio worker thread");

        Self {
            voice_tx,
            cmd_tx,
            shutdown_tx: Mutex::new(Some(shutdown_tx)),
            status,
            worker: Mutex::new(Some(worker)),
        }
    }
}

impl VoiceOutput for RodioVoiceOutput {
    fn enqueue(&self, req: VoiceRequest) {
        if let Err(err) = self.voice_tx.try_send(req) {
            tracing::warn!(%err, "audio voice request channel full; dropping request");
        }
    }

    fn send_command(&self, cmd: AudioCommand) {
        if let Err(err) = self.cmd_tx.try_send(cmd) {
            tracing::warn!(%err, "audio command channel full; dropping command");
        }
    }

    fn status(&self) -> AudioStatus {
        self.status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn shutdown(&self) {
        if let Some(tx) = self
            .shutdown_tx
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            let _ = tx.try_send(());
            drop(tx);
        }
        let _ = self.cmd_tx.try_send(AudioCommand::Shutdown);
        if let Some(handle) = self
            .worker
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            let _ = handle.join();
        }
    }
}

impl Drop for RodioVoiceOutput {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct AudioBackend {
    // Held alive for the lifetime of the sinks; dropped before creating a replacement stream.
    _stream: OutputStream,
    earcon_sink: Sink,
    voice_sink: Sink,
}

enum PreparedVoice {
    Pcm(PcmClip),
    Ogg(Decoder<Cursor<Arc<[u8]>>>),
}

fn prepare_voice(variant: &CachedVariant) -> Option<PreparedVoice> {
    match variant {
        CachedVariant::Pcm(pcm) => Some(PreparedVoice::Pcm(pcm.clone())),
        CachedVariant::CompressedOgg(bytes) => match Decoder::new(Cursor::new(Arc::clone(bytes))) {
            Ok(decoder) => Some(PreparedVoice::Ogg(decoder)),
            Err(err) => {
                tracing::warn!(%err, "failed to decode compressed voice clip");
                None
            }
        },
    }
}

/// Pure per-tick decision for the playback state machine (see [`classify_tick`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TickPhase {
    Stay,
    StartVoice { priority: Priority, clip_id: ClipId },
    FinishVoice,
}

/// Decides what [`AudioEngine::on_tick`] should do for the current playback state, isolated from
/// `rodio` sinks so the transition rules can be unit-tested without an audio device.
fn classify_tick(
    state: &PlaybackState,
    now: Instant,
    backend_present: bool,
    voice_sink_empty: bool,
) -> TickPhase {
    match state {
        PlaybackState::Idle => TickPhase::Stay,
        PlaybackState::EarconLeadIn {
            priority,
            clip_id,
            deadline,
            ..
        } => {
            if now >= *deadline {
                TickPhase::StartVoice {
                    priority: *priority,
                    clip_id: *clip_id,
                }
            } else {
                TickPhase::Stay
            }
        }
        // No post-voice tail cue: as soon as the voice sink drains (or the backend vanished)
        // playback is done and the queue may dispatch the next line.
        PlaybackState::Speaking { .. } => {
            if !backend_present || voice_sink_empty {
                TickPhase::FinishVoice
            } else {
                TickPhase::Stay
            }
        }
    }
}

enum PlaybackState {
    Idle,
    /// Pre-announcement tiered aviation cue is ringing; voice starts at `deadline`.
    EarconLeadIn {
        priority: Priority,
        clip_id: ClipId,
        pending_voice: PreparedVoice,
        deadline: Instant,
    },
    Speaking {
        priority: Priority,
        clip_id: ClipId,
    },
}

struct AudioEngine {
    loader: VoicePackLoader,
    earcons: LoadedEarcons,
    active_pack: Option<Arc<LoadedVoicePack>>,
    // Declared above `backend` so panic unwind stops the COM watcher before dropping OutputStream.
    watcher: Option<WasapiWatcher>,
    backend: Option<AudioBackend>,
    queue: PriorityAudioQueue,
    variants: VariantSelector,
    playback: PlaybackState,
    volume: f32,
    muted: bool,
    earcon_enabled: bool,
    pack_loading: bool,
    pack_error: Option<String>,
    pack_load_gen: u64,
    preempted_total: u64,
    pending_rebuild_at: Option<Instant>,
    last_reconnect_attempt: Option<Instant>,
    status: Arc<Mutex<AudioStatus>>,
    voice_rx: Receiver<VoiceRequest>,
    cmd_rx: Receiver<AudioCommand>,
    shutdown_rx: Receiver<()>,
    device_rx: Receiver<DeviceEvent>,
    pack_tx: Sender<PackLoadResult>,
    pack_rx: Receiver<PackLoadResult>,
    running: bool,
}

impl AudioEngine {
    fn new(
        config: AudioConfig,
        status: Arc<Mutex<AudioStatus>>,
        voice_rx: Receiver<VoiceRequest>,
        cmd_rx: Receiver<AudioCommand>,
        shutdown_rx: Receiver<()>,
    ) -> Self {
        let loader = VoicePackLoader::new(&config.assets_root);
        let earcons = load_earcons(&config.assets_root);
        let (device_tx, device_rx) = bounded(DEVICE_EVENT_CAP);
        let (pack_tx, pack_rx) = bounded(PACK_LOAD_CAP);
        let watcher = WasapiWatcher::start(device_tx);
        let device_rx = if watcher.is_some() {
            device_rx
        } else {
            never()
        };

        let mut engine = Self {
            loader,
            earcons,
            active_pack: None,
            watcher,
            backend: None,
            queue: PriorityAudioQueue::new(),
            variants: VariantSelector::new(),
            playback: PlaybackState::Idle,
            volume: sanitize_volume(config.volume),
            muted: config.muted,
            earcon_enabled: config.earcon_enabled,
            pack_loading: true,
            pack_error: None,
            pack_load_gen: 1,
            preempted_total: 0,
            pending_rebuild_at: None,
            last_reconnect_attempt: None,
            status,
            voice_rx,
            cmd_rx,
            shutdown_rx,
            device_rx,
            pack_tx: pack_tx.clone(),
            pack_rx,
            running: true,
        };

        engine.rebuild_output_backend();
        engine
            .loader
            .spawn_pack_load(config.initial_pack, engine.pack_load_gen, pack_tx);
        engine.publish_status();
        engine
    }

    fn run(&mut self) {
        while self.running {
            if matches!(
                self.shutdown_rx.try_recv(),
                Ok(()) | Err(TryRecvError::Disconnected)
            ) {
                self.running = false;
                break;
            }

            let timeout_rx = self
                .next_wait_timeout()
                .map_or_else(never::<Instant>, after);

            select! {
                recv(self.shutdown_rx) -> _ => {
                    self.running = false;
                }
                recv(self.cmd_rx) -> msg => {
                    if let Ok(cmd) = msg {
                        self.handle_command(cmd);
                    } else {
                        self.running = false;
                    }
                }
                recv(self.voice_rx) -> msg => {
                    match msg {
                        Ok(req) => self.handle_voice_request(req),
                        Err(_) => self.voice_rx = never(),
                    }
                }
                recv(self.device_rx) -> msg => {
                    match msg {
                        Ok(_) => self.schedule_device_rebuild(),
                        Err(_) => self.device_rx = never(),
                    }
                }
                recv(self.pack_rx) -> msg => {
                    match msg {
                        Ok((load_gen, res)) => self.handle_pack_loaded(load_gen, res),
                        Err(_) => self.pack_rx = never(),
                    }
                }
                recv(timeout_rx) -> _ => {}
            }

            if !self.running {
                break;
            }
            self.on_tick(Instant::now());
        }

        // Deterministic teardown: unregister COM notification client before dropping WASAPI stream.
        if let Some(mut watcher) = self.watcher.take() {
            watcher.stop();
        }
        self.clear_sinks();
        self.backend = None;
    }

    fn next_wait_timeout(&self) -> Option<Duration> {
        let now = Instant::now();
        let mut best: Option<Duration> = None;
        let mut consider = |d: Duration| {
            best = Some(match best {
                Some(cur) => cur.min(d),
                None => d,
            });
        };

        if let Some(rebuild_at) = self.pending_rebuild_at {
            consider(rebuild_at.saturating_duration_since(now));
        }

        match &self.playback {
            PlaybackState::Idle => {}
            PlaybackState::EarconLeadIn { deadline, .. } => {
                consider(deadline.saturating_duration_since(now));
            }
            PlaybackState::Speaking { .. } => {
                consider(SPEAKING_POLL_INTERVAL);
            }
        }

        best
    }

    fn on_tick(&mut self, now: Instant) {
        if let Some(rebuild_at) = self.pending_rebuild_at {
            if now >= rebuild_at {
                self.pending_rebuild_at = None;
                self.rebuild_output_backend();
            }
        }

        let voice_sink_empty = self
            .backend
            .as_ref()
            .is_none_or(|b| b.voice_sink.empty());
        match classify_tick(&self.playback, now, self.backend.is_some(), voice_sink_empty) {
            TickPhase::Stay => {}
            TickPhase::StartVoice { priority, clip_id } => {
                if let PlaybackState::EarconLeadIn { pending_voice, .. } =
                    std::mem::replace(&mut self.playback, PlaybackState::Idle)
                {
                    if self.play_prepared_voice(pending_voice) {
                        tracing::info!(clip = clip_id.as_str(), priority = ?priority, "voice playback started");
                        self.playback = PlaybackState::Speaking { priority, clip_id };
                    }
                }
            }
            TickPhase::FinishVoice => {
                self.playback = PlaybackState::Idle;
            }
        }

        if matches!(self.playback, PlaybackState::Idle) && !self.muted {
            if let Some(next_req) = self.queue.pop_next_valid(now) {
                self.dispatch_play_now(next_req, now);
            }
        }

        self.publish_status();
    }

    fn schedule_device_rebuild(&mut self) {
        self.pending_rebuild_at = Some(Instant::now() + DEVICE_DEBOUNCE);
        tracing::debug!("WASAPI device change scheduled with 250ms debounce");
    }

    fn rebuild_output_backend(&mut self) {
        // Drop old sinks/stream completely before opening the new default endpoint.
        self.backend = None;
        self.playback = PlaybackState::Idle;
        self.last_reconnect_attempt = Some(Instant::now());

        let new_state = match OutputStreamBuilder::open_default_stream() {
            Ok(mut stream) => {
                stream.log_on_drop(false);
                let earcon_sink = Sink::connect_new(stream.mixer());
                let voice_sink = Sink::connect_new(stream.mixer());
                let gain = perceptual_gain(self.volume);
                earcon_sink.set_volume(gain * EARCON_GAIN_RATIO);
                voice_sink.set_volume(gain);
                self.backend = Some(AudioBackend {
                    _stream: stream,
                    earcon_sink,
                    voice_sink,
                });
                #[cfg(windows)]
                let device_name = "Windows 默认音频设备".to_string();
                #[cfg(not(windows))]
                let device_name = "默认音频设备".to_string();
                tracing::info!("WASAPI audio output stream ready");
                AudioDeviceState::Ready { device_name }
            }
            Err(err) => {
                tracing::warn!(%err, "no audio output device available; entering silent fallback");
                AudioDeviceState::Unavailable {
                    reason: err.to_string(),
                }
            }
        };

        let mut st = self.status.lock().unwrap_or_else(|e| e.into_inner());
        st.device_state = new_state;
    }

    fn apply_volume(&self) {
        if let Some(backend) = &self.backend {
            let gain = perceptual_gain(self.volume);
            backend.earcon_sink.set_volume(gain * EARCON_GAIN_RATIO);
            backend.voice_sink.set_volume(gain);
        }
    }

    /// Always clear+play instead of `Sink::stop()` (which permanently terminates a `rodio::Sink`).
    fn clear_sinks(&mut self) {
        if let Some(backend) = &self.backend {
            backend.earcon_sink.clear();
            backend.voice_sink.clear();
        }
        self.playback = PlaybackState::Idle;
    }

    fn handle_pack_loaded(&mut self, load_gen: u64, res: Result<Arc<LoadedVoicePack>, String>) {
        if load_gen != self.pack_load_gen {
            tracing::debug!(
                stale_gen = load_gen,
                current_gen = self.pack_load_gen,
                "ignoring stale voicepack load completion"
            );
            return;
        }
        self.pack_loading = false;
        match res {
            Ok(pack) => {
                self.active_pack = Some(pack);
                self.variants.reset();
                self.pack_error = None;
            }
            Err(err) => {
                tracing::error!(%err, "failed to load voicepack; keeping previous pack");
                self.pack_error = Some(err);
            }
        }
        self.publish_status();
    }

    fn handle_command(&mut self, cmd: AudioCommand) {
        match cmd {
            AudioCommand::SetVolume(vol) => {
                if !vol.is_finite() {
                    return;
                }
                self.volume = vol.clamp(0.0, 1.0);
                self.apply_volume();
            }
            AudioCommand::SetMuted(muted) => {
                self.muted = muted;
                if muted {
                    self.queue.clear_all();
                    self.clear_sinks();
                }
            }
            AudioCommand::SwitchPack(pack) => {
                self.pack_load_gen = self.pack_load_gen.wrapping_add(1);
                self.pack_loading = true;
                self.pack_error = None;
                self.loader
                    .spawn_pack_load(pack, self.pack_load_gen, self.pack_tx.clone());
            }
            AudioCommand::AuditionClip { pack, clip } => {
                self.handle_audition(pack, clip);
            }
            AudioCommand::SetEarconEnabled(enabled) => {
                self.earcon_enabled = enabled;
            }
            AudioCommand::ClearQueue { interrupt_current } => {
                self.queue.clear_all();
                if interrupt_current {
                    self.clear_sinks();
                }
            }
            AudioCommand::ForceReconnectDevice => {
                self.rebuild_output_backend();
            }
            AudioCommand::Shutdown => {
                self.running = false;
            }
        }
        self.publish_status();
    }

    fn handle_audition(&mut self, pack: VoicePackId, clip: ClipId) {
        if self.muted {
            return;
        }

        let variant = self
            .active_pack
            .as_ref()
            .filter(|p| p.pack_id == pack)
            .and_then(|p| p.get_variant(clip, 0).cloned())
            .or_else(|| self.loader.load_single_clip_variant(pack, clip, 0));

        let Some(prepared) = variant.as_ref().and_then(prepare_voice) else {
            tracing::warn!(
                pack = pack.as_str(),
                clip = clip.as_str(),
                "audition clip missing or undecodable"
            );
            return;
        };

        self.ensure_backend_for_important_audio();
        if self.backend.is_none() {
            return;
        }

        self.queue.clear_all();
        self.clear_sinks();
        let policy = clip.policy();
        self.start_playback(policy.priority, clip, prepared, Instant::now());
    }

    fn handle_voice_request(&mut self, req: VoiceRequest) {
        if self.muted {
            return;
        }

        let now = Instant::now();
        if matches!(req.clip_id, ClipId::Crashed | ClipId::DitchedWater) {
            self.queue.clear_all();
        }

        // Queue early startup requests arriving before the initial voicepack finishes loading.
        if self.pack_loading && self.active_pack.is_none() {
            self.queue.push(req, now);
            self.publish_status();
            return;
        }

        let playing = match &self.playback {
            PlaybackState::Idle => None,
            PlaybackState::EarconLeadIn {
                priority, clip_id, ..
            }
            | PlaybackState::Speaking { priority, clip_id } => Some((*priority, *clip_id)),
        };

        match should_preempt(playing, &req) {
            PreemptAction::PlayNow => {
                self.dispatch_play_now(req, now);
            }
            PreemptAction::PreemptNow => {
                // Validate incoming audio and backend availability before interrupting active playback.
                if let Some(prepared) = self.resolve_and_prepare(&req) {
                    self.queue.prune_expired(now);
                    self.preempted_total += 1;
                    self.clear_sinks();
                    self.start_playback(req.priority, req.clip_id, prepared, now);
                }
            }
            PreemptAction::Enqueue => {
                self.queue.push(req, now);
            }
            PreemptAction::DropDuplicate => {}
        }
        self.publish_status();
    }

    fn ensure_backend_for_important_audio(&mut self) {
        if self.backend.is_some() {
            return;
        }
        let allow_retry = self
            .last_reconnect_attempt
            .is_none_or(|t| t.elapsed() >= LAZY_RECONNECT_COOLDOWN);
        if allow_retry {
            self.rebuild_output_backend();
        }
    }

    fn resolve_playable_variant(&mut self, clip_id: ClipId) -> Option<PreparedVoice> {
        let pack = self.active_pack.as_ref()?;
        let count = pack.variant_count(clip_id);
        if count == 0 {
            tracing::debug!(clip = clip_id.as_str(), "no audio variant available for clip");
            return None;
        }
        let idx = self.variants.next_index(clip_id, count);
        let variant = pack.get_variant(clip_id, idx)?;
        prepare_voice(variant)
    }

    fn resolve_and_prepare(&mut self, req: &VoiceRequest) -> Option<PreparedVoice> {
        let prepared = if !req.spoken_tokens.is_empty() {
            self.active_pack
                .as_ref()
                .and_then(|p| p.concat_tokens(&req.spoken_tokens))
                .map(PreparedVoice::Pcm)
                .or_else(|| self.resolve_playable_variant(req.clip_id))?
        } else {
            self.resolve_playable_variant(req.clip_id)?
        };
        if matches!(req.priority, Priority::P0Critical | Priority::P1High) {
            self.ensure_backend_for_important_audio();
        }
        self.backend.as_ref()?;
        Some(prepared)
    }

    fn dispatch_play_now(&mut self, req: VoiceRequest, now: Instant) {
        if let Some(prepared) = self.resolve_and_prepare(&req) {
            self.start_playback(req.priority, req.clip_id, prepared, now);
        }
    }

    fn start_playback(
        &mut self,
        priority: Priority,
        clip_id: ClipId,
        prepared: PreparedVoice,
        now: Instant,
    ) {
        let Some(backend) = &self.backend else {
            return;
        };

        // Play tiered zero-latency aviation cue (A1 Chime / B2 Alert / C1 Alarm).
        if self.earcon_enabled {
            let earcon = EarconKind::for_priority(priority);
            backend.earcon_sink.clear();
            backend
                .earcon_sink
                .append(self.earcons.get(earcon).to_samples_buffer());
            backend.earcon_sink.play();
            let deadline = now + Duration::from_millis(earcon_lead_in_ms(earcon));
            self.playback = PlaybackState::EarconLeadIn {
                priority,
                clip_id,
                pending_voice: prepared,
                deadline,
            };
            return;
        }

        if self.play_prepared_voice(prepared) {
            tracing::info!(clip = clip_id.as_str(), priority = ?priority, "voice playback started");
            self.playback = PlaybackState::Speaking { priority, clip_id };
        }
    }

    fn play_prepared_voice(&self, prepared: PreparedVoice) -> bool {
        let Some(backend) = &self.backend else {
            return false;
        };
        backend.voice_sink.clear();
        match prepared {
            PreparedVoice::Pcm(pcm) => {
                backend.voice_sink.append(pcm.to_samples_buffer());
            }
            PreparedVoice::Ogg(decoder) => {
                backend.voice_sink.append(decoder);
            }
        }
        backend.voice_sink.play();
        true
    }

    fn publish_status(&self) {
        let mut st = self.status.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pack) = &self.active_pack {
            st.active_pack = pack.pack_id;
            st.cache_ram_bytes = pack.ram_bytes + self.earcons.ram_bytes();
            st.missing_clips_count = pack.missing_clips_count;
        } else {
            st.cache_ram_bytes = self.earcons.ram_bytes();
        }
        st.pack_loading = self.pack_loading;
        st.pack_error = self.pack_error.clone();
        st.muted = self.muted;
        st.volume = self.volume;
        st.earcon_enabled = self.earcon_enabled;
        st.queued_count = self.queue.len();
        st.dropped_ttl_total = self.queue.dropped_ttl_total();
        st.preempted_total = self.preempted_total;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::borrow::Cow;
    use std::collections::HashMap;

    use tj_core::GuidanceCategory;

    use crate::manifest::{DoubaoPackConfig, DspConfig, PackMeta, VoicePackManifest};

    fn dummy_pcm() -> PcmClip {
        PcmClip {
            channels: 1,
            sample_rate: 24_000,
            samples: Arc::from([0.0f32]),
        }
    }

    fn dummy_pack(pack_id: VoicePackId, clips: HashMap<ClipId, Vec<CachedVariant>>) -> Arc<LoadedVoicePack> {
        Arc::new(LoadedVoicePack {
            pack_id,
            manifest: VoicePackManifest {
                schema_version: 1,
                pack: PackMeta {
                    id: pack_id,
                    name: "test".to_string(),
                    description: String::new(),
                    version: 1,
                    language: "zh-CN".to_string(),
                },
                doubao: DoubaoPackConfig {
                    api_version: "v3.0".to_string(),
                    resource_id: "seed-tts-3.0".to_string(),
                    cluster: String::new(),
                    voice_type: "test_v3_uranus_bigtts".to_string(),
                    sample_rate: 24_000,
                    speed_ratio: 1.0,
                    loudness_rate: 0,
                    emotion: String::new(),
                    emotion_scale: None,
                },
                dsp: DspConfig::default(),
                clips: Vec::new(),
                tokens: Vec::new(),
            },
            clips,
            tokens: HashMap::new(),
            ram_bytes: 0,
            missing_clips_count: 0,
        })
    }

    fn test_engine(active_pack: Option<Arc<LoadedVoicePack>>, pack_loading: bool) -> AudioEngine {
        let (_, voice_rx) = bounded(4);
        let (_, cmd_rx) = bounded(4);
        let (_, shutdown_rx) = bounded(1);
        let (pack_tx, pack_rx) = bounded(4);
        AudioEngine {
            loader: VoicePackLoader::new("."),
            earcons: LoadedEarcons {
                alarm: dummy_pcm(),
                alert: dummy_pcm(),
                chime: dummy_pcm(),
            },
            active_pack,
            watcher: None,
            backend: None,
            queue: PriorityAudioQueue::new(),
            variants: VariantSelector::with_seed(1),
            playback: PlaybackState::Idle,
            volume: 0.85,
            muted: false,
            earcon_enabled: true,
            pack_loading,
            pack_error: None,
            pack_load_gen: 1,
            preempted_total: 0,
            pending_rebuild_at: None,
            last_reconnect_attempt: Some(Instant::now()),
            status: Arc::new(Mutex::new(AudioStatus::default())),
            voice_rx,
            cmd_rx,
            shutdown_rx,
            device_rx: never(),
            pack_tx,
            pack_rx,
            running: true,
        }
    }

    fn req(clip_id: ClipId, priority: Priority) -> VoiceRequest {
        VoiceRequest {
            clip_id,
            priority,
            ttl_ms: 4_000,
            caption: String::new(),
            category: GuidanceCategory::Hazards,
            event_key: Cow::Borrowed(clip_id.as_str()),
            created_at_ms: 0,
            spoken_tokens: Vec::new(),
        }
    }

    #[test]
    fn preempt_now_preserves_active_playback_when_incoming_missing_or_corrupt() {
        let mut clips = HashMap::new();
        clips.insert(ClipId::PostTakeoffGearUp, vec![CachedVariant::Pcm(dummy_pcm())]);
        clips.insert(
            ClipId::StallRecover,
            vec![CachedVariant::CompressedOgg(Arc::from(b"not-ogg".as_slice()))],
        );
        let mut engine = test_engine(Some(dummy_pack(VoicePackId::ProNav, clips)), false);
        engine.playback = PlaybackState::Speaking {
            priority: Priority::P2Normal,
            clip_id: ClipId::PostTakeoffGearUp,
        };

        // Missing clip must not preempt.
        engine.handle_voice_request(req(ClipId::GpwsPullUp, Priority::P0Critical));
        assert!(matches!(
            engine.playback,
            PlaybackState::Speaking {
                priority: Priority::P2Normal,
                clip_id: ClipId::PostTakeoffGearUp
            }
        ));
        assert_eq!(engine.preempted_total, 0);

        // Corrupt OGG clip must not preempt or emit an orphan earcon.
        engine.handle_voice_request(req(ClipId::StallRecover, Priority::P0Critical));
        assert!(matches!(
            engine.playback,
            PlaybackState::Speaking {
                priority: Priority::P2Normal,
                clip_id: ClipId::PostTakeoffGearUp
            }
        ));
        assert_eq!(engine.preempted_total, 0);
    }

    #[test]
    fn startup_requests_queue_while_initial_pack_loading() {
        let mut engine = test_engine(None, true);
        engine.handle_voice_request(req(ClipId::SeatEnteredPilot, Priority::P3Low));
        assert_eq!(engine.queue.len(), 1);
    }

    #[test]
    fn stale_pack_load_completion_is_ignored() {
        let mut engine = test_engine(Some(dummy_pack(VoicePackId::ProNav, HashMap::new())), true);
        engine.pack_load_gen = 2;

        engine.handle_pack_loaded(1, Ok(dummy_pack(VoicePackId::MemeCopilot, HashMap::new())));
        assert!(engine.pack_loading);
        assert_eq!(engine.active_pack.as_ref().unwrap().pack_id, VoicePackId::ProNav);

        engine.handle_pack_loaded(2, Ok(dummy_pack(VoicePackId::MemeCopilot, HashMap::new())));
        assert!(!engine.pack_loading);
        assert_eq!(
            engine.active_pack.as_ref().unwrap().pack_id,
            VoicePackId::MemeCopilot
        );
    }

    #[test]
    fn set_volume_ignores_nan() {
        let mut engine = test_engine(None, false);
        engine.handle_command(AudioCommand::SetVolume(f32::NAN));
        assert!((engine.volume - 0.85).abs() < f32::EPSILON);
    }

    #[test]
    fn failed_pack_load_surfaces_error_and_keeps_previous_pack() {
        let mut engine = test_engine(Some(dummy_pack(VoicePackId::ProNav, HashMap::new())), true);

        engine.handle_pack_loaded(1, Err("failed to read manifest".to_string()));
        assert!(!engine.pack_loading);
        assert_eq!(
            engine.active_pack.as_ref().expect("previous pack kept").pack_id,
            VoicePackId::ProNav
        );
        let st = engine.status.lock().unwrap().clone();
        assert_eq!(st.active_pack, VoicePackId::ProNav);
        assert_eq!(st.pack_error.as_deref(), Some("failed to read manifest"));

        // A later successful switch clears the error and publishes the new active pack.
        engine.pack_loading = true;
        engine.handle_pack_loaded(1, Ok(dummy_pack(VoicePackId::MemeCopilot, HashMap::new())));
        let st = engine.status.lock().unwrap().clone();
        assert_eq!(st.pack_error, None);
        assert_eq!(st.active_pack, VoicePackId::MemeCopilot);
    }

    #[test]
    fn initial_pack_failure_is_reported_instead_of_looking_healthy() {
        let mut engine = test_engine(None, true);
        engine.handle_pack_loaded(1, Err("failed to read manifest `assets/voicepacks/pro_nav/manifest.toml`".to_string()));
        assert!(engine.active_pack.is_none());
        let st = engine.status.lock().unwrap().clone();
        assert!(!st.pack_loading);
        assert!(
            st.pack_error
                .as_deref()
                .is_some_and(|e| e.contains("assets/voicepacks/pro_nav/manifest.toml")),
            "missing assets must surface as pack_error, got {:?}",
            st.pack_error
        );
    }

    #[test]
    fn playback_state_machine_transitions_are_ordered() {
        let now = Instant::now();
        let deadline = now + Duration::from_millis(190);
        let lead_in = PlaybackState::EarconLeadIn {
            priority: Priority::P1High,
            clip_id: ClipId::GpwsPullUp,
            pending_voice: PreparedVoice::Pcm(dummy_pcm()),
            deadline,
        };

        // EarconLeadIn: stays until the cue's lead-in deadline, then starts the voice.
        assert_eq!(
            classify_tick(&lead_in, now + Duration::from_millis(100), true, true),
            TickPhase::Stay
        );
        assert_eq!(
            classify_tick(&lead_in, deadline, true, true),
            TickPhase::StartVoice {
                priority: Priority::P1High,
                clip_id: ClipId::GpwsPullUp
            }
        );

        // Speaking: stays while the voice sink has audio, finishes once it drains or backend dies.
        let speaking = PlaybackState::Speaking {
            priority: Priority::P1High,
            clip_id: ClipId::GpwsPullUp,
        };
        assert_eq!(
            classify_tick(&speaking, now, true, false),
            TickPhase::Stay
        );
        assert_eq!(
            classify_tick(&speaking, now, true, true),
            TickPhase::FinishVoice
        );
        assert_eq!(
            classify_tick(&speaking, now, false, false),
            TickPhase::FinishVoice
        );

        assert_eq!(
            classify_tick(&PlaybackState::Idle, now, true, true),
            TickPhase::Stay
        );
    }
}
