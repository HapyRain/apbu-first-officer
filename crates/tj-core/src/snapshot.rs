use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use bitflags::bitflags;
use serde::{de, Deserialize, Deserializer, Serialize, Serializer};

/// Complete sanitized point-in-time view of game runtime state (10 Hz live, ~2.5-3.3 Hz replay).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameSnapshot {
    pub seq: u64,
    /// Incremented by `tj-reader` (or replay detector) on PID change, `TJGameState` pointer change,
    /// or server/world switch (`PhaseStart` rollback / world reload).
    pub world_epoch: u64,
    /// Monotonic millisecond timestamp (live: since reader start; replay: wall-clock delta from line 1).
    pub captured_at_ms: u64,

    pub phase: FlightPhase,
    /// Game world clock seconds at entry into `phase` (monotonic within a server instance).
    pub phase_start: f32,

    /// Always `Some` in live `tj-reader`; `None` in snap-log replay.
    pub money: Option<i32>,
    pub quota: Option<i32>,
    pub quota_earned: Option<i32>,
    pub flights_left: Option<i32>,
    pub seats_taken: Option<i32>,
    pub gate_open: Option<bool>,

    pub contract: Option<ContractInfo>,
    /// `None` during brief world/server transition frames where `TJGameState.Plane == 0`.
    pub flight: Option<FlightTelemetry>,

    /// Local player's current seat (`TJPlayerController.Pawn -> Seat`).
    pub local_seat: SeatRef,
    /// Total active `TJCrew` instances in session (`1` = Solo, `>1` = Multi).
    pub crew_count: u8,
    /// Per-crew seat snapshot (empty in v1 replay logs).
    pub crews: Vec<CrewInfo>,
    /// True if passenger list was actually polled/present on this snapshot source
    /// (`false` in v1 replay logs where `pax{}` was not recorded).
    pub pax_telemetry_available: bool,

    /// Validated station map indexed by `(StationKind, index)`.
    pub stations: StationMap,
    /// Active hazards passing UObject header validation (live) and value-range sanitization.
    pub hazards: Vec<HazardInfo>,
    /// Active external threat when `ThreatKind != 0`.
    pub threat: Option<ThreatInfo>,

    pub window_broken: i16,
    pub window_patched: i16,
    pub birds_vec: Option<[f64; 3]>,

    /// Passengers keyed by stable `entity_id`.
    pub passengers: Vec<PassengerInfo>,
    /// `Some(true)` if any extinguisher has `bActive == 1`; `None` in snap-log replay.
    pub extinguishers_active: Option<bool>,
    /// Remaining charge `[0.0..=1.0]` for currently active extinguishers (empty in snap-log replay).
    pub active_extinguisher_charges: Vec<f32>,
}

/// Per-crew seat summary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrewInfo {
    pub entity_id: u64,
    pub seat: SeatRef,
    pub is_local: bool,
}

/// Flight phase mirroring `ETJPhase`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum FlightPhase {
    Lobby = 0,
    Boarding = 1,
    Takeoff = 2,
    Cruise = 3,
    Approach = 4,
    Landed = 5,
    Results = 6,
    GameOver = 7,
}

impl FlightPhase {
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Lobby),
            1 => Some(Self::Boarding),
            2 => Some(Self::Takeoff),
            3 => Some(Self::Cruise),
            4 => Some(Self::Approach),
            5 => Some(Self::Landed),
            6 => Some(Self::Results),
            7 => Some(Self::GameOver),
            _ => None,
        }
    }

    pub const fn is_active_flight(self) -> bool {
        matches!(self, Self::Takeoff | Self::Cruise | Self::Approach)
    }

    pub const fn allows_hazard_alerts(self) -> bool {
        matches!(
            self,
            Self::Boarding | Self::Takeoff | Self::Cruise | Self::Approach
        )
    }
}

