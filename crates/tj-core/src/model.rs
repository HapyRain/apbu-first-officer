use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use crate::clip_id::ClipId;
use crate::snapshot::{FlightPhase, HazardKind, SeatRef, ThreatKind, WeatherKind};
use crate::speech_tokens::SpeechToken;

/// Active role mode derived from the local player's current seat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RoleMode {
    Pilot,
    Copilot,
    /// Serving in cabin, sitting in passenger seat, or not seated.
    Standby,
}

impl RoleMode {
    pub const fn from_seat(seat: &SeatRef) -> Self {
        match seat {
            SeatRef::PilotSeat => Self::Pilot,
            SeatRef::CopilotSeat => Self::Copilot,
            _ => Self::Standby,
        }
    }

    pub const fn is_cockpit(self) -> bool {
        matches!(self, Self::Pilot | Self::Copilot)
    }
}

/// Solo vs multiplayer session mode derived from `crew_count`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SessionMode {
    Solo,
    Multi,
}

impl SessionMode {
    pub const fn from_crew_count(crew_count: u8) -> Self {
        if crew_count > 1 {
            Self::Multi
        } else {
            Self::Solo
        }
    }
}

/// Verbosity / coaching tier selectable by the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuidanceTier {
    Minimal = 0,
    #[default]
    Standard = 1,
    Detailed = 2,
}

impl GuidanceTier {
    pub const fn cycle(self) -> Self {
        match self {
            Self::Minimal => Self::Standard,
            Self::Standard => Self::Detailed,
            Self::Detailed => Self::Minimal,
        }
    }
}

/// Display & voice language selected by the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiLanguage {
    #[default]
    ZhCn,
    EnUs,
}

impl UiLanguage {
    pub const fn is_en(self) -> bool {
        matches!(self, Self::EnUs)
    }
}

/// Visual theme for Settings & Onboarding windows (in-game HUD remains dark glass).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiTheme {
    #[default]
    Dark,
    Light,
}

impl UiTheme {
    pub const fn is_light(self) -> bool {
        matches!(self, Self::Light)
    }
}

/// Voice pack identifier shared across `tj-core`, `tj-audio`, and `tj-app`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoicePackId {
    #[default]
    ProNav,
    MemeCopilot,
    /// Single official professional English voice pack (Seed-TTS 2.0).
    ProNavEn,
}

impl VoicePackId {
    pub const fn cycle(self) -> Self {
        match self {
            Self::ProNav => Self::MemeCopilot,
            Self::MemeCopilot => Self::ProNav,
            Self::ProNavEn => Self::ProNavEn,
        }
    }

    /// Enforces language-to-pack rules: English always uses the single Pro English pack;
    /// Chinese uses either `ProNav` or `MemeCopilot`.
    pub const fn effective_for_language(lang: UiLanguage, configured: Self) -> Self {
        match lang {
            UiLanguage::EnUs => Self::ProNavEn,
            UiLanguage::ZhCn => match configured {
                Self::MemeCopilot => Self::MemeCopilot,
                Self::ProNav | Self::ProNavEn => Self::ProNav,
            },
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ProNav => "pro_nav",
            Self::MemeCopilot => "meme_copilot",
            Self::ProNavEn => "pro_nav_en",
        }
    }
}

/// Exact 5 canonical user-toggleable guidance categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuidanceCategory {
    Checklists,
    Navigation,
    EconomyControl,
    Hazards,
    LandingFlavor,
}

/// Audio/UI priority levels.
///
/// Preemption contract:
/// - [`Priority::P0Critical`] immediately interrupts `P1`/`P2`/`P3` (`clear() + append() + play()`).
/// - [`Priority::P1High`] jumps ahead of `P2`/`P3` AND immediately interrupts currently playing
///   `P3` (never interrupts `P0`/`P1`/`P2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum Priority {
    /// Highest urgency: immediately interrupts P1/P2/P3.
    P0Critical = 0,
    /// Important warning: jumps ahead of P2/P3 queue AND immediately interrupts playing P3
    /// (never P0/P1/P2).
    P1High = 1,
    /// Checklists, navigation corrections, flight tips.
    P2Normal = 2,
    /// Milestones, weather, confirmations, emotional flavor; dropped when stale.
    P3Low = 3,
}

