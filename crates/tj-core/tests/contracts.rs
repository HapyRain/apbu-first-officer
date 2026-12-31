use std::borrow::Cow;
use std::collections::HashSet;
use std::str::FromStr;

use tj_core::{
    ActiveAlertLamp, AlertIconKind, AppCommand, AttachStatus, CaptionPill, ChecklistDotStatus,
    ChecklistDots, ClipId, ContractInfo, CrewInfo, EngineDiagnostics, FlightFlags,
    FlightPhase, FlightTelemetry, GameSnapshot, GuidanceCategory, GuidanceTier, HazardInfo,
    HazardKind, HudAnchor, MapViewModel, MobileAudioTarget, MobileConfig, NavAlgoSource,
    NavDisplayMode, NavViewModel, OffRouteSeverity, PassengerInfo, PaxNeed, PaxState, Priority,
    ReplayCommand, ReplayFormatVersion, ReplayViewStatus, RoleMode, SeatRef, SessionMode,
    StationKey, StationKind, StationMap, StationState, TelemetryStrip, ThreatHudIndicator,
    ThreatInfo, ThreatKind, TurnDirection, UiViewModel, UserConfig, VoicePackId, VoiceRequest,
    Waypoint, WeatherCell, WeatherKind,
};

#[test]
fn clip_id_catalog_counts_and_round_trips() {
    assert_eq!(ClipId::COUNT, 126);
    assert_eq!(ClipId::ALL.len(), ClipId::COUNT);

    let mut seen_ids = HashSet::new();
    let mut p0 = 0usize;
    let mut p1 = 0usize;
    let mut p2 = 0usize;
    let mut p3 = 0usize;
    let mut standby = 0usize;
    let mut crash_gated = Vec::new();

    for (idx, &clip) in ClipId::ALL.iter().enumerate() {
        assert_eq!(clip as usize, idx, "discriminant mismatch for {clip:?}");

        let id = clip.as_str();
        assert!(seen_ids.insert(id), "duplicate ClipId string: {id}");
        assert_eq!(clip.to_string(), id);
        assert_eq!(ClipId::from_str(id).unwrap(), clip);

        let json = serde_json::to_string(&clip).unwrap();
        assert_eq!(json, format!("\"{id}\""), "serde name mismatch for {clip:?}");
        let back: ClipId = serde_json::from_str(&json).unwrap();
        assert_eq!(back, clip);

        let policy = clip.policy();
        assert_eq!(policy.id_str, id);
        match policy.priority {
            Priority::P0Critical => p0 += 1,
            Priority::P1High => p1 += 1,
            Priority::P2Normal => p2 += 1,
            Priority::P3Low => p3 += 1,
        }
        if policy.allow_in_standby {
            standby += 1;
        }
        if policy.standby_crash_gated {
            assert!(policy.allow_in_standby);
            crash_gated.push(clip);
        }
    }

    assert_eq!(p0, 17);
    assert_eq!(p1, 22);
    assert_eq!(p2, 49);
    assert_eq!(p3, 38);
    assert_eq!(standby, 31);
    assert_eq!(crash_gated, vec![ClipId::Crashed, ClipId::DitchedWater]);
    assert!(ClipId::from_str("not_a_real_clip").is_err());
}

#[test]
fn pre_takeoff_pax_seat_mapping() {
    assert_eq!(ClipId::pre_takeoff_pax_seat(0), None);
    assert_eq!(ClipId::pre_takeoff_pax_seat(11), None);
    for seat in 1..=10u8 {
        let clip = ClipId::pre_takeoff_pax_seat(seat).unwrap();
        assert_eq!(clip.as_str(), format!("pre_takeoff_pax_seat_{seat}"));
        assert_eq!(clip.policy().category, GuidanceCategory::Checklists);
        assert_eq!(clip.policy().min_tier, GuidanceTier::Detailed);
    }
}

