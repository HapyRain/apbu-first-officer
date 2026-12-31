use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tj_core::{AlertIconKind, ClipId, Priority, VoicePackId, VoiceRequest};

/// Unified voice output boundary used by `tj-core` (engine thread) and `tj-app` (UI/shell threads).
pub trait VoiceOutput: Send + Sync {
    /// Enqueue a speech request without blocking the caller.
    fn enqueue(&self, req: VoiceRequest);

    /// Send a runtime control command (volume, mute, pack switch, audition, earcons, shutdown).
    fn send_command(&self, cmd: AudioCommand);

    /// Snapshot current audio engine health and diagnostics.
    fn status(&self) -> AudioStatus;

    /// Returns `true` for the `--no-audio` null backend so UI/config can stay honest.
    fn is_null(&self) -> bool {
        false
    }

    /// Gracefully stop the audio thread and release device notifications.
    fn shutdown(&self) {
        self.send_command(AudioCommand::Shutdown);
    }
}

/// Discovered audio render endpoint for optional public mic broadcast selection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputDeviceInfo {
    pub name: String,
    pub is_default: bool,
    /// True when the device name suggests a virtual audio cable / mixer (`CABLE`, `Virtual`, etc.).
    pub is_virtual_hint: bool,
}

/// Encoded voice clip routed from the desktop audio engine to the mobile navigator.
#[derive(Debug, Clone)]
pub struct RemoteAudioClip {
    pub seq: u64,
    pub clip_id: ClipId,
    pub priority: Priority,
    pub caption: Arc<str>,
    pub duration_ms: u64,
    pub interrupt: bool,
    pub wav_bytes: Arc<[u8]>,
}

/// Control/audio event pushed from the desktop audio engine to the mobile LAN server.
#[derive(Debug, Clone)]
pub enum RemoteAudioEvent {
    Clip(RemoteAudioClip),
    Clear { hard: bool },
}

