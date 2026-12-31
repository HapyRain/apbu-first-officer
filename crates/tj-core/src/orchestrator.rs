use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use crate::clip_id::{ClipId, ClipPolicy};
use crate::detectors::{
    checklist::{checklist_dots, unbuckled_pax, ChecklistTracker},
    ApproachCoach, FuelMonitor, HazardTracker, KitchenFireDetector, SystemsTracker,
};
use crate::model::{
    ApproachPlanKind, DomainEvent, DoorId, EngineSide, EngineStepOutput, GuidanceTier,
    OffRouteSeverity, Priority, RoleMode, SessionMode, SpeedAdvisoryKind, TurnDirection,
    UiLanguage, VoiceRequest,
};
use crate::nav::{is_final_approach_mute, severity_rank, NavTracker};
use crate::snapshot::{FlightFlags, FlightPhase, GameSnapshot, HazardKind, WeatherKind};
use crate::source::{AttachStatus, ReplayViewStatus, SourceEvent};
use crate::speech_tokens::{
    airport_name_en, airport_name_zh, round_100_m, round_half_km, takeoff_difficulty_code,
    takeoff_difficulty_label_en, tokens_cruise_speed_periodic, tokens_cruise_speed_too_fast,
    tokens_cruise_speed_too_slow, tokens_pre_approach_descend, tokens_pre_approach_slow_down,
    tokens_takeoff_briefing, tokens_upcoming_ridge, tokens_upcoming_turn, tokens_upcoming_weather,
    SpeechToken,
};
use crate::ui_contract::{
    ActiveAlertLamp, AlertIconKind, CaptionPill, ChecklistDots, EngineDiagnostics, MapViewModel,
    NavViewModel, TelemetryStrip, UiViewModel, UserConfig,
};

/// Top-level APBU First Officer guidance engine combining all detectors, policy gating,
/// cooldowns/latches, epoch resets, and [`UiViewModel`] projection.
#[derive(Debug)]
pub struct CopilotEngine {
    // Sub-trackers
    nav: NavTracker,
    checklist: ChecklistTracker,
    approach: ApproachCoach,
    hazards: HazardTracker,
    kitchen_fire: KitchenFireDetector,
    fuel: FuelMonitor,
    systems: SystemsTracker,

    // Epoch / lifecycle state
    attach_status: AttachStatus,
    is_replay: bool,
    replay: Option<ReplayViewStatus>,
    world_epoch: u64,
    flight_epoch: u64,
    prev_world_epoch: Option<u64>,
    prev_phase: Option<FlightPhase>,
    prev_phase_start: Option<f32>,
    prev_dest_x: Option<f32>,
    prev_contract_seed: Option<i32>,
    prev_captured_at_ms: Option<u64>,
    prev_role: Option<RoleMode>,
    prev_session: Option<SessionMode>,

    // Filtering state
    cooldowns: HashMap<String, u64>,
    latched_keys: HashSet<String>,
    last_emitted_off_route_severity: OffRouteSeverity,

    // UI projection state
    now_ms: u64,
    role: RoleMode,
    session: SessionMode,
    crew_count: u8,
    phase: FlightPhase,
    last_nav: NavViewModel,
    last_telemetry: Option<TelemetryStrip>,
    last_checklist: ChecklistDots,
    last_map: Option<MapViewModel>,
    active_alerts: Vec<ActiveAlertLamp>,
    caption_pill: Option<CaptionPill>,
    last_p0_ms: Option<u64>,
    last_config: UserConfig,

    // Diagnostics & observability
    snapshots_processed: u64,
    source_garbage_hazards: u64,
    source_garbage_stations: u64,
    voice_requests_emitted: u64,
    last_domain_events: Vec<DomainEvent>,
}

impl Default for CopilotEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl CopilotEngine {
    pub fn new() -> Self {
        Self {
            nav: NavTracker::new(),
            checklist: ChecklistTracker::new(),
            approach: ApproachCoach::new(),
            hazards: HazardTracker::new(),
            kitchen_fire: KitchenFireDetector::new(),
            fuel: FuelMonitor::new(),
            systems: SystemsTracker::new(),
            attach_status: AttachStatus::Searching,
            is_replay: false,
            replay: None,
            world_epoch: 0,
            flight_epoch: 0,
            prev_world_epoch: None,
            prev_phase: None,
            prev_phase_start: None,
            prev_dest_x: None,
            prev_contract_seed: None,
            prev_captured_at_ms: None,
            prev_role: None,
            prev_session: None,
            cooldowns: HashMap::new(),
            latched_keys: HashSet::new(),
            last_emitted_off_route_severity: OffRouteSeverity::OnCourse,
            now_ms: 0,
            role: RoleMode::Standby,
            session: SessionMode::Solo,
            crew_count: 1,
            phase: FlightPhase::Lobby,
            last_nav: NavViewModel::default(),
            last_telemetry: None,
            last_checklist: ChecklistDots::default(),
            last_map: None,
            active_alerts: Vec::new(),
            caption_pill: None,
            last_p0_ms: None,
            last_config: UserConfig::default(),
            snapshots_processed: 0,
            source_garbage_hazards: 0,
            source_garbage_stations: 0,
            voice_requests_emitted: 0,
            last_domain_events: Vec::new(),
        }
    }

    /// Updates optional replay playback status surfaced in [`UiViewModel::replay`].
    pub fn set_replay_status(&mut self, replay: Option<ReplayViewStatus>) {
        self.replay = replay;
    }

    /// Updates source-level garbage filter counters surfaced in [`EngineDiagnostics`].
    pub fn set_garbage_counts(&mut self, hazards: u64, stations: u64) {
        self.source_garbage_hazards = hazards;
        self.source_garbage_stations = stations;
    }

    /// Domain events produced by the most recent [`Self::process_event`] call.
    pub fn last_domain_events(&self) -> &[DomainEvent] {
        &self.last_domain_events
    }

    /// Resets per-flight latches and active detector state while keeping session/config intact.
    pub fn reset_flight(&mut self) {
        self.flight_epoch = self.flight_epoch.saturating_add(1);
        self.nav.reset_flight();
        self.checklist.reset_flight();
        self.approach.reset_flight();
        self.hazards.reset_flight();
        self.kitchen_fire.reset_flight();
        self.fuel.reset_flight();
        self.systems.reset_flight();
        self.cooldowns.clear();
        self.latched_keys.clear();
        self.last_emitted_off_route_severity = OffRouteSeverity::OnCourse;
        self.active_alerts.clear();
        self.caption_pill = None;
        self.last_p0_ms = None;
        self.last_nav = NavViewModel::default();
        self.last_telemetry = None;
        self.last_checklist = ChecklistDots::default();
        self.last_map = None;
    }

    fn reset_world(&mut self, new_world_epoch: u64) {
        self.world_epoch = new_world_epoch;
        self.flight_epoch = self.flight_epoch.saturating_add(1);
        self.nav.reset_world();
        self.checklist.reset_world();
        self.approach.reset_world();
        self.hazards.reset_world();
        self.kitchen_fire.reset_world();
        self.fuel.reset_world();
        self.systems.reset_world();
        self.cooldowns.clear();
        self.latched_keys.clear();
        self.last_emitted_off_route_severity = OffRouteSeverity::OnCourse;
        self.active_alerts.clear();
        self.caption_pill = None;
        self.last_p0_ms = None;
        self.prev_phase = None;
        self.prev_phase_start = None;
        self.prev_dest_x = None;
        self.prev_contract_seed = None;
        self.prev_captured_at_ms = None;
        self.prev_role = None;
        self.prev_session = None;
        self.last_nav = NavViewModel::default();
        self.last_telemetry = None;
        self.last_checklist = ChecklistDots::default();
        self.last_map = None;
        self.role = RoleMode::Standby;
        self.session = SessionMode::Solo;
        self.crew_count = 0;
    }

    /// Applies an updated [`UserConfig`] immediately (e.g. while paused in replay or between
    /// telemetry snapshots) so `view_model()` reflects new language/tier/pack/mute settings at once.
    pub fn apply_config(&mut self, config: &UserConfig) {
        if self.last_config != *config {
            let lang_changed = self.last_config.general.language != config.general.language;
            self.last_config = config.clone();
            self.last_config.audio.voice_pack = crate::VoicePackId::effective_for_language(
                config.general.language,
                config.audio.voice_pack,
            );
            if lang_changed {
                self.caption_pill = None;
            }
            let is_en = config.general.language == UiLanguage::EnUs;
            for lamp in &mut self.active_alerts {
                lamp.label = match lamp.key.as_str() {
                    "gpws" => if is_en { "GPWS" } else { "近地" },
                    "stall" => if is_en { "STALL" } else { "失速" },
                    "fire" => if is_en { "FIRE" } else { "火情" },
                    "kitchen_fire" => if is_en { "KITCH FIRE" } else { "厨房火" },
                    "breach" => if is_en { "BRCH" } else { "失压" },
                    "power" => if is_en { "PWR" } else { "跳闸" },
                    "ice" => if is_en { "ICE" } else { "结冰" },
                    "engine" => {
                        let (eng0, eng1) = self.systems.failed_engines();
                        match (eng0, eng1, is_en) {
                            (true, true, true) => "ENG L+R",
                            (true, true, false) => "双发",
                            (true, false, true) => "ENG L",
                            (true, false, false) => "左发",
                            (_, _, true) => "ENG R",
                            (_, _, false) => "右发",
                        }
                    }
                    "threat" => {
                        let is_birds = lamp.icon == AlertIconKind::BirdThreat;
                        match (is_birds, is_en) {
                            (true, true) => "BIRD",
                            (true, false) => "鸟群",
                            (false, true) => "THRT",
                            (false, false) => "威胁",
                        }
                    }
                    _ => continue,
                }
                .to_owned();
            }
        }
    }