#[test]
fn user_config_toml_matches_contract_and_sanitizes() {
    let cfg = UserConfig::default();
    let toml_text = toml::to_string(&cfg).expect("UserConfig TOML serialize");
    let parsed_value: toml::Value = toml::from_str(&toml_text).unwrap();

    assert_eq!(parsed_value["schema_version"].as_integer(), Some(1));
    assert_eq!(parsed_value["onboarding_completed"].as_bool(), Some(false));

    assert_eq!(parsed_value["general"]["launch_on_startup"].as_bool(), Some(false));
    assert_eq!(parsed_value["general"]["open_settings_on_start"].as_bool(), Some(false));
    assert_eq!(parsed_value["general"]["language"].as_str(), Some("zh_cn"));

    assert_eq!(parsed_value["audio"]["voice_pack"].as_str(), Some("pro_nav"));
    assert_eq!(parsed_value["audio"]["tier"].as_str(), Some("standard"));
    assert!((parsed_value["audio"]["volume"].as_float().unwrap() - 0.85).abs() < 1e-6);
    assert_eq!(parsed_value["audio"]["muted"].as_bool(), Some(false));
    assert_eq!(parsed_value["audio"]["earcon_enabled"].as_bool(), Some(true));
    assert_eq!(parsed_value["audio"]["announce_crash_in_standby"].as_bool(), Some(true));

    assert_eq!(parsed_value["categories"]["checklists"].as_bool(), Some(true));
    assert_eq!(parsed_value["categories"]["navigation"].as_bool(), Some(true));
    assert_eq!(parsed_value["categories"]["economy_control"].as_bool(), Some(true));
    assert_eq!(parsed_value["categories"]["hazards"].as_bool(), Some(true));
    assert_eq!(parsed_value["categories"]["landing_flavor"].as_bool(), Some(true));

    assert_eq!(parsed_value["hud"]["visible"].as_bool(), Some(true));
    assert_eq!(parsed_value["hud"]["auto_show_cockpit_only"].as_bool(), Some(true));
    assert!((parsed_value["hud"]["opacity"].as_float().unwrap() - 0.86).abs() < 1e-6);
    assert!((parsed_value["hud"]["scale"].as_float().unwrap() - 1.0).abs() < 1e-6);
    assert_eq!(parsed_value["hud"]["anchor"].as_str(), Some("top_center"));
    assert_eq!(parsed_value["hud"]["pos_x"].as_integer(), Some(0));
    assert_eq!(parsed_value["hud"]["pos_y"].as_integer(), Some(0));
    assert_eq!(parsed_value["hud"]["standby_p0_hold_secs"].as_integer(), Some(5));

    assert_eq!(parsed_value["hotkeys"]["toggle_mute"].as_str(), Some("Ctrl+Alt+Shift+M"));
    assert_eq!(parsed_value["hotkeys"]["toggle_hud"].as_str(), Some("Ctrl+Alt+H"));
    assert_eq!(parsed_value["hotkeys"]["toggle_drag_lock"].as_str(), Some("Ctrl+Alt+L"));
    assert_eq!(parsed_value["hotkeys"]["cycle_voice_pack"].as_str(), Some("Ctrl+Alt+V"));
    assert_eq!(parsed_value["hotkeys"]["cycle_guidance_tier"].as_str(), Some("Ctrl+Alt+G"));

    assert_eq!(parsed_value["mobile"]["theme_id"].as_str(), Some("aero_twin"));
    assert_eq!(parsed_value["mobile"]["aircraft_icon"].as_str(), Some("classic_jet"));
    assert_eq!(parsed_value["mobile"]["lite_hud_enabled"].as_bool(), Some(false));

    let roundtrip: UserConfig = toml::from_str(&toml_text).unwrap();
    assert_eq!(roundtrip, cfg);

    // Partial TOML loads defaults cleanly.
    let partial: UserConfig = toml::from_str("[audio]\nvoice_pack = \"meme_copilot\"\n").unwrap();
    assert_eq!(partial.audio.voice_pack, VoicePackId::MemeCopilot);
    assert_eq!(partial.general.language, tj_core::UiLanguage::ZhCn);
    assert_eq!(partial.hud.anchor, HudAnchor::TopCenter);
    assert_eq!(partial.schema_version, 1);
    assert_eq!(partial.mobile, MobileConfig::default());

    // Language enforces valid voice packs (English -> single ProNavEn pack only).
    let mut en_cfg = UserConfig::default();
    en_cfg.general.language = tj_core::UiLanguage::EnUs;
    en_cfg.audio.voice_pack = VoicePackId::MemeCopilot;
    assert_eq!(en_cfg.sanitized().audio.voice_pack, VoicePackId::ProNavEn);
    let mut zh_cfg = UserConfig::default();
    zh_cfg.audio.voice_pack = VoicePackId::ProNavEn;
    assert_eq!(zh_cfg.sanitized().audio.voice_pack, VoicePackId::ProNav);

    // Sanitized clamping.
    let mut dirty = UserConfig {
        schema_version: 0,
        ..UserConfig::default()
    };
    dirty.audio.volume = f32::NAN;
    dirty.hud.opacity = 0.1;
    dirty.hud.scale = 9.0;
    dirty.hud.standby_p0_hold_secs = 250;
    let clean = dirty.sanitized();
    assert_eq!(clean.schema_version, 1);
    assert!((clean.audio.volume - 0.85).abs() < 1e-6);
    assert!((clean.hud.opacity - 0.35).abs() < 1e-6);
    assert!((clean.hud.scale - 1.40).abs() < 1e-6);
    assert_eq!(clean.hud.standby_p0_hold_secs, 60);
}

