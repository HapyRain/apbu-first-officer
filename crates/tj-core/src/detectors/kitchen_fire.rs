use crate::detectors::station_state;
use crate::model::DomainEvent;
use crate::snapshot::{FlightFlags, GameSnapshot, StationKind};

/// Rate-bounded dual-path Kitchen hidden fire detector + microwave completion tip.
#[derive(Debug, Default)]
pub struct KitchenFireDetector {
    prev_hull: Option<f32>,

    // Microwave state==3 tracker
    prev_mw_state: Option<u8>,
    mw_none_streak: u8,
    mw3_entered_ms: Option<u64>,
    mw_done_alerted: bool,
    mw_burnt_at_ms: Option<u64>,

    // Hull bleed window
    bleed_start_ms: Option<u64>,
    bleed_h0: f32,
    bleed_ticks: u32,
    last_drop_ms: Option<u64>,
    kitchen_fire_active: bool,
}

impl KitchenFireDetector {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset_world(&mut self) {
        *self = Self::default();
    }

    pub fn reset_flight(&mut self) {
        *self = Self::default();
    }

    pub fn is_active(&self) -> bool {
        self.kitchen_fire_active
    }

    pub fn is_hull_dropping(&self, now_ms: u64) -> bool {
        self.last_drop_ms
            .is_some_and(|t| now_ms.saturating_sub(t) <= 2_500)
    }

    pub fn update(
        &mut self,
        snap: &GameSnapshot,
        has_active_fire_or_breach: bool,
        out: &mut Vec<DomainEvent>,
    ) {
        let now_ms = snap.captured_at_ms;
        let Some(f) = snap.flight else {
            self.prev_hull = None;
            self.reset_bleed();
            return;
        };

        let crashed = f.flags.contains(FlightFlags::CRASHED);
        let airborne = f.flags.contains(FlightFlags::AIRBORNE);

        // Microwave tracking runs in active phases (Boarding..Approach) even if hull isn't dropping
        if snap.phase.allows_hazard_alerts() && !crashed {
            let mw_state = station_state(&snap.stations, StationKind::Microwave, 0);
            match mw_state {
                Some(mw) => {
                    self.mw_none_streak = 0;
                    if mw == 3 {
                        if self.prev_mw_state != Some(3) {
                            self.mw3_entered_ms = Some(now_ms);
                            self.mw_done_alerted = false;
                            // New microwave cycle invalidates any previous burnt-cycle correlation.
                            self.mw_burnt_at_ms = None;
                        } else if let Some(entered) = self.mw3_entered_ms {
                            let held_ms = now_ms.saturating_sub(entered);
                            if held_ms >= 7_000 && !self.mw_done_alerted {
                                self.mw_done_alerted = true;
                                out.push(DomainEvent::MicrowaveDoneWaiting {
                                    waiting_s: held_ms as f32 / 1000.0,
                                });
                            }
                        }
                    } else if self.prev_mw_state == Some(3) {
                        if let Some(entered) = self.mw3_entered_ms.take() {
                            if now_ms.saturating_sub(entered) >= 6_000 {
                                self.mw_burnt_at_ms = Some(now_ms);
                            } else if mw == 0 {
                                self.mw_burnt_at_ms = None;
                            }
                        }
                        self.mw_done_alerted = false;
                    } else {
                        self.mw3_entered_ms = None;
                        self.mw_done_alerted = false;
                    }
                    self.prev_mw_state = Some(mw);
                }
                None => {
                    // Don't reset microwave state on a single transient missing read.
                    self.mw_none_streak = self.mw_none_streak.saturating_add(1);
                    if self.mw_none_streak >= 2 {
                        self.prev_mw_state = None;
                        self.mw3_entered_ms = None;
                        self.mw_done_alerted = false;
                    }
                }
            }
        } else {
            self.prev_mw_state = None;
            self.mw_none_streak = 0;
            self.mw3_entered_ms = None;
            self.mw_done_alerted = false;
        }

        // Suppress & reset bleed state when outside active phases, crashed, or explained by Fire/Breach
        let prev_hull = self.prev_hull;
        self.prev_hull = Some(f.hull);

        if !snap.phase.allows_hazard_alerts() || crashed || has_active_fire_or_breach {
            self.reset_bleed();
            return;
        }

        let Some(prev_h) = prev_hull else {
            return;
        };
        let delta_hull = f.hull - prev_h;
        if delta_hull > 0.5 || delta_hull < -5.0 {
            // Round reset, repair jump, or sudden impact damage spike (not a hidden kitchen bleed)
            self.reset_bleed();
            return;
        }

        if delta_hull < -0.005 {
            if self.bleed_start_ms.is_none() {
                self.bleed_start_ms = Some(now_ms);
                self.bleed_h0 = prev_h;
                self.bleed_ticks = 1;
            } else {
                self.bleed_ticks = self.bleed_ticks.saturating_add(1);
            }
            self.last_drop_ms = Some(now_ms);
        } else if let Some(last_drop) = self.last_drop_ms {
            if now_ms.saturating_sub(last_drop) > 3_000 {
                if self.kitchen_fire_active {
                    out.push(DomainEvent::KitchenFireCleared);
                }
                self.reset_bleed();
                return;
            }
        }

        if self.kitchen_fire_active {
            return;
        }

        let Some(bleed_start) = self.bleed_start_ms else {
            return;
        };
        let bleed_dur_s = now_ms.saturating_sub(bleed_start) as f32 / 1000.0;
        let total_drop = self.bleed_h0 - f.hull;
        if bleed_dur_s <= 0.0 || total_drop <= 0.0 {
            return;
        }
        let rate_per_s = total_drop / bleed_dur_s;

        // Path A: Microwave-correlated (Boarding..Approach)
        let mw_correlated = self.mw_burnt_at_ms.is_some_and(|mw_t| {
            let signed_diff = bleed_start as i64 - mw_t as i64;
            (-2_000..=15_000).contains(&signed_diff)
        });
        let path_a = mw_correlated
            && bleed_dur_s >= 2.0
            && self.bleed_ticks >= 3
            && total_drop >= 0.25
            && (0.06..=0.60).contains(&rate_per_s);

        // Path B: Unexplained airborne steady bleed
        let path_b = airborne
            && bleed_dur_s >= 4.0
            && self.bleed_ticks >= 5
            && total_drop >= 0.50
            && (0.06..=0.50).contains(&rate_per_s);

        if path_a || path_b {
            self.kitchen_fire_active = true;
            out.push(DomainEvent::KitchenFireDetected {
                rate_per_s,
                microwave_correlated: path_a,
            });
        }
    }

    fn reset_bleed(&mut self) {
        self.bleed_start_ms = None;
        self.bleed_h0 = 0.0;
        self.bleed_ticks = 0;
        self.last_drop_ms = None;
        self.kitchen_fire_active = false;
    }
}
