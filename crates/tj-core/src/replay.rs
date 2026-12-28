use std::fs;
use std::path::Path;
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use thiserror::Error;

use crate::detectors::is_valid_hazard;
use crate::snapshot::{
    ContractInfo, FlightFlags, FlightPhase, FlightTelemetry, GameSnapshot, HazardInfo, HazardKind,
    PassengerInfo, PaxState, SeatRef, StationKey, StationKind, StationMap, StationState,
    ThreatInfo, ThreatKind, WeatherKind,
};
use crate::source::{
    AttachStatus, ReplayCommand, ReplayFormatVersion, ReplayRoleOverride, ReplayViewStatus,
    SnapshotSource, SourceEvent,
};

/// Minimum supported replay playback speed multiplier.
pub const REPLAY_MIN_SPEED: f32 = 0.25;
/// Maximum supported replay playback speed multiplier.
pub const REPLAY_MAX_SPEED: f32 = 16.0;

#[inline]
fn sanitize_speed(speed: f32) -> f32 {
    if speed.is_finite() {
        speed.clamp(REPLAY_MIN_SPEED, REPLAY_MAX_SPEED)
    } else {
        1.0
    }
}

/// Errors returned by [`SnapLogReplaySource`].
#[derive(Debug, Error)]
pub enum ReplayError {
    #[error("failed to read replay log '{path}': {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("replay log '{path}' contained zero valid snapshot lines")]
    EmptyLog { path: String },
}

/// Playback pacing mode for [`SnapLogReplaySource`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ReplaySpeed {
    /// Emit all snapshots immediately with zero sleep (for golden tests).
    Instant,
    /// Pace playback according to snapshot wall-clock deltas divided by multiplier.
    Realtime(f32),
}

/// Shared atomic playback controller bridged between `T2` (`AppCommand::ReplayControl`)
/// and `T1` (`SnapLogReplaySource`).
#[derive(Debug)]
pub struct ReplayController {
    paused: AtomicBool,
    speed_x100: AtomicU32,
    restart_req: AtomicBool,
    finished: AtomicBool,
    current_ms: AtomicU64,
    total_ms: AtomicU64,
    garbage_hazards: AtomicU64,
    garbage_stations: AtomicU64,
}

impl Default for ReplayController {
    fn default() -> Self {
        Self::new(1.0)
    }
}

impl ReplayController {
    pub fn new(initial_speed: f32) -> Self {
        let clamped = sanitize_speed(initial_speed);
        Self {
            paused: AtomicBool::new(false),
            speed_x100: AtomicU32::new((clamped * 100.0).round() as u32),
            restart_req: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            current_ms: AtomicU64::new(0),
            total_ms: AtomicU64::new(0),
            garbage_hazards: AtomicU64::new(0),
            garbage_stations: AtomicU64::new(0),
        }
    }

    pub fn apply_command(&self, cmd: ReplayCommand) {
        match cmd {
            ReplayCommand::TogglePause => {
                let prev = self.paused.load(Ordering::Relaxed);
                self.paused.store(!prev, Ordering::Relaxed);
            }
            ReplayCommand::SetSpeed(s) => {
                let clamped = sanitize_speed(s);
                self.speed_x100
                    .store((clamped * 100.0).round() as u32, Ordering::Relaxed);
            }
            ReplayCommand::Restart => {
                self.restart_req.store(true, Ordering::Relaxed);
                self.paused.store(false, Ordering::Relaxed);
                self.finished.store(false, Ordering::Relaxed);
            }
        }
    }

    pub fn speed(&self) -> f32 {
        (self.speed_x100.load(Ordering::Relaxed).max(25) as f32) / 100.0
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    /// True while a realtime replay is parked at EOF waiting for a `Restart` command.
    pub fn is_finished(&self) -> bool {
        self.finished.load(Ordering::Relaxed)
    }

    pub fn set_finished(&self, finished: bool) {
        self.finished.store(finished, Ordering::Relaxed);
    }

    pub fn garbage_hazards_filtered(&self) -> u64 {
        self.garbage_hazards.load(Ordering::Relaxed)
    }

    pub fn garbage_stations_filtered(&self) -> u64 {
        self.garbage_stations.load(Ordering::Relaxed)
    }

    pub fn view_status(&self) -> ReplayViewStatus {
        ReplayViewStatus {
            current_sec: self.current_ms.load(Ordering::Relaxed) as f32 / 1000.0,
            total_sec: self.total_ms.load(Ordering::Relaxed) as f32 / 1000.0,
            speed: self.speed(),
            paused: self.is_paused(),
            finished: self.is_finished(),
        }
    }
}

/// Offline replay source supporting v1 Legacy (`run1`), v1 Full (`run2`/`run3`),
/// and v2 Multi (`run4`/`run5`) snap logs.
pub struct SnapLogReplaySource {
    file_name: String,
    format_version: ReplayFormatVersion,
    speed: ReplaySpeed,
    role_override: ReplayRoleOverride,
    controller: Arc<ReplayController>,
    stop_flag: Arc<AtomicBool>,
    snapshots: Vec<GameSnapshot>,
    start_index: usize,
    cursor: usize,
    epoch_stride: u64,
    restart_count: u64,
    emitted_status: bool,
    parse_errors: u64,
    prev_emitted_ms: Option<u64>,
}

impl SnapLogReplaySource {
    pub fn new(
        path: impl AsRef<Path>,
        start_sec: f32,
        speed: ReplaySpeed,
        role_override: ReplayRoleOverride,
        controller: Arc<ReplayController>,
        stop_flag: Arc<AtomicBool>,
    ) -> Result<Self, ReplayError> {
        let path_ref = path.as_ref();
        let path_str = path_ref.to_string_lossy().into_owned();
        let file_name = path_ref
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path_str.clone());

        let text = fs::read_to_string(path_ref).map_err(|source| ReplayError::Io {
            path: path_str.clone(),
            source,
        })?;