    /// Processes a single [`SourceEvent`] under the active [`UserConfig`].
    pub fn process_event(&mut self, event: SourceEvent, config: &UserConfig) -> EngineStepOutput {
        // Snapshots arrive at 10 Hz with the same config most of the time: delegate to
        // `apply_config` so language flips also clear stale captions and retranslate alert lamps.
        self.apply_config(config);
        self.last_domain_events.clear();
        let mut step = EngineStepOutput::default();

        match event {
            SourceEvent::AttachStatus(status) => {
                self.is_replay = matches!(status, AttachStatus::Replay { .. });
                let lost_connection = matches!(
                    status,
                    AttachStatus::Disconnected { .. }
                        | AttachStatus::Searching
                        | AttachStatus::AccessDenied { .. }
                        | AttachStatus::UnsupportedVersion { .. }
                );
                if lost_connection {
                    let had_live_state = !self.active_alerts.is_empty()
                        || self.caption_pill.is_some()
                        || self.last_telemetry.is_some()
                        || self.role != RoleMode::Standby;
                    self.reset_world(self.world_epoch);
                    self.phase = FlightPhase::Lobby;
                    self.crew_count = 0;
                    self.session = SessionMode::Solo;
                    if had_live_state {
                        step.clear_audio_queue = Some(true);
                    }
                }
                self.attach_status = status;
                return step;
            }
            SourceEvent::WorldUnloaded {
                world_epoch,
                captured_at_ms,
            } => {
                self.reset_world(world_epoch);
                self.now_ms = captured_at_ms;
                self.prev_world_epoch = Some(world_epoch);
                self.phase = FlightPhase::Lobby;
                self.last_domain_events.push(DomainEvent::WorldReset {
                    world_epoch: self.world_epoch,
                    flight_epoch: self.flight_epoch,
                });
                step.clear_audio_queue = Some(false);
                return step;
            }
            SourceEvent::Snapshot(snap) => {
                self.process_snapshot(&snap, config, &mut step);
            }
        }

        step
    }

    /// Builds a read-only [`UiViewModel`] snapshot reflecting current engine state.
    pub fn view_model(&self) -> UiViewModel {
        let any_p0_active = self
            .active_alerts
            .iter()
            .any(|a| a.severity == Priority::P0Critical);
        let hold_ms = self.last_config.hud.standby_p0_hold_secs as u64 * 1000;
        let standby_p0_wakeup = any_p0_active
            || self
                .last_p0_ms
                .is_some_and(|t| self.now_ms.saturating_sub(t) <= hold_ms);

        let caption_pill = self
            .caption_pill
            .as_ref()
            .filter(|pill| self.now_ms < pill.expires_at_ms)
            .cloned();

        UiViewModel {
            updated_at_ms: self.now_ms,
            attach_status: self.attach_status.clone(),
            replay: self.replay,
            role: self.role,
            session: self.session,
            crew_count: self.crew_count,
            phase: self.phase,
            guidance_tier: self.last_config.audio.tier,
            active_voice_pack: self.last_config.audio.voice_pack,
            muted: self.last_config.audio.muted,
            nav: self.last_nav.clone(),
            telemetry: self.last_telemetry,
            checklist: self.last_checklist,
            active_alerts: self.active_alerts.clone(),
            caption_pill,
            map: self.last_map.clone(),
            standby_p0_wakeup,
            diagnostics: EngineDiagnostics {
                snapshots_processed: self.snapshots_processed,
                world_epoch: self.world_epoch,
                flight_epoch: self.flight_epoch,
                garbage_hazards_filtered: self
                    .source_garbage_hazards
                    .saturating_add(self.hazards.filtered_count),
                garbage_stations_filtered: self.source_garbage_stations,
                voice_requests_emitted: self.voice_requests_emitted,
            },
        }
    }

    fn process_snapshot(
        &mut self,
        raw_snap: &GameSnapshot,
        config: &UserConfig,
        step: &mut EngineStepOutput,
    ) {
        self.snapshots_processed = self.snapshots_processed.saturating_add(1);

        // 1. Detect World Reset vs Flight Reset (check world reset BEFORE clamping `now_ms`,
        //    so a new world starts cleanly at its own clock origin).
        // Exclude Lobby (where Lobby(None) emits phase_start = 0.0) and transient 0.0 reads
        // from rollback detection so a single uninitialized frame cannot wipe live flight state.
        let phase_rollback = raw_snap.phase != FlightPhase::Lobby
            && raw_snap.phase_start > 0.0
            && self
                .prev_phase_start
                .is_some_and(|prev_ps| raw_snap.phase_start + 10.0 < prev_ps);
        let world_changed = self
            .prev_world_epoch
            .is_some_and(|prev| raw_snap.world_epoch != prev)
            || phase_rollback;

        let cur_dest = raw_snap.flight.map(|f| f.dest_x);
        let cur_seed = raw_snap.contract.as_ref().map(|c| c.seed);
        if world_changed {
            self.reset_world(raw_snap.world_epoch);
            self.now_ms = raw_snap.captured_at_ms;
            self.last_domain_events.push(DomainEvent::WorldReset {
                world_epoch: self.world_epoch,
                flight_epoch: self.flight_epoch,
            });
            step.clear_audio_queue = Some(false);
        } else {
            self.now_ms = raw_snap.captured_at_ms.max(self.now_ms);
            if let Some(prev_phase) = self.prev_phase {
                let entering_lobby =
                    prev_phase != FlightPhase::Lobby && raw_snap.phase == FlightPhase::Lobby;
                let entering_boarding = prev_phase != FlightPhase::Boarding
                    && raw_snap.phase == FlightPhase::Boarding;
                let seed_changed = matches!(
                    (self.prev_contract_seed, cur_seed),
                    (Some(p), Some(c)) if p != c
                );
                let dest_changed = matches!(
                    (self.prev_dest_x, cur_dest),
                    (Some(p), Some(c)) if (c - p).abs() > 500.0
                );
                let contract_swapped = prev_phase == FlightPhase::Boarding
                    && raw_snap.phase == FlightPhase::Boarding
                    && (seed_changed || dest_changed);

                if entering_lobby || entering_boarding || contract_swapped {
                    self.reset_flight();
                    self.last_domain_events.push(DomainEvent::FlightReset {
                        flight_epoch: self.flight_epoch,
                    });
                }
            }
        }
        let now_ms = self.now_ms;
        let mono_snap_owned;
        let snap = if raw_snap.captured_at_ms < now_ms {
            let mut s = raw_snap.clone();
            s.captured_at_ms = now_ms;
            mono_snap_owned = s;
            &mono_snap_owned
        } else {
            raw_snap
        };
        self.world_epoch = snap.world_epoch;
        self.prev_world_epoch = Some(snap.world_epoch);

        let dt_ms = self
            .prev_captured_at_ms
            .map(|prev| now_ms.saturating_sub(prev))
            .unwrap_or(0);
        self.prev_captured_at_ms = Some(now_ms);

        // 2. Lifecycle events: phase, role, session
        let role = RoleMode::from_seat(&snap.local_seat);
        let session = SessionMode::from_crew_count(snap.crew_count);
        self.role = role;
        self.session = session;
        self.crew_count = snap.crew_count;
        self.phase = snap.phase;

        let mut events = Vec::new();
        if let Some(prev_phase) = self.prev_phase {
            if prev_phase != snap.phase {
                events.push(DomainEvent::PhaseChanged {
                    from: prev_phase,
                    to: snap.phase,
                });
            }
        }
        if let Some(prev_role) = self.prev_role {
            if prev_role != role {
                events.push(DomainEvent::RoleChanged {
                    from: prev_role,
                    to: role,
                });
            }
        }
        if let Some(prev_session) = self.prev_session {
            if prev_session != session {
                events.push(DomainEvent::SessionModeChanged {
                    from: prev_session,
                    to: session,
                    crew_count: snap.crew_count,
                });
            }
        }

        // 3. Run all sub-detectors
        let mut nav_out = self.nav.update_with_role(snap, dt_ms, role.is_cockpit());
        let in_off_route_phase = matches!(snap.phase, FlightPhase::Cruise | FlightPhase::Approach);
        let in_final_mute = snap
            .flight
            .is_some_and(|f| is_final_approach_mute(snap.phase, f.rem_m(), f.alt));
        if !in_off_route_phase || in_final_mute {
            self.last_emitted_off_route_severity = OffRouteSeverity::OnCourse;
        }
        events.append(&mut nav_out.events);

        self.checklist.update(snap, role, &mut events);
        self.approach
            .update_with_context(snap, self.is_replay, role.is_cockpit(), &mut events);
        self.hazards
            .update_with_context(snap, self.is_replay, role.is_cockpit(), &mut events);
        self.kitchen_fire
            .update(snap, self.hazards.has_active_fire_or_breach(), &mut events);
        self.fuel
            .update_with_role(snap, dt_ms, nav_out.eta_sec, role.is_cockpit(), &mut events);
        self.systems
            .update_with_replay(snap, self.is_replay, role, session, &mut events);

        // If TakeoffStarted fired before contract data arrived, upgrade once when it appears in Takeoff.
        if snap.phase == FlightPhase::Takeoff
            && snap.contract.is_some()
            && self.latched_keys.contains("takeoff_awaiting_contract")
            && !self.latched_keys.contains("takeoff_map_briefing")
        {
            self.latched_keys.remove("takeoff_awaiting_contract");
            events.push(DomainEvent::TakeoffStarted);
        }

        // 4. Update cached UiViewModel fields (including active_alerts) before routing
        //    events so routine P3 advisories can see current-tick emergencies immediately.
        self.update_view_state(snap, &nav_out, now_ms);

        // 5. Route DomainEvents -> VoiceRequests
        for ev in &events {
            self.route_domain_event(ev, snap, config, step);
        }

        // Track any emitted P0 for Standby HUD wakeup hold
        if step
            .voices
            .iter()
            .any(|v| v.priority == Priority::P0Critical)
        {
            self.last_p0_ms = Some(now_ms);
        }

        // Update caption pill
        if let Some(pill) = &self.caption_pill {
            if now_ms >= pill.expires_at_ms {
                self.caption_pill = None;
            }
        }
        for req in &step.voices {
            let replace = match &self.caption_pill {
                None => true,
                Some(cur) => now_ms >= cur.expires_at_ms || req.priority <= cur.priority,
            };
            if replace {
                let extra = self.active_alerts.len().saturating_sub(1).min(255) as u8;
                self.caption_pill = Some(CaptionPill {
                    text: req.caption.clone(),
                    priority: req.priority,
                    icon: icon_for_clip(req.clip_id),
                    clip_id: req.clip_id,
                    extra_active_count: extra,
                    shown_at_ms: now_ms,
                    expires_at_ms: now_ms.saturating_add(req.ttl_ms.clamp(4_000, 15_000) as u64),
                });
            }
        }

        self.prev_phase = Some(snap.phase);
        if !(snap.phase == FlightPhase::Lobby && snap.phase_start == 0.0) {
            self.prev_phase_start = Some(snap.phase_start);
        }
        // Keep last known contract seed / destination across transient None frames during Boarding.
        if let Some(dest) = cur_dest {
            self.prev_dest_x = Some(dest);
        }
        if let Some(seed) = cur_seed {
            self.prev_contract_seed = Some(seed);
        }
        self.prev_role = Some(role);
        self.prev_session = Some(session);
        self.last_domain_events.extend(events);
    }