#[test]
fn game_snapshot_and_enums_round_trip() {
    let mut stations = StationMap::new();
    stations.insert(
        StationKey {
            kind: StationKind::MainDoor,
            index: 0,
        },
        StationState {
            state: 1,
            timer: 0.5,
            progress: 0.0,
            occupied: false,
        },
    );
    stations.insert(
        StationKey {
            kind: StationKind::Microwave,
            index: 0,
        },
        StationState {
            state: 3,
            timer: 7.2,
            progress: 1.0,
            occupied: true,
        },
    );

    let flags = FlightFlags::from_raw_bytes(0b0111_1011, 0b0001_0000);
    assert!(flags.contains(FlightFlags::AIRBORNE | FlightFlags::GEAR | FlightFlags::AP));
    assert!(flags.contains(FlightFlags::DOOR_OPEN));
    assert!(!flags.contains(FlightFlags::FLAPS));

    let snap = GameSnapshot {
        seq: 42,
        world_epoch: 2,
        captured_at_ms: 12_345,
        phase: FlightPhase::Cruise,
        phase_start: 200.0,
        money: Some(500),
        quota: Some(1000),
        quota_earned: Some(300),
        flights_left: Some(3),
        seats_taken: Some(6),
        gate_open: Some(false),
        contract: Some(ContractInfo {
            biome: 1,
            distance_km: 67.2,
            danger: 2,
            seed: 99,
            is_night: true,
            ridge_x: Some(30_000.0),
            ridge_alt: Some(900.0),
            weather_cells: vec![WeatherCell {
                x: 20_000.0,
                y: -500.0,
                radius: 4_000.0,
                kind: WeatherKind::Storm,
                power: 0.8,
            }],
            waypoints: vec![Waypoint {
                x: 10_000.0,
                y: 250.0,
                alt: Some(900.0),
            }],
        }),
        flight: Some(FlightTelemetry {
            x: Some(15_000.0),
            y: Some(120.0),
            alt: 850.0,
            heading: 12.5,
            ap_heading: Some(10.0),
            ap_altitude: Some(900.0),
            pitch: 1.2,
            roll: -3.4,
            speed: 118.0,
            vs: 0.5,
            throttle: 0.72,
            fuel: 0.68,
            hull: 92.5,
            turb: Some(0.1),
            g_load: Some(1.01),
            g_feel: Some(0.05),
            ice_l: 0.0,
            ice_r: 0.25,
            yoke_x: Some(0.0),
            yoke_y: Some(0.0),
            dest_x: 67_200.0,
            weather: WeatherKind::Storm,
            weather_power: 0.7,
            off_route: 120.0,
            ap_trip_at: Some(-100.0),
            flags,
        }),
        local_seat: SeatRef::Other(19),
        crew_count: 6,
        crews: vec![CrewInfo {
            entity_id: 1,
            seat: SeatRef::PilotSeat,
            is_local: false,
        }],
        pax_telemetry_available: true,
        stations,
        hazards: vec![HazardInfo {
            entity_id: 77,
            kind: HazardKind::Fire,
            slot: 2,
            level: 0.5,
            progress: 0.1,
        }],
        threat: Some(ThreatInfo {
            kind: ThreatKind::from_u8(3).unwrap(),
            spawn_pos: [20_000.0, 0.0, 900.0],
            vel: [-8.0, 0.0, 0.0],
            born_world_s: 310.0,
            start_world_s: 311.0,
            yaw_deg: 180.0,
        }),
        window_broken: 16,
        window_patched: 0,
        birds_vec: Some([1.0, 2.0, 3.0]),
        passengers: vec![PassengerInfo {
            entity_id: 10,
            state: PaxState::Seated,
            seat_index: 2,
            buckled: false,
            satisfaction: Some(0.8),
            need: Some(PaxNeed::Coffee),
            asleep: Some(false),
        }],
        extinguishers_active: Some(true),
        active_extinguisher_charges: vec![0.65],
    };

    let json = serde_json::to_string(&snap).unwrap();
    let back: GameSnapshot = serde_json::from_str(&json).unwrap();
    assert_eq!(back, snap);

    assert_eq!(ThreatKind::from_u8(0), None);
    assert_eq!(ThreatKind::from_u8(3), Some(ThreatKind::Birds));
    assert_eq!(ThreatKind::from_u8(9), Some(ThreatKind::Unknown(9)));
    assert_eq!(StationKind::from_u8(35), Some(StationKind::FreightDesk));
    assert_eq!(StationKind::from_u8(36), None);
    assert_eq!(HazardKind::from_u8(6), Some(HazardKind::Overflow));
    assert_eq!(HazardKind::from_u8(7), None);
    assert_eq!(PaxState::from_u8(8), Some(PaxState::Gone));
    assert_eq!(PaxState::from_u8(9), None);
    assert_eq!(PaxNeed::from_u8(5), Some(PaxNeed::Pillow));
    assert_eq!(PaxNeed::from_u8(6), None);
}