/// Canonical control commands sent to the audio thread (`cross_audit.md` §4.4).
#[derive(Debug, Clone)]
pub enum AudioCommand {
    /// Master volume `[0.0, 1.0]`, mapped through [`perceptual_gain`] onto voice and earcon sinks.
    SetVolume(f32),
    /// Global local mute toggle (independent of public mic broadcast); HUD captions remain visible.
    SetMuted(bool),
    /// Enable/disable dual output to the configured virtual microphone device (always boots `false`).
    SetMicBroadcastEnabled(bool),
    /// Set target render endpoint name for public mic broadcast.
    SetMicBroadcastDevice(Option<String>),
    /// Independent volume `[0.0, 1.0]` for public mic broadcast output.
    SetMicBroadcastVolume(f32),
    /// Asynchronously load and atomically swap to the requested official voicepack.
    SwitchPack(VoicePackId),
    /// Immediately audition a specific clip from the specified pack (used by Settings / Onboarding).
    AuditionClip { pack: VoicePackId, clip: ClipId },
    /// Toggle tiered aviation earcons (P0 Alarm / P1 Alert / P2–P3 single Chime).
    SetEarconEnabled(bool),
    /// Clear queued speech requests (e.g., world reload, return to lobby, crash).
    ClearQueue { interrupt_current: bool },
    /// Explicitly request rebuilding the audio output stream (diagnostic recovery action).
    ForceReconnectDevice,
    /// Explicitly request rebuilding the virtual-mic output stream even if the name is unchanged.
    ForceReconnectMic,
    /// Atomically configure remote mobile audio routing and PC-local suppression so both
    /// outputs can never briefly drift into dual-silence or double-playback.
    SetRemoteRouting {
        remote_sink: Option<crossbeam_channel::Sender<RemoteAudioEvent>>,
        local_suppressed: bool,
    },
    /// Play a system clip immediately from the active pack (`force_local` overrides suppression).
    PlaySystemClip { clip: ClipId, force_local: bool },
    /// Stop the audio thread cleanly.
    Shutdown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioDeviceState {
    Ready { device_name: Arc<str> },
    Reconnecting,
    /// No active render endpoint (e.g., headphones unplugged); engine stays silent without panicking.
    Unavailable { reason: Arc<str> },
}

/// The announcement currently being spoken by the audio engine.
///
/// Published through [`AudioStatus::now_playing`] so the HUD can keep a caption pill visible for
/// the real spoken duration (instead of guessing from the request emission time) and show the
/// caption of the clip that is actually playing rather than a queued one.
#[derive(Debug, Clone, PartialEq)]
pub struct NowPlaying {
    /// Monotonic playback sequence (increments every time a voice clip starts).
    pub seq: u64,
    pub clip_id: ClipId,
    pub caption: Arc<str>,
    pub priority: Priority,
    pub icon: AlertIconKind,
    pub started_at: Instant,
    pub duration: Duration,
}

#[derive(Debug, Clone)]
pub struct AudioStatus {
    /// Last successfully loaded pack (`initial_pack` until the first load completes).
    pub active_pack: VoicePackId,
    pub pack_loading: bool,
    /// Last voicepack load failure (missing/corrupt manifest, unreadable assets). Cleared on
    /// the next successful load or when a new switch starts.
    pub pack_error: Option<Arc<str>>,
    pub device_state: AudioDeviceState,
    pub muted: bool,
    pub volume: f32,
    pub earcon_enabled: bool,
    pub queued_count: usize,
    pub dropped_ttl_total: u64,
    pub dropped_overflow_total: u64,
    pub preempted_total: u64,
    pub cache_ram_bytes: usize,
    pub missing_clips_count: usize,
    /// Manifest speech tokens (dynamic number splicing) that were missing or failed to decode.
    pub missing_tokens_count: usize,
    /// Currently playing voice announcement, if any.
    pub now_playing: Option<NowPlaying>,
    /// Runtime-only public mic broadcast state.
    pub mic_broadcast_enabled: bool,
    /// Health of the secondary virtual-mic playback endpoint.
    pub mic_device_state: AudioDeviceState,
}

impl Default for AudioStatus {
    fn default() -> Self {
        Self {
            active_pack: VoicePackId::default(),
            pack_loading: false,
            pack_error: None,
            device_state: AudioDeviceState::Unavailable {
                reason: Arc::from("audio backend not initialized"),
            },
            muted: false,
            volume: 0.85,
            earcon_enabled: true,
            queued_count: 0,
            dropped_ttl_total: 0,
            dropped_overflow_total: 0,
            preempted_total: 0,
            cache_ram_bytes: 0,
            missing_clips_count: 0,
            missing_tokens_count: 0,
            now_playing: None,
            mic_broadcast_enabled: false,
            mic_device_state: AudioDeviceState::Unavailable {
                reason: Arc::from("disabled"),
            },
        }
    }
}

#[derive(Debug, Clone)]
pub struct AudioConfig {
    pub assets_root: PathBuf,
    pub initial_pack: VoicePackId,
    pub volume: f32,
    pub muted: bool,
    pub earcon_enabled: bool,
    pub mic_broadcast_device: Option<String>,
    pub mic_broadcast_volume: f32,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            assets_root: PathBuf::from("assets"),
            initial_pack: VoicePackId::ProNav,
            volume: 0.85,
            muted: false,
            earcon_enabled: true,
            mic_broadcast_device: None,
            mic_broadcast_volume: 0.85,
        }
    }
}

/// Maps normalized UI slider volume `[0.0, 1.0]` to perceptual linear sink gain.
pub fn perceptual_gain(volume: f32) -> f32 {
    if !volume.is_finite() {
        return 0.0;
    }
    let v = volume.clamp(0.0, 1.0);
    if v <= 0.001 {
        0.0
    } else {
        v.powf(1.8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perceptual_gain_handles_non_finite_and_bounds() {
        assert_eq!(perceptual_gain(f32::NAN), 0.0);
        assert_eq!(perceptual_gain(f32::INFINITY), 0.0);
        assert_eq!(perceptual_gain(f32::NEG_INFINITY), 0.0);
        assert_eq!(perceptual_gain(-0.5), 0.0);
        assert_eq!(perceptual_gain(0.0), 0.0);
        assert!((perceptual_gain(1.5) - 1.0).abs() < f32::EPSILON);
    }
}