        let parsed = parse_snap_log(&text);
        if parsed.snapshots.is_empty() {
            return Err(ReplayError::EmptyLog { path: path_str });
        }

        let total_ms = parsed
            .snapshots
            .last()
            .map(|s| s.captured_at_ms)
            .unwrap_or(0);
        controller.total_ms.store(total_ms, Ordering::Relaxed);
        controller
            .garbage_hazards
            .store(parsed.garbage_hazards_filtered, Ordering::Relaxed);
        controller
            .garbage_stations
            .store(parsed.garbage_stations_filtered, Ordering::Relaxed);

        let start_ms = (start_sec.max(0.0) * 1000.0) as u64;
        let start_index = parsed
            .snapshots
            .iter()
            .position(|s| s.captured_at_ms >= start_ms)
            .unwrap_or(parsed.snapshots.len());
        let epoch_stride = parsed
            .snapshots
            .iter()
            .map(|s| s.world_epoch)
            .max()
            .unwrap_or(1)
            .saturating_add(1);

        if let ReplaySpeed::Realtime(x) = speed {
            controller.apply_command(ReplayCommand::SetSpeed(x));
        }

        Ok(Self {
            file_name,
            format_version: parsed.format_version,
            speed,
            role_override,
            controller,
            stop_flag,
            snapshots: parsed.snapshots,
            start_index,
            cursor: start_index,
            epoch_stride,
            restart_count: 0,
            emitted_status: false,
            parse_errors: parsed.parse_errors,
            prev_emitted_ms: None,
        })
    }

    fn prepare_restart(&mut self) -> SourceEvent {
        let restart_idx = if self.start_index < self.snapshots.len() {
            self.start_index
        } else {
            0
        };
        self.cursor = restart_idx;
        self.prev_emitted_ms = None;
        self.controller.set_finished(false);
        self.restart_count = self.restart_count.saturating_add(1);
        let (base_epoch, start_ms) = self
            .snapshots
            .get(restart_idx)
            .map(|s| (s.world_epoch, s.captured_at_ms))
            .unwrap_or((1, 0));
        self.controller
            .current_ms
            .store(start_ms, Ordering::Relaxed);
        SourceEvent::WorldUnloaded {
            world_epoch: base_epoch
                .saturating_add(self.restart_count.saturating_mul(self.epoch_stride)),
            captured_at_ms: start_ms,
        }
    }

    pub fn format_version(&self) -> ReplayFormatVersion {
        self.format_version
    }

    pub fn frame_count(&self) -> usize {
        self.snapshots.len()
    }

    pub fn parse_errors(&self) -> u64 {
        self.parse_errors
    }

    pub fn garbage_hazards_filtered(&self) -> u64 {
        self.controller.garbage_hazards_filtered()
    }

    pub fn garbage_stations_filtered(&self) -> u64 {
        self.controller.garbage_stations_filtered()
    }
}

impl SnapshotSource for SnapLogReplaySource {
    fn next_event(&mut self) -> Option<SourceEvent> {
        if self.stop_flag.load(Ordering::Relaxed) {
            return None;
        }

        if !self.emitted_status {
            self.emitted_status = true;
            let mult = match self.speed {
                ReplaySpeed::Instant => 0.0,
                ReplaySpeed::Realtime(x) => sanitize_speed(x),
            };
            return Some(SourceEvent::AttachStatus(AttachStatus::Replay {
                file_name: self.file_name.clone(),
                format_version: self.format_version,
                speed_multiplier: mult,
            }));
        }

        // Handle live restart request by emitting synthetic WorldUnloaded to reset engine state
        if self.controller.restart_req.swap(false, Ordering::Relaxed) {
            return Some(self.prepare_restart());
        }

        // Wait while paused in realtime mode
        if matches!(self.speed, ReplaySpeed::Realtime(_)) {
            while self.controller.is_paused() {
                if self.stop_flag.load(Ordering::Relaxed) {
                    return None;
                }
                if self.controller.restart_req.swap(false, Ordering::Relaxed) {
                    return Some(self.prepare_restart());
                }
                thread::sleep(Duration::from_millis(25));
            }
        }

        let Some(mut snap) = self.snapshots.get(self.cursor).cloned() else {
            // EOF: Instant/test mode ends immediately (`None`, as before). Realtime mode parks
            // the source thread at EOF so "从头重播" (ReplayCommand::Restart) can revive it.
            return self.wait_after_eof();
        };

        // Pace in realtime mode using 25 ms stop-responsive slices
        if matches!(self.speed, ReplaySpeed::Realtime(_)) {
            if let Some(prev_ms) = self.prev_emitted_ms {
                let raw_dt_ms = snap.captured_at_ms.saturating_sub(prev_ms).min(2_000);
                let speed = self.controller.speed().max(REPLAY_MIN_SPEED);
                let mut wait_ms = (raw_dt_ms as f32 / speed) as u64;
                while wait_ms > 0 {
                    if self.stop_flag.load(Ordering::Relaxed) {
                        return None;
                    }
                    if self.controller.restart_req.swap(false, Ordering::Relaxed) {
                        return Some(self.prepare_restart());
                    }
                    let slice = wait_ms.min(25);
                    thread::sleep(Duration::from_millis(slice));
                    wait_ms = wait_ms.saturating_sub(slice);
                }
            }
        }

        // Guard against a restart requested right as the final frame was prepared
        if self.controller.restart_req.swap(false, Ordering::Relaxed) {
            return Some(self.prepare_restart());
        }

        snap.world_epoch = snap
            .world_epoch
            .saturating_add(self.restart_count.saturating_mul(self.epoch_stride));
        self.prev_emitted_ms = Some(snap.captured_at_ms);
        self.controller
            .current_ms
            .store(snap.captured_at_ms, Ordering::Relaxed);
        self.cursor += 1;

        match self.role_override {
            ReplayRoleOverride::Auto => {}
            ReplayRoleOverride::Pilot => snap.local_seat = SeatRef::PilotSeat,
            ReplayRoleOverride::Copilot => snap.local_seat = SeatRef::CopilotSeat,
        }

        Some(SourceEvent::Snapshot(snap))
    }
}

