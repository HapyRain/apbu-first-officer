use std::collections::HashMap;

use crate::model::DomainEvent;
use crate::snapshot::{FlightFlags, GameSnapshot, HazardInfo, HazardKind};

/// Anti-ghost sanitizer floor matching `spec_core.md` §4.1 (`0.02 <= level <= 2.0`).
#[inline]
pub fn is_valid_hazard(h: &HazardInfo) -> bool {
    (-1..=64).contains(&h.slot)
        && h.level.is_finite()
        && h.progress.is_finite()
        && (0.02..=2.0).contains(&h.level)
        && (0.0..=2.0).contains(&h.progress)
}

#[derive(Debug, Clone, Copy)]
struct FireSlotState {
    active: bool,
    escalated: bool,
    pending_since_ms: Option<u64>,
    last_seen_ms: u64,
    prev_level: f32,
    prev_level_ms: u64,
}

#[derive(Debug, Clone, Copy)]
struct MessSlotState {
    active: bool,
    pending_since_ms: u64,
    last_seen_ms: u64,
}

/// Tracks validated active hazards with Fire hysteresis, Breach dedup, Icing, HullLow, and cabin mess.
#[derive(Debug, Default)]
pub struct HazardTracker {
    fires: HashMap<i32, FireSlotState>,

    // Breach / WinBroken
    prev_win_broken: i16,
    breach_active: bool,
    breach_absent_since_ms: Option<u64>,
    breach_cleared_at_ms: Option<u64>,

    // Icing
    icing_pending_since_ms: Option<u64>,
    icing_active: bool,
    icing_clear_since_ms: Option<u64>,

    // Hull low
    hull_low_since_ms: Option<u64>,
    hull_low_latched: bool,
    hull_critical_latched: bool,

    // Cabin mess (Detailed tier)
    mess: HashMap<(HazardKind, i32), MessSlotState>,

    // Count of invalid hazards filtered by this tracker (live defense-in-depth)
    pub filtered_count: u64,
}

