use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{after, bounded, never, select, Receiver, Sender, TryRecvError};
use rodio::cpal::traits::{DeviceTrait, HostTrait};
use rodio::{OutputStream, OutputStreamBuilder, Sink};
use tj_core::{icon_for_clip, ClipId, EarconKind, Priority, VoicePackId, VoiceRequest};

use crate::earcon_synth::{build_remote_wav, earcon_lead_in_ms, EARCON_SAMPLE_RATE};
use crate::pack_loader::{
    decode_audio_arc_to_pcm, load_earcons, CachedVariant, LoadedEarcons, LoadedVoicePack, PcmClip,
    VoicePackLoader,
};
use crate::queue::{should_preempt, PreemptAction, PriorityAudioQueue, VariantSelector};
use crate::types::{
    perceptual_gain, AudioCommand, AudioConfig, AudioDeviceState, AudioStatus, NowPlaying,
    OutputDeviceInfo, RemoteAudioClip, RemoteAudioEvent, VoiceOutput,
};
use crate::wasapi_watch::{DeviceEvent, WasapiWatcher};

const VOICE_CHANNEL_CAP: usize = 32;
const CMD_CHANNEL_CAP: usize = 64;
const DEVICE_EVENT_CAP: usize = 32;
const PACK_LOAD_CAP: usize = 4;
const DEVICE_DEBOUNCE: Duration = Duration::from_millis(250);
const SPEAKING_POLL_INTERVAL: Duration = Duration::from_millis(15);
const LAZY_RECONNECT_COOLDOWN: Duration = Duration::from_secs(5);
const MIC_RETRY_BACKOFF: [Duration; 4] = [
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(30),
];
const CRITICAL_CMD_SEND_TIMEOUT: Duration = Duration::from_millis(25);
const EARCON_GAIN_RATIO: f32 = 0.42;

type PackLoadResult = (u64, Result<Arc<LoadedVoicePack>, String>);

fn is_en_pack(pack: VoicePackId) -> bool {
    pack == VoicePackId::ProNavEn
}

fn sanitize_volume(volume: f32) -> f32 {
    if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        0.85
    }
}

/// Returns `(play_local, play_mic)` routing flags; local mute and public mic broadcast are independent.
pub const fn should_route_audio(local_muted: bool, mic_enabled: bool) -> (bool, bool) {
    (!local_muted, mic_enabled)
}

/// Extended routing truth table: `(play_local, play_mic, play_remote)`.
///
/// - Local mute silences PC local and remote targets but leaves public mic broadcast independent.
/// - PC-local suppression only silences the PC local target (mic and remote stay active).
/// - Remote routing requires an active remote sink and an unmuted engine.
fn route_targets_pure(
    local_muted: bool,
    mic_enabled: bool,
    local_suppressed: bool,
    remote_sink_present: bool,
) -> (bool, bool, bool) {
    let (play_local, play_mic) = should_route_audio(local_muted, mic_enabled);
    let play_remote = play_local && remote_sink_present;
    let play_local = play_local && !local_suppressed;
    (play_local, play_mic, play_remote)
}

/// Heuristic identifying virtual audio cable / software mixer playback endpoints.
pub fn is_virtual_device_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("cable")
        || lower.contains("virtual")
        || lower.contains("vb-audio")
        || lower.contains("voicemeeter")
        || lower.contains("sonar")
        || lower.contains("blackhole")
}

/// Guards against routing public mic broadcast back into the current default playback device.
pub fn matches_default_device(target: &str, default_name: Option<&str>) -> bool {
    let t = target.trim();
    if t.is_empty() {
        return false;
    }
    default_name
        .map(str::trim)
        .is_some_and(|d| !d.is_empty() && d.eq_ignore_ascii_case(t))
}