impl SnapLogReplaySource {
    /// Waits at EOF in realtime mode until `Restart` or stop. Instant mode returns `None`
    /// immediately so golden/test loops terminate.
    fn wait_after_eof(&mut self) -> Option<SourceEvent> {
        if !matches!(self.speed, ReplaySpeed::Realtime(_)) {
            return None;
        }
        self.controller.set_finished(true);
        loop {
            if self.stop_flag.load(Ordering::Relaxed) {
                return None;
            }
            if self.controller.restart_req.swap(false, Ordering::Relaxed) {
                return Some(self.prepare_restart());
            }
            thread::sleep(Duration::from_millis(25));
        }
    }
}

struct ParsedLog {
    format_version: ReplayFormatVersion,
    snapshots: Vec<GameSnapshot>,
    parse_errors: u64,
    garbage_hazards_filtered: u64,
    garbage_stations_filtered: u64,
}

fn parse_snap_log(text: &str) -> ParsedLog {
    let mut snapshots = Vec::new();
    let mut parse_errors = 0u64;
    let mut garbage_hazards_filtered = 0u64;
    let mut garbage_stations_filtered = 0u64;

    let mut has_xy = false;
    let mut has_v2 = false;

    let mut base_wall_ms: Option<i64> = None;
    let mut prev_wall_ms: Option<i64> = None;
    let mut day_offset_ms: i64 = 0;

    let mut world_epoch: u64 = 1;
    let mut prev_phase_start: Option<f32> = None;
    let mut last_plane_present_ms: Option<u64> = None;

    for (line_idx, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || !line.starts_with('[') {
            continue;
        }
        let Some(close_bracket) = line.find(']') else {
            parse_errors += 1;
            continue;
        };

        let header = &line[1..close_bracket];
        let body = line[close_bracket + 1..].trim();

        let Some(wall_ms) = parse_wall_clock_ms(header) else {
            parse_errors += 1;
            continue;
        };

        if let Some(prev_w) = prev_wall_ms {
            if wall_ms + 3_600_000 < prev_w {
                day_offset_ms += 86_400_000;
            }
        }
        prev_wall_ms = Some(wall_ms);

        let abs_ms = wall_ms + day_offset_ms;
        let base = *base_wall_ms.get_or_insert(abs_ms);
        let captured_at_ms = abs_ms.saturating_sub(base) as u64;

        let mut phase = FlightPhase::Lobby;
        let mut phase_start = 0.0f32;
        let mut seat = SeatRef::None;
        let mut crew_count = 1u8;
        let mut flight: Option<FlightTelemetry> = None;
        let mut flags = FlightFlags::empty();
        let mut threat: Option<ThreatInfo> = None;
        let mut window_broken = 0i16;
        let mut window_patched = 0i16;
        let mut birds_vec: Option<[f64; 3]> = None;
        let mut stations = StationMap::new();
        let mut hazards = Vec::new();
        let mut passengers = Vec::new();
        let mut pax_telemetry_available = false;

        for part in body.split(" | ") {
            let p = part.trim();
            if p.is_empty() {
                continue;
            }
            if let Some(rest) = p.strip_prefix("Ph=") {
                if let Some((ph, ps)) = parse_phase(rest) {
                    phase = ph;
                    phase_start = ps;
                } else {
                    parse_errors += 1;
                }
            } else if let Some(rest) = p.strip_prefix("seat=") {
                seat = parse_seat(rest);
            } else if let Some(rest) = p.strip_prefix("crews=") {
                has_v2 = true;
                if let Some(first) = rest.split('/').next() {
                    if let Ok(c) = first.parse::<u8>() {
                        crew_count = c.max(1);
                    }
                }
            } else if p.starts_with("Alt=") {
                match parse_flight_telemetry(p) {
                    Some((ft, saw_xy)) => {
                        if saw_xy {
                            has_xy = true;
                        }
                        flight = Some(ft);
                    }
                    None => parse_errors += 1,
                }
            } else if let Some(rest) = p.strip_prefix("flags=") {
                flags = parse_flags(rest);
            } else if let Some(rest) = p.strip_prefix("THREAT[") {
                if let Some(inner) = rest.strip_suffix(']') {
                    let (t, wb, wp, bv) = parse_threat(inner);
                    threat = t;
                    window_broken = wb;
                    window_patched = wp;
                    birds_vec = bv;
                } else {
                    parse_errors += 1;
                }
            } else if let Some(rest) = p.strip_prefix("stations{") {
                if let Some(inner) = rest.strip_suffix('}') {
                    let (map, filtered) = parse_stations(inner);
                    stations = map;
                    garbage_stations_filtered += filtered;
                } else {
                    parse_errors += 1;
                }
            } else if let Some(rest) = p.strip_prefix("hazards={") {
                if let Some(inner) = rest.strip_suffix('}') {
                    let (list, filtered) = parse_hazards(inner);
                    hazards = list;
                    garbage_hazards_filtered += filtered;
                } else {
                    parse_errors += 1;
                }
            } else if let Some(rest) = p.strip_prefix("pax{") {
                has_v2 = true;
                pax_telemetry_available = true;
                if let Some(inner) = rest.strip_suffix('}') {
                    passengers = parse_pax(inner);
                } else {
                    parse_errors += 1;
                }
            } else if p.starts_with("players=") || p.starts_with("crewseats=") {
                has_v2 = true;
            } else if p.starts_with("smoke=") {
                // optional v2 metadata segment
            }
        }

        if let Some(ft) = flight.as_mut() {
            ft.flags = flags;
        }

        // World-epoch bump detection (server switch / long missing-plane gap)
        let phase_rollback = phase != FlightPhase::Lobby
            && prev_phase_start.is_some_and(|prev| phase_start + 10.0 < prev);
        let plane_gap = flight.is_none()
            && last_plane_present_ms
                .is_some_and(|last| captured_at_ms.saturating_sub(last) > 5_000);
        if phase_rollback || plane_gap {
            world_epoch = world_epoch.saturating_add(1);
            if plane_gap {
                last_plane_present_ms = None;
            }
        }
        if flight.is_some() {
            last_plane_present_ms = Some(captured_at_ms);
        }
        if !(phase == FlightPhase::Lobby && phase_start == 0.0) {
            prev_phase_start = Some(phase_start);
        }

        let contract = flight
            .filter(|f| f.dest_x > 0.0 && phase != FlightPhase::Lobby)
            .map(|f| ContractInfo {
                biome: 0,
                distance_km: f.dest_x / 1000.0,
                danger: 0,
                seed: 0,
                is_night: false,
                ridge_x: None,
                ridge_alt: None,
                weather_cells: Vec::new(),
                waypoints: Vec::new(),
            });

        snapshots.push(GameSnapshot {
            seq: line_idx as u64,
            world_epoch,
            captured_at_ms,
            phase,
            phase_start,
            money: None,
            quota: None,
            quota_earned: None,
            flights_left: None,
            seats_taken: None,
            gate_open: None,
            contract,
            flight,
            local_seat: seat,
            crew_count,
            crews: Vec::new(),
            pax_telemetry_available,
            stations,
            hazards,
            threat,
            window_broken,
            window_patched,
            birds_vec,
            passengers,
            extinguishers_active: None,
            active_extinguisher_charges: Vec::new(),
        });
    }

    let format_version = if has_v2 {
        ReplayFormatVersion::V2Multi
    } else if has_xy {
        ReplayFormatVersion::V1Full
    } else {
        ReplayFormatVersion::V1Legacy
    };

    ParsedLog {
        format_version,
        snapshots,
        parse_errors,
        garbage_hazards_filtered,
        garbage_stations_filtered,
    }
}

