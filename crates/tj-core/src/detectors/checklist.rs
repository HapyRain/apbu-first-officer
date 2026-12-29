use std::collections::HashMap;

use crate::detectors::station_state;
use crate::model::{DomainEvent, DoorId, RoleMode};
use crate::snapshot::{FlightFlags, FlightPhase, GameSnapshot, PaxState, StationKind};
use crate::ui_contract::{ChecklistDotStatus, ChecklistDots};

/// Pre-takeoff, takeoff/climb gear+flaps, and airborne exterior door tracker.
#[derive(Debug, Default)]
pub struct ChecklistTracker {
    // Lifecycle tracking
    prev_phase: Option<FlightPhase>,
    prev_airborne: bool,
    prev_cockpit: bool,
    cockpit_entered_at_ms: Option<u64>,

    // Pre-takeoff latches (Boarding)
    doors_latched: bool,
    doors_reopen_since_ms: Option<u64>,
    ramp_latched: bool,
    belt_latched: bool,
    pax_latched: bool,
    pax_pending_since_ms: Option<u64>,
    ready_latched: bool,
    any_pre_takeoff_reminder: bool,

    // Post-takeoff Gear / Flaps latches (Cruise, Rem > 12 km)
    gear_down_since_ms: Option<u64>,
    flaps_down_since_ms: Option<u64>,
    gear_latched: bool,
    flaps_latched: bool,
    gear_remind_count: u8,
    flaps_remind_count: u8,
    last_gear_remind_ms: Option<u64>,
    last_flaps_remind_ms: Option<u64>,

    // Airborne door open debounce & cooldowns
    airborne_door_since_ms: Option<u64>,
    airborne_door_closed_since_ms: Option<u64>,
    active_airborne_door: Option<DoorId>,
    last_door_emit_by_id: HashMap<DoorId, u64>,
    last_any_door_emit_ms: Option<u64>,
}

