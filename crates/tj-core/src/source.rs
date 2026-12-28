use serde::{Deserialize, Serialize};

use crate::snapshot::GameSnapshot;

/// Unified pull-based telemetry source implemented by both `tj-reader` (live Win32 RPM)
/// and offline `logs/*_snap.log` replay sources.
pub trait SnapshotSource: Send {
    /// Blocks until the next source event arrives; returns `None` on clean EOF (replay end)
    /// or permanent shutdown.
    fn next_event(&mut self) -> Option<SourceEvent>;
}

/// Event stream produced by a [`SnapshotSource`].
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum SourceEvent {
    AttachStatus(AttachStatus),
    /// Process stays attached and verified, but `TJGameState` was unloaded (Main Menu / level reload).
    /// `tj-core` resets active flight/hazard/alert state and emits
    /// `AudioCommand::ClearQueue { interrupt_current: false }`.
    WorldUnloaded {
        world_epoch: u64,
        captured_at_ms: u64,
    },
    Snapshot(GameSnapshot),
}

/// Attachment lifecycle state reported by live `tj-reader` or replay source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AttachStatus {
    Searching,
    Attaching {
        pid: u32,
    },
    Ready {
        pid: u32,
        build_fingerprint: String,
        /// False when `TJContract.Way` could not be reflected (fallback nav still works).
        has_waypoints: bool,
        way_probe_status: String,
    },
    /// `OpenProcess` returned `ERROR_ACCESS_DENIED` (5) — game elevated while APBU First Officer is non-elevated.
    AccessDenied {
        pid: u32,
        reason: String,
    },
    UnsupportedVersion {
        pid: u32,
        build_fingerprint: Option<String>,
        reason: String,
    },
    Disconnected {
        reason: String,
    },
    /// Synthetic status emitted by `SnapLogReplaySource`.
    Replay {
        file_name: String,
        format_version: ReplayFormatVersion,
        speed_multiplier: f32,
    },
}

/// Format generation of `logs/*_snap.log` replay files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ReplayFormatVersion {
    /// Early v1 (`run1_snap.log`): no X/Y/Rem, no crews/pax.
    V1Legacy,
    /// Full v1 (`run2_snap.log`, `run3_snap.log`): has X/Y/Rem + THREAT, no crews/pax.
    V1Full,
    /// v2 (`run4_multi1_snap.log`, `run5_multi2_snap.log`): has crews/pax/crewseats/players.
    V2Multi,
}

/// Optional seat override for `--replay` QA auditioning (`--role <auto|pilot|copilot>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplayRoleOverride {
    #[default]
    Auto,
    Pilot,
    Copilot,
}

/// Playback control command sent to `SnapLogReplaySource` via the engine thread.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ReplayCommand {
    TogglePause,
    SetSpeed(f32),
    Restart,
}

/// Read-only replay playback status published in [`crate::ui_contract::UiViewModel`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ReplayViewStatus {
    pub current_sec: f32,
    pub total_sec: f32,
    pub speed: f32,
    pub paused: bool,
    /// True when the replay reached EOF and is waiting for "从头重播" (`ReplayCommand::Restart`).
    #[serde(default)]
    pub finished: bool,
}
