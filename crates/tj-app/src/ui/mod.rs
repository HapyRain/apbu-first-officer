pub mod controls;
pub mod fonts;
pub mod hotkey_capture;
pub mod hud;
pub mod i18n;
pub mod icons;
pub mod lite_hud;
pub mod mode_chooser;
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
use tj_audio::{AudioStatus, VoiceOutput};
use tj_core::{
    AppCommand, AttachStatus, CaptionPill, ClipId, NavDisplayMode, RoleMode, UiViewModel,
};

use crate::config_store::{AppConfigStore, UiNotify, UiWakeSink};
use crate::diagnostics::{export_diagnostics_zip, reveal_in_explorer};
use crate::mobile::{MobileConnectionState, MobileServerHandle, MobileUiSnapshot};
use crate::paths::AppPaths;
use crate::shell::{ShellAction, ShellCommand, ShellHandle};
use crate::ui::hotkey_capture::HotkeyCaptureState;
use crate::ui::hud::{make_toast, render_hud, HudAction, ToastBanner, HUD_CANVAS_H, HUD_CANVAS_W};
use crate::ui::lite_hud::{
    render_lite_hud, select_incoming_message, LiteHudAnimState, LiteHudConnection,
};
use crate::ui::mode_chooser::{
    mode_chooser_viewport_id, render_mode_chooser, MobileRuntime, ModeChooserContext,
    ModeChooserState,
};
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
/// How long a caption pill lingers after its audio clip finished playing.
const CAPTION_HOLD_TAIL: Duration = Duration::from_millis(700);

/// Shared wake handle used by `T2` and `T5` to wake the Root HUD safely via `SW_SHOWNOACTIVATE`.
#[derive(Clone)]
pub struct AppUiWake {
    ctx: Arc<RwLock<Option<Context>>>,
    hwnd: Arc<HudHwnd>,
    notify_tx: Sender<UiNotify>,
    settings_open: Arc<AtomicBool>,
    onboarding_open: Arc<AtomicBool>,
    mode_chooser_open: Arc<AtomicBool>,
    hud_visible_state: Arc<AtomicBool>,
    /// Tracks Win32 Root HWND visibility across async `ShowWindowAsync` wakes so `hide_hud` runs
    /// reliably and restores DWM Independent Flip.
    hud_hwnd_shown: Arc<AtomicBool>,
    /// Coalesces repeated `UiNotify::ConfigChanged` (slider drags) so they cannot fill the
    /// bounded notify channel and crowd out one-shot events like `OpenSettings`.
    config_dirty: Arc<AtomicBool>,
}

