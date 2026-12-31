//! Desktop pre-flight mode chooser + phone QR handshake viewport.
//!
//! Step A is the fixed pre-flight ritual choosing between Desktop HUD and the Mobile
//! Navigator. Step B starts (or reuses) the LAN mobile server and renders the pairing QR,
//! LAN URL, multi-NIC selector, live connection state and firewall guidance in place.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use egui::{
    pos2, vec2, Align, Color32, Context, CornerRadius, Frame, Layout, Rect, RichText, ScrollArea,
    Sense, Stroke, Ui, ViewportId,
};
use tj_audio::VoiceOutput;
use tj_core::{NavDisplayMode, UiLanguage, UiTheme, UiViewModel};

use crate::config_store::{AppConfigStore, UiNotify};
use crate::mobile::{
    encode_qr, MobileConnectionState, MobileDesktopEvent, MobileServerHandle, MobileServerParams,
    MobileUiSnapshot, QrMatrix,
};
use crate::ui::controls::{accent_button, ghost_button, hairline, segmented_control, signal_pill};
use crate::ui::fonts::bold_family;
use crate::ui::i18n::{mobile_connection_label, tr};
use crate::ui::theme::{apply_settings_visuals, color_with_alpha, palette};

/// Viewport id shared by the app shell and the wake handle.
pub fn mode_chooser_viewport_id() -> ViewportId {
    ViewportId::from_hash_of("tj_mode_chooser_viewport")
}

/// How long the pairing-success feedback stays visible before auto-hiding to the tray.
const PAIR_SUCCESS_HOLD: Duration = Duration::from_millis(1200);

/// Startup window / runtime mode decision derived from CLI flags and persisted onboarding state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartupPlan {
    pub initial_mode: NavDisplayMode,
    pub open_onboarding: bool,
    pub open_settings: bool,
    pub open_mode_chooser: bool,
}

/// Pure startup state machine:
/// - first launch (not replay, not silent, onboarding incomplete) -> Onboarding first; the mode
///   chooser (or QR step for `--mode mobile`) opens automatically afterwards;
/// - returning manual launch / replay without `--mode` -> open the mode chooser;
/// - `--mode hud` -> enter HUD mode directly;
/// - `--mode mobile` (non-silent) -> enter Mobile mode and open Step 2 QR pairing window;
/// - `--silent` -> stay in the tray with no windows (defaults to HUD so autostart is armed).
pub fn plan_startup(
    is_replay: bool,
    silent: bool,
    onboarding_completed: bool,
    open_settings_on_start: bool,
    cli_mode: Option<NavDisplayMode>,
) -> StartupPlan {
    if silent {
        return StartupPlan {
            initial_mode: cli_mode.unwrap_or(NavDisplayMode::Hud),
            open_onboarding: false,
            open_settings: false,
            open_mode_chooser: false,
        };
    }
    let initial_mode = cli_mode.unwrap_or(NavDisplayMode::Choosing);
    if !onboarding_completed && !is_replay {
        return StartupPlan {
            initial_mode,
            open_onboarding: true,
            open_settings: false,
            open_mode_chooser: false,
        };
    }
    match cli_mode {
        Some(NavDisplayMode::Mobile) => StartupPlan {
            initial_mode: NavDisplayMode::Mobile,
            open_onboarding: false,
            open_settings: false,
            open_mode_chooser: true,
        },
        Some(_) => StartupPlan {
            initial_mode,
            open_onboarding: false,
            open_settings: !is_replay && open_settings_on_start,
            open_mode_chooser: false,
        },
        None => StartupPlan {
            initial_mode: NavDisplayMode::Choosing,
            open_onboarding: false,
            open_settings: false,
            open_mode_chooser: true,
        },
    }
}

/// Owns shared handles needed to start / stop the mobile LAN server from the UI thread.
#[derive(Clone)]
pub struct MobileRuntime {
    store: AppConfigStore,
    audio: Arc<dyn VoiceOutput>,
    view_model: Arc<RwLock<UiViewModel>>,
    themes_dir: PathBuf,
    is_replay: bool,
    server_slot: Arc<Mutex<Option<MobileServerHandle>>>,
}

impl MobileRuntime {
    pub fn new(
        store: AppConfigStore,
        audio: Arc<dyn VoiceOutput>,
        view_model: Arc<RwLock<UiViewModel>>,
        themes_dir: PathBuf,
        is_replay: bool,
        server_slot: Arc<Mutex<Option<MobileServerHandle>>>,
    ) -> Self {
        Self {
            store,
            audio,
            view_model,
            themes_dir,
            is_replay,
            server_slot,
        }
    }

