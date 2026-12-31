pub mod hotkeys;
pub mod single_instance;
pub mod tray;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use crossbeam_channel::{bounded, Receiver, Sender};
use global_hotkey::GlobalHotKeyEvent;
use tj_core::{AttachStatus, FlightPhase, NavDisplayMode, RoleMode, SessionMode, UserConfig};
use tray_icon::menu::MenuEvent;
use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, PostThreadMessageW, TranslateMessage, MSG, WM_APP, WM_QUIT,
};

use crate::config_store::{AppConfigStore, ShellSyncSink, UiNotify};
use crate::mobile::MobileConnectionState;

pub use hotkeys::{HotkeyAction, HotkeyConflict, HotkeyRegStatus, HotkeyRegistry};
pub use single_instance::{register_activate_message, SingleInstanceGuard};
pub use tray::{TrayAction, TrayController};

const WM_APP_SHELL_CMD: u32 = WM_APP + 0x42;

/// Events sent into the `T5` Win32 Shell thread.
#[derive(Debug, Clone)]
pub enum ShellCommand {
    SyncConfig(UserConfig),
    SyncStatus {
        attach: AttachStatus,
        role: RoleMode,
        session: SessionMode,
        crew_count: u8,
        phase: FlightPhase,
        muted: bool,
    },
    SyncMobileState {
        mode: NavDisplayMode,
        connection: MobileConnectionState,
    },
    ApplyHotkeys(UserConfig),
    SuspendAllHotkeys,
    ResumeAllHotkeys,
}

/// Callbacks emitted by `T5` back to the app (diagnostics export / quit).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellAction {
    ExportDiagnostics,
    RequestQuit,
}

struct ShellSharedState {
    hotkey_statuses: HashMap<HotkeyAction, HotkeyRegStatus>,
    action_tx: Sender<ShellAction>,
}

/// Thread handle and command sender for the dedicated `T5` Win32 Shell thread.
#[derive(Clone)]
pub struct ShellHandle {
    cmd_tx: Sender<ShellCommand>,
    thread_id: Arc<Mutex<u32>>,
    shared: Arc<Mutex<ShellSharedState>>,
    join_handle: Arc<Mutex<Option<JoinHandle<()>>>>,
    enable_hotkeys: bool,
}

impl ShellHandle {
    /// Spawns `T5` with its own blocking `GetMessageW` pump (`0%` idle CPU) owning both
    /// `tray-icon` and `global-hotkey` (unless `enable_hotkeys` is false, e.g. `--replay` mode).
    pub fn spawn(store: AppConfigStore, action_tx: Sender<ShellAction>, enable_hotkeys: bool) -> Self {
        let (cmd_tx, cmd_rx) = bounded::<ShellCommand>(64);
        let (tid_tx, tid_rx) = bounded::<u32>(1);
        let thread_id = Arc::new(Mutex::new(0u32));
        let initial_statuses = if enable_hotkeys {
            HashMap::new()
        } else {
            disabled_replay_statuses()
        };
        let shared = Arc::new(Mutex::new(ShellSharedState {
            hotkey_statuses: initial_statuses,
            action_tx,
        }));

        let tid_bg = Arc::clone(&thread_id);
        let shared_bg = Arc::clone(&shared);
        let join = thread::Builder::new()
            .name("tj-shell".to_string())
            .spawn(move || {
                run_shell_thread(store, cmd_rx, tid_tx, tid_bg, shared_bg, enable_hotkeys);
            })
            .expect("failed to spawn tj-shell thread");

        let _ = tid_rx.recv_timeout(std::time::Duration::from_secs(2));

        Self {
            cmd_tx,
            thread_id,
            shared,
            join_handle: Arc::new(Mutex::new(Some(join))),
            enable_hotkeys,
        }
    }

