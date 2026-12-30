use tj_core::{
    is_valid_hazard, ApproachCoach, AttachStatus, ChecklistTracker, ClipId, ContractInfo,
    CopilotEngine, DomainEvent, FlightFlags, FlightPhase, FlightTelemetry, FuelMonitor,
    GameSnapshot, GuidanceTier, HazardInfo, HazardKind, HazardTracker, KitchenFireDetector,
    PassengerInfo, PaxState, ReplayFormatVersion, RoleMode, SeatRef, SessionMode, SourceEvent,
    StationKey, StationKind, StationMap, StationState, SystemsTracker, UserConfig, WeatherKind,
};

fn make_snap(ms: u64, phase: FlightPhase, flags: FlightFlags) -> GameSnapshot {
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
        local_seat: SeatRef::PilotSeat,
        crew_count: 1,
        crews: Vec::new(),
        pax_telemetry_available: false,
        stations: StationMap::new(),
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

#[test]
fn hazard_sanitizer_blocks_zero_ghosts_and_garbage() {
    assert!(!is_valid_hazard(&HazardInfo {
        entity_id: 1,
        kind: HazardKind::Fire,
        slot: 0,
        level: 0.0,
        progress: 0.0,
    }));
    assert!(!is_valid_hazard(&HazardInfo {
        entity_id: 2,
        kind: HazardKind::Fire,
        slot: -2000773120,
        level: 0.5,
        progress: 0.0,
    }));
    assert!(!is_valid_hazard(&HazardInfo {
        entity_id: 3,
        kind: HazardKind::Fire,
        slot: 1,
        level: 44.0,
        progress: 0.0,
    }));
    assert!(is_valid_hazard(&HazardInfo {
        entity_id: 4,
        kind: HazardKind::Fire,
        slot: 2,
        level: 0.35,
        progress: 0.0,
    }));
}

#[test]
fn pax_seat_checklist_and_ready_in_detailed_tier() {
    let mut eng = CopilotEngine::new();
    let mut cfg = UserConfig::default();
    cfg.audio.tier = GuidanceTier::Detailed;

    let mut snap = make_snap(0, FlightPhase::Boarding, FlightFlags::GEAR | FlightFlags::POWER | FlightFlags::ENG0 | FlightFlags::ENG1 | FlightFlags::BELT);
    snap.pax_telemetry_available = true;
    snap.passengers = vec![
        PassengerInfo { entity_id: 1, state: PaxState::Seated, seat_index: 2, buckled: false, satisfaction: None, need: None, asleep: None },
        PassengerInfo { entity_id: 2, state: PaxState::Seated, seat_index: 5, buckled: false, satisfaction: None, need: None, asleep: None },
    ];
    let _ = eng.process_event(SourceEvent::Snapshot(snap.clone()), &cfg);

    snap.captured_at_ms = 2_500;
    let out = eng.process_event(SourceEvent::Snapshot(snap.clone()), &cfg);
    let clips: Vec<ClipId> = out.voices.iter().map(|v| v.clip_id).collect();
    assert!(clips.contains(&ClipId::PreTakeoffPaxSeat3));
    assert!(clips.contains(&ClipId::PreTakeoffPaxSeat6));

    // Buckle all -> PreTakeoffReady
    snap.captured_at_ms = 4_000;
    for p in &mut snap.passengers {
        p.buckled = true;
    }
    let ready_out = eng.process_event(SourceEvent::Snapshot(snap), &cfg);
    assert!(ready_out.voices.iter().any(|v| v.clip_id == ClipId::PreTakeoffReady));
}

#[test]
fn engine_fail_both_and_hull_low_and_ditched() {
    let mut eng = CopilotEngine::new();
    let cfg = UserConfig::default();
    let base_flags = FlightFlags::AIRBORNE | FlightFlags::POWER | FlightFlags::ENG0 | FlightFlags::ENG1;
    let _ = eng.process_event(SourceEvent::Snapshot(make_snap(0, FlightPhase::Cruise, base_flags)), &cfg);

    // Both engines fail + Hull drops below 45 (live 200 ms debounce prevents single-frame trigger)
    let mut s = make_snap(300, FlightPhase::Cruise, FlightFlags::AIRBORNE | FlightFlags::POWER);
    s.flight.as_mut().unwrap().hull = 42.0;
    let out0 = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);
    assert!(out0.voices.is_empty());

    s.captured_at_ms = 550;
    let out1 = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);
    assert!(out1.voices.iter().any(|v| v.clip_id == ClipId::EngineFailBoth));

    // Hold hull < 45 for >= 1 s
    s.captured_at_ms = 1_500;
    let out2 = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);
    assert!(out2.voices.iter().any(|v| v.clip_id == ClipId::HullLowWarning));

    // Ditch in water -> clears queue + emits DitchedWater
    s.captured_at_ms = 2_000;
    s.flight.as_mut().unwrap().flags |= FlightFlags::DITCHED;
    let out3 = eng.process_event(SourceEvent::Snapshot(s), &cfg);
    assert_eq!(out3.clear_audio_queue, Some(false));
    assert!(out3.voices.iter().any(|v| v.clip_id == ClipId::DitchedWater));
}

#[test]
fn world_unloaded_resets_state_and_clears_queue() {
    let mut eng = CopilotEngine::new();
    let cfg = UserConfig::default();
    let out = eng.process_event(
        SourceEvent::WorldUnloaded {
            world_epoch: 2,
            captured_at_ms: 5_000,
        },
        &cfg,
    );
    assert_eq!(out.clear_audio_queue, Some(false));
    assert!(matches!(
        eng.last_domain_events().first(),
        Some(DomainEvent::WorldReset { world_epoch: 2, .. })
    ));
}