/// Active flight contract metadata and route information.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContractInfo {
    pub biome: u8,
    pub distance_km: f32,
    pub danger: u8,
    pub seed: i32,
    pub is_night: bool,
    /// Optional mountain ridge longitudinal position in meters (`TJContract::RidgeX`).
    #[serde(default)]
    pub ridge_x: Option<f32>,
    /// Optional mountain ridge altitude in meters (`TJContract::RidgeAlt`).
    #[serde(default)]
    pub ridge_alt: Option<f32>,
    pub weather_cells: Vec<WeatherCell>,
    /// Ordered route waypoints `(x_m, y_m, alt?)` from `TJContract.Way`. Empty if unavailable/replay.
    pub waypoints: Vec<Waypoint>,
}

/// Ordered route waypoint in world meters.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Waypoint {
    pub x: f32,
    pub y: f32,
    pub alt: Option<f32>,
}

/// Contract weather cell descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WeatherCell {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub kind: WeatherKind,
    pub power: f32,
}

/// Aircraft telemetry snapshot (Copy for cheap passing inside detectors).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FlightTelemetry {
    /// World X/Y in meters (`None` only in early v1 replay `run1_snap.log`).
    pub x: Option<f32>,
    pub y: Option<f32>,
    /// Altitude in meters (ground = 0, can go negative post-crash).
    pub alt: f32,
    /// Heading in degrees `[-180, 180]`: `0° = +X`, `+90° = +Y` (right).
    pub heading: f32,
    pub ap_heading: Option<f32>,
    pub ap_altitude: Option<f32>,
    pub pitch: f32,
    pub roll: f32,
    /// Airspeed in m/s.
    pub speed: f32,
    /// Vertical speed in m/s (negative = descent).
    pub vs: f32,
    /// Throttle `[0.0, 1.0]`.
    pub throttle: f32,
    /// Normalized remaining fuel `[0.0, 1.0]`.
    pub fuel: f32,
    /// Hull integrity `[0.0, 100.0]`.
    pub hull: f32,
    pub turb: Option<f32>,
    pub g_load: Option<f32>,
    pub g_feel: Option<f32>,
    pub ice_l: f32,
    pub ice_r: f32,
    pub yoke_x: Option<f32>,
    pub yoke_y: Option<f32>,
    /// Destination X in meters (`DistanceKm * 1000`).
    pub dest_x: f32,
    pub weather: WeatherKind,
    pub weather_power: f32,
    /// Unsigned lateral cross-track distance from route corridor in meters (`>= 0`).
    pub off_route: f32,
    /// World timestamp of last involuntary AP disconnect (`-100.0` when not tripped; `None` in replay).
    pub ap_trip_at: Option<f32>,
    pub flags: FlightFlags,
}

impl FlightTelemetry {
    /// Remaining longitudinal distance to destination threshold in meters (clamped `>= 0`).
    pub fn rem_m(&self) -> Option<f32> {
        let rem = self.dest_x - self.x?;
        rem.is_finite().then(|| rem.max(0.0))
    }
}

bitflags! {
    /// Packed 16-bit aircraft boolean flags from raw offsets `+0x64` (low byte) and `+0x65` (high byte).
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct FlightFlags: u16 {
        // Byte +0x64
        const AIRBORNE  = 1 << 0;
        const GEAR      = 1 << 1;
        const FLAPS     = 1 << 2;
        const AP        = 1 << 3;
        const BELT      = 1 << 4;
        const POWER     = 1 << 5;
        const ENG0      = 1 << 6;
        const ENG1      = 1 << 7;
        // Byte +0x65
        const STALL     = 1 << 8;
        const CRASHED   = 1 << 9;
        const LANDED    = 1 << 10;
        const SMOOTH    = 1 << 11;
        const DOOR_OPEN = 1 << 12;
        const DITCHED   = 1 << 13;
        const BOOST     = 1 << 14;
        const GPWS      = 1 << 15;
    }
}

impl FlightFlags {
    pub const fn from_raw_bytes(bits64: u8, bits65: u8) -> Self {
        Self::from_bits_truncate((bits64 as u16) | ((bits65 as u16) << 8))
    }
}