impl AppUiWake {
    pub fn new(
        hwnd: Arc<HudHwnd>,
        notify_tx: Sender<UiNotify>,
        settings_open: Arc<AtomicBool>,
        onboarding_open: Arc<AtomicBool>,
        mode_chooser_open: Arc<AtomicBool>,
    ) -> Self {
        Self {
            ctx: Arc::new(RwLock::new(None)),
            hwnd,
            notify_tx,
            settings_open,
            onboarding_open,
            mode_chooser_open,
            hud_visible_state: Arc::new(AtomicBool::new(false)),
            hud_hwnd_shown: Arc::new(AtomicBool::new(false)),
            config_dirty: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Called by the UI thread once a queued `ConfigChanged` has been observed, re-arming
    /// coalescing for the next mutation.
    pub fn clear_config_dirty(&self) {
        self.config_dirty.store(false, Ordering::Release);
    }

    pub fn bind_context(&self, ctx: Context) {
        *self.ctx.write().unwrap_or_else(|e| e.into_inner()) = Some(ctx);
    }

    pub fn request_repaint_root(&self) {
        if let Some(ctx) = self.ctx.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
            ctx.request_repaint_of(ViewportId::ROOT);
            if self.settings_open.load(Ordering::Relaxed) {
                ctx.request_repaint_of(ViewportId::from_hash_of("tj_settings_viewport"));
            }
            if self.onboarding_open.load(Ordering::Relaxed) {
                ctx.request_repaint_of(ViewportId::from_hash_of("tj_onboarding_viewport"));
            }
            if self.mode_chooser_open.load(Ordering::Relaxed) {
                ctx.request_repaint_of(mode_chooser_viewport_id());
            }
        }
    }

    /// Wakes the Root window asynchronously via `ShowWindowAsync(SW_SHOWNOACTIVATE)` so
    /// `eframe::App::update()` resumes without stealing focus or deadlocking `T4` during shutdown.
    pub fn wake_root_no_activate(&self) {
        if let Some(hwnd) = self.hwnd.get() {
            show_no_activate_async(hwnd);
            self.hud_hwnd_shown.store(true, Ordering::Release);
        }
        self.request_repaint_root();
    }

    pub fn set_hud_visible_state(&self, visible: bool) {
        self.hud_visible_state.store(visible, Ordering::Release);
    }

    pub fn should_wake_for_engine(&self) -> bool {
        self.settings_open.load(Ordering::Relaxed)
            || self.onboarding_open.load(Ordering::Relaxed)
            || self.mode_chooser_open.load(Ordering::Relaxed)
            || self.hud_visible_state.load(Ordering::Relaxed)
    }
}

impl UiWakeSink for AppUiWake {
    fn notify(&self, event: UiNotify) {
        // ConfigChanged fires on every slider tick; once one is queued, later ones are no-ops
        // until the UI drains it. Other events always go through so they are never crowded out.
        let is_config = matches!(event, UiNotify::ConfigChanged);
        if is_config && self.config_dirty.swap(true, Ordering::AcqRel) {
            return;
        }
        let needs_wake = match event {
            UiNotify::OpenSettings
            | UiNotify::OpenModeChooser
            | UiNotify::ResetHudPosition
            | UiNotify::ToggleDragLock
            | UiNotify::HudVisibilityChanged { visible: true }
            | UiNotify::Toast { .. } => true,
            UiNotify::MobileStateChanged | UiNotify::ConfigChanged => self.should_wake_for_engine(),
            _ => false,
        };
        if self.notify_tx.try_send(event).is_err() && is_config {
            // The coalescing token was claimed but the message was dropped (channel full or UI
            // gone). Release the latch so the next ConfigChanged is not swallowed forever.
            self.config_dirty.store(false, Ordering::Release);
        }
        if needs_wake {
            self.wake_root_no_activate();
        } else {
            self.request_repaint_root();
        }
    }
}

/// Per-app state for [`resolve_caption_pill`].
#[derive(Default)]
struct CaptionFollow {
    /// Last audio-tracked pill and the instant its post-playback fade tail ends.
    hold: Option<(CaptionPill, Instant)>,
    /// T2 estimate that was actually spoken: `(clip_id, expires_at_ms)`. Matched by clip id (not
    /// text) so a slightly different T2 wording / queued-swap moment still suppresses the old
    /// estimate; `expires_at_ms` keeps a newer request of the same clip from being swallowed.
    /// While unmuted the estimate must not resurrect after the fade tail (T2's 4 s guess outlives
    /// short clips).
    played_estimate: Option<(ClipId, u64)>,
    /// Extrapolation base for T2's clock: `(updated_at_ms, local instant)`.
    vm_clock: Option<(u64, Instant)>,
}

/// Resolves the caption pill shown on the HUD for this frame.
///
/// Priority order:
/// 1. The clip actually being spoken right now (`AudioStatus::now_playing`) — caption text,
///    icon and priority come from the real playback, and the pill survives as long as the audio
///    runs (even for 8 s dynamic sentences that outlive T2's 4 s estimate).
/// 2. A short [`CAPTION_HOLD_TAIL`] grace period after that clip finished, so the pill fades
///    out instead of vanishing on the last syllable.
/// 3. Muted / `--no-audio` / clips without audio: fall back to T2's estimated 4 s lifetime,
///    extrapolating T2's snapshot clock from the last received [`UiViewModel`]. A caption that
///    was already spoken and faded is not resurrected from that estimate.
fn resolve_caption_pill(
    vm: &UiViewModel,
    audio: &AudioStatus,
    lang: tj_core::UiLanguage,
    now: Instant,
    st: &mut CaptionFollow,
) -> Option<CaptionPill> {
    let lang_matches_pack =
        (audio.active_pack == tj_core::VoicePackId::ProNavEn) == lang.is_en();
    let audio_live = !vm.muted || audio.mic_broadcast_enabled;

    // 1. Follow the real audio playback state (only when active pack matches HUD language).
    if audio_live && lang_matches_pack {
        if let Some(np) = audio.now_playing.as_ref() {
            let pill = CaptionPill {
                text: np.caption.to_string(),
                priority: np.priority,
                icon: np.icon,
                clip_id: np.clip_id,
                extra_active_count: vm.active_alerts.len().saturating_sub(1).min(255) as u8,
                shown_at_ms: vm.updated_at_ms,
                expires_at_ms: u64::MAX,
            };
            // Remember which T2 estimate this clip owns so step 3 can't revive it later. Only the
            // clip id + expiry are compared: wording may differ (dynamic captions, queued swap,
            // audition overriding the pill) yet it is still the same clip that just finished.
            st.played_estimate = vm
                .caption_pill
                .as_ref()
                .filter(|p| p.clip_id == np.clip_id)
                .map(|p| (p.clip_id, p.expires_at_ms));
            st.hold = Some((pill.clone(), now + CAPTION_HOLD_TAIL));
            return Some(pill);
        }
    } else {
        st.hold = None;
    }

    // 2. Tail grace after playback ended (refreshed every frame while the clip was playing).
    if audio_live && lang_matches_pack {
        if let Some((pill, until)) = st.hold.as_ref() {
            if now < *until {
                return Some(pill.clone());
            }
            st.hold = None;
        }
    }

    // 3. Muted / silent fallback: T2's estimated pill lifetime on the extrapolated T2 clock.
    // Never revive an old-language T2 caption while T2 is still catching up to a language switch.
    if (vm.active_voice_pack == tj_core::VoicePackId::ProNavEn) != lang.is_en() {
        return None;
    }
    let (base_ms, base_at) = match st.vm_clock {
        Some((ms, at)) if ms == vm.updated_at_ms => (ms, at),
        _ => {
            st.vm_clock = Some((vm.updated_at_ms, now));
            (vm.updated_at_ms, now)
        }
    };
    let est_now_ms =
        base_ms.saturating_add(now.saturating_duration_since(base_at).as_millis() as u64);
    let est = vm.caption_pill.as_ref().filter(|p| est_now_ms < p.expires_at_ms);
    if audio_live {
        if let (Some(p), Some((clip, expires))) = (est, st.played_estimate.as_ref()) {
            if p.clip_id == *clip && p.expires_at_ms == *expires {
                return None;
            }
        }
    }
    est.cloned()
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
    mode_chooser_id: ViewportId,
    settings_open: Arc<AtomicBool>,
    onboarding_open: Arc<AtomicBool>,
    mode_chooser_open: Arc<AtomicBool>,
    pending_quit: Arc<AtomicBool>,
    settings_state: Arc<Mutex<SettingsState>>,
    onboarding_state: Arc<Mutex<OnboardingState>>,
    mode_chooser_state: Arc<Mutex<ModeChooserState>>,
    quit_requested: bool,
    on_shutdown: Option<Box<dyn FnOnce()>>,

    // Mobile navigator runtime state (T6 handle lives in a shutdown-shared slot)
    server_slot: Arc<Mutex<Option<MobileServerHandle>>>,
    nav_mode: NavDisplayMode,
    mobile_connection: MobileConnectionState,
    last_shell_mobile: Option<(NavDisplayMode, MobileConnectionState)>,
    lite_hud_anim: LiteHudAnimState,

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

    // P5/B1 caches
    cfg_cache: tj_core::UserConfig,
    cfg_rev: u64,
    last_lang: tj_core::UiLanguage,
    caption_follow: CaptionFollow,
}

/// Pure HUD visibility decision shared by startup and frame updates.
///
/// In `Choosing` mode the full desktop HUD must never leak onto the screen before the user picks
/// a mode. In `Mobile` mode only the optional dynamic-island lite HUD may show.
#[allow(clippy::too_many_arguments)]
fn compute_want_hud(
    nav_mode: NavDisplayMode,
    cfg: &tj_core::UserConfig,
    locked: bool,
    is_replay: bool,
    unsupported_banner_active: bool,
    in_cockpit: bool,
    standby_p0_wakeup: bool,
    has_active_toast: bool,
    standby_grace_elapsed: bool,
) -> bool {
    match nav_mode {
        NavDisplayMode::Choosing => false,
        NavDisplayMode::Mobile => cfg.mobile.lite_hud_enabled || has_active_toast,
        NavDisplayMode::Hud => {
            if !cfg.hud.visible {
                false
            } else if !locked
                || is_replay
                || !cfg.hud.auto_show_cockpit_only
                || unsupported_banner_active
                || in_cockpit
                || standby_p0_wakeup
                || has_active_toast
            {
                true
            } else {
                !standby_grace_elapsed
            }
        }
    }
}

/// Checks if the HUD window should be shown at startup before any telemetry frame arrives.
fn compute_initial_want_hud(
    initial_nav_mode: NavDisplayMode,
    cfg: &tj_core::UserConfig,
    is_replay: bool,
) -> bool {
    match initial_nav_mode {
        NavDisplayMode::Choosing => false,
        NavDisplayMode::Mobile => cfg.mobile.lite_hud_enabled,
        NavDisplayMode::Hud => cfg.hud.visible && (!cfg.hud.auto_show_cockpit_only || is_replay),
    }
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
        mode_chooser_open: Arc<AtomicBool>,
        server_slot: Arc<Mutex<Option<MobileServerHandle>>>,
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
        // Snapshot + revision must come from one lock: T5 (tray/hotkeys) may mutate concurrently
        // during UI init, and a mismatched pair would make `update()` skip refreshing cfg_cache.
        let (cfg, store_rev) = store.snapshot_with_revision();
        let initial_nav_mode = store.nav_display_mode();
        let initial_want_hud = compute_initial_want_hud(initial_nav_mode, &cfg, is_replay);
        let initial_child_open = settings_open.load(Ordering::Acquire)
            || onboarding_open.load(Ordering::Acquire)
            || mode_chooser_open.load(Ordering::Acquire);
        let initial_show_hwnd = initial_want_hud || initial_child_open;
        wake.set_hud_visible_state(initial_want_hud);

        let mut initial_mobile_connection = MobileConnectionState::Waiting;
        let mut initial_toast: Option<ToastBanner> = None;
        if initial_nav_mode == NavDisplayMode::Mobile {
            let runtime = MobileRuntime::new(
                store.clone(),
                Arc::clone(&audio),
                Arc::clone(&view_model),
                paths.themes_dir.clone(),
                is_replay,
                Arc::clone(&server_slot),
            );
            match runtime.ensure_started() {
                Ok(snapshot) => initial_mobile_connection = snapshot.connection,
                Err(err) => {
                    tracing::error!(%err, "failed to start mobile server at startup");
                    let message = if cfg.general.language.is_en() {
                        format!("Failed to start mobile server: {err}")
                    } else {
                        format!("启动手机导航服务失败：{err}")
                    };
                    initial_toast = Some(make_toast(message));
                }
            }
        }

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
                                store.reset_hud_anchor_silent();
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
            launch_on_startup: cfg.general.launch_on_startup || crate::startup::read_entry().is_some(),
            error_msg: None,
        };