impl HazardTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset_world(&mut self) {
        *self = Self::default();
    }

    pub fn reset_flight(&mut self) {
        let filtered = self.filtered_count;
        *self = Self::default();
        self.filtered_count = filtered;
    }

    /// True if any Fire or Breach hazard is currently active (suppresses `KitchenFireDetector`).
    pub fn has_active_fire_or_breach(&self) -> bool {
        self.breach_active || self.fires.values().any(|f| f.active)
    }

    pub fn active_fire_count(&self) -> usize {
        self.fires.values().filter(|f| f.active).count()
    }

    pub fn is_breach_active(&self) -> bool {
        self.breach_active
    }

    pub fn is_icing_active(&self) -> bool {
        self.icing_active
    }

    /// Updates hazard tracking in live mode (`is_replay = false`).
    pub fn update(&mut self, snap: &GameSnapshot, _dt_ms: u64, out: &mut Vec<DomainEvent>) {
        self.update_with_replay(snap, false, out);
    }

    /// Updates hazard tracking with an explicit replay flag for debounce selection.
    pub fn update_with_replay(
        &mut self,
        snap: &GameSnapshot,
        is_replay: bool,
        out: &mut Vec<DomainEvent>,
    ) {
        self.update_with_context(snap, is_replay, true, out);
    }

    /// Role-aware hazard update so Standby does not consume cockpit-only cabin mess latches.
    pub fn update_with_context(
        &mut self,
        snap: &GameSnapshot,
        is_replay: bool,
        is_cockpit: bool,
        out: &mut Vec<DomainEvent>,
    ) {
        // Strict phase gate: never emit hazards or keep stale lamps in Lobby / Results / GameOver / Landed
        if !snap.phase.allows_hazard_alerts() {
            self.clear_all_active_hazards(snap.window_broken, snap.window_patched);
            return;
        }

        let now_ms = snap.captured_at_ms;
        let replay = is_replay;
        let crashed = snap
            .flight
            .is_some_and(|f| f.flags.contains(FlightFlags::CRASHED));
        if crashed {
            self.clear_all_active_hazards(snap.window_broken, snap.window_patched);
            return;
        }

        // 1. Collect valid hazards (defense-in-depth floor)
        let mut fire_samples: Vec<(i32, f32)> = Vec::new();
        let mut breach_hazard_slot: Option<i32> = None;
        let mut ice_hazard_count: u8 = 0;
        let mut mess_samples: Vec<(HazardKind, i32)> = Vec::new();

        let breach_floor = if self.breach_active { 0.10 } else { 0.15 };
        for h in &snap.hazards {
            if !is_valid_hazard(h) {
                self.filtered_count += 1;
                continue;
            }
            match h.kind {
                HazardKind::Fire => fire_samples.push((h.slot, h.level)),
                HazardKind::Breach if h.level >= breach_floor => {
                    breach_hazard_slot = Some(h.slot);
                }
                HazardKind::Ice if h.level >= 0.15 => {
                    ice_hazard_count = ice_hazard_count.saturating_add(1);
                }
                kind @ (HazardKind::Puddle
                | HazardKind::Vomit
                | HazardKind::Leak
                | HazardKind::Overflow)
                    if h.level >= 0.15 =>
                {
                    mess_samples.push((kind, h.slot));
                }
                _ => {}
            }
        }

        // 2. Fire lifecycle with hysteresis (>= 0.18 active, <= 0.12 or absent 1.5 s clear)
        let fire_debounce_ms = if replay { 0 } else { 200 };
        for (slot, level) in fire_samples {
            if level >= 0.18 {
                let entry = self.fires.entry(slot).or_insert(FireSlotState {
                    active: false,
                    escalated: false,
                    pending_since_ms: Some(now_ms),
                    last_seen_ms: now_ms,
                    prev_level: level,
                    prev_level_ms: now_ms,
                });
                let dt_lvl_s = now_ms.saturating_sub(entry.prev_level_ms) as f32 / 1000.0;
                let d_lvl_dt = if dt_lvl_s > 0.05 {
                    (level - entry.prev_level) / dt_lvl_s
                } else {
                    0.0
                };
                entry.last_seen_ms = now_ms;

                if !entry.active {
                    let since = *entry.pending_since_ms.get_or_insert(now_ms);
                    if !crashed && now_ms.saturating_sub(since) >= fire_debounce_ms {
                        entry.active = true;
                        out.push(DomainEvent::FireStarted { slot, level });
                    }
                } else if !crashed && !entry.escalated && level >= 0.80 && d_lvl_dt > 0.005 {
                    entry.escalated = true;
                    out.push(DomainEvent::FireEscalating { slot, level });
                }

                if dt_lvl_s >= 0.25 {
                    entry.prev_level = level;
                    entry.prev_level_ms = now_ms;
                }
            } else if level <= 0.12 {
                // Lingering extinguished embers: drop pending, let clear timeout handle active
                if let Some(entry) = self.fires.get_mut(&slot) {
                    entry.pending_since_ms = None;
                }
            } else if let Some(entry) = self.fires.get_mut(&slot) {
                // Dead-band (0.12..0.18): keep active embers alive, drop pending ignition timer
                if entry.active {
                    entry.last_seen_ms = now_ms;
                } else {
                    entry.pending_since_ms = None;
                }
            }
        }

        let mut cleared_fire_slots = Vec::new();
        for (&slot, state) in &self.fires {
            if now_ms.saturating_sub(state.last_seen_ms) >= 1_500 {
                cleared_fire_slots.push((slot, state.active));
            }
        }
        for (slot, was_active) in cleared_fire_slots {
            self.fires.remove(&slot);
            if was_active {
                out.push(DomainEvent::FireCleared { slot });
            }
        }

        // 3. Breach & WinBroken (active flight phases Takeoff..Approach)
        // Mask out already-patched windows and update baseline ONLY during active flight so a
        // broken window observed in Boarding is never silently swallowed before takeoff.
        if snap.phase.is_active_flight() {
            let unpatched_win = snap.window_broken & !snap.window_patched;
            let new_win_bits = unpatched_win & !self.prev_win_broken;
            self.prev_win_broken = unpatched_win;
            if new_win_bits != 0 || breach_hazard_slot.is_some() {
                self.breach_absent_since_ms = None;
                let suppressed = new_win_bits == 0
                    && !self.breach_active
                    && self
                        .breach_cleared_at_ms
                        .is_some_and(|t| now_ms.saturating_sub(t) < 5_000);
                if !suppressed && (!self.breach_active || new_win_bits != 0) {
                    self.breach_active = true;
                    self.breach_cleared_at_ms = None;
                    out.push(DomainEvent::BreachDetected {
                        slot: breach_hazard_slot,
                        win_broken_mask: unpatched_win,
                    });
                }
            } else if self.breach_active {
                let since = *self.breach_absent_since_ms.get_or_insert(now_ms);
                if now_ms.saturating_sub(since) >= 1_500 {
                    self.breach_active = false;
                    self.breach_absent_since_ms = None;
                    self.breach_cleared_at_ms = Some(now_ms);
                    out.push(DomainEvent::BreachCleared);
                }
            }
        } else {
            self.clear_airborne_hazards();
            self.prev_win_broken = 0;
        }

        // 4. Icing (max(ice_l, ice_r) >= 0.20 OR valid Ice hazard >= 0.15)
        if let Some(f) = snap.flight {
            if snap.phase.is_active_flight() {
                let max_ice = f.ice_l.max(f.ice_r);
                if max_ice >= 0.20 || ice_hazard_count > 0 {
                    self.icing_clear_since_ms = None;
                    let since = *self.icing_pending_since_ms.get_or_insert(now_ms);
                    if !self.icing_active && now_ms.saturating_sub(since) >= 500 {
                        self.icing_active = true;
                        out.push(DomainEvent::IcingDetected {
                            max_ice,
                            hazard_count: ice_hazard_count,
                        });
                    }
                } else {
                    self.icing_pending_since_ms = None;
                    if self.icing_active && max_ice <= 0.05 && ice_hazard_count == 0 {
                        let since = *self.icing_clear_since_ms.get_or_insert(now_ms);
                        if now_ms.saturating_sub(since) >= 3_000 {
                            self.icing_active = false;
                            self.icing_clear_since_ms = None;
                            out.push(DomainEvent::IcingCleared);
                        }
                    } else {
                        self.icing_clear_since_ms = None;
                    }
                }

                // 5. Hull low warning (< 45%, re-arm at < 25%, reset when repaired > 55%)
                if f.hull < 45.0 {
                    let since = *self.hull_low_since_ms.get_or_insert(now_ms);
                    if now_ms.saturating_sub(since) >= 1_000 {
                        if !self.hull_low_latched {
                            self.hull_low_latched = true;
                            if f.hull < 25.0 {
                                self.hull_critical_latched = true;
                            }
                            out.push(DomainEvent::HullLow { hull: f.hull });
                        } else if f.hull < 25.0 && !self.hull_critical_latched {
                            self.hull_critical_latched = true;
                            out.push(DomainEvent::HullLow { hull: f.hull });
                        }
                    }
                } else {
                    self.hull_low_since_ms = None;
                    if f.hull > 55.0 {
                        self.hull_low_latched = false;
                        self.hull_critical_latched = false;
                    }
                }
            }
        }

        // 6. Cabin mess (Puddle / Vomit / Leak / Overflow) — only latch while in cockpit
        if snap.phase.is_active_flight() && is_cockpit {
            for (kind, slot) in mess_samples {
                let entry = self.mess.entry((kind, slot)).or_insert(MessSlotState {
                    active: false,
                    pending_since_ms: now_ms,
                    last_seen_ms: now_ms,
                });
                entry.last_seen_ms = now_ms;
                if !entry.active && now_ms.saturating_sub(entry.pending_since_ms) >= 1_500 {
                    entry.active = true;
                    out.push(DomainEvent::CabinMessDetected { kind, slot });
                }
            }
            self.mess
                .retain(|_, s| now_ms.saturating_sub(s.last_seen_ms) < 3_000);
        }
    }

    fn clear_airborne_hazards(&mut self) {
        self.icing_active = false;
        self.icing_pending_since_ms = None;
        self.icing_clear_since_ms = None;
        self.hull_low_since_ms = None;
        self.breach_active = false;
        self.breach_absent_since_ms = None;
        self.breach_cleared_at_ms = None;
        self.mess.clear();
    }

    fn clear_all_active_hazards(&mut self, window_broken: i16, window_patched: i16) {
        self.fires.clear();
        self.clear_airborne_hazards();
        self.prev_win_broken = window_broken & !window_patched;
    }
}