#[test]
fn standby_gates_non_standby_and_respects_crash_toggle() {
    let mut eng = CopilotEngine::new();
    let mut cfg = UserConfig::default();
    cfg.audio.announce_crash_in_standby = false;
    cfg.audio.tier = GuidanceTier::Detailed;

    let mut s = make_snap(0, FlightPhase::Cruise, FlightFlags::AIRBORNE | FlightFlags::POWER | FlightFlags::ENG0 | FlightFlags::ENG1);
    s.local_seat = SeatRef::None;
    let _ = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);

    // Crashed should be suppressed in Standby when announce_crash_in_standby == false
    s.captured_at_ms = 500;
    s.flight.as_mut().unwrap().flags |= FlightFlags::CRASHED;
    let out = eng.process_event(SourceEvent::Snapshot(s), &cfg);
    assert!(!out.voices.iter().any(|v| v.clip_id == ClipId::Crashed));
}

#[test]
fn microwave_done_tip_and_kitchen_fire_path_a() {
    let mut eng = CopilotEngine::new();
    let mut cfg = UserConfig::default();
    cfg.audio.tier = GuidanceTier::Detailed;

    let flags = FlightFlags::AIRBORNE | FlightFlags::POWER | FlightFlags::ENG0 | FlightFlags::ENG1;
    let mut s = make_snap(0, FlightPhase::Cruise, flags);
    s.stations.insert(
        StationKey { kind: StationKind::Microwave, index: 0 },
        StationState { state: 3, timer: 0.0, progress: 1.0, occupied: false },
    );
    let _ = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);

    // Hold Microwave state == 3 for 7.2 s -> MicrowaveDoneTip
    s.captured_at_ms = 7_200;
    let tip_out = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);
    assert!(tip_out.voices.iter().any(|v| v.clip_id == ClipId::MicrowaveDoneTip));

    // Microwave transitions 3 -> 0 (burnt)
    s.captured_at_ms = 10_200;
    s.stations.get_mut(&StationKey { kind: StationKind::Microwave, index: 0 }).unwrap().state = 0;
    let _ = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);

    // Steady -0.2/s hull bleed for 3 s
    let mut fired = false;
    for i in 1..=6u64 {
        s.captured_at_ms = 10_200 + i * 500;
        s.flight.as_mut().unwrap().hull = 100.0 - i as f32 * 0.1;
        let out = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);
        if out.voices.iter().any(|v| v.clip_id == ClipId::KitchenFireSolo) {
            fired = true;
        }
    }
    assert!(fired);
}

#[test]
fn kitchen_fire_path_a_survives_new_short_microwave_cycle() {
    let mut det = KitchenFireDetector::new();
    let mut ev = Vec::new();
    // On ground (Path B requires airborne), so only Path A can detect the kitchen fire.
    let flags = FlightFlags::GEAR | FlightFlags::POWER | FlightFlags::ENG0 | FlightFlags::ENG1;
    let mut s = make_snap(0, FlightPhase::Boarding, flags);
    s.stations.insert(
        StationKey { kind: StationKind::Microwave, index: 0 },
        StationState { state: 3, timer: 0.0, progress: 1.0, occupied: false },
    );
    det.update(&s, false, &mut ev);

    // First cycle burns (>= 6 s in state 3 -> 0 at 7_000 ms)
    s.captured_at_ms = 7_000;
    s.stations.get_mut(&StationKey { kind: StationKind::Microwave, index: 0 }).unwrap().state = 0;
    det.update(&s, false, &mut ev);

    // A quick second microwave cycle (3 -> 0 in 1 s) must not erase the previous burn anchor.
    s.captured_at_ms = 8_000;
    s.stations.get_mut(&StationKey { kind: StationKind::Microwave, index: 0 }).unwrap().state = 3;
    det.update(&s, false, &mut ev);
    s.captured_at_ms = 9_000;
    s.stations.get_mut(&StationKey { kind: StationKind::Microwave, index: 0 }).unwrap().state = 0;
    det.update(&s, false, &mut ev);

    // Steady -0.2/s hull bleed for 3 s starting inside the 15 s correlation window.
    let mut fired = false;
    for i in 1..=6u64 {
        s.captured_at_ms = 9_000 + i * 500;
        s.flight.as_mut().unwrap().hull = 100.0 - i as f32 * 0.1;
        det.update(&s, false, &mut ev);
        if ev.iter().any(|e| matches!(e, DomainEvent::KitchenFireDetected { microwave_correlated: true, .. })) {
            fired = true;
        }
    }
    assert!(fired, "Path A kitchen fire must still correlate after a brief subsequent microwave cycle");
}