/// Weather enum mirroring `ETJWeather`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum WeatherKind {
    Clear = 0,
    Turbulence = 1,
    Storm = 2,
    Ice = 3,
    AirPockets = 4,
}

impl WeatherKind {
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Clear),
            1 => Some(Self::Turbulence),
            2 => Some(Self::Storm),
            3 => Some(Self::Ice),
            4 => Some(Self::AirPockets),
            _ => None,
        }
    }
}

/// Reference to a player's current seat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SeatRef {
    None,
    PilotSeat,
    CopilotSeat,
    PassengerSeat(i32),
    /// Raw `ETJStation` u8 value for any non-cockpit/non-passenger seat.
    Other(u8),
}

/// Interactive station kinds mirroring `ETJStation` (`0..=35`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum StationKind {
    None = 0,
    PilotSeat = 1,
    CopilotSeat = 2,
    Autopilot = 3,
    SeatbeltSign = 4,
    Gear = 5,
    Flaps = 6,
    MainDoor = 7,
    Ramp = 8,
    ExitL = 9,
    ExitR = 10,
    Coffee = 11,
    Fridge = 12,
    SodaFridge = 13,
    Microwave = 14,
    BagDispenser = 15,
    PillowBin = 16,
    TrashBin = 17,
    Seat = 18,
    FuseBox = 19,
    EngineL = 20,
    EngineR = 21,
    LavDoor = 22,
    Contract = 23,
    StartBoarding = 24,
    Shop = 25,
    CargoOffer = 26,
    Mirror = 27,
    Grill = 28,
    RoofHatch = 29,
    RoofExit = 30,
    Antenna = 31,
    Tug = 32,
    CargoNet = 33,
    HullLadder = 34,
    FreightDesk = 35,
}

impl StationKind {
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::None),
            1 => Some(Self::PilotSeat),
            2 => Some(Self::CopilotSeat),
            3 => Some(Self::Autopilot),
            4 => Some(Self::SeatbeltSign),
            5 => Some(Self::Gear),
            6 => Some(Self::Flaps),
            7 => Some(Self::MainDoor),
            8 => Some(Self::Ramp),
            9 => Some(Self::ExitL),
            10 => Some(Self::ExitR),
            11 => Some(Self::Coffee),
            12 => Some(Self::Fridge),
            13 => Some(Self::SodaFridge),
            14 => Some(Self::Microwave),
            15 => Some(Self::BagDispenser),
            16 => Some(Self::PillowBin),
            17 => Some(Self::TrashBin),
            18 => Some(Self::Seat),
            19 => Some(Self::FuseBox),
            20 => Some(Self::EngineL),
            21 => Some(Self::EngineR),
            22 => Some(Self::LavDoor),
            23 => Some(Self::Contract),
            24 => Some(Self::StartBoarding),
            25 => Some(Self::Shop),
            26 => Some(Self::CargoOffer),
            27 => Some(Self::Mirror),
            28 => Some(Self::Grill),
            29 => Some(Self::RoofHatch),
            30 => Some(Self::RoofExit),
            31 => Some(Self::Antenna),
            32 => Some(Self::Tug),
            33 => Some(Self::CargoNet),
            34 => Some(Self::HullLadder),
            35 => Some(Self::FreightDesk),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::PilotSeat => "PilotSeat",
            Self::CopilotSeat => "CopilotSeat",
            Self::Autopilot => "Autopilot",
            Self::SeatbeltSign => "SeatbeltSign",
            Self::Gear => "Gear",
            Self::Flaps => "Flaps",
            Self::MainDoor => "MainDoor",
            Self::Ramp => "Ramp",
            Self::ExitL => "ExitL",
            Self::ExitR => "ExitR",
            Self::Coffee => "Coffee",
            Self::Fridge => "Fridge",
            Self::SodaFridge => "SodaFridge",
            Self::Microwave => "Microwave",
            Self::BagDispenser => "BagDispenser",
            Self::PillowBin => "PillowBin",
            Self::TrashBin => "TrashBin",
            Self::Seat => "Seat",
            Self::FuseBox => "FuseBox",
            Self::EngineL => "EngineL",
            Self::EngineR => "EngineR",
            Self::LavDoor => "LavDoor",
            Self::Contract => "Contract",
            Self::StartBoarding => "StartBoarding",
            Self::Shop => "Shop",
            Self::CargoOffer => "CargoOffer",
            Self::Mirror => "Mirror",
            Self::Grill => "Grill",
            Self::RoofHatch => "RoofHatch",
            Self::RoofExit => "RoofExit",
            Self::Antenna => "Antenna",
            Self::Tug => "Tug",
            Self::CargoNet => "CargoNet",
            Self::HullLadder => "HullLadder",
            Self::FreightDesk => "FreightDesk",
        }
    }
}

