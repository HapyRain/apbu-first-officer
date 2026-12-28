use tj_core::{
    find_active_segment, polyline_lookahead, propagate_threat, wrap_deg_180, ClipId, ContractInfo,
    CopilotEngine, DomainEvent, FlightFlags, FlightPhase, FlightTelemetry, GameSnapshot,
    GuidanceTier, HazardInfo, HazardKind, NavAlgoSource, NavTracker, OffRouteSeverity,
    SeatRef, SourceEvent, SpeechToken, StationMap, ThreatInfo, ThreatKind, TurnDirection,
    UserConfig, Waypoint, WeatherCell, WeatherKind,
};

fn base_snap(ms: u64, x: f32, y: f32, hdg: f32, off: f32, dest_x: f32) -> GameSnapshot {
    GameSnapshot {
        seq: ms,
        world_epoch: 1,
        captured_at_ms: ms,
        phase: FlightPhase::Cruise,
        phase_start: 100.0,
        money: None,
        quota: None,
        quota_earned: None,
        flights_left: None,
        seats_taken: None,
        gate_open: None,
        contract: None,
        flight: Some(FlightTelemetry {
            x: Some(x),
            y: Some(y),
            alt: 800.0,
            heading: hdg,
            ap_heading: None,
            ap_altitude: None,
            pitch: 0.0,
            roll: 0.0,
            speed: 100.0,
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
            dest_x,
            weather: WeatherKind::Clear,
            weather_power: 0.0,
            off_route: off,
            ap_trip_at: None,
            flags: FlightFlags::AIRBORNE | FlightFlags::POWER | FlightFlags::ENG0 | FlightFlags::ENG1,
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
        extinguishers_active: None,
        active_extinguisher_charges: Vec::new(),
    }
}

#[test]
fn angle_wrapping_matches_signed_range() {
    assert!((wrap_deg_180(0.0) - 0.0).abs() < 1e-4);
    assert!((wrap_deg_180(180.0) - 180.0).abs() < 1e-4);
    assert!((wrap_deg_180(-180.0) - 180.0).abs() < 1e-4);
    assert!((wrap_deg_180(190.0) - (-170.0)).abs() < 1e-4);
    assert!((wrap_deg_180(-190.0) - 170.0).abs() < 1e-4);
    assert!((wrap_deg_180(540.0) - 180.0).abs() < 1e-4);
}

#[test]
fn waypoint_lookahead_turns_toward_polyline() {
    let wps = vec![
        Waypoint { x: 0.0, y: 0.0, alt: None },
        Waypoint { x: 10_000.0, y: 0.0, alt: None },
        Waypoint { x: 20_000.0, y: 3_000.0, alt: None },
    ];
    let (seg, _t) = find_active_segment(&wps, 5_000.0, 500.0).unwrap();
    assert_eq!(seg, 0);

    let (lx, ly) = polyline_lookahead(&wps, 5_000.0, 500.0, 1_500.0).unwrap();
    assert!((lx - 6_500.0).abs() < 1.0);
    assert!(ly.abs() < 1.0);

    // Plane is right of route (+Y = 600), heading straight (+X = 0°) -> should turn Left
    let mut nav = NavTracker::new();
    let mut snap = base_snap(0, 5_000.0, 600.0, 0.0, 600.0, 20_000.0);
    snap.contract = Some(tj_core::ContractInfo {
        biome: 0,
        distance_km: 20.0,
        danger: 0,
        seed: 0,
        is_night: false,
        ridge_x: None,
        ridge_alt: None,
        weather_cells: Vec::new(),
        waypoints: wps,
    });
    let out = nav.update(&snap, 100);
    assert_eq!(out.nav_source, NavAlgoSource::Waypoints);
    assert_eq!(out.turn_direction, Some(TurnDirection::Left));
}

#[test]
fn straight_and_curved_fallback_directions() {
    // Straight-line right of centerline -> Left
    let mut nav = NavTracker::new();
    let out = nav.update(&base_snap(0, 5_000.0, 600.0, 0.0, 600.0, 25_000.0), 100);
    assert_eq!(out.nav_source, NavAlgoSource::StraightLineFallback);
    assert_eq!(out.turn_direction, Some(TurnDirection::Left));

    // Curved-route causal invariance: true route centerline y_r(x) = 0.2 * x, plane drifting RIGHT
    let mut curved = NavTracker::new();
    let mut last_dir = None;
    for i in 0..10u64 {
        let ms = i * 500;
        let x = 5_000.0 + i as f32 * 50.0;
        let y_r = 0.2 * x;
        let off = 200.0 + i as f32 * 40.0;
        let y = y_r + off; // plane is RIGHT of route
        let out = curved.update(&base_snap(ms, x, y, 12.0, off, 60_000.0), 500);
        last_dir = out.turn_direction;
    }
    assert_eq!(last_dir, Some(TurnDirection::Left));
}

#[test]
fn threat_propagation_uses_constant_velocity() {
    let threat = ThreatInfo {
        kind: ThreatKind::Birds,
        spawn_pos: [11_800.0, 0.0, 850.0],
        vel: [-10.0, 0.0, 0.0],
        born_world_s: 100.0,
        start_world_s: 100.0,
        yaw_deg: 180.0,
    };
    let ind0 = propagate_threat(&threat, 0.0, 10_000.0, 0.0, 800.0, 0.0, 100.0);
    assert!((ind0.dist_m - 1_800.0).abs() < 1.0);
    assert!(ind0.rel_bearing_deg.abs() < 0.1);
    assert!((ind0.delta_alt_m - 50.0).abs() < 0.1);
    assert!((ind0.closing_mps - 110.0).abs() < 0.1);

    let ind10 = propagate_threat(&threat, 10.0, 11_000.0, 0.0, 800.0, 0.0, 100.0);
    // Threat moved 100 m closer (-10 m/s * 10 s), plane moved 1000 m -> 700 m ahead
    assert!((ind10.dist_m - 700.0).abs() < 1.0);
}

#[test]
fn milestones_latch_and_seed_on_midflight_attach() {
    let mut nav = NavTracker::new();
    // Attach mid-flight at 22 km -> 60..30 km seeded, only 20 km should fire next
    let _ = nav.update(&base_snap(0, 8_000.0, 0.0, 0.0, 0.0, 30_000.0), 100);
    let out1 = nav.update(&base_snap(1_000, 10_100.0, 0.0, 0.0, 0.0, 30_000.0), 1_000);
    let kms: Vec<u16> = out1
        .events
        .iter()
        .filter_map(|e| match e {
            tj_core::DomainEvent::MilestoneReached { km, .. } => Some(*km),
            _ => None,
        })
        .collect();
    assert_eq!(kms, vec![20]);

    // Bounce backwards past 20 km and re-cross -> MUST NOT fire again
    let _ = nav.update(&base_snap(2_000, 9_500.0, 0.0, 0.0, 0.0, 30_000.0), 1_000);
    let out2 = nav.update(&base_snap(3_000, 10_200.0, 0.0, 0.0, 0.0, 30_000.0), 1_000);
    assert!(out2.events.is_empty());
}

#[test]
fn off_route_severity_escalates_and_clears() {
    let mut nav = NavTracker::new();
    let mut emitted_severities = Vec::new();
    for i in 0..8u64 {
        let out = nav.update(&base_snap(i * 500, 5_000.0 + i as f32 * 50.0, 1_000.0, 0.0, 1_000.0, 30_000.0), 500);
        for ev in out.events {
            if let tj_core::DomainEvent::OffRouteDetected { severity, .. } = ev {
                emitted_severities.push(severity);
            }
        }
    }
    assert_eq!(emitted_severities, vec![OffRouteSeverity::Severe]);

    let back = nav.update(&base_snap(4_500, 5_500.0, 50.0, 0.0, 50.0, 30_000.0), 500);
    assert!(back.events.contains(&tj_core::DomainEvent::BackOnRoute));
}

fn approach_snap(ms: u64, alt: f32, x: f32, dest_x: f32, off: f32) -> GameSnapshot {
    let mut s = base_snap(ms, x, 600.0, 0.0, off, dest_x);
    s.phase = FlightPhase::Approach;
    s.flight.as_mut().unwrap().alt = alt;
    s
}

#[test]
fn off_route_muted_on_final_approach_and_rollout() {
    // 1. 进近剩余 ≤2 km（高空也算末端）：持续偏航 600 m 也不播报
    let mut nav = NavTracker::new();
    let mut all = Vec::new();
    for i in 0..8u64 {
        let out = nav.update(&approach_snap(i * 500, 600.0, 5_000.0, 6_800.0, 600.0), 500);
        assert_eq!(out.severity, OffRouteSeverity::OnCourse);
        assert!(out.turn_direction.is_none());
        all.extend(out.events);
    }
    assert!(!all.iter().any(|e| matches!(e, DomainEvent::OffRouteDetected { .. })));

    // 2. 低空进近/拉平越过了目的点（Rem 为负、OffRoute 飙升）：不播报
    let mut nav = NavTracker::new();
    let mut all = Vec::new();
    for i in 0..8u64 {
        let out = nav.update(&approach_snap(i * 500, 15.0, 5_000.0, 4_000.0, 800.0), 500);
        all.extend(out.events);
    }
    assert!(!all.iter().any(|e| matches!(e, DomainEvent::OffRouteDetected { .. })));

    // 高度 <300 m 即使剩余距离数据缺失/偏远也不播报
    let out = nav.update(&approach_snap(5_000, 120.0, 5_000.0, 30_000.0, 600.0), 500);
    assert_eq!(out.severity, OffRouteSeverity::OnCourse);
    assert!(out.turn_direction.is_none());
    assert!(!out.events.iter().any(|e| matches!(e, DomainEvent::OffRouteDetected { .. })));

    // 3. 进近前段（高度 >300 m 且剩余 >2 km）仍正常播报偏航
    let mut nav = NavTracker::new();
    let mut emitted = Vec::new();
    for i in 0..8u64 {
        let out = nav.update(&approach_snap(i * 500, 600.0, 5_000.0, 11_000.0, 600.0), 500);
        for ev in out.events {
            if let DomainEvent::OffRouteDetected { severity, .. } = ev {
                emitted.push(severity);
            }
        }
    }
    assert_eq!(emitted, vec![OffRouteSeverity::Moderate]);

    // 4. 已播过偏航后进入末端静默区：不补播“已回归航线”
    let out = nav.update(&approach_snap(4_000, 200.0, 5_000.0, 11_000.0, 50.0), 500);
    assert_eq!(out.severity, OffRouteSeverity::OnCourse);
    assert!(out.turn_direction.is_none());
    assert!(!out.events.iter().any(|e| matches!(e, DomainEvent::BackOnRoute)));
}

#[test]
fn off_route_dead_band_clears_stale_timers_and_escalation_bypasses_cooldown() {
    // 1. Dead-band 150..=300 m clears pending debounce timers
    let mut nav = NavTracker::new();
    let _ = nav.update(&base_snap(0, 5_000.0, 500.0, 0.0, 500.0, 30_000.0), 500);
    let _ = nav.update(&base_snap(2_000, 5_100.0, 500.0, 0.0, 500.0, 30_000.0), 500);
    // Dip into dead-band (200 m) resets moderate_since_ms
    let _ = nav.update(&base_snap(2_500, 5_150.0, 200.0, 0.0, 200.0, 30_000.0), 500);
    // Back above 450 m for only 2 s must NOT fire Moderate yet
    let out_early = nav.update(&base_snap(3_000, 5_200.0, 500.0, 0.0, 500.0, 30_000.0), 500);
    let out_early2 = nav.update(&base_snap(5_000, 5_300.0, 500.0, 0.0, 500.0, 30_000.0), 500);
    assert!(out_early.events.is_empty());
    assert!(out_early2.events.is_empty());
    // Full 3 s after returning above 450 m fires Moderate
    let out_ok = nav.update(&base_snap(6_000, 5_400.0, 500.0, 0.0, 500.0, 30_000.0), 500);
    assert!(out_ok.events.iter().any(|e| matches!(
        e,
        DomainEvent::OffRouteDetected {
            severity: OffRouteSeverity::Moderate,
            ..
        }
    )));

    // 2. Severity escalation Slight -> Moderate bypasses 20 s cooldown in CopilotEngine
    let mut eng = CopilotEngine::new();
    let mut cfg = UserConfig::default();
    cfg.audio.tier = GuidanceTier::Detailed;
    let _ = eng.process_event(SourceEvent::Snapshot(base_snap(0, 5_000.0, 350.0, 0.0, 350.0, 30_000.0)), &cfg);
    let out_slight = eng.process_event(SourceEvent::Snapshot(base_snap(2_600, 5_200.0, 350.0, 0.0, 350.0, 30_000.0)), &cfg);
    assert!(out_slight.voices.iter().any(|v| v.clip_id == ClipId::NavOffRouteSlightLeft));

    let _ = eng.process_event(SourceEvent::Snapshot(base_snap(3_000, 5_250.0, 600.0, 0.0, 600.0, 30_000.0)), &cfg);
    let out_mod = eng.process_event(SourceEvent::Snapshot(base_snap(6_100, 5_500.0, 600.0, 0.0, 600.0, 30_000.0)), &cfg);
    assert!(out_mod.voices.iter().any(|v| v.clip_id == ClipId::NavOffRouteTurnLeft));
}

#[test]
fn threat_requires_xy_active_airborne_and_clamps_dt() {
    let threat = ThreatInfo {
        kind: ThreatKind::Birds,
        spawn_pos: [12_000.0, 0.0, 800.0],
        vel: [-10.0, 0.0, 0.0],
        born_world_s: 100.0,
        start_world_s: 100.0,
        yaw_deg: 180.0,
    };

    // Missing x/y returns None and no ThreatDetected
    let mut nav = NavTracker::new();
    let mut s_no_xy = base_snap(0, 10_000.0, 0.0, 0.0, 0.0, 30_000.0);
    s_no_xy.threat = Some(threat);
    s_no_xy.flight.as_mut().unwrap().x = None;
    let out_no_xy = nav.update(&s_no_xy, 100);
    assert!(out_no_xy.threat.is_none());
    assert!(!out_no_xy.events.iter().any(|e| matches!(e, DomainEvent::ThreatDetected { .. })));

    // Grounded/crashed suppresses threat lamp
    let mut s_ground = base_snap(1_000, 10_000.0, 0.0, 0.0, 0.0, 30_000.0);
    s_ground.threat = Some(threat);
    s_ground.flight.as_mut().unwrap().flags = FlightFlags::POWER | FlightFlags::ENG0 | FlightFlags::ENG1;
    let out_ground = nav.update(&s_ground, 100);
    assert!(out_ground.threat.is_none());

    // Airborne propagation clamps dt_s to 60 s max (12000 - 10*60 - 10000 = 1400 m)
    let mut s_air = base_snap(2_000, 10_000.0, 0.0, 0.0, 0.0, 30_000.0);
    s_air.threat = Some(threat);
    let _ = nav.update(&s_air, 100);
    s_air.captured_at_ms = 122_000;
    let out_clamped = nav.update(&s_air, 100);
    let dist = out_clamped.threat.unwrap().dist_m;
    assert!((dist - 1_400.0).abs() < 1.0, "expected clamped dist 1400 m, got {dist}");
}

#[test]
fn off_route_stepwise_downgrade_and_non_finite_speed_guard() {
    let mut nav = NavTracker::new();
    // Establish Severe off-route (>= 3 s above 900 m)
    let _ = nav.update(&base_snap(0, 5_000.0, 1_000.0, 0.0, 1_000.0, 30_000.0), 500);
    let out_sev = nav.update(&base_snap(3_500, 5_100.0, 1_000.0, 0.0, 1_000.0, 30_000.0), 500);
    assert_eq!(out_sev.severity, OffRouteSeverity::Severe);

    // Stepwise downgrade: 350 m -> Moderate, 200 m -> Slight, 100 m -> OnCourse + BackOnRoute
    let out_mod = nav.update(&base_snap(4_000, 5_150.0, 350.0, 0.0, 350.0, 30_000.0), 500);
    assert_eq!(out_mod.severity, OffRouteSeverity::Moderate);

    let out_slight = nav.update(&base_snap(4_500, 5_200.0, 200.0, 0.0, 200.0, 30_000.0), 500);
    assert_eq!(out_slight.severity, OffRouteSeverity::Slight);

    let out_back = nav.update(&base_snap(5_000, 5_250.0, 100.0, 0.0, 100.0, 30_000.0), 500);
    assert_eq!(out_back.severity, OffRouteSeverity::OnCourse);
    assert!(out_back.events.contains(&DomainEvent::BackOnRoute));

    // Seed finite v_ema_mps = 100 m/s -> ETA = 250 s
    let mut eta_nav = NavTracker::new();
    let out_init = eta_nav.update(&base_snap(0, 5_000.0, 0.0, 0.0, 0.0, 30_000.0), 100);
    assert_eq!(out_init.eta_sec, Some(250));

    // NaN / INFINITY telemetry must not poison v_ema_mps or ETA
    let mut s_nan = base_snap(500, 5_000.0, 0.0, 0.0, 0.0, 30_000.0);
    s_nan.flight.as_mut().unwrap().speed = f32::NAN;
    let out_nan = eta_nav.update(&s_nan, 500);
    assert_eq!(out_nan.eta_sec, Some(250));

    let mut s_inf = base_snap(1_000, 5_000.0, 0.0, 0.0, 0.0, 30_000.0);
    s_inf.flight.as_mut().unwrap().speed = f32::INFINITY;
    let out_inf = eta_nav.update(&s_inf, 500);
    assert_eq!(out_inf.eta_sec, Some(250));

    let mut s_hdg_nan = base_snap(1_500, 5_000.0, 0.0, f32::NAN, 0.0, 30_000.0);
    s_hdg_nan.flight.as_mut().unwrap().speed = 100.0;
    let out_hdg_nan = eta_nav.update(&s_hdg_nan, 500);
    assert!(out_hdg_nan.eta_sec.is_some());
}

#[test]
fn upcoming_turn_ahead_fires_once_per_vertex_with_dynamic_tokens() {
    let mut eng = CopilotEngine::new();
    let cfg = UserConfig::default();
    let wps = vec![
        Waypoint { x: 0.0, y: 0.0, alt: None },
        Waypoint { x: 10_000.0, y: 0.0, alt: None },
        Waypoint { x: 15_000.0, y: 4_000.0, alt: None }, // +38.7 deg right bend
    ];
    let mut snap = base_snap(1_000, 8_000.0, 0.0, 0.0, 0.0, 20_000.0);
    snap.contract = Some(ContractInfo {
        biome: 0,
        distance_km: 20.0,
        danger: 0,
        seed: 1,
        is_night: false,
        ridge_x: None,
        ridge_alt: None,
        weather_cells: Vec::new(),
        waypoints: wps,
    });

    let out1 = eng.process_event(SourceEvent::Snapshot(snap.clone()), &cfg);
    let voice = out1
        .voices
        .iter()
        .find(|v| v.clip_id == ClipId::NavUpcomingTurnRight)
        .expect("expected NavUpcomingTurnRight at 2 km before bend");
    assert_eq!(
        voice.spoken_tokens,
        vec![SpeechToken::new("turn_r_20")]
    );
    assert!(voice.caption.contains("右转"));

    // Next tick still in range (1.8 km) must NOT repeat for the same vertex
    snap.captured_at_ms = 2_000;
    snap.flight.as_mut().unwrap().x = Some(8_200.0);
    let out2 = eng.process_event(SourceEvent::Snapshot(snap), &cfg);
    assert!(!out2
        .voices
        .iter()
        .any(|v| v.clip_id == ClipId::NavUpcomingTurnRight));
}

#[test]
fn upcoming_ridge_climb_recommends_clearance_and_mutes_when_high_enough() {
    let mut eng = CopilotEngine::new();
    let cfg = UserConfig::default();

    // Plane at alt 1000 m >= ridge_alt 800 + 120 -> no climb needed
    let mut high = base_snap(1_000, 8_500.0, 0.0, 0.0, 0.0, 25_000.0);
    high.flight.as_mut().unwrap().alt = 1_000.0;
    high.contract = Some(ContractInfo {
        biome: 1,
        distance_km: 25.0,
        danger: 1,
        seed: 2,
        is_night: false,
        ridge_x: Some(12_000.0),
        ridge_alt: Some(800.0),
        weather_cells: Vec::new(),
        waypoints: Vec::new(),
    });
    let out_high = eng.process_event(SourceEvent::Snapshot(high.clone()), &cfg);
    assert!(!out_high
        .voices
        .iter()
        .any(|v| v.clip_id == ClipId::NavUpcomingRidgeClimb));

    // Drop to 620 m with ridge 3.5 km ahead -> recommends 1000 m ((800+150)/100 ceil * 100), current rounded to 600 m
    let mut low = high;
    low.captured_at_ms = 2_000;
    low.flight.as_mut().unwrap().alt = 620.0;
    let out_low = eng.process_event(SourceEvent::Snapshot(low), &cfg);
    let voice = out_low
        .voices
        .iter()
        .find(|v| v.clip_id == ClipId::NavUpcomingRidgeClimb)
        .expect("expected NavUpcomingRidgeClimb when below ridge clearance");
    assert!(voice.caption.contains("1000m"));
    assert!(voice.caption.contains("600m"));
    assert_eq!(
        voice.spoken_tokens,
        vec![
            SpeechToken::new("ridge_to_1000"),
            SpeechToken::new("ridge_cur_600"),
        ]
    );
}

#[test]
fn upcoming_weather_cell_ahead_warns_only_along_heading() {
    let mut eng = CopilotEngine::new();
    let cfg = UserConfig::default();

    let mut snap = base_snap(1_000, 8_000.0, 0.0, 0.0, 0.0, 30_000.0);
    snap.contract = Some(ContractInfo {
        biome: 0,
        distance_km: 30.0,
        danger: 1,
        seed: 3,
        is_night: false,
        ridge_x: None,
        ridge_alt: None,
        weather_cells: vec![
            // Far off to the side -> ignored
            WeatherCell {
                x: 12_000.0,
                y: 5_000.0,
                radius: 1_000.0,
                kind: WeatherKind::Ice,
                power: 0.8,
            },
            // Straight ahead: center at 12 km, radius 1.5 km -> edge 2.5 km ahead
            WeatherCell {
                x: 12_000.0,
                y: 100.0,
                radius: 1_500.0,
                kind: WeatherKind::Storm,
                power: 0.7,
            },
        ],
        waypoints: Vec::new(),
    });

    let out = eng.process_event(SourceEvent::Snapshot(snap), &cfg);
    let voice = out
        .voices
        .iter()
        .find(|v| v.clip_id == ClipId::NavUpcomingWeatherStorm)
        .expect("expected NavUpcomingWeatherStorm for cell along heading");
    assert!(voice.caption.contains("雷暴区"));
    assert_eq!(voice.spoken_tokens, vec![SpeechToken::new("wx_storm_25")]);
    assert!(!out
        .voices
        .iter()
        .any(|v| v.clip_id == ClipId::NavUpcomingWeatherIce));
}

#[test]
fn cruise_speed_coaching_periodic_too_fast_too_slow_and_emergency_suppression() {
    let cfg = UserConfig::default();

    // 1. Periodic normal after 35 s in clean cruise
    let mut eng = CopilotEngine::new();
    let mut s0 = base_snap(1_000, 5_000.0, 0.0, 0.0, 0.0, 40_000.0);
    s0.flight.as_mut().unwrap().speed = 112.0;
    let out0 = eng.process_event(SourceEvent::Snapshot(s0.clone()), &cfg);
    assert!(!out0
        .voices
        .iter()
        .any(|v| v.clip_id == ClipId::CruiseSpeedPeriodic));

    // Active emergency (confirmed after 200 ms fire debounce) suppresses periodic chatter
    let mut s_emerg = s0.clone();
    s_emerg.captured_at_ms = 34_000;
    s_emerg.hazards.push(HazardInfo {
        entity_id: 1,
        kind: HazardKind::Fire,
        slot: 0,
        level: 0.5,
        progress: 0.0,
    });
    let _ = eng.process_event(SourceEvent::Snapshot(s_emerg.clone()), &cfg);
    s_emerg.captured_at_ms = 40_000;
    let out_emerg = eng.process_event(SourceEvent::Snapshot(s_emerg), &cfg);
    assert!(!out_emerg
        .voices
        .iter()
        .any(|v| v.clip_id == ClipId::CruiseSpeedPeriodic));

    // Clear emergency (absent >= 1.5 s) and advance 75 s -> periodic fires with live speed tokens
    let mut s_clear = s0.clone();
    s_clear.captured_at_ms = 45_000;
    let _ = eng.process_event(SourceEvent::Snapshot(s_clear), &cfg);
    let mut s_ok = s0;
    s_ok.captured_at_ms = 120_000;
    let out_ok = eng.process_event(SourceEvent::Snapshot(s_ok), &cfg);
    let periodic = out_ok
        .voices
        .iter()
        .find(|v| v.clip_id == ClipId::CruiseSpeedPeriodic)
        .expect("expected CruiseSpeedPeriodic once emergency cleared");
    assert!(periodic.caption.contains("400 km/h"), "got {}", periodic.caption);
    assert_eq!(periodic.spoken_tokens, vec![SpeechToken::new("spd_ok_400")]);

    // 2. Too fast (> 138.9 m/s / > 500 km/h for >= 8 s) -> CruiseSpeedTooFast
    let mut eng_fast = CopilotEngine::new();
    let mut sf = base_snap(1_000, 5_000.0, 0.0, 0.0, 0.0, 40_000.0);
    sf.flight.as_mut().unwrap().speed = 148.0; // 532.8 -> 530 km/h
    let _ = eng_fast.process_event(SourceEvent::Snapshot(sf.clone()), &cfg);
    sf.captured_at_ms = 9_500;
    let out_fast = eng_fast.process_event(SourceEvent::Snapshot(sf), &cfg);
    let fast_v = out_fast
        .voices
        .iter()
        .find(|v| v.clip_id == ClipId::CruiseSpeedTooFast)
        .expect("expected CruiseSpeedTooFast");
    assert!(fast_v.caption.contains("530 km/h"), "got {}", fast_v.caption);
    assert_eq!(fast_v.spoken_tokens, vec![SpeechToken::new("spd_fast_530")]);

    // 3. Too slow (< 66.7 m/s / < 240 km/h for >= 6 s) -> CruiseSpeedTooSlow
    let mut eng_slow = CopilotEngine::new();
    let mut ss = base_snap(1_000, 5_000.0, 0.0, 0.0, 0.0, 40_000.0);
    ss.flight.as_mut().unwrap().speed = 58.0; // 208.8 -> 210 km/h
    let _ = eng_slow.process_event(SourceEvent::Snapshot(ss.clone()), &cfg);
    ss.captured_at_ms = 7_500;
    let out_slow = eng_slow.process_event(SourceEvent::Snapshot(ss), &cfg);
    let slow_v = out_slow
        .voices
        .iter()
        .find(|v| v.clip_id == ClipId::CruiseSpeedTooSlow)
        .expect("expected CruiseSpeedTooSlow");
    assert!(slow_v.caption.contains("210 km/h"), "got {}", slow_v.caption);
    assert_eq!(slow_v.spoken_tokens, vec![SpeechToken::new("spd_slow_210")]);
}

#[test]
fn pre_approach_planning_slow_descend_night_and_high_danger() {
    let mut eng = CopilotEngine::new();
    let cfg = UserConfig::default();

    let mut snap = base_snap(1_000, 13_500.0, 0.0, 0.0, 0.0, 20_000.0); // rem = 6.5 km
    snap.flight.as_mut().unwrap().speed = 118.0;
    snap.flight.as_mut().unwrap().alt = 1_300.0;
    snap.contract = Some(ContractInfo {
        biome: 2,
        distance_km: 20.0,
        danger: 3,
        seed: 7,
        is_night: true,
        ridge_x: None,
        ridge_alt: None,
        weather_cells: Vec::new(),
        waypoints: Vec::new(),
    });

    let out = eng.process_event(SourceEvent::Snapshot(snap.clone()), &cfg);
    let clips: Vec<ClipId> = out.voices.iter().map(|v| v.clip_id).collect();
    assert!(clips.contains(&ClipId::ApproachPreSlowDown));
    assert!(clips.contains(&ClipId::ApproachPreDescend));
    assert!(clips.contains(&ClipId::ApproachBriefNight));
    assert!(clips.contains(&ClipId::ApproachBriefHighDanger));

    let slow = out
        .voices
        .iter()
        .find(|v| v.clip_id == ClipId::ApproachPreSlowDown)
        .unwrap();
    assert_eq!(slow.spoken_tokens, vec![SpeechToken::new("app_spd_420")]);
    assert!(slow.caption.contains("420 km/h"), "got {}", slow.caption);
    let desc = out
        .voices
        .iter()
        .find(|v| v.clip_id == ClipId::ApproachPreDescend)
        .unwrap();
    assert_eq!(desc.spoken_tokens, vec![SpeechToken::new("app_alt_1300")]);

    // Latched once per flight: next tick does not re-emit
    snap.captured_at_ms = 2_000;
    snap.flight.as_mut().unwrap().x = Some(13_700.0);
    let out2 = eng.process_event(SourceEvent::Snapshot(snap), &cfg);
    assert!(!out2.voices.iter().any(|v| matches!(
        v.clip_id,
        ClipId::ApproachPreSlowDown
            | ClipId::ApproachPreDescend
            | ClipId::ApproachBriefNight
            | ClipId::ApproachBriefHighDanger
    )));
}

#[test]
fn takeoff_map_briefing_names_airport_and_dominant_difficulty() {
    let cfg = UserConfig::default();

    // 1. Yeehaw Intl (biome 4), clear sky, danger 1
    let mut eng = CopilotEngine::new();
    let mut b = base_snap(1_000, 0.0, 0.0, 0.0, 0.0, 25_000.0);
    b.phase = FlightPhase::Boarding;
    b.flight.as_mut().unwrap().flags = FlightFlags::POWER | FlightFlags::ENG0 | FlightFlags::ENG1;
    b.contract = Some(ContractInfo {
        biome: 4,
        distance_km: 25.0,
        danger: 1,
        seed: 10,
        is_night: false,
        ridge_x: None,
        ridge_alt: None,
        weather_cells: Vec::new(),
        waypoints: Vec::new(),
    });
    let _ = eng.process_event(SourceEvent::Snapshot(b.clone()), &cfg);

    let mut t = b;
    t.captured_at_ms = 2_000;
    t.phase = FlightPhase::Takeoff;
    let out = eng.process_event(SourceEvent::Snapshot(t.clone()), &cfg);
    let brief = out
        .voices
        .iter()
        .find(|v| v.clip_id == ClipId::TakeoffMapBriefing)
        .expect("expected TakeoffMapBriefing on entering Takeoff");
    assert!(brief.caption.contains("嘿哈国际机场"), "got {}", brief.caption);
    assert!(brief.caption.contains("晴空"), "got {}", brief.caption);
    assert_eq!(
        brief.spoken_tokens,
        vec![SpeechToken::new("apt_4"), SpeechToken::new("brief_clear")]
    );

    // Latched once per flight
    t.captured_at_ms = 3_000;
    let out2 = eng.process_event(SourceEvent::Snapshot(t), &cfg);
    assert!(!out2
        .voices
        .iter()
        .any(|v| v.clip_id == ClipId::TakeoffMapBriefing));

    // 2. Storm beats AirPockets and Ice in dominant difficulty selection
    let mut eng2 = CopilotEngine::new();
    let mut b2 = base_snap(1_000, 0.0, 0.0, 0.0, 0.0, 30_000.0);
    b2.phase = FlightPhase::Boarding;
    b2.flight.as_mut().unwrap().flags = FlightFlags::POWER | FlightFlags::ENG0 | FlightFlags::ENG1;
    b2.contract = Some(ContractInfo {
        biome: 1,
        distance_km: 30.0,
        danger: 2,
        seed: 11,
        is_night: true,
        ridge_x: None,
        ridge_alt: None,
        weather_cells: vec![
            WeatherCell {
                x: 8_000.0,
                y: 0.0,
                radius: 2_000.0,
                kind: WeatherKind::AirPockets,
                power: 0.6,
            },
            WeatherCell {
                x: 15_000.0,
                y: 0.0,
                radius: 2_000.0,
                kind: WeatherKind::Storm,
                power: 0.5,
            },
        ],
        waypoints: Vec::new(),
    });
    let _ = eng2.process_event(SourceEvent::Snapshot(b2.clone()), &cfg);
    b2.captured_at_ms = 2_000;
    b2.phase = FlightPhase::Takeoff;
    let out3 = eng2.process_event(SourceEvent::Snapshot(b2), &cfg);
    let brief2 = out3
        .voices
        .iter()
        .find(|v| v.clip_id == ClipId::TakeoffMapBriefing)
        .expect("expected TakeoffMapBriefing for Dusty Gulch");
    assert!(brief2.caption.contains("尘土峡谷"), "got {}", brief2.caption);
    assert_eq!(
        brief2.spoken_tokens,
        vec![SpeechToken::new("apt_1"), SpeechToken::new("brief_storm")]
    );
}
