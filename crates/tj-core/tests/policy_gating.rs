//! Direct coverage for `CopilotEngine` policy gates: category toggles, Minimal/Standard/Detailed
//! tier filtering, and cooldown suppression (complements the replay/golden tests).

use tj_core::{
    ClipId, CopilotEngine, FlightFlags, FlightPhase, FlightTelemetry, GameSnapshot,
    GuidanceCategory, GuidanceTier, PassengerInfo, PaxState, SeatRef, SourceEvent, UserConfig,
    WeatherKind,
};

fn snap(ms: u64, phase: FlightPhase, flags: FlightFlags) -> GameSnapshot {
    GameSnapshot {
        seq: ms,
        world_epoch: 1,
        captured_at_ms: ms,
        phase,
        phase_start: 100.0,
        money: Some(100),
        quota: Some(500),
        quota_earned: Some(0),
        flights_left: Some(3),
        seats_taken: Some(2),
        gate_open: Some(true),
        contract: None,
        flight: Some(FlightTelemetry {
            x: Some(10_000.0),
            y: Some(0.0),
            alt: 1_000.0,
            heading: 0.0,
            ap_heading: None,
            ap_altitude: None,
            pitch: 0.0,
            roll: 0.0,
            speed: 110.0,
            vs: 0.0,
            throttle: 0.7,
            fuel: 0.8,
            hull: 100.0,
            turb: None,
            g_load: None,
            g_feel: None,
            ice_l: 0.0,
            ice_r: 0.0,
            yoke_x: None,
            yoke_y: None,
            dest_x: 50_000.0,
            weather: WeatherKind::Clear,
            weather_power: 0.0,
            off_route: 0.0,
            ap_trip_at: Some(-100.0),
            flags,
        }),
        local_seat: SeatRef::None,
        crew_count: 1,
        crews: Vec::new(),
        pax_telemetry_available: false,
        stations: Default::default(),
        hazards: Vec::new(),
        threat: None,
        window_broken: 0,
        window_patched: 0,
        birds_vec: None,
        passengers: Vec::new(),
        extinguishers_active: Some(false),
        active_extinguisher_charges: Vec::new(),
    }
}

fn clips(out: &tj_core::EngineStepOutput) -> Vec<ClipId> {
    out.voices.iter().map(|v| v.clip_id).collect()
}

const BOARDING_FLAGS: FlightFlags = FlightFlags::GEAR
    .union(FlightFlags::POWER)
    .union(FlightFlags::ENG0)
    .union(FlightFlags::ENG1)
    .union(FlightFlags::BELT);

/// First snapshot in Standby (so `prev_role` is seeded), then the player sits in the pilot seat.
fn enter_pilot_seat(eng: &mut CopilotEngine, cfg: &UserConfig, phase: FlightPhase) -> Vec<ClipId> {
    let mut s = snap(0, phase, BOARDING_FLAGS);
    let _ = eng.process_event(SourceEvent::Snapshot(s.clone()), cfg);
    s.seq = 1;
    s.captured_at_ms = 500;
    s.local_seat = SeatRef::PilotSeat;
    clips(&eng.process_event(SourceEvent::Snapshot(s), cfg))
}

#[test]
fn category_toggles_gate_matching_voice_requests() {
    let toggles = UserConfig::default().categories;
    assert!(toggles.is_enabled(GuidanceCategory::Checklists));
    assert!(toggles.is_enabled(GuidanceCategory::Navigation));
    assert!(toggles.is_enabled(GuidanceCategory::EconomyControl));
    assert!(toggles.is_enabled(GuidanceCategory::Hazards));
    assert!(toggles.is_enabled(GuidanceCategory::LandingFlavor));

    // Seat-entered clips belong to LandingFlavor: disabling that category must silence them.
    let mut cfg = UserConfig::default();
    cfg.categories.landing_flavor = false;
    let mut eng = CopilotEngine::new();
    let out = enter_pilot_seat(&mut eng, &cfg, FlightPhase::Boarding);
    assert!(
        !out.contains(&ClipId::SeatEnteredPilot),
        "disabled LandingFlavor category must gate seat_entered_pilot, got {out:?}"
    );

    // Same snapshot with the category enabled emits the welcome line.
    let mut cfg_on = UserConfig::default();
    cfg_on.categories.landing_flavor = true;
    let mut eng_on = CopilotEngine::new();
    let out_on = enter_pilot_seat(&mut eng_on, &cfg_on, FlightPhase::Boarding);
    assert!(out_on.contains(&ClipId::SeatEnteredPilot), "got {out_on:?}");
}

