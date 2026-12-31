#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cli;
mod config_store;
mod diagnostics;
mod mobile;
mod paths;
mod shell;
mod startup;
mod ui;
mod win32;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use clap::Parser;
use crossbeam_channel::{after, bounded, never, Receiver, Sender};
use tj_audio::{AudioCommand, NullVoiceOutput, RodioVoiceOutput, VoiceOutput};
use tj_core::{
    AppCommand, AttachStatus, ChecklistDots, CopilotEngine, EngineDiagnostics, FlightPhase,
    NavDisplayMode, NavViewModel, ReplayController, ReplaySpeed, RoleMode, SessionMode,
    SnapLogReplaySource, SnapshotSource, SourceEvent, UiViewModel,
};

use crate::cli::{attach_parent_console_if_cli, CliArgs};
use crate::config_store::{
    apply_engine_config, AppConfigStore, LatestEngineConfig,
};
use crate::mobile::MobileServerHandle;
use crate::paths::AppPaths;
use crate::shell::{ShellAction, ShellCommand, ShellHandle, SingleInstanceGuard};
use crate::ui::mode_chooser::plan_startup;
use crate::ui::{make_ui_notify_channel, AppUiWake, ApbuFirstOfficerApp};
use crate::win32::{show_error_message_box, HudHwnd};

fn initial_view_model(cfg: &tj_core::UserConfig) -> UiViewModel {
    UiViewModel {
        updated_at_ms: 0,
        attach_status: AttachStatus::Searching,
        replay: None,
        role: RoleMode::Standby,
        session: SessionMode::Solo,
        crew_count: 1,
        phase: FlightPhase::Lobby,
        guidance_tier: cfg.audio.tier,
        active_voice_pack: cfg.audio.voice_pack,
        muted: cfg.audio.muted,
        nav: NavViewModel::default(),
        telemetry: None,
        checklist: ChecklistDots::default(),
        active_alerts: Vec::new(),
        caption_pill: None,
        map: None,
        standby_p0_wakeup: false,
        diagnostics: EngineDiagnostics::default(),
    }
}