    pub fn snapshot(&self) -> Option<MobileUiSnapshot> {
        self.server_slot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|handle| handle.snapshot())
    }

    /// Starts the LAN server if it is not already running, returning the latest snapshot.
    pub fn ensure_started(&self) -> Result<MobileUiSnapshot, String> {
        let mut slot = self
            .server_slot
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(handle) = slot.as_ref() {
            if handle.is_running() {
                return Ok(handle.snapshot());
            }
        }
        if let Some(stale) = slot.take() {
            stale.shutdown();
        }
        let store_cb = self.store.clone();
        let callback = Arc::new(move |event: MobileDesktopEvent| {
            tracing::debug!(?event, "mobile desktop event");
            store_cb.notify_ui(UiNotify::MobileStateChanged);
        });
        let params = MobileServerParams::new(
            self.store.clone(),
            Arc::clone(&self.audio),
            Arc::clone(&self.view_model),
            self.themes_dir.clone(),
            self.is_replay,
        )
        .with_desktop_callback(callback);
        let handle = MobileServerHandle::start(params).map_err(|err| {
            tracing::error!(%err, "failed to start mobile navigator server");
            err.to_string()
        })?;
        let snapshot = handle.snapshot();
        *slot = Some(handle);
        Ok(snapshot)
    }

    /// Stops the LAN server, releasing the port and clearing remote audio sink/suppression.
    pub fn stop(&self) {
        let handle = self
            .server_slot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(handle) = handle {
            handle.shutdown();
        }
    }

    pub fn refresh_interfaces(&self) {
        let slot = self.server_slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(handle) = slot.as_ref() {
            handle.refresh_interfaces();
        }
    }

    pub fn refresh_themes(&self) -> bool {
        let slot = self.server_slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(handle) = slot.as_ref() {
            handle.refresh_themes();
            true
        } else {
            false
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModeChooserStep {
    #[default]
    Choice,
    QrHandshake,
}

#[derive(Default)]
pub struct ModeChooserState {
    step: ModeChooserStep,
    copied_at: Option<Instant>,
    qr_cache: Option<(String, Result<QrMatrix, String>)>,
    error: Option<String>,
    pair_watch_armed: bool,
    watch_initialized: bool,
    connected_at: Option<Instant>,
}

impl ModeChooserState {
    /// Prepares the chooser whenever it is opened: mobile mode jumps straight to the QR page,
    /// anything else starts at the two-card choice step.
    pub fn reset_for_open(&mut self, mode: NavDisplayMode) {
        self.step = if mode == NavDisplayMode::Mobile {
            ModeChooserStep::QrHandshake
        } else {
            ModeChooserStep::Choice
        };
        self.copied_at = None;
        self.qr_cache = None;
        self.error = None;
        self.pair_watch_armed = false;
        self.watch_initialized = false;
        self.connected_at = None;
    }

    fn begin_qr(&mut self) {
        self.step = ModeChooserStep::QrHandshake;
        self.copied_at = None;
        self.qr_cache = None;
        self.error = None;
        self.pair_watch_armed = false;
        self.watch_initialized = false;
        self.connected_at = None;
    }

    /// Tracks the Waiting -> Connected transition while the QR page is open.
    ///
    /// Returns `true` once the ~1.2 s success feedback has elapsed and the window should hide.
    pub fn observe_connection(&mut self, connection: MobileConnectionState, now: Instant) -> bool {
        if !self.watch_initialized {
            self.watch_initialized = true;
            self.pair_watch_armed = connection != MobileConnectionState::Connected;
        }
        if self.pair_watch_armed && connection == MobileConnectionState::Connected {
            self.pair_watch_armed = false;
            self.connected_at = Some(now);
        }
        self.connected_at
            .is_some_and(|at| now.saturating_duration_since(at) >= PAIR_SUCCESS_HOLD)
    }

    pub fn has_success_feedback(&self) -> bool {
        self.connected_at.is_some()
    }
}

pub struct ModeChooserContext {
    pub runtime: MobileRuntime,
    pub state: Arc<Mutex<ModeChooserState>>,
    pub open: Arc<AtomicBool>,
    pub is_replay: bool,
}

/// Renders the mode chooser viewport (deferred viewport owned by `ApbuFirstOfficerApp`).
pub fn render_mode_chooser(ctx: &Context, mc: &ModeChooserContext) {
    let cfg = mc.runtime.store.snapshot();
    let lang = cfg.general.language;
    let theme = cfg.general.theme;
    apply_settings_visuals(ctx, theme);

    if ctx.input(|i| i.viewport().close_requested()) {
        let step = mc.state.lock().unwrap_or_else(|e| e.into_inner()).step;
        if step == ModeChooserStep::Choice
            && mc.runtime.store.nav_display_mode() == NavDisplayMode::Choosing
        {
            mc.runtime.store.enter_hud_mode();
            mc.runtime.store.notify_ui(UiNotify::Toast {
                message: tr(
                    lang,
                    "已进入桌面 HUD 模式（可在托盘或设置中切换）",
                    "Entered Desktop HUD mode (switch anytime from tray or Settings)",
                )
                .to_string(),
            });
        }
        mc.open.store(false, Ordering::Release);
        ctx.request_repaint_of(ViewportId::ROOT);
        return;
    }

    let mut state = mc.state.lock().unwrap_or_else(|e| e.into_inner());
    let mut close_after = false;

    ctx.layer_painter(egui::LayerId::background()).rect_filled(
        ctx.content_rect(),
        0.0,
        palette().bg_window,
    );

    let step_label = match state.step {
        ModeChooserStep::Choice => tr(lang, "起飞前流程 · 1 / 2", "Pre-Flight · 1 / 2"),
        ModeChooserStep::QrHandshake => tr(lang, "手机扫码配对 · 2 / 2", "Phone Pairing · 2 / 2"),
    };
    egui::TopBottomPanel::top("mode_chooser_top")
        .show_separator_line(false)
        .frame(Frame::new().fill(palette().bg_window).inner_margin(egui::Margin {
            left: 28,
            right: 28,
            top: 14,
            bottom: 8,
        }))
        .show(ctx, |ui| {
            render_top_bar(ui, lang, theme, &mc.runtime.store, step_label);
        });

    egui::CentralPanel::default()
        .frame(Frame::new().fill(palette().bg_window).inner_margin(egui::Margin {
            left: 28,
            right: 28,
            top: 8,
            bottom: 18,
        }))
        .show(ctx, |ui| {
            ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match state.step {
                ModeChooserStep::Choice => {
                    render_choice_step(ui, lang, mc, &mut state, &mut close_after)
                }
                ModeChooserStep::QrHandshake => {
                    render_qr_step(ui, lang, mc, &mut state, &mut close_after)
                }
            });
        });

    if close_after {
        mc.open.store(false, Ordering::Release);
        ctx.request_repaint_of(ViewportId::ROOT);
    }
}

fn render_top_bar(
    ui: &mut Ui,
    lang: UiLanguage,
    theme: UiTheme,
    store: &AppConfigStore,
    step_label: &str,
) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("APBU First Officer")
                .family(bold_family())
                .size(14.0)
                .color(palette().text_primary),
        );
        ui.label(
            RichText::new(format!("· {step_label}"))
                .size(12.0)
                .color(palette().text_tertiary),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let lang_idx = if lang.is_en() { 1 } else { 0 };
            ui.allocate_ui(vec2(108.0, 34.0), |ui| {
                if let Some(new_idx) =
                    segmented_control(ui, "mode_chooser_lang_seg", &["中文", "EN"], lang_idx)
                {
                    let next = if new_idx == 1 {
                        UiLanguage::EnUs
                    } else {
                        UiLanguage::ZhCn
                    };
                    if next != lang {
                        store.mutate_config(false, false, |c| {
                            c.general.language = next;
                        });
                    }
                }
            });
            ui.add_space(6.0);
            let theme_idx = if theme.is_light() { 1 } else { 0 };
            let labels = if lang.is_en() {
                ["Dark", "Light"]
            } else {
                ["深色", "浅色"]
            };
            ui.allocate_ui(vec2(108.0, 34.0), |ui| {
                if let Some(new_idx) =
                    segmented_control(ui, "mode_chooser_theme_seg", &labels, theme_idx)
                {
                    let next = if new_idx == 1 {
                        UiTheme::Light
                    } else {
                        UiTheme::Dark
                    };
                    if next != theme {
                        store.mutate_config(false, false, |c| {
                            c.general.theme = next;
                        });
                    }
                }
            });
        });
    });
}

