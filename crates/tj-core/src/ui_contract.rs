use serde::{Deserialize, Serialize};

use crate::clip_id::ClipId;
use crate::model::{
    GuidanceCategory, GuidanceTier, NavAlgoSource, Priority, RoleMode, SessionMode, TurnDirection,
    UiLanguage, UiTheme, VoicePackId,
};
use crate::snapshot::{FlightPhase, ThreatKind, Waypoint, WeatherCell, WeatherKind};
use crate::source::AttachStatus;

pub use crate::model::OffRouteSeverity;
pub use crate::source::{ReplayCommand, ReplayViewStatus};

/// Read-only view snapshot published via `Arc<RwLock<UiViewModel>>` from Engine thread to `tj-app`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiViewModel {
    pub updated_at_ms: u64,
    pub attach_status: AttachStatus,
    /// Populated when driven by `SnapLogReplaySource` (`--replay` mode).
    pub replay: Option<ReplayViewStatus>,
    pub role: RoleMode,
    pub session: SessionMode,
    pub crew_count: u8,
    pub phase: FlightPhase,
    pub guidance_tier: GuidanceTier,
    pub active_voice_pack: VoicePackId,
    pub muted: bool,

    /// Navigation strip summary.
    pub nav: NavViewModel,
    /// Compact numeric telemetry strip.
    pub telemetry: Option<TelemetryStrip>,
    /// Fixed 5-dot checklist status strip for the car-nav HUD.
    pub checklist: ChecklistDots,
    /// Active threats / hazards ranked by severity.
    pub active_alerts: Vec<ActiveAlertLamp>,
    /// Currently active voice/alert caption pill (auto-clears after `expires_at_ms`).
    pub caption_pill: Option<CaptionPill>,
    /// 2D route/map projection for the mobile navigator (`None` in lobby without a flight).
    #[serde(default)]
    pub map: Option<MapViewModel>,
    /// True while any P0 emergency is active OR within `hud.standby_p0_hold_secs` of last P0.
    pub standby_p0_wakeup: bool,
    /// Diagnostic counters for Settings -> Connection & Status tab.
    pub diagnostics: EngineDiagnostics,
}

/// 2D route/map projection consumed by the mobile navigator canvas.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MapViewModel {
    pub aircraft_x: Option<f32>,
    pub aircraft_y: Option<f32>,
    pub dest_x: f32,
    pub distance_km: f32,
    #[serde(default)]
    pub has_contract: bool,
    pub biome: u8,
    pub danger: u8,
    pub is_night: bool,
    pub ridge_x: Option<f32>,
    pub ridge_alt: Option<f32>,
    pub waypoints: Vec<Waypoint>,
    pub weather_cells: Vec<WeatherCell>,
}

/// Icon classification used by HUD alert lamps and caption pills.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AlertIconKind {
    Fire,
    Breach,
    Engine,
    Power,
    Ice,
    Stall,
    Gpws,
    BirdThreat,
    UnknownThreat,
    Door,
    Gear,
    Flaps,
    Fuel,
    Nav,
    Weather,
    CheckOk,
    Info,
}

/// HUD navigation panel view model.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct NavViewModel {
    pub rem_km: Option<f32>,
    pub eta_sec: Option<u32>,
    pub off_route_m: f32,
    pub turn_direction: Option<TurnDirection>,
    pub turn_severity: OffRouteSeverity,
    pub nav_source: Option<NavAlgoSource>,
    pub heading_deg: Option<f32>,
    pub weather: Option<WeatherKind>,
    /// Active threat radar summary (live propagated distance / relative bearing / delta-alt).
    pub threat: Option<ThreatHudIndicator>,
}

/// Active threat indicator rendered inside the HUD navigation strip.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ThreatHudIndicator {
    pub kind: ThreatKind,
    pub dist_m: f32,
    pub rel_bearing_deg: f32,
    pub delta_alt_m: f32,
    pub closing_mps: f32,
}

/// Compact numeric telemetry strip shown in the HUD.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TelemetryStrip {
    pub alt_m: f32,
    pub speed_mps: f32,
    pub vs_mps: f32,
    pub fuel_pct: u8,
    pub hull_pct: u8,
    /// True while active Hull bleed is detected (flashes Hull readout red in HUD).
    pub hull_dropping: bool,
    pub throttle_pct: u8,
    pub ap_on: bool,
    pub gear_down: bool,
    pub flaps_down: bool,
    pub belt_on: bool,
    pub endurance_sec: Option<u32>,
    pub pax_seated: Option<u8>,
    pub pax_unbuckled: Option<u8>,
    #[serde(default)]
    pub pitch_deg: f32,
    #[serde(default)]
    pub roll_deg: f32,
    #[serde(default)]
    pub ap_heading: Option<f32>,
    #[serde(default)]
    pub ap_altitude: Option<f32>,
    #[serde(default)]
    pub ice_l: f32,
    #[serde(default)]
    pub ice_r: f32,
}