impl ChecklistTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset_world(&mut self) {
        *self = Self::default();
    }

    pub fn reset_flight(&mut self) {
        let prev_cockpit = self.prev_cockpit;
        *self = Self::default();
        self.prev_cockpit = prev_cockpit;
    }

    pub fn update(&mut self, snap: &GameSnapshot, role: RoleMode, out: &mut Vec<DomainEvent>) {
        let now_ms = snap.captured_at_ms;
        let is_cockpit = role.is_cockpit();

        if is_cockpit && !self.prev_cockpit {
            self.cockpit_entered_at_ms = Some(now_ms);
            self.pax_pending_since_ms = Some(now_ms);
        } else if !is_cockpit {
            self.cockpit_entered_at_ms = None;
            self.pax_pending_since_ms = None;
        }
        self.prev_cockpit = is_cockpit;

        let Some(f) = snap.flight else {
            // Preserve prev_phase / prev_airborne so a missing Plane frame cannot swallow a phase edge.
            return;
        };

        let airborne = f.flags.contains(FlightFlags::AIRBORNE);
        let crashed = f.flags.contains(FlightFlags::CRASHED);

        // Takeoff transitions
        if self.prev_phase == Some(FlightPhase::Boarding) && snap.phase == FlightPhase::Takeoff {
            out.push(DomainEvent::TakeoffStarted);
        }
        if self.prev_phase.is_some()
            && !self.prev_airborne
            && airborne
            && matches!(snap.phase, FlightPhase::Takeoff | FlightPhase::Cruise)
        {
            out.push(DomainEvent::Airborne {
                speed: f.speed,
                pitch: f.pitch,
            });
        }

        // Pre-takeoff checklist (Boarding && Cockpit)
        if snap.phase == FlightPhase::Boarding && is_cockpit && !crashed {
            // If reset_flight kept prev_cockpit = true (seated in Lobby -> Boarding),
            // lazily initialize cockpit entry timers on the first Boarding frame.
            if self.cockpit_entered_at_ms.is_none() {
                self.cockpit_entered_at_ms = Some(now_ms);
                self.pax_pending_since_ms.get_or_insert(now_ms);
            }
            self.update_pre_takeoff(snap, now_ms, out);
        }

        // Post-takeoff Gear / Flaps latches (Cruise && Airborne && Rem > 12 km && Cockpit)
        let far_from_dest = f.rem_m().is_none_or(|r| r > 12_000.0);
        if is_cockpit && snap.phase == FlightPhase::Cruise && airborne && !crashed && far_from_dest {
            self.update_post_takeoff(now_ms, f.alt, f.flags, out);
        } else {
            self.gear_down_since_ms = None;
            self.flaps_down_since_ms = None;
            if !f.flags.contains(FlightFlags::GEAR) {
                self.gear_latched = false;
                self.gear_remind_count = 0;
            }
            if !f.flags.contains(FlightFlags::FLAPS) {
                self.flaps_latched = false;
                self.flaps_remind_count = 0;
            }
        }

        // Airborne door open hazard (Standby-allowed)
        if airborne && !crashed {
            self.update_airborne_doors(snap, now_ms, f.alt, f.flags, out);
        } else {
            self.airborne_door_since_ms = None;
            self.airborne_door_closed_since_ms = None;
            self.active_airborne_door = None;
        }

        self.prev_phase = Some(snap.phase);
        self.prev_airborne = airborne;
    }

    fn update_pre_takeoff(
        &mut self,
        snap: &GameSnapshot,
        now_ms: u64,
        out: &mut Vec<DomainEvent>,
    ) {
        let Some(f) = snap.flight else {
            return;
        };

        let open_doors = collect_open_exterior_doors(snap);
        let ramp_down = is_exterior_door_open(snap, StationKind::Ramp);
        let belt_on = f.flags.contains(FlightFlags::BELT);

        // 1. Exterior doors (2 s debounce when reopening after PreTakeoffReady was announced)
        if !open_doors.is_empty() {
            if !self.doors_latched {
                if self.ready_latched {
                    let since = *self.doors_reopen_since_ms.get_or_insert(now_ms);
                    if now_ms.saturating_sub(since) >= 2_000 {
                        self.doors_reopen_since_ms = None;
                        self.doors_latched = true;
                        self.any_pre_takeoff_reminder = true;
                        self.ready_latched = false;
                        out.push(DomainEvent::PreTakeoffDoorsOpen {
                            doors: open_doors.clone(),
                        });
                    }
                } else {
                    self.doors_latched = true;
                    self.any_pre_takeoff_reminder = true;
                    self.ready_latched = false;
                    out.push(DomainEvent::PreTakeoffDoorsOpen {
                        doors: open_doors.clone(),
                    });
                }
            }
        } else {
            self.doors_reopen_since_ms = None;
            self.doors_latched = false;
        }

        // 2. Boarding ramp (wait until exterior doors close if both open)
        if ramp_down {
            if open_doors.is_empty() && !self.ramp_latched {
                self.ramp_latched = true;
                self.any_pre_takeoff_reminder = true;
                self.ready_latched = false;
                out.push(DomainEvent::PreTakeoffRampDeployed);
            }
        } else {
            self.ramp_latched = false;
        }

        // 3. Seatbelt sign
        if !belt_on {
            if !self.belt_latched {
                self.belt_latched = true;
                self.any_pre_takeoff_reminder = true;
                self.ready_latched = false;
                out.push(DomainEvent::PreTakeoffBeltSignOff);
            }
        } else {
            self.belt_latched = false;
        }

        // 4. Unbuckled seated passengers (debounced 2.0 s after seat entry)
        let (total_seated, unbuckled_seats) = unbuckled_pax(snap);
        if snap.pax_telemetry_available && total_seated > 0 && !unbuckled_seats.is_empty() {
            let ready_to_check = self
                .pax_pending_since_ms
                .is_none_or(|t| now_ms.saturating_sub(t) >= 2_000);
            if ready_to_check && !self.pax_latched {
                self.pax_latched = true;
                self.any_pre_takeoff_reminder = true;
                self.ready_latched = false;
                out.push(DomainEvent::PreTakeoffPaxUnbuckled {
                    unbuckled_seats_1based: unbuckled_seats.clone(),
                    total_seated,
                });
            }
        } else {
            self.pax_latched = false;
        }

        // 5. Ready announcement
        let all_green = open_doors.is_empty()
            && !f.flags.contains(FlightFlags::DOOR_OPEN)
            && !ramp_down
            && belt_on
            && (!snap.pax_telemetry_available || unbuckled_seats.is_empty());

        let waited_after_entry = self
            .cockpit_entered_at_ms
            .is_some_and(|t| now_ms.saturating_sub(t) >= 3_000);

        if all_green && !self.ready_latched && (self.any_pre_takeoff_reminder || waited_after_entry)
        {
            self.ready_latched = true;
            out.push(DomainEvent::PreTakeoffReady);
        }
    }

    fn update_post_takeoff(
        &mut self,
        now_ms: u64,
        alt: f32,
        flags: FlightFlags,
        out: &mut Vec<DomainEvent>,
    ) {
        let gear = flags.contains(FlightFlags::GEAR);
        let flaps = flags.contains(FlightFlags::FLAPS);

        if gear {
            self.gear_down_since_ms.get_or_insert(now_ms);
        } else {
            self.gear_down_since_ms = None;
            self.gear_latched = false;
            self.gear_remind_count = 0;
            self.last_gear_remind_ms = None;
        }

        if flaps {
            self.flaps_down_since_ms.get_or_insert(now_ms);
        } else {
            self.flaps_down_since_ms = None;
            self.flaps_latched = false;
            self.flaps_remind_count = 0;
            self.last_flaps_remind_ms = None;
        }

        let gear_dur_ms = self
            .gear_down_since_ms
            .map(|t| now_ms.saturating_sub(t))
            .unwrap_or(0);
        let flaps_dur_ms = self
            .flaps_down_since_ms
            .map(|t| now_ms.saturating_sub(t))
            .unwrap_or(0);

        let gear_due = gear && !self.gear_latched && gear_dur_ms >= 10_000;
        let flaps_due = flaps && !self.flaps_latched && flaps_dur_ms >= 10_000;

        // Combined coalescing if both reach >= 10 s within 1.5 s of each other
        if gear_due && flaps_due {
            let diff = gear_dur_ms.abs_diff(flaps_dur_ms);
            if diff <= 1_500 {
                self.gear_latched = true;
                self.flaps_latched = true;
                self.gear_remind_count = 1;
                self.flaps_remind_count = 1;
                self.last_gear_remind_ms = Some(now_ms);
                self.last_flaps_remind_ms = Some(now_ms);
                out.push(DomainEvent::GearAndFlapsNotRetracted {
                    alt,
                    duration_s: gear_dur_ms.max(flaps_dur_ms) as f32 / 1000.0,
                });
                return;
            }
        }

        // Wait up to 1.5 s if the other surface is also down and about to cross 10 s
        let gear_wait_for_flaps = flaps && !self.flaps_latched && flaps_dur_ms >= 8_500 && gear_dur_ms < 11_500;
        let flaps_wait_for_gear = gear && !self.gear_latched && gear_dur_ms >= 8_500 && flaps_dur_ms < 11_500;

        let gear_repeat_due = gear
            && self.gear_latched
            && self.gear_remind_count == 1
            && self
                .last_gear_remind_ms
                .is_some_and(|t| now_ms.saturating_sub(t) >= 45_000);
        let flaps_repeat_due = flaps
            && self.flaps_latched
            && self.flaps_remind_count == 1
            && self
                .last_flaps_remind_ms
                .is_some_and(|t| now_ms.saturating_sub(t) >= 45_000);

        if gear_repeat_due && flaps_repeat_due {
            self.gear_remind_count = 2;
            self.flaps_remind_count = 2;
            self.last_gear_remind_ms = Some(now_ms);
            self.last_flaps_remind_ms = Some(now_ms);
            out.push(DomainEvent::GearAndFlapsNotRetracted {
                alt,
                duration_s: gear_dur_ms.max(flaps_dur_ms) as f32 / 1000.0,
            });
            return;
        }

        if gear_due && !gear_wait_for_flaps {
            self.gear_latched = true;
            self.gear_remind_count = 1;
            self.last_gear_remind_ms = Some(now_ms);
            out.push(DomainEvent::GearNotRetracted {
                alt,
                duration_s: gear_dur_ms as f32 / 1000.0,
            });
        } else if gear_repeat_due {
            self.gear_remind_count = 2;
            self.last_gear_remind_ms = Some(now_ms);
            out.push(DomainEvent::GearNotRetracted {
                alt,
                duration_s: gear_dur_ms as f32 / 1000.0,
            });
        }

        if flaps_due && !flaps_wait_for_gear {
            self.flaps_latched = true;
            self.flaps_remind_count = 1;
            self.last_flaps_remind_ms = Some(now_ms);
            out.push(DomainEvent::FlapsNotRetracted {
                alt,
                duration_s: flaps_dur_ms as f32 / 1000.0,
            });
        } else if flaps_repeat_due {
            self.flaps_remind_count = 2;
            self.last_flaps_remind_ms = Some(now_ms);
            out.push(DomainEvent::FlapsNotRetracted {
                alt,
                duration_s: flaps_dur_ms as f32 / 1000.0,
            });
        }
    }

    fn update_airborne_doors(
        &mut self,
        snap: &GameSnapshot,
        now_ms: u64,
        alt: f32,
        flags: FlightFlags,
        out: &mut Vec<DomainEvent>,
    ) {
        if flags.contains(FlightFlags::DOOR_OPEN) {
            self.airborne_door_closed_since_ms = None;
            let since = *self.airborne_door_since_ms.get_or_insert(now_ms);
            if now_ms.saturating_sub(since) >= 800 {
                let door = identify_open_exterior_door(snap);
                let global_ok = self
                    .last_any_door_emit_ms
                    .is_none_or(|t| now_ms.saturating_sub(t) >= 12_000);
                let per_door_ok = self
                    .last_door_emit_by_id
                    .get(&door)
                    .is_none_or(|t| now_ms.saturating_sub(*t) >= 20_000);

                if self.active_airborne_door != Some(door) && global_ok && per_door_ok {
                    self.active_airborne_door = Some(door);
                    self.last_any_door_emit_ms = Some(now_ms);
                    self.last_door_emit_by_id.insert(door, now_ms);
                    out.push(DomainEvent::AirborneDoorOpened { door, alt });
                }
            }
        } else {
            self.airborne_door_since_ms = None;
            if let Some(prev_door) = self.active_airborne_door {
                let since = *self.airborne_door_closed_since_ms.get_or_insert(now_ms);
                if now_ms.saturating_sub(since) >= 3_000 {
                    self.active_airborne_door = None;
                    self.airborne_door_closed_since_ms = None;
                    out.push(DomainEvent::AirborneDoorClosed { door: prev_door });
                }
            }
        }
    }
}