#[inline]
fn parse_finite_f32(v: &str) -> Option<f32> {
    v.parse::<f32>().ok().filter(|f| f.is_finite())
}

fn parse_wall_clock_ms(header: &str) -> Option<i64> {
    let time_part = header.split_whitespace().next()?;
    let (hms, ms_str) = time_part.split_once('.')?;
    let mut it = hms.split(':');
    let h: i64 = it.next()?.parse().ok()?;
    let m: i64 = it.next()?.parse().ok()?;
    let s: i64 = it.next()?.parse().ok()?;
    if ms_str.is_empty() || !ms_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let ms_bytes = ms_str.as_bytes();
    let d0 = (ms_bytes[0] - b'0') as i64;
    let d1 = ms_bytes.get(1).map_or(0, |&b| (b - b'0') as i64);
    let d2 = ms_bytes.get(2).map_or(0, |&b| (b - b'0') as i64);
    let ms = d0 * 100 + d1 * 10 + d2;
    Some(((h * 3600) + (m * 60) + s) * 1000 + ms)
}

fn parse_phase(s: &str) -> Option<(FlightPhase, f32)> {
    let (name, rest) = s.split_once('(')?;
    let ps_str = rest.strip_suffix(')')?;
    let phase = match name {
        "Lobby" => FlightPhase::Lobby,
        "Boarding" => FlightPhase::Boarding,
        "Takeoff" => FlightPhase::Takeoff,
        "Cruise" => FlightPhase::Cruise,
        "Approach" => FlightPhase::Approach,
        "Landed" => FlightPhase::Landed,
        "Results" => FlightPhase::Results,
        "GameOver" => FlightPhase::GameOver,
        other => other.parse::<u8>().ok().and_then(FlightPhase::from_u8)?,
    };
    let ps = if ps_str == "None" {
        0.0
    } else {
        parse_finite_f32(ps_str).unwrap_or(0.0)
    };
    Some((phase, ps))
}

fn parse_seat(s: &str) -> SeatRef {
    match s {
        "None" => SeatRef::None,
        "PilotSeat" => SeatRef::PilotSeat,
        "CopilotSeat" => SeatRef::CopilotSeat,
        _ => {
            if let Some(inner) = s.strip_prefix("Seat[").and_then(|r| r.strip_suffix(']')) {
                if let Ok(idx) = inner.parse::<i32>() {
                    return SeatRef::PassengerSeat(idx);
                }
            }
            if let Some(other) = s.strip_prefix("other:") {
                let kind_u8 = other
                    .parse::<u8>()
                    .ok()
                    .or_else(|| StationKind::from_str(other).ok().map(|k| k as u8))
                    .unwrap_or(0);
                return SeatRef::Other(kind_u8);
            }
            SeatRef::None
        }
    }
}