#[test]
fn tier_matrix_filters_standard_and_detailed_checklist_requests() {
    let pax = PassengerInfo {
        entity_id: 1,
        state: PaxState::Seated,
        seat_index: 2,
        buckled: false,
        satisfaction: None,
        need: None,
        asleep: None,
    };

    let run = |tier: GuidanceTier| -> (Vec<ClipId>, Vec<ClipId>, Vec<ClipId>) {
        let mut cfg = UserConfig::default();
        cfg.audio.tier = tier;
        let mut eng = CopilotEngine::new();

        let mut s = snap(0, FlightPhase::Boarding, BOARDING_FLAGS);
        s.pax_telemetry_available = true;
        s.passengers = vec![pax];
        let _ = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);

        s.seq = 1;
        s.captured_at_ms = 500;
        s.local_seat = SeatRef::PilotSeat;
        let first = clips(&eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg));

        // Still unbuckled after the 2 s cockpit-entry debounce (entry at t=500 -> 2_600).
        s.seq = 2;
        s.captured_at_ms = 2_600;
        let unbuckled = clips(&eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg));

        // Buckle everyone: checklist turns green and emits PreTakeoffReady (min_tier=Standard).
        s.seq = 3;
        s.captured_at_ms = 4_100;
        s.passengers[0].buckled = true;
        let ready = clips(&eng.process_event(SourceEvent::Snapshot(s), &cfg));
        (first, unbuckled, ready)
    };

    let (minimal_first, minimal_unbuckled, minimal_ready) = run(GuidanceTier::Minimal);
    assert!(minimal_first.contains(&ClipId::SeatEnteredPilot));
    assert!(
        minimal_unbuckled.is_empty(),
        "Minimal tier must suppress the Standard-tier pax reminder, got {minimal_unbuckled:?}"
    );
    assert!(
        minimal_ready.is_empty(),
        "Minimal tier must suppress the Standard-tier PreTakeoffReady, got {minimal_ready:?}"
    );

    let (standard_first, standard_unbuckled, standard_ready) = run(GuidanceTier::Standard);
    assert!(standard_first.contains(&ClipId::SeatEnteredPilot));
    assert!(standard_unbuckled.contains(&ClipId::PreTakeoffPaxUnbuckledSummary));
    assert!(standard_ready.contains(&ClipId::PreTakeoffReady));

    let (_detailed_first, detailed_unbuckled, detailed_ready) = run(GuidanceTier::Detailed);
    assert!(
        detailed_unbuckled.contains(&ClipId::PreTakeoffPaxSeat3),
        "Detailed tier should name the unbuckled seat, got {detailed_unbuckled:?}"
    );
    assert!(detailed_ready.contains(&ClipId::PreTakeoffReady));
}

#[test]
fn cooldown_suppresses_repeat_seat_welcome_until_window_elapses() {
    let cfg = UserConfig::default();
    let mut eng = CopilotEngine::new();

    let mut s = snap(0, FlightPhase::Boarding, BOARDING_FLAGS);
    let _ = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);
    s.seq = 1;
    s.captured_at_ms = 500;
    s.local_seat = SeatRef::PilotSeat;
    let first = clips(&eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg));
    assert!(first.contains(&ClipId::SeatEnteredPilot), "got {first:?}");

    // Leave the seat (Standby), then re-enter 10 s after the first welcome: inside 30 s cooldown.
    s.seq = 2;
    s.captured_at_ms = 5_500;
    s.local_seat = SeatRef::None;
    let _ = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);
    s.seq = 3;
    s.captured_at_ms = 10_500;
    s.local_seat = SeatRef::PilotSeat;
    let too_soon = clips(&eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg));
    assert!(
        !too_soon.contains(&ClipId::SeatEnteredPilot),
        "repeat inside 30 s cooldown must be dropped, got {too_soon:?}"
    );

    // Leave again and re-enter once 30 s have elapsed since the last emission (t=500 + 30 s).
    s.seq = 4;
    s.captured_at_ms = 20_500;
    s.local_seat = SeatRef::None;
    let _ = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);
    s.seq = 5;
    s.captured_at_ms = 31_500;
    s.local_seat = SeatRef::PilotSeat;
    let after_cooldown = clips(&eng.process_event(SourceEvent::Snapshot(s), &cfg));
    assert!(
        after_cooldown.contains(&ClipId::SeatEnteredPilot),
        "welcome should fire again after cooldown, got {after_cooldown:?}"
    );
}