/// Tiered, zero-latency aviation earcons synthesized from physical acoustic models.
///
/// Mapped directly from [`Priority`] in `tj-audio` (no post-voice tail cue):
/// - [`EarconKind::Alarm`] (`P0`): Airbus CRC-inspired crisp metallic double-strike.
/// - [`EarconKind::Alert`] (`P1`): Boeing EICAS-inspired compact dual-tone caution.
/// - [`EarconKind::Chime`] (`P2`/`P3`): ARINC 715 standard D5 single cabin chime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EarconKind {
    Alarm,
    Alert,
    Chime,
}

impl EarconKind {
    pub const fn for_priority(priority: Priority) -> Self {
        match priority {
            Priority::P0Critical => Self::Alarm,
            Priority::P1High => Self::Alert,
            Priority::P2Normal | Priority::P3Low => Self::Chime,
        }
    }
}

/// Exterior door identifier for pre-takeoff and airborne door checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DoorId {
    MainDoor,
    ExitL,
    ExitR,
    Ramp,
    Unknown,
}

/// Lateral turn correction direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TurnDirection {
    Left,
    Right,
    Unknown,
}

/// Engine side identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EngineSide {
    Left,
    Right,
}

/// Active navigation algorithm source reported for diagnostics and UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum NavAlgoSource {
    Waypoints,
    StraightLineFallback,
    CurveInvarianceFallback,
    #[default]
    Unavailable,
}

/// Off-route lateral deviation severity band.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum OffRouteSeverity {
    #[default]
    OnCourse,
    Slight,
    Moderate,
    Severe,
}

/// Cruise airspeed advisory classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SpeedAdvisoryKind {
    PeriodicNormal,
    TooFast,
    TooSlow,
}

/// Pre-approach planning & destination briefing classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ApproachPlanKind {
    PreSlowDown,
    PreDescend,
    NightApproach,
    HighDangerApproach,
}

/// Desktop launch / navigation display mode selected in the mode chooser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NavDisplayMode {
    Choosing,
    Hud,
    Mobile,
}

/// Preferred audio output target for the mobile navigator experience.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MobileAudioTarget {
    Phone,
    Pc,
}

/// Request sent from `tj-core` to `tj-audio` and synchronized to the HUD caption pill.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceRequest {
    pub clip_id: ClipId,
    pub priority: Priority,
    /// Queue wait expiry in ms; `tj-audio` drops request if `now - enqueued_at > ttl_ms`.
    pub ttl_ms: u32,
    /// Short Chinese caption synchronized to the HUD alert pill.
    pub caption: String,
    /// Category tag for UI color-coding and user category filtering (exact 5 categories).
    pub category: GuidanceCategory,
    /// Stable dedup/cooldown key (use `Cow::Borrowed("...")` for zero-alloc static keys).
    pub event_key: Cow<'static, str>,
    /// Timestamp (ms) from source snapshot for deterministic testing & TTL accounting.
    pub created_at_ms: u64,
    /// Optional dynamic Mandarin token sequence spliced seamlessly by packs that ship
    /// `tokens/*.ogg` (e.g. `pro_nav`); packs without tokens fall back to `clip_id`.
    #[serde(default)]
    pub spoken_tokens: Vec<SpeechToken>,
    /// UI language active when this request was emitted (prevents cross-language mixing in T3).
    #[serde(default)]
    pub language: UiLanguage,
}

/// Engine step return envelope so `T2` drives `T3` (`tj-audio`) cleanly on `WorldUnloaded` / `Crashed`.
#[derive(Debug, Clone, Default)]
pub struct EngineStepOutput {
    pub voices: Vec<VoiceRequest>,
    /// `Some(interrupt_current)` signals `AudioCommand::ClearQueue { interrupt_current }`.
    pub clear_audio_queue: Option<bool>,
}