#[test]
fn breach_cleared_aligns_to_1500ms_deadband_and_suppresses_3s_rebound() {
    let mut hz = HazardTracker::new();
    let mut ev = Vec::new();
    let flags = FlightFlags::AIRBORNE | FlightFlags::POWER | FlightFlags::ENG0 | FlightFlags::ENG1;

    let mut s = make_snap(0, FlightPhase::Cruise, flags);
    s.hazards = vec![HazardInfo {
        entity_id: 1,
        kind: HazardKind::Breach,
        slot: 1,
        level: 0.20,
        progress: 0.0,
    }];
    hz.update(&s, 100, &mut ev);
    assert!(ev.iter().any(|e| matches!(e, DomainEvent::BreachDetected { .. })));
    ev.clear();

    // Dead-band: dropping to 0.12 while active must keep Breach alive (no premature clear).
    s.captured_at_ms = 2_000;
    s.hazards[0].level = 0.12;
    hz.update(&s, 2_000, &mut ev);
    assert!(ev.is_empty());

    // Clear after 1.5 s absent (aligned with Fire).
    s.captured_at_ms = 2_100;
    s.hazards.clear();
    hz.update(&s, 100, &mut ev);
    assert!(ev.is_empty());
    s.captured_at_ms = 3_600;
    hz.update(&s, 1_500, &mut ev);
    assert!(ev.iter().any(|e| matches!(e, DomainEvent::BreachCleared)));
    ev.clear();

    // Hazard-only rebound 3 s after clear is suppressed (prevents flip-flop P0 spam).
    s.captured_at_ms = 6_600;
    s.hazards = vec![HazardInfo {
        entity_id: 1,
        kind: HazardKind::Breach,
        slot: 1,
        level: 0.20,
        progress: 0.0,
    }];
    hz.update(&s, 3_000, &mut ev);
    assert!(!ev.iter().any(|e| matches!(e, DomainEvent::BreachDetected { .. })));

    // Sustained past the 5 s suppression window re-arms cleanly.
    s.captured_at_ms = 8_700;
    hz.update(&s, 2_100, &mut ev);
    assert!(ev.iter().any(|e| matches!(e, DomainEvent::BreachDetected { .. })));
    ev.clear();

    // Clear again, then verify a real NEW broken window bit bypasses suppression immediately.
    s.captured_at_ms = 9_000;
    s.hazards.clear();
    hz.update(&s, 300, &mut ev);
    s.captured_at_ms = 10_500;
    hz.update(&s, 1_500, &mut ev);
    assert!(ev.iter().any(|e| matches!(e, DomainEvent::BreachCleared)));
    ev.clear();

    s.captured_at_ms = 11_500;
    s.window_broken = 1;
    hz.update(&s, 1_000, &mut ev);
    assert!(ev.iter().any(|e| matches!(e, DomainEvent::BreachDetected { .. })));
}

#[test]
fn approach_descent_too_fast_fires_at_minus_6_with_gear_and_ignores_dive_below_22() {
    let gear_flags = FlightFlags::AIRBORNE | FlightFlags::GEAR | FlightFlags::FLAPS | FlightFlags::POWER;
    let mut coach = ApproachCoach::new();
    let mut ev = Vec::new();
    // Extreme dive (VS = -25 < -22) is excluded from DescentTooFast (handled by GPWS).
    coach.update(&airborne_approach_snap(0, FlightPhase::Approach, 100.0, -25.0, -15.0, 0.0, 80.0, gear_flags), 100, &mut ev);
    coach.update(&airborne_approach_snap(1_000, FlightPhase::Approach, 80.0, -25.0, -15.0, 0.0, 80.0, gear_flags), 1_000, &mut ev);
    assert!(!ev.iter().any(|e| matches!(e, DomainEvent::ApproachDescentTooFast { .. })));

    // Moderate excessive sink rate (VS = -6.5) with gear at 100 m triggers once.
    coach.update(&airborne_approach_snap(2_000, FlightPhase::Approach, 100.0, -6.5, -3.0, 0.0, 55.0, gear_flags), 1_000, &mut ev);
    coach.update(&airborne_approach_snap(3_000, FlightPhase::Approach, 93.0, -6.5, -3.0, 0.0, 55.0, gear_flags), 1_000, &mut ev);
    assert_eq!(ev.iter().filter(|e| matches!(e, DomainEvent::ApproachDescentTooFast { .. })).count(), 1);
}

#[allow(clippy::too_many_arguments)]
fn airborne_approach_snap(
    ms: u64,
    phase: FlightPhase,
    alt: f32,
    vs: f32,
    pitch: f32,
    roll: f32,
    speed: f32,
    flags: FlightFlags,
) -> GameSnapshot {
    let mut s = make_snap(ms, phase, flags);
    let f = s.flight.as_mut().unwrap();
    f.alt = alt;
    f.vs = vs;
    f.pitch = pitch;
    f.roll = roll;
    f.speed = speed;
    s
}