    pub fn send_command(&self, cmd: ShellCommand) {
        let clears_hotkey_statuses = self.enable_hotkeys
            && matches!(
                cmd,
                ShellCommand::ApplyHotkeys(_) | ShellCommand::ResumeAllHotkeys
            );
        if clears_hotkey_statuses {
            // Hold `shared` across the non-blocking `try_send` so T5 cannot finish registering
            // and populate new statuses before T4 clears the map.
            let mut shared = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            match self.cmd_tx.try_send(cmd) {
                Ok(()) => shared.hotkey_statuses.clear(),
                Err(err) => {
                    tracing::warn!(%err, "dropped ShellCommand (T5 command channel full or closed)");
                }
            }
        } else if let Err(err) = self.cmd_tx.try_send(cmd) {
            tracing::warn!(%err, "dropped ShellCommand (T5 command channel full or closed)");
        }
        let tid = *self.thread_id.lock().unwrap_or_else(|e| e.into_inner());
        if tid != 0 {
            unsafe {
                let _ = PostThreadMessageW(tid, WM_APP_SHELL_CMD, WPARAM(0), LPARAM(0));
            }
        }
    }

    pub fn hotkey_statuses(&self) -> HashMap<HotkeyAction, HotkeyRegStatus> {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .hotkey_statuses
            .clone()
    }

    /// Posts `WM_QUIT` to `T5` and joins it so tray icons and global hotkeys tear down cleanly
    /// with zero ghost tray icon residue.
    pub fn shutdown(&self) {
        let tid = *self.thread_id.lock().unwrap_or_else(|e| e.into_inner());
        if tid != 0 {
            unsafe {
                let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(handle) = self
            .join_handle
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            let _ = handle.join();
        }
    }
}

impl ShellSyncSink for ShellHandle {
    fn sync_config(&self, cfg: &UserConfig) {
        self.send_command(ShellCommand::SyncConfig(cfg.clone()));
    }