/// Complete domain-level event stream emitted before role/tier/cooldown filtering.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DomainEvent {
    // Lifecycle & Session
    WorldReset {
        world_epoch: u64,
        flight_epoch: u64,
    },
    FlightReset {
        flight_epoch: u64,
    },
    PhaseChanged {
        from: FlightPhase,
        to: FlightPhase,
    },
    RoleChanged {
        from: RoleMode,
        to: RoleMode,
    },
    SessionModeChanged {
        from: SessionMode,
        to: SessionMode,
        crew_count: u8,
    },

    // Pre-takeoff checklist (Boarding)
    PreTakeoffDoorsOpen {
        doors: Vec<DoorId>,
    },
    PreTakeoffRampDeployed,
    PreTakeoffBeltSignOff,
    PreTakeoffPaxUnbuckled {
        unbuckled_seats_1based: Vec<u8>,
        total_seated: u8,
    },
    PreTakeoffReady,

    // Takeoff & Climb
    TakeoffStarted,
    Airborne {
        speed: f32,
        pitch: f32,
    },
    GearNotRetracted {
        alt: f32,
        duration_s: f32,
    },
    FlapsNotRetracted {
        alt: f32,
        duration_s: f32,
    },
    GearAndFlapsNotRetracted {
        alt: f32,
        duration_s: f32,
    },
    AirborneDoorOpened {
        door: DoorId,
        alt: f32,
    },
    AirborneDoorClosed {
        door: DoorId,
    },

    // Navigation & Economy
    MilestoneReached {
        km: u16,
        eta_sec: Option<u32>,
    },
    OffRouteDetected {
        off_route_m: f32,
        direction: TurnDirection,
        severity: OffRouteSeverity,
        source: NavAlgoSource,
    },
    BackOnRoute,
    UpcomingTurnAhead {
        vertex_idx: usize,
        dist_km: f32,
        direction: TurnDirection,
        turn_deg: f32,
    },
    UpcomingRidgeAhead {
        dist_km: f32,
        ridge_alt_m: f32,
        current_alt_m: f32,
        recommended_alt_m: f32,
    },
    UpcomingWeatherCellAhead {
        cell_idx: usize,
        dist_km: f32,
        kind: WeatherKind,
        power: f32,
    },
    CruiseSpeedAdvisory {
        current_kmh: u16,
        suggested_kmh: u16,
        alt_m: u16,
        kind: SpeedAdvisoryKind,
    },
    ApproachPlanAdvisory {
        kind: ApproachPlanKind,
        current_kmh: u16,
        target_kmh: u16,
        current_alt_m: u16,
    },
    HighThrottleSustained {
        throttle: f32,
        speed: f32,
        duration_s: f32,
    },
    LowFuelCaution {
        fuel: f32,
        projected_at_dest: Option<f32>,
    },
    LowFuelCritical {
        fuel: f32,
        projected_at_dest: Option<f32>,
    },
    AutopilotTripped {
        inferred: bool,
    },

    // Approach & Landing
    ApproachEntered {
        rem_m: Option<f32>,
        alt: f32,
    },
    ApproachGearMissing {
        alt: f32,
    },
    ApproachFlapsMissing {
        alt: f32,
    },
    ApproachBeltSignOff {
        alt: f32,
    },
    ApproachDescentTooFast {
        alt: f32,
        vs: f32,
    },
    ApproachFlareRequired {
        alt: f32,
        vs: f32,
    },
    ApproachBankTooSteep {
        alt: f32,
        roll: f32,
    },
    Touchdown {
        smooth: bool,
        speed: f32,
        last_vs: f32,
        pitch: f32,
        roll: f32,
    },
    LandedStopped,
    Ditched,
    Crashed {
        alt: f32,
        mid_air: bool,
    },

    // Flight Envelope & Emergencies
    GpwsActive {
        alt: f32,
        vs: f32,
    },
    StallActive {
        alt: f32,
        speed: f32,
    },
    FireStarted {
        slot: i32,
        level: f32,
    },
    FireEscalating {
        slot: i32,
        level: f32,
    },
    FireCleared {
        slot: i32,
    },
    KitchenFireDetected {
        rate_per_s: f32,
        microwave_correlated: bool,
    },
    KitchenFireCleared,
    BreachDetected {
        slot: Option<i32>,
        win_broken_mask: i16,
    },
    BreachCleared,
    HullLow {
        hull: f32,
    },
    EngineFailed {
        side: EngineSide,
    },
    EngineFailedBoth,
    EngineRestartProgress {
        side: EngineSide,
        progress: f32,
    },
    EngineRestarted {
        side: EngineSide,
    },
    PowerTripped,
    PowerResetProgress {
        progress: f32,
    },
    PowerRestored,
    IcingDetected {
        max_ice: f32,
        hazard_count: u8,
    },
    IcingCleared,
    ThreatDetected {
        kind: ThreatKind,
        dist_m: f32,
        rel_bearing_deg: f32,
        delta_alt_m: f32,
    },
    ThreatCleared {
        kind: ThreatKind,
    },

    // Weather & Cabin Details
    WeatherChanged {
        from: WeatherKind,
        to: WeatherKind,
        power: f32,
    },
    CabinMessDetected {
        kind: HazardKind,
        slot: i32,
    },
    MicrowaveDoneWaiting {
        waiting_s: f32,
    },
}