#[test]
fn approach_landing_logic_no_gpws_when_configured_and_one_shot_cues() {
    let configured = FlightFlags::AIRBORNE
        | FlightFlags::GEAR
        | FlightFlags::FLAPS
        | FlightFlags::BELT
        | FlightFlags::POWER
        | FlightFlags::ENG0
        | FlightFlags::ENG1
        | FlightFlags::AP;
    let mut coach = ApproachCoach::new();
    let mut ev = Vec::new();
    let mut t = 0u64;

    // 先在 Cruise，再进入进近（480 m）→ ApproachEntered（中途附着保持静默）
    coach.update(
        &airborne_approach_snap(t, FlightPhase::Cruise, 520.0, -2.0, 0.0, 0.0, 90.0, configured),
        400,
        &mut ev,
    );
    assert!(ev.is_empty());
    t += 400;
    coach.update(
        &airborne_approach_snap(t, FlightPhase::Approach, 480.0, -8.0, -2.0, 0.0, 80.0, configured),
        400,
        &mut ev,
    );
    assert!(ev.iter().any(|e| matches!(e, DomainEvent::ApproachEntered { .. })));
    ev.clear();

    // 已放起落架+襟翼的陡降（200 m / -34 m/s）属于正常降落：不应触发 GPWS，也不应在 150 m 以上报下降过快
    for k in 0..6 {
        t += 400;
        coach.update(
            &airborne_approach_snap(t, FlightPhase::Approach, 200.0 - k as f32, -34.0, -12.0, 0.0, 80.0, configured),
            400,
            &mut ev,
        );
    }
    assert!(
        !ev.iter().any(|e| matches!(e, DomainEvent::GpwsActive { .. })),
        "landing-configured descent must not trigger GPWS"
    );
    assert!(!ev.iter().any(|e| matches!(e, DomainEvent::ApproachDescentTooFast { .. })));
    ev.clear();

    // 低空 100 m 且 VS -18 m/s：只提醒一次“下降率偏大”
    for _ in 0..6 {
        t += 400;
        coach.update(
            &airborne_approach_snap(t, FlightPhase::Approach, 100.0, -18.0, -10.0, 0.0, 75.0, configured),
            400,
            &mut ev,
        );
    }
    assert_eq!(
        ev.iter().filter(|e| matches!(e, DomainEvent::ApproachDescentTooFast { .. })).count(),
        1
    );
    ev.clear();

    // 贴近跑道 8 m、VS -8 m/s：只提示一次“拉平”，重复采样不再刷
    for k in 0..6 {
        t += 400;
        coach.update(
            &airborne_approach_snap(t, FlightPhase::Approach, 8.0 - k as f32 * 0.8, -8.0, -3.0, 0.0, 55.0, configured),
            400,
            &mut ev,
        );
    }
    assert_eq!(
        ev.iter().filter(|e| matches!(e, DomainEvent::ApproachFlareRequired { .. })).count(),
        1
    );
    assert!(!ev.iter().any(|e| matches!(e, DomainEvent::GpwsActive { .. })));
}

#[test]
fn backup_gpws_only_for_unconfigured_dive_and_systems_suppresses_final_gpws() {
    // 未放襟翼的俯冲（180 m / VS -40 m/s）→ 兜底 GPWS 只响一次
    let dive_flags = FlightFlags::AIRBORNE
        | FlightFlags::GEAR
        | FlightFlags::BELT
        | FlightFlags::POWER
        | FlightFlags::ENG0
        | FlightFlags::ENG1
        | FlightFlags::AP;
    let mut coach = ApproachCoach::new();
    let mut ev = Vec::new();
    let mut t = 0u64;
    for k in 0..5 {
        t += 400;
        coach.update(
            &airborne_approach_snap(t, FlightPhase::Approach, 180.0 - k as f32 * 2.0, -40.0, -20.0, 0.0, 100.0, dive_flags),
            400,
            &mut ev,
        );
    }
    assert_eq!(ev.iter().filter(|e| matches!(e, DomainEvent::GpwsActive { .. })).count(), 1);

    // SystemsTracker：进近末段（起落架+襟翼已放、<120 m 且 VS >= -48）即使游戏 bGpws=1 也不重复喊 GPWS
    let mut sys = SystemsTracker::new();
    let mut ev = Vec::new();
    let final_flags = dive_flags | FlightFlags::FLAPS | FlightFlags::GPWS;
    let s = airborne_approach_snap(0, FlightPhase::Approach, 60.0, -5.0, -2.0, 0.0, 55.0, final_flags);
    sys.update_with_replay(&s, true, RoleMode::Pilot, SessionMode::Solo, &mut ev);
    assert!(!ev.iter().any(|e| matches!(e, DomainEvent::GpwsActive { .. })));

    // 极端下坠（<120 m、已放轮放襟翼、VS = -50 < -48、bGpws=1）必须触发 GPWS，不得存在盲区
    let s_plunge = airborne_approach_snap(100, FlightPhase::Approach, 80.0, -50.0, -35.0, 0.0, 140.0, final_flags);
    sys.update_with_replay(&s_plunge, true, RoleMode::Pilot, SessionMode::Solo, &mut ev);
    assert!(ev.iter().any(|e| matches!(e, DomainEvent::GpwsActive { .. })));

    // 显式 live 模式（is_replay=false）下即使单帧 dt=400 ms 也不跳过 200 ms 防抖
    let mut live_sys = SystemsTracker::new();
    let mut live_ev = Vec::new();
    let s_cruise = airborne_approach_snap(400, FlightPhase::Cruise, 800.0, -40.0, -20.0, 0.0, 110.0, dive_flags | FlightFlags::GPWS);
    live_sys.update(&s_cruise, 400, RoleMode::Pilot, SessionMode::Solo, &mut live_ev);
    assert!(!live_ev.iter().any(|e| matches!(e, DomainEvent::GpwsActive { .. })));
    let s_cruise2 = airborne_approach_snap(650, FlightPhase::Cruise, 790.0, -40.0, -20.0, 0.0, 110.0, dive_flags | FlightFlags::GPWS);
    live_sys.update(&s_cruise2, 250, RoleMode::Pilot, SessionMode::Solo, &mut live_ev);
    assert!(live_ev.iter().any(|e| matches!(e, DomainEvent::GpwsActive { .. })));

    // 显式 replay 模式下巡航大下降率 bGpws=1 首帧即可触发
    let mut replay_sys = SystemsTracker::new();
    let mut replay_ev = Vec::new();
    replay_sys.update_with_replay(&s_cruise, true, RoleMode::Pilot, SessionMode::Solo, &mut replay_ev);
    assert!(replay_ev.iter().any(|e| matches!(e, DomainEvent::GpwsActive { .. })));
}