impl fmt::Display for StationKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for StationKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "None" => Ok(Self::None),
            "PilotSeat" => Ok(Self::PilotSeat),
            "CopilotSeat" => Ok(Self::CopilotSeat),
            "Autopilot" => Ok(Self::Autopilot),
            "SeatbeltSign" => Ok(Self::SeatbeltSign),
            "Gear" => Ok(Self::Gear),
            "Flaps" => Ok(Self::Flaps),
            "MainDoor" => Ok(Self::MainDoor),
            "Ramp" => Ok(Self::Ramp),
            "ExitL" => Ok(Self::ExitL),
            "ExitR" => Ok(Self::ExitR),
            "Coffee" => Ok(Self::Coffee),
            "Fridge" => Ok(Self::Fridge),
            "SodaFridge" => Ok(Self::SodaFridge),
            "Microwave" => Ok(Self::Microwave),
            "BagDispenser" => Ok(Self::BagDispenser),
            "PillowBin" => Ok(Self::PillowBin),
            "TrashBin" => Ok(Self::TrashBin),
            "Seat" => Ok(Self::Seat),
            "FuseBox" => Ok(Self::FuseBox),
            "EngineL" => Ok(Self::EngineL),
            "EngineR" => Ok(Self::EngineR),
            "LavDoor" => Ok(Self::LavDoor),
            "Contract" => Ok(Self::Contract),
            "StartBoarding" => Ok(Self::StartBoarding),
            "Shop" => Ok(Self::Shop),
            "CargoOffer" => Ok(Self::CargoOffer),
            "Mirror" => Ok(Self::Mirror),
            "Grill" => Ok(Self::Grill),
            "RoofHatch" => Ok(Self::RoofHatch),
            "RoofExit" => Ok(Self::RoofExit),
            "Antenna" => Ok(Self::Antenna),
            "Tug" => Ok(Self::Tug),
            "CargoNet" => Ok(Self::CargoNet),
            "HullLadder" => Ok(Self::HullLadder),
            "FreightDesk" => Ok(Self::FreightDesk),
            _ => Err(format!("unknown StationKind: {s}")),
        }
    }
}

/// Composite map key for [`StationMap`].
///
/// Serializes as `"<Kind>:<index>"` (e.g. `"MainDoor:0"`) so [`StationMap`] round-trips
/// cleanly through string-keyed formats such as JSON and TOML.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StationKey {
    pub kind: StationKind,
    pub index: i32,
}

impl fmt::Display for StationKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.kind.as_str(), self.index)
    }
}

impl FromStr for StationKey {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (kind_str, idx_str) = s
            .split_once(':')
            .ok_or_else(|| format!("invalid StationKey format (expected Kind:index): {s}"))?;
        let kind = StationKind::from_str(kind_str)?;
        let index = idx_str
            .parse::<i32>()
            .map_err(|e| format!("invalid StationKey index '{idx_str}': {e}"))?;
        Ok(Self { kind, index })
    }
}

impl Serialize for StationKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for StationKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Self::from_str(&s).map_err(de::Error::custom)
    }
}

/// State of an interactive station.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StationState {
    pub state: u8,
    pub timer: f32,
    pub progress: f32,
    pub occupied: bool,
}

