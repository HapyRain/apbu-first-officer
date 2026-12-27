use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use tj_core::{
    ClipId, CopilotEngine, DomainEvent, ReplayController, ReplayFormatVersion, ReplayRoleOverride,
    ReplaySpeed, SnapLogReplaySource, SnapshotSource, UserConfig,
};

fn log_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("logs")
        .join(name)
}

struct RunSummary {
    format: ReplayFormatVersion,
    frames: usize,
    parse_errors: u64,
    garbage_hazards: u64,
    garbage_stations: u64,
    domain_events: Vec<(u64, DomainEvent)>,
    voices: Vec<(u64, ClipId)>,
}

fn run_log(name: &str, role: ReplayRoleOverride) -> RunSummary {
    let controller = Arc::new(ReplayController::new(1.0));
    let stop = Arc::new(AtomicBool::new(false));
    let mut src = SnapLogReplaySource::new(
        log_path(name),
        0.0,
        ReplaySpeed::Instant,
        role,
        Arc::clone(&controller),
        stop,
    )
    .expect("open replay log");

    let format = src.format_version();
    let frames = src.frame_count();
    let parse_errors = src.parse_errors();
    let garbage_hazards = src.garbage_hazards_filtered();
    let garbage_stations = src.garbage_stations_filtered();

    let mut eng = CopilotEngine::new();
    eng.set_garbage_counts(garbage_hazards, garbage_stations);
    let cfg = UserConfig::default();

    let mut domain_events = Vec::new();
    let mut voices = Vec::new();
    while let Some(ev) = src.next_event() {
        let ts = match &ev {
            tj_core::SourceEvent::Snapshot(s) => s.captured_at_ms,
            _ => 0,
        };
        let out = eng.process_event(ev, &cfg);
        for d in eng.last_domain_events() {
            domain_events.push((ts, d.clone()));
        }
        for v in out.voices {
            voices.push((ts, v.clip_id));
        }
    }

    RunSummary {
        format,
        frames,
        parse_errors,
        garbage_hazards,
        garbage_stations,
        domain_events,
        voices,
    }
}

#[test]
fn golden_run3_single_player_complete_flight() {
    let r = run_log("run3_snap.log", ReplayRoleOverride::Auto);
    assert_eq!(r.format, ReplayFormatVersion::V1Full);
    assert_eq!(r.frames, 980);
    assert_eq!(r.parse_errors, 0);
    assert!(r.garbage_stations >= 3, "got {}", r.garbage_stations);
    assert_eq!(r.garbage_hazards, 0);

    let has_clip = |c: ClipId| r.voices.iter().any(|(_, id)| *id == c);
    assert!(has_clip(ClipId::PostTakeoffGearUp));
    assert!(has_clip(ClipId::KitchenFireSolo));
    assert!(has_clip(ClipId::KitchenFireCleared));
    assert!(has_clip(ClipId::GpwsPullUp));
    assert!(has_clip(ClipId::ApproachPrepare));
    assert!(has_clip(ClipId::LandingTouchdownSmooth));
    assert!(has_clip(ClipId::LandingCompleteArrived));

    assert!(!has_clip(ClipId::HazardFireStartSolo));
    assert!(!has_clip(ClipId::CabinBreachSolo));
    assert!(!has_clip(ClipId::Crashed));
    assert!(!has_clip(ClipId::LandingTouchdownHard));
    assert!(!has_clip(ClipId::HullLowWarning));

    assert!(
        (16..=26).contains(&r.voices.len()),
        "unexpected run3 voice count: {}",
        r.voices.len()
    );
}

#[test]
fn golden_run5_multiplayer_all_hazards() {
    let r = run_log("run5_multi2_snap.log", ReplayRoleOverride::Auto);
    assert_eq!(r.format, ReplayFormatVersion::V2Multi);
    assert_eq!(r.frames, 5_171);
    assert_eq!(r.parse_errors, 0);
    assert!(r.garbage_hazards >= 95, "got {}", r.garbage_hazards);
    assert!(r.garbage_stations >= 3, "got {}", r.garbage_stations);

    let kitchen_fires = r
        .domain_events
        .iter()
        .filter(|(_, e)| matches!(e, DomainEvent::KitchenFireDetected { .. }))
        .count();
    assert_eq!(kitchen_fires, 0, "must have zero false kitchen fires in run5");

    let fire_starts = r
        .domain_events
        .iter()
        .filter(|(_, e)| matches!(e, DomainEvent::FireStarted { .. }))
        .count();
    assert_eq!(fire_starts, 6, "expected 6 real fires, got {fire_starts}");

    let stalls = r
        .domain_events
        .iter()
        .filter(|(_, e)| matches!(e, DomainEvent::StallActive { .. }))
        .count();
    assert_eq!(stalls, 3, "expected 3 stall pulses, got {stalls}");

    let crashes = r
        .domain_events
        .iter()
        .filter(|(_, e)| matches!(e, DomainEvent::Crashed { .. }))
        .count();
    assert_eq!(crashes, 1, "expected 1 crash, got {crashes}");

    let breaches = r
        .domain_events
        .iter()
        .filter(|(_, e)| matches!(e, DomainEvent::BreachDetected { .. }))
        .count();
    assert!(breaches >= 1, "expected breach in flight B");

    let has_clip = |c: ClipId| r.voices.iter().any(|(_, id)| *id == c);
    assert!(has_clip(ClipId::HazardFireStartMulti));
    assert!(has_clip(ClipId::EngineFailRightMulti));
    assert!(has_clip(ClipId::PowerTripMulti));
    assert!(has_clip(ClipId::CabinBreachMulti));
    assert!(has_clip(ClipId::Crashed));
    assert!(has_clip(ClipId::LandingTouchdownSmooth));
    assert!(has_clip(ClipId::LandingCompleteArrived));
    assert!(!has_clip(ClipId::HazardFireStartSolo));
    assert!(!has_clip(ClipId::CabinBreachSolo));
    assert!(!has_clip(ClipId::EngineFailRightSolo));
    assert!(!has_clip(ClipId::PowerTripSolo));
}

#[test]
fn golden_run1_and_run2_regressions() {
    let r1 = run_log("run1_snap.log", ReplayRoleOverride::Auto);
    assert_eq!(r1.format, ReplayFormatVersion::V1Legacy);
    assert_eq!(r1.parse_errors, 0);
    assert!(r1.voices.iter().any(|(_, c)| *c == ClipId::GpwsPullUp));
    assert!(r1.voices.iter().any(|(_, c)| *c == ClipId::Crashed));

    let r2 = run_log("run2_snap.log", ReplayRoleOverride::Auto);
    assert_eq!(r2.format, ReplayFormatVersion::V1Full);
    assert_eq!(r2.parse_errors, 0);
    assert!(!r2.voices.iter().any(|(_, c)| *c == ClipId::PostTakeoffGearUp));
    assert!(r2.voices.iter().any(|(_, c)| *c == ClipId::LandingTouchdownHard));
}