/// Enumerates system playback endpoints (virtual cables sorted first, then default, then name).
pub fn enumerate_output_devices() -> Vec<OutputDeviceInfo> {
    let host = rodio::cpal::default_host();
    let default_name = host
        .default_output_device()
        .and_then(|d| d.name().ok())
        .map(|s| s.trim().to_string());
    let Ok(devices) = host.output_devices() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for dev in devices {
        let Ok(raw_name) = dev.name() else {
            continue;
        };
        let name = raw_name.trim().to_string();
        if name.is_empty() || out.iter().any(|e: &OutputDeviceInfo| e.name.eq_ignore_ascii_case(&name)) {
            continue;
        }
        let is_default = matches_default_device(&name, default_name.as_deref());
        let is_virtual_hint = is_virtual_device_name(&name);
        out.push(OutputDeviceInfo {
            name,
            is_default,
            is_virtual_hint,
        });
    }
    out.sort_by(|a, b| {
        b.is_virtual_hint
            .cmp(&a.is_virtual_hint)
            .then_with(|| a.is_default.cmp(&b.is_default))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    out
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
        let is_critical = matches!(
            cmd,
            AudioCommand::SetMicBroadcastEnabled(_)
                | AudioCommand::SetMicBroadcastDevice(_)
                | AudioCommand::SetMuted(_)
                | AudioCommand::SwitchPack(_)
                | AudioCommand::SetRemoteRouting { .. }
        );
        if is_critical {
            if let Err(err) = self.cmd_tx.send_timeout(cmd, CRITICAL_CMD_SEND_TIMEOUT) {
                tracing::warn!(%err, "audio control command channel full or closed; dropping command");
            }
        } else if let Err(err) = self.cmd_tx.try_send(cmd) {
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

/// A validated, decoded PCM clip ready to feed local and/or virtual-mic sinks with bounded size.
#[derive(Clone)]
struct PreparedVoice {
    pcm: PcmClip,
    duration: Duration,
}

enum PrepareOutcome {
    Ready(PreparedVoice),
    NoBackend,
    Unplayable,
}

fn prepare_voice(variant: &CachedVariant) -> Option<PreparedVoice> {
    match variant {
        CachedVariant::Pcm(pcm) => Some(PreparedVoice {
            duration: pcm.duration(),
            pcm: pcm.clone(),
        }),
        CachedVariant::CompressedOgg(bytes) => match decode_audio_arc_to_pcm(Arc::clone(bytes)) {
            Ok(pcm) => Some(PreparedVoice {
                duration: pcm.duration(),
                pcm,
            }),
            Err(err) => {
                tracing::warn!(%err, "failed to decode compressed voice clip");
                None
            }
        },
    }
}

fn append_pcm_to_sink(sink: &Sink, pcm: &PcmClip) -> bool {
    sink.clear();
    sink.append(pcm.to_samples_buffer());
    sink.play();
    true
}

/// Duration in milliseconds of a 16-bit PCM WAV produced by [`build_remote_wav`].
fn remote_wav_duration_ms(wav: &[u8], pcm: &PcmClip) -> u64 {
    let channels = u64::from(pcm.channels.max(1));
    let sample_rate = u64::from(if pcm.sample_rate == 0 {
        EARCON_SAMPLE_RATE
    } else {
        pcm.sample_rate
    });
    let data_bytes = wav.len().saturating_sub(44) as u64;
    let frames = data_bytes / (channels * 2);
    frames.saturating_mul(1000) / sample_rate.max(1)
}

/// Pure per-tick decision for the playback state machine (see [`classify_tick`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TickPhase {
    Stay,
    StartVoice { priority: Priority, clip_id: ClipId },
    FinishVoice,
    WatchdogTimeout,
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
        // playback is done and the queue may dispatch the next line. If the WASAPI stream stalls
        // past `deadline`, trigger recovery instead of freezing playback forever.
        PlaybackState::Speaking { deadline, .. } => {
            if !backend_present || voice_sink_empty {
                TickPhase::FinishVoice
            } else if now >= *deadline {
                TickPhase::WatchdogTimeout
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
        caption: Arc<str>,
        pending_voice: PreparedVoice,
        deadline: Instant,
        seq: u64,
        play_local: bool,
        play_mic: bool,
        allow_mic: bool,
        play_remote: bool,
        remote_lead_in_ms: u64,
    },
    Speaking {
        priority: Priority,
        clip_id: ClipId,
        deadline: Instant,
    },
}

struct AudioEngine {
    loader: VoicePackLoader,
    earcons: LoadedEarcons,
    active_pack: Option<Arc<LoadedVoicePack>>,
    // Declared above `backend` so panic unwind stops the COM watcher before dropping OutputStream.
    watcher: Option<WasapiWatcher>,
    backend: Option<AudioBackend>,
    mic_backend: Option<AudioBackend>,
    mic_enabled: bool,
    mic_device_name: Option<String>,
    mic_volume: f32,
    mic_device_state: AudioDeviceState,
    queue: PriorityAudioQueue,
    variants: VariantSelector,
    playback: PlaybackState,
    remote_sink: Option<Sender<RemoteAudioEvent>>,
    local_output_suppressed: bool,
    volume: f32,
    muted: bool,
    earcon_enabled: bool,
    pack_loading: bool,
    target_pack: Option<VoicePackId>,
    pack_error: Option<Arc<str>>,
    pack_load_gen: u64,
    preempted_total: u64,
    now_playing: Option<NowPlaying>,
    playback_seq: u64,
    pending_rebuild_at: Option<Instant>,
    pending_mic_rebuild_at: Option<Instant>,
    last_reconnect_attempt: Option<Instant>,
    last_mic_retry_attempt: Option<Instant>,
    mic_retry_streak: u8,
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
            mic_backend: None,
            mic_enabled: false, // ALWAYS boots disabled to avoid leaking audio into open mics.
            mic_device_name: config
                .mic_broadcast_device
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            mic_volume: sanitize_volume(config.mic_broadcast_volume),
            mic_device_state: AudioDeviceState::Unavailable {
                reason: Arc::from("disabled"),
            },
            queue: PriorityAudioQueue::new(),
            variants: VariantSelector::new(),
            playback: PlaybackState::Idle,
            remote_sink: None,
            local_output_suppressed: false,
            volume: sanitize_volume(config.volume),
            muted: config.muted,
            earcon_enabled: config.earcon_enabled,
            pack_loading: true,
            target_pack: Some(config.initial_pack),
            pack_error: None,
            pack_load_gen: 1,
            preempted_total: 0,
            now_playing: None,
            playback_seq: 0,
            pending_rebuild_at: None,
            pending_mic_rebuild_at: None,
            last_reconnect_attempt: None,
            last_mic_retry_attempt: None,
            mic_retry_streak: 0,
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
                        Ok(DeviceEvent::DefaultChanged { .. }) => self.schedule_device_rebuild(),
                        Ok(DeviceEvent::RenderEndpointChanged { .. }) => {
                            self.schedule_mic_device_rebuild();
                        }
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
        self.mic_backend = None;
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
        if let Some(mic_rebuild_at) = self.pending_mic_rebuild_at {
            consider(mic_rebuild_at.saturating_duration_since(now));
        }
        let (play_local, _play_mic, _play_remote) = self.route_targets();
        if !self.queue.is_empty() && play_local && self.backend.is_none() {
            let next_local = self
                .last_reconnect_attempt
                .map_or(now, |t| t + LAZY_RECONNECT_COOLDOWN);
            consider(next_local.saturating_duration_since(now));
        }
        if self.is_mic_retry_eligible() {
            let next_try = self
                .last_mic_retry_attempt
                .map_or(now, |t| t + self.mic_retry_interval());
            consider(next_try.saturating_duration_since(now));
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
        if let Some(mic_rebuild_at) = self.pending_mic_rebuild_at {
            if now >= mic_rebuild_at {
                self.pending_mic_rebuild_at = None;
                self.refresh_mic_backend_if_needed();
            }
        } else if self.is_mic_retry_eligible()
            && self
                .last_mic_retry_attempt
                .is_none_or(|t| now.saturating_duration_since(t) >= self.mic_retry_interval())
        {
            self.rebuild_mic_backend();
        }

        let (play_local, play_mic, play_remote) = self.route_targets();
        let speaking = matches!(self.playback, PlaybackState::Speaking { .. });
        let remote_playing = play_remote && speaking && self.now_playing.is_some();
        let backend_present = (play_local && self.backend.is_some())
            || (play_mic && self.mic_backend.is_some())
            || remote_playing;
        let local_empty = !play_local
            || self
                .backend
                .as_ref()
                .is_none_or(|b| b.voice_sink.empty());
        let mic_empty = !play_mic
            || self
                .mic_backend
                .as_ref()
                .is_none_or(|b| b.voice_sink.empty());
        let sinks_empty = if remote_playing && local_empty && mic_empty {
            // Remote-only playback has no local sink to poll; finish on the nominal duration.
            self.now_playing
                .as_ref()
                .is_some_and(|np| now >= np.started_at + np.duration)
        } else {
            local_empty && mic_empty
        };
        match classify_tick(&self.playback, now, backend_present, sinks_empty) {
            TickPhase::Stay => {}
            TickPhase::StartVoice { priority, clip_id } => {
                if let PlaybackState::EarconLeadIn {
                    caption,
                    pending_voice,
                    seq,
                    play_local,
                    play_mic,
                    play_remote,
                    remote_lead_in_ms,
                    ..
                } = std::mem::replace(&mut self.playback, PlaybackState::Idle)
                {
                    let (allow_local, allow_mic, allow_remote) = self.route_targets();
                    let target_local = play_local && allow_local;
                    let target_mic = play_mic && allow_mic;
                    let target_remote = play_remote && allow_remote;
                    let duration = pending_voice.duration;
                    let played =
                        self.play_prepared_voice_targets(pending_voice, target_local, target_mic);
                    if played || target_remote {
                        let effective_dur = if !played && target_remote {
                            duration + Duration::from_millis(remote_lead_in_ms)
                        } else {
                            duration
                        };
                        self.begin_now_playing(
                            seq,
                            clip_id,
                            priority,
                            caption,
                            effective_dur,
                            now,
                        );
                        self.playback = PlaybackState::Speaking {
                            priority,
                            clip_id,
                            deadline: now + effective_dur + Duration::from_secs(3),
                        };
                    } else {
                        self.now_playing = None;
                    }
                }
            }
            TickPhase::FinishVoice => {
                self.playback = PlaybackState::Idle;
                self.now_playing = None;
            }
            TickPhase::WatchdogTimeout => {
                tracing::warn!(play_local, play_mic, "voice playback watchdog timed out; rebuilding active audio backend(s)");
                self.playback = PlaybackState::Idle;
                self.now_playing = None;
                if play_local && self.backend.is_some() {
                    self.rebuild_output_backend();
                }
                if play_mic && self.mic_backend.is_some() {
                    self.rebuild_mic_backend();
                }
            }
        }

        self.drain_idle_queue(now);

        self.publish_status();
    }

    fn mic_retry_interval(&self) -> Duration {
        let idx = (self.mic_retry_streak as usize).min(MIC_RETRY_BACKOFF.len() - 1);
        MIC_RETRY_BACKOFF[idx]
    }

    fn is_mic_retry_eligible(&self) -> bool {
        if !self.mic_enabled || self.mic_backend.is_some() || self.mic_device_name.is_none() {
            return false;
        }
        !matches!(
            &self.mic_device_state,
            AudioDeviceState::Unavailable { reason } if reason.as_ref() == "same_as_default"
        )
    }

    fn refresh_mic_backend_if_needed(&mut self) {
        if !self.mic_enabled {
            return;
        }
        if self.mic_backend.is_none() {
            self.rebuild_mic_backend();
            return;
        }
        // Only tear down a healthy active mic stream if enumeration succeeds and confirms the
        // endpoint truly vanished, or if it now collides with the default playback device.
        let Some(target) = self.mic_device_name.as_deref() else {
            self.rebuild_mic_backend();
            return;
        };
        let host = rodio::cpal::default_host();
        let default_name = host
            .default_output_device()
            .and_then(|d| d.name().ok())
            .map(|s| s.trim().to_string());
        let matches_default = matches_default_device(target, default_name.as_deref());
        let missing = match host.output_devices() {
            Ok(iter) => !iter.into_iter().any(|d| {
                d.name()
                    .ok()
                    .is_some_and(|n| n.trim().eq_ignore_ascii_case(target))
            }),
            Err(err) => {
                tracing::debug!(%err, "transient output_devices enumeration error; keeping active mic stream");
                false
            }
        };
        if matches_default || missing {
            self.rebuild_mic_backend();
        }
    }

    fn drain_idle_queue(&mut self, now: Instant) {
        // Never dispatch queued requests while the initial pack is absent or a cross-language
        // switch is still loading (prevents playing old-language audio or dropping cold-start alerts).
        if self.active_pack.is_none() || self.has_cross_lang_load_pending() {
            return;
        }
        let (play_local, play_mic, play_remote) = self.route_targets();
        if !play_local && !play_mic && !play_remote {
            return;
        }
        // Always allow local backend self-healing on its 5 s cooldown even while public mic is healthy.
        if play_local && self.backend.is_none() {
            self.ensure_backend_for_important_audio();
        }
        if play_mic && self.mic_backend.is_none() {
            self.ensure_mic_backend_with_backoff();
        }
        let has_ready_target = (play_local && self.backend.is_some())
            || (play_mic && self.mic_backend.is_some())
            || play_remote;
        if !has_ready_target {
            return;
        }
        // Loop so a missing/corrupt clip at the head never stalls subsequent valid requests.
        let mut attempts = 0usize;
        while matches!(self.playback, PlaybackState::Idle) && attempts < 16 {
            let Some(next_req) = self.queue.pop_next_valid(now) else {
                break;
            };
            attempts += 1;
            if !self.dispatch_play_now(next_req, now) {
                break;
            }
        }
    }

    fn schedule_device_rebuild(&mut self) {
        self.pending_rebuild_at = Some(Instant::now() + DEVICE_DEBOUNCE);
        tracing::debug!("WASAPI default device change scheduled with 250ms debounce");
    }

    fn schedule_mic_device_rebuild(&mut self) {
        if !self.mic_enabled {
            return;
        }
        self.mic_retry_streak = 0;
        self.pending_mic_rebuild_at = Some(Instant::now() + DEVICE_DEBOUNCE);
        tracing::debug!("WASAPI render endpoint change scheduled for virtual-mic check");
    }

    fn ensure_mic_backend_with_backoff(&mut self) {
        if !self.is_mic_retry_eligible() {
            return;
        }
        let allow_retry = self
            .last_mic_retry_attempt
            .is_none_or(|t| t.elapsed() >= self.mic_retry_interval());
        if allow_retry {
            self.rebuild_mic_backend();
        }
    }

    fn rebuild_output_backend(&mut self) {
        // Drop old local sinks/stream completely before opening the new default endpoint.
        // Only reset playback state if no healthy public-mic or remote stream is still active.
        self.backend = None;
        let other_target_live =
            (self.mic_enabled && self.mic_backend.is_some()) || self.remote_sink.is_some();
        if !other_target_live {
            self.playback = PlaybackState::Idle;
            self.now_playing = None;
        }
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
                let device_name: Arc<str> = Arc::from("Windows 默认音频设备");
                #[cfg(not(windows))]
                let device_name: Arc<str> = Arc::from("默认音频设备");
                tracing::info!("WASAPI audio output stream ready");
                AudioDeviceState::Ready { device_name }
            }
            Err(err) => {
                tracing::warn!(%err, "no audio output device available; entering silent fallback");
                AudioDeviceState::Unavailable {
                    reason: Arc::from(err.to_string()),
                }
            }
        };

        let mut st = self.status.lock().unwrap_or_else(|e| e.into_inner());
        st.device_state = new_state;
        drop(st);

        if self.mic_enabled {
            // Do not cut an active healthy virtual-mic stream on unrelated default-device changes;
            // only rebuild if it is currently unavailable or now collides with the new default output.
            self.refresh_mic_backend_if_needed();
        }
    }

    fn rebuild_mic_backend(&mut self) {
        self.last_mic_retry_attempt = Some(Instant::now());
        self.mic_backend = None;
        if !self.mic_enabled {
            self.mic_device_state = AudioDeviceState::Unavailable {
                reason: Arc::from("disabled"),
            };
            return;
        }
        let Some(target) = self.mic_device_name.as_deref() else {
            self.mic_device_state = AudioDeviceState::Unavailable {
                reason: Arc::from("no_device_selected"),
            };
            return;
        };

        let host = rodio::cpal::default_host();
        let default_name = host
            .default_output_device()
            .and_then(|d| d.name().ok())
            .map(|s| s.trim().to_string());
        if matches_default_device(target, default_name.as_deref()) {
            tracing::warn!(device = target, "refusing mic broadcast to current default output device");
            self.mic_device_state = AudioDeviceState::Unavailable {
                reason: Arc::from("same_as_default"),
            };
            return;
        }

        let matched = host.output_devices().ok().and_then(|iter| {
            iter.into_iter().find(|d| {
                d.name()
                    .ok()
                    .is_some_and(|n| n.trim().eq_ignore_ascii_case(target))
            })
        });
        let Some(device) = matched else {
            tracing::warn!(device = target, "configured virtual mic output device not found");
            self.mic_device_state = AudioDeviceState::Unavailable {
                reason: Arc::from("device_not_found"),
            };
            return;
        };

        match OutputStreamBuilder::from_device(device).and_then(|b| b.open_stream()) {
            Ok(mut stream) => {
                stream.log_on_drop(false);
                let earcon_sink = Sink::connect_new(stream.mixer());
                let voice_sink = Sink::connect_new(stream.mixer());
                let gain = perceptual_gain(self.mic_volume);
                earcon_sink.set_volume(gain * EARCON_GAIN_RATIO);
                voice_sink.set_volume(gain);
                self.mic_backend = Some(AudioBackend {
                    _stream: stream,
                    earcon_sink,
                    voice_sink,
                });
                tracing::info!(device = target, "virtual mic broadcast output stream ready");
                self.mic_retry_streak = 0;
                self.mic_device_state = AudioDeviceState::Ready {
                    device_name: Arc::from(target),
                };
            }
            Err(err) => {
                tracing::warn!(%err, device = target, "failed to open virtual mic output device");
                self.mic_retry_streak = self.mic_retry_streak.saturating_add(1);
                self.mic_device_state = AudioDeviceState::Unavailable {
                    reason: Arc::from(err.to_string()),
                };
            }
        }
    }

    fn apply_volume(&self) {
        if let Some(backend) = &self.backend {
            let gain = perceptual_gain(self.volume);
            backend.earcon_sink.set_volume(gain * EARCON_GAIN_RATIO);
            backend.voice_sink.set_volume(gain);
        }
    }

    fn apply_mic_volume(&self) {
        if let Some(backend) = &self.mic_backend {
            let gain = perceptual_gain(self.mic_volume);
            backend.earcon_sink.set_volume(gain * EARCON_GAIN_RATIO);
            backend.voice_sink.set_volume(gain);
        }
    }

    /// Always clear+play instead of `Sink::stop()` (which permanently terminates a `rodio::Sink`).
    fn clear_local_sinks(&mut self) {
        if let Some(backend) = &self.backend {
            backend.earcon_sink.clear();
            backend.voice_sink.clear();
        }
    }

    fn clear_mic_sinks(&mut self) {
        if let Some(backend) = &self.mic_backend {
            backend.earcon_sink.clear();
            backend.voice_sink.clear();
        }
    }

    fn clear_sinks(&mut self) {
        self.clear_local_sinks();
        self.clear_mic_sinks();
        self.playback = PlaybackState::Idle;
        self.now_playing = None;
    }

    /// Marks a voice clip as actually playing (starts the caption lifetime clock).
    fn begin_now_playing(
        &mut self,
        seq: u64,
        clip_id: ClipId,
        priority: Priority,
        caption: Arc<str>,
        duration: Duration,
        now: Instant,
    ) {
        tracing::info!(
            clip = clip_id.as_str(),
            priority = ?priority,
            duration_ms = duration.as_millis() as u64,
            "voice playback started"
        );
        self.now_playing = Some(NowPlaying {
            seq,
            clip_id,
            caption,
            priority,
            icon: icon_for_clip(clip_id),
            duration,
            started_at: now,
        });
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
        let now = Instant::now();
        match res {
            Ok(pack) => {
                if self
                    .active_pack
                    .as_ref()
                    .is_some_and(|old| is_en_pack(old.pack_id) != is_en_pack(pack.pack_id))
                {
                    // Stop old-language audio, keep only target-language items queued during load,
                    // and refresh their TTL so P0/P1 alerts survive the pack load window.
                    self.clear_sinks();
                    self.queue
                        .retain_language_and_refresh(is_en_pack(pack.pack_id), now);
                }
                self.target_pack = Some(pack.pack_id);
                self.active_pack = Some(pack);
                self.variants.reset();
                self.pack_error = None;
                self.drain_idle_queue(now);
            }
            Err(err) => {
                tracing::error!(%err, "failed to load voicepack; keeping previous pack");
                let fallback_pack = self.active_pack.as_ref().map(|p| p.pack_id);
                self.target_pack = fallback_pack;
                if let Some(fb) = fallback_pack {
                    self.queue.retain_language_and_refresh(is_en_pack(fb), now);
                }
                self.pack_error = Some(Arc::from(err));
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
                    // Silence local speakers and phone remote sink; keep queue & mic output alive when public mic is ON.
                    self.clear_local_sinks();
                    self.send_remote_clear(true);
                    if !self.mic_enabled {
                        self.queue.clear_all();
                        self.playback = PlaybackState::Idle;
                        self.now_playing = None;
                    }
                }
            }
            AudioCommand::SetMicBroadcastEnabled(enabled) => {
                self.mic_enabled = enabled;
                if enabled {
                    self.rebuild_mic_backend();
                    // If a live announcement is still inside its earcon lead-in, opt it into mic
                    // output immediately (settings auditions have allow_mic=false and stay local).
                    if self.mic_backend.is_some() {
                        if let PlaybackState::EarconLeadIn {
                            play_mic,
                            allow_mic: true,
                            ..
                        } = &mut self.playback
                        {
                            *play_mic = true;
                        }
                    }
                } else {
                    // Hard instant cut on the virtual mic without disturbing local playback.
                    self.pending_mic_rebuild_at = None;
                    self.clear_mic_sinks();
                    self.mic_backend = None;
                    self.mic_device_state = AudioDeviceState::Unavailable {
                        reason: Arc::from("disabled"),
                    };
                    if self.muted {
                        self.queue.clear_all();
                        self.playback = PlaybackState::Idle;
                        self.now_playing = None;
                    }
                }
            }
            AudioCommand::SetMicBroadcastDevice(device) => {
                let normalized = device
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());
                // Also retry when the user re-selects the same device or clicks Refresh while failed.
                if normalized != self.mic_device_name
                    || (self.mic_enabled && self.mic_backend.is_none())
                {
                    self.mic_device_name = normalized;
                    if self.mic_enabled {
                        self.rebuild_mic_backend();
                    }
                }
            }
            AudioCommand::SetMicBroadcastVolume(vol) => {
                if !vol.is_finite() {
                    return;
                }
                self.mic_volume = vol.clamp(0.0, 1.0);
                self.apply_mic_volume();
            }
            AudioCommand::SwitchPack(pack) => {
                // Deduplicate repeated SwitchPack requests while the same pack is already loading.
                if self.pack_loading && self.target_pack == Some(pack) {
                    return;
                }
                // Switching back to the already-active pack cancels any pending load without
                // interrupting playback or triggering a redundant reload.
                if self.active_pack.as_ref().is_some_and(|p| p.pack_id == pack) {
                    if self.pack_loading {
                        self.pack_load_gen = self.pack_load_gen.wrapping_add(1);
                        self.pack_loading = false;
                        self.target_pack = Some(pack);
                        self.pack_error = None;
                        self.queue
                            .retain_language_and_refresh(is_en_pack(pack), Instant::now());
                    }
                    return;
                }
                let prev_mismatch = self
                    .active_pack
                    .as_ref()
                    .is_some_and(|p| is_en_pack(p.pack_id) != is_en_pack(pack));
                let target_mismatch = self
                    .target_pack
                    .is_some_and(|t| is_en_pack(t) != is_en_pack(pack));
                if prev_mismatch || target_mismatch {
                    // Never mix old-language captions/audio with the newly selected language pack.
                    self.queue.clear_all();
                    self.clear_sinks();
                    self.send_remote_clear(true);
                }
                self.target_pack = Some(pack);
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
                    self.send_remote_clear(true);
                }
            }
            AudioCommand::ForceReconnectDevice => {
                self.rebuild_output_backend();
            }
            AudioCommand::ForceReconnectMic => {
                self.mic_retry_streak = 0;
                if self.mic_enabled {
                    self.rebuild_mic_backend();
                }
            }
            AudioCommand::SetRemoteRouting {
                remote_sink,
                local_suppressed,
            } => {
                let clear_old_remote = match (&self.remote_sink, &remote_sink) {
                    (Some(_), None) => true,
                    (Some(old), Some(new)) => !old.same_channel(new),
                    (None, _) => false,
                };
                if clear_old_remote {
                    self.send_remote_clear(true);
                }
                self.remote_sink = remote_sink;
                self.local_output_suppressed = local_suppressed;
                if local_suppressed {
                    self.clear_local_sinks();
                }
                let (allow_local, allow_mic, allow_remote) = self.route_targets();
                let active_has_target = match &self.playback {
                    PlaybackState::Idle => true,
                    PlaybackState::EarconLeadIn {
                        play_local,
                        play_mic,
                        play_remote,
                        ..
                    } => {
                        (*play_local && allow_local && self.backend.is_some())
                            || (*play_mic && allow_mic && self.mic_backend.is_some())
                            || (*play_remote && allow_remote)
                    }
                    PlaybackState::Speaking { .. } => {
                        let local_playing = allow_local
                            && self
                                .backend
                                .as_ref()
                                .is_some_and(|b| !b.voice_sink.empty());
                        let mic_playing = allow_mic
                            && self
                                .mic_backend
                                .as_ref()
                                .is_some_and(|b| !b.voice_sink.empty());
                        local_playing || mic_playing || allow_remote
                    }
                };
                if !active_has_target {
                    self.playback = PlaybackState::Idle;
                    self.now_playing = None;
                }
            }
            AudioCommand::PlaySystemClip { clip, force_local } => {
                self.handle_play_system_clip(clip, force_local);
            }
            AudioCommand::Shutdown => {
                self.running = false;
            }
        }
        self.publish_status();
    }

    fn route_targets(&self) -> (bool, bool, bool) {
        route_targets_pure(
            self.muted,
            self.mic_enabled,
            self.local_output_suppressed,
            self.remote_sink.is_some(),
        )
    }

    /// System confirmation clips never route into the public virtual mic.
    /// `force_local` bypasses PC-local suppression and disables remote routing for this clip.
    fn system_clip_targets(&self, force_local: bool) -> (bool, bool, bool) {
        if force_local {
            (true, false, false)
        } else {
            let (play_local, _play_mic, play_remote) = self.route_targets();
            (play_local, false, play_remote)
        }
    }

    fn allocate_playback_seq(&mut self) -> u64 {
        self.playback_seq = self.playback_seq.wrapping_add(1);
        self.playback_seq
    }

    fn send_remote_clear(&self, hard: bool) {
        if let Some(sink) = self.remote_sink.as_ref() {
            if let Err(err) = sink.try_send(RemoteAudioEvent::Clear { hard }) {
                tracing::warn!(%err, "failed to send remote audio clear; channel full or closed");
            }
        }
    }

    fn current_playing_priority(&self) -> Option<Priority> {
        match &self.playback {
            PlaybackState::Idle => None,
            PlaybackState::EarconLeadIn { priority, .. }
            | PlaybackState::Speaking { priority, .. } => Some(*priority),
        }
    }

    /// Encodes the playback (earcon + lead-in + voice) as a WAV and sends it to the remote sink.
    fn send_remote_wav(
        &self,
        prepared: &PreparedVoice,
        clip_id: ClipId,
        priority: Priority,
        caption: &Arc<str>,
        seq: u64,
        interrupt: bool,
    ) -> bool {
        let Some(sink) = self.remote_sink.as_ref() else {
            return false;
        };
        let (earcon, lead_in_ms) = if self.earcon_enabled {
            let kind = EarconKind::for_priority(priority);
            (Some(self.earcons.get(kind)), earcon_lead_in_ms(kind))
        } else {
            (None, 0)
        };
        let wav = build_remote_wav(earcon, EARCON_GAIN_RATIO, lead_in_ms, &prepared.pcm);
        let duration_ms = remote_wav_duration_ms(&wav, &prepared.pcm);
        let clip = RemoteAudioClip {
            seq,
            clip_id,
            priority,
            caption: Arc::clone(caption),
            duration_ms,
            interrupt,
            wav_bytes: Arc::from(wav),
        };
        match sink.try_send(RemoteAudioEvent::Clip(clip)) {
            Ok(()) => true,
            Err(err) => {
                tracing::warn!(
                    %err,
                    clip = clip_id.as_str(),
                    "failed to send remote audio clip; channel full or closed"
                );
                false
            }
        }
    }

    fn handle_play_system_clip(&mut self, clip: ClipId, force_local: bool) {
        if self.muted {
            return;
        }
        // Never let system confirmations interrupt active P0/P1 flight-safety alerts.
        if matches!(
            self.current_playing_priority(),
            Some(Priority::P0Critical | Priority::P1High)
        ) {
            tracing::debug!(
                clip = clip.as_str(),
                "skipping system clip while P0/P1 alert is playing"
            );
            return;
        }
        let (pack_id, variant) = match self.active_pack.as_ref() {
            Some(pack) => (pack.pack_id, pack.get_variant(clip, 0).cloned()),
            None => {
                tracing::warn!(clip = clip.as_str(), "system clip requested before pack load");
                return;
            }
        };
        let Some(prepared) = variant.as_ref().and_then(prepare_voice) else {
            tracing::warn!(
                clip = clip.as_str(),
                "system clip variant 0 missing or undecodable"
            );
            return;
        };
        let policy = clip.policy();
        let caption: Arc<str> = Arc::from(if pack_id == VoicePackId::ProNavEn {
            clip.caption_en()
        } else {
            policy.default_caption
        });
        if force_local && self.backend.is_none() {
            self.ensure_backend_for_important_audio();
        }
        let (play_local, _play_mic, play_remote) = self.system_clip_targets(force_local);
        let local_ok = play_local && self.backend.is_some();
        let remote_ok = play_remote && !self.muted && self.remote_sink.is_some();
        if !local_ok && !remote_ok {
            return;
        }
        if self.mic_enabled && !matches!(self.playback, PlaybackState::Idle) {
            // Never clobber an active public-mic broadcast's playback state or caption.
            if local_ok {
                if let Some(backend) = &self.backend {
                    append_pcm_to_sink(&backend.voice_sink, &prepared.pcm);
                }
            }
            if remote_ok {
                let seq = self.allocate_playback_seq();
                self.send_remote_wav(&prepared, clip, policy.priority, &caption, seq, true);
            }
            return;
        }
        // System clips are out-of-band confirmations: interrupt local/remote P2/P3 only,
        // never disturbing a live public-mic broadcast or active P0/P1 alert.
        self.clear_local_sinks();
        self.start_playback_inner(
            policy.priority,
            clip,
            caption,
            prepared,
            Instant::now(),
            play_local,
            false,
            false,
            play_remote,
            true,
        );
    }

    fn handle_audition(&mut self, pack: VoicePackId, clip: ClipId) {
        if self.muted {
            return;
        }
        // Never let settings auditions interrupt active P0/P1 flight-safety alerts.
        if matches!(
            self.current_playing_priority(),
            Some(Priority::P0Critical | Priority::P1High)
        ) {
            tracing::debug!(
                clip = clip.as_str(),
                "skipping audition while P0/P1 alert is playing"
            );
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

        let play_local = !self.local_output_suppressed;
        if play_local {
            self.ensure_backend_for_important_audio();
        }
        let local_ok = play_local && self.backend.is_some();
        let remote_ok = self.remote_sink.is_some();
        if !local_ok && !remote_ok {
            return;
        }

        let policy = clip.policy();
        let caption: Arc<str> = Arc::from(if pack == VoicePackId::ProNavEn {
            clip.caption_en()
        } else {
            policy.default_caption
        });

        if self.mic_enabled && !matches!(self.playback, PlaybackState::Idle) {
            // Never interrupt a live public-mic broadcast or wipe queued flight alerts on audition.
            if local_ok {
                if let Some(backend) = &self.backend {
                    append_pcm_to_sink(&backend.voice_sink, &prepared.pcm);
                }
            }
            if remote_ok {
                let seq = self.allocate_playback_seq();
                self.send_remote_wav(&prepared, clip, policy.priority, &caption, seq, false);
            }
            return;
        }
        // Never wipe queued flight alerts during audition.
        self.clear_local_sinks();
        self.start_playback_inner(
            policy.priority,
            clip,
            caption,
            prepared,
            Instant::now(),
            play_local, // play_local (honours local suppression)
            false,      // play_mic (never blast settings auditions into a public mic!)
            false,      // allow_mic
            remote_ok,  // play_remote
            false,      // audition must never emit a fake P0 interrupt
        );
    }

    fn handle_voice_request(&mut self, req: VoiceRequest) {
        if self.muted && !self.mic_enabled {
            return;
        }

        let now = Instant::now();
        let is_terminal = matches!(req.clip_id, ClipId::Crashed | ClipId::DitchedWater);

        // During initial load or a cross-language switch, never decode against a mismatched pack.
        // Queue requests matching the target language (preserving P0/P1 alerts); drop stale ones.
        if self.has_cross_lang_load_pending() {
            let matches_target = self.active_pack.is_none()
                || self
                    .target_pack
                    .is_some_and(|t| is_en_pack(t) == req.language.is_en());
            if matches_target {
                if is_terminal {
                    self.queue.clear_all();
                }
                self.queue.push(req, now);
            }
            self.publish_status();
            return;
        }

        let playing = match &self.playback {
            PlaybackState::Idle => None,
            PlaybackState::EarconLeadIn {
                priority, clip_id, ..
            }
            | PlaybackState::Speaking { priority, clip_id, .. } => Some((*priority, *clip_id)),
        };

        match should_preempt(playing, &req) {
            PreemptAction::PlayNow => match self.resolve_and_prepare(&req) {
                PrepareOutcome::Ready(prepared) => {
                    if is_terminal {
                        self.queue.clear_all();
                    }
                    let caption: Arc<str> = Arc::from(req.caption);
                    let interrupt = req.priority == Priority::P0Critical;
                    self.start_playback(
                        req.priority, req.clip_id, caption, prepared, now, interrupt,
                    );
                }
                PrepareOutcome::NoBackend => {
                    // Retain the request while backends recover instead of silently dropping it.
                    if is_terminal {
                        self.queue.clear_all();
                    }
                    self.queue.push(req, now);
                }
                PrepareOutcome::Unplayable => {}
            },
            PreemptAction::PreemptNow => match self.resolve_and_prepare(&req) {
                // Validate incoming audio and backend availability before clearing queue or
                // interrupting active playback so a missing/corrupt clip never silences alerts.
                PrepareOutcome::Ready(prepared) => {
                    if is_terminal {
                        self.queue.clear_all();
                    } else {
                        self.queue.prune_expired(now);
                    }
                    self.preempted_total += 1;
                    self.clear_sinks();
                    let caption: Arc<str> = Arc::from(req.caption);
                    self.start_playback(req.priority, req.clip_id, caption, prepared, now, true);
                }
                PrepareOutcome::NoBackend => {
                    if is_terminal {
                        self.queue.clear_all();
                    }
                    self.queue.push(req, now);
                }
                PrepareOutcome::Unplayable => {}
            },
            PreemptAction::Enqueue => {
                self.queue.push(req, now);
            }
            PreemptAction::DropDuplicate => {}
        }
        self.publish_status();
    }

    fn has_cross_lang_load_pending(&self) -> bool {
        self.pack_loading
            && match (&self.active_pack, self.target_pack) {
                (None, _) => true,
                (Some(active), Some(target)) => is_en_pack(active.pack_id) != is_en_pack(target),
                (Some(_), None) => false,
            }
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
        let start_idx = self.variants.next_index(clip_id, count);
        for offset in 0..count {
            let idx = (start_idx + offset) % count;
            if let Some(variant) = pack.get_variant(clip_id, idx) {
                if let Some(prepared) = prepare_voice(variant) {
                    return Some(prepared);
                }
            }
        }
        None
    }

    fn resolve_and_prepare(&mut self, req: &VoiceRequest) -> PrepareOutcome {
        let (play_local, play_mic, play_remote) = self.route_targets();
        if play_local && matches!(req.priority, Priority::P0Critical | Priority::P1High) {
            self.ensure_backend_for_important_audio();
        }
        if play_mic && self.mic_backend.is_none() {
            self.ensure_mic_backend_with_backoff();
        }
        let local_ready = play_local && self.backend.is_some();
        let mic_ready = play_mic && self.mic_backend.is_some();
        if !local_ready && !mic_ready && !play_remote {
            return PrepareOutcome::NoBackend;
        }
        if !req.spoken_tokens.is_empty() {
            if let Some(pcm) = self
                .active_pack
                .as_ref()
                .and_then(|p| p.concat_tokens(&req.spoken_tokens))
            {
                return PrepareOutcome::Ready(PreparedVoice {
                    duration: pcm.duration(),
                    pcm,
                });
            }
        }
        match self.resolve_playable_variant(req.clip_id) {
            Some(prepared) => PrepareOutcome::Ready(prepared),
            None => PrepareOutcome::Unplayable,
        }
    }

    fn dispatch_play_now(&mut self, req: VoiceRequest, now: Instant) -> bool {
        match self.resolve_and_prepare(&req) {
            PrepareOutcome::Ready(prepared) => {
                let caption: Arc<str> = Arc::from(req.caption);
                let interrupt = req.priority == Priority::P0Critical;
                self.start_playback(
                    req.priority, req.clip_id, caption, prepared, now, interrupt,
                );
                true
            }
            PrepareOutcome::NoBackend => {
                self.queue.push(req, now);
                false
            }
            PrepareOutcome::Unplayable => true,
        }
    }

    fn start_playback(
        &mut self,
        priority: Priority,
        clip_id: ClipId,
        caption: Arc<str>,
        prepared: PreparedVoice,
        now: Instant,
        interrupt: bool,
    ) {
        let (play_local, play_mic, play_remote) = self.route_targets();
        self.start_playback_inner(
            priority, clip_id, caption, prepared, now, play_local, play_mic, true, play_remote,
            interrupt,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn start_playback_inner(
        &mut self,
        priority: Priority,
        clip_id: ClipId,
        caption: Arc<str>,
        prepared: PreparedVoice,
        now: Instant,
        play_local: bool,
        play_mic: bool,
        allow_mic: bool,
        play_remote: bool,
        interrupt: bool,
    ) {
        let local_ok = play_local && self.backend.is_some();
        let mic_ok = play_mic && self.mic_backend.is_some();
        let remote_ok = play_remote && !self.muted && self.remote_sink.is_some();
        if !local_ok && !mic_ok && !remote_ok {
            return;
        }
        let seq = self.allocate_playback_seq();
        let remote_sent = if remote_ok {
            self.send_remote_wav(&prepared, clip_id, priority, &caption, seq, interrupt)
        } else {
            false
        };
        if !local_ok && !mic_ok && !remote_sent {
            return;
        }
        self.now_playing = None;

        // Play tiered zero-latency aviation cue (A1 Chime / B2 Alert / C1 Alarm).
        if self.earcon_enabled {
            let earcon = EarconKind::for_priority(priority);
            let earcon_pcm = self.earcons.get(earcon);
            if local_ok {
                if let Some(backend) = &self.backend {
                    backend.earcon_sink.clear();
                    backend.earcon_sink.append(earcon_pcm.to_samples_buffer());
                    backend.earcon_sink.play();
                }
            }
            if mic_ok {
                if let Some(backend) = &self.mic_backend {
                    backend.earcon_sink.clear();
                    backend.earcon_sink.append(earcon_pcm.to_samples_buffer());
                    backend.earcon_sink.play();
                }
            }
            let lead_in_ms = earcon_lead_in_ms(earcon);
            let deadline = now + Duration::from_millis(lead_in_ms);
            self.playback = PlaybackState::EarconLeadIn {
                priority,
                clip_id,
                caption,
                pending_voice: prepared,
                deadline,
                seq,
                play_local: local_ok,
                play_mic: mic_ok,
                allow_mic,
                play_remote: remote_sent,
                remote_lead_in_ms: lead_in_ms,
            };
            return;
        }

        let duration = prepared.duration;
        let played = self.play_prepared_voice_targets(prepared, local_ok, mic_ok);
        if played || remote_sent {
            self.begin_now_playing(seq, clip_id, priority, caption, duration, now);
            self.playback = PlaybackState::Speaking {
                priority,
                clip_id,
                deadline: now + duration + Duration::from_secs(3),
            };
        }
    }

    fn play_prepared_voice_targets(
        &self,
        prepared: PreparedVoice,
        play_local: bool,
        play_mic: bool,
    ) -> bool {
        let mut played = false;
        if play_local {
            if let Some(backend) = &self.backend {
                played |= append_pcm_to_sink(&backend.voice_sink, &prepared.pcm);
            }
        }
        if play_mic {
            if let Some(backend) = &self.mic_backend {
                played |= append_pcm_to_sink(&backend.voice_sink, &prepared.pcm);
            }
        }
        played
    }

    fn publish_status(&self) {
        let mut st = self.status.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pack) = &self.active_pack {
            st.active_pack = pack.pack_id;
            st.cache_ram_bytes = pack.total_ram_bytes() + self.earcons.ram_bytes();
            st.missing_clips_count = pack.missing_clips_count;
            st.missing_tokens_count = pack.missing_tokens_count;
        } else {
            st.cache_ram_bytes = self.earcons.ram_bytes();
            st.missing_clips_count = 0;
            st.missing_tokens_count = 0;
        }
        st.now_playing = self.now_playing.clone();
        st.pack_loading = self.pack_loading;
        st.pack_error = self.pack_error.clone();
        st.muted = self.muted;
        st.volume = self.volume;
        st.earcon_enabled = self.earcon_enabled;
        st.queued_count = self.queue.len();
        st.dropped_ttl_total = self.queue.dropped_ttl_total();
        st.dropped_overflow_total = self.queue.dropped_overflow_total();
        st.preempted_total = self.preempted_total;
        st.mic_broadcast_enabled = self.mic_enabled;
        st.mic_device_state = self.mic_device_state.clone();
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
            missing_tokens_count: 0,
            token_cache: Mutex::new(Vec::new()),
            token_cache_bytes: std::sync::atomic::AtomicUsize::new(0),
        })
    }

    fn test_engine(active_pack: Option<Arc<LoadedVoicePack>>, pack_loading: bool) -> AudioEngine {
        let (_, voice_rx) = bounded(4);
        let (_, cmd_rx) = bounded(4);
        let (_, shutdown_rx) = bounded(1);
        let (pack_tx, pack_rx) = bounded(4);
        let target_pack = active_pack.as_ref().map(|p| p.pack_id);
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
            mic_backend: None,
            mic_enabled: false,
            mic_device_name: None,
            mic_volume: 0.85,
            mic_device_state: AudioDeviceState::Unavailable {
                reason: Arc::from("disabled"),
            },
            queue: PriorityAudioQueue::new(),
            variants: VariantSelector::with_seed(1),
            playback: PlaybackState::Idle,
            remote_sink: None,
            local_output_suppressed: false,
            volume: 0.85,
            muted: false,
            earcon_enabled: true,
            pack_loading,
            target_pack,
            pack_error: None,
            pack_load_gen: 1,
            preempted_total: 0,
            now_playing: None,
            playback_seq: 0,
            pending_rebuild_at: None,
            pending_mic_rebuild_at: None,
            last_reconnect_attempt: Some(Instant::now()),
            last_mic_retry_attempt: Some(Instant::now()),
            mic_retry_streak: 0,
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
            language: tj_core::UiLanguage::ZhCn,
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
            deadline: Instant::now() + Duration::from_secs(5),
        };

        // Missing clip must not preempt.
        engine.handle_voice_request(req(ClipId::GpwsPullUp, Priority::P0Critical));
        assert!(matches!(
            engine.playback,
            PlaybackState::Speaking {
                priority: Priority::P2Normal,
                clip_id: ClipId::PostTakeoffGearUp,
                ..
            }
        ));
        assert_eq!(engine.preempted_total, 0);

        // Corrupt OGG clip must not preempt or emit an orphan earcon.
        engine.handle_voice_request(req(ClipId::StallRecover, Priority::P0Critical));
        assert!(matches!(
            engine.playback,
            PlaybackState::Speaking {
                priority: Priority::P2Normal,
                clip_id: ClipId::PostTakeoffGearUp,
                ..
            }
        ));
        assert_eq!(engine.preempted_total, 0);
    }

    #[test]
    fn drain_idle_queue_preserves_requests_when_no_backend_ready() {
        let mut clips = HashMap::new();
        clips.insert(ClipId::NavRem50km, vec![CachedVariant::Pcm(dummy_pcm())]);
        let mut engine = test_engine(Some(dummy_pack(VoicePackId::ProNav, clips)), false);
        engine.mic_enabled = true;
        engine.mic_device_name = Some("CABLE Input".to_string());
        engine.muted = true; // Only mic target desired, and mic_backend is None.

        let now = Instant::now();
        engine.queue.push(req(ClipId::NavRem50km, Priority::P3Low), now);
        engine.drain_idle_queue(now);
        assert_eq!(
            engine.queue.len(),
            1,
            "queued P2/P3 requests must not be popped and dropped while backend is unavailable"
        );
    }

    #[test]
    fn set_mic_device_retries_same_name_when_unavailable() {
        let mut engine = test_engine(None, false);
        engine.mic_enabled = true;
        engine.mic_device_name = Some("Nonexistent Virtual Cable Test Device".to_string());
        engine.mic_device_state = AudioDeviceState::Unavailable {
            reason: Arc::from("old_error"),
        };
        engine.handle_command(AudioCommand::SetMicBroadcastDevice(Some(
            "Nonexistent Virtual Cable Test Device".to_string(),
        )));
        assert_eq!(
            engine.mic_device_state,
            AudioDeviceState::Unavailable {
                reason: Arc::from("device_not_found"),
            }
        );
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
            caption: Arc::from("近地警告 · 立即拉起！"),
            pending_voice: PreparedVoice {
                pcm: dummy_pcm(),
                duration: Duration::from_millis(900),
            },
            deadline,
            seq: 1,
            play_local: true,
            play_mic: false,
            allow_mic: false,
            play_remote: false,
            remote_lead_in_ms: 0,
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

        // Speaking: stays while the voice sink has audio, finishes once it drains or backend dies,
        // and fires WatchdogTimeout if the stream hangs past the deadline.
        let speaking = PlaybackState::Speaking {
            priority: Priority::P1High,
            clip_id: ClipId::GpwsPullUp,
            deadline: now + Duration::from_secs(5),
        };
        assert_eq!(
            classify_tick(&speaking, now, true, false),
            TickPhase::Stay
        );
        assert_eq!(
            classify_tick(&speaking, now + Duration::from_secs(5), true, false),
            TickPhase::WatchdogTimeout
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

    #[test]
    fn now_playing_publishes_live_clip_and_clears_when_done() {
        // Backend None lets us drive the Speaking -> FinishVoice transition without WASAPI.
        let mut eng = test_engine(None, false);
        let now = Instant::now();

        // Starting a voice clip publishes the real caption, icon, duration and a fresh seq.
        eng.playback = PlaybackState::Speaking {
            priority: Priority::P0Critical,
            clip_id: ClipId::GpwsPullUp,
            deadline: now + Duration::from_secs(12),
        };
        eng.begin_now_playing(
            1,
            ClipId::GpwsPullUp,
            Priority::P0Critical,
            Arc::from("近地警告 · 立即拉起！"),
            Duration::from_millis(8_290),
            now,
        );
        eng.publish_status();
        let np = eng
            .status
            .lock()
            .unwrap()
            .now_playing
            .clone()
            .expect("now_playing must be published while speaking");
        assert_eq!(np.seq, 1);
        assert_eq!(np.clip_id, ClipId::GpwsPullUp);
        assert_eq!(&*np.caption, "近地警告 · 立即拉起！");
        assert_eq!(np.priority, Priority::P0Critical);
        assert_eq!(np.icon, icon_for_clip(ClipId::GpwsPullUp));
        assert_eq!(np.started_at, now);
        assert_eq!(np.duration, Duration::from_millis(8_290));

        // A second clip gets a monotonically increasing sequence.
        eng.begin_now_playing(
            2,
            ClipId::NavRem50km,
            Priority::P2Normal,
            Arc::from("50 公里"),
            Duration::from_secs(1),
            now,
        );
        eng.publish_status();
        assert_eq!(eng.status.lock().unwrap().now_playing.as_ref().unwrap().seq, 2);

        // The backend is gone, so the next tick finishes the voice and clears now_playing.
        eng.on_tick(now + Duration::from_millis(50));
        assert!(matches!(eng.playback, PlaybackState::Idle));
        assert!(
            eng.status.lock().unwrap().now_playing.is_none(),
            "finishing playback must clear the published now_playing"
        );

        // Interrupting the current clip also clears it immediately.
        eng.playback = PlaybackState::Speaking {
            priority: Priority::P1High,
            clip_id: ClipId::GpwsPullUp,
            deadline: now + Duration::from_secs(5),
        };
        eng.begin_now_playing(
            3,
            ClipId::GpwsPullUp,
            Priority::P1High,
            Arc::from("拉起"),
            Duration::from_secs(2),
            now,
        );
        eng.publish_status();
        assert!(eng.status.lock().unwrap().now_playing.is_some());
        eng.handle_command(AudioCommand::ClearQueue {
            interrupt_current: true,
        });
        assert!(eng.status.lock().unwrap().now_playing.is_none());
    }

    #[test]
    fn cross_language_pack_switch_keeps_target_lang_alerts_and_reverts_on_err() {
        let mut eng = test_engine(Some(dummy_pack(VoicePackId::ProNav, HashMap::new())), false);
        eng.queue
            .push(req(ClipId::NavRem50km, Priority::P2Normal), Instant::now());
        eng.handle_command(AudioCommand::SwitchPack(VoicePackId::ProNavEn));
        assert!(eng.pack_loading);
        assert_eq!(eng.target_pack, Some(VoicePackId::ProNavEn));
        assert!(eng.has_cross_lang_load_pending());
        assert_eq!(eng.queue.len(), 0, "cross-language switch must clear stale queue");

        // Stale old-language request is dropped; target-language P0 is queued and MUST survive on_tick.
        eng.handle_voice_request(req(ClipId::NavRem40km, Priority::P2Normal));
        assert_eq!(eng.queue.len(), 0);
        let mut en_p0 = req(ClipId::GpwsPullUp, Priority::P0Critical);
        en_p0.language = tj_core::UiLanguage::EnUs;
        eng.handle_voice_request(en_p0);
        eng.on_tick(Instant::now());
        assert_eq!(eng.queue.len(), 1, "drain_idle_queue must not pop during cross-lang load");
        assert!(eng.now_playing.is_none());

        // Failure reverts target_pack to resident pack and discards mismatched target-lang items.
        let fail_gen = eng.pack_load_gen;
        eng.handle_pack_loaded(fail_gen, Err("missing en manifest".into()));
        assert!(!eng.pack_loading);
        assert_eq!(eng.target_pack, Some(VoicePackId::ProNav));
        assert!(!eng.has_cross_lang_load_pending());
        assert_eq!(eng.queue.len(), 0);

        // Switching back to the already-active pack during an in-flight load cancels without clearing.
        eng.handle_command(AudioCommand::SwitchPack(VoicePackId::ProNavEn));
        eng.queue
            .push(req(ClipId::NavRem30km, Priority::P2Normal), Instant::now());
        let mut en_p1 = req(ClipId::NavUpcomingRidgeClimb, Priority::P1High);
        en_p1.language = tj_core::UiLanguage::EnUs;
        eng.handle_voice_request(en_p1);
        eng.handle_command(AudioCommand::SwitchPack(VoicePackId::ProNav));
        assert!(!eng.pack_loading);
        assert_eq!(eng.target_pack, Some(VoicePackId::ProNav));
        assert_eq!(eng.queue.len(), 1);

        // Successful cross-language swap keeps target-language requests and clears old-language ones.
        eng.handle_command(AudioCommand::SwitchPack(VoicePackId::ProNavEn));
        let mut en_p0_ok = req(ClipId::GpwsPullUp, Priority::P0Critical);
        en_p0_ok.language = tj_core::UiLanguage::EnUs;
        eng.handle_voice_request(en_p0_ok);
        let ok_gen = eng.pack_load_gen;
        eng.handle_pack_loaded(ok_gen, Ok(dummy_pack(VoicePackId::ProNavEn, HashMap::new())));
        assert_eq!(eng.active_pack.as_ref().unwrap().pack_id, VoicePackId::ProNavEn);
        assert_eq!(eng.target_pack, Some(VoicePackId::ProNavEn));
        // With no audio backend ready, drain_idle_queue retains the target-language P0 alert
        // instead of popping and discarding it.
        assert_eq!(eng.queue.len(), 1);
    }

    #[test]
    fn drain_idle_queue_advances_past_unplayable_head_and_ram_includes_token_cache() {
        // Cold-start (active_pack == None) requests must survive on_tick until initial load completes.
        let mut cold = test_engine(None, true);
        cold.handle_voice_request(req(ClipId::GpwsPullUp, Priority::P0Critical));
        cold.on_tick(Instant::now());
        assert_eq!(cold.queue.len(), 1);
        // Token cache populated via concat_tokens updates total_ram_bytes without locking.
        let mut tokens = HashMap::new();
        tokens.insert(
            tj_core::SpeechToken::new("spd_300"),
            CachedVariant::Pcm(dummy_pcm()),
        );
        let pack = Arc::new(LoadedVoicePack {
            pack_id: VoicePackId::ProNav,
            manifest: dummy_pack(VoicePackId::ProNav, HashMap::new()).manifest.clone(),
            clips: HashMap::new(),
            tokens,
            ram_bytes: 0,
            missing_clips_count: 0,
            missing_tokens_count: 0,
            token_cache: Mutex::new(Vec::new()),
            token_cache_bytes: std::sync::atomic::AtomicUsize::new(0),
        });
        let base_ram = pack.total_ram_bytes();
        assert!(pack.concat_tokens(&[tj_core::SpeechToken::new("spd_300")]).is_some());
        assert!(pack.total_ram_bytes() > base_ram);

        // When no backend is ready, queued requests are preserved instead of discarded.
        let mut eng = test_engine(Some(pack), false);
        eng.queue
            .push(req(ClipId::NavRem50km, Priority::P2Normal), Instant::now());
        eng.queue
            .push(req(ClipId::NavRem40km, Priority::P2Normal), Instant::now());
        eng.drain_idle_queue(Instant::now());
        assert_eq!(
            eng.queue.len(),
            2,
            "queued requests must survive while audio backend is unavailable"
        );
    }

    #[test]
    fn mic_broadcast_routing_and_device_guards_are_independent_of_local_mute() {
        assert_eq!(should_route_audio(false, false), (true, false));
        assert_eq!(should_route_audio(true, false), (false, false));
        assert_eq!(should_route_audio(false, true), (true, true));
        assert_eq!(should_route_audio(true, true), (false, true));

        assert!(is_virtual_device_name("CABLE Input (VB-Audio Virtual Cable)"));
        assert!(is_virtual_device_name("VoiceMeeter Input (VB-Audio Voicemeeter VAIO)"));
        assert!(!is_virtual_device_name("Realtek Digital Output"));

        assert!(matches_default_device(
            "Speakers (Realtek)",
            Some("speakers (realtek)")
        ));
        assert!(!matches_default_device(
            "CABLE Input",
            Some("Speakers (Realtek)")
        ));
        assert!(!matches_default_device("   ", Some("   ")));

        // Local mute must NOT clear the queue while public mic broadcast is enabled.
        let mut eng = test_engine(Some(dummy_pack(VoicePackId::ProNav, HashMap::new())), false);
        eng.mic_enabled = true;
        eng.queue
            .push(req(ClipId::NavRem50km, Priority::P2Normal), Instant::now());
        eng.handle_command(AudioCommand::SetMuted(true));
        assert!(eng.muted);
        assert!(eng.mic_enabled);
        assert_eq!(
            eng.queue.len(),
            1,
            "muting local speakers must keep queued requests for active public mic broadcast"
        );

        // Turning off mic broadcast while locally muted clears the queue and updates status.
        eng.handle_command(AudioCommand::SetMicBroadcastEnabled(false));
        assert!(!eng.mic_enabled);
        assert_eq!(eng.queue.len(), 0);
        assert!(!eng.status.lock().unwrap().mic_broadcast_enabled);
    }

    #[test]
    fn play_now_queues_request_when_no_backend_ready() {
        let mut clips = HashMap::new();
        clips.insert(ClipId::GpwsPullUp, vec![CachedVariant::Pcm(dummy_pcm())]);
        clips.insert(ClipId::NavRem50km, vec![CachedVariant::Pcm(dummy_pcm())]);
        let mut eng = test_engine(Some(dummy_pack(VoicePackId::ProNav, clips)), false);
        eng.muted = true;
        eng.mic_enabled = true;
        eng.mic_device_name = Some("CABLE Input".to_string());
        // Both local (muted) and mic (backend None in retry cooldown) are unavailable.
        eng.handle_voice_request(req(ClipId::NavRem50km, Priority::P3Low));
        eng.handle_voice_request(req(ClipId::GpwsPullUp, Priority::P0Critical));
        assert_eq!(
            eng.queue.len(),
            2,
            "Idle requests must be retained in queue when no backend is ready"
        );
        // Terminal crash alert clears stale items and retains the terminal alert itself.
        eng.handle_voice_request(req(ClipId::Crashed, Priority::P0Critical));
        assert_eq!(eng.queue.len(), 1);
        assert_eq!(eng.queue.pop_next_valid(Instant::now()).unwrap().clip_id, ClipId::Crashed);
    }

    #[test]
    fn prepare_voice_rejects_corrupt_ogg_through_bounded_decode() {
        let corrupt = CachedVariant::CompressedOgg(Arc::from(b"OggS-truncated".as_slice()));
        assert!(prepare_voice(&corrupt).is_none());
    }

    fn pcm_clip(rate: u32, channels: u16, samples: Vec<f32>) -> PcmClip {
        PcmClip {
            channels,
            sample_rate: rate,
            samples: Arc::from(samples),
        }
    }

    fn wav_data_len(wav: &[u8]) -> usize {
        u32::from_le_bytes([wav[40], wav[41], wav[42], wav[43]]) as usize
    }

    #[test]
    fn routing_truth_table_covers_mute_suppression_mic_and_remote() {
        for muted in [false, true] {
            for mic in [false, true] {
                for suppressed in [false, true] {
                    for remote in [false, true] {
                        let (play_local, play_mic, play_remote) =
                            route_targets_pure(muted, mic, suppressed, remote);
                        assert_eq!(
                            play_local,
                            !muted && !suppressed,
                            "local muted={muted} suppressed={suppressed}"
                        );
                        assert_eq!(play_mic, mic, "mic muted={muted}");
                        assert_eq!(
                            play_remote,
                            !muted && remote,
                            "remote muted={muted} sink={remote}"
                        );
                    }
                }
            }
        }

        let mut eng = test_engine(None, false);
        eng.mic_enabled = true;
        eng.local_output_suppressed = true;
        eng.remote_sink = Some(bounded(1).0);
        assert_eq!(eng.route_targets(), (false, true, true));
        eng.muted = true;
        assert_eq!(eng.route_targets(), (false, true, false));
    }

    #[test]
    fn remote_sink_plays_and_drives_now_playing_when_backend_absent_and_suppressed() {
        let clips = HashMap::from([(
            ClipId::NavRem50km,
            vec![CachedVariant::Pcm(pcm_clip(24_000, 1, vec![0.2; 2400]))],
        )]);
        let mut eng = test_engine(Some(dummy_pack(VoicePackId::ProNav, clips)), false);
        let (tx, rx) = bounded(8);
        eng.handle_command(AudioCommand::SetRemoteRouting {
            remote_sink: Some(tx),
            local_suppressed: true,
        });

        assert!(matches!(
            eng.resolve_and_prepare(&req(ClipId::NavRem50km, Priority::P2Normal)),
            PrepareOutcome::Ready(_)
        ));

        let mut voice = req(ClipId::NavRem50km, Priority::P2Normal);
        voice.caption = "剩余 50 公里".to_string();
        eng.handle_voice_request(voice);
        assert!(
            matches!(
                eng.playback,
                PlaybackState::EarconLeadIn {
                    play_local: false,
                    play_remote: true,
                    ..
                }
            ),
            "remote-only playback must enter earcon lead-in even without local backend"
        );

        let ev = rx.try_recv().expect("remote clip emitted on playback start");
        let RemoteAudioEvent::Clip(clip) = ev else {
            panic!("expected RemoteAudioEvent::Clip");
        };
        assert_eq!(clip.seq, 1);
        assert_eq!(clip.clip_id, ClipId::NavRem50km);
        assert_eq!(clip.priority, Priority::P2Normal);
        assert_eq!(&*clip.caption, "剩余 50 公里");
        assert!(!clip.interrupt);
        assert_eq!(&clip.wav_bytes[0..4], b"RIFF");
        assert_eq!(&clip.wav_bytes[8..12], b"WAVE");
        // 120 ms lead-in (2880 frames @ 24 kHz) + 100 ms voice (2400 frames), mono.
        assert_eq!(wav_data_len(&clip.wav_bytes), 5280 * 2);
        assert_eq!(clip.duration_ms, 220);

        let after_lead_in = Instant::now() + Duration::from_millis(300);
        eng.on_tick(after_lead_in);
        let np = eng.now_playing.clone().expect("now_playing must be published");
        assert_eq!(np.seq, clip.seq, "now_playing seq must match remote clip seq");
        assert_eq!(np.duration, Duration::from_millis(220));
        assert!(matches!(eng.playback, PlaybackState::Speaking { .. }));

        // Stays speaking until the nominal duration elapses, then advances to Idle.
        let mid = np.started_at + Duration::from_millis(50);
        eng.on_tick(mid);
        assert!(matches!(eng.playback, PlaybackState::Speaking { .. }));
        eng.on_tick(np.started_at + np.duration + Duration::from_millis(1));
        assert!(matches!(eng.playback, PlaybackState::Idle));
        assert!(eng.now_playing.is_none());
    }

    #[test]
    fn remote_sink_receives_dynamic_tokens_and_audition() {
        let token = tj_core::SpeechToken::new("spd_300");
        let tokens = HashMap::from([(
            token.clone(),
            CachedVariant::Pcm(pcm_clip(24_000, 1, vec![0.1; 480])),
        )]);
        let clips = HashMap::from([(
            ClipId::AuditionSample,
            vec![CachedVariant::Pcm(pcm_clip(24_000, 1, vec![0.1; 240]))],
        )]);
        let mut pack = dummy_pack(VoicePackId::ProNav, clips);
        // dummy_pack returns Arc; rebuild with tokens included.
        let mut inner = Arc::try_unwrap(pack).expect("unique dummy pack");
        inner.tokens = tokens;
        pack = Arc::new(inner);

        let mut eng = test_engine(Some(pack), false);
        eng.earcon_enabled = false;
        let (tx, rx) = bounded(8);
        eng.remote_sink = Some(tx);
        eng.local_output_suppressed = true;

        let mut voice = req(ClipId::NavRem50km, Priority::P3Low);
        voice.caption = "速度 300".to_string();
        voice.spoken_tokens.push(token);
        eng.handle_voice_request(voice);

        let RemoteAudioEvent::Clip(first) = rx.try_recv().expect("token splice sent to remote sink")
        else {
            panic!("expected Clip");
        };
        assert_eq!(first.seq, 1);
        assert_eq!(first.clip_id, ClipId::NavRem50km);
        assert_eq!(first.priority, Priority::P3Low);
        assert_eq!(&*first.caption, "速度 300");
        assert_eq!(wav_data_len(&first.wav_bytes), 480 * 2);
        assert_eq!(first.duration_ms, 20);
        assert!(matches!(eng.playback, PlaybackState::Speaking { .. }));

        eng.handle_command(AudioCommand::AuditionClip {
            pack: VoicePackId::ProNav,
            clip: ClipId::AuditionSample,
        });
        let RemoteAudioEvent::Clip(second) = rx.try_recv().expect("audition sent to remote sink")
        else {
            panic!("expected Clip");
        };
        assert_eq!(second.seq, 2);
        assert_eq!(second.clip_id, ClipId::AuditionSample);
        assert_eq!(second.priority, Priority::P2Normal);
        assert_eq!(&*second.caption, ClipId::AuditionSample.policy().default_caption);
        assert_eq!(wav_data_len(&second.wav_bytes), 240 * 2);
        assert_eq!(second.duration_ms, 10);
        assert!(!second.interrupt);
        assert_eq!(
            eng.now_playing.as_ref().map(|np| np.seq),
            Some(2),
            "audition must publish now_playing with the same seq"
        );
    }

    #[test]
    fn play_system_clip_uses_variant_zero_and_honours_force_local_and_mute() {
        let connected = ClipId::MobileNavConnected;
        let clips = HashMap::from([(
            connected,
            vec![
                CachedVariant::Pcm(pcm_clip(24_000, 1, vec![0.1; 240])),
                CachedVariant::Pcm(pcm_clip(24_000, 1, vec![0.1; 2400])),
            ],
        )]);
        let mut eng = test_engine(Some(dummy_pack(VoicePackId::ProNav, clips)), false);
        eng.earcon_enabled = false;
        let (tx, rx) = bounded(8);
        eng.remote_sink = Some(tx);
        eng.local_output_suppressed = true;

        // force_local=false follows remote routing even with PC local suppressed and no backend.
        assert_eq!(eng.system_clip_targets(false), (false, false, true));
        // force_local=true bypasses local suppression and never routes to the remote sink.
        assert_eq!(eng.system_clip_targets(true), (true, false, false));

        // Even with public mic broadcast enabled, system confirmation clips never route to mic.
        eng.mic_enabled = true;
        assert_eq!(eng.system_clip_targets(false), (false, false, true));
        assert_eq!(eng.system_clip_targets(true), (true, false, false));
        eng.mic_enabled = false;

        eng.handle_command(AudioCommand::PlaySystemClip {
            clip: connected,
            force_local: false,
        });
        let RemoteAudioEvent::Clip(clip) = rx.try_recv().expect("system clip sent to remote sink")
        else {
            panic!("expected Clip");
        };
        assert_eq!(clip.seq, 1);
        assert_eq!(clip.clip_id, connected);
        assert_eq!(clip.priority, connected.policy().priority);
        assert_eq!(&*clip.caption, connected.policy().default_caption);
        assert_eq!(wav_data_len(&clip.wav_bytes), 240 * 2, "must use variant 0");
        assert_eq!(clip.duration_ms, 10);
        assert!(clip.interrupt, "system confirmation clips must interrupt on phone");

        // force_local with no local backend cannot play locally, must not leak to remote,
        // and must NOT disturb the active playback state.
        let prev_seq = eng.now_playing.as_ref().map(|n| n.seq);
        eng.handle_command(AudioCommand::PlaySystemClip {
            clip: connected,
            force_local: true,
        });
        assert!(rx.try_recv().is_err());
        assert!(matches!(eng.playback, PlaybackState::Speaking { .. }));
        assert_eq!(eng.now_playing.as_ref().map(|n| n.seq), prev_seq);

        // Reset to Idle and confirm muted clears remote playback and blocks system clips entirely.
        eng.playback = PlaybackState::Idle;
        eng.now_playing = None;
        eng.handle_command(AudioCommand::SetMuted(true));
        assert!(matches!(
            rx.try_recv(),
            Ok(RemoteAudioEvent::Clear { hard: true })
        ));
        eng.handle_command(AudioCommand::PlaySystemClip {
            clip: connected,
            force_local: false,
        });
        assert!(rx.try_recv().is_err());
        assert!(matches!(eng.playback, PlaybackState::Idle));
    }

    #[test]
    fn remote_clip_marks_p0_preemption_as_interrupt() {
        let clips = HashMap::from([
            (
                ClipId::NavRem50km,
                vec![CachedVariant::Pcm(pcm_clip(24_000, 1, vec![0.2; 2400]))],
            ),
            (
                ClipId::GpwsPullUp,
                vec![CachedVariant::Pcm(pcm_clip(24_000, 1, vec![0.3; 2400]))],
            ),
        ]);
        let mut eng = test_engine(Some(dummy_pack(VoicePackId::ProNav, clips)), false);
        eng.earcon_enabled = false;
        let (tx, rx) = bounded(8);
        eng.remote_sink = Some(tx);
        eng.local_output_suppressed = true;

        eng.handle_voice_request(req(ClipId::NavRem50km, Priority::P2Normal));
        let RemoteAudioEvent::Clip(first) = rx.try_recv().expect("first clip sent") else {
            panic!("expected Clip");
        };
        assert_eq!(first.seq, 1);
        assert!(!first.interrupt);

        eng.handle_voice_request(req(ClipId::GpwsPullUp, Priority::P0Critical));
        let RemoteAudioEvent::Clip(second) = rx.try_recv().expect("preempting clip sent") else {
            panic!("expected Clip");
        };
        assert_eq!(second.seq, 2);
        assert_eq!(second.clip_id, ClipId::GpwsPullUp);
        assert_eq!(second.priority, Priority::P0Critical);
        assert!(second.interrupt, "P0 preemption must interrupt phone playback");
    }

    #[test]
    fn local_output_suppression_preserves_mic_and_mute_state() {
        let mut eng = test_engine(None, false);
        eng.mic_enabled = true;
        eng.handle_command(AudioCommand::SetRemoteRouting {
            remote_sink: None,
            local_suppressed: true,
        });
        assert!(eng.local_output_suppressed);
        assert!(!eng.muted, "suppression must not change user mute state");
        assert!(eng.mic_enabled, "suppression must not disable mic broadcast");
        assert_eq!(eng.route_targets(), (false, true, false));
        let st = eng.status.lock().unwrap().clone();
        assert!(!st.muted);
        assert!(st.mic_broadcast_enabled);

        // With no remote sink and unavailable mic backend, local playback is not dispatched/dropped.
        eng.handle_voice_request(req(ClipId::NavRem50km, Priority::P2Normal));
        assert_eq!(eng.queue.len(), 1);

        // Muted engine ignores remote sink for playback.
        let clips = HashMap::from([(
            ClipId::NavRem50km,
            vec![CachedVariant::Pcm(pcm_clip(24_000, 1, vec![0.2; 240]))],
        )]);
        let mut muted = test_engine(Some(dummy_pack(VoicePackId::ProNav, clips)), false);
        let (tx, rx) = bounded(4);
        muted.remote_sink = Some(tx);
        muted.muted = true;
        assert!(matches!(
            muted.resolve_and_prepare(&req(ClipId::NavRem50km, Priority::P2Normal)),
            PrepareOutcome::NoBackend
        ));
        muted.handle_voice_request(req(ClipId::NavRem50km, Priority::P2Normal));
        assert!(rx.try_recv().is_err());
        assert!(matches!(muted.playback, PlaybackState::Idle));
    }

    #[test]
    fn system_clip_and_audition_never_interrupt_active_p0_or_clear_queue() {
        let clips = HashMap::from([
            (
                ClipId::GpwsPullUp,
                vec![CachedVariant::Pcm(pcm_clip(24_000, 1, vec![0.3; 2400]))],
            ),
            (
                ClipId::MobileNavConnected,
                vec![CachedVariant::Pcm(pcm_clip(24_000, 1, vec![0.1; 240]))],
            ),
            (
                ClipId::NavRem50km,
                vec![CachedVariant::Pcm(pcm_clip(24_000, 1, vec![0.1; 240]))],
            ),
        ]);
        let mut eng = test_engine(Some(dummy_pack(VoicePackId::ProNav, clips)), false);
        eng.earcon_enabled = false;
        let (tx, rx) = bounded(8);
        eng.remote_sink = Some(tx);
        eng.local_output_suppressed = true;

        // Start active P0 alert.
        eng.handle_voice_request(req(ClipId::GpwsPullUp, Priority::P0Critical));
        let RemoteAudioEvent::Clip(p0) = rx.try_recv().unwrap() else {
            panic!("expected P0 Clip");
        };
        assert_eq!(p0.clip_id, ClipId::GpwsPullUp);

        // System clip and P0 audition must be skipped while P0 plays.
        eng.handle_command(AudioCommand::PlaySystemClip {
            clip: ClipId::MobileNavConnected,
            force_local: false,
        });
        eng.handle_command(AudioCommand::AuditionClip {
            pack: VoicePackId::ProNav,
            clip: ClipId::GpwsPullUp,
        });
        assert!(rx.try_recv().is_err());

        // ClearQueue hard emits RemoteAudioEvent::Clear { hard: true }.
        eng.handle_command(AudioCommand::ClearQueue {
            interrupt_current: true,
        });
        assert!(matches!(
            rx.try_recv(),
            Ok(RemoteAudioEvent::Clear { hard: true })
        ));

        // Auditioning a P0 clip while idle never emits interrupt=true and does not wipe queue.
        eng.playback = PlaybackState::Idle;
        eng.queue.push(req(ClipId::NavRem50km, Priority::P2Normal), Instant::now());
        eng.handle_command(AudioCommand::AuditionClip {
            pack: VoicePackId::ProNav,
            clip: ClipId::GpwsPullUp,
        });
        let RemoteAudioEvent::Clip(aud) = rx.try_recv().unwrap() else {
            panic!("expected audition Clip");
        };
        assert!(!aud.interrupt, "audition must never emit interrupt=true");
        assert_eq!(eng.queue.len(), 1, "audition must preserve queued flight alerts");
    }

    #[test]
    fn set_muted_clears_remote_sink_and_blocks_lead_in_to_speaking_with_mic_enabled() {
        let clips = HashMap::from([(
            ClipId::NavRem50km,
            vec![CachedVariant::Pcm(pcm_clip(24_000, 1, vec![0.2; 2400]))],
        )]);
        let mut eng = test_engine(Some(dummy_pack(VoicePackId::ProNav, clips)), false);
        eng.mic_enabled = true;
        let (tx, rx) = bounded(8);
        eng.handle_command(AudioCommand::SetRemoteRouting {
            remote_sink: Some(tx),
            local_suppressed: true,
        });

        eng.handle_voice_request(req(ClipId::NavRem50km, Priority::P2Normal));
        assert!(matches!(
            eng.playback,
            PlaybackState::EarconLeadIn {
                play_local: false,
                play_mic: false,
                play_remote: true,
                ..
            }
        ));
        assert!(matches!(rx.try_recv(), Ok(RemoteAudioEvent::Clip(_))));

        eng.handle_command(AudioCommand::SetMuted(true));
        assert!(
            matches!(rx.try_recv(), Ok(RemoteAudioEvent::Clear { hard: true })),
            "SetMuted(true) must clear phone remote playback"
        );

        // Advance past the earcon lead-in deadline; muted state must block remote Speaking.
        eng.on_tick(Instant::now() + Duration::from_millis(500));
        assert!(
            matches!(eng.playback, PlaybackState::Idle),
            "muted engine must not transition phone-only EarconLeadIn to Speaking"
        );
        assert!(eng.now_playing.is_none());
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn set_remote_routing_clears_old_sink_when_replaced_or_detached() {
        let mut eng = test_engine(None, false);
        let (tx1, rx1) = bounded(4);
        let (tx2, rx2) = bounded(4);
        let tx2_clone = tx2.clone();

        eng.handle_command(AudioCommand::SetRemoteRouting {
            remote_sink: Some(tx1),
            local_suppressed: true,
        });
        assert!(rx1.try_recv().is_err());

        // Replacing with a distinct channel clears the old channel only.
        eng.handle_command(AudioCommand::SetRemoteRouting {
            remote_sink: Some(tx2),
            local_suppressed: true,
        });
        assert!(
            matches!(rx1.try_recv(), Ok(RemoteAudioEvent::Clear { hard: true })),
            "replacing remote_sink must clear the previous remote sink"
        );
        assert!(rx2.try_recv().is_err());

        // Re-sending a clone of the same channel must not emit a spurious Clear.
        eng.handle_command(AudioCommand::SetRemoteRouting {
            remote_sink: Some(tx2_clone),
            local_suppressed: true,
        });
        assert!(rx2.try_recv().is_err());

        // Switching Phone -> PC (None) clears the old remote sink.
        eng.handle_command(AudioCommand::SetRemoteRouting {
            remote_sink: None,
            local_suppressed: false,
        });
        assert!(
            matches!(rx2.try_recv(), Ok(RemoteAudioEvent::Clear { hard: true })),
            "detaching remote_sink must send Clear {{ hard: true }} on the old channel"
        );
    }

    #[test]
    fn detaching_remote_sink_during_p0_resets_priority_for_system_clip() {
        let clips = HashMap::from([
            (
                ClipId::GpwsPullUp,
                vec![CachedVariant::Pcm(pcm_clip(24_000, 1, vec![0.3; 2400]))],
            ),
            (
                ClipId::MobileNavDisconnected,
                vec![CachedVariant::Pcm(pcm_clip(24_000, 1, vec![0.1; 240]))],
            ),
        ]);
        let mut eng = test_engine(Some(dummy_pack(VoicePackId::ProNav, clips)), false);
        let (tx, rx) = bounded(8);
        eng.handle_command(AudioCommand::SetRemoteRouting {
            remote_sink: Some(tx),
            local_suppressed: true,
        });

        // Phone-only P0 alert in EarconLeadIn.
        eng.handle_voice_request(req(ClipId::GpwsPullUp, Priority::P0Critical));
        assert!(matches!(
            eng.playback,
            PlaybackState::EarconLeadIn {
                priority: Priority::P0Critical,
                play_local: false,
                play_mic: false,
                play_remote: true,
                ..
            }
        ));
        assert!(matches!(rx.try_recv(), Ok(RemoteAudioEvent::Clip(_))));

        // Detaching remote_sink clears the old phone sink and drops active P0 priority.
        eng.handle_command(AudioCommand::SetRemoteRouting {
            remote_sink: None,
            local_suppressed: false,
        });
        assert!(matches!(
            rx.try_recv(),
            Ok(RemoteAudioEvent::Clear { hard: true })
        ));
        assert!(
            matches!(eng.playback, PlaybackState::Idle),
            "detaching phone-only EarconLeadIn must reset playback to Idle"
        );
        assert!(eng.now_playing.is_none());
        assert_eq!(eng.current_playing_priority(), None);

        // Phone-only P0 alert in Speaking also resets cleanly on detach.
        let (tx_sp, rx_sp) = bounded(8);
        eng.earcon_enabled = false;
        eng.handle_command(AudioCommand::SetRemoteRouting {
            remote_sink: Some(tx_sp),
            local_suppressed: true,
        });
        eng.handle_voice_request(req(ClipId::GpwsPullUp, Priority::P0Critical));
        assert!(matches!(
            eng.playback,
            PlaybackState::Speaking {
                priority: Priority::P0Critical,
                ..
            }
        ));
        assert!(matches!(rx_sp.try_recv(), Ok(RemoteAudioEvent::Clip(_))));
        eng.handle_command(AudioCommand::SetRemoteRouting {
            remote_sink: None,
            local_suppressed: false,
        });
        assert!(matches!(
            rx_sp.try_recv(),
            Ok(RemoteAudioEvent::Clear { hard: true })
        ));
        assert!(
            matches!(eng.playback, PlaybackState::Idle),
            "detaching phone-only Speaking must reset playback to Idle"
        );
        assert!(eng.now_playing.is_none());
        assert_eq!(eng.current_playing_priority(), None);

        // Subsequent MobileNavDisconnected is no longer blocked by stale P0 priority.
        // Verify force_local=true does not touch remote or stall on stale state, and
        // confirm end-to-end dispatch via a fresh remote sink.
        eng.handle_command(AudioCommand::PlaySystemClip {
            clip: ClipId::MobileNavDisconnected,
            force_local: true,
        });
        let (tx_sys, rx_sys) = bounded(4);
        eng.handle_command(AudioCommand::SetRemoteRouting {
            remote_sink: Some(tx_sys),
            local_suppressed: true,
        });
        eng.handle_command(AudioCommand::PlaySystemClip {
            clip: ClipId::MobileNavDisconnected,
            force_local: false,
        });
        let RemoteAudioEvent::Clip(sys) = rx_sys
            .try_recv()
            .expect("MobileNavDisconnected must not be swallowed after detach")
        else {
            panic!("expected Clip");
        };
        assert_eq!(sys.clip_id, ClipId::MobileNavDisconnected);
        assert!(sys.interrupt);
    }

    #[test]
    fn play_system_clip_with_mic_enabled_preserves_active_p2_p3_broadcast() {
        let clips = HashMap::from([
            (
                ClipId::NavRem50km,
                vec![CachedVariant::Pcm(pcm_clip(24_000, 1, vec![0.2; 2400]))],
            ),
            (
                ClipId::MobileNavConnected,
                vec![CachedVariant::Pcm(pcm_clip(24_000, 1, vec![0.1; 240]))],
            ),
        ]);
        let mut eng = test_engine(Some(dummy_pack(VoicePackId::ProNav, clips)), false);
        eng.earcon_enabled = false;
        eng.mic_enabled = true;
        let (tx, rx) = bounded(8);
        eng.handle_command(AudioCommand::SetRemoteRouting {
            remote_sink: Some(tx),
            local_suppressed: true,
        });

        // Start an active P2 broadcast.
        eng.handle_voice_request(req(ClipId::NavRem50km, Priority::P2Normal));
        let RemoteAudioEvent::Clip(first) = rx.try_recv().expect("broadcast clip sent") else {
            panic!("expected Clip");
        };
        assert_eq!(first.clip_id, ClipId::NavRem50km);
        let orig_np = eng.now_playing.clone().expect("now_playing set");

        // Out-of-band system confirmation sends to remote with interrupt=true,
        // without overwriting playback state or now_playing.
        eng.handle_command(AudioCommand::PlaySystemClip {
            clip: ClipId::MobileNavConnected,
            force_local: false,
        });
        let RemoteAudioEvent::Clip(sys) = rx.try_recv().expect("system clip sent to remote") else {
            panic!("expected Clip");
        };
        assert_eq!(sys.clip_id, ClipId::MobileNavConnected);
        assert_eq!(sys.seq, orig_np.seq + 1);
        assert!(sys.interrupt);
        assert!(matches!(
            eng.playback,
            PlaybackState::Speaking {
                priority: Priority::P2Normal,
                clip_id: ClipId::NavRem50km,
                ..
            }
        ));
        let after_np = eng.now_playing.as_ref().expect("now_playing preserved");
        assert_eq!(after_np.seq, orig_np.seq);
        assert_eq!(after_np.clip_id, orig_np.clip_id);
        assert_eq!(after_np.priority, orig_np.priority);

        // Also verify EarconLeadIn (P3Low) is preserved without clobbering now_playing.
        eng.playback = PlaybackState::Idle;
        eng.now_playing = None;
        eng.earcon_enabled = true;
        eng.handle_voice_request(req(ClipId::NavRem50km, Priority::P3Low));
        assert!(matches!(rx.try_recv(), Ok(RemoteAudioEvent::Clip(_))));
        assert!(matches!(
            eng.playback,
            PlaybackState::EarconLeadIn {
                priority: Priority::P3Low,
                clip_id: ClipId::NavRem50km,
                ..
            }
        ));
        eng.handle_command(AudioCommand::PlaySystemClip {
            clip: ClipId::MobileNavConnected,
            force_local: false,
        });
        let RemoteAudioEvent::Clip(sys2) = rx.try_recv().expect("system clip sent during lead-in")
        else {
            panic!("expected Clip");
        };
        assert_eq!(sys2.clip_id, ClipId::MobileNavConnected);
        assert!(sys2.interrupt);
        assert!(matches!(
            eng.playback,
            PlaybackState::EarconLeadIn {
                priority: Priority::P3Low,
                clip_id: ClipId::NavRem50km,
                ..
            }
        ));
        assert!(eng.now_playing.is_none());
    }
}