/// Validated map of interactive stations keyed by `(StationKind, index)`.
pub type StationMap = BTreeMap<StationKey, StationState>;

/// Hazard kinds mirroring `ETJHazard` (`0..=6`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum HazardKind {
    Fire = 0,
    Ice = 1,
    Breach = 2,
    Puddle = 3,
    Vomit = 4,
    Leak = 5,
    Overflow = 6,
}

impl HazardKind {
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Fire),
            1 => Some(Self::Ice),
            2 => Some(Self::Breach),
            3 => Some(Self::Puddle),
            4 => Some(Self::Vomit),
            5 => Some(Self::Leak),
            6 => Some(Self::Overflow),
            _ => None,
        }
    }
}

/// Active validated hazard actor snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HazardInfo {
    /// Stable per-actor ID (live: UObject pointer/InternalIndex; replay: synthetic slot-derived hash).
    pub entity_id: u64,
    pub kind: HazardKind,
    pub slot: i32,
    pub level: f32,
    pub progress: f32,
}

/// External airborne threat classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ThreatKind {
    /// High-speed oncoming threat (~235 m/s, kind=1).
    FastType1,
    /// Slow airborne obstacle (~3 m/s, kind=2).
    SlowType2,
    /// Confirmed bird flock (~8 m/s, kind=3 -> WinBroken / Breach).
    Birds,
    /// High-speed oncoming threat (~235 m/s, kind=5).
    FastType5,
    /// Unmapped non-zero future ThreatKind.
    Unknown(u8),
}

impl ThreatKind {
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => None,
            1 => Some(Self::FastType1),
            2 => Some(Self::SlowType2),
            3 => Some(Self::Birds),
            5 => Some(Self::FastType5),
            other => Some(Self::Unknown(other)),
        }
    }

    pub const fn is_birds(self) -> bool {
        matches!(self, Self::Birds)
    }
}

/// Active external threat descriptor (`ThreatPos` is static spawn position in game memory).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ThreatInfo {
    pub kind: ThreatKind,
    /// Initial spawn world position `(x, y, alt)` in meters (static in game memory).
    pub spawn_pos: [f64; 3],
    /// Constant velocity vector `(vx, vy, vz)` in m/s.
    pub vel: [f64; 3],
    pub born_world_s: f32,
    pub start_world_s: f32,
    pub yaw_deg: f32,
}

/// Passenger lifecycle state (`0..=8`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum PaxState {
    Offer = 0,
    Queue = 1,
    Boarding = 2,
    Seated = 3,
    Roaming = 4,
    Returning = 5,
    Limp = 6,
    Leaving = 7,
    Gone = 8,
}

impl PaxState {
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Offer),
            1 => Some(Self::Queue),
            2 => Some(Self::Boarding),
            3 => Some(Self::Seated),
            4 => Some(Self::Roaming),
            5 => Some(Self::Returning),
            6 => Some(Self::Limp),
            7 => Some(Self::Leaving),
            8 => Some(Self::Gone),
            _ => None,
        }
    }
}

/// Passenger service need (`0..=5`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum PaxNeed {
    None = 0,
    Meal = 1,
    Coffee = 2,
    Soda = 3,
    BarfBag = 4,
    Pillow = 5,
}

impl PaxNeed {
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::None),
            1 => Some(Self::Meal),
            2 => Some(Self::Coffee),
            3 => Some(Self::Soda),
            4 => Some(Self::BarfBag),
            5 => Some(Self::Pillow),
            _ => None,
        }
    }
}

/// Snapshot of a single passenger actor.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PassengerInfo {
    /// Stable per-actor identifier (live: UObject pointer; replay: deterministic synthetic id).
    pub entity_id: u64,
    pub state: PaxState,
    /// 0-based seat index (`0..=9`; `-1` if unassigned). Human seat number is `seat_index + 1`.
    pub seat_index: i32,
    pub buckled: bool,
    pub satisfaction: Option<f32>,
    pub need: Option<PaxNeed>,
    pub asleep: Option<bool>,
}
