pub mod controls;
pub mod fonts;
pub mod hotkey_capture;
pub mod hud;
pub mod icons;
pub mod onboarding;
pub mod settings;
pub mod theme;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use crossbeam_channel::{bounded, Receiver, Sender};
use eframe::glow::HasContext;
use egui::{Context, ViewportBuilder, ViewportClass, ViewportCommand, ViewportId};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tj_audio::VoiceOutput;
use tj_core::{AppCommand, AttachStatus, RoleMode, UiViewModel};

use crate::config_store::{AppConfigStore, UiNotify, UiWakeSink};
use crate::diagnostics::{export_diagnostics_zip, reveal_in_explorer};
use crate::paths::AppPaths;
use crate::shell::{ShellAction, ShellCommand, ShellHandle};
use crate::ui::hotkey_capture::HotkeyCaptureState;
use crate::ui::hud::{make_toast, render_hud, HudAction, ToastBanner, HUD_CANVAS_H, HUD_CANVAS_W};
use crate::ui::onboarding::{render_onboarding, OnboardingOutcome, OnboardingState};
use crate::ui::settings::{render_settings, SettingsContext, SettingsState};
use crate::win32::{
    apply_initial_styles, clamp_or_reset_hud_pos, ensure_hud_styles, enumerate_monitors,
    get_rect_phys, get_window_dpi, hide_hud, primary_monitor, reposition_after_resize,
    set_bounds_phys, show_no_activate, show_no_activate_async, top_center_pos, HudDragState,
    HudHwnd,
};

const STANDBY_HIDE_DEBOUNCE: Duration = Duration::from_millis(1500);
const UNSUPPORTED_BANNER_DURATION: Duration = Duration::from_secs(10);

/// Canonical user-facing guidance for `AttachStatus::AccessDenied` (Settings hero, tray, README).
pub const ACCESS_DENIED_GUIDANCE: &str =
    "游戏以管理员身份运行，而本程序以普通权限（asInvoker）启动。请优先以普通权限重启游戏/Steam；若无法重启，也可右键以管理员身份运行 APBU First Officer。";

/// Shared wake handle used by `T2` and `T5` to wake the Root HUD safely via `SW_SHOWNOACTIVATE`.
#[derive(Clone)]
pub struct AppUiWake {
    ctx: Arc<RwLock<Option<Context>>>,
    hwnd: Arc<HudHwnd>,
    notify_tx: Sender<UiNotify>,
    settings_open: Arc<AtomicBool>,
    onboarding_open: Arc<AtomicBool>,
    hud_visible_state: Arc<AtomicBool>,
}

impl AppUiWake {
    pub fn new(
        hwnd: Arc<HudHwnd>,
        notify_tx: Sender<UiNotify>,
        settings_open: Arc<AtomicBool>,
        onboarding_open: Arc<AtomicBool>,
    ) -> Self {
        Self {
            ctx: Arc::new(RwLock::new(None)),
            hwnd,
            notify_tx,
            settings_open,
            onboarding_open,
            hud_visible_state: Arc::new(AtomicBool::new(true)),
        }
    }

    pub fn bind_context(&self, ctx: Context) {
        *self.ctx.write().unwrap_or_else(|e| e.into_inner()) = Some(ctx);
    }

    pub fn request_repaint_root(&self) {
        if let Some(ctx) = self.ctx.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
            ctx.request_repaint_of(ViewportId::ROOT);
        }
    }

    /// Wakes the Root window asynchronously via `ShowWindowAsync(SW_SHOWNOACTIVATE)` so
    /// `eframe::App::update()` resumes without stealing focus or deadlocking `T4` during shutdown.
    pub fn wake_root_no_activate(&self) {
        if let Some(hwnd) = self.hwnd.get() {
            show_no_activate_async(hwnd);
        }
        self.request_repaint_root();
    }

    pub fn set_hud_visible_state(&self, visible: bool) {
        self.hud_visible_state.store(visible, Ordering::Release);
    }

    pub fn should_wake_for_engine(&self) -> bool {
        self.settings_open.load(Ordering::Relaxed)
            || self.onboarding_open.load(Ordering::Relaxed)
            || self.hud_visible_state.load(Ordering::Relaxed)
    }
}

