use std::collections::VecDeque;

use crate::detectors::BACKUP_GPWS_EXTREME_VS_MPS;
use crate::model::{DomainEvent, EngineSide, RoleMode, SessionMode};
use crate::snapshot::{FlightFlags, FlightPhase, GameSnapshot, WeatherKind};

/// Rolling 30 s EMA fuel burn-rate estimator and two-tier low-fuel detector.
#[derive(Debug, Default)]
pub struct FuelMonitor {
    samples: VecDeque<(u64, f32)>,
    burn_rate_per_s: Option<f32>,
    caution_since_ms: Option<u64>,
    last_caution_ms: Option<u64>,
    critical_since_ms: Option<u64>,
    last_critical_ms: Option<u64>,
}

impl FuelMonitor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset_world(&mut self) {
        *self = Self::default();
    }

    pub fn reset_flight(&mut self) {
        *self = Self::default();
    }

    pub fn endurance_sec(&self, fuel: f32) -> Option<u32> {
        if !fuel.is_finite() {
            return None;
        }
        if fuel <= 0.0 {
            return Some(0);
        }
        self.burn_rate_per_s.and_then(|rate| {
            if rate > 1e-6 {
                Some((fuel / rate).floor() as u32)
            } else {
                None
            }
        })
    }

    pub fn update(
        &mut self,
        snap: &GameSnapshot,
        dt_ms: u64,
        eta_sec: Option<u32>,
        out: &mut Vec<DomainEvent>,
    ) {
        self.update_with_role(snap, dt_ms, eta_sec, true, out);
    }

    /// Role-aware fuel monitor update so Standby does not burn cockpit fuel cooldowns.
    pub fn update_with_role(
        &mut self,
        snap: &GameSnapshot,
        dt_ms: u64,
        eta_sec: Option<u32>,
        is_cockpit: bool,
        out: &mut Vec<DomainEvent>,
    ) {
        let Some(f) = snap.flight else {
            return;
        };
        let now_ms = snap.captured_at_ms;
        let airborne = f.flags.contains(FlightFlags::AIRBORNE);
        let crashed = f.flags.contains(FlightFlags::CRASHED);

        if !airborne || crashed || !matches!(snap.phase, FlightPhase::Cruise | FlightPhase::Approach)
        {
            self.caution_since_ms = None;
            self.critical_since_ms = None;
            return;
        }

        let engines_on = f.flags.contains(FlightFlags::ENG0) || f.flags.contains(FlightFlags::ENG1);
        if !engines_on {
            self.samples.clear();
            self.burn_rate_per_s = None;
        } else {
            if let Some(&(prev_t, prev_fuel)) = self.samples.back() {
                if now_ms < prev_t || f.fuel - prev_fuel > 0.05 {
                    self.samples.clear();
                    self.burn_rate_per_s = None;
                    if f.fuel - prev_fuel > 0.05 {
                        self.last_caution_ms = None;
                    }
                }
            }

            // Maintain bounded 30 s FIFO ring buffer (hard cap prevents growth on frozen timestamps).
            self.samples.push_back((now_ms, f.fuel));
            while self.samples.len() > 600 {
                self.samples.pop_front();
            }
            while let Some(&(t_old, _)) = self.samples.front() {
                if now_ms.saturating_sub(t_old) > 30_000 {
                    self.samples.pop_front();
                } else {
                    break;
                }
            }

            if let Some(&(t_old, fuel_old)) = self.samples.front() {
                let span_s = now_ms.saturating_sub(t_old) as f32 / 1000.0;
                let df = fuel_old - f.fuel;
                if df < -0.05 {
                    self.samples.clear();
                    self.samples.push_back((now_ms, f.fuel));
                    self.burn_rate_per_s = None;
                    self.last_caution_ms = None;
                } else if span_s >= 25.0 {
                    if df > 0.0 {
                        let inst_rate = (df / span_s).clamp(0.0001, 0.005);
                        let dt_s = (dt_ms as f32 / 1000.0).clamp(0.0, 5.0);
                        self.burn_rate_per_s = Some(match self.burn_rate_per_s {
                            Some(prev) if dt_s > 0.0 => {
                                let alpha = 1.0 - (-dt_s / 15.0).exp();
                                alpha * inst_rate + (1.0 - alpha) * prev
                            }
                            Some(prev) => prev,
                            None => inst_rate,
                        });
                    } else {
                        self.burn_rate_per_s = None;
                    }
                }
            }
        }

        let projected = match (self.burn_rate_per_s, eta_sec) {
            (Some(rate), Some(eta)) => Some(f.fuel - rate * eta as f32),
            _ => None,
        };

        // FuelLowCritical (P1, ALL tiers) — only consume cooldown when in cockpit
        let crit_cond = f.fuel <= 0.12
            || matches!((eta_sec, projected), (Some(eta), Some(proj)) if eta > 20 && proj < 0.02 && f.fuel < 0.30);
        if is_cockpit && crit_cond {
            let since = *self.critical_since_ms.get_or_insert(now_ms);
            if now_ms.saturating_sub(since) >= 3_000
                && self
                    .last_critical_ms
                    .is_none_or(|t| now_ms.saturating_sub(t) >= 60_000)
            {
                self.last_critical_ms = Some(now_ms);
                out.push(DomainEvent::LowFuelCritical {
                    fuel: f.fuel,
                    projected_at_dest: projected,
                });
            }
        } else {
            self.critical_since_ms = None;
        }

        // FuelLowCaution (P2, Standard/Detailed)
        let caut_cond = f.fuel <= 0.25
            || matches!((eta_sec, projected), (Some(eta), Some(proj)) if eta > 30 && proj < 0.08 && f.fuel < 0.55);
        if is_cockpit && caut_cond && !crit_cond {
            let since = *self.caution_since_ms.get_or_insert(now_ms);
            if now_ms.saturating_sub(since) >= 5_000
                && self
                    .last_caution_ms
                    .is_none_or(|t| now_ms.saturating_sub(t) >= 120_000)
            {
                self.last_caution_ms = Some(now_ms);
                out.push(DomainEvent::LowFuelCaution {
                    fuel: f.fuel,
                    projected_at_dest: projected,
                });
            }
        } else {
            self.caution_since_ms = None;
        }
    }
}

