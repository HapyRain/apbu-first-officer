use std::collections::{HashSet, VecDeque};

use crate::model::{
    ApproachPlanKind, DomainEvent, NavAlgoSource, OffRouteSeverity, SpeedAdvisoryKind,
    TurnDirection,
};
use crate::snapshot::{
    FlightFlags, FlightPhase, FlightTelemetry, GameSnapshot, ThreatInfo, ThreatKind, Waypoint,
    WeatherKind,
};
use crate::speech_tokens::mps_to_kmh_rounded_10;
use crate::ui_contract::ThreatHudIndicator;

/// Remaining distance meters (进近末端) below which off-route guidance is muted in Approach.
/// Once on final, the runway — not the enroute polyline — is the reference; and after
/// overflying the destination waypoint the game's `OffRoute` grows rapidly during flare/rollout.
pub const OFF_ROUTE_MUTE_REM_M: f32 = 2_000.0;
/// Altitude meters below which off-route guidance is muted in Approach (short final/landing).
pub const OFF_ROUTE_MUTE_ALT_M: f32 = 300.0;

/// Remaining distance voice milestones in meters (descending).
pub const MILESTONES_M: [f32; 9] = [
    60_000.0, 50_000.0, 40_000.0, 30_000.0, 20_000.0, 15_000.0, 10_000.0, 5_000.0, 2_000.0,
];

/// Wraps an angle in degrees into `(-180.0, 180.0]`.
#[inline]
pub fn wrap_deg_180(deg: f32) -> f32 {
    let mut d = (deg + 180.0).rem_euclid(360.0) - 180.0;
    if d <= -180.0 {
        d += 360.0;
    }
    d
}

/// Result produced by [`NavTracker::update`] on each snapshot.
#[derive(Debug, Clone, Default)]
pub struct NavOutput {
    pub rem_m: Option<f32>,
    pub eta_sec: Option<u32>,
    pub turn_direction: Option<TurnDirection>,
    pub severity: OffRouteSeverity,
    pub nav_source: NavAlgoSource,
    pub threat: Option<ThreatHudIndicator>,
    pub events: Vec<DomainEvent>,
}

#[derive(Debug, Clone, Copy)]
struct RouteSample {
    t_ms: u64,
    x: f32,
    y: f32,
    off: f32,
}

#[derive(Debug, Clone, Copy)]
struct OffRouteSample {
    t_ms: u64,
    off: f32,
}

#[derive(Debug, Clone, Copy)]
struct ActiveThreatState {
    kind: ThreatKind,
    born_bits: u32,
    seen_at_ms: u64,
    announced: bool,
}

const MAX_ROUTE_HIST_LEN: usize = 64;
const MAX_OFF_HIST_LEN: usize = 32;

/// Stateful navigation, milestone, ETA, off-route direction, and threat propagation tracker.
#[derive(Debug, Default)]
pub struct NavTracker {
    // Milestones
    milestones_initialized: bool,
    fired_milestones: u16,
    prev_rem_m: Option<f32>,

    // EMA speed for ETA
    v_ema_mps: Option<f32>,

    // Curved-route causal invariance fallback
    route_hist: VecDeque<RouteSample>,
    vote_acc: f32,
    committed_side: i8, // +1 = right of route (turn Left), -1 = left of route (turn Right), 0 = unknown

    // Off-route severity / debounce / convergence suppression
    off_hist: VecDeque<OffRouteSample>,
    severe_since_ms: Option<u64>,
    moderate_since_ms: Option<u64>,
    slight_since_ms: Option<u64>,
    active_severity: OffRouteSeverity,
    has_announced_off_route: bool,
    last_off_route_emit_ms: Option<u64>,

    // Active threat propagation & world-clock anchor `(phase_start_bits, observed_at_ms)`
    active_threat: Option<ActiveThreatState>,
    last_seen_phase_start: Option<u32>,
    world_clock_anchor: Option<(u32, u64)>,

    // Lookahead navigation & cruise/pre-approach planning latches
    announced_turn_vertices: HashSet<usize>,
    ridge_announced: bool,
    announced_weather_cells: HashSet<usize>,
    cruise_entered_ms: Option<u64>,
    last_periodic_speed_ms: Option<u64>,
    fast_since_ms: Option<u64>,
    slow_since_ms: Option<u64>,
    pre_slow_latched: bool,
    pre_descend_latched: bool,
    brief_night_latched: bool,
    brief_danger_latched: bool,
}

