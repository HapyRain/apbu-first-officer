#![forbid(unsafe_code)]

//! Shared pure-Rust domain contracts, telemetry schemas, canonical [`ClipId`] catalog,
//! navigation math, hazard/flight detectors, guidance orchestrator, and snap-log replay source
//! for APBU First Officer.
//!
//! This crate intentionally contains zero Win32, UI, audio, or async runtime dependencies.

pub mod clip_id;
pub mod detectors;
pub mod model;
pub mod nav;
pub mod orchestrator;
pub mod replay;
pub mod snapshot;
pub mod source;
pub mod speech_tokens;
pub mod ui_contract;

pub use clip_id::{ClipId, ClipPolicy, ParseClipIdError};
pub use detectors::{
    is_valid_hazard, ApproachCoach, ChecklistTracker, FuelMonitor, HazardTracker,
    KitchenFireDetector, SystemsTracker,
};
pub use model::{
    ApproachPlanKind, DoorId, DomainEvent, EarconKind, EngineSide, EngineStepOutput,
    GuidanceCategory, GuidanceTier, MobileAudioTarget, NavAlgoSource, NavDisplayMode,
    OffRouteSeverity, Priority, RoleMode, SessionMode, SpeedAdvisoryKind, TurnDirection,
    UiLanguage, UiTheme, VoicePackId, VoiceRequest,
};
pub use nav::{find_active_segment, polyline_lookahead, propagate_threat, wrap_deg_180, NavOutput, NavTracker, MILESTONES_M};
pub use orchestrator::{icon_for_clip, CopilotEngine};
pub use replay::{
    ReplayController, ReplayError, ReplaySpeed, SnapLogReplaySource, REPLAY_MAX_SPEED,
    REPLAY_MIN_SPEED,
};
pub use snapshot::{
    ContractInfo, CrewInfo, FlightFlags, FlightPhase, FlightTelemetry, GameSnapshot, HazardInfo,
    HazardKind, PassengerInfo, PaxNeed, PaxState, SeatRef, StationKey, StationKind, StationMap,
    StationState, ThreatInfo, ThreatKind, Waypoint, WeatherCell, WeatherKind,
};
pub use speech_tokens::{
    airport_name_en, airport_name_zh, chinese_int_text, chinese_km_text, mps_to_kmh_rounded_10,
    pro_nav_en_token_catalog, pro_nav_token_catalog, pro_nav_token_ids, round_100_m,
    round_half_km, takeoff_difficulty_code, takeoff_difficulty_label_en,
    tokens_cruise_speed_periodic, tokens_cruise_speed_too_fast, tokens_cruise_speed_too_slow,
    tokens_pre_approach_descend, tokens_pre_approach_slow_down, tokens_takeoff_briefing,
    tokens_upcoming_ridge, tokens_upcoming_turn, tokens_upcoming_weather, MPS_TO_KMH,
    ParseSpeechTokenError, SpeechToken,
};
pub use source::{
    AttachStatus, ReplayCommand, ReplayFormatVersion, ReplayRoleOverride, ReplayViewStatus,
    SnapshotSource, SourceEvent,
};
pub use ui_contract::{
    ActiveAlertLamp, AlertIconKind, AppCommand, AudioConfig, CaptionPill, CategoryToggles,
    ChecklistDotStatus, ChecklistDots, EngineDiagnostics, GeneralConfig, HotkeyConfig, HudAnchor,
    HudConfig, MapViewModel, MobileConfig, NavViewModel, TelemetryStrip, ThreatHudIndicator,
    UiViewModel, UserConfig,
};