fn render_choice_step(
    ui: &mut Ui,
    lang: UiLanguage,
    mc: &ModeChooserContext,
    state: &mut ModeChooserState,
    close_after: &mut bool,
) {
    ui.add_space(10.0);
    ui.label(
        RichText::new(tr(
            lang,
            "起飞前，请选择导航模式",
            "Before Takeoff — Choose Your Navigation Mode",
        ))
        .family(bold_family())
        .size(26.0)
        .color(palette().text_primary),
    );
    ui.add_space(5.0);
    ui.label(
        RichText::new(tr(
            lang,
            "固定起飞前仪式：二选一，不提供跳过。进入后仍可随时在系统托盘或设置中切换。",
            "Fixed pre-flight ritual: pick one, no skipping. You can switch anytime from the tray or Settings.",
        ))
        .size(12.5)
        .color(palette().text_secondary),
    );
    ui.add_space(18.0);

    let mut pick_hud = false;
    let mut pick_mobile = false;
    ui.columns(2, |cols| {
        pick_hud = mode_card(
            &mut cols[0],
            palette().accent,
            tr(lang, "桌面 HUD 模式", "Desktop HUD Mode"),
            tr(
                lang,
                "在游戏画面顶部显示完整车机悬浮条，适合单屏 / 多屏桌面游玩。",
                "Full car-navigation HUD anchored atop the game for desktop play.",
            ),
            &[
                tr(lang, "完整 540×116 车机悬浮条", "Full 540×116 car-nav HUD"),
                tr(
                    lang,
                    "偏航、威胁与险情实时提示",
                    "Real-time off-route, threat & alert callouts",
                ),
                tr(
                    lang,
                    "语音与悬浮条同时呈现",
                    "Voice callouts together with the HUD",
                ),
            ],
            tr(lang, "进入桌面 HUD 模式", "Enter Desktop HUD"),
        );
        pick_mobile = mode_card(
            &mut cols[1],
            palette().signal_ok,
            tr(lang, "手机航空导航仪", "Mobile Navigator"),
            tr(
                lang,
                "手机扫码变成专属航空导航仪；电脑端完整 HUD 默认隐藏，可选灵动岛简易 HUD。",
                "Turn your phone into a live aviation navigator; full desktop HUD hides by default with an optional lite island HUD.",
            ),
            &[
                tr(
                    lang,
                    "手机扫码即连 · 实时移动航图 + 语音",
                    "Scan to pair · live mobile map + audio",
                ),
                tr(
                    lang,
                    "电脑端完整 HUD 默认隐藏",
                    "Full desktop HUD hidden by default",
                ),
                tr(
                    lang,
                    "可选桌面顶部灵动岛简易 HUD",
                    "Optional lite dynamic-island HUD",
                ),
            ],
            tr(lang, "使用手机航空导航仪", "Use Mobile Navigator"),
        );
    });

    if let Some(err) = state.error.as_deref() {
        ui.add_space(10.0);
        ui.label(
            RichText::new(err)
                .size(12.5)
                .color(palette().signal_crit),
        );
    }
    ui.add_space(14.0);
    ui.label(
        RichText::new(tr(
            lang,
            "提示：模式选择只对本次运行生效；每次启动都会确认一次（也可用 --mode hud|mobile 跳过）。",
            "Tip: the choice applies to this run; each launch confirms it (or pass --mode hud|mobile to skip).",
        ))
        .size(11.5)
        .color(palette().text_tertiary),
    );

    if pick_hud {
        mc.runtime.store.enter_hud_mode();
        *close_after = true;
    } else if pick_mobile {
        match mc.runtime.ensure_started() {
            Ok(snap) => {
                if mc.runtime.store.snapshot().mobile.preferred_lan_ip.is_none() {
                    if let Some(ip) = snap.selected_ip {
                        mc.runtime.store.mutate_config(false, false, |c| {
                            if c.mobile.preferred_lan_ip.is_none() {
                                c.mobile.preferred_lan_ip = Some(ip.to_string());
                            }
                        });
                    }
                }
                mc.runtime.store.set_nav_display_mode(NavDisplayMode::Mobile);
                state.error = None;
                state.begin_qr();
            }
            Err(err) => {
                state.error = Some(if lang.is_en() {
                    format!("Failed to start mobile server: {err}")
                } else {
                    format!("启动手机导航服务失败：{err}")
                });
            }
        }
    }
}