    fn apply_hotkeys(&self, cfg: &UserConfig) {
        self.send_command(ShellCommand::ApplyHotkeys(cfg.clone()));
    }
}

fn disabled_replay_statuses() -> HashMap<HotkeyAction, HotkeyRegStatus> {
    HotkeyAction::ALL
        .into_iter()
        .map(|a| (a, HotkeyRegStatus::DisabledReplay))
        .collect()
}

enum InternalEvent {
    Menu(tray_icon::menu::MenuId),
    TrayClick,
    TrayDoubleClick,
    Hotkey(u32),
}

fn run_shell_thread(
    store: AppConfigStore,
    cmd_rx: Receiver<ShellCommand>,
    tid_tx: Sender<u32>,
    tid_slot: Arc<Mutex<u32>>,
    shared: Arc<Mutex<ShellSharedState>>,
    enable_hotkeys: bool,
) {
    let tid = unsafe { GetCurrentThreadId() };
    *tid_slot.lock().unwrap_or_else(|e| e.into_inner()) = tid;
    // Publish thread_id BEFORE tray/hotkey init so slow startup never blocks shutdown.
    let _ = tid_tx.send(tid);
    let activate_msg = register_activate_message();

    let (ev_tx, ev_rx) = bounded::<InternalEvent>(64);

    // Bridge tray/menu/hotkey global callbacks into our thread-affine pump.
    let ev_menu = ev_tx.clone();
    MenuEvent::set_event_handler(Some(move |ev: MenuEvent| {
        let _ = ev_menu.try_send(InternalEvent::Menu(ev.id));
        unsafe {
            let _ = PostThreadMessageW(tid, WM_APP_SHELL_CMD, WPARAM(0), LPARAM(0));
        }
    }));

    let ev_tray = ev_tx.clone();
    TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| match ev {
        TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } => {
            let _ = ev_tray.try_send(InternalEvent::TrayClick);
            unsafe {
                let _ = PostThreadMessageW(tid, WM_APP_SHELL_CMD, WPARAM(0), LPARAM(0));
            }
        }
        TrayIconEvent::DoubleClick {
            button: MouseButton::Left,
            ..
        } => {
            let _ = ev_tray.try_send(InternalEvent::TrayDoubleClick);
            unsafe {
                let _ = PostThreadMessageW(tid, WM_APP_SHELL_CMD, WPARAM(0), LPARAM(0));
            }
        }
        _ => {}
    }));

    if enable_hotkeys {
        let ev_hk = ev_tx;
        GlobalHotKeyEvent::set_event_handler(Some(move |ev: GlobalHotKeyEvent| {
            if ev.state == global_hotkey::HotKeyState::Pressed {
                let _ = ev_hk.try_send(InternalEvent::Hotkey(ev.id));
                unsafe {
                    let _ = PostThreadMessageW(tid, WM_APP_SHELL_CMD, WPARAM(0), LPARAM(0));
                }
            }
        }));
    }

    let initial_cfg = store.snapshot();
    let tray = match TrayController::build(
        &initial_cfg,
        store.is_hud_locked(),
        store.nav_display_mode(),
        MobileConnectionState::Waiting,
    ) {
        Ok(t) => Some(t),
        Err(err) => {
            tracing::error!(%err, "failed to create system tray icon");
            None
        }
    };

    let mut hotkeys = if enable_hotkeys {
        let mut reg = HotkeyRegistry::new();
        let initial_statuses = reg.apply_config(&initial_cfg.hotkeys);
        shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .hotkey_statuses = initial_statuses;
        Some(reg)
    } else {
        tracing::info!("global hotkey registration disabled (--replay mode)");
        shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .hotkey_statuses = disabled_replay_statuses();
        None
    };

    tracing::info!(tid, enable_hotkeys, "T5 Win32 shell thread started");

    // Blocking GetMessageW pump — 0.0% idle CPU.
    let mut msg = MSG::default();
    loop {
        let ret = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if ret.0 <= 0 {
            break;
        }
        if msg.message == activate_msg && activate_msg != 0 {
            let mode = store.nav_display_mode();
            if matches!(mode, NavDisplayMode::Choosing | NavDisplayMode::Mobile) {
                tracing::info!(
                    ?mode,
                    "received single-instance activation message; opening mode chooser / QR"
                );
                store.notify_ui(UiNotify::OpenModeChooser);
            } else {
                tracing::info!("received single-instance activation message; opening settings");
                store.notify_ui(UiNotify::OpenSettings);
            }
            continue;
        }
        if msg.message == WM_APP_SHELL_CMD {
            drain_commands(&cmd_rx, &tray, &mut hotkeys, &store, &shared);
            drain_internal_events(&ev_rx, &tray, hotkeys.as_ref(), &store, &shared);
            continue;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        // Drain any commands or events produced synchronously during DispatchMessageW.
        drain_commands(&cmd_rx, &tray, &mut hotkeys, &store, &shared);
        drain_internal_events(&ev_rx, &tray, hotkeys.as_ref(), &store, &shared);
    }

    // Explicit drop guarantees unregister + Shell_NotifyIconW(NIM_DELETE) before exit.
    drop(hotkeys);
    drop(tray);
    MenuEvent::set_event_handler::<fn(MenuEvent)>(None);
    TrayIconEvent::set_event_handler::<fn(TrayIconEvent)>(None);
    GlobalHotKeyEvent::set_event_handler::<fn(GlobalHotKeyEvent)>(None);
    tracing::info!("T5 Win32 shell thread stopped cleanly");
}

fn drain_commands(
    cmd_rx: &Receiver<ShellCommand>,
    tray: &Option<TrayController>,
    hotkeys: &mut Option<HotkeyRegistry>,
    store: &AppConfigStore,
    shared: &Arc<Mutex<ShellSharedState>>,
) {
    while let Ok(cmd) = cmd_rx.try_recv() {
        match cmd {
            ShellCommand::SyncConfig(cfg) => {
                if let Some(t) = tray {
                    t.sync_config(
                        &cfg,
                        store.is_hud_locked(),
                        store.is_mic_broadcast_enabled(),
                    );
                }
            }
            ShellCommand::SyncStatus {
                attach,
                role,
                session,
                crew_count,
                phase,
                muted,
            } => {
                if let Some(t) = tray {
                    t.sync_status(&attach, role, session, crew_count, phase, muted);
                }
            }
            ShellCommand::SyncMobileState { mode, connection } => {
                if let Some(t) = tray {
                    let cfg = store.snapshot();
                    t.sync_mobile_state(
                        mode,
                        connection,
                        cfg.mobile.lite_hud_enabled,
                        cfg.hud.visible,
                    );
                }
            }
            ShellCommand::ApplyHotkeys(cfg) => {
                if let Some(reg) = hotkeys.as_mut() {
                    let statuses = reg.apply_config(&cfg.hotkeys);
                    shared
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .hotkey_statuses = statuses;
                    store.notify_ui(UiNotify::ConfigChanged);
                }
            }
            ShellCommand::SuspendAllHotkeys => {
                if let Some(reg) = hotkeys.as_mut() {
                    reg.suspend_all();
                }
            }
            ShellCommand::ResumeAllHotkeys => {
                if let Some(reg) = hotkeys.as_mut() {
                    let statuses = reg.resume_all();
                    shared
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .hotkey_statuses = statuses;
                    store.notify_ui(UiNotify::ConfigChanged);
                }
            }
        }
    }
}