#[test]
fn seat_left_standby_emits_on_cockpit_exit_only() {
    let mut eng = CopilotEngine::new();
    let mut cfg = UserConfig::default();
    cfg.audio.tier = GuidanceTier::Detailed;
    let flags = FlightFlags::AIRBORNE | FlightFlags::POWER | FlightFlags::ENG0 | FlightFlags::ENG1;

    // Enter Pilot seat
    let s1 = make_snap(0, FlightPhase::Cruise, flags);
    let _ = eng.process_event(SourceEvent::Snapshot(s1), &cfg);

    // Exit Pilot -> Standby emits SeatLeftStandby despite allow_in_standby=false
    let mut s2 = make_snap(1_000, FlightPhase::Cruise, flags);
    s2.local_seat = SeatRef::None;
    let out = eng.process_event(SourceEvent::Snapshot(s2), &cfg);
    assert!(out.voices.iter().any(|v| v.clip_id == ClipId::SeatLeftStandby));

    // Normal Standby remains blocked from non-standby clips (ApproachPrepare)
    let mut s3 = make_snap(2_000, FlightPhase::Approach, flags);
    s3.local_seat = SeatRef::None;
    let out3 = eng.process_event(SourceEvent::Snapshot(s3), &cfg);
    assert!(!out3.voices.iter().any(|v| v.clip_id == ClipId::ApproachPrepare));
}

#[test]
fn emergency_lamps_cleared_on_landed_and_crash() {
    let mut eng = CopilotEngine::new();
    let cfg = UserConfig::default();
    let _ = eng.process_event(
        SourceEvent::AttachStatus(AttachStatus::Replay {
            file_name: "test".into(),
            format_version: ReplayFormatVersion::V1Full,
            speed_multiplier: 1.0,
        }),
        &cfg,
    );

    let active_bad = FlightFlags::AIRBORNE | FlightFlags::STALL | FlightFlags::GPWS;
    let mut s = make_snap(0, FlightPhase::Approach, active_bad);
    s.window_broken = 1;
    s.flight.as_mut().unwrap().ice_l = 0.5;
    s.hazards.push(HazardInfo {
        entity_id: 1,
        kind: HazardKind::Fire,
        slot: 0,
        level: 0.6,
        progress: 0.0,
    });
    let _ = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);
    s.captured_at_ms = 600;
    let _ = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);
    assert!(eng.view_model().active_alerts.len() >= 6);

    // Transition to Landed clears every lamp immediately
    let mut landed = make_snap(1_000, FlightPhase::Landed, FlightFlags::LANDED | FlightFlags::POWER | FlightFlags::ENG0 | FlightFlags::ENG1);
    landed.window_broken = 1;
    let _ = eng.process_event(SourceEvent::Snapshot(landed), &cfg);
    assert!(eng.view_model().active_alerts.is_empty());

    // Re-trigger in Cruise then crash -> all lamps cleared immediately
    let mut s_crash = make_snap(2_000, FlightPhase::Cruise, active_bad);
    s_crash.window_broken = 2;
    s_crash.flight.as_mut().unwrap().ice_r = 0.4;
    s_crash.hazards.push(HazardInfo {
        entity_id: 2,
        kind: HazardKind::Fire,
        slot: 1,
        level: 0.7,
        progress: 0.0,
    });
    let _ = eng.process_event(SourceEvent::Snapshot(s_crash.clone()), &cfg);
    s_crash.captured_at_ms = 2_600;
    let _ = eng.process_event(SourceEvent::Snapshot(s_crash.clone()), &cfg);
    assert!(!eng.view_model().active_alerts.is_empty());

    s_crash.captured_at_ms = 3_000;
    s_crash.flight.as_mut().unwrap().flags |= FlightFlags::CRASHED;
    let _ = eng.process_event(SourceEvent::Snapshot(s_crash), &cfg);
    assert!(eng.view_model().active_alerts.is_empty());
}

#[test]
fn icing_and_fire_dead_bands_prevent_oscillation() {
    let flags = FlightFlags::AIRBORNE | FlightFlags::POWER | FlightFlags::ENG0 | FlightFlags::ENG1;
    let mut hz = HazardTracker::new();
    let mut ev = Vec::new();

    // Activate icing
    let mut s = make_snap(0, FlightPhase::Cruise, flags);
    s.flight.as_mut().unwrap().ice_l = 0.30;
    hz.update(&s, 100, &mut ev);
    s.captured_at_ms = 600;
    hz.update(&s, 100, &mut ev);
    assert!(hz.is_icing_active());
    ev.clear();

    // Drop <= 0.05 at t=1000, bounce into dead-band 0.12 at t=2500, drop <= 0.05 at t=3000
    s.captured_at_ms = 1_000;
    s.flight.as_mut().unwrap().ice_l = 0.04;
    hz.update(&s, 100, &mut ev);
    s.captured_at_ms = 2_500;
    s.flight.as_mut().unwrap().ice_l = 0.12;
    hz.update(&s, 100, &mut ev);
    s.captured_at_ms = 3_000;
    s.flight.as_mut().unwrap().ice_l = 0.04;
    hz.update(&s, 100, &mut ev);
    s.captured_at_ms = 4_500;
    hz.update(&s, 100, &mut ev);
    assert!(!ev.iter().any(|e| matches!(e, DomainEvent::IcingCleared)));

    // Continuous 3 s <= 0.05 clears icing
    s.captured_at_ms = 6_000;
    hz.update(&s, 100, &mut ev);
    assert!(ev.iter().any(|e| matches!(e, DomainEvent::IcingCleared)));

    // Fire dead-band 0.12..0.18 keeps active fire alive
    let mut fhz = HazardTracker::new();
    let mut fev = Vec::new();
    let mut fs = make_snap(0, FlightPhase::Cruise, flags);
    fs.hazards = vec![HazardInfo { entity_id: 1, kind: HazardKind::Fire, slot: 0, level: 0.50, progress: 0.0 }];
    fhz.update_with_replay(&fs, true, &mut fev);
    assert_eq!(fhz.active_fire_count(), 1);
    fev.clear();

    for t in [1_000, 2_000, 3_000] {
        fs.captured_at_ms = t;
        fs.hazards[0].level = 0.15;
        fhz.update_with_replay(&fs, true, &mut fev);
    }
    assert_eq!(fhz.active_fire_count(), 1);
    assert!(!fev.iter().any(|e| matches!(e, DomainEvent::FireCleared { .. })));

    // Dropping <= 0.12 for > 1.5 s clears fire
    fs.captured_at_ms = 3_500;
    fs.hazards[0].level = 0.10;
    fhz.update_with_replay(&fs, true, &mut fev);
    fs.captured_at_ms = 5_100;
    fhz.update_with_replay(&fs, true, &mut fev);
    assert_eq!(fhz.active_fire_count(), 0);
    assert!(fev.iter().any(|e| matches!(e, DomainEvent::FireCleared { .. })));
}