    fn route_domain_event(
        &mut self,
        ev: &DomainEvent,
        snap: &GameSnapshot,
        config: &UserConfig,
        step: &mut EngineStepOutput,
    ) {
        let now_ms = snap.captured_at_ms;
        let is_multi = self.session == SessionMode::Multi;

        match ev {
            DomainEvent::RoleChanged { from, to } => match (from, to) {
                (_, RoleMode::Pilot) => {
                    self.try_emit_clip(
                        ClipId::SeatEnteredPilot,
                        "seat_entered_pilot",
                        config,
                        now_ms,
                        step,
                    );
                }
                (_, RoleMode::Copilot) => {
                    self.try_emit_clip(
                        ClipId::SeatEnteredCopilot,
                        "seat_entered_copilot",
                        config,
                        now_ms,
                        step,
                    );
                }
                (RoleMode::Pilot | RoleMode::Copilot, RoleMode::Standby) => {
                    self.try_emit_clip_opts(
                        ClipId::SeatLeftStandby,
                        "seat_left_standby",
                        config,
                        now_ms,
                        step,
                        true,
                        false,
                    );
                }
                _ => {}
            },

            DomainEvent::PreTakeoffDoorsOpen { doors } => {
                // Reopening doors invalidates the previous PreTakeoffReady announcement and its cooldown.
                self.latched_keys.remove("pre_takeoff_ready");
                self.cooldowns.remove("pre_takeoff_doors");
                let clip = if doors.len() >= 2 {
                    ClipId::PreTakeoffDoorsMulti
                } else {
                    match doors.first().copied().unwrap_or(DoorId::MainDoor) {
                        DoorId::MainDoor => ClipId::PreTakeoffDoorMain,
                        DoorId::ExitL => ClipId::PreTakeoffDoorExitL,
                        DoorId::ExitR => ClipId::PreTakeoffDoorExitR,
                        DoorId::Ramp => ClipId::PreTakeoffRampDown,
                        DoorId::Unknown => ClipId::PreTakeoffDoorMain,
                    }
                };
                self.try_emit_clip(clip, "pre_takeoff_doors", config, now_ms, step);
            }
            DomainEvent::PreTakeoffRampDeployed => {
                self.latched_keys.remove("pre_takeoff_ready");
                self.try_emit_clip(ClipId::PreTakeoffRampDown, "pre_takeoff_ramp_down", config, now_ms, step);
            }
            DomainEvent::PreTakeoffBeltSignOff => {
                self.latched_keys.remove("pre_takeoff_ready");
                self.try_emit_clip(ClipId::PreTakeoffBeltSign, "pre_takeoff_belt_sign", config, now_ms, step);
            }
            DomainEvent::PreTakeoffPaxUnbuckled {
                unbuckled_seats_1based,
                ..
            } => {
                self.latched_keys.remove("pre_takeoff_ready");
                let all_numbered = !unbuckled_seats_1based.is_empty()
                    && unbuckled_seats_1based.iter().all(|&s| (1..=10).contains(&s));
                if config.audio.tier == GuidanceTier::Detailed
                    && all_numbered
                    && unbuckled_seats_1based.len() <= 2
                {
                    for &seat in unbuckled_seats_1based {
                        if let Some(clip) = ClipId::pre_takeoff_pax_seat(seat) {
                            self.try_emit_clip(clip, clip.as_str(), config, now_ms, step);
                        }
                    }
                } else {
                    self.try_emit_clip(
                        ClipId::PreTakeoffPaxUnbuckledSummary,
                        "pre_takeoff_pax_unbuckled_summary",
                        config,
                        now_ms,
                        step,
                    );
                }
            }
            DomainEvent::PreTakeoffReady => {
                self.try_emit_clip(ClipId::PreTakeoffReady, "pre_takeoff_ready", config, now_ms, step);
            }
            DomainEvent::TakeoffStarted => {
                // Only emit TakeoffMapBriefing when the airport biome is known so caption & voice
                // always match; if contract is temporarily absent, remember to upgrade once on arrival.
                let known_contract = snap
                    .contract
                    .as_ref()
                    .filter(|c| airport_name_zh(c.biome).is_some());
                let briefing_emitted = if let Some(contract) = known_contract {
                    let dominant_weather = dominant_contract_weather(&contract.weather_cells);
                    let has_ridge = contract.ridge_x.is_some_and(|x| x > 500.0)
                        && contract.ridge_alt.is_some_and(|a| a > 80.0);
                    let (diff_code, diff_label) = takeoff_difficulty_code(
                        dominant_weather,
                        has_ridge,
                        contract.is_night,
                        contract.danger,
                    );
                    let biome = contract.biome;
                    let dist_km = contract.distance_km;
                    let danger = contract.danger;
                    let is_night = contract.is_night;
                    let is_en = config.general.language == UiLanguage::EnUs;
                    self.try_emit_clip_dynamic(
                        ClipId::TakeoffMapBriefing,
                        "takeoff_map_briefing",
                        || {
                            let caption = if is_en {
                                let diff_en = takeoff_difficulty_label_en(diff_code);
                                match airport_name_en(biome) {
                                    Some(name) => format!(
                                        "TKOF · {name} · {dist_km:.0} km · {diff_en} · RSK {danger}"
                                    ),
                                    None => format!(
                                        "TKOF · {dist_km:.0} km · {diff_en} · RSK {danger}"
                                    ),
                                }
                            } else {
                                match airport_name_zh(biome) {
                                    Some(name) => format!(
                                        "起飞简报 · {name} · {dist_km:.0} km · {diff_label} · 危险度 {danger}"
                                    ),
                                    None => format!(
                                        "起飞简报 · {dist_km:.0} km · {diff_label} · 危险度 {danger}"
                                    ),
                                }
                            };
                            let tokens = tokens_takeoff_briefing(
                                biome,
                                dominant_weather,
                                has_ridge,
                                is_night,
                                danger,
                            );
                            (caption, tokens)
                        },
                        config,
                        now_ms,
                        step,
                    )
                } else {
                    false
                };
                if briefing_emitted {
                    self.latched_keys.insert("takeoff_started".to_owned());
                    self.latched_keys.remove("takeoff_awaiting_contract");
                } else {
                    if snap.contract.is_none() {
                        self.latched_keys
                            .insert("takeoff_awaiting_contract".to_owned());
                    }
                    self.try_emit_clip(
                        ClipId::TakeoffStarted,
                        "takeoff_started",
                        config,
                        now_ms,
                        step,
                    );
                }
            }
            DomainEvent::Airborne { .. } => {
                self.try_emit_clip(ClipId::TakeoffAirborne, "takeoff_airborne", config, now_ms, step);
            }
            DomainEvent::GearNotRetracted { .. } => {
                self.try_emit_clip(ClipId::PostTakeoffGearUp, "post_takeoff_gear_up", config, now_ms, step);
            }
            DomainEvent::FlapsNotRetracted { .. } => {
                self.try_emit_clip(ClipId::PostTakeoffFlapsUp, "post_takeoff_flaps_up", config, now_ms, step);
            }
            DomainEvent::GearAndFlapsNotRetracted { .. } => {
                self.try_emit_clip(
                    ClipId::PostTakeoffGearAndFlapsUp,
                    "post_takeoff_gear_and_flaps_up",
                    config,
                    now_ms,
                    step,
                );
            }
            DomainEvent::AirborneDoorOpened { door, .. } => {
                let clip = match door {
                    DoorId::MainDoor => ClipId::AirborneDoorOpenMain,
                    DoorId::ExitL => ClipId::AirborneDoorOpenExitL,
                    DoorId::ExitR => ClipId::AirborneDoorOpenExitR,
                    DoorId::Ramp => ClipId::AirborneDoorOpenRamp,
                    DoorId::Unknown => ClipId::AirborneDoorOpenGeneric,
                };
                self.try_emit_clip(clip, clip.as_str(), config, now_ms, step);
            }
            DomainEvent::MilestoneReached { km, .. } => {
                if let Some(clip) = match km {
                    60 => Some(ClipId::NavRem60km),
                    50 => Some(ClipId::NavRem50km),
                    40 => Some(ClipId::NavRem40km),
                    30 => Some(ClipId::NavRem30km),
                    20 => Some(ClipId::NavRem20km),
                    15 => Some(ClipId::NavRem15km),
                    10 => Some(ClipId::NavRem10km),
                    5 => Some(ClipId::NavRem5km),
                    2 => Some(ClipId::NavRem2km),
                    _ => None,
                } {
                    self.try_emit_clip(clip, clip.as_str(), config, now_ms, step);
                }
            }
            DomainEvent::OffRouteDetected {
                direction,
                severity,
                ..
            } => {
                let allowed_for_tier = match config.audio.tier {
                    GuidanceTier::Minimal => *severity == OffRouteSeverity::Severe,
                    GuidanceTier::Standard => {
                        matches!(severity, OffRouteSeverity::Moderate | OffRouteSeverity::Severe)
                    }
                    GuidanceTier::Detailed => *severity != OffRouteSeverity::OnCourse,
                };
                if allowed_for_tier {
                    let clip = match (severity, direction) {
                        (OffRouteSeverity::Slight, TurnDirection::Left) => {
                            ClipId::NavOffRouteSlightLeft
                        }
                        (OffRouteSeverity::Slight, TurnDirection::Right) => {
                            ClipId::NavOffRouteSlightRight
                        }
                        (_, TurnDirection::Left) => ClipId::NavOffRouteTurnLeft,
                        (_, TurnDirection::Right) => ClipId::NavOffRouteTurnRight,
                        (_, TurnDirection::Unknown) => ClipId::NavOffRouteGeneric,
                    };
                    let escalated = self.last_emitted_off_route_severity != OffRouteSeverity::OnCourse
                        && severity_rank(*severity) > severity_rank(self.last_emitted_off_route_severity);
                    if self.try_emit_clip_opts(
                        clip,
                        "nav_off_route",
                        config,
                        now_ms,
                        step,
                        false,
                        escalated,
                    ) {
                        self.last_emitted_off_route_severity = *severity;
                    }
                }
            }
            DomainEvent::BackOnRoute => {
                self.last_emitted_off_route_severity = OffRouteSeverity::OnCourse;
                self.try_emit_clip(ClipId::NavBackOnRoute, "nav_back_on_route", config, now_ms, step);
            }
            DomainEvent::UpcomingTurnAhead {
                vertex_idx,
                dist_km,
                direction,
                ..
            } => {
                let left = *direction == TurnDirection::Left;
                let clip = if left {
                    ClipId::NavUpcomingTurnLeft
                } else {
                    ClipId::NavUpcomingTurnRight
                };
                // Caption and speech use the same 0.5 km-rounded distance spoken by the tokens.
                let shown_km = round_half_km(*dist_km);
                let is_en = config.general.language == UiLanguage::EnUs;
                let cooldown_key = format!("nav_upcoming_turn_{vertex_idx}");
                self.try_emit_clip_dynamic_keyed(
                    clip,
                    "nav_upcoming_turn",
                    &cooldown_key,
                    || {
                        let caption = if is_en {
                            format!(
                                "In {shown_km:.1} km · Turn {}",
                                if left { "LEFT" } else { "RIGHT" }
                            )
                        } else {
                            format!(
                                "前方约 {shown_km:.1} km 准备{}",
                                if left { "左转" } else { "右转" }
                            )
                        };
                        (caption, tokens_upcoming_turn(shown_km, left))
                    },
                    config,
                    now_ms,
                    step,
                );
            }
            DomainEvent::UpcomingRidgeAhead {
                dist_km,
                current_alt_m,
                recommended_alt_m,
                ..
            } => {
                if !recommended_alt_m.is_finite() || !current_alt_m.is_finite() {
                    return;
                }
                let target_raw = round_100_m(*recommended_alt_m);
                let cur_raw = round_100_m(*current_alt_m);
                let tokens = if (500..=2000).contains(&target_raw) && (200..=1800).contains(&cur_raw)
                {
                    tokens_upcoming_ridge(target_raw, cur_raw)
                } else {
                    Vec::new()
                };
                let is_en = config.general.language == UiLanguage::EnUs;
                self.try_emit_clip_dynamic(
                    ClipId::NavUpcomingRidgeClimb,
                    "nav_upcoming_ridge",
                    || {
                        let caption = if is_en {
                            format!(
                                "Ridge {dist_km:.1} km · Climb to {target_raw}m (cur ~{cur_raw}m)"
                            )
                        } else {
                            format!(
                                "前方 {dist_km:.1} km 山脊 · 建议拉升至 {target_raw}m（当前约 {cur_raw}m）"
                            )
                        };
                        (caption, tokens)
                    },
                    config,
                    now_ms,
                    step,
                );
            }
            DomainEvent::UpcomingWeatherCellAhead {
                cell_idx,
                dist_km,
                kind,
                ..
            } => {
                let (clip, label, label_en) = match kind {
                    WeatherKind::Storm => (ClipId::NavUpcomingWeatherStorm, "雷暴区", "STRM"),
                    WeatherKind::Ice => (ClipId::NavUpcomingWeatherIce, "结冰区", "ICE"),
                    WeatherKind::Turbulence => {
                        (ClipId::NavUpcomingWeatherTurbulence, "强湍流区", "TURB")
                    }
                    WeatherKind::AirPockets => {
                        (ClipId::NavUpcomingWeatherAirPockets, "气穴区", "AIR PKT")
                    }
                    WeatherKind::Clear => return,
                };
                let shown_km = round_half_km(*dist_km);
                let kind = *kind;
                let is_en = config.general.language == UiLanguage::EnUs;
                let cooldown_key = format!("nav_upcoming_weather_{cell_idx}");
                self.try_emit_clip_dynamic_keyed(
                    clip,
                    "nav_upcoming_weather",
                    &cooldown_key,
                    || {
                        let caption = if is_en {
                            format!("{shown_km:.1} km · {label_en} ahead")
                        } else {
                            format!("前方 {shown_km:.1} km {label} · 请提前规划")
                        };
                        (
                            caption,
                            tokens_upcoming_weather(shown_km, kind).unwrap_or_default(),
                        )
                    },
                    config,
                    now_ms,
                    step,
                );
            }
            DomainEvent::CruiseSpeedAdvisory {
                current_kmh,
                suggested_kmh,
                alt_m,
                kind,
            } => {
                let is_en = config.general.language == UiLanguage::EnUs;
                match kind {
                    SpeedAdvisoryKind::PeriodicNormal => {
                        // Never interrupt active cabin/flight emergencies with routine cruise chatter.
                        if !self.active_alerts.is_empty() {
                            return;
                        }
                        let (cur, alt) = ((*current_kmh as u32).clamp(250, 500), *alt_m);
                        self.try_emit_clip_dynamic(
                            ClipId::CruiseSpeedPeriodic,
                            "cruise_speed_periodic",
                            || {
                                let caption = if is_en {
                                    format!("Cruise OK · ~{cur} km/h · ALT {alt}m")
                                } else {
                                    format!("巡航正常 · 当前时速约 {cur} km/h · 高度 {alt}m")
                                };
                                (caption, tokens_cruise_speed_periodic(cur))
                            },
                            config,
                            now_ms,
                            step,
                        );
                    }
                    SpeedAdvisoryKind::TooFast => {
                        let (cur, sug) = (*current_kmh as u32, *suggested_kmh as u32);
                        let tokens = if (500..=600).contains(&cur) {
                            tokens_cruise_speed_too_fast(cur)
                        } else {
                            Vec::new()
                        };
                        self.try_emit_clip_dynamic(
                            ClipId::CruiseSpeedTooFast,
                            "cruise_speed_too_fast",
                            || {
                                let caption = if is_en {
                                    format!("Too fast ~{cur} km/h · Cruise {sug} km/h")
                                } else {
                                    format!("当前时速约 {cur} km/h 偏快 · 建议巡航 {sug} km/h")
                                };
                                (caption, tokens)
                            },
                            config,
                            now_ms,
                            step,
                        );
                    }
                    SpeedAdvisoryKind::TooSlow => {
                        let (cur, sug) = (*current_kmh as u32, *suggested_kmh as u32);
                        let tokens = if (180..=240).contains(&cur) {
                            tokens_cruise_speed_too_slow(cur)
                        } else {
                            Vec::new()
                        };
                        self.try_emit_clip_dynamic(
                            ClipId::CruiseSpeedTooSlow,
                            "cruise_speed_too_slow",
                            || {
                                let caption = if is_en {
                                    format!("Too slow ~{cur} km/h · Target {sug} km/h")
                                } else {
                                    format!("当前时速约 {cur} km/h 偏低 · 建议提速至 {sug} km/h")
                                };
                                (caption, tokens)
                            },
                            config,
                            now_ms,
                            step,
                        );
                    }
                }
            }
            DomainEvent::ApproachPlanAdvisory {
                kind,
                current_kmh,
                target_kmh,
                current_alt_m,
            } => {
                let is_en = config.general.language == UiLanguage::EnUs;
                match kind {
                    ApproachPlanKind::PreSlowDown => {
                        let (cur, target) = (*current_kmh as u32, *target_kmh as u32);
                        let tokens = if (370..=600).contains(&cur) {
                            tokens_pre_approach_slow_down(cur)
                        } else {
                            Vec::new()
                        };
                        self.try_emit_clip_dynamic(
                            ClipId::ApproachPreSlowDown,
                            "approach_pre_slow_down",
                            || {
                                let caption = if is_en {
                                    format!("APP soon · ~{cur} km/h, slow to {target} km/h")
                                } else {
                                    format!(
                                        "即将进近 · 时速约 {cur} km/h 偏快，建议减速至 {target} km/h"
                                    )
                                };
                                (caption, tokens)
                            },
                            config,
                            now_ms,
                            step,
                        );
                    }
                    ApproachPlanKind::PreDescend => {
                        let alt = round_100_m(*current_alt_m as f32);
                        let tokens = if (1100..=2500).contains(&alt) {
                            tokens_pre_approach_descend(alt)
                        } else {
                            Vec::new()
                        };
                        self.try_emit_clip_dynamic(
                            ClipId::ApproachPreDescend,
                            "approach_pre_descend",
                            || {
                                let caption = if is_en {
                                    format!("APP soon · ALT ~{alt}m, plan descent")
                                } else {
                                    format!("即将进近 · 高度约 {alt}m，请提前规划下降")
                                };
                                (caption, tokens)
                            },
                            config,
                            now_ms,
                            step,
                        );
                    }
                ApproachPlanKind::NightApproach => {
                    self.try_emit_clip(
                        ClipId::ApproachBriefNight,
                        "approach_brief_night",
                        config,
                        now_ms,
                        step,
                    );
                }
                ApproachPlanKind::HighDangerApproach => {
                    self.try_emit_clip(
                        ClipId::ApproachBriefHighDanger,
                        "approach_brief_high_danger",
                        config,
                        now_ms,
                        step,
                    );
                }
                }
            },
            DomainEvent::HighThrottleSustained { .. } => {
                self.try_emit_clip(
                    ClipId::CruiseHighThrottleTip,
                    "cruise_high_throttle_tip",
                    config,
                    now_ms,
                    step,
                );
            }
            DomainEvent::LowFuelCaution { .. } => {
                self.try_emit_clip(ClipId::FuelLowCaution, "fuel_low_caution", config, now_ms, step);
            }
            DomainEvent::LowFuelCritical { .. } => {
                self.try_emit_clip(ClipId::FuelLowCritical, "fuel_low_critical", config, now_ms, step);
            }
            DomainEvent::AutopilotTripped { .. } => {
                self.try_emit_clip(
                    ClipId::ApTrippedUnexpected,
                    "ap_tripped_unexpected",
                    config,
                    now_ms,
                    step,
                );
            }
            DomainEvent::ApproachEntered { .. } => {
                self.try_emit_clip(ClipId::ApproachPrepare, "approach_prepare", config, now_ms, step);
            }
            DomainEvent::ApproachGearMissing { .. } => {
                self.try_emit_clip(
                    ClipId::ApproachGearMissing,
                    "approach_gear_missing",
                    config,
                    now_ms,
                    step,
                );
            }
            DomainEvent::ApproachFlapsMissing { .. } => {
                self.try_emit_clip(
                    ClipId::ApproachFlapsMissing,
                    "approach_flaps_missing",
                    config,
                    now_ms,
                    step,
                );
            }
            DomainEvent::ApproachBeltSignOff { .. } => {
                self.try_emit_clip(
                    ClipId::ApproachBeltSignOff,
                    "approach_belt_sign_off",
                    config,
                    now_ms,
                    step,
                );
            }
            DomainEvent::ApproachDescentTooFast { vs, .. } => {
                let sink = vs.abs();
                let speed_kmh = snap
                    .flight
                    .map(|f| f.speed * crate::MPS_TO_KMH)
                    .unwrap_or(0.0);
                let tgt = (speed_kmh / 68.8).clamp(2.0, 4.0);
                let is_en = config.general.language == UiLanguage::EnUs;
                self.try_emit_clip_dynamic(
                    ClipId::ApproachDescentTooFast,
                    "approach_descent_too_fast",
                    || {
                        let caption = if is_en {
                            format!("Sink {sink:.1} m/s high · tgt {tgt:.1} (smooth ≤2.2)")
                        } else {
                            format!("下沉率 {sink:.1} m/s 偏快 · 参考 {tgt:.1}（丝滑 ≤2.2）")
                        };
                        (caption, Vec::new())
                    },
                    config,
                    now_ms,
                    step,
                );
            }
            DomainEvent::ApproachFlareRequired { .. } => {
                self.try_emit_clip(ClipId::ApproachFlareNow, "approach_flare_now", config, now_ms, step);
            }
            DomainEvent::ApproachBankTooSteep { .. } => {
                self.try_emit_clip(
                    ClipId::ApproachBankTooSteep,
                    "approach_bank_too_steep",
                    config,
                    now_ms,
                    step,
                );
            }
            DomainEvent::Touchdown { smooth, .. } => {
                let clip = if *smooth {
                    ClipId::LandingTouchdownSmooth
                } else {
                    ClipId::LandingTouchdownHard
                };
                self.try_emit_clip(clip, "landing_touchdown", config, now_ms, step);
            }
            DomainEvent::LandedStopped => {
                self.try_emit_clip(
                    ClipId::LandingCompleteArrived,
                    "landing_complete_arrived",
                    config,
                    now_ms,
                    step,
                );
            }
            DomainEvent::Ditched => {
                self.try_emit_clip(ClipId::DitchedWater, "ditched_water", config, now_ms, step);
                step.clear_audio_queue = Some(false);
            }
            DomainEvent::Crashed { .. } => {
                self.try_emit_clip(ClipId::Crashed, "crashed", config, now_ms, step);
                step.clear_audio_queue = Some(false);
            }
            DomainEvent::GpwsActive { .. } => {
                self.try_emit_clip(ClipId::GpwsPullUp, "gpws_pull_up", config, now_ms, step);
            }
            DomainEvent::StallActive { .. } => {
                self.try_emit_clip(ClipId::StallRecover, "stall_recover", config, now_ms, step);
            }
            DomainEvent::FireStarted { .. } => {
                let clip = if is_multi {
                    ClipId::HazardFireStartMulti
                } else {
                    ClipId::HazardFireStartSolo
                };
                self.try_emit_clip(clip, "hazard_fire_start", config, now_ms, step);
            }
            DomainEvent::FireEscalating { .. } => {
                let clip = if is_multi {
                    ClipId::HazardFireEscalateMulti
                } else {
                    ClipId::HazardFireEscalateSolo
                };
                self.try_emit_clip(clip, "hazard_fire_escalate", config, now_ms, step);
            }
            DomainEvent::FireCleared { .. } => {
                if self.hazards.active_fire_count() == 0 {
                    self.try_emit_clip(
                        ClipId::HazardFireCleared,
                        "hazard_fire_cleared",
                        config,
                        now_ms,
                        step,
                    );
                }
            }
            DomainEvent::KitchenFireDetected { .. } => {
                let clip = if is_multi {
                    ClipId::KitchenFireMulti
                } else {
                    ClipId::KitchenFireSolo
                };
                self.try_emit_clip(clip, "kitchen_fire", config, now_ms, step);
            }
            DomainEvent::KitchenFireCleared => {
                if !self.hazards.has_active_fire_or_breach() {
                    self.try_emit_clip(
                        ClipId::KitchenFireCleared,
                        "kitchen_fire_cleared",
                        config,
                        now_ms,
                        step,
                    );
                }
            }
            DomainEvent::BreachDetected { .. } => {
                let clip = if is_multi {
                    ClipId::CabinBreachMulti
                } else {
                    ClipId::CabinBreachSolo
                };
                self.try_emit_clip(clip, "cabin_breach", config, now_ms, step);
            }
            DomainEvent::BreachCleared => {
                self.try_emit_clip(
                    ClipId::CabinBreachCleared,
                    "cabin_breach_cleared",
                    config,
                    now_ms,
                    step,
                );
            }
            DomainEvent::HullLow { hull } => {
                let key = if *hull < 25.0 {
                    "hull_low_critical"
                } else {
                    "hull_low_warning"
                };
                self.try_emit_clip(ClipId::HullLowWarning, key, config, now_ms, step);
            }
            DomainEvent::EngineFailed { side } => {
                let clip = match (side, is_multi) {
                    (EngineSide::Left, false) => ClipId::EngineFailLeftSolo,
                    (EngineSide::Left, true) => ClipId::EngineFailLeftMulti,
                    (EngineSide::Right, false) => ClipId::EngineFailRightSolo,
                    (EngineSide::Right, true) => ClipId::EngineFailRightMulti,
                };
                self.try_emit_clip(clip, clip.as_str(), config, now_ms, step);
            }
            DomainEvent::EngineFailedBoth => {
                self.try_emit_clip(ClipId::EngineFailBoth, "engine_fail_both", config, now_ms, step);
            }
            DomainEvent::EngineRestarted { .. } => {
                self.try_emit_clip(ClipId::EngineRestarted, "engine_restarted", config, now_ms, step);
            }
            DomainEvent::PowerTripped => {
                let clip = if is_multi {
                    ClipId::PowerTripMulti
                } else {
                    ClipId::PowerTripSolo
                };
                self.try_emit_clip(clip, "power_trip", config, now_ms, step);
            }
            DomainEvent::PowerRestored => {
                self.try_emit_clip(ClipId::PowerRestored, "power_restored", config, now_ms, step);
            }
            DomainEvent::IcingDetected { .. } => {
                let clip = if is_multi {
                    ClipId::IcingWarningMulti
                } else {
                    ClipId::IcingWarningSolo
                };
                self.try_emit_clip(clip, "icing_warning", config, now_ms, step);
            }
            DomainEvent::IcingCleared => {
                self.try_emit_clip(ClipId::IcingCleared, "icing_cleared", config, now_ms, step);
            }
            DomainEvent::ThreatDetected {
                kind,
                rel_bearing_deg,
                delta_alt_m,
                ..
            } => {
                let clip = if kind.is_birds() {
                    if *rel_bearing_deg < -20.0 {
                        ClipId::ThreatBirdsLeft
                    } else if *rel_bearing_deg > 20.0 {
                        ClipId::ThreatBirdsRight
                    } else if *delta_alt_m >= 30.0 {
                        ClipId::ThreatBirdsAbove
                    } else {
                        ClipId::ThreatBirdsAhead
                    }
                } else if *rel_bearing_deg < -20.0 {
                    ClipId::ThreatUnknownLeft
                } else if *rel_bearing_deg > 20.0 {
                    ClipId::ThreatUnknownRight
                } else {
                    ClipId::ThreatUnknownAhead
                };
                self.try_emit_clip(clip, "threat_detected", config, now_ms, step);
            }
            DomainEvent::WeatherChanged { to, .. } => {
                let clip = match to {
                    WeatherKind::Clear => ClipId::WeatherClear,
                    WeatherKind::Turbulence => ClipId::WeatherTurbulence,
                    WeatherKind::Storm => ClipId::WeatherStorm,
                    WeatherKind::Ice => ClipId::WeatherIce,
                    WeatherKind::AirPockets => ClipId::WeatherAirPockets,
                };
                self.try_emit_clip(clip, clip.as_str(), config, now_ms, step);
            }
            DomainEvent::MicrowaveDoneWaiting { .. } => {
                self.try_emit_clip(
                    ClipId::MicrowaveDoneTip,
                    "microwave_done_tip",
                    config,
                    now_ms,
                    step,
                );
            }
            DomainEvent::CabinMessDetected { kind, .. } => {
                let clip = match (kind, is_multi) {
                    (HazardKind::Puddle, false) => ClipId::CabinPuddleSolo,
                    (HazardKind::Puddle, true) => ClipId::CabinPuddleMulti,
                    (HazardKind::Vomit, false) => ClipId::CabinVomitSolo,
                    (HazardKind::Vomit, true) => ClipId::CabinVomitMulti,
                    (HazardKind::Leak | HazardKind::Overflow, _) => ClipId::CabinLeakOverflow,
                    _ => return,
                };
                self.try_emit_clip(clip, clip.as_str(), config, now_ms, step);
            }
            // Informational / internal events without direct voice clips
            DomainEvent::WorldReset { .. }
            | DomainEvent::FlightReset { .. }
            | DomainEvent::PhaseChanged { .. }
            | DomainEvent::SessionModeChanged { .. }
            | DomainEvent::AirborneDoorClosed { .. }
            | DomainEvent::EngineRestartProgress { .. }
            | DomainEvent::PowerResetProgress { .. }
            | DomainEvent::ThreatCleared { .. } => {}
        }
    }

