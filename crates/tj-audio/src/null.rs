use std::sync::{Arc, Mutex};
use tj_core::VoiceRequest;

use crate::types::{AudioCommand, AudioDeviceState, AudioStatus, VoiceOutput};

/// Zero-dependency no-op [`VoiceOutput`] for headless replay tests and CI.
#[derive(Debug, Default, Clone, Copy)]
pub struct NullVoiceOutput;

impl VoiceOutput for NullVoiceOutput {
    fn enqueue(&self, _req: VoiceRequest) {}

    fn send_command(&self, _cmd: AudioCommand) {}

    fn status(&self) -> AudioStatus {
        AudioStatus {
            device_state: AudioDeviceState::Unavailable {
                reason: Arc::from("null voice output"),
            },
            ..AudioStatus::default()
        }
    }

    fn is_null(&self) -> bool {
        true
    }
}

#[derive(Debug)]
struct RecorderState {
    requests: Vec<VoiceRequest>,
    commands: Vec<AudioCommand>,
    status: AudioStatus,
}

impl Default for RecorderState {
    fn default() -> Self {
        Self {
            requests: Vec::new(),
            commands: Vec::new(),
            status: AudioStatus {
                device_state: AudioDeviceState::Ready {
                    device_name: Arc::from("recording-test-device"),
                },
                ..AudioStatus::default()
            },
        }
    }
}

/// Thread-safe test recorder that captures every enqueued [`VoiceRequest`] and [`AudioCommand`].
#[derive(Debug, Default)]
pub struct RecordingVoiceOutput {
    state: Mutex<RecorderState>,
}

impl RecordingVoiceOutput {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn requests(&self) -> Vec<VoiceRequest> {
        self.lock_state().requests.clone()
    }

    pub fn commands(&self) -> Vec<AudioCommand> {
        self.lock_state().commands.clone()
    }

    pub fn take_requests(&self) -> Vec<VoiceRequest> {
        std::mem::take(&mut self.lock_state().requests)
    }

    pub fn take_commands(&self) -> Vec<AudioCommand> {
        std::mem::take(&mut self.lock_state().commands)
    }

    pub fn clear(&self) {
        let mut state = self.lock_state();
        state.requests.clear();
        state.commands.clear();
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, RecorderState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl VoiceOutput for RecordingVoiceOutput {
    fn enqueue(&self, req: VoiceRequest) {
        self.lock_state().requests.push(req);
    }

    fn send_command(&self, cmd: AudioCommand) {
        let mut state = self.lock_state();
        match &cmd {
            AudioCommand::SetVolume(v) => {
                if v.is_finite() {
                    state.status.volume = v.clamp(0.0, 1.0);
                }
            }
            AudioCommand::SetMuted(muted) => state.status.muted = *muted,
            AudioCommand::SetMicBroadcastEnabled(enabled) => {
                state.status.mic_broadcast_enabled = *enabled;
            }
            AudioCommand::SetMicBroadcastDevice(_) | AudioCommand::SetMicBroadcastVolume(_) => {}
            AudioCommand::SwitchPack(pack) => state.status.active_pack = *pack,
            AudioCommand::SetEarconEnabled(enabled) => state.status.earcon_enabled = *enabled,
            AudioCommand::AuditionClip { .. }
            | AudioCommand::ClearQueue { .. }
            | AudioCommand::ForceReconnectDevice
            | AudioCommand::ForceReconnectMic
            | AudioCommand::SetRemoteRouting { .. }
            | AudioCommand::PlaySystemClip { .. }
            | AudioCommand::Shutdown => {}
        }
        state.commands.push(cmd);
    }

    fn status(&self) -> AudioStatus {
        self.lock_state().status.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tj_core::{ClipId, VoicePackId};

    #[test]
    fn recording_output_tracks_commands_and_status() {
        let recorder = RecordingVoiceOutput::new();
        recorder.send_command(AudioCommand::SetVolume(1.5));
        recorder.send_command(AudioCommand::SetMuted(true));
        recorder.send_command(AudioCommand::SwitchPack(VoicePackId::MemeCopilot));
        recorder.send_command(AudioCommand::SetEarconEnabled(false));
        recorder.send_command(AudioCommand::AuditionClip {
            pack: VoicePackId::MemeCopilot,
            clip: ClipId::AuditionSample,
        });

        let status = recorder.status();
        assert!((status.volume - 1.0).abs() < f32::EPSILON);
        assert!(status.muted);
        assert_eq!(status.active_pack, VoicePackId::MemeCopilot);
        assert!(!status.earcon_enabled);
        assert_eq!(recorder.commands().len(), 5);

        recorder.clear();
        assert!(recorder.commands().is_empty());
    }
}