/// Active hazard/alert lamp entry for the HUD strip.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveAlertLamp {
    pub key: String,
    pub label: String,
    pub severity: Priority,
    pub icon: AlertIconKind,
}

/// Fixed 5-dot checklist status strip for the car-nav HUD.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ChecklistDots {
    pub doors: ChecklistDotStatus,
    pub belts: ChecklistDotStatus,
    pub gear: ChecklistDotStatus,
    pub flaps: ChecklistDotStatus,
    pub ap: ChecklistDotStatus,
}

/// Status of an individual checklist dot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ChecklistDotStatus {
    Ok,
    Warning,
    Critical,
    #[default]
    NotApplicable,
}

/// Active voice/alert caption pill displayed on the HUD.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptionPill {
    pub text: String,
    pub priority: Priority,
    pub icon: AlertIconKind,
    pub clip_id: ClipId,
    /// Number of additional concurrent active alerts beyond the displayed headline (`+N` badge).
    pub extra_active_count: u8,
    pub shown_at_ms: u64,
    /// HUD fades out pill once monotonic clock passes this deadline.
    pub expires_at_ms: u64,
}

/// Engine diagnostic counters displayed in Settings -> Connection & Status.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EngineDiagnostics {
    pub snapshots_processed: u64,
    pub world_epoch: u64,
    pub flight_epoch: u64,
    pub garbage_hazards_filtered: u64,
    pub garbage_stations_filtered: u64,
    pub voice_requests_emitted: u64,
}

/// Commands sent from `tj-app` to the `tj-core` Engine thread (`T2`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)]
pub enum AppCommand {
    /// Apply a config snapshot. `revision` is the store's monotonic config revision so T2 can
    /// drop a stale snapshot that arrives after a newer one (command queue vs latest-slot).
    ApplyConfig {
        config: UserConfig,
        revision: u64,
    },
    ReplayControl(ReplayCommand),
    ResetFlightState,
    Shutdown,
}

/// Persistent user configuration stored in `%APPDATA%\APBUFirstOfficer\config.toml` (`schema_version = 1`).
///
/// Note: HUD drag-lock (`hud_locked`) is intentionally runtime-only and ALWAYS boots `true`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserConfig {
    pub schema_version: u32,
    pub onboarding_completed: bool,
    pub general: GeneralConfig,
    pub audio: AudioConfig,
    pub categories: CategoryToggles,
    pub hud: HudConfig,
    pub hotkeys: HotkeyConfig,
    #[serde(default)]
    pub mobile: MobileConfig,
}

impl UserConfig {
    pub const CURRENT_SCHEMA_VERSION: u32 = 1;

    /// Clamps numeric fields into safe ranges and replaces non-finite floats with defaults.
    pub fn sanitized(mut self) -> Self {
        if self.schema_version == 0 {
            self.schema_version = Self::CURRENT_SCHEMA_VERSION;
        }
        self.audio.volume = if self.audio.volume.is_finite() {
            self.audio.volume.clamp(0.0, 1.0)
        } else {
            AudioConfig::default().volume
        };
        self.audio.mic_broadcast_volume = if self.audio.mic_broadcast_volume.is_finite() {
            self.audio.mic_broadcast_volume.clamp(0.0, 1.0)
        } else {
            AudioConfig::default().mic_broadcast_volume
        };
        if let Some(dev) = self.audio.mic_broadcast_device.as_mut() {
            let trimmed = dev.trim();
            if trimmed.is_empty() {
                self.audio.mic_broadcast_device = None;
            } else if trimmed.len() != dev.len() {
                *dev = trimmed.to_string();
            }
        }
        self.hud.opacity = if self.hud.opacity.is_finite() {
            self.hud.opacity.clamp(0.35, 1.0)
        } else {
            HudConfig::default().opacity
        };
        self.hud.scale = if self.hud.scale.is_finite() {
            self.hud.scale.clamp(0.80, 1.40)
        } else {
            HudConfig::default().scale
        };
        if self.audio.last_zh_pack == Some(VoicePackId::ProNavEn) {
            self.audio.last_zh_pack = None;
        }
        match self.general.language {
            UiLanguage::ZhCn => {
                if self.audio.voice_pack == VoicePackId::ProNavEn {
                    self.audio.voice_pack = self.audio.last_zh_pack.unwrap_or(VoicePackId::ProNav);
                }
                self.audio.last_zh_pack = Some(self.audio.voice_pack);
            }
            UiLanguage::EnUs => {
                // Only record a ZH preference when no valid one is already stored, so malformed
                // TOML (`language=en_us, voice_pack=pro_nav, last_zh_pack=meme_copilot`) keeps meme.
                if self.audio.last_zh_pack.is_none()
                    && self.audio.voice_pack != VoicePackId::ProNavEn
                {
                    self.audio.last_zh_pack = Some(self.audio.voice_pack);
                }
            }
        }
        self.audio.voice_pack =
            VoicePackId::effective_for_language(self.general.language, self.audio.voice_pack);
        self.hud.standby_p0_hold_secs = self.hud.standby_p0_hold_secs.min(60);
        self.mobile = self.mobile.sanitized();
        self
    }
}