fn mode_card(
    ui: &mut Ui,
    accent: Color32,
    title: &str,
    tagline: &str,
    bullets: &[&str],
    button_label: &str,
) -> bool {
    let mut clicked = false;
    Frame::new()
        .fill(palette().surface)
        .stroke(Stroke::new(1.0_f32, palette().hairline))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(18.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(268.0);
            ui.label(
                RichText::new(title)
                    .family(bold_family())
                    .size(20.0)
                    .color(palette().text_primary),
            );
            ui.add_space(6.0);
            ui.add(
                egui::Label::new(RichText::new(tagline).size(12.5).color(palette().text_secondary))
                    .wrap(),
            );
            ui.add_space(12.0);
            hairline(ui);
            ui.add_space(10.0);
            for bullet in bullets {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 3.0, accent);
                    ui.add(
                        egui::Label::new(
                            RichText::new(*bullet)
                                .size(12.5)
                                .color(palette().text_primary),
                        )
                        .wrap(),
                    );
                });
                ui.add_space(5.0);
            }
            let remaining = (ui.available_height() - 42.0).max(8.0);
            ui.add_space(remaining);
            if accent_button(ui, button_label, vec2(ui.available_width(), 38.0)) {
                clicked = true;
            }
        });
    clicked
}

fn render_qr_step(
    ui: &mut Ui,
    lang: UiLanguage,
    mc: &ModeChooserContext,
    state: &mut ModeChooserState,
    close_after: &mut bool,
) {
    if mc.runtime.store.nav_display_mode() != NavDisplayMode::Mobile {
        *close_after = true;
        return;
    }
    let snap = match mc.runtime.snapshot() {
        Some(snap) => Some(snap),
        None => match mc.runtime.ensure_started() {
            Ok(snap) => Some(snap),
            Err(err) => {
                state.error = Some(if lang.is_en() {
                    format!("Failed to start mobile server: {err}")
                } else {
                    format!("启动手机导航服务失败：{err}")
                });
                None
            }
        },
    };

    if let Some(snapshot) = &snap {
        let now = Instant::now();
        if state.observe_connection(snapshot.connection, now) {
            *close_after = true;
            state.watch_initialized = false;
            state.connected_at = None;
        }
    }

    ui.add_space(4.0);
    ui.label(
        RichText::new(tr(
            lang,
            "手机航空导航仪 · 扫码连接",
            "Mobile Navigator · Scan to Connect",
        ))
        .family(bold_family())
        .size(24.0)
        .color(palette().text_primary),
    );
    ui.add_space(3.0);
    ui.label(
        RichText::new(tr(
            lang,
            "用手机相机或浏览器扫描二维码，即可把手机变成实时航空导航仪。",
            "Scan the QR code with your phone camera or browser to turn it into a live aviation navigator.",
        ))
        .size(12.5)
        .color(palette().text_secondary),
    );
    ui.add_space(14.0);

    let Some(snapshot) = snap else {
        if let Some(err) = state.error.as_deref() {
            ui.label(
                RichText::new(err)
                    .size(12.5)
                    .color(palette().signal_crit),
            );
        }
        if ghost_button(ui, tr(lang, "返回 HUD", "Back to HUD"), vec2(130.0, 36.0)) {
            mc.runtime.store.enter_hud_mode();
            *close_after = true;
        }
        ui.ctx().request_repaint_after(Duration::from_millis(250));
        return;
    };

    let now = Instant::now();
    let mut switch_to_hud = false;
    let mut copy_url = false;

    ui.columns(2, |cols| {
        Frame::new()
            .fill(Color32::WHITE)
            .stroke(Stroke::new(1.0_f32, palette().hairline))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(16.0)
            .show(&mut cols[0], |ui| {
                ui.set_width(ui.available_width());
                if snapshot.selected_ip.is_none() {
                    ui.vertical_centered(|ui| {
                        ui.add_space(40.0);
                        ui.label(
                            RichText::new(tr(
                                lang,
                                "未检测到局域网网卡",
                                "No LAN adapter detected",
                            ))
                            .size(14.0)
                            .strong()
                            .color(Color32::from_rgb(0xB4, 0x53, 0x09)),
                        );
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(tr(
                                lang,
                                "请连接 Wi-Fi 或网线后点击右侧“刷新网卡”。",
                                "Connect to Wi-Fi or Ethernet, then click Refresh Adapters.",
                            ))
                            .size(11.5)
                            .color(Color32::from_rgb(0x47, 0x55, 0x69)),
                        );
                        ui.add_space(40.0);
                    });
                } else {
                    let url = snapshot.pairing_url.clone();
                    if state.qr_cache.as_ref().map(|(u, _)| u.as_str()) != Some(url.as_str()) {
                        state.qr_cache =
                            Some((url.clone(), encode_qr(&url).map_err(|e| e.to_string())));
                    }
                    let matrix_result = state
                        .qr_cache
                        .as_ref()
                        .map(|(_, result)| result.clone())
                        .unwrap_or_else(|| Err("QR unavailable".to_string()));
                    match matrix_result {
                        Ok(matrix) => {
                            ui.vertical_centered(|ui| {
                                draw_qr(ui, &matrix, 320.0);
                            });
                            ui.add_space(8.0);
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new(tr(lang, "手机扫码打开导航仪", "Scan with your phone"))
                                        .size(12.0)
                                        .color(Color32::from_rgb(0x33, 0x41, 0x55)),
                                );
                                ui.label(
                                    RichText::new(tr(
                                        lang,
                                        "与电脑保持同一 Wi-Fi / 局域网",
                                        "Keep phone and PC on the same Wi-Fi / LAN",
                                    ))
                                    .size(11.0)
                                    .color(Color32::from_rgb(0x64, 0x74, 0x8B)),
                                );
                            });
                        }
                        Err(err) => {
                            ui.label(
                                RichText::new(tr(lang, "二维码生成失败", "Failed to generate QR code"))
                                    .size(13.0)
                                    .color(Color32::from_rgb(0xB9, 0x1C, 0x1C)),
                            );
                            ui.label(
                                RichText::new(err)
                                    .size(11.0)
                                    .color(Color32::from_rgb(0x33, 0x41, 0x55)),
                            );
                        }
                    }
                }
            });

        cols[1].vertical(|ui| {
            ui.label(
                RichText::new(tr(lang, "配对链接", "Pairing URL"))
                    .size(12.0)
                    .color(palette().text_tertiary),
            );
            Frame::new()
                .fill(palette().surface_inset)
                .stroke(Stroke::new(1.0_f32, palette().hairline))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(10.0)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        egui::Label::new(
                            RichText::new(&snapshot.pairing_url)
                                .monospace()
                                .size(11.5)
                                .color(palette().text_primary),
                        )
                        .selectable(true)
                        .wrap(),
                    );
                });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let copied_recently = state
                    .copied_at
                    .is_some_and(|t| t.elapsed() < Duration::from_millis(1500));
                let copy_label = if copied_recently {
                    tr(lang, "已复制链接", "Link Copied")
                } else {
                    tr(lang, "一键复制链接", "Copy Link")
                };
                if ghost_button(ui, copy_label, vec2(120.0, 30.0)) {
                    copy_url = true;
                }
                if ghost_button(ui, tr(lang, "刷新网卡", "Refresh NICs"), vec2(104.0, 30.0)) {
                    mc.runtime.refresh_interfaces();
                }
            });

            ui.add_space(10.0);
            ui.label(
                RichText::new(tr(lang, "局域网网卡", "LAN Interface"))
                    .size(12.0)
                    .color(palette().text_tertiary),
            );
            let selected_label = snapshot
                .interfaces
                .iter()
                .find(|iface| Some(iface.ip) == snapshot.selected_ip)
                .map(|iface| format!("{} · {}", iface.name, iface.ip))
                .unwrap_or_else(|| {
                    tr(lang, "未检测到局域网网卡", "No LAN interface detected").to_string()
                });
            egui::ComboBox::from_id_salt("mode_chooser_nic_combo")
                .width(ui.available_width().clamp(180.0, 420.0))
                .selected_text(selected_label)
                .show_ui(ui, |ui| {
                    for iface in &snapshot.interfaces {
                        let is_sel = Some(iface.ip) == snapshot.selected_ip;
                        let mut suffix = String::new();
                        if iface.is_recommended {
                            suffix.push_str(tr(lang, " · 推荐", " · Recommended"));
                        }
                        if iface.is_virtual {
                            suffix.push_str(tr(lang, " · 虚拟", " · Virtual"));
                        }
                        let label = format!("{} · {}{}", iface.name, iface.ip, suffix);
                        if ui.selectable_label(is_sel, label).clicked() && !is_sel {
                            let ip_str = iface.ip.to_string();
                            mc.runtime.store.mutate_config(false, false, |c| {
                                c.mobile.preferred_lan_ip = Some(ip_str);
                            });
                            mc.runtime.refresh_interfaces();
                        }
                    }
                });
            if snapshot.interfaces.is_empty() {
                ui.label(
                    RichText::new(tr(
                        lang,
                        "请先连接 Wi-Fi 或网线后再刷新。",
                        "Connect Wi-Fi or Ethernet, then refresh.",
                    ))
                    .size(11.5)
                    .color(palette().signal_warn),
                );
            }

            ui.add_space(12.0);
            let (dot, status_txt) = match snapshot.connection {
                MobileConnectionState::Waiting => (
                    palette().signal_warn,
                    tr(
                        lang,
                        "等待手机扫码配对…",
                        "Waiting for phone to scan and pair…",
                    ),
                ),
                MobileConnectionState::Connected => {
                    (palette().signal_ok, tr(lang, "手机已连接", "Phone connected"))
                }
                MobileConnectionState::Fallback => (
                    palette().signal_warn,
                    tr(
                        lang,
                        "手机心跳超时 · 已临时切回电脑播报",
                        "Phone heartbeat lost · PC audio active",
                    ),
                ),
            };
            Frame::new()
                .fill(palette().surface)
                .stroke(Stroke::new(1.0_f32, palette().hairline))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(10.0)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 4.0, dot);
                        ui.label(
                            RichText::new(status_txt)
                                .size(12.5)
                                .color(palette().text_primary),
                        );
                    });
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(format!(
                            "{}: {}",
                            tr(lang, "当前状态", "Connection"),
                            mobile_connection_label(snapshot.connection, lang)
                        ))
                        .size(11.5)
                        .color(palette().text_tertiary),
                    );
                });

            if state.has_success_feedback() {
                ui.add_space(10.0);
                Frame::new()
                    .fill(color_with_alpha(palette().signal_ok, 0.14))
                    .stroke(Stroke::new(
                        1.0_f32,
                        color_with_alpha(palette().signal_ok, 0.5),
                    ))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(12.0)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new(tr(
                                lang,
                                "配对成功！请在手机端轻点开启语音，窗口即将收进系统托盘…",
                                "Paired! Tap to enable audio on your phone — minimizing to tray…",
                            ))
                            .family(bold_family())
                            .size(12.5)
                            .color(palette().signal_ok),
                        );
                    });
            }

            if mc.is_replay {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    signal_pill(
                        ui,
                        tr(lang, "离线回放遥测", "Replay Telemetry"),
                        palette().signal_replay,
                    );
                    ui.label(
                        RichText::new(tr(
                            lang,
                            "手机端显示的是回放快照数据",
                            "Phone shows replay snapshot data",
                        ))
                        .size(11.5)
                        .color(palette().text_tertiary),
                    );
                });
            }

            ui.add_space(10.0);
            ui.add(
                egui::Label::new(
                    RichText::new(tr(
                        lang,
                        "首次连接若手机无法打开页面：请在 Windows 防火墙提示中允许访问并勾选「专用网络」，同时确认手机与电脑位于同一局域网。",
                        "If the phone cannot open the page: allow access in the Windows Firewall prompt and check “Private networks”; make sure both devices share the same LAN.",
                    ))
                    .size(11.5)
                    .color(palette().text_tertiary),
                )
                .wrap(),
            );

            if let Some(err) = state.error.as_deref() {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(err)
                        .size(12.0)
                        .color(palette().signal_crit),
                );
            }

            ui.add_space(16.0);
            if ghost_button(ui, tr(lang, "返回 HUD", "Back to HUD"), vec2(130.0, 36.0)) {
                switch_to_hud = true;
            }
        });
    });

    if copy_url {
        ui.ctx().copy_text(snapshot.pairing_url.clone());
        state.copied_at = Some(now);
    }
    if switch_to_hud {
        mc.runtime.stop();
        mc.runtime.store.enter_hud_mode();
        *close_after = true;
    }
    ui.ctx().request_repaint_after(Duration::from_millis(100));
}