impl UiWakeSink for AppUiWake {
    fn notify(&self, event: UiNotify) {
        let needs_wake = matches!(
            event,
            UiNotify::OpenSettings
                | UiNotify::ResetHudPosition
                | UiNotify::ToggleDragLock
                | UiNotify::HudVisibilityChanged { visible: true }
                | UiNotify::Toast { .. }
                | UiNotify::ConfigChanged
        );
        let _ = self.notify_tx.try_send(event);
        if needs_wake {
            self.wake_root_no_activate();
        } else {
            self.request_repaint_root();
        }
    }
}

pub fn make_ui_notify_channel() -> (Sender<UiNotify>, Receiver<UiNotify>) {
    bounded(64)
}

pub struct ApbuFirstOfficerApp {
    store: AppConfigStore,
    view_model: Arc<RwLock<UiViewModel>>,
    audio: Arc<dyn VoiceOutput>,
    shell: ShellHandle,
    engine_tx: Sender<AppCommand>,
    shell_action_rx: Receiver<ShellAction>,
    notify_rx: Receiver<UiNotify>,
    paths: AppPaths,
    hwnd: Arc<HudHwnd>,
    wake: AppUiWake,
    gl_renderer: String,

    // Runtime window states
    settings_id: ViewportId,
    onboarding_id: ViewportId,
    settings_open: Arc<AtomicBool>,
    onboarding_open: Arc<AtomicBool>,
    pending_quit: Arc<AtomicBool>,
    settings_state: Arc<Mutex<SettingsState>>,
    onboarding_state: Arc<Mutex<OnboardingState>>,
    quit_requested: bool,
    on_shutdown: Option<Box<dyn FnOnce()>>,

    // HUD animation & visibility state machine
    hud_alpha: f32,
    hud_hwnd_shown: bool,
    last_frame_at: Instant,
    standby_since: Option<Instant>,
    unsupported_seen_at: Option<Instant>,
    last_applied_scale: f32,
    last_ppp: f32,
    toast: Option<ToastBanner>,
    drag: HudDragState,
    is_replay: bool,
}