/// `[mobile]` configuration section for the mobile navigator PWA.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MobileConfig {
    pub theme_id: String,
    pub custom_accent: Option<String>,
    pub custom_route_color: Option<String>,
    pub aircraft_icon: String,
    pub lite_hud_enabled: bool,
    pub preferred_lan_ip: Option<String>,
}

impl MobileConfig {
    /// Validates theme/icon whitelists, `#RRGGBB` colors, and optional LAN IPv4.
    pub fn sanitized(mut self) -> Self {
        self.theme_id = sanitize_theme_id(&self.theme_id);
        self.custom_accent = sanitize_hex_color(self.custom_accent);
        self.custom_route_color = sanitize_hex_color(self.custom_route_color);
        self.aircraft_icon = sanitize_aircraft_icon(&self.aircraft_icon);
        self.preferred_lan_ip = sanitize_ipv4(self.preferred_lan_ip);
        self
    }
}

const DEFAULT_MOBILE_THEME_ID: &str = "aero_twin";
const DEFAULT_AIRCRAFT_ICON: &str = "classic_jet";
const AIRCRAFT_ICONS: [&str; 4] = ["classic_jet", "paper_plane", "chibi_prop", "arrow_beacon"];

fn sanitize_theme_id(raw: &str) -> String {
    let trimmed = raw.trim();
    if !trimmed.is_empty()
        && trimmed.len() <= 64
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        trimmed.to_string()
    } else {
        DEFAULT_MOBILE_THEME_ID.to_string()
    }
}

fn sanitize_hex_color(raw: Option<String>) -> Option<String> {
    let trimmed = raw?.trim().to_string();
    if trimmed.is_empty() {
        return None;
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(u8::is_ascii_hexdigit) {
        Some(trimmed)
    } else {
        None
    }
}

fn sanitize_aircraft_icon(raw: &str) -> String {
    let trimmed = raw.trim();
    if AIRCRAFT_ICONS.contains(&trimmed) {
        trimmed.to_string()
    } else {
        DEFAULT_AIRCRAFT_ICON.to_string()
    }
}

fn sanitize_ipv4(raw: Option<String>) -> Option<String> {
    let trimmed = raw?.trim().to_string();
    if trimmed.is_empty() {
        return None;
    }
    trimmed
        .parse::<std::net::Ipv4Addr>()
        .ok()
        .map(|ip| ip.to_string())
}

impl Default for MobileConfig {
    fn default() -> Self {
        Self {
            theme_id: DEFAULT_MOBILE_THEME_ID.to_string(),
            custom_accent: None,
            custom_route_color: None,
            aircraft_icon: DEFAULT_AIRCRAFT_ICON.to_string(),
            lite_hud_enabled: false,
            preferred_lan_ip: None,
        }
    }
}

/// `[general]` configuration section.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    pub launch_on_startup: bool,
    pub open_settings_on_start: bool,
    pub language: UiLanguage,
    pub theme: UiTheme,
}