#[test]
fn ui_view_model_and_app_command_round_trip() {
    let vm = UiViewModel {
        updated_at_ms: 99_999,
        attach_status: AttachStatus::Replay {
            file_name: "run5_multi2_snap.log".into(),
            format_version: ReplayFormatVersion::V2Multi,
            speed_multiplier: 3.0,
        },
        replay: Some(ReplayViewStatus {
            current_sec: 705.0,
            total_sec: 1655.2,
            speed: 3.0,
            paused: false,
            finished: false,
        }),
        role: RoleMode::Pilot,
        session: SessionMode::Multi,
        crew_count: 6,
        phase: FlightPhase::Approach,
        guidance_tier: GuidanceTier::Standard,
        active_voice_pack: VoicePackId::MemeCopilot,
        muted: false,
        nav: NavViewModel {
            rem_km: Some(7.4),
            eta_sec: Some(92),
            off_route_m: 180.0,
            turn_direction: Some(TurnDirection::Left),
            turn_severity: OffRouteSeverity::Slight,
            nav_source: Some(NavAlgoSource::CurveInvarianceFallback),
            heading_deg: Some(4.5),
            weather: Some(WeatherKind::Ice),
            threat: Some(ThreatHudIndicator {
                kind: ThreatKind::Birds,
                dist_m: 250.0,
                rel_bearing_deg: -12.0,
                delta_alt_m: 45.0,
                closing_mps: 110.0,
            }),
        },
        telemetry: Some(TelemetryStrip {
            alt_m: 320.0,
            speed_mps: 82.0,
            vs_mps: -6.5,
            fuel_pct: 48,
            hull_pct: 79,
            hull_dropping: true,
            throttle_pct: 45,
            ap_on: false,
            gear_down: true,
            flaps_down: true,
            belt_on: true,
            endurance_sec: Some(600),
            pax_seated: Some(7),
            pax_unbuckled: Some(1),
            pitch_deg: -2.5,
            roll_deg: 4.0,
            ap_heading: Some(90.0),
            ap_altitude: Some(300.0),
            ice_l: 0.1,
            ice_r: 0.25,
        }),
        checklist: ChecklistDots {
            doors: ChecklistDotStatus::Ok,
            belts: ChecklistDotStatus::Warning,
            gear: ChecklistDotStatus::Ok,
            flaps: ChecklistDotStatus::Ok,
            ap: ChecklistDotStatus::Critical,
        },
        active_alerts: vec![ActiveAlertLamp {
            key: "fire_2".into(),
            label: "火情".into(),
            severity: Priority::P0Critical,
            icon: AlertIconKind::Fire,
        }],
        caption_pill: Some(CaptionPill {
            text: "客舱起火 · 通知乘务灭火".into(),
            priority: Priority::P0Critical,
            icon: AlertIconKind::Fire,
            clip_id: ClipId::HazardFireStartMulti,
            extra_active_count: 2,
            shown_at_ms: 99_500,
            expires_at_ms: 103_500,
        }),
        map: None,
        standby_p0_wakeup: true,
        diagnostics: EngineDiagnostics {
            snapshots_processed: 5171,
            world_epoch: 2,
            flight_epoch: 2,
            garbage_hazards_filtered: 97,
            garbage_stations_filtered: 3,
            voice_requests_emitted: 58,
        },
    };

    let json = serde_json::to_string(&vm).unwrap();
    let back: UiViewModel = serde_json::from_str(&json).unwrap();
    assert_eq!(back, vm);

    let cmds = vec![
        AppCommand::ApplyConfig {
            config: UserConfig::default(),
            revision: 7,
        },
        AppCommand::ReplayControl(ReplayCommand::TogglePause),
        AppCommand::ReplayControl(ReplayCommand::SetSpeed(2.0)),
        AppCommand::ReplayControl(ReplayCommand::Restart),
        AppCommand::ResetFlightState,
        AppCommand::Shutdown,
    ];
    let cmd_json = serde_json::to_string(&cmds).unwrap();
    let cmd_back: Vec<AppCommand> = serde_json::from_str(&cmd_json).unwrap();
    assert_eq!(cmd_back, cmds);

    let req = VoiceRequest {
        clip_id: ClipId::GpwsPullUp,
        priority: Priority::P0Critical,
        ttl_ms: 2000,
        caption: "近地警告 · 立即拉起！".into(),
        category: GuidanceCategory::Hazards,
        event_key: Cow::Borrowed("gpws_pull_up"),
        created_at_ms: 12_345,
        spoken_tokens: Vec::new(),
        language: tj_core::UiLanguage::ZhCn,
    };
    let req_json = serde_json::to_string(&req).unwrap();
    let req_back: VoiceRequest = serde_json::from_str(&req_json).unwrap();
    assert_eq!(req_back, req);
}