fn main() {
    attach_parent_console_if_cli();
    let args = CliArgs::parse();
    let is_replay = args.replay.is_some();

    // 1. Single-instance guard (replay uses a separate mutex so QA can compare side-by-side).
    let _instance_guard = match SingleInstanceGuard::acquire(is_replay) {
        Some(g) => g,
        None => return,
    };

    // 2. Resolve paths & initialize rolling daily logs (max 5 files) + panic hook.
    let paths = AppPaths::resolve();
    paths.ensure_dirs();
    let _log_guard = diagnostics::init_logging(&paths.log_dir).ok();
    if let Some(msg) = &paths.portable_fallback_warning {
        tracing::warn!("{msg}");
    }
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        portable = paths.portable,
        replay = is_replay,
        "APBU First Officer starting"
    );

    // 3. Load config (skip corrupt-file backup rename in --replay mode to stay strictly read-only).
    let mut initial_cfg = crate::config_store::load_config_with_backup(&paths.config_file, !is_replay);
    let startup_lang = initial_cfg.general.language;
    // `--reset-hud` must survive restarts, not just this session: remember whether the loaded
    // config actually differed from the top-center default before overriding it in memory.
    let reset_hud_needs_persist = args.reset_hud
        && (initial_cfg.hud.anchor != tj_core::HudAnchor::TopCenter
            || initial_cfg.hud.pos_x != 0
            || initial_cfg.hud.pos_y != 0
            || !initial_cfg.hud.visible);
    if args.reset_hud {
        initial_cfg.hud.anchor = tj_core::HudAnchor::TopCenter;
        initial_cfg.hud.pos_x = 0;
        initial_cfg.hud.pos_y = 0;
        initial_cfg.hud.visible = true;
    }
    // Replay mode is strictly side-effect free: never touch the HKCU Run key from QA replays.
    if !is_replay {
        startup::sync_path_if_enabled(initial_cfg.general.launch_on_startup);
    }

    // 4. Shared shutdown flag & channels.
    let stop_flag = Arc::new(AtomicBool::new(false));
    let (source_tx, source_rx) = bounded::<SourceEvent>(64);
    let (engine_cmd_tx, engine_cmd_rx) = bounded::<AppCommand>(32);
    let (shell_action_tx, shell_action_rx) = bounded::<ShellAction>(8);
    let (notify_tx, notify_rx) = make_ui_notify_channel();

    // 5. T3: Audio thread (or NullVoiceOutput when --no-audio).
    let audio: Arc<dyn VoiceOutput> = if args.no_audio {
        tracing::info!("--no-audio enabled; using NullVoiceOutput");
        Arc::new(NullVoiceOutput)
    } else {
        let audio_cfg = tj_audio::AudioConfig {
            assets_root: paths.assets_root.clone(),
            initial_pack: initial_cfg.audio.voice_pack,
            volume: initial_cfg.audio.volume,
            muted: initial_cfg.audio.muted,
            earcon_enabled: initial_cfg.audio.earcon_enabled,
            mic_broadcast_device: initial_cfg.audio.mic_broadcast_device.clone(),
            mic_broadcast_volume: initial_cfg.audio.mic_broadcast_volume,
        };
        Arc::new(RodioVoiceOutput::spawn(audio_cfg))
    };

    // 6. Single-writer AppConfigStore shared by T4 (UI) and T5 (Win32 Shell).
    let store = AppConfigStore::new(
        paths.config_file.clone(),
        initial_cfg.clone(),
        engine_cmd_tx.clone(),
        Arc::clone(&audio),
        !is_replay,
    );
    if reset_hud_needs_persist && !is_replay {
        // Persist the reset (anchor/pos/visible) once so the next normal launch starts at
        // top-center instead of snapping back to the old custom position.
        store.reset_hud_pos();
    }
    let engine_cfg_slot = store.engine_config_slot();

    // Startup window/mode plan: first-run onboarding, mode chooser, or direct --mode entry.
    let startup_plan = plan_startup(
        is_replay,
        args.silent,
        initial_cfg.onboarding_completed,
        initial_cfg.general.open_settings_on_start,
        args.mode.map(NavDisplayMode::from),
    );
    store.set_nav_display_mode(startup_plan.initial_mode);

    // 7. Shared UI wake state.
    let settings_open = Arc::new(AtomicBool::new(startup_plan.open_settings));
    let onboarding_open = Arc::new(AtomicBool::new(startup_plan.open_onboarding));
    let mode_chooser_open = Arc::new(AtomicBool::new(startup_plan.open_mode_chooser));
    let hwnd = Arc::new(HudHwnd::new());
    let wake = AppUiWake::new(
        Arc::clone(&hwnd),
        notify_tx,
        Arc::clone(&settings_open),
        Arc::clone(&onboarding_open),
        Arc::clone(&mode_chooser_open),
    );
    store.attach_ui_sink(Arc::new(wake.clone()));

    // 8. T5: Win32 Shell thread (blocking GetMessageW pump owning tray-icon + global-hotkey).
    // Skip global hotkey registration in --replay mode so side-by-side QA never steals live hotkeys.
    let shell = ShellHandle::spawn(store.clone(), shell_action_tx, !is_replay);
    store.attach_shell_sink(Arc::new(shell.clone()));

    // 9. Shared UiViewModel.
    let view_model = Arc::new(RwLock::new(initial_view_model(&initial_cfg)));

    // 10. T1: Telemetry Source thread (SnapLogReplaySource or LiveMemorySource).
    let clamped_speed = args
        .speed
        .clamp(tj_core::REPLAY_MIN_SPEED, tj_core::REPLAY_MAX_SPEED);
    let replay_controller = if is_replay {
        Some(Arc::new(ReplayController::new(clamped_speed)))
    } else {
        None
    };

    let t1_stop = Arc::clone(&stop_flag);
    let t1_cache_dir = paths.cache_dir.clone();
    let t1_replay_path = args.replay.clone();
    let t1_start_sec = args.start_sec;
    let t1_speed = clamped_speed;
    let t1_role: tj_core::ReplayRoleOverride = args.role.into();
    let t1_ctrl = replay_controller.clone();
    let t1_handle = thread::Builder::new()
        .name("tj-source".to_string())
        .spawn(move || {
            run_source_thread(
                t1_replay_path,
                t1_start_sec,
                t1_speed,
                t1_role,
                t1_ctrl,
                t1_cache_dir,
                t1_stop,
                source_tx,
            );
        })
        .expect("failed to spawn T1 source thread");

    // 11. T2: Copilot Engine thread.
    let t2_vm = Arc::clone(&view_model);
    let t2_audio = Arc::clone(&audio);
    let t2_shell = shell.clone();
    let t2_wake = wake.clone();
    let t2_stop = Arc::clone(&stop_flag);
    let t2_cfg = initial_cfg.clone();
    let t2_ctrl = replay_controller;
    let t2_latest_cfg = engine_cfg_slot;
    let t2_handle = thread::Builder::new()
        .name("tj-engine".to_string())
        .spawn(move || {
            run_engine_thread(
                t2_cfg,
                t2_latest_cfg,
                source_rx,
                engine_cmd_rx,
                t2_vm,
                t2_audio,
                t2_shell,
                t2_wake,
                t2_ctrl,
                t2_stop,
            );
        })
        .expect("failed to spawn T2 engine thread");

    // Shared mobile LAN server slot (T6): started/stopped by the T4 UI mode machine and
    // shut down explicitly between T5 shell and the config store in `run_graceful_shutdown`.
    let mobile_server_slot: Arc<Mutex<Option<MobileServerHandle>>> = Arc::new(Mutex::new(None));

    // Shared shutdown closure invoked strictly in order per cross_audit.md §4.5.
    let shutdown_handles = Arc::new(std::sync::Mutex::new(Some((
        t1_handle,
        t2_handle,
        store.clone(),
        shell.clone(),
        Arc::clone(&mobile_server_slot),
        Arc::clone(&audio),
        engine_cmd_tx.clone(),
        Arc::clone(&stop_flag),
    ))));
    let on_shutdown = {
        let holder = Arc::clone(&shutdown_handles);
        Box::new(move || {
            run_graceful_shutdown(&holder);
        })
    };

    // 12. T4: eframe glow UI thread (Root HUD = ONLY transparent window).
    let native_options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        hardware_acceleration: eframe::HardwareAcceleration::Preferred,
        depth_buffer: 0,
        stencil_buffer: 0,
        viewport: egui::ViewportBuilder::default()
            .with_title("APBU First Officer HUD")
            .with_inner_size([ui::hud::HUD_CANVAS_W, ui::hud::HUD_CANVAS_H])
            .with_transparent(true)
            .with_decorations(false)
            .with_has_shadow(false)
            .with_always_on_top()
            .with_taskbar(false)
            .with_active(false),
        ..Default::default()
    };

    let app_result = eframe::run_native(
        "APBU First Officer",
        native_options,
        Box::new(move |cc| {
            Ok(Box::new(ApbuFirstOfficerApp::new(
                cc,
                store,
                view_model,
                audio,
                shell,
                engine_cmd_tx,
                shell_action_rx,
                notify_rx,
                paths,
                hwnd,
                wake,
                settings_open,
                onboarding_open,
                mode_chooser_open,
                mobile_server_slot,
                is_replay,
                on_shutdown,
            )))
        }),
    );

    // Ensure shutdown runs even if eframe exited abnormally.
    run_graceful_shutdown(&shutdown_handles);

    if let Err(err) = app_result {
        tracing::error!(%err, "eframe::run_native failed");
        let (title, body) = if startup_lang.is_en() {
            (
                "APBU First Officer Failed to Start",
                format!("Graphics init failed (OpenGL 2.0+ required — update GPU drivers):\n\n{err}"),
            )
        } else {
            (
                "APBU First Officer 启动失败",
                format!("图形界面初始化失败（请确认显卡支持 OpenGL 2.0+ 并更新驱动）：\n\n{err}"),
            )
        };
        show_error_message_box(title, &body);
    }
}