#[test]
fn lobby_none_no_world_reset_and_seated_boarding_emits_ready() {
    let mut eng = CopilotEngine::new();
    let cfg = UserConfig::default();
    let flags = FlightFlags::GEAR | FlightFlags::POWER | FlightFlags::ENG0 | FlightFlags::ENG1 | FlightFlags::BELT;

    // Landed with high phase_start
    let mut s1 = make_snap(0, FlightPhase::Landed, flags | FlightFlags::LANDED);
    s1.phase_start = 1_234.5;
    let _ = eng.process_event(SourceEvent::Snapshot(s1), &cfg);

    // Lobby(None) -> phase_start = 0.0 must NOT trigger WorldReset or clear audio queue
    let mut s2 = make_snap(500, FlightPhase::Lobby, flags);
    s2.phase_start = 0.0;
    s2.flight = None;
    let out_lobby = eng.process_event(SourceEvent::Snapshot(s2), &cfg);
    assert_eq!(out_lobby.clear_audio_queue, None);
    assert!(!eng.last_domain_events().iter().any(|e| matches!(e, DomainEvent::WorldReset { .. })));

    // Already seated in Lobby -> Boarding with all checks green emits PreTakeoffReady after 3 s
    let mut s3 = make_snap(1_000, FlightPhase::Boarding, flags);
    s3.phase_start = 1_250.0;
    let _ = eng.process_event(SourceEvent::Snapshot(s3.clone()), &cfg);
    assert!(eng.last_domain_events().iter().any(|e| matches!(e, DomainEvent::FlightReset { .. })));

    s3.captured_at_ms = 4_100;
    let out_ready = eng.process_event(SourceEvent::Snapshot(s3), &cfg);
    assert!(out_ready.voices.iter().any(|v| v.clip_id == ClipId::PreTakeoffReady));
}

#[test]
fn flight_reset_on_seed_swap_and_second_pre_takeoff_ready() {
    let mut eng = CopilotEngine::new();
    let cfg = UserConfig::default();
    let flags = FlightFlags::GEAR | FlightFlags::POWER | FlightFlags::ENG0 | FlightFlags::ENG1 | FlightFlags::BELT;

    let mut s = make_snap(0, FlightPhase::Boarding, flags);
    s.contract = Some(ContractInfo {
        biome: 0, distance_km: 50.0, danger: 0, seed: 10, is_night: false,
        ridge_x: None, ridge_alt: None,
        weather_cells: Vec::new(), waypoints: Vec::new(),
    });
    let _ = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);
    s.captured_at_ms = 3_100;
    let out1 = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);
    assert!(out1.voices.iter().any(|v| v.clip_id == ClipId::PreTakeoffReady));

    // Reopen door and hold >= 2 s (debounce after PreTakeoffReady) -> clears latch -> close -> Ready fires a 2nd time
    s.captured_at_ms = 4_000;
    s.stations.insert(
        StationKey { kind: StationKind::MainDoor, index: 0 },
        StationState { state: 1, timer: 0.0, progress: 0.0, occupied: false },
    );
    let _ = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);
    s.captured_at_ms = 6_100;
    let _ = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);
    s.captured_at_ms = 6_500;
    s.stations.get_mut(&StationKey { kind: StationKind::MainDoor, index: 0 }).unwrap().state = 0;
    let out2 = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);
    assert!(out2.voices.iter().any(|v| v.clip_id == ClipId::PreTakeoffReady));

    // Toggle belt sign off then on -> resets latch -> PreTakeoffReady fires again
    s.captured_at_ms = 7_000;
    s.flight.as_mut().unwrap().flags -= FlightFlags::BELT;
    let _ = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);
    s.captured_at_ms = 7_300;
    s.flight.as_mut().unwrap().flags |= FlightFlags::BELT;
    let out3 = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);
    assert!(out3.voices.iter().any(|v| v.clip_id == ClipId::PreTakeoffReady));

    // Swap contract with identical dest_x but different seed -> FlightReset
    s.captured_at_ms = 6_000;
    s.contract.as_mut().unwrap().seed = 99;
    let _ = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);
    assert!(eng.last_domain_events().iter().any(|e| matches!(e, DomainEvent::FlightReset { .. })));

    // Direct Landed -> Boarding jump also triggers FlightReset
    s.captured_at_ms = 7_000;
    s.phase = FlightPhase::Landed;
    let _ = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);
    s.captured_at_ms = 8_000;
    s.phase = FlightPhase::Boarding;
    let _ = eng.process_event(SourceEvent::Snapshot(s), &cfg);
    assert!(eng.last_domain_events().iter().any(|e| matches!(e, DomainEvent::FlightReset { .. })));
}