#[test]
fn mobile_nav_clip_policies_match_frozen_contract() {
    let expected = [
        (
            ClipId::MobileNavConnected,
            "mobile_nav_connected",
            Priority::P2Normal,
            "手机导航已连接",
        ),
        (
            ClipId::MobileNavDisconnected,
            "mobile_nav_disconnected",
            Priority::P1High,
            "手机断连 · 切回电脑播报",
        ),
        (
            ClipId::AudioRoutedPhone,
            "audio_routed_phone",
            Priority::P2Normal,
            "已切换至手机播报",
        ),
        (
            ClipId::AudioRoutedPc,
            "audio_routed_pc",
            Priority::P2Normal,
            "已切换至电脑播报",
        ),
    ];
    assert_eq!(ClipId::COUNT - 4, 122);
    for (offset, (clip, id, priority, caption)) in expected.iter().enumerate() {
        let idx = ClipId::COUNT - 4 + offset;
        assert_eq!(ClipId::ALL[idx], *clip);
        assert_eq!(clip.as_str(), *id);
        let policy = clip.policy();
        assert_eq!(policy.id_str, *id);
        assert_eq!(policy.priority, *priority);
        assert_eq!(policy.min_tier, GuidanceTier::Minimal);
        assert_eq!(policy.category, GuidanceCategory::Navigation);
        assert!(policy.allow_in_standby);
        assert!(!policy.standby_crash_gated);
        assert!(!policy.latched);
        assert_eq!(policy.default_caption, *caption);
        assert_eq!(serde_json::to_string(clip).unwrap(), format!("\"{id}\""));
        assert_eq!(ClipId::from_str(id).unwrap(), *clip);
    }
}