/// Tracks flight envelope emergencies & aircraft systems: Stall, GPWS, Engines, Power,
/// AP-Trip, Weather, High-Throttle economy tip, Ditched, and Crashed.
#[derive(Debug, Default)]
pub struct SystemsTracker {
    // Stall
    stall_since_ms: Option<u64>,
    stall_active: bool,
    stall_clear_since_ms: Option<u64>,

    // GPWS
    gpws_since_ms: Option<u64>,
    gpws_active: bool,
    gpws_clear_since_ms: Option<u64>,

    // Engines (0 = Left / ENG0, 1 = Right / ENG1)
    eng_fail_since_ms: [Option<u64>; 2],
    eng_failed: [bool; 2],
    eng_both_emitted: bool,
    last_engine_fail_ms: Option<u64>,

    // Power / FuseBox
    power_fail_since_ms: Option<u64>,
    power_failed: bool,
    last_power_trip_ms: Option<u64>,

    // AP Trip
    prev_ap: Option<bool>,
    prev_ap_trip_at: Option<f32>,
    pending_ap_trip_ms: Option<u64>,

    // Weather
    stable_weather: Option<WeatherKind>,
    pending_weather: Option<(WeatherKind, u64)>,
    bad_weather_since_ms: Option<u64>,

    // High throttle economy tip
    high_thr_since_ms: Option<u64>,
    high_thr_count: u8,
    last_high_thr_ms: Option<u64>,

    // Phase / Ditched / Crashed
    prev_phase: Option<FlightPhase>,
    prev_ditched: bool,
    prev_crashed: bool,
}