fn drain_internal_events(
    ev_rx: &Receiver<InternalEvent>,
    tray: &Option<TrayController>,
    hotkeys: Option<&HotkeyRegistry>,
    store: &AppConfigStore,
    shared: &Arc<Mutex<ShellSharedState>>,
) {
    while let Ok(ev) = ev_rx.try_recv() {
        match ev {
            InternalEvent::TrayClick => {
                // While no navigation mode has been chosen yet (e.g. `--silent` startup), a tray
                // click opens the mode chooser; otherwise it keeps the established Settings shortcut.
                if store.nav_display_mode() == NavDisplayMode::Choosing {
                    store.notify_ui(UiNotify::OpenModeChooser);
                } else {
                    store.notify_ui(UiNotify::OpenSettings);
                }
            }
            InternalEvent::TrayDoubleClick => {
                // On Windows a double-click also emits a single click first; ignore the second
                // event so we never pop both Settings and Mode Chooser simultaneously.
                if store.nav_display_mode() == NavDisplayMode::Choosing {
                    store.notify_ui(UiNotify::OpenModeChooser);
                }
            }
            InternalEvent::Menu(id) => {
                let Some(t) = tray else { continue };
                let Some(action) = t.map_menu_id(&id) else {
                    continue;
                };
                match action {
                    TrayAction::OpenSettings => store.notify_ui(UiNotify::OpenSettings),
                    TrayAction::OpenModeChooser => store.notify_ui(UiNotify::OpenModeChooser),
                    TrayAction::ToggleHudVisible => store.toggle_hud_visible(),
                    TrayAction::ToggleDragLock => {
                        store.toggle_hud_locked();
                    }
                    TrayAction::ResetHudPosition => store.reset_hud_pos(),
                    TrayAction::SetVoicePack(pack) => {
                        store.mutate_config(false, false, |c| c.audio.voice_pack = pack);
                    }
                    TrayAction::SetGuidanceTier(tier) => {
                        store.mutate_config(false, false, |c| c.audio.tier = tier);
                    }
                    TrayAction::ToggleMute => store.toggle_mute(),
                    TrayAction::ToggleMicBroadcast => {
                        store.toggle_mic_broadcast();
                    }
                    TrayAction::ExportDiagnostics => {
                        let tx = shared
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .action_tx
                            .clone();
                        let _ = tx.try_send(ShellAction::ExportDiagnostics);
                        store.notify_ui(UiNotify::ConfigChanged);
                    }
                    TrayAction::Quit => {
                        let tx = shared
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .action_tx
                            .clone();
                        let _ = tx.try_send(ShellAction::RequestQuit);
                        store.notify_ui(UiNotify::ConfigChanged);
                    }
                }
            }
            InternalEvent::Hotkey(id) => {
                if let Some(action) = hotkeys.and_then(|reg| reg.lookup(id)) {
                    match action {
                        HotkeyAction::ToggleMute => store.toggle_mute(),
                        HotkeyAction::ToggleHud => store.toggle_hud_visible(),
                        HotkeyAction::ToggleDragLock => {
                            store.toggle_hud_locked();
                        }
                        HotkeyAction::CycleVoicePack => store.cycle_voice_pack(),
                        HotkeyAction::CycleGuidanceTier => store.cycle_guidance_tier(),
                        HotkeyAction::ToggleMicBroadcast => {
                            store.toggle_mic_broadcast();
                        }
                    }
                }
            }
        }
    }
}