fn parse_flight_telemetry(s: &str) -> Option<(FlightTelemetry, bool)> {
    let mut ft = FlightTelemetry {
        x: None,
        y: None,
        alt: 0.0,
        heading: 0.0,
        ap_heading: None,
        ap_altitude: None,
        pitch: 0.0,
        roll: 0.0,
        speed: 0.0,
        vs: 0.0,
        throttle: 0.0,
        fuel: 0.0,
        hull: 0.0,
        turb: None,
        g_load: None,
        g_feel: None,
        ice_l: 0.0,
        ice_r: 0.0,
        yoke_x: None,
        yoke_y: None,
        dest_x: 0.0,
        weather: WeatherKind::Clear,
        weather_power: 0.0,
        off_route: 0.0,
        ap_trip_at: None,
        flags: FlightFlags::empty(),
    };
    let mut saw_xy = false;

    for tok in s.split_whitespace() {
        let Some((k, v)) = tok.split_once('=') else {
            continue;
        };
        match k {
            "Alt" => ft.alt = parse_finite_f32(v)?,
            "Spd" => ft.speed = parse_finite_f32(v)?,
            "Hdg" => ft.heading = parse_finite_f32(v)?,
            "Pitch" => ft.pitch = parse_finite_f32(v)?,
            "Roll" => ft.roll = parse_finite_f32(v)?,
            "VS" => ft.vs = parse_finite_f32(v)?,
            "Thr" => ft.throttle = parse_finite_f32(v)?,
            "Fuel" => ft.fuel = parse_finite_f32(v)?,
            "Hull" => ft.hull = parse_finite_f32(v)?,
            "IceL" => ft.ice_l = parse_finite_f32(v)?,
            "IceR" => ft.ice_r = parse_finite_f32(v)?,
            "Off" => ft.off_route = parse_finite_f32(v)?,
            "Dest" => ft.dest_x = parse_finite_f32(v)?,
            "X" => {
                if let Some(val) = parse_finite_f32(v) {
                    ft.x = Some(val);
                    saw_xy = true;
                }
            }
            "Y" => {
                if let Some(val) = parse_finite_f32(v) {
                    ft.y = Some(val);
                    saw_xy = true;
                }
            }
            "Wx" => {
                if let Some((w_name, w_pow)) = v.split_once('/') {
                    ft.weather = match w_name {
                        "Clear" => WeatherKind::Clear,
                        "Turbulence" => WeatherKind::Turbulence,
                        "Storm" => WeatherKind::Storm,
                        "Ice" => WeatherKind::Ice,
                        "AirPockets" => WeatherKind::AirPockets,
                        other => other
                            .parse::<u8>()
                            .ok()
                            .and_then(WeatherKind::from_u8)
                            .unwrap_or(WeatherKind::Clear),
                    };
                    ft.weather_power = parse_finite_f32(w_pow).unwrap_or(0.0);
                }
            }
            _ => {}
        }
    }

    Some((ft, saw_xy))
}

fn parse_flags(s: &str) -> FlightFlags {
    let mut flags = FlightFlags::empty();
    for tok in s.split(',') {
        match tok.trim() {
            "Airborne" => flags |= FlightFlags::AIRBORNE,
            "Gear" => flags |= FlightFlags::GEAR,
            "Flaps" => flags |= FlightFlags::FLAPS,
            "AP" => flags |= FlightFlags::AP,
            "Belt" => flags |= FlightFlags::BELT,
            "Power" => flags |= FlightFlags::POWER,
            "Eng0" => flags |= FlightFlags::ENG0,
            "Eng1" => flags |= FlightFlags::ENG1,
            "Stall" => flags |= FlightFlags::STALL,
            "Crashed" => flags |= FlightFlags::CRASHED,
            "Landed" => flags |= FlightFlags::LANDED,
            "Smooth" => flags |= FlightFlags::SMOOTH,
            "DoorOpen" => flags |= FlightFlags::DOOR_OPEN,
            "Ditched" => flags |= FlightFlags::DITCHED,
            "Boost" => flags |= FlightFlags::BOOST,
            "Gpws" => flags |= FlightFlags::GPWS,
            _ => {}
        }
    }
    flags
}

fn parse_vec3_paren(s: &str) -> Option<[f64; 3]> {
    let inner = s.strip_prefix('(')?.strip_suffix(')')?;
    let mut it = inner.split(',');
    let x = it.next()?.trim().parse::<f64>().ok()?;
    let y = it.next()?.trim().parse::<f64>().ok()?;
    let z = it.next()?.trim().parse::<f64>().ok()?;
    if x.is_finite() && y.is_finite() && z.is_finite() {
        Some([x, y, z])
    } else {
        None
    }
}