impl SystemsTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset_world(&mut self) {
        *self = Self::default();
    }

    pub fn reset_flight(&mut self) {
        *self = Self::default();
    }

    pub fn is_stall_active(&self) -> bool {
        self.stall_active
    }

    pub fn is_gpws_active(&self) -> bool {
        self.gpws_active
    }

    pub fn is_power_failed(&self) -> bool {
        self.power_failed
    }

    pub fn failed_engines(&self) -> (bool, bool) {
        (self.eng_failed[0], self.eng_failed[1])
    }

    fn clear_active_emergencies(&mut self) {
        self.stall_since_ms = None;
        self.stall_active = false;
        self.stall_clear_since_ms = None;
        self.gpws_since_ms = None;
        self.gpws_active = false;
        self.gpws_clear_since_ms = None;
        self.eng_fail_since_ms = [None, None];
        self.eng_failed = [false, false];
        self.eng_both_emitted = false;
        self.power_fail_since_ms = None;
        self.power_failed = false;
        self.pending_ap_trip_ms = None;
        self.pending_weather = None;
        self.high_thr_since_ms = None;
    }

    /// Updates aircraft systems & flight-envelope tracking in live mode (`is_replay = false`).
    pub fn update(
        &mut self,
        snap: &GameSnapshot,
        _dt_ms: u64,
        role: RoleMode,
        session: SessionMode,
        out: &mut Vec<DomainEvent>,
    ) {
        self.update_with_replay(snap, false, role, session, out);
    }

    /// Updates aircraft systems & flight-envelope tracking with an explicit replay flag.
    pub fn update_with_replay(
        &mut self,
        snap: &GameSnapshot,
        is_replay: bool,
        role: RoleMode,
        session: SessionMode,
        out: &mut Vec<DomainEvent>,
    ) {
        let active_flight = snap.phase.is_active_flight();
        let prev_active_flight = self.prev_phase.is_some_and(FlightPhase::is_active_flight);

        let Some(f) = snap.flight else {
            if !active_flight {
                self.clear_active_emergencies();
                // Preserve prev_phase across a transient missing-Plane frame into GameOver so the
                // Crashed/Ditched edge is not swallowed on the following frame.
                if !prev_active_flight {
                    self.prev_phase = Some(snap.phase);
                }
            } else {
                self.prev_phase = Some(snap.phase);
            }
            return;
        };
        let now_ms = snap.captured_at_ms;
        let replay = is_replay;
        let flags = f.flags;
        let airborne = flags.contains(FlightFlags::AIRBORNE);
        let crashed = flags.contains(FlightFlags::CRASHED);
        let ditched = flags.contains(FlightFlags::DITCHED);

        // Crashed / Ditched rising edges (also catch direct active flight -> GameOver jump)
        let crash_phase_ok =
            active_flight || (snap.phase == FlightPhase::GameOver && prev_active_flight);
        if crash_phase_ok {
            if ditched && !self.prev_ditched {
                out.push(DomainEvent::Ditched);
            }
            if crashed && !self.prev_crashed {
                out.push(DomainEvent::Crashed {
                    alt: f.alt,
                    mid_air: airborne && f.alt > 20.0,
                });
            }
            self.prev_ditched = ditched;
            self.prev_crashed = crashed;
        }
        self.prev_phase = Some(snap.phase);

        if !active_flight || crashed {
            self.clear_active_emergencies();
            self.prev_ap = Some(flags.contains(FlightFlags::AP));
            self.prev_ap_trip_at = f.ap_trip_at;
            return;
        }

        // 1. Stall (<= 100 ms live debounce, 0 ms replay)
        if airborne && flags.contains(FlightFlags::STALL) {
            self.stall_clear_since_ms = None;
            let since = *self.stall_since_ms.get_or_insert(now_ms);
            let debounce = if replay { 0 } else { 100 };
            if !self.stall_active && now_ms.saturating_sub(since) >= debounce {
                self.stall_active = true;
                out.push(DomainEvent::StallActive {
                    alt: f.alt,
                    speed: f.speed,
                });
            }
        } else {
            self.stall_since_ms = None;
            if self.stall_active {
                let since = *self.stall_clear_since_ms.get_or_insert(now_ms);
                if now_ms.saturating_sub(since) >= 1_000 {
                    self.stall_active = false;
                    self.stall_clear_since_ms = None;
                }
            }
        }

        // 2. GPWS (<= 200 ms live debounce, 0 ms replay)
        //    进近阶段、起落架+襟翼已放下且已贴近地面的最后一段属于正常降落：
        //    游戏自带的近地告警会自己响，助手不再重复喊“立即拉起”，避免在跑道上空与落地操作打架；
        //    但极端俯冲（VS < BACKUP_GPWS_EXTREME_VS_MPS）绝不静音。
        let landing_final = snap.phase == FlightPhase::Approach
            && airborne
            && flags.contains(FlightFlags::GEAR)
            && flags.contains(FlightFlags::FLAPS)
            && f.alt < 120.0
            && f.vs >= BACKUP_GPWS_EXTREME_VS_MPS;
        if airborne && flags.contains(FlightFlags::GPWS) && !landing_final {
            self.gpws_clear_since_ms = None;
            let since = *self.gpws_since_ms.get_or_insert(now_ms);
            let debounce = if replay { 0 } else { 200 };
            if !self.gpws_active && now_ms.saturating_sub(since) >= debounce {
                self.gpws_active = true;
                out.push(DomainEvent::GpwsActive {
                    alt: f.alt,
                    vs: f.vs,
                });
            }
        } else {
            self.gpws_since_ms = None;
            if self.gpws_active {
                let since = *self.gpws_clear_since_ms.get_or_insert(now_ms);
                if now_ms.saturating_sub(since) >= 1_500 {
                    self.gpws_active = false;
                    self.gpws_clear_since_ms = None;
                }
            }
        }

        // 3. Engines (0 = Left / ENG0, 1 = Right / ENG1; both out -> EngineFailedBoth)
        let sys_debounce = if replay { 0 } else { 200 };
        let eng_states = [
            (flags.contains(FlightFlags::ENG0), EngineSide::Left),
            (flags.contains(FlightFlags::ENG1), EngineSide::Right),
        ];
        let mut eng_due = [false; 2];
        for (idx, (eng_on, side)) in eng_states.into_iter().enumerate() {
            if !eng_on {
                self.eng_fail_since_ms[idx].get_or_insert(now_ms);
            } else {
                self.eng_fail_since_ms[idx] = None;
                if self.eng_failed[idx] {
                    self.eng_failed[idx] = false;
                    self.eng_both_emitted = false;
                    out.push(DomainEvent::EngineRestarted { side });
                }
            }
            eng_due[idx] = !eng_on
                && !self.eng_failed[idx]
                && self.eng_fail_since_ms[idx]
                    .is_some_and(|t| now_ms.saturating_sub(t) >= sys_debounce);
        }

        if eng_due[0] || eng_due[1] {
            for (idx, &due) in eng_due.iter().enumerate() {
                if due {
                    self.eng_failed[idx] = true;
                }
            }
            self.last_engine_fail_ms = Some(now_ms);
            if self.eng_failed[0] && self.eng_failed[1] && !self.eng_both_emitted {
                self.eng_both_emitted = true;
                out.push(DomainEvent::EngineFailedBoth);
            } else if eng_due[0] {
                out.push(DomainEvent::EngineFailed {
                    side: EngineSide::Left,
                });
            } else if eng_due[1] {
                out.push(DomainEvent::EngineFailed {
                    side: EngineSide::Right,
                });
            }
        }

        // 4. Power trip / FuseBox
        let power_on = flags.contains(FlightFlags::POWER);
        if !power_on {
            let since = *self.power_fail_since_ms.get_or_insert(now_ms);
            if !self.power_failed && now_ms.saturating_sub(since) >= sys_debounce {
                self.power_failed = true;
                self.last_power_trip_ms = Some(now_ms);
                out.push(DomainEvent::PowerTripped);
            }
        } else {
            self.power_fail_since_ms = None;
            if self.power_failed {
                self.power_failed = false;
                out.push(DomainEvent::PowerRestored);
            }
        }

        // 5. AP tripped unexpected (Cruise/Approach && Airborne; allow 1-tick lag for ap_trip_at)
        let ap_on = flags.contains(FlightFlags::AP);
        let ap_phase_ok = matches!(snap.phase, FlightPhase::Cruise | FlightPhase::Approach) && airborne;
        let engine_recent = self
            .last_engine_fail_ms
            .is_some_and(|t| now_ms.saturating_sub(t) <= 1_500);
        if ap_phase_ok && self.prev_ap == Some(true) && !ap_on {
            if !engine_recent {
                // Live telemetry uses -100.0 as the "no AP trip timestamp" sentinel; treat <= 0.0 as None.
                match f.ap_trip_at.filter(|&ts| ts > 0.0) {
                    Some(ts) => {
                        let trip_changed = self
                            .prev_ap_trip_at
                            .is_none_or(|prev_ts| (ts - prev_ts).abs() > 0.1);
                        if trip_changed {
                            self.pending_ap_trip_ms = None;
                            out.push(DomainEvent::AutopilotTripped { inferred: false });
                        } else {
                            self.pending_ap_trip_ms = Some(now_ms);
                        }
                    }
                    None => {
                        let power_recent = self
                            .last_power_trip_ms
                            .is_some_and(|t| now_ms.saturating_sub(t) <= 1_000);
                        let solo_standby =
                            session == SessionMode::Solo && role == RoleMode::Standby;
                        if power_recent || self.stall_active || self.gpws_active || solo_standby {
                            self.pending_ap_trip_ms = None;
                            out.push(DomainEvent::AutopilotTripped { inferred: true });
                        } else {
                            // Keep 1-tick lag tolerance for a positive `ap_trip_at` arriving next frame.
                            self.pending_ap_trip_ms = Some(now_ms);
                        }
                    }
                }
            } else {
                self.pending_ap_trip_ms = None;
            }
        } else if let Some(trip_ms) = self.pending_ap_trip_ms {
            if ap_phase_ok && !ap_on && !engine_recent && now_ms.saturating_sub(trip_ms) <= 500 {
                if let Some(ts) = f.ap_trip_at.filter(|&ts| ts > 0.0) {
                    let trip_changed = self
                        .prev_ap_trip_at
                        .is_none_or(|prev_ts| (ts - prev_ts).abs() > 0.1);
                    if trip_changed {
                        self.pending_ap_trip_ms = None;
                        out.push(DomainEvent::AutopilotTripped { inferred: false });
                    }
                } else {
                    self.pending_ap_trip_ms = None;
                }
            } else {
                self.pending_ap_trip_ms = None;
            }
        }
        self.prev_ap = Some(ap_on);
        self.prev_ap_trip_at = f.ap_trip_at.filter(|&t| t.is_finite());

        // 6. Weather changes (debounce 1.0 s)
        if airborne {
            match self.stable_weather {
                None => {
                    self.stable_weather = Some(f.weather);
                    if f.weather != WeatherKind::Clear {
                        self.bad_weather_since_ms = Some(now_ms);
                    }
                }
                Some(stable) if f.weather == stable => {
                    self.pending_weather = None;
                }
                Some(stable) => {
                    let since = match self.pending_weather {
                        Some((w, t)) if w == f.weather => t,
                        _ => {
                            self.pending_weather = Some((f.weather, now_ms));
                            now_ms
                        }
                    };
                    if now_ms.saturating_sub(since) >= 1_000 {
                        let emit_clear = f.weather != WeatherKind::Clear
                            || self
                                .bad_weather_since_ms
                                .is_some_and(|t| now_ms.saturating_sub(t) >= 10_000);
                        self.stable_weather = Some(f.weather);
                        self.pending_weather = None;
                        if f.weather == WeatherKind::Clear {
                            self.bad_weather_since_ms = None;
                        } else {
                            self.bad_weather_since_ms = Some(now_ms);
                        }
                        if emit_clear {
                            out.push(DomainEvent::WeatherChanged {
                                from: stable,
                                to: f.weather,
                                power: f.weather_power,
                            });
                        }
                    }
                }
            }
        }

        // 7. High throttle economy tip (Cruise && Airborne && thr > 0.88 && spd > 110 for >= 45 s)
        if snap.phase == FlightPhase::Cruise && airborne && f.throttle > 0.88 && f.speed > 110.0 {
            let since = *self.high_thr_since_ms.get_or_insert(now_ms);
            let dur_ms = now_ms.saturating_sub(since);
            if dur_ms >= 45_000
                && self.high_thr_count < 2
                && self
                    .last_high_thr_ms
                    .is_none_or(|t| now_ms.saturating_sub(t) >= 180_000)
            {
                self.high_thr_count += 1;
                self.last_high_thr_ms = Some(now_ms);
                self.high_thr_since_ms = Some(now_ms);
                out.push(DomainEvent::HighThrottleSustained {
                    throttle: f.throttle,
                    speed: f.speed,
                    duration_s: dur_ms as f32 / 1000.0,
                });
            }
        } else {
            self.high_thr_since_ms = None;
        }
    }
}