fn draw_qr(ui: &mut Ui, matrix: &QrMatrix, max_size: f32) {
    const QUIET: usize = 4;
    let n = matrix.size();
    let total = n + QUIET * 2;
    let avail = max_size.min(ui.available_width()).max(120.0);
    let module = (avail / total as f32).floor().max(1.0);
    let px = module * total as f32;
    let (rect, _) = ui.allocate_exact_size(vec2(px, px), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::ZERO, Color32::WHITE);
    for y in 0..n {
        for x in 0..n {
            if matrix.is_dark(x, y) {
                let min = pos2(
                    rect.left() + module * (x + QUIET) as f32,
                    rect.top() + module * (y + QUIET) as f32,
                );
                painter.rect_filled(
                    Rect::from_min_size(min, vec2(module, module)),
                    CornerRadius::ZERO,
                    Color32::BLACK,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_plan_first_launch_runs_onboarding_then_chooser_when_no_cli_mode() {
        let plan = plan_startup(false, false, false, false, None);
        assert!(plan.open_onboarding);
        assert!(!plan.open_mode_chooser);
        assert!(!plan.open_settings);
        assert_eq!(plan.initial_mode, NavDisplayMode::Choosing);
    }

    #[test]
    fn startup_plan_first_launch_with_cli_mode_skips_chooser_after_onboarding() {
        let plan = plan_startup(false, false, false, false, Some(NavDisplayMode::Mobile));
        assert!(plan.open_onboarding);
        assert!(!plan.open_mode_chooser);
        assert_eq!(plan.initial_mode, NavDisplayMode::Mobile);
    }

    #[test]
    fn startup_plan_returning_manual_launch_without_mode_opens_chooser() {
        let plan = plan_startup(false, false, true, true, None);
        assert!(!plan.open_onboarding);
        assert!(plan.open_mode_chooser);
        assert!(!plan.open_settings);
        assert_eq!(plan.initial_mode, NavDisplayMode::Choosing);
    }

    #[test]
    fn startup_plan_returning_launch_with_cli_mode_enters_directly() {
        let plan = plan_startup(false, false, true, true, Some(NavDisplayMode::Hud));
        assert!(!plan.open_onboarding);
        assert!(!plan.open_mode_chooser);
        assert!(plan.open_settings);
        assert_eq!(plan.initial_mode, NavDisplayMode::Hud);
    }

    #[test]
    fn startup_plan_replay_without_mode_opens_chooser_but_skips_onboarding() {
        let plan = plan_startup(true, false, false, true, None);
        assert!(!plan.open_onboarding);
        assert!(plan.open_mode_chooser);
        assert!(!plan.open_settings);
        assert_eq!(plan.initial_mode, NavDisplayMode::Choosing);
    }

    #[test]
    fn startup_plan_replay_with_explicit_mode_is_direct_and_side_effect_free() {
        let plan = plan_startup(true, false, false, true, Some(NavDisplayMode::Hud));
        assert!(!plan.open_onboarding);
        assert!(!plan.open_mode_chooser);
        assert!(!plan.open_settings);
        assert_eq!(plan.initial_mode, NavDisplayMode::Hud);
    }

    #[test]
    fn startup_plan_silent_stays_in_tray() {
        let plan = plan_startup(false, true, false, true, None);
        assert!(!plan.open_onboarding);
        assert!(!plan.open_mode_chooser);
        assert!(!plan.open_settings);
        assert_eq!(plan.initial_mode, NavDisplayMode::Hud);

        let plan_mobile = plan_startup(false, true, true, true, Some(NavDisplayMode::Mobile));
        assert!(!plan_mobile.open_onboarding);
        assert!(!plan_mobile.open_mode_chooser);
        assert!(!plan_mobile.open_settings);
        assert_eq!(plan_mobile.initial_mode, NavDisplayMode::Mobile);
    }

    #[test]
    fn startup_plan_returning_mobile_mode_opens_qr_chooser() {
        let plan = plan_startup(false, false, true, false, Some(NavDisplayMode::Mobile));
        assert!(!plan.open_onboarding);
        assert!(plan.open_mode_chooser);
        assert!(!plan.open_settings);
        assert_eq!(plan.initial_mode, NavDisplayMode::Mobile);
    }

    #[test]
    fn reset_for_open_picks_qr_page_only_in_mobile_mode() {
        let mut st = ModeChooserState::default();
        st.reset_for_open(NavDisplayMode::Mobile);
        assert_eq!(st.step, ModeChooserStep::QrHandshake);
        st.reset_for_open(NavDisplayMode::Hud);
        assert_eq!(st.step, ModeChooserStep::Choice);
        st.reset_for_open(NavDisplayMode::Choosing);
        assert_eq!(st.step, ModeChooserStep::Choice);
    }

    #[test]
    fn observe_connection_announces_pair_once_after_hold() {
        let t0 = Instant::now();
        let mut st = ModeChooserState::default();
        st.reset_for_open(NavDisplayMode::Mobile);
        assert!(!st.observe_connection(MobileConnectionState::Waiting, t0));
        assert!(!st.has_success_feedback());
        assert!(!st.observe_connection(MobileConnectionState::Connected, t0));
        assert!(st.has_success_feedback());
        assert!(!st.observe_connection(
            MobileConnectionState::Connected,
            t0 + Duration::from_millis(1199)
        ));
        assert!(st.observe_connection(
            MobileConnectionState::Connected,
            t0 + PAIR_SUCCESS_HOLD
        ));
    }

    #[test]
    fn observe_connection_does_not_auto_hide_when_already_connected() {
        let t0 = Instant::now();
        let mut st = ModeChooserState::default();
        st.reset_for_open(NavDisplayMode::Mobile);
        assert!(!st.observe_connection(MobileConnectionState::Connected, t0));
        assert!(!st.has_success_feedback());
        assert!(!st.observe_connection(
            MobileConnectionState::Connected,
            t0 + Duration::from_secs(10)
        ));
    }
}