impl ApbuFirstOfficerApp {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        store: AppConfigStore,
        view_model: Arc<RwLock<UiViewModel>>,
        audio: Arc<dyn VoiceOutput>,
        shell: ShellHandle,
        engine_tx: Sender<AppCommand>,
        shell_action_rx: Receiver<ShellAction>,
        notify_rx: Receiver<UiNotify>,
        paths: AppPaths,
        hwnd: Arc<HudHwnd>,
        wake: AppUiWake,
        settings_open: Arc<AtomicBool>,
        onboarding_open: Arc<AtomicBool>,
        is_replay: bool,
        on_shutdown: Box<dyn FnOnce()>,
    ) -> Self {
        fonts::configure_fonts(&cc.egui_ctx);
        wake.bind_context(cc.egui_ctx.clone());

        let gl_renderer = cc
            .gl
            .as_ref()
            .map(|gl| unsafe {
                format!(
                    "{} / {}",
                    gl.get_parameter_string(eframe::glow::VENDOR),
                    gl.get_parameter_string(eframe::glow::RENDERER)
                )
            })
            .unwrap_or_else(|| "unknown".to_string());
        tracing::info!(gl_renderer = %gl_renderer, "glow renderer initialized");

        // Extract Win32 HWND, harden styles, and clamp/place on active monitor.
        let cfg = store.snapshot();
        let initial_want_hud = cfg.hud.visible && (!cfg.hud.auto_show_cockpit_only || is_replay);
        let initial_child_open =
            settings_open.load(Ordering::Acquire) || onboarding_open.load(Ordering::Acquire);
        let initial_show_hwnd = initial_want_hud || initial_child_open;
        wake.set_hud_visible_state(initial_want_hud);

        if let Ok(handle) = cc.window_handle() {
            if let RawWindowHandle::Win32(win32) = handle.as_raw() {
                let raw_hwnd = win32.hwnd.get();
                hwnd.set(raw_hwnd);
                if let Some(h) = hwnd.get() {
                    apply_initial_styles(h);
                    let dpi = get_window_dpi(h);
                    let w_phys = (HUD_CANVAS_W * cfg.hud.scale * dpi as f32 / 96.0).round() as i32;
                    let h_phys = (HUD_CANVAS_H * cfg.hud.scale * dpi as f32 / 96.0).round() as i32;
                    let monitors = enumerate_monitors();
                    let (x, y) = match cfg.hud.anchor {
                        tj_core::HudAnchor::TopCenter => {
                            let primary = primary_monitor(&monitors);
                            top_center_pos(w_phys, primary.work, primary.dpi)
                        }
                        tj_core::HudAnchor::Custom => {
                            let (cx, cy, was_reset) = clamp_or_reset_hud_pos(
                                cfg.hud.pos_x,
                                cfg.hud.pos_y,
                                w_phys,
                                h_phys,
                                &monitors,
                            );
                            if was_reset {
                                tracing::info!(cx, cy, "HUD monitor missing; reset to primary top-center");
                                store.set_custom_hud_pos(cx, cy);
                            }
                            (cx, cy)
                        }
                    };
                    set_bounds_phys(h, x, y, w_phys, h_phys);
                    if initial_show_hwnd {
                        show_no_activate(h);
                    } else {
                        hide_hud(h);
                    }
                }
            }
        }

        let initial_onboarding = OnboardingState {
            step: 0,
            launch_on_startup: cfg.general.launch_on_startup,
            error_msg: None,
        };

        Self {
            store,
            view_model,
            audio,
            shell,
            engine_tx,
            shell_action_rx,
            notify_rx,
            paths,
            hwnd,
            wake,
            gl_renderer,
            settings_id: ViewportId::from_hash_of("tj_settings_viewport"),
            onboarding_id: ViewportId::from_hash_of("tj_onboarding_viewport"),
            settings_open,
            onboarding_open,
            pending_quit: Arc::new(AtomicBool::new(false)),
            settings_state: Arc::new(Mutex::new(SettingsState::default())),
            onboarding_state: Arc::new(Mutex::new(initial_onboarding)),
            quit_requested: false,
            on_shutdown: Some(on_shutdown),
            hud_alpha: if initial_want_hud { 1.0 } else { 0.0 },
            hud_hwnd_shown: initial_show_hwnd,
            last_frame_at: Instant::now(),
            standby_since: if initial_want_hud {
                None
            } else {
                Some(Instant::now() - STANDBY_HIDE_DEBOUNCE)
            },
            unsupported_seen_at: None,
            last_applied_scale: cfg.hud.scale,
            last_ppp: cc.egui_ctx.pixels_per_point(),
            toast: None,
            drag: HudDragState::default(),
            is_replay,
        }
    }

    fn drain_notifications(&mut self, ctx: &Context) {
        while let Ok(ev) = self.notify_rx.try_recv() {
            match ev {
                UiNotify::ConfigChanged => {}
                UiNotify::Toast { message } => {
                    self.toast = Some(make_toast(message));
                }
                UiNotify::OpenSettings => {
                    self.settings_open.store(true, Ordering::Release);
                    if let Some(h) = self.hwnd.get() {
                        show_no_activate(h);
                        self.hud_hwnd_shown = true;
                    }
                    ctx.request_repaint_of(self.settings_id);
                }
                UiNotify::ResetHudPosition => {
                    self.apply_top_center_position();
                }
                UiNotify::ToggleDragLock => {
                    if self.store.is_hud_locked() && self.drag.is_dragging() {
                        self.drag.cancel();
                    }
                    self.sync_click_through();
                }
                UiNotify::HudVisibilityChanged { visible } => {
                    if visible {
                        if let Some(h) = self.hwnd.get() {
                            show_no_activate(h);
                            self.hud_hwnd_shown = true;
                        }
                    }
                }
            }
        }

        while let Ok(act) = self.shell_action_rx.try_recv() {
            match act {
                ShellAction::ExportDiagnostics => {
                    let vm = self.view_model.read().unwrap_or_else(|e| e.into_inner()).clone();
                    let audio_st = self.audio.status();
                    let monitors = enumerate_monitors();
                    match export_diagnostics_zip(
                        &self.paths,
                        &self.gl_renderer,
                        &monitors,
                        &vm,
                        &audio_st,
                    ) {
                        Ok(zip_path) => {
                            reveal_in_explorer(&zip_path);
                            self.toast = Some(make_toast("已导出诊断包至桌面"));
                        }
                        Err(err) => {
                            tracing::error!(%err, "failed to export diagnostics zip from tray");
                            self.toast = Some(make_toast("导出诊断包失败，请查看日志"));
                        }
                    }
                }
                ShellAction::RequestQuit => {
                    self.begin_graceful_quit(ctx);
                }
            }
        }
    }

    fn begin_graceful_quit(&mut self, ctx: &Context) {
        if self.quit_requested {
            return;
        }
        self.quit_requested = true;
        if let Some(shutdown) = self.on_shutdown.take() {
            shutdown();
        }
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    fn sync_click_through(&self) {
        let locked = self.store.is_hud_locked();
        // Force click-through whenever the HUD is invisible (`hud_alpha <= 0.005`) so a hidden
        // unlocked HUD kept alive for a child window never intercepts desktop clicks.
        let effective_locked = locked || self.hud_alpha <= 0.005;
        // winit 应用 viewport 属性时会整体重写 GWL_EXSTYLE（把 NOACTIVATE/TOOLWINDOW/TRANSPARENT
        // 冲掉），所以每帧做一次幂等校验；正常只有一次 GetWindowLongPtrW，不会反复 SetWindowPos。
        if let Some(h) = self.hwnd.get() {
            let _ = ensure_hud_styles(h, effective_locked);
        }
    }

    fn apply_top_center_position(&self) {
        if let Some(h) = self.hwnd.get() {
            let cfg = self.store.snapshot();
            let monitors = enumerate_monitors();
            let primary = primary_monitor(&monitors);
            let w_phys = (HUD_CANVAS_W * cfg.hud.scale * primary.dpi as f32 / 96.0).round() as i32;
            let h_phys = (HUD_CANVAS_H * cfg.hud.scale * primary.dpi as f32 / 96.0).round() as i32;
            let (x, y) = top_center_pos(w_phys, primary.work, primary.dpi);
            set_bounds_phys(h, x, y, w_phys, h_phys);
            show_no_activate(h);
        }
    }

    fn sync_physical_size_if_needed(&mut self, ctx: &Context, cfg: &tj_core::UserConfig) {
        let scale = cfg.hud.scale;
        let ppp = ctx.pixels_per_point();
        if (scale - self.last_applied_scale).abs() > 0.001 || (ppp - self.last_ppp).abs() > 0.01 {
            self.last_applied_scale = scale;
            self.last_ppp = ppp;
            if let Some(h) = self.hwnd.get() {
                let dpi = get_window_dpi(h);
                let w_phys = (HUD_CANVAS_W * scale * dpi as f32 / 96.0).round() as i32;
                let h_phys = (HUD_CANVAS_H * scale * dpi as f32 / 96.0).round() as i32;
                let (cur_left, cur_top) = get_rect_phys(h)
                    .map(|(lx, ty, _, _)| (lx, ty))
                    .unwrap_or((cfg.hud.pos_x, cfg.hud.pos_y));
                let monitors = enumerate_monitors();
                let (nx, ny) = reposition_after_resize(
                    cfg.hud.anchor,
                    cur_left,
                    cur_top,
                    w_phys,
                    h_phys,
                    &monitors,
                );
                set_bounds_phys(h, nx, ny, w_phys, h_phys);
            }
        }
    }
}