/// `[audio]` configuration section.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    pub voice_pack: VoicePackId,
    /// Remembers the user's preferred Chinese voice pack across `ZhCn -> EnUs -> ZhCn` switches.
    #[serde(default)]
    pub last_zh_pack: Option<VoicePackId>,
    pub tier: GuidanceTier,
    /// Master volume `0.0..=1.0`.
    pub volume: f32,
    pub muted: bool,
    pub earcon_enabled: bool,
    /// Whether `Crashed` / `DitchedWater` is announced while in Standby mode (default `true`).
    pub announce_crash_in_standby: bool,
    /// Optional playback endpoint name (e.g. `CABLE Input (VB-Audio Virtual Cable)`) for public
    /// mic broadcast. Enable state itself is strictly runtime-only and always boots `false`.
    #[serde(default)]
    pub mic_broadcast_device: Option<String>,
    /// Independent master volume `0.0..=1.0` for public mic broadcast output.
    #[serde(default = "default_mic_broadcast_volume")]
    pub mic_broadcast_volume: f32,
}

fn default_mic_broadcast_volume() -> f32 {
    0.85
}

/// `[categories]` configuration section (exact 5 canonical categories).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CategoryToggles {
    pub checklists: bool,
    pub navigation: bool,
    pub economy_control: bool,
    pub hazards: bool,
    pub landing_flavor: bool,
}

impl CategoryToggles {
    pub const fn is_enabled(&self, category: GuidanceCategory) -> bool {
        match category {
            GuidanceCategory::Checklists => self.checklists,
            GuidanceCategory::Navigation => self.navigation,
            GuidanceCategory::EconomyControl => self.economy_control,
            GuidanceCategory::Hazards => self.hazards,
            GuidanceCategory::LandingFlavor => self.landing_flavor,
        }
    }
}

/// HUD screen anchor mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HudAnchor {
    #[default]
    TopCenter,
    Custom,
}

/// `[hud]` configuration section.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HudConfig {
    /// `!manual_hidden`
    pub visible: bool,
    pub auto_show_cockpit_only: bool,
    /// Window opacity `0.35..=1.0`.
    pub opacity: f32,
    /// HUD scale `0.80..=1.40`.
    pub scale: f32,
    pub anchor: HudAnchor,
    /// Win32 physical virtual-desktop pixel coordinates (used when `anchor == Custom`).
    pub pos_x: i32,
    pub pos_y: i32,
    /// Hold HUD visible after P0 clears in Standby mode (default `5` seconds).
    pub standby_p0_hold_secs: u8,
}

/// `[hotkeys]` configuration section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeyConfig {
    pub toggle_mute: String,
    pub toggle_hud: String,
    pub toggle_drag_lock: String,
    pub cycle_voice_pack: String,
    pub cycle_guidance_tier: String,
    pub toggle_mic_broadcast: String,
}

impl Default for UserConfig {
    fn default() -> Self {
        Self {
            schema_version: Self::CURRENT_SCHEMA_VERSION,
            onboarding_completed: false,
            general: GeneralConfig::default(),
            audio: AudioConfig::default(),
            categories: CategoryToggles::default(),
            hud: HudConfig::default(),
            hotkeys: HotkeyConfig::default(),
            mobile: MobileConfig::default(),
        }
    }
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            voice_pack: VoicePackId::ProNav,
            last_zh_pack: Some(VoicePackId::ProNav),
            tier: GuidanceTier::Standard,
            volume: 0.85,
            muted: false,
            earcon_enabled: true,
            announce_crash_in_standby: true,
            mic_broadcast_device: None,
            mic_broadcast_volume: default_mic_broadcast_volume(),
        }
    }
}

impl Default for CategoryToggles {
    fn default() -> Self {
        Self {
            checklists: true,
            navigation: true,
            economy_control: true,
            hazards: true,
            landing_flavor: true,
        }
    }
}

impl Default for HudConfig {
    fn default() -> Self {
        Self {
            visible: true,
            auto_show_cockpit_only: true,
            opacity: 0.86,
            scale: 1.0,
            anchor: HudAnchor::TopCenter,
            pos_x: 0,
            pos_y: 0,
            standby_p0_hold_secs: 5,
        }
    }
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            // Extra Shift avoids `Ctrl+Alt+M`, which is commonly taken by IMEs/other apps
            // (observed conflicting on every launch on the maintainer's machine).
            toggle_mute: "Ctrl+Alt+Shift+M".into(),
            toggle_hud: "Ctrl+Alt+H".into(),
            toggle_drag_lock: "Ctrl+Alt+L".into(),
            cycle_voice_pack: "Ctrl+Alt+V".into(),
            cycle_guidance_tier: "Ctrl+Alt+G".into(),
            toggle_mic_broadcast: "Ctrl+Alt+Shift+B".into(),
        }
    }
}