        let mut initial_mode_chooser_state = ModeChooserState::default();
        initial_mode_chooser_state.reset_for_open(initial_nav_mode);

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
            mode_chooser_id: mode_chooser_viewport_id(),
            settings_open,
            onboarding_open,
            mode_chooser_open,
            pending_quit: Arc::new(AtomicBool::new(false)),
            settings_state: Arc::new(Mutex::new(SettingsState::default())),
            onboarding_state: Arc::new(Mutex::new(initial_onboarding)),
            mode_chooser_state: Arc::new(Mutex::new(initial_mode_chooser_state)),
            quit_requested: false,
            on_shutdown: Some(on_shutdown),
            server_slot,
            nav_mode: initial_nav_mode,
            mobile_connection: initial_mobile_connection,
            last_shell_mobile: None,
            lite_hud_anim: LiteHudAnimState::new(),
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
            toast: initial_toast,
            drag: HudDragState::default(),
            is_replay,
            cfg_rev: store_rev,
            last_lang: cfg.general.language,
            cfg_cache: cfg,
            caption_follow: CaptionFollow::default(),
        }
    }

    fn mobile_runtime(&self) -> MobileRuntime {
        MobileRuntime::new(
            self.store.clone(),
            Arc::clone(&self.audio),
            Arc::clone(&self.view_model),
            self.paths.themes_dir.clone(),
            self.is_replay,
            Arc::clone(&self.server_slot),
        )
    }

    fn mobile_snapshot(&self) -> Option<MobileUiSnapshot> {
        self.server_slot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|handle| handle.snapshot())
    }

    /// Reconciles the runtime navigation mode with the mobile server lifecycle and keeps the
    /// tray status tag (`HUD` / mobile connected / mobile fallback) in sync.
    fn sync_mobile_state(&mut self, ctx: &Context) {
        let desired = self.store.nav_display_mode();
        if desired != self.nav_mode {
            let entering_mobile = desired == NavDisplayMode::Mobile;
            let leaving_mobile = self.nav_mode == NavDisplayMode::Mobile && !entering_mobile;
            if entering_mobile {
                let runtime = self.mobile_runtime();
                match runtime.ensure_started() {
                    Ok(snapshot) => self.mobile_connection = snapshot.connection,
                    Err(err) => {
                        tracing::error!(%err, "failed to start mobile server on mode switch");
                        self.mobile_connection = MobileConnectionState::Waiting;
                        let is_en = self.cfg_cache.general.language.is_en();
                        let message = if is_en {
                            format!("Failed to start mobile server: {err}")
                        } else {
                            format!("启动手机导航服务失败：{err}")
                        };
                        self.toast = Some(make_toast(message));
                    }
                }
            }
            if leaving_mobile {
                self.mobile_runtime().stop();
                self.mobile_connection = MobileConnectionState::Waiting;
                self.lite_hud_anim = LiteHudAnimState::new();
                if let Ok(mut ms) = self.mode_chooser_state.lock() {
                    ms.reset_for_open(desired);
                }
                self.mode_chooser_open.store(false, Ordering::Release);
            }
            self.nav_mode = desired;
            tracing::info!(mode = ?desired, "navigation display mode changed");
            ctx.request_repaint_of(self.mode_chooser_id);
        }

        if self.nav_mode == NavDisplayMode::Mobile {
            let connection = self
                .mobile_snapshot()
                .map(|snapshot| snapshot.connection)
                .unwrap_or(MobileConnectionState::Waiting);
            if connection != self.mobile_connection {
                self.mobile_connection = connection;
                ctx.request_repaint_of(self.mode_chooser_id);
            }
        } else if self.mobile_connection != MobileConnectionState::Waiting {
            self.mobile_connection = MobileConnectionState::Waiting;
        }

        let tag = (self.nav_mode, self.mobile_connection);
        if self.last_shell_mobile != Some(tag) {
            self.last_shell_mobile = Some(tag);
            self.shell.send_command(ShellCommand::SyncMobileState {
                mode: self.nav_mode,
                connection: self.mobile_connection,
            });
        }
    }

    fn drain_notifications(&mut self, ctx: &Context) {
        let mut saw_config = false;
        while let Ok(ev) = self.notify_rx.try_recv() {
            match ev {
                UiNotify::ConfigChanged => {
                    saw_config = true;
                }
                UiNotify::Toast { message } => {
                    self.toast = Some(make_toast(message));
                }
                UiNotify::OpenSettings => {
                    let already_open = self.settings_open.swap(true, Ordering::AcqRel);
                    if let Some(h) = self.hwnd.get() {
                        show_no_activate(h);
                        self.hud_hwnd_shown = true;
                    }
                    if already_open {
                        ctx.send_viewport_cmd_to(self.settings_id, ViewportCommand::Minimized(false));
                        ctx.send_viewport_cmd_to(self.settings_id, ViewportCommand::Focus);
                    }
                    ctx.request_repaint_of(self.settings_id);
                }
                UiNotify::OpenModeChooser => {
                    let already_open = self.mode_chooser_open.load(Ordering::Acquire);
                    if !already_open {
                        let mode = self.store.nav_display_mode();
                        self.mode_chooser_state
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .reset_for_open(mode);
                    }
                    self.mode_chooser_open.store(true, Ordering::Release);
                    if let Some(h) = self.hwnd.get() {
                        show_no_activate(h);
                        self.hud_hwnd_shown = true;
                    }
                    if already_open {
                        ctx.send_viewport_cmd_to(
                            self.mode_chooser_id,
                            ViewportCommand::Minimized(false),
                        );
                        ctx.send_viewport_cmd_to(self.mode_chooser_id, ViewportCommand::Focus);
                    }
                    ctx.request_repaint_of(self.mode_chooser_id);
                    ctx.request_repaint_of(ViewportId::ROOT);
                }
                UiNotify::ModeChanged => {
                    ctx.request_repaint_of(self.mode_chooser_id);
                    ctx.request_repaint_of(ViewportId::ROOT);
                }
                UiNotify::MobileStateChanged => {
                    ctx.request_repaint_of(self.mode_chooser_id);
                }
                UiNotify::ResetHudPosition => {
                    self.apply_top_center_position();
                }
                UiNotify::ToggleDragLock => {
                    if self.store.is_hud_locked() && self.drag.is_dragging() {
                        self.drag.cancel();
                    }
                    self.sync_click_through(self.hud_alpha > 0.005);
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
        if saw_config {
            // Clear coalescing latch and re-check revision so a mid-drain mutation is never missed.
            self.wake.clear_config_dirty();
            if self.store.revision() != self.cfg_rev {
                let (cfg, rev) = self.store.snapshot_with_revision();
                self.cfg_cache = cfg;
                self.cfg_rev = rev;
            }
        }

        while let Ok(act) = self.shell_action_rx.try_recv() {
            match act {
                ShellAction::ExportDiagnostics => {
                    // Export on a background thread (reads/sanitizes multi-MB logs) and report via toast.
                    let vm = self.view_model.read().unwrap_or_else(|e| e.into_inner()).clone();
                    let audio_st = self.audio.status();
                    let monitors = enumerate_monitors();
                    let paths = self.paths.clone();
                    let gl_renderer = self.gl_renderer.clone();
                    let store = self.store.clone();
                    let lang = self.cfg_cache.general.language;
                    let export_gen = crate::diagnostics::begin_diagnostics_export();
                    self.toast = Some(make_toast(i18n::tr(
                        lang,
                        "正在后台导出诊断包…",
                        "Exporting diagnostics bundle…",
                    )));
                    let spawn_res = std::thread::Builder::new()
                        .name("tj-diag-export".to_string())
                        .spawn(move || {
                            match export_diagnostics_zip(
                                &paths,
                                &gl_renderer,
                                &monitors,
                                &vm,
                                &audio_st,
                            ) {
                                Ok(zip_path) => {
                                    reveal_in_explorer(&zip_path);
                                    let file_name = zip_path
                                        .file_name()
                                        .map(|n| n.to_string_lossy().into_owned())
                                        .unwrap_or_else(|| "diagnostics.zip".to_string());
                                    if crate::diagnostics::is_latest_diagnostics_export(export_gen) {
                                        store.notify_ui(UiNotify::Toast {
                                            message: if lang.is_en() {
                                                format!("Diagnostics exported: {file_name}")
                                            } else {
                                                format!("已导出诊断包：{file_name}")
                                            },
                                        });
                                    }
                                }
                                Err(err) => {
                                    tracing::error!(
                                        err = %crate::diagnostics::sanitize_text(&err.to_string()),
                                        "failed to export diagnostics zip from tray"
                                    );
                                    if crate::diagnostics::is_latest_diagnostics_export(export_gen) {
                                        store.notify_ui(UiNotify::Toast {
                                            message: i18n::tr(
                                                lang,
                                                "导出诊断包失败，请查看日志",
                                                "Diagnostics export failed — check log",
                                            )
                                            .to_string(),
                                        });
                                    }
                                }
                            }
                        });
                    if spawn_res.is_err() {
                        self.toast = Some(make_toast(i18n::tr(
                            lang,
                            "导出诊断包失败，请查看日志",
                            "Diagnostics export failed — check log",
                        )));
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
        self.settings_open.store(false, Ordering::Release);
        self.onboarding_open.store(false, Ordering::Release);
        self.mode_chooser_open.store(false, Ordering::Release);
        if let Some(shutdown) = self.on_shutdown.take() {
            shutdown();
        }
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    fn sync_click_through(&self, want_hud: bool) {
        let locked = self.store.is_hud_locked();
        // Force click-through whenever the HUD is hidden or fading out so an unlocked HUD never
        // intercepts clicks while disappearing.
        let effective_locked = locked || !want_hud || self.hud_alpha <= 0.005;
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
        if self.quit_requested {
            return;
        }
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame_at).as_secs_f32().min(0.1);
        self.last_frame_at = now;

        // Intercept Root close button unless explicit quit requested.
        if ctx.input(|i| i.viewport().close_requested()) && !self.quit_requested {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            if self.nav_mode == NavDisplayMode::Mobile {
                self.store
                    .mutate_config(false, false, |c| c.mobile.lite_hud_enabled = false);
            } else {
                self.store
                    .mutate_config(false, false, |c| c.hud.visible = false);
            }
        }

        self.drain_notifications(ctx);

        // P5: only re-snapshot the config when its revision changed. The pair is read atomically
        // so cfg_cache can never be older than the cfg_rev that hides its staleness.
        if self.store.revision() != self.cfg_rev {
            let (cfg, rev) = self.store.snapshot_with_revision();
            self.cfg_cache = cfg;
            self.cfg_rev = rev;
        }
        let cfg = self.cfg_cache.clone();
        if cfg.general.language != self.last_lang {
            self.last_lang = cfg.general.language;
            self.caption_follow.hold = None;
            self.caption_follow.played_estimate = None;
        }
        self.sync_physical_size_if_needed(ctx, &cfg);
        self.sync_mobile_state(ctx);

        let mut vm = self.view_model.read().unwrap_or_else(|e| e.into_inner()).clone();
        // Keep alert-lamp text aligned with the active UI language during transient T2 lag.
        let is_en = cfg.general.language.is_en();
        for lamp in &mut vm.active_alerts {
            let translated = match lamp.key.as_str() {
                "gpws" => Some(if is_en { "GPWS" } else { "近地" }),
                "stall" => Some(if is_en { "STALL" } else { "失速" }),
                "fire" => Some(if is_en { "FIRE" } else { "火情" }),
                "kitchen_fire" => Some(if is_en { "KITCH FIRE" } else { "厨房火" }),
                "breach" => Some(if is_en { "BRCH" } else { "失压" }),
                "power" => Some(if is_en { "PWR" } else { "跳闸" }),
                "ice" => Some(if is_en { "ICE" } else { "结冰" }),
                "engine" => {
                    let cur = lamp.label.as_str();
                    if cur == "双发" || cur == "ENG L+R" {
                        Some(if is_en { "ENG L+R" } else { "双发" })
                    } else if cur == "左发" || cur == "ENG L" {
                        Some(if is_en { "ENG L" } else { "左发" })
                    } else if cur == "右发" || cur == "ENG R" {
                        Some(if is_en { "ENG R" } else { "右发" })
                    } else {
                        None
                    }
                }
                "threat" => Some(match (lamp.icon == tj_core::AlertIconKind::BirdThreat, is_en) {
                    (true, true) => "BIRD",
                    (true, false) => "鸟群",
                    (false, true) => "THRT",
                    (false, false) => "威胁",
                }),
                _ => None,
            };
            if let Some(txt) = translated {
                lamp.label = txt.to_owned();
            }
        }
        let audio_status = self.audio.status();
        // B1: caption pill follows the real audio playback (falls back to T2's estimate when muted).
        vm.caption_pill = resolve_caption_pill(
            &vm,
            &audio_status,
            cfg.general.language,
            now,
            &mut self.caption_follow,
        );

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

        let mobile_mode = self.nav_mode == NavDisplayMode::Mobile;
        let mobile_lite_enabled = mobile_mode && cfg.mobile.lite_hud_enabled;
        let want_hud = compute_want_hud(
            self.nav_mode,
            &cfg,
            locked,
            self.is_replay,
            unsupported_banner_active,
            in_cockpit,
            vm.standby_p0_wakeup,
            has_active_toast,
            standby_grace_elapsed,
        );

        let lite_active = if mobile_lite_enabled {
            let incoming = select_incoming_message(&vm, cfg.general.language);
            self.lite_hud_anim.update_with_message(incoming, now)
        } else {
            if mobile_mode {
                self.lite_hud_anim = LiteHudAnimState::new();
            }
            false
        };

        if !want_hud && self.drag.is_dragging() {
            self.drag.cancel();
        }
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

        self.sync_click_through(want_hud);

        let child_open = self.settings_open.load(Ordering::Acquire)
            || self.onboarding_open.load(Ordering::Acquire)
            || self.mode_chooser_open.load(Ordering::Acquire);

        // Render Root HUD (draws transparent empty frame when suppressed while child window is open).
        if self.hud_alpha > 0.005 {
            if !self.wake.hud_hwnd_shown.load(Ordering::Acquire) {
                if let Some(h) = self.hwnd.get() {
                    show_no_activate(h);
                    self.hud_hwnd_shown = true;
                    self.wake.hud_hwnd_shown.store(true, Ordering::Release);
                }
            }
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    let lite_connection = match self.mobile_connection {
                        MobileConnectionState::Connected => LiteHudConnection::Connected,
                        MobileConnectionState::Fallback => LiteHudConnection::Fallback,
                        MobileConnectionState::Waiting => LiteHudConnection::Standby,
                    };
                    let now_secs = ctx.input(|i| i.time);
                    let act = if mobile_mode {
                        if mobile_lite_enabled || has_active_toast {
                            render_lite_hud(
                                ui,
                                &vm,
                                &cfg,
                                &mut self.lite_hud_anim,
                                lite_connection,
                                self.hud_alpha,
                                locked || !mobile_lite_enabled,
                                self.toast.as_ref(),
                                now_secs,
                                now,
                            )
                        } else {
                            HudAction::None
                        }
                    } else {
                        render_hud(
                            ui,
                            &vm,
                            &cfg,
                            self.hud_alpha,
                            locked,
                            self.store.is_mic_broadcast_enabled(),
                            matches!(
                                audio_status.mic_device_state,
                                tj_audio::AudioDeviceState::Ready { .. }
                            ),
                            self.toast.as_ref(),
                            now_secs,
                            unsupported_banner_active,
                        )
                    };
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
                            self.toast = Some(make_toast(i18n::tr(
                                cfg.general.language,
                                "已锁定点击穿透",
                                "HUD locked (click-through)",
                            )));
                        }
                    }
                });
        } else {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |_ui| {});
            if !child_open && (self.hud_hwnd_shown || self.wake.hud_hwnd_shown.load(Ordering::Acquire)) {
                if let Some(h) = self.hwnd.get() {
                    hide_hud(h);
                    self.hud_hwnd_shown = false;
                    self.wake.hud_hwnd_shown.store(false, Ordering::Release);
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
            let mode_chooser_flag = Arc::clone(&self.mode_chooser_open);
            let mode_chooser_state_arc = Arc::clone(&self.mode_chooser_state);
            let mode_chooser_id = self.mode_chooser_id;
            let nav_mode = self.nav_mode;
            let mobile_connection = self.mobile_connection;
            let mobile_runtime = self.mobile_runtime();

            let settings_title = if cfg.general.language.is_en() {
                format!("APBU First Officer Settings · v{}", env!("CARGO_PKG_VERSION"))
            } else {
                format!("APBU First Officer 设置 · v{}", env!("CARGO_PKG_VERSION"))
            };
            let settings_builder = ViewportBuilder::default()
                .with_title(settings_title)
                .with_inner_size([920.0, 660.0])
                .with_min_inner_size([800.0, 560.0])
                .with_transparent(false)
                .with_decorations(true)
                .with_taskbar(true)
                .with_active(true);

            let is_replay = self.is_replay;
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
                let mut open_mode_chooser = false;
                let mut st = state_arc.lock().unwrap_or_else(|e| e.into_inner());
                {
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
                        settings_state: &state_arc,
                        is_replay,
                        nav_mode,
                        mobile_connection,
                        on_open_mode_chooser: &mut open_mode_chooser,
                        mobile_runtime: &mobile_runtime,
                    };
                    render_settings(child_ctx, &mut st, &mut sc);
                }
                if reopen_onboarding {
                    let mut onb = onb_state_arc.lock().unwrap_or_else(|e| e.into_inner());
                    onb.step = 0;
                    onb.launch_on_startup =
                        store.snapshot().general.launch_on_startup
                            || crate::startup::read_entry().is_some();
                    onb.error_msg = None;
                    drop(onb);
                    onboarding_flag.store(true, Ordering::Release);
                    child_ctx.request_repaint_of(ViewportId::ROOT);
                }
                if open_mode_chooser {
                    if let Ok(mut ms) = mode_chooser_state_arc.lock() {
                        ms.reset_for_open(store.nav_display_mode());
                    }
                    mode_chooser_flag.store(true, Ordering::Release);
                    child_ctx.request_repaint_of(mode_chooser_id);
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
            let mode_chooser_flag = Arc::clone(&self.mode_chooser_open);
            let mode_chooser_state_arc = Arc::clone(&self.mode_chooser_state);

            let onboarding_title = i18n::tr(
                cfg.general.language,
                "欢迎使用 APBU First Officer · 首次运行引导",
                "Welcome to APBU First Officer · Setup",
            );
            let onboarding_builder = ViewportBuilder::default()
                .with_title(onboarding_title)
                .with_inner_size([760.0, 560.0])
                .with_resizable(false)
                .with_transparent(false)
                .with_decorations(true)
                .with_taskbar(true)
                .with_active(true);

            let is_replay = self.is_replay;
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
                    match render_onboarding(child_ctx, &mut st, &store, is_replay) {
                        OnboardingOutcome::StayOpen => {}
                        OnboardingOutcome::Completed => {
                            open_flag.store(false, Ordering::Release);
                            let mode = store.nav_display_mode();
                            if mode == NavDisplayMode::Choosing || mode == NavDisplayMode::Mobile {
                                if let Ok(mut ms) = mode_chooser_state_arc.lock() {
                                    ms.reset_for_open(mode);
                                }
                                mode_chooser_flag.store(true, Ordering::Release);
                            }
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

        // Deferred opaque Mode Chooser / QR handshake viewport.
        if self.mode_chooser_open.load(Ordering::Acquire) {
            let open_flag = Arc::clone(&self.mode_chooser_open);
            let state_arc = Arc::clone(&self.mode_chooser_state);
            let runtime = self.mobile_runtime();
            let is_replay = self.is_replay;
            let chooser_title = i18n::tr(
                cfg.general.language,
                "APBU First Officer · 选择导航模式",
                "APBU First Officer · Choose Navigation Mode",
            );
            let chooser_builder = ViewportBuilder::default()
                .with_title(chooser_title)
                .with_inner_size([860.0, 660.0])
                .with_min_inner_size([760.0, 560.0])
                .with_transparent(false)
                .with_decorations(true)
                .with_taskbar(true)
                .with_active(true);
            ctx.show_viewport_deferred(
                self.mode_chooser_id,
                chooser_builder,
                move |child_ctx, class| {
                    if matches!(class, ViewportClass::Embedded) {
                        return;
                    }
                    let mc = ModeChooserContext {
                        runtime: runtime.clone(),
                        state: Arc::clone(&state_arc),
                        open: Arc::clone(&open_flag),
                        is_replay,
                    };
                    render_mode_chooser(child_ctx, &mc);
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
            || (want_hud && !standby_grace_elapsed && !in_cockpit)
            || lite_active;

        if needs_anim {
            ctx.request_repaint_after(Duration::from_millis(33));
        } else if self.hud_alpha > 0.005 {
            ctx.request_repaint_after(Duration::from_millis(66));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tj_audio::NowPlaying;
    use tj_core::{
        AlertIconKind, ClipId, EngineDiagnostics, FlightPhase, GuidanceTier, NavViewModel,
        Priority, SessionMode, VoicePackId,
    };

    fn test_vm(muted: bool, updated_at_ms: u64, caption: Option<CaptionPill>) -> UiViewModel {
        UiViewModel {
            updated_at_ms,
            attach_status: AttachStatus::Searching,
            replay: None,
            role: RoleMode::Standby,
            session: SessionMode::Solo,
            crew_count: 1,
            phase: FlightPhase::Lobby,
            guidance_tier: GuidanceTier::Standard,
            active_voice_pack: VoicePackId::ProNav,
            muted,
            nav: NavViewModel::default(),
            telemetry: None,
            checklist: Default::default(),
            active_alerts: Vec::new(),
            caption_pill: caption,
            map: None,
            standby_p0_wakeup: false,
            diagnostics: EngineDiagnostics::default(),
        }
    }

    fn pill(text: &str, clip: ClipId, expires_at_ms: u64) -> CaptionPill {
        CaptionPill {
            text: text.to_string(),
            priority: Priority::P2Normal,
            icon: AlertIconKind::Nav,
            clip_id: clip,
            extra_active_count: 0,
            shown_at_ms: 0,
            expires_at_ms,
        }
    }

    fn now_playing(clip: ClipId, caption: &str, duration_ms: u64) -> NowPlaying {
        NowPlaying {
            seq: 1,
            clip_id: clip,
            caption: Arc::from(caption),
            priority: Priority::P0Critical,
            icon: AlertIconKind::Gpws,
            started_at: Instant::now(),
            duration: Duration::from_millis(duration_ms),
        }
    }

    #[test]
    fn caption_follows_real_playback_and_holds_after_end() {
        let now = Instant::now();
        // T2's 4 s estimate is already gone (e.g. an 8 s sentence or a queued request).
        let vm = test_vm(false, 1_000, None);
        let mut audio = AudioStatus {
            now_playing: Some(now_playing(
                ClipId::GpwsPullUp,
                "近地警告 · 立即拉起！",
                8_000,
            )),
            ..AudioStatus::default()
        };
        let mut follow = CaptionFollow::default();
        let zh = tj_core::UiLanguage::ZhCn;

        let shown = resolve_caption_pill(&vm, &audio, zh, now, &mut follow)
            .expect("the actually playing clip must show its caption");
        assert_eq!(shown.text, "近地警告 · 立即拉起！");
        assert_eq!(shown.priority, Priority::P0Critical);
        assert_eq!(shown.icon, AlertIconKind::Gpws);
        assert_eq!(shown.clip_id, ClipId::GpwsPullUp);

        // Still playing 7.5 s later: caption stays (well past the 4 s estimate).
        let late = now + Duration::from_millis(7_500);
        assert!(resolve_caption_pill(&vm, &audio, zh, late, &mut follow).is_some());

        // Playback ended: held for the 700 ms fade tail, then gone.
        audio.now_playing = None;
        assert!(resolve_caption_pill(
            &vm,
            &audio,
            zh,
            late + Duration::from_millis(500),
            &mut follow
        )
        .is_some());
        assert!(resolve_caption_pill(
            &vm,
            &audio,
            zh,
            late + Duration::from_millis(701),
            &mut follow
        )
        .is_none());
    }

    #[test]
    fn playing_clip_caption_beats_newer_queued_estimate() {
        let now = Instant::now();
        let vm = test_vm(
            false,
            5_000,
            Some(pill("queued line B", ClipId::NavRem50km, 9_000)),
        );
        let audio = AudioStatus {
            now_playing: Some(now_playing(
                ClipId::GpwsPullUp,
                "近地警告 · 立即拉起！",
                3_000,
            )),
            ..AudioStatus::default()
        };
        let mut follow = CaptionFollow::default();
        let shown = resolve_caption_pill(&vm, &audio, tj_core::UiLanguage::ZhCn, now, &mut follow).unwrap();
        assert_eq!(shown.text, "近地警告 · 立即拉起！");
        assert_eq!(shown.clip_id, ClipId::GpwsPullUp);
    }

    #[test]
    fn muted_mode_uses_estimated_pill_lifetime_only() {
        let now = Instant::now();
        let mut vm = test_vm(
            true,
            10_000,
            Some(pill("静音字幕", ClipId::NavRem50km, 14_000)),
        );
        // Ignored while muted: captions follow T2's estimate instead of playback status.
        let audio = AudioStatus {
            now_playing: Some(now_playing(ClipId::GpwsPullUp, "不应显示", 5_000)),
            ..AudioStatus::default()
        };
        let mut follow = CaptionFollow::default();
        let zh = tj_core::UiLanguage::ZhCn;

        let shown = resolve_caption_pill(&vm, &audio, zh, now, &mut follow).unwrap();
        assert_eq!(shown.text, "静音字幕");
        // est clock = 10_000 + elapsed: 3.9 s later still valid, 4.1 s later expired.
        assert!(resolve_caption_pill(
            &vm,
            &audio,
            zh,
            now + Duration::from_millis(3_900),
            &mut follow
        )
        .is_some());
        assert!(resolve_caption_pill(
            &vm,
            &audio,
            zh,
            now + Duration::from_millis(4_100),
            &mut follow
        )
        .is_none());

        // A newer snapshot restarts the estimate from that snapshot's clock.
        vm.updated_at_ms = 14_500;
        vm.caption_pill = Some(pill("新字幕", ClipId::NavRem40km, 18_500));
        let shown = resolve_caption_pill(
            &vm,
            &audio,
            zh,
            now + Duration::from_millis(4_200),
            &mut follow,
        )
        .unwrap();
        assert_eq!(shown.text, "新字幕");
    }

    #[test]
    fn short_clip_fades_out_once_after_audio_ends_instead_of_reviving_from_estimate() {
        let now = Instant::now();
        // Real case: a 1.9 s turn clip whose T2 estimate lives 4 s. The T2 estimate wording
        // deliberately differs from the actual spoken caption (queued swap / dynamic text): the
        // estimate is still owned by the same clip id and must not flash back after the tail.
        let mut vm = test_vm(
            false,
            0,
            Some(pill("前方右转（T2 估算）", ClipId::NavUpcomingTurnRight, 4_000)),
        );
        let mut audio = AudioStatus {
            now_playing: Some(now_playing(
                ClipId::NavUpcomingTurnRight,
                "前方约 1.5 km 准备右转",
                1_900,
            )),
            ..AudioStatus::default()
        };
        let mut follow = CaptionFollow::default();
        let zh = tj_core::UiLanguage::ZhCn;
        assert_eq!(
            resolve_caption_pill(&vm, &audio, zh, now, &mut follow)
                .unwrap()
                .text,
            "前方约 1.5 km 准备右转"
        );
        // Keep refreshing the hold until the clip ends at 1.9 s.
        assert!(resolve_caption_pill(
            &vm,
            &audio,
            zh,
            now + Duration::from_millis(1_900),
            &mut follow
        )
        .is_some());

        // Tail: visible at +500 ms, gone at +701 ms even though T2's estimate runs to 4 s.
        audio.now_playing = None;
        assert!(resolve_caption_pill(
            &vm,
            &audio,
            zh,
            now + Duration::from_millis(2_400),
            &mut follow
        )
        .is_some());
        assert!(resolve_caption_pill(
            &vm,
            &audio,
            zh,
            now + Duration::from_millis(2_601),
            &mut follow
        )
        .is_none());
        // T2 keeps emitting snapshots with the same (still unexpired) estimate: stays hidden.
        vm.updated_at_ms = 2_700;
        assert!(resolve_caption_pill(
            &vm,
            &audio,
            zh,
            now + Duration::from_millis(3_000),
            &mut follow
        )
        .is_none());

        // A genuinely new caption still shows through the estimate fallback.
        vm.caption_pill = Some(pill("前方左转", ClipId::NavUpcomingTurnLeft, 7_000));
        assert_eq!(
            resolve_caption_pill(&vm, &audio, zh, now + Duration::from_millis(3_100), &mut follow)
                .unwrap()
                .text,
            "前方左转"
        );

        // Muted mode ignores playback and only uses the estimate lifetime.
        vm.muted = true;
        vm.caption_pill = Some(pill("静音字幕", ClipId::NavRem40km, 8_000));
        assert_eq!(
            resolve_caption_pill(&vm, &audio, zh, now + Duration::from_millis(3_200), &mut follow)
                .unwrap()
                .text,
            "静音字幕"
        );
    }

    #[test]
    fn local_mute_with_mic_broadcast_follows_now_playing_caption() {
        let now = Instant::now();
        let vm = test_vm(
            true,
            10_000,
            Some(pill("旧估算字幕", ClipId::NavUpcomingRidgeClimb, 5_000)),
        );
        let audio = AudioStatus {
            active_pack: tj_core::VoicePackId::ProNav,
            mic_broadcast_enabled: true,
            now_playing: Some(now_playing(
                ClipId::NavUpcomingRidgeClimb,
                "前方山脊拉升",
                8_200,
            )),
            ..AudioStatus::default()
        };
        let mut follow = CaptionFollow::default();
        assert_eq!(
            resolve_caption_pill(&vm, &audio, tj_core::UiLanguage::ZhCn, now, &mut follow)
                .unwrap()
                .text,
            "前方山脊拉升",
            "local mute with active public mic broadcast must keep following real now_playing"
        );
    }

    #[test]
    fn mismatched_pack_language_hides_stale_now_playing_caption() {
        let now = Instant::now();
        let vm = test_vm(false, 1_000, None);
        let mut audio = AudioStatus {
            active_pack: tj_core::VoicePackId::ProNav,
            now_playing: Some(now_playing(ClipId::GpwsPullUp, "近地警告", 3_000)),
            ..AudioStatus::default()
        };
        let mut follow = CaptionFollow::default();
        assert!(resolve_caption_pill(
            &vm,
            &audio,
            tj_core::UiLanguage::EnUs,
            now,
            &mut follow
        )
        .is_none());
        audio.active_pack = tj_core::VoicePackId::ProNavEn;
        audio.now_playing = Some(now_playing(ClipId::GpwsPullUp, "PULL UP", 3_000));
        assert_eq!(
            resolve_caption_pill(&vm, &audio, tj_core::UiLanguage::EnUs, now, &mut follow)
                .unwrap()
                .text,
            "PULL UP"
        );
    }

    #[test]
    fn config_changed_notifications_are_coalesced() {
        let (tx, rx) = bounded(8);
        let wake = AppUiWake::new(
            Arc::new(HudHwnd::new()),
            tx,
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        );
        wake.notify(UiNotify::ConfigChanged);
        wake.notify(UiNotify::ConfigChanged);
        wake.notify(UiNotify::ConfigChanged);
        assert!(matches!(rx.try_recv(), Ok(UiNotify::ConfigChanged)));
        assert!(
            rx.try_recv().is_err(),
            "repeated ConfigChanged must be coalesced until drained"
        );

        // Other events still pass through while ConfigChanged is armed.
        wake.notify(UiNotify::Toast {
            message: "hi".to_string(),
        });
        assert!(matches!(rx.try_recv(), Ok(UiNotify::Toast { .. })));

        wake.clear_config_dirty();
        wake.notify(UiNotify::ConfigChanged);
        assert!(matches!(rx.try_recv(), Ok(UiNotify::ConfigChanged)));
    }

    #[test]
    fn config_changed_latch_resets_when_notify_channel_is_full() {
        let (tx, rx) = bounded(1);
        let wake = AppUiWake::new(
            Arc::new(HudHwnd::new()),
            tx,
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        );
        // Fill the single slot with an unrelated event so the next try_send fails.
        wake.notify(UiNotify::Toast {
            message: "fill".to_string(),
        });
        wake.notify(UiNotify::ConfigChanged);
        assert!(matches!(rx.try_recv(), Ok(UiNotify::Toast { .. })));
        assert!(
            rx.try_recv().is_err(),
            "the ConfigChanged dropped on a full channel must not be queued"
        );

        // The coalescing latch must have been released when the send failed, otherwise every
        // future ConfigChanged would be swallowed forever.
        wake.notify(UiNotify::ConfigChanged);
        assert!(matches!(rx.try_recv(), Ok(UiNotify::ConfigChanged)));
    }

    #[test]
    fn choosing_mode_never_shows_hud_before_selection() {
        let mut cfg = tj_core::UserConfig::default();
        cfg.hud.visible = true;
        cfg.hud.auto_show_cockpit_only = false;
        cfg.mobile.lite_hud_enabled = true;

        assert!(!compute_initial_want_hud(NavDisplayMode::Choosing, &cfg, false));
        assert!(!compute_initial_want_hud(NavDisplayMode::Choosing, &cfg, true));
        assert!(!compute_want_hud(
            NavDisplayMode::Choosing,
            &cfg,
            false,
            true,
            true,
            true,
            true,
            true,
            false,
        ));
        assert!(compute_want_hud(
            NavDisplayMode::Hud,
            &cfg,
            true,
            false,
            false,
            true,
            false,
            false,
            false,
        ));
        assert!(compute_want_hud(
            NavDisplayMode::Mobile,
            &cfg,
            true,
            false,
            false,
            false,
            false,
            false,
            true,
        ));
        cfg.mobile.lite_hud_enabled = false;
        assert!(!compute_want_hud(
            NavDisplayMode::Mobile,
            &cfg,
            true,
            false,
            false,
            true,
            true,
            false,
            false,
        ));
        assert!(compute_want_hud(
            NavDisplayMode::Mobile,
            &cfg,
            true,
            false,
            false,
            true,
            true,
            true,
            false,
        ));
    }
}