#[test]
fn touchdown_landed_jump_crash_gameover_jump_and_unconditional_clear() {
    let flags = FlightFlags::AIRBORNE | FlightFlags::GEAR | FlightFlags::FLAPS | FlightFlags::POWER | FlightFlags::ENG0 | FlightFlags::ENG1;
    let mut coach = ApproachCoach::new();
    let mut ev = Vec::new();
    coach.update(&make_snap(0, FlightPhase::Approach, flags), 100, &mut ev);
    let landed_flags = (flags - FlightFlags::AIRBORNE) | FlightFlags::LANDED | FlightFlags::SMOOTH;
    coach.update(&make_snap(200, FlightPhase::Landed, landed_flags), 100, &mut ev);
    assert!(ev.iter().any(|e| matches!(e, DomainEvent::Touchdown { smooth: true, .. })));

    // Ditched water landing must NOT emit Touchdown
    let mut ditch_coach = ApproachCoach::new();
    let mut ditch_ev = Vec::new();
    ditch_coach.update(&make_snap(0, FlightPhase::Approach, flags), 100, &mut ditch_ev);
    let ditched_flags = (flags - FlightFlags::AIRBORNE) | FlightFlags::DITCHED;
    ditch_coach.update(&make_snap(200, FlightPhase::Approach, ditched_flags), 100, &mut ditch_ev);
    assert!(!ditch_ev.iter().any(|e| matches!(e, DomainEvent::Touchdown { .. })));

    // Direct Approach -> GameOver crash in Standby with announce_crash_in_standby=false still clears queue
    let mut eng = CopilotEngine::new();
    let mut cfg = UserConfig::default();
    cfg.audio.announce_crash_in_standby = false;
    let mut s1 = make_snap(0, FlightPhase::Approach, flags);
    s1.local_seat = SeatRef::None;
    let _ = eng.process_event(SourceEvent::Snapshot(s1), &cfg);

    let mut s2 = make_snap(200, FlightPhase::GameOver, flags | FlightFlags::CRASHED);
    s2.local_seat = SeatRef::None;
    let out = eng.process_event(SourceEvent::Snapshot(s2), &cfg);
    assert!(eng.last_domain_events().iter().any(|e| matches!(e, DomainEvent::Crashed { .. })));
    assert!(!out.voices.iter().any(|v| v.clip_id == ClipId::Crashed));
    assert_eq!(out.clear_audio_queue, Some(false));
}

#[test]
fn hull_low_critical_bypasses_warning_cooldown_and_resets_above_55() {
    let mut eng = CopilotEngine::new();
    let cfg = UserConfig::default();
    let flags = FlightFlags::AIRBORNE | FlightFlags::POWER | FlightFlags::ENG0 | FlightFlags::ENG1;

    let mut s = make_snap(0, FlightPhase::Cruise, flags);
    s.flight.as_mut().unwrap().hull = 40.0;
    let _ = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);
    s.captured_at_ms = 1_100;
    let out_warn = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);
    assert!(out_warn.voices.iter().any(|v| v.clip_id == ClipId::HullLowWarning && v.event_key == "hull_low_warning"));

    // Drop < 25% inside 45 s cooldown -> critical bypasses warning cooldown
    s.captured_at_ms = 5_000;
    s.flight.as_mut().unwrap().hull = 20.0;
    let out_crit = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);
    assert!(out_crit.voices.iter().any(|v| v.clip_id == ClipId::HullLowWarning && v.event_key == "hull_low_critical"));

    // Repair > 55% resets latches
    s.captured_at_ms = 6_000;
    s.flight.as_mut().unwrap().hull = 60.0;
    let _ = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);
    s.captured_at_ms = 50_000;
    s.flight.as_mut().unwrap().hull = 42.0;
    let _ = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);
    s.captured_at_ms = 51_100;
    let out_again = eng.process_event(SourceEvent::Snapshot(s), &cfg);
    assert!(out_again.voices.iter().any(|v| v.clip_id == ClipId::HullLowWarning));
}

#[test]
fn fuel_monitor_resets_on_refuel_and_engines_off_and_zero_endurance() {
    let mut fm = FuelMonitor::new();
    let mut ev = Vec::new();
    assert_eq!(fm.endurance_sec(0.0), Some(0));
    assert_eq!(fm.endurance_sec(f32::NAN), None);
    assert_eq!(fm.endurance_sec(f32::INFINITY), None);

    let flags = FlightFlags::AIRBORNE | FlightFlags::POWER | FlightFlags::ENG0 | FlightFlags::ENG1;
    let mut s = make_snap(0, FlightPhase::Cruise, flags);
    s.flight.as_mut().unwrap().fuel = 0.80;
    fm.update(&s, 100, None, &mut ev);
    s.captured_at_ms = 26_000;
    s.flight.as_mut().unwrap().fuel = 0.70;
    fm.update(&s, 100, None, &mut ev);
    assert!(fm.endurance_sec(0.70).is_some());

    // Refuel clears stale burn rate
    s.captured_at_ms = 27_000;
    s.flight.as_mut().unwrap().fuel = 0.95;
    fm.update(&s, 100, None, &mut ev);
    assert_eq!(fm.endurance_sec(0.95), None);

    // Re-establish then shut both engines off
    s.captured_at_ms = 53_000;
    s.flight.as_mut().unwrap().fuel = 0.85;
    fm.update(&s, 100, None, &mut ev);
    assert!(fm.endurance_sec(0.85).is_some());
    s.captured_at_ms = 54_000;
    s.flight.as_mut().unwrap().flags = FlightFlags::AIRBORNE | FlightFlags::POWER;
    fm.update(&s, 100, None, &mut ev);
    assert_eq!(fm.endurance_sec(0.85), None);
}