fn parse_hex_vec3(hex: &str) -> Option<[f64; 3]> {
    if hex == "-" || hex.len() != 48 {
        return None;
    }
    let mut bytes = [0u8; 24];
    for i in 0..24 {
        bytes[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    let x = f64::from_le_bytes(bytes[0..8].try_into().ok()?);
    let y = f64::from_le_bytes(bytes[8..16].try_into().ok()?);
    let z = f64::from_le_bytes(bytes[16..24].try_into().ok()?);
    if x.is_finite() && y.is_finite() && z.is_finite() {
        Some([x, y, z])
    } else {
        None
    }
}

fn parse_threat(inner: &str) -> (Option<ThreatInfo>, i16, i16, Option<[f64; 3]>) {
    let mut kind_u8 = 0u8;
    let mut spawn_pos = [0.0; 3];
    let mut vel = [0.0; 3];
    let mut born = 0.0f32;
    let mut start = 0.0f32;
    let mut yaw = 0.0f32;
    let mut win_broken = 0i16;
    let mut win_patched = 0i16;
    let mut birds_vec = None;

    // Extract pos=(...) and vel=(...) safely before whitespace splitting
    let mut rest = inner.to_owned();
    if let Some(pos_val) = extract_paren_field(&mut rest, "pos=") {
        if let Some(v) = parse_vec3_paren(&pos_val) {
            spawn_pos = v;
        }
    }
    if let Some(vel_val) = extract_paren_field(&mut rest, "vel=") {
        if let Some(v) = parse_vec3_paren(&vel_val) {
            vel = v;
        }
    }

    for tok in rest.split_whitespace() {
        let Some((k, v)) = tok.split_once('=') else {
            continue;
        };
        match k {
            "kind" => kind_u8 = v.parse().unwrap_or(0),
            "born" => born = parse_finite_f32(v).unwrap_or(0.0),
            "start" => start = parse_finite_f32(v).unwrap_or(0.0),
            "yaw" => yaw = parse_finite_f32(v).unwrap_or(0.0),
            "birds" => birds_vec = parse_hex_vec3(v),
            "win" => {
                if let Some((a, b)) = v.split_once('/') {
                    win_broken = a.parse().unwrap_or(0);
                    win_patched = b.parse().unwrap_or(0);
                }
            }
            _ => {}
        }
    }

    let threat = ThreatKind::from_u8(kind_u8).map(|kind| ThreatInfo {
        kind,
        spawn_pos,
        vel,
        born_world_s: born,
        start_world_s: start,
        yaw_deg: yaw,
    });
    (threat, win_broken, win_patched, birds_vec)
}

fn extract_paren_field(buf: &mut String, prefix: &str) -> Option<String> {
    let start = buf.find(prefix)?;
    let val_start = start + prefix.len();
    let rel_end = buf[val_start..].find(')')?;
    let val_end = val_start + rel_end + 1;
    let extracted = buf[val_start..val_end].to_owned();
    buf.replace_range(start..val_end, "");
    Some(extracted)
}

fn parse_stations(inner: &str) -> (StationMap, u64) {
    let mut map = StationMap::new();
    let mut filtered = 0u64;
    let mut pos = 0usize;
    let bytes = inner.as_bytes();

    while pos < bytes.len() {
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= bytes.len() {
            break;
        }
        let Some(eq_rel) = inner[pos..].find('=') else {
            break;
        };
        let key_str = inner[pos..pos + eq_rel].trim();
        let val_start = pos + eq_rel + 1;
        let Some(close_rel) = inner[val_start..].find(')') else {
            break;
        };
        let val_str = inner[val_start..val_start + close_rel + 1].trim();
        pos = val_start + close_rel + 1;

        let (kind_name, idx) = if let Some((kn, idx_part)) = key_str.split_once('[') {
            match idx_part
                .strip_suffix(']')
                .and_then(|s| s.parse::<i32>().ok())
            {
                Some(i) => (kn, i),
                None => {
                    filtered += 1;
                    continue;
                }
            }
        } else {
            (key_str, 0)
        };

        let Ok(kind) = StationKind::from_str(kind_name) else {
            filtered += 1;
            continue;
        };
        if !(-1..=40).contains(&idx) {
            filtered += 1;
            continue;
        }

        let Some(tuple_inner) = val_str.strip_prefix('(').and_then(|s| s.strip_suffix(')')) else {
            filtered += 1;
            continue;
        };
        let mut it = tuple_inner.split(',');
        let (Some(st_s), Some(tm_s), Some(pr_s), Some(oc_s)) =
            (it.next(), it.next(), it.next(), it.next())
        else {
            filtered += 1;
            continue;
        };

        let (Ok(state), Ok(timer), Ok(progress), Ok(occ)) = (
            st_s.trim().parse::<u8>(),
            tm_s.trim().parse::<f32>(),
            pr_s.trim().parse::<f32>(),
            oc_s.trim().parse::<u8>(),
        ) else {
            filtered += 1;
            continue;
        };

        if state > 3 || !timer.is_finite() || !progress.is_finite() || progress.abs() > 10.0 {
            filtered += 1;
            continue;
        }

        map.insert(
            StationKey { kind, index: idx },
            StationState {
                state,
                timer,
                progress,
                occupied: occ != 0,
            },
        );
    }

    (map, filtered)
}

fn parse_hazards(inner: &str) -> (Vec<HazardInfo>, u64) {
    let mut out = Vec::new();
    let mut filtered = 0u64;
    if inner.trim().is_empty() {
        return (out, 0);
    }

    for entry in inner.split(',') {
        let e = entry.trim();
        if e.is_empty() {
            continue;
        }
        let Some((k_raw, v_raw)) = e.split_once(':') else {
            filtered += 1;
            continue;
        };
        let key = k_raw.trim().trim_matches('\'').trim_matches('"');
        let val = v_raw.trim().trim_matches('\'').trim_matches('"');

        let Some((kind_str, slot_str)) = key.split_once('#') else {
            filtered += 1;
            continue;
        };
        let kind = match kind_str {
            "Fire" => HazardKind::Fire,
            "Ice" => HazardKind::Ice,
            "Breach" => HazardKind::Breach,
            "Puddle" => HazardKind::Puddle,
            "Vomit" => HazardKind::Vomit,
            "Leak" => HazardKind::Leak,
            "Overflow" => HazardKind::Overflow,
            _ => {
                filtered += 1;
                continue;
            }
        };
        let Ok(slot) = slot_str.parse::<i32>() else {
            filtered += 1;
            continue;
        };

        let mut lvl = f32::NAN;
        let mut prog = f32::NAN;
        for kv in val.split_whitespace() {
            if let Some(s) = kv.strip_prefix("lvl=") {
                lvl = s.parse().unwrap_or(f32::NAN);
            } else if let Some(s) = kv.strip_prefix("prog=") {
                prog = s.parse().unwrap_or(f32::NAN);
            }
        }

        let info = HazardInfo {
            entity_id: (((kind as u64) + 1) << 32) ^ (slot as u32 as u64),
            kind,
            slot,
            level: lvl,
            progress: prog,
        };
        if is_valid_hazard(&info) {
            out.push(info);
        } else {
            filtered += 1;
        }
    }

    (out, filtered)
}

fn parse_pax(inner: &str) -> Vec<PassengerInfo> {
    let mut out = Vec::new();
    for (idx, tok) in inner.split_whitespace().enumerate() {
        if tok.starts_with("buckled=") || tok.starts_with("total=") {
            continue;
        }
        let Some((seat_s, rest)) = tok.split_once(':') else {
            continue;
        };
        let Ok(seat_index) = seat_s.parse::<i32>() else {
            continue;
        };
        if !(-1..=40).contains(&seat_index) {
            continue;
        }
        let Some((st4, bclose_s)) = rest.split_once('/') else {
            continue;
        };
        let state = match st4 {
            "Offe" => PaxState::Offer,
            "Queu" => PaxState::Queue,
            "Boar" => PaxState::Boarding,
            "Seat" => PaxState::Seated,
            "Roam" => PaxState::Roaming,
            "Retu" => PaxState::Returning,
            "Limp" => PaxState::Limp,
            "Leav" => PaxState::Leaving,
            "Gone" => PaxState::Gone,
            _ => continue,
        };
        let Ok(bclose) = bclose_s.parse::<u8>() else {
            continue;
        };
        if bclose > 1 {
            continue;
        }
        out.push(PassengerInfo {
            entity_id: idx as u64,
            state,
            seat_index,
            buckled: bclose == 1,
            satisfaction: None,
            need: None,
            asleep: None,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_speed_constants_and_nan_sanitization() {
        assert!((REPLAY_MIN_SPEED - 0.25).abs() < f32::EPSILON);
        assert!((REPLAY_MAX_SPEED - 16.0).abs() < f32::EPSILON);

        assert!((ReplayController::new(f32::NAN).speed() - 1.0).abs() < f32::EPSILON);
        assert!((ReplayController::new(f32::INFINITY).speed() - 1.0).abs() < f32::EPSILON);
        assert!((ReplayController::new(f32::NEG_INFINITY).speed() - 1.0).abs() < f32::EPSILON);
        assert!((ReplayController::new(20.0).speed() - 16.0).abs() < f32::EPSILON);
        assert!((ReplayController::new(0.1).speed() - 0.25).abs() < f32::EPSILON);

        let ctrl = ReplayController::new(4.0);
        ctrl.apply_command(ReplayCommand::SetSpeed(f32::NAN));
        assert!((ctrl.speed() - 1.0).abs() < f32::EPSILON);
        ctrl.apply_command(ReplayCommand::SetSpeed(99.0));
        assert!((ctrl.speed() - REPLAY_MAX_SPEED).abs() < f32::EPSILON);
    }

    #[test]
    fn parse_snap_log_edge_cases() {
        // Fractional ms right-pad/truncate, non-finite rejection, X=bad, malformed hazard,
        // Lobby(None) no epoch bump, and multi-line plane_gap bumping once.
        let log = "\
[12:00:00.5] Ph=Landed(1000.0) | seat=PilotSeat | Alt=0.0 Spd=0.0 Hdg=0.0 Pitch=0.0 Roll=0.0 VS=0.0 Thr=0.0 Fuel=0.5 Hull=90.0 IceL=0.0 IceR=0.0 Off=0.0 Dest=10000.0 X=bad Y=10.0 | flags=Landed | hazards={malformed_entry}
[12:00:00.6234] Ph=Lobby(None) | seat=None
[12:00:03.000] Ph=Lobby(None) | seat=None
[12:00:06.000] Ph=Lobby(None) | seat=None
[12:00:07.000] Ph=Lobby(None) | seat=None
[12:00:08.000] Ph=Cruise(1010.0) | seat=PilotSeat | Alt=nan Spd=100.0 Hdg=0.0 Pitch=0.0 Roll=0.0 VS=0.0 Thr=0.5 Fuel=0.5 Hull=90.0 IceL=0.0 IceR=0.0 Off=0.0 Dest=10000.0
";
        let parsed = parse_snap_log(log);
        assert_eq!(parsed.snapshots.len(), 6);
        assert_eq!(parsed.parse_errors, 1, "Alt=nan line must be counted as parse error");
        assert_eq!(parsed.garbage_hazards_filtered, 1, "malformed hazard must be counted");

        // Line 0: .5 -> 500 ms (base 0); line 1: .6234 -> 623 ms (delta 123 ms)
        assert_eq!(parsed.snapshots[0].captured_at_ms, 0);
        assert_eq!(parsed.snapshots[1].captured_at_ms, 123);
        assert_eq!(parsed.snapshots[0].flight.unwrap().x, None);
        assert_eq!(parsed.snapshots[0].flight.unwrap().y, Some(10.0));
        assert_eq!(parsed.format_version, ReplayFormatVersion::V1Full);

        // Lobby(None) at 123 ms & 2500 ms must keep epoch 1; gap > 5000 ms at 5500 ms bumps once to 2
        assert_eq!(parsed.snapshots[0].world_epoch, 1);
        assert_eq!(parsed.snapshots[1].world_epoch, 1);
        assert_eq!(parsed.snapshots[2].world_epoch, 1);
        assert_eq!(parsed.snapshots[3].world_epoch, 2);
        assert_eq!(parsed.snapshots[4].world_epoch, 2);
        assert!(parsed.snapshots[5].flight.is_none());
        assert_eq!(parsed.snapshots[5].world_epoch, 2);
    }

    #[test]
    fn parse_xy_bad_does_not_mark_v1_full() {
        let log = "\
[12:00:00.000] Ph=Cruise(10.0) | seat=PilotSeat | Alt=500.0 Spd=100.0 Hdg=0.0 Pitch=0.0 Roll=0.0 VS=0.0 Thr=0.5 Fuel=0.5 Hull=90.0 IceL=0.0 IceR=0.0 Off=0.0 Dest=10000.0 X=bad Y=oops
";
        let parsed = parse_snap_log(log);
        assert_eq!(parsed.format_version, ReplayFormatVersion::V1Legacy);
        assert_eq!(parsed.snapshots[0].flight.unwrap().x, None);
        assert_eq!(parsed.snapshots[0].flight.unwrap().y, None);
    }

    #[test]
    fn replay_restart_emits_world_unloaded_with_matching_epoch() {
        let path = std::env::temp_dir().join(format!(
            "tj_core_restart_test_{}.log",
            std::process::id()
        ));
        let log = "\
[12:00:00.000] Ph=Cruise(10.0) | seat=PilotSeat | Alt=500.0 Spd=100.0 Hdg=0.0 Pitch=0.0 Roll=0.0 VS=0.0 Thr=0.5 Fuel=0.8 Hull=100.0 IceL=0.0 IceR=0.0 Off=0.0 Dest=10000.0 X=1000.0 Y=0.0 | flags=Airborne,Power,Eng0,Eng1
[12:00:00.500] Ph=Cruise(10.0) | seat=PilotSeat | Alt=500.0 Spd=100.0 Hdg=0.0 Pitch=0.0 Roll=0.0 VS=0.0 Thr=0.5 Fuel=0.8 Hull=100.0 IceL=0.0 IceR=0.0 Off=0.0 Dest=10000.0 X=1050.0 Y=0.0 | flags=Airborne,Power,Eng0,Eng1
";
        fs::write(&path, log).expect("write temp log");

        let ctrl = Arc::new(ReplayController::new(1.0));
        let stop = Arc::new(AtomicBool::new(false));
        let mut src = SnapLogReplaySource::new(
            &path,
            0.0,
            ReplaySpeed::Instant,
            ReplayRoleOverride::Auto,
            Arc::clone(&ctrl),
            stop,
        )
        .expect("open temp replay");

        let status_ev = src.next_event();
        assert!(matches!(status_ev, Some(SourceEvent::AttachStatus(AttachStatus::Replay { .. }))));

        let first_epoch = match src.next_event() {
            Some(SourceEvent::Snapshot(s)) => s.world_epoch,
            other => panic!("expected snapshot, got {other:?}"),
        };
        assert!(matches!(src.next_event(), Some(SourceEvent::Snapshot(_))));

        ctrl.apply_command(ReplayCommand::Restart);
        let reset_epoch = match src.next_event() {
            Some(SourceEvent::WorldUnloaded { world_epoch, captured_at_ms }) => {
                assert_eq!(captured_at_ms, 0);
                world_epoch
            }
            other => panic!("expected WorldUnloaded, got {other:?}"),
        };
        assert!(reset_epoch > first_epoch);

        let restarted_epoch = match src.next_event() {
            Some(SourceEvent::Snapshot(s)) => s.world_epoch,
            other => panic!("expected restarted snapshot, got {other:?}"),
        };
        assert_eq!(restarted_epoch, reset_epoch);

        // Instant mode still terminates at EOF (never parks like realtime mode).
        assert!(matches!(src.next_event(), Some(SourceEvent::Snapshot(_))));
        assert!(src.next_event().is_none());

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn realtime_replay_parks_at_eof_and_restarts_on_demand() {
        let path = std::env::temp_dir().join(format!(
            "tj_core_realtime_eof_test_{}.log",
            std::process::id()
        ));
        let log = "\
[12:00:00.000] Ph=Cruise(10.0) | seat=PilotSeat | Alt=500.0 Spd=100.0 Hdg=0.0 Pitch=0.0 Roll=0.0 VS=0.0 Thr=0.5 Fuel=0.8 Hull=100.0 IceL=0.0 IceR=0.0 Off=0.0 Dest=10000.0 X=1000.0 Y=0.0 | flags=Airborne,Power,Eng0,Eng1
[12:00:00.500] Ph=Cruise(10.0) | seat=PilotSeat | Alt=500.0 Spd=100.0 Hdg=0.0 Pitch=0.0 Roll=0.0 VS=0.0 Thr=0.5 Fuel=0.8 Hull=100.0 IceL=0.0 IceR=0.0 Off=0.0 Dest=10000.0 X=1050.0 Y=0.0 | flags=Airborne,Power,Eng0,Eng1
";
        fs::write(&path, log).expect("write temp log");

        let ctrl = Arc::new(ReplayController::new(16.0));
        let stop = Arc::new(AtomicBool::new(false));
        let mut src = SnapLogReplaySource::new(
            &path,
            0.0,
            ReplaySpeed::Realtime(16.0),
            ReplayRoleOverride::Auto,
            Arc::clone(&ctrl),
            Arc::clone(&stop),
        )
        .expect("open temp replay");

        assert!(matches!(
            src.next_event(),
            Some(SourceEvent::AttachStatus(AttachStatus::Replay { .. }))
        ));
        assert!(matches!(src.next_event(), Some(SourceEvent::Snapshot(_))));
        assert!(matches!(src.next_event(), Some(SourceEvent::Snapshot(_))));
        assert!(!ctrl.view_status().finished);

        // EOF: next_event parks until Restart arrives from another thread.
        let restarter = {
            let ctrl = Arc::clone(&ctrl);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(80));
                ctrl.apply_command(ReplayCommand::Restart);
            })
        };
        let restarted = src.next_event();
        restarter.join().expect("restarter thread");
        assert!(
            matches!(restarted, Some(SourceEvent::WorldUnloaded { .. })),
            "parked replay should emit WorldUnloaded on Restart, got {restarted:?}"
        );
        assert!(!ctrl.view_status().finished, "Restart clears the finished flag");
        // Restart replays the log from the top again: both snapshots are re-emitted.
        assert!(matches!(src.next_event(), Some(SourceEvent::Snapshot(_))));
        assert!(matches!(src.next_event(), Some(SourceEvent::Snapshot(_))));

        // Reaching EOF again sets `finished`, and stop_flag releases the parked thread.
        let watcher = {
            let ctrl = Arc::clone(&ctrl);
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(120));
                let fin = ctrl.view_status().finished;
                stop.store(true, Ordering::Relaxed);
                fin
            })
        };
        assert!(src.next_event().is_none(), "stop_flag must unblock EOF wait");
        assert!(
            watcher.join().expect("watcher thread"),
            "finished flag should be true while parked at EOF"
        );

        // Starting past EOF still restarts from frame 0 on Restart.
        let mut past_eof = SnapLogReplaySource::new(
            path.clone(),
            999.0,
            ReplaySpeed::Instant,
            ReplayRoleOverride::Auto,
            Arc::new(ReplayController::new(1.0)),
            Arc::new(AtomicBool::new(false)),
        )
        .expect("open past-eof replay");
        assert_eq!(past_eof.cursor, past_eof.snapshots.len());
        let ev = past_eof.prepare_restart();
        assert!(matches!(ev, SourceEvent::WorldUnloaded { .. }));
        assert_eq!(past_eof.cursor, 0);

        let _ = fs::remove_file(&path);
    }
}