#[inline]
fn is_exterior_door_open(snap: &GameSnapshot, kind: StationKind) -> bool {
    station_state(&snap.stations, kind, 0) == Some(1)
}

fn collect_open_exterior_doors(snap: &GameSnapshot) -> Vec<DoorId> {
    let mut open = Vec::new();
    for (kind, door) in [
        (StationKind::MainDoor, DoorId::MainDoor),
        (StationKind::ExitL, DoorId::ExitL),
        (StationKind::ExitR, DoorId::ExitR),
    ] {
        if is_exterior_door_open(snap, kind) {
            open.push(door);
        }
    }
    open
}

/// Identifies the highest-priority open exterior door (including `Ramp[0]`).
pub fn identify_open_exterior_door(snap: &GameSnapshot) -> DoorId {
    collect_open_exterior_doors(snap)
        .into_iter()
        .next()
        .or_else(|| is_exterior_door_open(snap, StationKind::Ramp).then_some(DoorId::Ramp))
        .unwrap_or(DoorId::Unknown)
}

/// Counts seated passengers and collects 1-based seat numbers of unbuckled seated passengers.
/// Unmapped seat indices (`< 0` or `>= 10`) are recorded as sentinel `0` so they remain counted.
pub fn unbuckled_pax(snap: &GameSnapshot) -> (u8, Vec<u8>) {
    if !snap.pax_telemetry_available {
        return (0, Vec::new());
    }
    let mut seated = 0u8;
    let mut unbuckled = Vec::new();
    for p in &snap.passengers {
        if p.state == PaxState::Seated {
            seated = seated.saturating_add(1);
            if !p.buckled {
                if (0..=9).contains(&p.seat_index) {
                    unbuckled.push((p.seat_index + 1) as u8);
                } else {
                    unbuckled.push(0);
                }
            }
        }
    }
    unbuckled.sort_unstable();
    (seated, unbuckled)
}