#[test]
fn kitchen_fire_spike_guard_and_transient_mw_none() {
    let mut kf = KitchenFireDetector::new();
    let mut ev = Vec::new();
    let flags = FlightFlags::AIRBORNE | FlightFlags::POWER | FlightFlags::ENG0 | FlightFlags::ENG1;

    let mut s = make_snap(0, FlightPhase::Cruise, flags);
    s.stations.insert(
        StationKey { kind: StationKind::Microwave, index: 0 },
        StationState { state: 3, timer: 0.0, progress: 1.0, occupied: false },
    );
    kf.update(&s, false, &mut ev);

    // Single transient None does not cancel microwave waiting timer
    s.captured_at_ms = 3_000;
    s.stations.clear();
    kf.update(&s, false, &mut ev);

    s.captured_at_ms = 7_100;
    s.stations.insert(
        StationKey { kind: StationKind::Microwave, index: 0 },
        StationState { state: 3, timer: 0.0, progress: 1.0, occupied: false },
    );
    kf.update(&s, false, &mut ev);
    assert!(ev.iter().any(|e| matches!(e, DomainEvent::MicrowaveDoneWaiting { .. })));

    // Sudden -10 hull impact spike does not start bleed
    s.captured_at_ms = 8_000;
    s.flight.as_mut().unwrap().hull = 90.0;
    kf.update(&s, false, &mut ev);
    assert!(!kf.is_hull_dropping(8_000));

    // flight == None clears prev_hull
    s.captured_at_ms = 9_000;
    s.flight = None;
    kf.update(&s, false, &mut ev);
    s.captured_at_ms = 9_100;
    s.flight = make_snap(9_100, FlightPhase::Cruise, flags).flight;
    s.flight.as_mut().unwrap().hull = 89.0;
    kf.update(&s, false, &mut ev);
    assert!(!kf.is_hull_dropping(9_100));
}

#[test]
fn unmapped_pax_gear_flaps_repeat_and_ap_trip_lag() {
    // Unmapped seat_index (-1) still counted and emits summary in Detailed tier
    let mut eng = CopilotEngine::new();
    let mut cfg = UserConfig::default();
    cfg.audio.tier = GuidanceTier::Detailed;
    let flags = FlightFlags::GEAR | FlightFlags::POWER | FlightFlags::ENG0 | FlightFlags::ENG1 | FlightFlags::BELT;
    let mut s = make_snap(0, FlightPhase::Boarding, flags);
    s.pax_telemetry_available = true;
    s.passengers = vec![
        PassengerInfo { entity_id: 1, state: PaxState::Seated, seat_index: -1, buckled: false, satisfaction: None, need: None, asleep: None },
    ];
    let _ = eng.process_event(SourceEvent::Snapshot(s.clone()), &cfg);
    s.captured_at_ms = 2_500;
    let out = eng.process_event(SourceEvent::Snapshot(s), &cfg);
    assert!(out.voices.iter().any(|v| v.clip_id == ClipId::PreTakeoffPaxUnbuckledSummary));

    // Combined GearAndFlapsNotRetracted on 45 s repeat
    let mut cl = ChecklistTracker::new();
    let mut ev = Vec::new();
    let gf_flags = FlightFlags::AIRBORNE | FlightFlags::GEAR | FlightFlags::FLAPS | FlightFlags::POWER | FlightFlags::ENG0 | FlightFlags::ENG1;
    cl.update(&make_snap(0, FlightPhase::Cruise, gf_flags), RoleMode::Pilot, &mut ev);
    cl.update(&make_snap(10_500, FlightPhase::Cruise, gf_flags), RoleMode::Pilot, &mut ev);
    assert_eq!(ev.iter().filter(|e| matches!(e, DomainEvent::GearAndFlapsNotRetracted { .. })).count(), 1);
    ev.clear();
    cl.update(&make_snap(56_000, FlightPhase::Cruise, gf_flags), RoleMode::Pilot, &mut ev);
    assert_eq!(ev.iter().filter(|e| matches!(e, DomainEvent::GearAndFlapsNotRetracted { .. })).count(), 1);
    assert!(!ev.iter().any(|e| matches!(e, DomainEvent::GearNotRetracted { .. } | DomainEvent::FlapsNotRetracted { .. })));

    // AP trip 1-tick lag tolerance
    let mut sys = SystemsTracker::new();
    let mut sev = Vec::new();
    let ap_flags = FlightFlags::AIRBORNE | FlightFlags::AP | FlightFlags::POWER | FlightFlags::ENG0 | FlightFlags::ENG1;
    sys.update(&make_snap(0, FlightPhase::Cruise, ap_flags), 100, RoleMode::Pilot, SessionMode::Solo, &mut sev);
    sys.update(&make_snap(100, FlightPhase::Cruise, ap_flags - FlightFlags::AP), 100, RoleMode::Pilot, SessionMode::Solo, &mut sev);
    assert!(sev.is_empty());
    let mut s_lag = make_snap(200, FlightPhase::Cruise, ap_flags - FlightFlags::AP);
    s_lag.flight.as_mut().unwrap().ap_trip_at = Some(250.5);
    sys.update(&s_lag, 100, RoleMode::Pilot, SessionMode::Solo, &mut sev);
    assert!(sev.iter().any(|e| matches!(e, DomainEvent::AutopilotTripped { inferred: false })));
}