impl eframe::App for ApbuFirstOfficerApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame_at).as_secs_f32().min(0.1);
        self.last_frame_at = now;

        // Intercept Root close button unless explicit quit requested.
        if ctx.input(|i| i.viewport().close_requested()) && !self.quit_requested {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.store.mutate_config(false, false, |c| c.hud.visible = false);
        }

        self.drain_notifications(ctx);

        let cfg = self.store.snapshot();
        self.sync_physical_size_if_needed(ctx, &cfg);

        let vm = self.view_model.read().unwrap_or_else(|e| e.into_inner()).clone();

        // Track UnsupportedVersion 10s HUD notice
        let unsupported_banner_active = if matches!(vm.attach_status, AttachStatus::UnsupportedVersion { .. }) {
            let started = *self.unsupported_seen_at.get_or_insert(now);
            now.duration_since(started) < UNSUPPORTED_BANNER_DURATION
        } else {
            self.unsupported_seen_at = None;
            false
        };

        // Determine desired HUD visibility per spec_app.md §2.5A
        let locked = self.store.is_hud_locked();
        if locked && self.drag.is_dragging() {
            self.drag.cancel();
        }
        let in_cockpit = vm.role != RoleMode::Standby
            && matches!(
                vm.attach_status,
                AttachStatus::Ready { .. } | AttachStatus::Replay { .. }
            );
        if in_cockpit {
            self.standby_since = None;
        } else if self.standby_since.is_none() {
            self.standby_since = Some(now);
        }
        let standby_grace_elapsed = self
            .standby_since
            .is_some_and(|t| now.duration_since(t) >= STANDBY_HIDE_DEBOUNCE);
        let has_active_toast = self.toast.as_ref().is_some_and(|t| now < t.expires_at);

        let want_hud = if !cfg.hud.visible {
            false
        } else if !locked
            || self.is_replay
            || !cfg.hud.auto_show_cockpit_only
            || unsupported_banner_active
            || in_cockpit
            || vm.standby_p0_wakeup
            || has_active_toast
        {
            true
        } else {
            !standby_grace_elapsed
        };

        self.wake.set_hud_visible_state(want_hud);

        let fade_rate = if vm.standby_p0_wakeup {
            1.0 / 0.12
        } else if want_hud {
            1.0 / 0.20
        } else {
            1.0 / 0.25
        };
        let target_alpha = if want_hud { 1.0 } else { 0.0 };
        if self.hud_alpha < target_alpha {
            self.hud_alpha = (self.hud_alpha + dt * fade_rate).min(target_alpha);
        } else if self.hud_alpha > target_alpha {
            self.hud_alpha = (self.hud_alpha - dt * fade_rate).max(target_alpha);
        }

        self.sync_click_through();

        let child_open = self.settings_open.load(Ordering::Acquire)
            || self.onboarding_open.load(Ordering::Acquire);

        // Render Root HUD (draws transparent empty frame when suppressed while child window is open).
        if self.hud_alpha > 0.005 {
            if !self.hud_hwnd_shown {
                if let Some(h) = self.hwnd.get() {
                    show_no_activate(h);
                    self.hud_hwnd_shown = true;
                }
            }
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    let act = render_hud(
                        ui,
                        &vm,
                        &cfg,
                        self.hud_alpha,
                        locked,
                        self.toast.as_ref(),
                        ctx.input(|i| i.time),
                        unsupported_banner_active,
                    );
                    match act {
                        HudAction::None => {}
                        HudAction::DragStarted => {
                            if let Some(h) = self.hwnd.get() {
                                self.drag.begin(h);
                            }
                        }
                        HudAction::Dragging => {
                            if let Some(h) = self.hwnd.get() {
                                let _ = self.drag.update(h);
                            }
                        }
                        HudAction::DragEnded => {
                            if let Some(h) = self.hwnd.get() {
                                if let Some((x, y)) = self.drag.end(h) {
                                    self.store.set_custom_hud_pos(x, y);
                                }
                            }
                        }
                        HudAction::ResetPosition => {
                            self.store.reset_hud_pos();
                        }
                        HudAction::LockNow => {
                            self.store.set_hud_locked(true);
                            self.toast = Some(make_toast("已锁定点击穿透"));
                        }
                    }
                });
        } else {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |_ui| {});
            if !child_open && self.hud_hwnd_shown {
                if let Some(h) = self.hwnd.get() {
                    hide_hud(h);
                    self.hud_hwnd_shown = false;
                }
            }
        }

        // Clear expired toast
        if self
            .toast
            .as_ref()
            .is_some_and(|t| Instant::now() >= t.expires_at)
        {
            self.toast = None;
        }

        // Deferred opaque Settings child viewport
        if self.settings_open.load(Ordering::Acquire) {
            let open_flag = Arc::clone(&self.settings_open);
            let vm_clone = vm.clone();
            let audio_status = self.audio.status();
            let audio = Arc::clone(&self.audio);
            let store = self.store.clone();
            let shell = self.shell.clone();
            let engine_tx = self.engine_tx.clone();
            let paths = self.paths.clone();
            let gl_renderer = self.gl_renderer.clone();
            let hotkey_statuses = self.shell.hotkey_statuses();
            let onboarding_flag = Arc::clone(&self.onboarding_open);
            let state_arc = Arc::clone(&self.settings_state);
            let onb_state_arc = Arc::clone(&self.onboarding_state);

            let settings_builder = ViewportBuilder::default()
                .with_title(format!("APBU First Officer 设置 · v{}", env!("CARGO_PKG_VERSION")))
                .with_inner_size([920.0, 660.0])
                .with_min_inner_size([800.0, 560.0])
                .with_transparent(false)
                .with_decorations(true)
                .with_taskbar(true)
                .with_active(true);

            ctx.show_viewport_deferred(self.settings_id, settings_builder, move |child_ctx, class| {
                if matches!(class, ViewportClass::Embedded) {
                    return;
                }
                if child_ctx.input(|i| i.viewport().close_requested()) {
                    let mut st = state_arc.lock().unwrap_or_else(|e| e.into_inner());
                    st.status_feedback = None;
                    if !matches!(st.capture, HotkeyCaptureState::Idle) {
                        st.capture = HotkeyCaptureState::Idle;
                        shell.send_command(ShellCommand::ResumeAllHotkeys);
                    }
                    open_flag.store(false, Ordering::Release);
                    child_ctx.request_repaint_of(ViewportId::ROOT);
                    return;
                }
                let mut reopen_onboarding = false;
                let mut st = state_arc.lock().unwrap_or_else(|e| e.into_inner());
                let mut sc = SettingsContext {
                    vm: &vm_clone,
                    audio_status: &audio_status,
                    audio: audio.as_ref(),
                    store: &store,
                    shell: &shell,
                    engine_tx: &engine_tx,
                    paths: &paths,
                    gl_renderer: &gl_renderer,
                    hotkey_statuses: &hotkey_statuses,
                    on_reopen_onboarding: &mut reopen_onboarding,
                };
                render_settings(child_ctx, &mut st, &mut sc);
                if reopen_onboarding {
                    let mut onb = onb_state_arc.lock().unwrap_or_else(|e| e.into_inner());
                    onb.step = 0;
                    onb.launch_on_startup = store.snapshot().general.launch_on_startup;
                    onb.error_msg = None;
                    drop(onb);
                    onboarding_flag.store(true, Ordering::Release);
                    child_ctx.request_repaint_of(ViewportId::ROOT);
                }
            });
        }

        // Deferred opaque First-Run Onboarding child viewport
        if self.onboarding_open.load(Ordering::Acquire) {
            let open_flag = Arc::clone(&self.onboarding_open);
            let store = self.store.clone();
            let quit_signal = Arc::clone(&self.pending_quit);
            let state_arc = Arc::clone(&self.onboarding_state);

            let onboarding_builder = ViewportBuilder::default()
                .with_title("欢迎使用 APBU First Officer · 首次运行引导")
                .with_inner_size([760.0, 560.0])
                .with_resizable(false)
                .with_transparent(false)
                .with_decorations(true)
                .with_taskbar(true)
                .with_active(true);

            ctx.show_viewport_deferred(
                self.onboarding_id,
                onboarding_builder,
                move |child_ctx, class| {
                    if matches!(class, ViewportClass::Embedded) {
                        return;
                    }
                    if child_ctx.input(|i| i.viewport().close_requested()) {
                        open_flag.store(false, Ordering::Release);
                        child_ctx.request_repaint_of(ViewportId::ROOT);
                        return;
                    }
                    let mut st = state_arc.lock().unwrap_or_else(|e| e.into_inner());
                    match render_onboarding(child_ctx, &mut st, &store) {
                        OnboardingOutcome::StayOpen => {}
                        OnboardingOutcome::Completed => {
                            open_flag.store(false, Ordering::Release);
                            child_ctx.request_repaint_of(ViewportId::ROOT);
                        }
                        OnboardingOutcome::QuitApp => {
                            quit_signal.store(true, Ordering::Release);
                            open_flag.store(false, Ordering::Release);
                            child_ctx.request_repaint_of(ViewportId::ROOT);
                        }
                    }
                },
            );
        }

        if self.pending_quit.load(Ordering::Acquire) {
            self.begin_graceful_quit(ctx);
        }

        // Schedule smooth motion at ~30 FPS only when visible and active alerts/captions/threats/fades play;
        // gentle 15 FPS when visible idle; zero forced repaints when hidden (even if Settings keeps Root alive).
        let hud_visible_now = want_hud || self.hud_alpha > 0.005;
        let needs_anim = (self.hud_alpha - target_alpha).abs() > 0.005
            || self.drag.is_dragging()
            || (hud_visible_now
                && (!vm.active_alerts.is_empty()
                    || vm.caption_pill.is_some()
                    || vm.nav.threat.is_some()
                    || vm.nav.turn_severity != tj_core::OffRouteSeverity::OnCourse
                    || vm.telemetry.is_some_and(|t| t.hull_dropping)
                    || self.toast.is_some()
                    || unsupported_banner_active))
            || (want_hud && !standby_grace_elapsed && !in_cockpit);

        if needs_anim {
            ctx.request_repaint_after(Duration::from_millis(33));
        } else if self.hud_alpha > 0.005 {
            ctx.request_repaint_after(Duration::from_millis(66));
        }
    }
}