impl NavTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset_world(&mut self) {
        *self = Self::default();
    }

    pub fn reset_flight(&mut self) {
        *self = Self::default();
    }

    /// Updates navigation state and returns derived HUD values plus any emitted [`DomainEvent`]s.
    pub fn update(&mut self, snap: &GameSnapshot, dt_ms: u64) -> NavOutput {
        self.update_with_role(snap, dt_ms, true)
    }

    /// Role-aware variant that avoids burning lookahead/pre-approach latches while Standby.
    pub fn update_with_role(
        &mut self,
        snap: &GameSnapshot,
        dt_ms: u64,
        is_cockpit: bool,
    ) -> NavOutput {
        let mut out = NavOutput::default();
        let Some(f) = snap.flight else {
            self.active_threat = None;
            return out;
        };

        let now_ms = snap.captured_at_ms;
        if snap.phase_start.is_finite() && snap.phase_start > 0.0 {
            let ps_bits = snap.phase_start.to_bits();
            match self.last_seen_phase_start {
                None => {
                    // First frame (possibly mid-flight attach): record phase_start without assuming
                    // it equals `now_ms`; only anchor once we observe an actual phase transition.
                    self.last_seen_phase_start = Some(ps_bits);
                }
                Some(prev_bits) => {
                    let changed = (f32::from_bits(prev_bits) - snap.phase_start).abs() > 0.05;
                    if changed || self.world_clock_anchor.is_some_and(|(_, obs)| now_ms < obs) {
                        self.last_seen_phase_start = Some(ps_bits);
                        self.world_clock_anchor = Some((ps_bits, now_ms));
                    }
                }
            }
        } else {
            self.last_seen_phase_start = None;
            self.world_clock_anchor = None;
        }
        let dt_s = (dt_ms as f32 / 1000.0).clamp(0.0, 5.0);
        let airborne = f.flags.contains(FlightFlags::AIRBORNE);
        let crashed = f.flags.contains(FlightFlags::CRASHED);
        let rem_m = f.rem_m();
        out.rem_m = rem_m;

        // 1. EMA forward progress speed & ETA
        let waypoints = snap
            .contract
            .as_ref()
            .map(|c| c.waypoints.as_slice())
            .unwrap_or(&[]);

        if airborne && !crashed && f.speed > 15.0 && rem_m.is_some() {
            let hdg_rad = f.heading.to_radians();
            let v_inst = if let (Some(px), Some(py)) = (f.x, f.y) {
                if let Some((tx, ty)) = active_segment_tangent(waypoints, px, py) {
                    let vx = f.speed * hdg_rad.cos();
                    let vy = f.speed * hdg_rad.sin();
                    (vx * tx + vy * ty).max(20.0)
                } else {
                    (f.speed * hdg_rad.cos().max(0.25)).max(20.0)
                }
            } else {
                (f.speed * hdg_rad.cos().max(0.25)).max(20.0)
            };

            if v_inst.is_finite() {
                let ema = match self.v_ema_mps {
                    Some(prev) if dt_s > 0.0 => {
                        let alpha = 1.0 - (-dt_s / 8.0).exp();
                        alpha * v_inst + (1.0 - alpha) * prev
                    }
                    Some(prev) => prev,
                    None => v_inst,
                };
                self.v_ema_mps = Some(ema);
            }
        }

        out.eta_sec = match (airborne && !crashed, rem_m, self.v_ema_mps) {
            (true, Some(rem), Some(ema)) if rem >= 100.0 && ema > 1.0 => {
                Some((rem / ema).floor() as u32)
            }
            _ => None,
        };

        // 2. Distance milestones with bitmask latch & mid-flight attach seeding
        if airborne
            && !crashed
            && matches!(snap.phase, FlightPhase::Cruise | FlightPhase::Approach)
        {
            if let Some(cur_rem) = rem_m {
                if !self.milestones_initialized {
                    for (idx, &m) in MILESTONES_M.iter().enumerate() {
                        if cur_rem <= m {
                            self.fired_milestones |= 1u16 << idx;
                        }
                    }
                    self.milestones_initialized = true;
                } else if let Some(prev_rem) = self.prev_rem_m {
                    for (idx, &m) in MILESTONES_M.iter().enumerate() {
                        let bit = 1u16 << idx;
                        if (self.fired_milestones & bit) == 0 && prev_rem > m && cur_rem <= m {
                            self.fired_milestones |= bit;
                            out.events.push(DomainEvent::MilestoneReached {
                                km: (m / 1000.0) as u16,
                                eta_sec: out.eta_sec,
                            });
                        }
                    }
                }
                self.prev_rem_m = Some(cur_rem);
            }
        } else if let Some(cur_rem) = rem_m {
            self.prev_rem_m = Some(cur_rem);
        }

        // 3. Off-route direction & severity
        //    进近末端（距目的地 ≤2 km 或高度 <300 m）不再播报/显示偏航修正：
        //    此时跑道才是唯一基准；且飞越目的点后游戏 OffRoute 会在拉平/滑跑时飙升，
        //    若仍判定会在地面上方喊“已偏离航线，请修正航向”，干扰着陆。
        let final_approach_mute = is_final_approach_mute(snap.phase, rem_m, f.alt);
        if f.off_route < 35.0 {
            self.reset_curve_estimator();
        }

        if matches!(snap.phase, FlightPhase::Cruise | FlightPhase::Approach)
            && airborne
            && !crashed
            && !final_approach_mute
        {
            let (dir, source) = self.resolve_turn_direction(now_ms, waypoints, f.x, f.y, f.heading, f.speed, f.off_route);
            out.nav_source = source;
            out.turn_direction = if f.off_route > 150.0 { Some(dir) } else { None };
            self.update_off_route(now_ms, f.off_route, dir, source, &mut out);
        } else {
            self.reset_off_route_timers();
            self.reset_curve_estimator();
            out.turn_direction = None;
            out.nav_source = if waypoints.len() >= 2 {
                NavAlgoSource::Waypoints
            } else if f.x.is_some() && f.y.is_some() {
                NavAlgoSource::StraightLineFallback
            } else {
                NavAlgoSource::Unavailable
            };
            out.severity = OffRouteSeverity::OnCourse;
        }

        // 4. Threat live propagation (compute HUD indicator in all roles; defer voice latch in Standby)
        self.update_threat(
            snap,
            now_ms,
            f.x,
            f.y,
            f.alt,
            f.heading,
            f.speed,
            airborne && !crashed && snap.phase.is_active_flight(),
            is_cockpit,
            &mut out,
        );

        // 5. Lookahead navigation (upcoming turns, ridge, weather cells) & cruise/approach planning
        if is_cockpit {
            self.update_lookahead_and_planning(snap, now_ms, f, rem_m, waypoints, airborne && !crashed, &mut out);
        } else {
            self.fast_since_ms = None;
            self.slow_since_ms = None;
        }

        out
    }

    fn reset_off_route_timers(&mut self) {
        self.severe_since_ms = None;
        self.moderate_since_ms = None;
        self.slight_since_ms = None;
        self.active_severity = OffRouteSeverity::OnCourse;
        self.has_announced_off_route = false;
        self.off_hist.clear();
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_turn_direction(
        &mut self,
        now_ms: u64,
        waypoints: &[Waypoint],
        x_opt: Option<f32>,
        y_opt: Option<f32>,
        heading: f32,
        speed: f32,
        off_route: f32,
    ) -> (TurnDirection, NavAlgoSource) {
        let (Some(x), Some(y)) = (x_opt, y_opt) else {
            return (TurnDirection::Unknown, NavAlgoSource::Unavailable);
        };

        // Primary: TJContract.Way polyline lookahead
        if waypoints.len() >= 2 {
            let lookahead = (speed * 15.0).clamp(1200.0, 2500.0);
            if let Some(target) = polyline_lookahead(waypoints, x, y, lookahead) {
                let target_hdg = (target.1 - y).atan2(target.0 - x).to_degrees();
                let delta = wrap_deg_180(target_hdg - heading);
                let dir = if delta < -5.0 {
                    TurnDirection::Left
                } else if delta > 5.0 {
                    TurnDirection::Right
                } else {
                    TurnDirection::Unknown
                };
                return (dir, NavAlgoSource::Waypoints);
            }
        }

        // Update causal route-invariance history regardless so curved transitions stay warm
        self.update_curve_estimator(now_ms, x, y, off_route);

        // Fallback 2a: Straight-line exact centerline Y ≈ 0
        if (y.abs() - off_route).abs() < 35.0 && off_route > 50.0 {
            let target_hdg = (-y).atan2(2000.0).to_degrees();
            let delta = wrap_deg_180(target_hdg - heading);
            let dir = if delta < -5.0 {
                TurnDirection::Left
            } else if delta > 5.0 {
                TurnDirection::Right
            } else if y > 0.0 {
                TurnDirection::Left
            } else {
                TurnDirection::Right
            };
            return (dir, NavAlgoSource::StraightLineFallback);
        }

        // Fallback 2b: Curved-route causal route-invariance estimator
        let dir = match self.committed_side {
            1 => TurnDirection::Left,
            -1 => TurnDirection::Right,
            _ => TurnDirection::Unknown,
        };
        (dir, NavAlgoSource::CurveInvarianceFallback)
    }

    fn reset_curve_estimator(&mut self) {
        self.committed_side = 0;
        self.vote_acc = 0.0;
        self.route_hist.clear();
    }

    fn update_curve_estimator(&mut self, now_ms: u64, x: f32, y: f32, off: f32) {
        if off < 35.0 {
            self.reset_curve_estimator();
            return;
        }

        if let Some(back) = self.route_hist.back() {
            if now_ms < back.t_ms {
                self.route_hist.clear();
            }
        }
        while let Some(front) = self.route_hist.front() {
            if now_ms.saturating_sub(front.t_ms) > 2_500 {
                self.route_hist.pop_front();
            } else {
                break;
            }
        }

        if let Some(prev) = self
            .route_hist
            .iter()
            .find(|s| now_ms.saturating_sub(s.t_ms) >= 1_000)
            .copied()
        {
            if (off - prev.off).abs() > 25.0 {
                let dx = (x - prev.x).abs().max(40.0);
                let c_plus_now = y - off;
                let c_plus_prev = prev.y - prev.off;
                let c_minus_now = y + off;
                let c_minus_prev = prev.y + prev.off;

                let m_plus = (c_plus_now - c_plus_prev).abs() / dx;
                let m_minus = (c_minus_now - c_minus_prev).abs() / dx;

                if m_plus < 0.42 && (m_minus > m_plus + 0.20 || m_minus > 0.60) {
                    self.vote_acc = (self.vote_acc + 1.0).clamp(-5.0, 5.0);
                } else if m_minus < 0.42 && (m_plus > m_minus + 0.20 || m_plus > 0.60) {
                    self.vote_acc = (self.vote_acc - 1.0).clamp(-5.0, 5.0);
                }

                if self.vote_acc >= 2.0 {
                    self.committed_side = 1;
                } else if self.vote_acc <= -2.0 {
                    self.committed_side = -1;
                }
            }
        }

        self.route_hist.push_back(RouteSample {
            t_ms: now_ms,
            x,
            y,
            off,
        });
        while self.route_hist.len() > MAX_ROUTE_HIST_LEN {
            self.route_hist.pop_front();
        }
    }

    fn update_off_route(
        &mut self,
        now_ms: u64,
        off_route: f32,
        direction: TurnDirection,
        source: NavAlgoSource,
        out: &mut NavOutput,
    ) {
        // Rolling 3 s off-route slope for convergence suppression (hard-capped on frozen clocks)
        if let Some(back) = self.off_hist.back() {
            if now_ms < back.t_ms {
                self.off_hist.clear();
            }
        }
        self.off_hist.push_back(OffRouteSample {
            t_ms: now_ms,
            off: off_route,
        });
        while self.off_hist.len() > MAX_OFF_HIST_LEN {
            self.off_hist.pop_front();
        }
        while let Some(front) = self.off_hist.front() {
            if now_ms.saturating_sub(front.t_ms) > 3_000 {
                self.off_hist.pop_front();
            } else {
                break;
            }
        }
        let d_off_dt = self
            .off_hist
            .front()
            .and_then(|old| {
                let dt_s = now_ms.saturating_sub(old.t_ms) as f32 / 1000.0;
                if dt_s >= 0.8 {
                    Some((off_route - old.off) / dt_s)
                } else {
                    None
                }
            })
            .unwrap_or(0.0);

        if off_route > 900.0 {
            self.severe_since_ms.get_or_insert(now_ms);
            self.moderate_since_ms.get_or_insert(now_ms);
            self.slight_since_ms.get_or_insert(now_ms);
        } else if off_route > 450.0 {
            self.severe_since_ms = None;
            self.moderate_since_ms.get_or_insert(now_ms);
            self.slight_since_ms.get_or_insert(now_ms);
        } else if off_route > 300.0 {
            self.severe_since_ms = None;
            self.moderate_since_ms = None;
            self.slight_since_ms.get_or_insert(now_ms);
        } else if off_route < 150.0 {
            self.severe_since_ms = None;
            self.moderate_since_ms = None;
            self.slight_since_ms = None;
            if self.has_announced_off_route {
                out.events.push(DomainEvent::BackOnRoute);
            }
            self.active_severity = OffRouteSeverity::OnCourse;
            self.has_announced_off_route = false;
            out.severity = OffRouteSeverity::OnCourse;
            return;
        } else {
            // Dead-band 150..=300 m: clear stale debounce timers while keeping active_severity hysteresis
            self.severe_since_ms = None;
            self.moderate_since_ms = None;
            self.slight_since_ms = None;
        }

        // Determine debounced severity (don't fire Slight while already pending Moderate/Severe)
        let debounced_sev = if self
            .severe_since_ms
            .is_some_and(|t| now_ms.saturating_sub(t) >= 3_000)
        {
            OffRouteSeverity::Severe
        } else if self
            .moderate_since_ms
            .is_some_and(|t| now_ms.saturating_sub(t) >= 3_000)
        {
            OffRouteSeverity::Moderate
        } else if self.severe_since_ms.is_none()
            && self.moderate_since_ms.is_none()
            && self
                .slight_since_ms
                .is_some_and(|t| now_ms.saturating_sub(t) >= 2_500)
        {
            OffRouteSeverity::Slight
        } else {
            OffRouteSeverity::OnCourse
        };

        // Stepwise downgrade hysteresis
        let hysteresis_sev = match self.active_severity {
            OffRouteSeverity::Severe => {
                if off_route >= 450.0 {
                    OffRouteSeverity::Severe
                } else if off_route >= 250.0 {
                    OffRouteSeverity::Moderate
                } else if off_route >= 150.0 {
                    OffRouteSeverity::Slight
                } else {
                    OffRouteSeverity::OnCourse
                }
            }
            OffRouteSeverity::Moderate => {
                if off_route >= 250.0 {
                    OffRouteSeverity::Moderate
                } else if off_route >= 150.0 {
                    OffRouteSeverity::Slight
                } else {
                    OffRouteSeverity::OnCourse
                }
            }
            OffRouteSeverity::Slight => {
                if off_route >= 150.0 {
                    OffRouteSeverity::Slight
                } else {
                    OffRouteSeverity::OnCourse
                }
            }
            OffRouteSeverity::OnCourse => OffRouteSeverity::OnCourse,
        };

        let new_sev = if severity_rank(debounced_sev) >= severity_rank(hysteresis_sev) {
            debounced_sev
        } else {
            hysteresis_sev
        };

        let escalated = severity_rank(new_sev) > severity_rank(self.active_severity);
        self.active_severity = new_sev;
        out.severity = new_sev;

        if new_sev == OffRouteSeverity::OnCourse {
            return;
        }

        // First trigger or severity escalation fires immediately; repeats respect convergence suppression & pacing
        let can_emit = if escalated || !self.has_announced_off_route {
            true
        } else if let Some(last_ms) = self.last_off_route_emit_ms {
            if d_off_dt < -8.0 {
                false
            } else {
                let gap_ms = if d_off_dt > 5.0 { 20_000 } else { 30_000 };
                now_ms.saturating_sub(last_ms) >= gap_ms
            }
        } else {
            true
        };

        if can_emit {
            self.has_announced_off_route = true;
            self.last_off_route_emit_ms = Some(now_ms);
            out.events.push(DomainEvent::OffRouteDetected {
                off_route_m: off_route,
                direction,
                severity: new_sev,
                source,
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn update_threat(
        &mut self,
        snap: &GameSnapshot,
        now_ms: u64,
        x_opt: Option<f32>,
        y_opt: Option<f32>,
        alt: f32,
        heading: f32,
        speed: f32,
        active_airborne: bool,
        is_cockpit: bool,
        out: &mut NavOutput,
    ) {
        if !active_airborne {
            self.active_threat = None;
            out.threat = None;
            return;
        }

        let Some(threat) = snap.threat else {
            if let Some(prev) = self.active_threat.take() {
                out.events
                    .push(DomainEvent::ThreatCleared { kind: prev.kind });
            }
            return;
        };

        let (Some(px), Some(py)) = (x_opt, y_opt) else {
            out.threat = None;
            return;
        };

        let born_bits = threat.born_world_s.to_bits();
        let is_new = match self.active_threat {
            None => true,
            Some(prev) => {
                prev.kind != threat.kind
                    || (f32::from_bits(prev.born_bits) - threat.born_world_s).abs() > 0.5
            }
        };

        let (seen_at_ms, already_announced) = if is_new {
            self.active_threat = Some(ActiveThreatState {
                kind: threat.kind,
                born_bits,
                seen_at_ms: now_ms,
                announced: false,
            });
            (now_ms, false)
        } else {
            let st = self.active_threat.unwrap();
            (st.seen_at_ms, st.announced)
        };

        // Prefer UE world-clock delta from `born_world_s` anchored via `phase_start` so mid-flight
        // attach or brief airborne bounces keep threat extrapolation accurate.
        let world_dt_s = self.world_clock_anchor.and_then(|(ps_bits, obs_ms)| {
            if !threat.born_world_s.is_finite() || threat.born_world_s <= 0.0 {
                return None;
            }
            let world_now_s =
                f32::from_bits(ps_bits) as f64 + now_ms.saturating_sub(obs_ms) as f64 / 1000.0;
            let dt = world_now_s - threat.born_world_s as f64;
            (dt >= -0.5).then_some(dt.clamp(0.0, 60.0))
        });
        let dt_s = world_dt_s
            .unwrap_or_else(|| (now_ms.saturating_sub(seen_at_ms) as f64 / 1000.0).clamp(0.0, 60.0));
        let indicator = propagate_threat(
            &threat,
            dt_s,
            px as f64,
            py as f64,
            alt as f64,
            heading,
            speed,
        );
        out.threat = Some(indicator);

        if is_cockpit && !already_announced {
            if let Some(st) = self.active_threat.as_mut() {
                st.announced = true;
            }
            out.events.push(DomainEvent::ThreatDetected {
                kind: threat.kind,
                dist_m: indicator.dist_m,
                rel_bearing_deg: indicator.rel_bearing_deg,
                delta_alt_m: indicator.delta_alt_m,
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn update_lookahead_and_planning(
        &mut self,
        snap: &GameSnapshot,
        now_ms: u64,
        f: FlightTelemetry,
        rem_m: Option<f32>,
        waypoints: &[Waypoint],
        airborne_alive: bool,
        out: &mut NavOutput,
    ) {
        if !airborne_alive {
            self.fast_since_ms = None;
            self.slow_since_ms = None;
            return;
        }

        // 5a. Upcoming route turn lookahead along `TJContract::Way` (1.2..=2.8 km ahead, >= 18 deg)
        if matches!(snap.phase, FlightPhase::Cruise | FlightPhase::Approach)
            && waypoints.len() >= 3
            && rem_m.is_none_or(|r| r > 2_500.0)
        {
            if let (Some(px), Some(py)) = (f.x, f.y) {
                if let Some((seg_idx, t)) = find_active_segment(waypoints, px, py) {
                    let a = waypoints[seg_idx];
                    let b = waypoints[seg_idx + 1];
                    let fx = a.x + t * (b.x - a.x);
                    let fy = a.y + t * (b.y - a.y);
                    let mut dist = (b.x - fx).hypot(b.y - fy);
                    let mut k = seg_idx + 1;
                    while k + 1 < waypoints.len() && dist <= 3_200.0 {
                        if (1_200.0..=2_800.0).contains(&dist)
                            && !self.announced_turn_vertices.contains(&k)
                        {
                            let p0 = waypoints[k - 1];
                            let p1 = waypoints[k];
                            let p2 = waypoints[k + 1];
                            let in_len = (p1.x - p0.x).hypot(p1.y - p0.y);
                            let out_len = (p2.x - p1.x).hypot(p2.y - p1.y);
                            if !in_len.is_finite()
                                || !out_len.is_finite()
                                || in_len < 1.0
                                || out_len < 1.0
                            {
                                break;
                            }
                            let h_in = (p1.y - p0.y).atan2(p1.x - p0.x).to_degrees();
                            let h_out = (p2.y - p1.y).atan2(p2.x - p1.x).to_degrees();
                            let delta = wrap_deg_180(h_out - h_in);
                            if delta.abs() >= 18.0 {
                                self.announced_turn_vertices.insert(k);
                                let direction = if delta < 0.0 {
                                    TurnDirection::Left
                                } else {
                                    TurnDirection::Right
                                };
                                out.events.push(DomainEvent::UpcomingTurnAhead {
                                    vertex_idx: k,
                                    dist_km: dist / 1000.0,
                                    direction,
                                    turn_deg: delta.abs(),
                                });
                                break;
                            }
                        }
                        let cur = waypoints[k];
                        let nxt = waypoints[k + 1];
                        dist += (nxt.x - cur.x).hypot(nxt.y - cur.y);
                        k += 1;
                    }
                }
            }
        }

        // 5b. Upcoming mountain ridge climb advisory (`TJContract::RidgeX` / `RidgeAlt`)
        if !self.ridge_announced
            && matches!(
                snap.phase,
                FlightPhase::Takeoff | FlightPhase::Cruise | FlightPhase::Approach
            )
            && f.alt.is_finite()
        {
            if let (Some(px), Some(contract)) = (f.x, snap.contract.as_ref()) {
                if let (Some(rx), Some(ralt)) = (contract.ridge_x, contract.ridge_alt) {
                    if rx.is_finite() && ralt.is_finite() && rx > 500.0 && ralt > 80.0 {
                        let dist_m = rx - px;
                        if (1_500.0..=5_500.0).contains(&dist_m) && f.alt < ralt + 120.0 {
                            self.ridge_announced = true;
                            let recommended_alt_m = ((ralt + 150.0) / 100.0).ceil() * 100.0;
                            out.events.push(DomainEvent::UpcomingRidgeAhead {
                                dist_km: dist_m / 1000.0,
                                ridge_alt_m: ralt,
                                current_alt_m: f.alt.max(0.0),
                                recommended_alt_m,
                            });
                        }
                    }
                }
            }
        }

        // 5c. Upcoming weather cell lookahead along heading (`TJContract::Cells`)
        if matches!(snap.phase, FlightPhase::Cruise | FlightPhase::Approach) {
            if let (Some(px), Some(py), Some(contract)) = (f.x, f.y, snap.contract.as_ref()) {
                let hdg_rad = f.heading.to_radians();
                let (hx, hy) = (hdg_rad.cos(), hdg_rad.sin());
                for (idx, cell) in contract.weather_cells.iter().enumerate() {
                    if cell.kind == WeatherKind::Clear
                        || cell.power < 0.15
                        || f.weather == cell.kind
                        || self.announced_weather_cells.contains(&idx)
                    {
                        continue;
                    }
                    let dx = cell.x - px;
                    let dy = cell.y - py;
                    let along = dx * hx + dy * hy;
                    if along <= 0.0 {
                        continue;
                    }
                    let perp = (dx * hy - dy * hx).abs();
                    if perp <= cell.radius + 350.0 {
                        let edge_dist = (dx.hypot(dy) - cell.radius).max(0.0);
                        if (1_200.0..=4_500.0).contains(&edge_dist) {
                            self.announced_weather_cells.insert(idx);
                            out.events.push(DomainEvent::UpcomingWeatherCellAhead {
                                cell_idx: idx,
                                dist_km: edge_dist / 1000.0,
                                kind: cell.kind,
                                power: cell.power,
                            });
                            break;
                        }
                    }
                }
            }
        }

        // 5d. Cruise airspeed coaching & periodic speed readout (km/h, rounded to 10 km/h)
        if snap.phase == FlightPhase::Cruise && f.speed.is_finite() && f.alt.is_finite() {
            let entered = *self.cruise_entered_ms.get_or_insert(now_ms);
            let current_kmh = mps_to_kmh_rounded_10(f.speed);
            let alt_m = f.alt.clamp(0.0, 9999.0).round() as u16;

            if rem_m.is_none_or(|r| r > 8_500.0) && f.alt > 200.0 {
                // Thresholds avoid overlap at 500 km/h (138.9 m/s): TooFast triggers at >505 km/h
                // (speaks 510+), while 240..252 km/h is a deliberate quiet hysteresis band.
                if f.speed > 140.3 {
                    let since = *self.fast_since_ms.get_or_insert(now_ms);
                    self.slow_since_ms = None;
                    if now_ms.saturating_sub(since) >= 8_000 {
                        self.fast_since_ms = None;
                        self.last_periodic_speed_ms = Some(now_ms);
                        out.events.push(DomainEvent::CruiseSpeedAdvisory {
                            current_kmh,
                            suggested_kmh: 400,
                            alt_m,
                            kind: SpeedAdvisoryKind::TooFast,
                        });
                    }
                } else if f.speed < 66.7 && f.alt > 250.0 {
                    let since = *self.slow_since_ms.get_or_insert(now_ms);
                    self.fast_since_ms = None;
                    if now_ms.saturating_sub(since) >= 6_000 {
                        self.slow_since_ms = None;
                        self.last_periodic_speed_ms = Some(now_ms);
                        out.events.push(DomainEvent::CruiseSpeedAdvisory {
                            current_kmh,
                            suggested_kmh: 340,
                            alt_m,
                            kind: SpeedAdvisoryKind::TooSlow,
                        });
                    }
                } else {
                    self.fast_since_ms = None;
                    self.slow_since_ms = None;
                    if (70.0..=138.9).contains(&f.speed)
                        && f.off_route < 250.0
                        && now_ms.saturating_sub(entered) >= 35_000
                        && self
                            .last_periodic_speed_ms
                            .is_none_or(|t| now_ms.saturating_sub(t) >= 75_000)
                    {
                        self.last_periodic_speed_ms = Some(now_ms);
                        out.events.push(DomainEvent::CruiseSpeedAdvisory {
                            current_kmh,
                            suggested_kmh: 400,
                            alt_m,
                            kind: SpeedAdvisoryKind::PeriodicNormal,
                        });
                    }
                }
            } else {
                self.fast_since_ms = None;
                self.slow_since_ms = None;
            }
        } else {
            self.fast_since_ms = None;
            self.slow_since_ms = None;
        }

        // 5e. Pre-approach planning & destination environment briefing
        if matches!(snap.phase, FlightPhase::Cruise | FlightPhase::Approach)
            && f.speed.is_finite()
            && f.alt.is_finite()
        {
            if let Some(rem) = rem_m {
                let current_kmh = mps_to_kmh_rounded_10(f.speed);
                let current_alt_m = f.alt.clamp(0.0, 9999.0).round() as u16;
                if (5_000.0..=8_500.0).contains(&rem) {
                    if !self.pre_slow_latched && f.speed > 102.0 {
                        self.pre_slow_latched = true;
                        out.events.push(DomainEvent::ApproachPlanAdvisory {
                            kind: ApproachPlanKind::PreSlowDown,
                            current_kmh,
                            target_kmh: 270,
                            current_alt_m,
                        });
                    }
                    if !self.pre_descend_latched && f.alt > 1_100.0 {
                        self.pre_descend_latched = true;
                        out.events.push(DomainEvent::ApproachPlanAdvisory {
                            kind: ApproachPlanKind::PreDescend,
                            current_kmh,
                            target_kmh: 270,
                            current_alt_m,
                        });
                    }
                }
                if (4_500.0..=7_000.0).contains(&rem) {
                    if let Some(contract) = snap.contract.as_ref() {
                        if !self.brief_night_latched && contract.is_night {
                            self.brief_night_latched = true;
                            out.events.push(DomainEvent::ApproachPlanAdvisory {
                                kind: ApproachPlanKind::NightApproach,
                                current_kmh,
                                target_kmh: 270,
                                current_alt_m,
                            });
                        }
                        if !self.brief_danger_latched && contract.danger >= 2 {
                            self.brief_danger_latched = true;
                            out.events.push(DomainEvent::ApproachPlanAdvisory {
                                kind: ApproachPlanKind::HighDangerApproach,
                                current_kmh,
                                target_kmh: 270,
                                current_alt_m,
                            });
                        }
                    }
                }
            }
        }
    }
}

/// Propagates a threat's static spawn position using constant `vel * dt_s`.
pub fn propagate_threat(
    threat: &ThreatInfo,
    dt_s: f64,
    plane_x: f64,
    plane_y: f64,
    plane_alt: f64,
    plane_heading_deg: f32,
    plane_speed_mps: f32,
) -> ThreatHudIndicator {
    let tx = threat.spawn_pos[0] + threat.vel[0] * dt_s;
    let ty = threat.spawn_pos[1] + threat.vel[1] * dt_s;
    let tz = threat.spawn_pos[2] + threat.vel[2] * dt_s;

    let dx = tx - plane_x;
    let dy = ty - plane_y;
    let dz = tz - plane_alt;
    let dist_m = (dx * dx + dy * dy).sqrt();

    let abs_bearing_deg = dy.atan2(dx).to_degrees() as f32;
    let rel_bearing_deg = wrap_deg_180(abs_bearing_deg - plane_heading_deg);

    let hdg_rad = (plane_heading_deg as f64).to_radians();
    let plane_vx = plane_speed_mps as f64 * hdg_rad.cos();
    let plane_vy = plane_speed_mps as f64 * hdg_rad.sin();
    let closing_mps = -((dx * (threat.vel[0] - plane_vx) + dy * (threat.vel[1] - plane_vy))
        / dist_m.max(1.0));

    ThreatHudIndicator {
        kind: threat.kind,
        dist_m: dist_m as f32,
        rel_bearing_deg,
        delta_alt_m: dz as f32,
        closing_mps: closing_mps as f32,
    }
}

/// Computes the unit tangent `(tx, ty)` of the active waypoint segment nearest `(px, py)`.
fn active_segment_tangent(waypoints: &[Waypoint], px: f32, py: f32) -> Option<(f32, f32)> {
    let (seg_idx, _t) = find_active_segment(waypoints, px, py)?;
    let a = waypoints[seg_idx];
    let b = waypoints[seg_idx + 1];
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1e-3 {
        None
    } else {
        Some((dx / len, dy / len))
    }
}

/// Finds the active waypoint segment index and projection parameter `t in [0, 1]`.
pub fn find_active_segment(waypoints: &[Waypoint], px: f32, py: f32) -> Option<(usize, f32)> {
    if waypoints.len() < 2 || !px.is_finite() || !py.is_finite() {
        return None;
    }

    let mut best_preferred: Option<(usize, f32, f32)> = None;
    let mut best_any: Option<(usize, f32, f32)> = None;

    for i in 0..(waypoints.len() - 1) {
        let a = waypoints[i];
        let b = waypoints[i + 1];
        if !a.x.is_finite() || !a.y.is_finite() || !b.x.is_finite() || !b.y.is_finite() {
            continue;
        }
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        let len_sq = dx * dx + dy * dy;
        if !len_sq.is_finite() {
            continue;
        }
        let t = if len_sq < 1e-4 {
            0.0
        } else {
            (((px - a.x) * dx + (py - a.y) * dy) / len_sq).clamp(0.0, 1.0)
        };
        let fx = a.x + t * dx;
        let fy = a.y + t * dy;
        let dist_sq = (px - fx) * (px - fx) + (py - fy) * (py - fy);
        if !dist_sq.is_finite() {
            continue;
        }

        if best_any.is_none_or(|(_, _, d)| dist_sq < d) {
            best_any = Some((i, t, dist_sq));
        }
        if b.x >= px - 500.0 && best_preferred.is_none_or(|(_, _, d)| dist_sq < d) {
            best_preferred = Some((i, t, dist_sq));
        }
    }

    best_preferred
        .or(best_any)
        .map(|(idx, t, _)| (idx, t))
}

/// Walks `lookahead_m` forward along the waypoint polyline starting from the projected footpoint.
pub fn polyline_lookahead(
    waypoints: &[Waypoint],
    px: f32,
    py: f32,
    lookahead_m: f32,
) -> Option<(f32, f32)> {
    let (mut seg_idx, t) = find_active_segment(waypoints, px, py)?;
    let a = waypoints[seg_idx];
    let b = waypoints[seg_idx + 1];
    let mut cur_x = a.x + t * (b.x - a.x);
    let mut cur_y = a.y + t * (b.y - a.y);
    let mut remaining = lookahead_m.max(0.0);

    loop {
        let end = waypoints[seg_idx + 1];
        let dx = end.x - cur_x;
        let dy = end.y - cur_y;
        let seg_rem = (dx * dx + dy * dy).sqrt();
        if seg_rem >= remaining && seg_rem > 1e-3 {
            let ratio = remaining / seg_rem;
            return Some((cur_x + dx * ratio, cur_y + dy * ratio));
        }
        remaining -= seg_rem;
        cur_x = end.x;
        cur_y = end.y;
        if seg_idx + 2 >= waypoints.len() {
            return Some((cur_x, cur_y));
        }
        seg_idx += 1;
    }
}

#[inline]
pub(crate) fn is_final_approach_mute(phase: FlightPhase, rem_m: Option<f32>, alt_m: f32) -> bool {
    match phase {
        // 进近末端：距目的地 ≤2 km 或高度 <300 m，跑道才是唯一基准
        FlightPhase::Approach => {
            rem_m.is_some_and(|rem| rem <= OFF_ROUTE_MUTE_REM_M) || alt_m < OFF_ROUTE_MUTE_ALT_M
        }
        // 距目的地 ≤2 km（阶段尚未切到 Approach 时）同样不再提示偏航
        FlightPhase::Cruise => rem_m.is_some_and(|rem| rem <= OFF_ROUTE_MUTE_REM_M),
        _ => false,
    }
}

#[inline]
pub(crate) const fn severity_rank(s: OffRouteSeverity) -> u8 {
    match s {
        OffRouteSeverity::OnCourse => 0,
        OffRouteSeverity::Slight => 1,
        OffRouteSeverity::Moderate => 2,
        OffRouteSeverity::Severe => 3,
    }
}