#[allow(clippy::too_many_arguments)]
fn run_source_thread(
    replay_path: Option<std::path::PathBuf>,
    start_sec: f32,
    speed: f32,
    role_override: tj_core::ReplayRoleOverride,
    replay_ctrl: Option<Arc<ReplayController>>,
    cache_dir: std::path::PathBuf,
    stop_flag: Arc<AtomicBool>,
    source_tx: Sender<SourceEvent>,
) {
    let mut source: Box<dyn SnapshotSource> = if let Some(path) = replay_path {
        let ctrl = replay_ctrl.unwrap_or_else(|| Arc::new(ReplayController::new(speed)));
        match SnapLogReplaySource::new(
            &path,
            start_sec,
            ReplaySpeed::Realtime(speed),
            role_override,
            ctrl,
            Arc::clone(&stop_flag),
        ) {
            Ok(s) => Box::new(s),
            Err(err) => {
                tracing::error!(path = %path.display(), %err, "failed to open replay log");
                let _ = source_tx.try_send(SourceEvent::AttachStatus(AttachStatus::Disconnected {
                    reason: format!("REPLAY_OPEN_FAILED:{err}"),
                }));
                return;
            }
        }
    } else {
        Box::new(tj_reader::LiveMemorySource::new(
            cache_dir,
            Arc::clone(&stop_flag),
        ))
    };

    'outer: while !stop_flag.load(Ordering::Relaxed) {
        let Some(ev) = source.next_event() else {
            break;
        };
        let mut pending = ev;
        loop {
            match source_tx.send_timeout(pending, Duration::from_millis(25)) {
                Ok(()) => break,
                Err(crossbeam_channel::SendTimeoutError::Timeout(ev_back)) => {
                    if stop_flag.load(Ordering::Relaxed) {
                        break 'outer;
                    }
                    pending = ev_back;
                }
                Err(crossbeam_channel::SendTimeoutError::Disconnected(_)) => break 'outer,
            }
        }
    }
    tracing::info!("T1 source thread exited");
}