/// Projects the fixed 5-dot checklist strip (`doors`, `belts`, `gear`, `flaps`, `ap`) for the HUD.
pub fn checklist_dots(snap: &GameSnapshot) -> ChecklistDots {
    let Some(f) = snap.flight else {
        return ChecklistDots::default();
    };
    let flags = f.flags;
    let airborne = flags.contains(FlightFlags::AIRBORNE);
    let door_open = flags.contains(FlightFlags::DOOR_OPEN)
        || identify_open_exterior_door(snap) != DoorId::Unknown;

    let doors = if door_open {
        if airborne {
            ChecklistDotStatus::Critical
        } else {
            ChecklistDotStatus::Warning
        }
    } else {
        ChecklistDotStatus::Ok
    };

    let belts = match snap.phase {
        FlightPhase::Boarding | FlightPhase::Takeoff | FlightPhase::Approach => {
            if !flags.contains(FlightFlags::BELT) {
                ChecklistDotStatus::Warning
            } else {
                let (_, unbuckled) = unbuckled_pax(snap);
                if snap.pax_telemetry_available && !unbuckled.is_empty() {
                    ChecklistDotStatus::Warning
                } else {
                    ChecklistDotStatus::Ok
                }
            }
        }
        FlightPhase::Cruise => {
            if flags.contains(FlightFlags::BELT) {
                ChecklistDotStatus::Ok
            } else {
                ChecklistDotStatus::NotApplicable
            }
        }
        _ => ChecklistDotStatus::NotApplicable,
    };

    let gear = match snap.phase {
        FlightPhase::Cruise if airborne && f.rem_m().is_none_or(|r| r > 12_000.0) => {
            if flags.contains(FlightFlags::GEAR) {
                ChecklistDotStatus::Warning
            } else {
                ChecklistDotStatus::Ok
            }
        }
        FlightPhase::Approach if airborne => {
            if flags.contains(FlightFlags::GEAR) {
                ChecklistDotStatus::Ok
            } else if f.alt < 300.0 {
                ChecklistDotStatus::Critical
            } else {
                ChecklistDotStatus::Warning
            }
        }
        FlightPhase::Takeoff | FlightPhase::Landed => {
            if flags.contains(FlightFlags::GEAR) {
                ChecklistDotStatus::Ok
            } else {
                ChecklistDotStatus::Warning
            }
        }
        _ => ChecklistDotStatus::NotApplicable,
    };

    let flaps = match snap.phase {
        FlightPhase::Cruise if airborne && f.rem_m().is_none_or(|r| r > 12_000.0) => {
            if flags.contains(FlightFlags::FLAPS) {
                ChecklistDotStatus::Warning
            } else {
                ChecklistDotStatus::Ok
            }
        }
        FlightPhase::Approach if airborne => {
            if flags.contains(FlightFlags::FLAPS) {
                ChecklistDotStatus::Ok
            } else if f.alt < 220.0 {
                ChecklistDotStatus::Warning
            } else {
                ChecklistDotStatus::NotApplicable
            }
        }
        _ => ChecklistDotStatus::NotApplicable,
    };

    let ap = match snap.phase {
        FlightPhase::Cruise | FlightPhase::Approach if airborne => {
            if flags.contains(FlightFlags::AP) {
                ChecklistDotStatus::Ok
            } else {
                ChecklistDotStatus::NotApplicable
            }
        }
        _ => ChecklistDotStatus::NotApplicable,
    };

    ChecklistDots {
        doors,
        belts,
        gear,
        flaps,
        ap,
    }
}