#[test]
fn mobile_config_defaults_and_sanitize() {
    let defaults = MobileConfig::default();
    assert_eq!(defaults.theme_id, "aero_twin");
    assert_eq!(defaults.custom_accent, None);
    assert_eq!(defaults.custom_route_color, None);
    assert_eq!(defaults.aircraft_icon, "classic_jet");
    assert!(!defaults.lite_hud_enabled);
    assert_eq!(defaults.preferred_lan_ip, None);
    assert_eq!(UserConfig::default().mobile, defaults);

    let valid = MobileConfig {
        theme_id: "  obsidian_cockpit  ".into(),
        custom_accent: Some(" #FF6B35 ".into()),
        custom_route_color: Some("#0ea5e9".into()),
        aircraft_icon: "paper_plane".into(),
        lite_hud_enabled: true,
        preferred_lan_ip: Some(" 192.168.1.42 ".into()),
    }
    .sanitized();
    assert_eq!(valid.theme_id, "obsidian_cockpit");
    assert_eq!(valid.custom_accent.as_deref(), Some("#FF6B35"));
    assert_eq!(valid.custom_route_color.as_deref(), Some("#0ea5e9"));
    assert_eq!(valid.aircraft_icon, "paper_plane");
    assert!(valid.lite_hud_enabled);
    assert_eq!(valid.preferred_lan_ip.as_deref(), Some("192.168.1.42"));

    let invalid = MobileConfig {
        theme_id: "../bad theme!<script>".into(),
        custom_accent: Some("red".into()),
        custom_route_color: Some("#GGGGGG".into()),
        aircraft_icon: "ufo".into(),
        lite_hud_enabled: true,
        preferred_lan_ip: Some("999.1.1.1".into()),
    }
    .sanitized();
    assert_eq!(
        invalid,
        MobileConfig {
            theme_id: "aero_twin".into(),
            custom_accent: None,
            custom_route_color: None,
            aircraft_icon: "classic_jet".into(),
            lite_hud_enabled: true,
            preferred_lan_ip: None,
        }
    );

    for icon in ["classic_jet", "paper_plane", "chibi_prop", "arrow_beacon"] {
        let cfg = MobileConfig {
            aircraft_icon: icon.into(),
            ..MobileConfig::default()
        }
        .sanitized();
        assert_eq!(cfg.aircraft_icon, icon);
    }
    let edge = MobileConfig {
        theme_id: "x".repeat(65),
        custom_accent: Some("".into()),
        custom_route_color: Some("   ".into()),
        aircraft_icon: "".into(),
        lite_hud_enabled: false,
        preferred_lan_ip: Some("".into()),
    }
    .sanitized();
    assert_eq!(edge.theme_id, "aero_twin");
    assert_eq!(edge.custom_accent, None);
    assert_eq!(edge.custom_route_color, None);
    assert_eq!(edge.aircraft_icon, "classic_jet");
    assert_eq!(edge.preferred_lan_ip, None);

    let mut cfg = UserConfig::default();
    cfg.mobile.custom_accent = Some("not-a-color".into());
    cfg.mobile.aircraft_icon = "nope".into();
    let clean = cfg.sanitized();
    assert_eq!(clean.mobile.custom_accent, None);
    assert_eq!(clean.mobile.aircraft_icon, "classic_jet");
}