#[allow(clippy::too_many_arguments)]
fn run_engine_thread(
    mut cfg: tj_core::UserConfig,
    latest_cfg: LatestEngineConfig,
    source_rx: Receiver<SourceEvent>,
    cmd_rx: Receiver<AppCommand>,
    view_model: Arc<RwLock<UiViewModel>>,
    audio: Arc<dyn VoiceOutput>,
    shell: ShellHandle,
    wake: AppUiWake,
    mut replay_ctrl: Option<Arc<ReplayController>>,
    stop_flag: Arc<AtomicBool>,
) {
    let mut engine = CopilotEngine::new();
    let mut last_tray_sync = Instant::now() - Duration::from_secs(10);
    let mut prev_p0_wake = false;
    let mut prev_role = RoleMode::Standby;
    let mut source_done = false;
    let mut last_replay_status: Option<tj_core::ReplayViewStatus> = None;
    // Highest config revision applied to the engine. Both the bounded command queue and the
    // latest-slot carry a revision, so an older queued ApplyConfig can never roll back a newer one.
    let mut applied_rev: u64 = 0;

    while !stop_flag.load(Ordering::Relaxed) {
        let mut dirty = false;
        let mut force_tray_sync = false;

        // Config updates deferred by AppConfigStore when the bounded command channel was full.
        if let Some((revision, new_cfg)) = latest_cfg
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            if apply_engine_config(&mut applied_rev, revision, new_cfg, &mut cfg) {
                engine.apply_config(&cfg);
                dirty = true;
                force_tray_sync = true;
            }
        }

        // Replay EOF parks the source thread without emitting snapshots; poll the controller here
        // so `ReplayViewStatus::finished` (and pause/speed changes) still reach the settings UI.
        if let Some(ctrl) = &replay_ctrl {
            let status = ctrl.view_status();
            if last_replay_status != Some(status) {
                last_replay_status = Some(status);
                engine.set_replay_status(Some(status));
                dirty = true;
            }
        }

        if source_done {
            match cmd_rx.recv_timeout(Duration::from_millis(100)) {
                Ok(AppCommand::ApplyConfig { config, revision }) => {
                    if apply_engine_config(&mut applied_rev, revision, config, &mut cfg) {
                        engine.apply_config(&cfg);
                        dirty = true;
                        force_tray_sync = true;
                    }
                }
                Ok(AppCommand::ReplayControl(rc)) => {
                    if let Some(ctrl) = &replay_ctrl {
                        ctrl.apply_command(rc);
                        engine.set_replay_status(Some(ctrl.view_status()));
                        dirty = true;
                    }
                }
                Ok(AppCommand::ResetFlightState) => {
                    engine.reset_flight();
                    audio.send_command(AudioCommand::ClearQueue { interrupt_current: false });
                    dirty = true;
                }
                Ok(AppCommand::Shutdown) | Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
                Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
            }
        } else if !dirty {
            // A loop-top refresh (newer config or replay status change) is already pending:
            // skip waiting in `select!` so it reaches the view model immediately instead of
            // sitting through another wait first.
            //
            // Replay-only wake-up: once T1 parks at EOF there are no more source events, so
            // without this 200 ms tick T2 would stay parked in `select!` and never poll
            // `ctrl.view_status()` to publish `finished = true` (the "回放结束" UI state).
            let replay_tick = if replay_ctrl.is_some() {
                after(Duration::from_millis(200))
            } else {
                never::<Instant>()
            };
            crossbeam_channel::select! {
                recv(replay_tick) -> _ => {}
                recv(cmd_rx) -> msg => {
                    match msg {
                        Ok(AppCommand::ApplyConfig { config, revision }) => {
                            if apply_engine_config(&mut applied_rev, revision, config, &mut cfg) {
                                engine.apply_config(&cfg);
                                dirty = true;
                                force_tray_sync = true;
                            }
                        }
                        Ok(AppCommand::ReplayControl(rc)) => {
                            if let Some(ctrl) = &replay_ctrl {
                                ctrl.apply_command(rc);
                                engine.set_replay_status(Some(ctrl.view_status()));
                                dirty = true;
                            }
                        }
                        Ok(AppCommand::ResetFlightState) => {
                            engine.reset_flight();
                            audio.send_command(AudioCommand::ClearQueue { interrupt_current: false });
                            dirty = true;
                        }
                        Ok(AppCommand::Shutdown) | Err(_) => break,
                    }
                }
                recv(source_rx) -> msg => {
                    match msg {
                        Ok(ev) => {
                            if let SourceEvent::AttachStatus(AttachStatus::Disconnected {
                                reason,
                            }) = &ev
                            {
                                if reason.starts_with("REPLAY_OPEN_FAILED:") {
                                    replay_ctrl = None;
                                    last_replay_status = None;
                                    engine.set_replay_status(None);
                                }
                            }
                            if let Some(ctrl) = &replay_ctrl {
                                engine.set_replay_status(Some(ctrl.view_status()));
                                engine.set_garbage_counts(
                                    ctrl.garbage_hazards_filtered(),
                                    ctrl.garbage_stations_filtered(),
                                );
                            }
                            let threat_vel_mps = match &ev {
                                SourceEvent::Snapshot(s) => s.threat.map(|t| {
                                    (t.vel[0] * t.vel[0] + t.vel[1] * t.vel[1] + t.vel[2] * t.vel[2])
                                        .sqrt()
                                }),
                                _ => None,
                            };
                            let step = engine.process_event(ev, &cfg);
                            for dom_ev in engine.last_domain_events() {
                                match dom_ev {
                                    tj_core::DomainEvent::ThreatDetected {
                                        kind,
                                        dist_m,
                                        rel_bearing_deg,
                                        delta_alt_m,
                                    } => {
                                        tracing::info!(
                                            threat_kind = ?kind,
                                            vel_mps = threat_vel_mps.unwrap_or(-1.0),
                                            dist_m,
                                            rel_bearing_deg,
                                            delta_alt_m,
                                            "threat detected"
                                        );
                                    }
                                    tj_core::DomainEvent::BreachDetected {
                                        slot,
                                        win_broken_mask,
                                    } => {
                                        tracing::info!(?slot, win_broken_mask, "breach detected");
                                    }
                                    tj_core::DomainEvent::BreachCleared => {
                                        tracing::info!("breach cleared");
                                    }
                                    _ => {}
                                }
                            }
                            if let Some(interrupt) = step.clear_audio_queue {
                                audio.send_command(AudioCommand::ClearQueue {
                                    interrupt_current: interrupt,
                                });
                            }
                            for voice_req in step.voices {
                                tracing::info!(
                                    clip = voice_req.clip_id.as_str(),
                                    priority = ?voice_req.priority,
                                    caption = %voice_req.caption,
                                    "voice request emitted"
                                );
                                audio.enqueue(voice_req);
                            }
                            dirty = true;
                        }
                        Err(_) => {
                            source_done = true;
                        }
                    }
                }
                default(Duration::from_millis(100)) => {}
            }
        }

        if dirty {
            let vm = engine.view_model();
            let role_entered = vm.role != prev_role && vm.role != RoleMode::Standby;
            let p0_wake_rising = vm.standby_p0_wakeup && !prev_p0_wake;
            prev_role = vm.role;
            prev_p0_wake = vm.standby_p0_wakeup;

            *view_model.write().unwrap_or_else(|e| e.into_inner()) = vm.clone();

            if force_tray_sync
                || last_tray_sync.elapsed() >= Duration::from_millis(250)
                || role_entered
                || p0_wake_rising
            {
                last_tray_sync = Instant::now();
                shell.send_command(ShellCommand::SyncStatus {
                    attach: vm.attach_status.clone(),
                    role: vm.role,
                    session: vm.session,
                    crew_count: vm.crew_count,
                    phase: vm.phase,
                    muted: vm.muted,
                });
            }

            if p0_wake_rising || role_entered {
                wake.wake_root_no_activate();
            } else if wake.should_wake_for_engine() {
                wake.request_repaint_root();
            }
        }
    }
    tracing::info!("T2 engine thread exited");
}