    fn try_emit_clip(
        &mut self,
        clip_id: ClipId,
        event_key: &'static str,
        config: &UserConfig,
        now_ms: u64,
        step: &mut EngineStepOutput,
    ) -> bool {
        self.try_emit_clip_opts(clip_id, event_key, config, now_ms, step, false, false)
    }

    /// Dynamic announcements build their caption + token splice lazily via `build`, so a request
    /// that is rejected by tier/category/standby/latch/cooldown gates allocates nothing.
    #[allow(clippy::too_many_arguments)]
    fn try_emit_clip_dynamic<F>(
        &mut self,
        clip_id: ClipId,
        event_key: &'static str,
        build: F,
        config: &UserConfig,
        now_ms: u64,
        step: &mut EngineStepOutput,
    ) -> bool
    where
        F: FnOnce() -> (String, Vec<SpeechToken>),
    {
        self.try_emit_clip_dynamic_keyed(clip_id, event_key, event_key, build, config, now_ms, step)
    }

    #[allow(clippy::too_many_arguments)]
    fn try_emit_clip_dynamic_keyed<F>(
        &mut self,
        clip_id: ClipId,
        event_key: &'static str,
        cooldown_key: &str,
        build: F,
        config: &UserConfig,
        now_ms: u64,
        step: &mut EngineStepOutput,
    ) -> bool
    where
        F: FnOnce() -> (String, Vec<SpeechToken>),
    {
        let Some(policy) =
            self.admit_clip_keyed(clip_id, cooldown_key, config, now_ms, false, false)
        else {
            return false;
        };
        let (caption, spoken_tokens) = build();
        let req_event_key = if cooldown_key == event_key {
            Cow::Borrowed(event_key)
        } else {
            Cow::Owned(cooldown_key.to_owned())
        };
        self.push_voice_cow(policy, clip_id, req_event_key, caption, spoken_tokens, now_ms, step);
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn try_emit_clip_opts(
        &mut self,
        clip_id: ClipId,
        event_key: &'static str,
        config: &UserConfig,
        now_ms: u64,
        step: &mut EngineStepOutput,
        bypass_standby: bool,
        bypass_cooldown: bool,
    ) -> bool {
        let Some(policy) = self.admit_clip_keyed(
            clip_id,
            event_key,
            config,
            now_ms,
            bypass_standby,
            bypass_cooldown,
        ) else {
            return false;
        };
        let caption = if config.general.language == UiLanguage::EnUs {
            clip_id.caption_en()
        } else {
            policy.default_caption
        };
        self.push_voice(
            policy,
            clip_id,
            event_key,
            caption.to_owned(),
            Vec::new(),
            now_ms,
            step,
        );
        true
    }

    /// Runs the tier / category / standby / latch / cooldown gates. On success the latch or
    /// cooldown timestamp is recorded and the clip policy is returned.
    fn admit_clip_keyed(
        &mut self,
        clip_id: ClipId,
        cooldown_key: &str,
        config: &UserConfig,
        now_ms: u64,
        bypass_standby: bool,
        bypass_cooldown: bool,
    ) -> Option<ClipPolicy> {
        let policy = clip_id.policy();

        // 1. Tier gate
        if policy.min_tier > config.audio.tier {
            return None;
        }

        // 2. Category toggle gate
        if !config.categories.is_enabled(policy.category) {
            return None;
        }

        // 3. Standby role gate
        if self.role == RoleMode::Standby && !bypass_standby {
            if !policy.allow_in_standby {
                return None;
            }
            if policy.standby_crash_gated && !config.audio.announce_crash_in_standby {
                return None;
            }
        }

        // 4. Latch / Cooldown gate
        if policy.latched {
            if self.latched_keys.contains(cooldown_key) {
                return None;
            }
            self.latched_keys.insert(cooldown_key.to_owned());
        } else if !bypass_cooldown && policy.cooldown_ms > 0 {
            if let Some(&last_ms) = self.cooldowns.get(cooldown_key) {
                if now_ms.saturating_sub(last_ms) < policy.cooldown_ms as u64 {
                    return None;
                }
            }
        }

        self.cooldowns.insert(cooldown_key.to_owned(), now_ms);
        Some(policy)
    }

    #[allow(clippy::too_many_arguments)]
    fn push_voice(
        &mut self,
        policy: ClipPolicy,
        clip_id: ClipId,
        event_key: &'static str,
        caption: String,
        spoken_tokens: Vec<SpeechToken>,
        now_ms: u64,
        step: &mut EngineStepOutput,
    ) {
        self.push_voice_cow(
            policy,
            clip_id,
            Cow::Borrowed(event_key),
            caption,
            spoken_tokens,
            now_ms,
            step,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn push_voice_cow(
        &mut self,
        policy: ClipPolicy,
        clip_id: ClipId,
        event_key: Cow<'static, str>,
        caption: String,
        spoken_tokens: Vec<SpeechToken>,
        now_ms: u64,
        step: &mut EngineStepOutput,
    ) {
        self.voice_requests_emitted = self.voice_requests_emitted.saturating_add(1);
        step.voices.push(VoiceRequest {
            clip_id,
            priority: policy.priority,
            ttl_ms: policy.ttl_ms,
            caption,
            category: policy.category,
            event_key,
            created_at_ms: now_ms,
            spoken_tokens,
            language: self.last_config.general.language,
        });
    }

    fn update_view_state(
        &mut self,
        snap: &GameSnapshot,
        nav_out: &crate::nav::NavOutput,
        now_ms: u64,
    ) {
        self.last_checklist = checklist_dots(snap);
        self.last_map = build_map_view_model(self.phase, snap, nav_out);

        self.last_nav = NavViewModel {
            rem_km: nav_out.rem_m.map(|m| m / 1000.0),
            eta_sec: nav_out.eta_sec,
            off_route_m: snap.flight.map(|f| f.off_route).unwrap_or(0.0),
            turn_direction: nav_out.turn_direction,
            turn_severity: nav_out.severity,
            nav_source: Some(nav_out.nav_source),
            heading_deg: snap.flight.map(|f| f.heading),
            weather: snap.flight.map(|f| f.weather),
            threat: nav_out.threat,
        };

        let (pax_seated, pax_unbuckled) = if snap.pax_telemetry_available {
            let (seated, unbuckled) = unbuckled_pax(snap);
            (Some(seated), Some(unbuckled.len() as u8))
        } else {
            (None, None)
        };

        self.last_telemetry = snap.flight.map(|f| TelemetryStrip {
            alt_m: f.alt,
            speed_mps: f.speed,
            vs_mps: f.vs,
            fuel_pct: (f.fuel.clamp(0.0, 1.0) * 100.0).round() as u8,
            hull_pct: f.hull.clamp(0.0, 100.0).round() as u8,
            hull_dropping: self.kitchen_fire.is_hull_dropping(now_ms),
            throttle_pct: (f.throttle.clamp(0.0, 1.0) * 100.0).round() as u8,
            ap_on: f.flags.contains(FlightFlags::AP),
            gear_down: f.flags.contains(FlightFlags::GEAR),
            flaps_down: f.flags.contains(FlightFlags::FLAPS),
            belt_on: f.flags.contains(FlightFlags::BELT),
            endurance_sec: self.fuel.endurance_sec(f.fuel),
            pax_seated,
            pax_unbuckled,
            pitch_deg: if f.pitch.is_finite() { f.pitch } else { 0.0 },
            roll_deg: if f.roll.is_finite() { f.roll } else { 0.0 },
            ap_heading: f.ap_heading.filter(|v| v.is_finite()),
            ap_altitude: f.ap_altitude.filter(|v| v.is_finite()),
            ice_l: if f.ice_l.is_finite() { f.ice_l } else { 0.0 },
            ice_r: if f.ice_r.is_finite() { f.ice_r } else { 0.0 },
        });

        // Rebuild active alert lamps sorted by priority
        let is_en = self.last_config.general.language == UiLanguage::EnUs;
        let mut lamps = Vec::new();
        if self.systems.is_gpws_active() {
            lamps.push(ActiveAlertLamp {
                key: "gpws".into(),
                label: if is_en { "GPWS" } else { "近地" }.into(),
                severity: Priority::P0Critical,
                icon: AlertIconKind::Gpws,
            });
        }
        if self.systems.is_stall_active() {
            lamps.push(ActiveAlertLamp {
                key: "stall".into(),
                label: if is_en { "STALL" } else { "失速" }.into(),
                severity: Priority::P0Critical,
                icon: AlertIconKind::Stall,
            });
        }
        if self.hazards.active_fire_count() > 0 {
            lamps.push(ActiveAlertLamp {
                key: "fire".into(),
                label: if is_en { "FIRE" } else { "火情" }.into(),
                severity: Priority::P0Critical,
                icon: AlertIconKind::Fire,
            });
        }
        if self.kitchen_fire.is_active() {
            lamps.push(ActiveAlertLamp {
                key: "kitchen_fire".into(),
                label: if is_en { "KITCH FIRE" } else { "厨房火" }.into(),
                severity: Priority::P0Critical,
                icon: AlertIconKind::Fire,
            });
        }
        if self.hazards.is_breach_active() {
            lamps.push(ActiveAlertLamp {
                key: "breach".into(),
                label: if is_en { "BRCH" } else { "失压" }.into(),
                severity: Priority::P0Critical,
                icon: AlertIconKind::Breach,
            });
        }
        let (eng0_fail, eng1_fail) = self.systems.failed_engines();
        if eng0_fail || eng1_fail {
            lamps.push(ActiveAlertLamp {
                key: "engine".into(),
                label: match (eng0_fail, eng1_fail, is_en) {
                    (true, true, true) => "ENG L+R",
                    (true, true, false) => "双发",
                    (true, false, true) => "ENG L",
                    (true, false, false) => "左发",
                    (_, _, true) => "ENG R",
                    (_, _, false) => "右发",
                }
                .into(),
                severity: Priority::P0Critical,
                icon: AlertIconKind::Engine,
            });
        }
        if self.systems.is_power_failed() {
            lamps.push(ActiveAlertLamp {
                key: "power".into(),
                label: if is_en { "PWR" } else { "跳闸" }.into(),
                severity: Priority::P1High,
                icon: AlertIconKind::Power,
            });
        }
        if self.hazards.is_icing_active() {
            lamps.push(ActiveAlertLamp {
                key: "ice".into(),
                label: if is_en { "ICE" } else { "结冰" }.into(),
                severity: Priority::P1High,
                icon: AlertIconKind::Ice,
            });
        }
        if let Some(t) = nav_out.threat {
            lamps.push(ActiveAlertLamp {
                key: "threat".into(),
                label: match (t.kind.is_birds(), is_en) {
                    (true, true) => "BIRD",
                    (true, false) => "鸟群",
                    (false, true) => "THRT",
                    (false, false) => "威胁",
                }
                .into(),
                severity: Priority::P1High,
                icon: if t.kind.is_birds() {
                    AlertIconKind::BirdThreat
                } else {
                    AlertIconKind::UnknownThreat
                },
            });
        }
        lamps.sort_by_key(|l| l.severity);
        self.active_alerts = lamps;
    }
}

/// Builds the mobile navigator map projection for the current snapshot.
///
/// Returns `None` in the lobby or when neither a contract nor a flight is present. With a contract,
/// all route/terrain/weather metadata is copied from it; with only flight telemetry (e.g. early
/// replay logs), sensible fallbacks are derived from the flight destination.
fn build_map_view_model(
    phase: FlightPhase,
    snap: &GameSnapshot,
    nav_out: &crate::nav::NavOutput,
) -> Option<MapViewModel> {
    if matches!(
        phase,
        FlightPhase::Lobby | FlightPhase::Results | FlightPhase::GameOver
    ) {
        return None;
    }
    let contract = snap.contract.as_ref();
    let flight = snap.flight;
    if contract.is_none() && flight.is_none() {
        return None;
    }

    let aircraft_x = flight.and_then(|f| f.x);
    let aircraft_y = flight.and_then(|f| f.y);

    if let Some(c) = contract {
        let dest_x = flight
            .map(|f| f.dest_x)
            .filter(|x| x.is_finite() && *x > 0.0)
            .unwrap_or(c.distance_km * 1000.0);
        return Some(MapViewModel {
            aircraft_x,
            aircraft_y,
            dest_x,
            distance_km: c.distance_km,
            has_contract: true,
            biome: c.biome,
            danger: c.danger,
            is_night: c.is_night,
            ridge_x: c.ridge_x,
            ridge_alt: c.ridge_alt,
            waypoints: c.waypoints.clone(),
            weather_cells: c.weather_cells.clone(),
        });
    }

    let f = flight?;
    let valid_dest_x = if f.dest_x.is_finite() && f.dest_x > 0.0 {
        f.dest_x
    } else {
        0.0
    };
    let distance_km = if valid_dest_x > 0.0 {
        valid_dest_x / 1000.0
    } else {
        nav_out.rem_m.map_or(0.0, |m| m / 1000.0)
    };
    Some(MapViewModel {
        aircraft_x,
        aircraft_y,
        dest_x: valid_dest_x,
        distance_km,
        has_contract: false,
        biome: 0,
        danger: 0,
        is_night: false,
        ridge_x: None,
        ridge_alt: None,
        waypoints: Vec::new(),
        weather_cells: Vec::new(),
    })
}

/// HUD icon classification for a clip (shared by the orchestrator's caption pill and the
/// audio engine's live `NowPlaying` status).
pub fn icon_for_clip(clip: ClipId) -> AlertIconKind {
    match clip {
        ClipId::GpwsPullUp | ClipId::Crashed | ClipId::DitchedWater => AlertIconKind::Gpws,
        ClipId::StallRecover => AlertIconKind::Stall,
        ClipId::HazardFireStartSolo
        | ClipId::HazardFireStartMulti
        | ClipId::HazardFireEscalateSolo
        | ClipId::HazardFireEscalateMulti
        | ClipId::KitchenFireSolo
        | ClipId::KitchenFireMulti
        | ClipId::MicrowaveDoneTip => AlertIconKind::Fire,
        ClipId::CabinBreachSolo | ClipId::CabinBreachMulti => AlertIconKind::Breach,
        ClipId::EngineFailLeftSolo
        | ClipId::EngineFailLeftMulti
        | ClipId::EngineFailRightSolo
        | ClipId::EngineFailRightMulti
        | ClipId::EngineFailBoth => AlertIconKind::Engine,
        ClipId::PowerTripSolo | ClipId::PowerTripMulti => AlertIconKind::Power,
        ClipId::IcingWarningSolo
        | ClipId::IcingWarningMulti
        | ClipId::WeatherIce
        | ClipId::NavUpcomingWeatherIce => AlertIconKind::Ice,
        ClipId::ThreatBirdsAhead
        | ClipId::ThreatBirdsAbove
        | ClipId::ThreatBirdsLeft
        | ClipId::ThreatBirdsRight => AlertIconKind::BirdThreat,
        ClipId::ThreatUnknownAhead | ClipId::ThreatUnknownLeft | ClipId::ThreatUnknownRight => {
            AlertIconKind::UnknownThreat
        }
        ClipId::PreTakeoffDoorMain
        | ClipId::PreTakeoffDoorExitL
        | ClipId::PreTakeoffDoorExitR
        | ClipId::PreTakeoffDoorsMulti
        | ClipId::PreTakeoffRampDown
        | ClipId::AirborneDoorOpenMain
        | ClipId::AirborneDoorOpenExitL
        | ClipId::AirborneDoorOpenExitR
        | ClipId::AirborneDoorOpenRamp
        | ClipId::AirborneDoorOpenGeneric => AlertIconKind::Door,
        ClipId::PostTakeoffGearUp
        | ClipId::PostTakeoffGearAndFlapsUp
        | ClipId::ApproachGearMissing => AlertIconKind::Gear,
        ClipId::PostTakeoffFlapsUp | ClipId::ApproachFlapsMissing => AlertIconKind::Flaps,
        ClipId::FuelLowCaution | ClipId::FuelLowCritical | ClipId::CruiseHighThrottleTip => {
            AlertIconKind::Fuel
        }
        ClipId::NavOffRouteTurnLeft
        | ClipId::NavOffRouteTurnRight
        | ClipId::NavOffRouteSlightLeft
        | ClipId::NavOffRouteSlightRight
        | ClipId::NavOffRouteGeneric
        | ClipId::NavBackOnRoute
        | ClipId::NavRem60km
        | ClipId::NavRem50km
        | ClipId::NavRem40km
        | ClipId::NavRem30km
        | ClipId::NavRem20km
        | ClipId::NavRem15km
        | ClipId::NavRem10km
        | ClipId::NavRem5km
        | ClipId::NavRem2km
        | ClipId::NavUpcomingTurnLeft
        | ClipId::NavUpcomingTurnRight
        | ClipId::NavUpcomingRidgeClimb
        | ClipId::ApproachBriefNight
        | ClipId::ApproachBriefHighDanger
        | ClipId::TakeoffMapBriefing
        | ClipId::MobileNavConnected
        | ClipId::MobileNavDisconnected
        | ClipId::AudioRoutedPhone
        | ClipId::AudioRoutedPc => AlertIconKind::Nav,
        ClipId::WeatherTurbulence
        | ClipId::WeatherStorm
        | ClipId::WeatherAirPockets
        | ClipId::WeatherClear
        | ClipId::NavUpcomingWeatherStorm
        | ClipId::NavUpcomingWeatherTurbulence
        | ClipId::NavUpcomingWeatherAirPockets => AlertIconKind::Weather,
        ClipId::PreTakeoffReady
        | ClipId::HazardFireCleared
        | ClipId::KitchenFireCleared
        | ClipId::CabinBreachCleared
        | ClipId::PowerRestored
        | ClipId::EngineRestarted
        | ClipId::IcingCleared
        | ClipId::LandingTouchdownSmooth
        | ClipId::LandingCompleteArrived => AlertIconKind::CheckOk,
        _ => AlertIconKind::Info,
    }
}

/// Picks the highest-severity significant weather cell on the contract route
/// (`Storm > Ice > AirPockets > Turbulence`, ignoring `Clear` or `power < 0.15`).
fn dominant_contract_weather(cells: &[crate::snapshot::WeatherCell]) -> Option<WeatherKind> {
    let rank = |k: WeatherKind| match k {
        WeatherKind::Storm => 4,
        WeatherKind::Ice => 3,
        WeatherKind::AirPockets => 2,
        WeatherKind::Turbulence => 1,
        WeatherKind::Clear => 0,
    };
    cells
        .iter()
        .filter(|c| c.power >= 0.15 && c.kind != WeatherKind::Clear)
        .max_by_key(|c| rank(c.kind))
        .map(|c| c.kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::{ContractInfo, GameSnapshot, SeatRef};
    use crate::VoicePackId;

    fn make_snap(ts: u64, phase: FlightPhase, contract: Option<ContractInfo>) -> GameSnapshot {
        GameSnapshot {
            seq: ts / 100,
            world_epoch: 1,
            captured_at_ms: ts,
            phase,
            phase_start: 0.0,
            money: None,
            quota: None,
            quota_earned: None,
            flights_left: None,
            seats_taken: None,
            gate_open: None,
            contract,
            flight: Some(crate::snapshot::FlightTelemetry {
                x: Some(0.0),
                y: Some(0.0),
                alt: 0.0,
                heading: 0.0,
                ap_heading: None,
                ap_altitude: None,
                pitch: 0.0,
                roll: 0.0,
                speed: 0.0,
                vs: 0.0,
                throttle: 0.5,
                fuel: 1.0,
                hull: 100.0,
                turb: None,
                g_load: None,
                g_feel: None,
                ice_l: 0.0,
                ice_r: 0.0,
                yoke_x: None,
                yoke_y: None,
                dest_x: 120_000.0,
                weather: WeatherKind::Clear,
                weather_power: 0.0,
                off_route: 0.0,
                ap_trip_at: None,
                flags: crate::snapshot::FlightFlags::empty(),
            }),
            local_seat: SeatRef::PilotSeat,
            crew_count: 1,
            crews: Vec::new(),
            pax_telemetry_available: false,
            stations: crate::snapshot::StationMap::default(),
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
    fn takeoff_briefing_replaces_takeoff_started_and_lang_switch_clears_caption_pill() {
        let mut eng = CopilotEngine::new();
        let mut cfg = UserConfig::default();
        let contract = ContractInfo {
            biome: 4,
            distance_km: 120.0,
            danger: 2,
            seed: 42,
            is_night: false,
            ridge_x: None,
            ridge_alt: None,
            weather_cells: Vec::new(),
            waypoints: Vec::new(),
        };

        // Prime boarding -> takeoff transition.
        let _ = eng.process_event(
            SourceEvent::Snapshot(make_snap(1_000, FlightPhase::Boarding, Some(contract.clone()))),
            &cfg,
        );
        let out = eng.process_event(
            SourceEvent::Snapshot(make_snap(1_100, FlightPhase::Takeoff, Some(contract))),
            &cfg,
        );
        assert!(
            out.voices.iter().any(|v| v.clip_id == ClipId::TakeoffMapBriefing),
            "expected TakeoffMapBriefing, got {:?}",
            out.voices.iter().map(|v| v.clip_id).collect::<Vec<_>>()
        );
        assert!(
            !out.voices.iter().any(|v| v.clip_id == ClipId::TakeoffStarted),
            "TakeoffStarted should be suppressed when briefing emits"
        );
        assert!(eng.view_model().caption_pill.is_some());

        // Switching language must immediately clear any stale old-language caption pill.
        cfg.general.language = UiLanguage::EnUs;
        eng.apply_config(&cfg);
        assert!(eng.view_model().caption_pill.is_none());
    }

    #[test]
    fn missing_flight_frame_preserves_phase_edge_and_disconnect_clears_live_state() {
        let mut eng = CopilotEngine::new();
        let cfg = UserConfig::default();
        let contract = ContractInfo {
            biome: 4,
            distance_km: 120.0,
            danger: 2,
            seed: 9,
            is_night: false,
            ridge_x: None,
            ridge_alt: None,
            weather_cells: Vec::new(),
            waypoints: Vec::new(),
        };

        // Prime Boarding, drop a flight=None Takeoff frame, then restore flight on next Takeoff frame.
        let _ = eng.process_event(
            SourceEvent::Snapshot(make_snap(1_000, FlightPhase::Boarding, Some(contract.clone()))),
            &cfg,
        );
        let mut missing_flight = make_snap(1_100, FlightPhase::Takeoff, Some(contract.clone()));
        missing_flight.flight = None;
        let _ = eng.process_event(SourceEvent::Snapshot(missing_flight), &cfg);
        let out = eng.process_event(
            SourceEvent::Snapshot(make_snap(1_200, FlightPhase::Takeoff, Some(contract))),
            &cfg,
        );
        assert!(
            out.voices.iter().any(|v| v.clip_id == ClipId::TakeoffMapBriefing),
            "Takeoff transition must survive a missing Plane frame"
        );
        assert!(eng.view_model().caption_pill.is_some());

        // Disconnect clears transient live state and interrupts audio.
        let disc = eng.process_event(
            SourceEvent::AttachStatus(AttachStatus::Disconnected {
                reason: "process exited".into(),
            }),
            &cfg,
        );
        assert_eq!(disc.clear_audio_queue, Some(true));
        let vm = eng.view_model();
        assert!(vm.active_alerts.is_empty());
        assert!(vm.caption_pill.is_none());
        assert!(vm.telemetry.is_none());
        assert_eq!(vm.role, RoleMode::Standby);
        assert!(!vm.standby_p0_wakeup);
    }

    #[test]
    fn sanitized_preserves_last_zh_voice_pack_across_language_round_trip() {
        let mut cfg = UserConfig::default();
        cfg.audio.voice_pack = VoicePackId::MemeCopilot;
        let cfg = cfg.sanitized();
        assert_eq!(cfg.audio.last_zh_pack, Some(VoicePackId::MemeCopilot));

        let mut en_cfg = cfg.clone();
        en_cfg.general.language = UiLanguage::EnUs;
        let en_cfg = en_cfg.sanitized();
        assert_eq!(en_cfg.audio.voice_pack, VoicePackId::ProNavEn);
        assert_eq!(en_cfg.audio.last_zh_pack, Some(VoicePackId::MemeCopilot));
    }

    #[test]
    fn view_model_map_fills_from_contract_and_falls_back_to_flight() {
        let mut eng = CopilotEngine::new();
        let cfg = UserConfig::default();
        assert_eq!(eng.view_model().map, None);

        // Lobby with neither contract nor flight => None.
        let mut lobby = make_snap(1_000, FlightPhase::Lobby, None);
        lobby.flight = None;
        let _ = eng.process_event(SourceEvent::Snapshot(lobby), &cfg);
        assert_eq!(eng.view_model().map, None);

        // Boarding with contract => populated from contract.
        let contract = ContractInfo {
            biome: 3,
            distance_km: 42.5,
            danger: 2,
            seed: 7,
            is_night: true,
            ridge_x: Some(15_000.0),
            ridge_alt: Some(800.0),
            weather_cells: vec![crate::snapshot::WeatherCell {
                x: 20_000.0,
                y: 100.0,
                radius: 3_000.0,
                kind: WeatherKind::Storm,
                power: 0.7,
            }],
            waypoints: vec![crate::snapshot::Waypoint {
                x: 10_000.0,
                y: 200.0,
                alt: Some(700.0),
            }],
        };
        let mut boarding = make_snap(1_100, FlightPhase::Boarding, Some(contract));
        if let Some(f) = boarding.flight.as_mut() {
            f.x = Some(1234.0);
            f.y = Some(56.0);
            f.dest_x = 42_500.0;
        }
        let _ = eng.process_event(SourceEvent::Snapshot(boarding), &cfg);
        let map = eng
            .view_model()
            .map
            .expect("map should be populated in boarding with contract");
        assert_eq!(map.aircraft_x, Some(1234.0));
        assert_eq!(map.aircraft_y, Some(56.0));
        assert_eq!(map.dest_x, 42_500.0);
        assert_eq!(map.distance_km, 42.5);
        assert_eq!(map.biome, 3);
        assert_eq!(map.danger, 2);
        assert!(map.is_night);
        assert_eq!(map.ridge_x, Some(15_000.0));
        assert_eq!(map.ridge_alt, Some(800.0));
        assert_eq!(map.waypoints.len(), 1);
        assert_eq!(map.weather_cells.len(), 1);

        // Flight without contract still yields a map with fallbacks.
        let mut flight_only = make_snap(1_500, FlightPhase::Cruise, None);
        if let Some(f) = flight_only.flight.as_mut() {
            f.x = Some(500.0);
            f.y = Some(20.0);
            f.dest_x = 80_000.0;
        }
        let _ = eng.process_event(SourceEvent::Snapshot(flight_only), &cfg);
        let map = eng
            .view_model()
            .map
            .expect("map should be populated for flight without contract");
        assert_eq!(map.aircraft_x, Some(500.0));
        assert_eq!(map.aircraft_y, Some(20.0));
        assert_eq!(map.dest_x, 80_000.0);
        assert!(!map.has_contract);
        assert_eq!(map.biome, 0);
        assert_eq!(map.danger, 0);
        assert!(!map.is_night);
        assert_eq!(map.ridge_x, None);
        assert_eq!(map.ridge_alt, None);
        assert!(map.waypoints.is_empty());
        assert!(map.weather_cells.is_empty());

        // Returning to lobby with neither contract nor flight clears the map.
        let mut back = make_snap(2_000, FlightPhase::Lobby, None);
        back.flight = None;
        let _ = eng.process_event(SourceEvent::Snapshot(back), &cfg);
        assert_eq!(eng.view_model().map, None);

        // Lobby with stale contract/flight still returns None (no fake briefing).
        let mut lobby_stale = make_snap(2_500, FlightPhase::Lobby, None);
        lobby_stale.contract = Some(ContractInfo {
            biome: 2,
            distance_km: 42.5,
            danger: 3,
            seed: 9,
            is_night: false,
            ridge_x: None,
            ridge_alt: None,
            waypoints: Vec::new(),
            weather_cells: Vec::new(),
        });
        let _ = eng.process_event(SourceEvent::Snapshot(lobby_stale), &cfg);
        assert_eq!(eng.view_model().map, None);

        // Results and GameOver phases also clear the map so old pre-flight briefings vanish.
        for end_phase in [FlightPhase::Results, FlightPhase::GameOver] {
            let mut end_snap = make_snap(3_000, end_phase, None);
            end_snap.contract = Some(ContractInfo {
                biome: 2,
                distance_km: 42.5,
                danger: 3,
                seed: 9,
                is_night: false,
                ridge_x: None,
                ridge_alt: None,
                waypoints: Vec::new(),
                weather_cells: Vec::new(),
            });
            let _ = eng.process_event(SourceEvent::Snapshot(end_snap), &cfg);
            assert_eq!(eng.view_model().map, None, "{end_phase:?} must clear map");
        }
    }
}