#[test]
fn map_view_model_round_trip_and_optional_map_field() {
    let map = MapViewModel {
        aircraft_x: Some(15_000.0),
        aircraft_y: Some(120.0),
        dest_x: 67_200.0,
        distance_km: 67.2,
        has_contract: true,
        biome: 1,
        danger: 2,
        is_night: true,
        ridge_x: Some(30_000.0),
        ridge_alt: Some(900.0),
        waypoints: vec![Waypoint {
            x: 10_000.0,
            y: 250.0,
            alt: Some(900.0),
        }],
        weather_cells: vec![WeatherCell {
            x: 20_000.0,
            y: -500.0,
            radius: 4_000.0,
            kind: WeatherKind::Storm,
            power: 0.8,
        }],
    };
    let map_json = serde_json::to_string(&map).unwrap();
    let map_back: MapViewModel = serde_json::from_str(&map_json).unwrap();
    assert_eq!(map_back, map);

    let vm = UiViewModel {
        updated_at_ms: 1,
        attach_status: AttachStatus::Searching,
        replay: None,
        role: RoleMode::Standby,
        session: SessionMode::Solo,
        crew_count: 1,
        phase: FlightPhase::Boarding,
        guidance_tier: GuidanceTier::Standard,
        active_voice_pack: VoicePackId::ProNav,
        muted: false,
        nav: NavViewModel::default(),
        telemetry: None,
        checklist: ChecklistDots::default(),
        active_alerts: Vec::new(),
        caption_pill: None,
        map: Some(map),
        standby_p0_wakeup: false,
        diagnostics: EngineDiagnostics::default(),
    };
    let vm_json = serde_json::to_string(&vm).unwrap();
    let vm_back: UiViewModel = serde_json::from_str(&vm_json).unwrap();
    assert_eq!(vm_back, vm);

    let mut legacy = serde_json::to_value(&vm).unwrap();
    legacy.as_object_mut().unwrap().remove("map");
    let legacy_back: UiViewModel = serde_json::from_value(legacy).unwrap();
    assert_eq!(legacy_back.map, None);

    let mut legacy_map = serde_json::to_value(vm.map.as_ref().unwrap()).unwrap();
    legacy_map.as_object_mut().unwrap().remove("has_contract");
    let legacy_map_back: MapViewModel = serde_json::from_value(legacy_map).unwrap();
    assert!(!legacy_map_back.has_contract);

    assert_eq!(
        serde_json::to_string(&NavDisplayMode::Choosing).unwrap(),
        "\"choosing\""
    );
    assert_eq!(
        serde_json::to_string(&NavDisplayMode::Hud).unwrap(),
        "\"hud\""
    );
    assert_eq!(
        serde_json::to_string(&NavDisplayMode::Mobile).unwrap(),
        "\"mobile\""
    );
    assert_eq!(
        serde_json::to_string(&MobileAudioTarget::Phone).unwrap(),
        "\"phone\""
    );
    assert_eq!(
        serde_json::to_string(&MobileAudioTarget::Pc).unwrap(),
        "\"pc\""
    );
}

#[test]
fn telemetry_strip_deserializes_legacy_json_with_defaults() {
    let legacy = r#"{
        "alt_m": 500.0,
        "speed_mps": 90.0,
        "vs_mps": 0.0,
        "fuel_pct": 80,
        "hull_pct": 100,
        "hull_dropping": false,
        "throttle_pct": 65,
        "ap_on": true,
        "gear_down": false,
        "flaps_down": false,
        "belt_on": true,
        "endurance_sec": 600,
        "pax_seated": 5,
        "pax_unbuckled": 0
    }"#;
    let strip: TelemetryStrip = serde_json::from_str(legacy).unwrap();
    assert_eq!(strip.pitch_deg, 0.0);
    assert_eq!(strip.roll_deg, 0.0);
    assert_eq!(strip.ap_heading, None);
    assert_eq!(strip.ap_altitude, None);
    assert_eq!(strip.ice_l, 0.0);
    assert_eq!(strip.ice_r, 0.0);

    // Legacy user config without theme_id defaults to aero_twin.
    let legacy_cfg: UserConfig = toml::from_str("").unwrap();
    assert_eq!(legacy_cfg.mobile.theme_id, "aero_twin");
    // Explicit legacy theme_id buckle_up_aero remains allowed.
    let explicit_cfg: UserConfig =
        toml::from_str("[mobile]\ntheme_id = \"buckle_up_aero\"\n").unwrap();
    assert_eq!(explicit_cfg.sanitized().mobile.theme_id, "buckle_up_aero");
}