#[allow(clippy::type_complexity)]
fn run_graceful_shutdown(
    holder: &Arc<
        std::sync::Mutex<
            Option<(
                JoinHandle<()>,
                JoinHandle<()>,
                AppConfigStore,
                ShellHandle,
                Arc<Mutex<Option<MobileServerHandle>>>,
                Arc<dyn VoiceOutput>,
                Sender<AppCommand>,
                Arc<AtomicBool>,
            )>,
        >,
    >,
) {
    let taken = holder.lock().unwrap_or_else(|e| e.into_inner()).take();
    let Some((t1, t2, store, shell, mobile_server, audio, engine_tx, stop_flag)) = taken else {
        return;
    };
    tracing::info!("beginning graceful 6-thread shutdown");

    // 1. Signal stop_flag (< 25ms unblock of T1).
    stop_flag.store(true, Ordering::SeqCst);
    // 2. Post WM_QUIT to T5 & join BEFORE stopping config saver so T5 cannot mutate after shutdown.
    shell.shutdown();
    // 3. T6: Stop mobile LAN server (release port, clear remote audio sink & local suppression)
    //    while T3 is still alive to receive the audio commands.
    if let Some(handle) = mobile_server
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
    {
        handle.shutdown();
    }
    // 4. Flush pending config writes atomically & stop saver thread.
    store.shutdown();
    // 5. Send Shutdown to T2 & T3 (WASAPI COM cleanup).
    let _ = engine_tx.try_send(AppCommand::Shutdown);
    audio.shutdown();
    // 6. Join T1 & T2 cleanly.
    let _ = t1.join();
    let _ = t2.join();
    tracing::info!("graceful shutdown complete");
}
