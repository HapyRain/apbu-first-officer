use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Rect, RichText,
    ScrollArea, Sense, Stroke, Ui,
};
use tj_audio::{
    enumerate_output_devices, AudioCommand, AudioDeviceState, AudioStatus, OutputDeviceInfo,
    VoiceOutput,
};
use tj_core::{
    AlertIconKind, AppCommand, AttachStatus, CaptionPill, ChecklistDotStatus, ChecklistDots,
    ClipId, EngineDiagnostics, FlightPhase, GuidanceTier, HudAnchor, NavDisplayMode, NavViewModel,
    OffRouteSeverity, Priority, ReplayCommand, RoleMode, SessionMode, TelemetryStrip,
    TurnDirection, UiLanguage, UiTheme, UiViewModel, UserConfig, VoicePackId,
};

use crate::config_store::{AppConfigStore, UiNotify};
use crate::mobile::MobileConnectionState;
use crate::diagnostics::{
    app_exe_sha256, build_env_summary, export_diagnostics_zip, open_folder, reveal_in_explorer,
    APP_AUTHOR, APP_AUTHOR_URL, APP_EXE_NAME, APP_ID, APP_LICENSE, APP_NAME, APP_REPO_URL,
    APP_TARGET_GAME,
};
use crate::paths::AppPaths;
use crate::shell::{HotkeyAction, HotkeyConflict, HotkeyRegStatus, ShellCommand, ShellHandle};
use crate::startup;
use crate::ui::controls::{
    accent_button, disclosure_header, draw_top_specular_line, draw_waveform_motif, ghost_button,
    hairline, keycap_combo, page_title, paint_vertical_gradient, section_heading,
    segmented_control, selected_badge, signal_pill, slim_slider, spotlight_card, text_action,
    toggle_row,
};
use crate::ui::fonts::bold_family;
use crate::ui::hotkey_capture::{poll_capture_event_lang, CaptureOutcome, HotkeyCaptureState};
use crate::ui::hud::{render_hud, HudAction, HUD_CANVAS_H, HUD_CANVAS_W};
use crate::ui::i18n::{
    access_denied_guidance, mobile_connection_label, nav_mode_label, pack_label, phase_label,
    tier_label, tr,
};
use crate::ui::icons::{draw_app_logo, draw_nav_icon, NavIconKind};
use crate::ui::theme::{apply_settings_visuals, color_with_alpha, palette};
use crate::win32::enumerate_monitors;

const MAX_CONTENT_WIDTH: f32 = 740.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    Connection,
    Voice,
    Hud,
    HotkeysGeneral,
    About,
}

#[derive(Default)]
pub struct SettingsState {
    pub tab: SettingsTab,
    pub capture: HotkeyCaptureState,
    pub status_feedback: Option<String>,
    pub export_gen: u64,
    pub show_diagnostics: bool,
    pub show_fingerprints: bool,
    pub output_devices: Option<Vec<OutputDeviceInfo>>,
    pub prev_tab: Option<SettingsTab>,
}

pub struct SettingsContext<'a> {
    pub vm: &'a UiViewModel,
    pub audio_status: &'a AudioStatus,
    pub audio: &'a dyn VoiceOutput,
    pub store: &'a AppConfigStore,
    pub shell: &'a ShellHandle,
    pub engine_tx: &'a crossbeam_channel::Sender<AppCommand>,
    pub paths: &'a AppPaths,
    pub gl_renderer: &'a str,
    pub hotkey_statuses: &'a HashMap<HotkeyAction, HotkeyRegStatus>,
    pub on_reopen_onboarding: &'a mut bool,
    /// Shared settings state (the same lock as the `state` argument). Handed to background
    /// tasks so they can replace inline feedback (`status_feedback`) when they finish.
    pub settings_state: &'a Arc<Mutex<SettingsState>>,
    pub is_replay: bool,
    pub nav_mode: NavDisplayMode,
    pub mobile_connection: MobileConnectionState,
    pub on_open_mode_chooser: &'a mut bool,
    pub mobile_runtime: &'a crate::ui::mode_chooser::MobileRuntime,
}

pub fn render_settings(ctx: &egui::Context, state: &mut SettingsState, sc: &mut SettingsContext<'_>) {
    let cfg = sc.store.snapshot();
    let lang = cfg.general.language;
    let theme = cfg.general.theme;
    apply_settings_visuals(ctx, theme);
    if state.tab == SettingsTab::Voice && state.prev_tab != Some(SettingsTab::Voice) {
        state.output_devices = Some(enumerate_output_devices());
    }
    state.prev_tab = Some(state.tab);

    // Handle active hotkey capture strictly while on the Hotkeys & General tab.
    if state.tab == SettingsTab::HotkeysGeneral {
        if let HotkeyCaptureState::Listening { action } = state.capture {
            let events = ctx.input(|i| i.events.clone());
            match poll_capture_event_lang(
                &events,
                action,
                &cfg.hotkeys,
                crate::win32::is_win_key_down(),
                lang,
            ) {
                CaptureOutcome::None => {}
                CaptureOutcome::Cancel => {
                    state.capture = HotkeyCaptureState::Idle;
                    sc.shell.send_command(ShellCommand::ResumeAllHotkeys);
                }
                CaptureOutcome::Invalid(msg) => {
                    state.status_feedback = Some(msg);
                    state.capture = HotkeyCaptureState::Idle;
                    sc.shell.send_command(ShellCommand::ResumeAllHotkeys);
                }
                CaptureOutcome::Captured(binding) => {
                    sc.store.mutate_config(false, true, |c| {
                        action.set(&mut c.hotkeys, binding.clone());
                    });
                    let lbl = action.label_for(lang);
                    state.status_feedback = Some(if lang.is_en() {
                        format!("Bound {lbl} -> {binding}")
                    } else {
                        format!("已绑定 {lbl} -> {binding}")
                    });
                    state.capture = HotkeyCaptureState::Idle;
                }
                CaptureOutcome::NeedsConfirm {
                    binding,
                    warning,
                    conflict_with,
                } => {
                    state.capture = HotkeyCaptureState::PendingConfirm {
                        action,
                        binding,
                        warning,
                        conflict_with,
                    };
                }
            }
        }
    }

    let prev_tab = state.tab;

    // Slim 196px Obsidian sidebar with single right hairline divider
    egui::SidePanel::left("settings_nav")
        .resizable(false)
        .show_separator_line(false)
        .exact_width(196.0)
        .frame(Frame::new().fill(palette().bg_sidebar).inner_margin(16.0))
        .show(ctx, |ui| {
            // Right hairline edge separator
            let panel_rect = ui.max_rect();
            ui.painter().line_segment(
                [
                    pos2(panel_rect.right() + 16.0, panel_rect.top() - 16.0),
                    pos2(panel_rect.right() + 16.0, panel_rect.bottom() + 16.0),
                ],
                Stroke::new(1.0_f32, palette().hairline),
            );

            // Minimal brand mark
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
                draw_app_logo(ui.painter(), rect.center(), 30.0);
                ui.add_space(2.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(
                        RichText::new("APBU")
                            .family(bold_family())
                            .size(15.5)
                            .color(palette().text_primary),
                    );
                    ui.label(
                        RichText::new(format!("First Officer · v{}", env!("CARGO_PKG_VERSION")))
                            .size(11.0)
                            .color(palette().text_tertiary),
                    );
                });
            });

            ui.add_space(24.0);
            nav_row(ui, &mut state.tab, SettingsTab::Connection, NavIconKind::Overview, tr(lang, "概览", "Overview"));
            ui.add_space(10.0);
            hairline(ui);
            ui.add_space(10.0);
            nav_row(ui, &mut state.tab, SettingsTab::Voice, NavIconKind::Voice, tr(lang, "语音与播报", "Voice & Audio"));
            nav_row(ui, &mut state.tab, SettingsTab::Hud, NavIconKind::Hud, tr(lang, "车机悬浮条", "HUD Overlay"));
            nav_row(
                ui,
                &mut state.tab,
                SettingsTab::HotkeysGeneral,
                NavIconKind::Hotkeys,
                tr(lang, "快捷键与常规", "Hotkeys & General"),
            );
            ui.add_space(10.0);
            hairline(ui);
            ui.add_space(10.0);
            nav_row(ui, &mut state.tab, SettingsTab::About, NavIconKind::About, tr(lang, "关于", "About"));

            // Bottom footer: compact theme + language switch + status dot
            ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                ui.add_space(2.0);
                draw_sidebar_footer_status(ui, sc.vm, lang);
                ui.add_space(10.0);
                hairline(ui);
                ui.add_space(10.0);
                let lang_idx = if lang.is_en() { 1 } else { 0 };
                if let Some(new_idx) = segmented_control(ui, "sidebar_lang_seg", &["中文", "EN"], lang_idx) {
                    let next = if new_idx == 1 {
                        UiLanguage::EnUs
                    } else {
                        UiLanguage::ZhCn
                    };
                    if next != lang {
                        state.status_feedback = None;
                        sc.store.mutate_config(false, false, |c| {
                            if next == UiLanguage::EnUs && c.audio.voice_pack != VoicePackId::ProNavEn {
                                c.audio.last_zh_pack = Some(c.audio.voice_pack);
                            } else if next == UiLanguage::ZhCn && c.audio.voice_pack == VoicePackId::ProNavEn {
                                c.audio.voice_pack =
                                    c.audio.last_zh_pack.unwrap_or(VoicePackId::ProNav);
                            }
                            c.general.language = next;
                        });
                    }
                }
                ui.add_space(8.0);
                let theme_idx = if theme.is_light() { 1 } else { 0 };
                let theme_labels = if lang.is_en() {
                    ["Dark", "Light"]
                } else {
                    ["深色", "浅色"]
                };
                if let Some(new_idx) = segmented_control(ui, "sidebar_theme_seg", &theme_labels, theme_idx) {
                    let next = if new_idx == 1 {
                        UiTheme::Light
                    } else {
                        UiTheme::Dark
                    };
                    if next != theme {
                        sc.store.mutate_config(false, false, |c| {
                            c.general.theme = next;
                        });
                    }
                }
            });
        });

    if state.tab != prev_tab {
        state.status_feedback = None;
        if !matches!(state.capture, HotkeyCaptureState::Idle) {
            state.capture = HotkeyCaptureState::Idle;
            sc.shell.send_command(ShellCommand::ResumeAllHotkeys);
        }
    }

    // Open spacious central canvas (extra right gutter so optional scrollbar never touches text)
    egui::CentralPanel::default()
        .frame(
            Frame::new()
                .fill(palette().bg_window)
                .inner_margin(egui::Margin {
                    left: 28,
                    right: 16,
                    top: 24,
                    bottom: 20,
                }),
        )
        .show(ctx, |ui| {
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_space(2.0);
                    let content_w = (ui.available_width() - 12.0).clamp(320.0, MAX_CONTENT_WIDTH);
                    ui.set_max_width(content_w);
                    match state.tab {
                        SettingsTab::Connection => render_tab_connection(ui, state, sc),
                        SettingsTab::Voice => render_tab_voice(ui, state, sc),
                        SettingsTab::Hud => render_tab_hud(ui, state, sc),
                        SettingsTab::HotkeysGeneral => render_tab_hotkeys(ui, state, sc),
                        SettingsTab::About => render_tab_about(ui, state, sc),
                    }
                    ui.add_space(12.0);
                });
        });
}

fn nav_row(
    ui: &mut Ui,
    current: &mut SettingsTab,
    target: SettingsTab,
    icon: NavIconKind,
    label: &str,
) {
    let selected = *current == target;
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let hovered = resp.hovered();

    if selected {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(8), palette().accent_dim);
        let bar = Rect::from_min_size(pos2(rect.left(), rect.top() + 9.0), vec2(2.5, 18.0));
        ui.painter()
            .rect_filled(bar, CornerRadius::same(2), palette().accent);
    } else if hovered {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(8), palette().surface_hover);
    }

    let icon_color = if selected {
        palette().accent
    } else if hovered {
        palette().text_secondary
    } else {
        palette().text_tertiary
    };
    draw_nav_icon(
        ui.painter(),
        pos2(rect.left() + 18.0, rect.center().y),
        16.0,
        icon,
        icon_color,
    );

    ui.painter().text(
        pos2(rect.left() + 36.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::new(
            13.0,
            if selected {
                bold_family()
            } else {
                egui::FontFamily::Proportional
            },
        ),
        if selected || hovered {
            palette().text_primary
        } else {
            palette().text_secondary
        },
    );

    if resp.clicked() {
        *current = target;
    }
    ui.add_space(2.0);
}

fn draw_sidebar_footer_status(ui: &mut Ui, vm: &UiViewModel, lang: UiLanguage) {
    let (dot, txt) = match &vm.attach_status {
        AttachStatus::Searching => (palette().text_tertiary, tr(lang, "等待游戏", "Waiting")),
        AttachStatus::Attaching { .. } => (palette().signal_warn, tr(lang, "正在连接…", "Connecting…")),
        AttachStatus::Ready { .. } => (palette().signal_ok, tr(lang, "已连接", "Connected")),
        AttachStatus::AccessDenied { .. } => (palette().signal_crit, tr(lang, "权限不足", "Admin needed")),
        AttachStatus::UnsupportedVersion { .. } => (palette().signal_crit, tr(lang, "版本未适配", "Unsupported")),
        AttachStatus::Disconnected { .. } => (palette().signal_warn, tr(lang, "已断开", "Disconnected")),
        AttachStatus::Replay { .. } => (palette().signal_replay, tr(lang, "离线回放", "Replay")),
    };
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
        ui.painter()
            .circle_filled(r.center(), 6.0, color_with_alpha(dot, 0.20));
        ui.painter().circle_filled(r.center(), 3.2, dot);
        ui.label(RichText::new(txt).size(12.0).color(palette().text_secondary));
    });
}

fn feedback_inline(ui: &mut Ui, msg: Option<&str>) {
    if let Some(text) = msg {
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(6.0, 6.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 3.0, palette().accent);
            ui.label(
                RichText::new(text)
                    .size(12.0)
                    .color(palette().accent_text),
            );
        });
    }
}

fn hairline_kv(ui: &mut Ui, label: &str, value: &str, color: Color32, divider: bool) {
    ui.add_space(7.0);
    ui.horizontal(|ui| {
        ui.allocate_ui(vec2(138.0, 20.0), |ui| {
            ui.label(
                RichText::new(label)
                    .size(12.5)
                    .color(palette().text_tertiary),
            );
        });
        ui.add(
            egui::Label::new(RichText::new(value).size(12.5).color(color))
                .selectable(true)
                .wrap(),
        );
    });
    ui.add_space(7.0);
    if divider {
        hairline(ui);
    }
}

// ---------------------------------------------------------------------------
// Tab 1: Overview & Connection
// ---------------------------------------------------------------------------

fn render_tab_connection(ui: &mut Ui, state: &mut SettingsState, sc: &mut SettingsContext<'_>) {
    let lang = sc.store.snapshot().general.language;
    ui.label(
        RichText::new(tr(lang, "概览", "Overview"))
            .family(bold_family())
            .size(24.0)
            .color(palette().text_primary),
    );
    ui.add_space(2.0);
    ui.label(
        RichText::new(tr(
            lang,
            "查看游戏连接状态、航班阶段并快速调整常用开关。",
            "Game connection, flight phase, and everyday quick controls.",
        ))
        .size(12.5)
        .color(palette().text_secondary),
    );
    ui.add_space(12.0);

    let (accent, headline, badge, desc) = match &sc.vm.attach_status {
        AttachStatus::Searching => (
            palette().accent,
            tr(lang, "等待游戏启动", "Waiting for Game"),
            tr(lang, "待连接", "Idle"),
            tr(
                lang,
                "专为《ALL PASSENGERS BUCKLE UP》Demo 打造的飞行出行导航副驾。启动游戏后自动连接，提供顶部悬浮条与分级语音提醒。",
                "Flight navigation copilot for ALL PASSENGERS BUCKLE UP Demo. Connects automatically on launch with HUD overlay and prioritized callouts.",
            ),
        ),
        AttachStatus::Attaching { .. } => (
            palette().signal_warn,
            tr(lang, "正在连接游戏进程", "Connecting to Game"),
            tr(lang, "校验反射结构", "Validating"),
            tr(
                lang,
                "正在校验 UE 5.8 反射字段与内存布局，通常 1–2 秒内完成。",
                "Resolving UE 5.8 reflection offsets and layout, usually 1–2 seconds.",
            ),
        ),
        AttachStatus::Ready { .. } => (
            palette().signal_ok,
            tr(lang, "已连接 · 实时护航中", "Connected · Active"),
            tr(lang, "实时同步", "Live"),
            tr(
                lang,
                "正在追踪航线里程、偏航修正、起降检查单与客舱险情，并通过语音与悬浮条协同提示。",
                "Tracking distance, route guidance, checklists, and cabin emergencies with voice and HUD alerts.",
            ),
        ),
        AttachStatus::AccessDenied { .. } => (
            palette().signal_crit,
            tr(lang, "无法读取游戏进程", "Access Denied"),
            tr(lang, "权限不足", "Admin"),
            access_denied_guidance(lang),
        ),
        AttachStatus::UnsupportedVersion { .. } => (
            palette().signal_crit,
            tr(lang, "当前游戏版本暂未适配", "Unsupported Game Build"),
            tr(lang, "已暂停播报", "Paused"),
            tr(
                lang,
                "为避免误报，已暂停遥测语音与悬浮条提示。请点击下方「导出诊断包」反馈版本信息。",
                "Voice and HUD alerts are paused to prevent false calls. Export diagnostics below to report this build.",
            ),
        ),
        AttachStatus::Disconnected { reason } if reason.starts_with("REPLAY_OPEN_FAILED:") => (
            palette().signal_crit,
            tr(lang, "回放文件打开失败", "Failed to Open Replay Log"),
            tr(lang, "无法读取日志", "Error"),
            tr(
                lang,
                "请检查 --replay 参数指向的快照日志路径是否存在、可读；修正后重新启动即可。",
                "Verify the path passed to --replay exists and is readable, then relaunch.",
            ),
        ),
        AttachStatus::Disconnected { .. } => (
            palette().signal_warn,
            tr(lang, "游戏连接已断开", "Game Disconnected"),
            tr(lang, "等待重新启动", "Waiting"),
            tr(
                lang,
                "重启游戏后将自动重新连接，无需重启 APBU First Officer。",
                "Will reconnect automatically when the game restarts.",
            ),
        ),
        AttachStatus::Replay { .. } => (
            palette().signal_replay,
            tr(lang, "离线回放模式", "Offline Replay Mode"),
            tr(lang, "重播快照日志", "Replay"),
            tr(
                lang,
                "正在回放本地飞行快照日志，可直接暂停、重播或调节播放倍速。",
                "Replaying a local snapshot log. Pause, restart, or adjust playback speed below.",
            ),
        ),
    };

    // Single focal Hero Spotlight Stage
    spotlight_card(ui, accent, 14.0, |ui| {
        ui.horizontal(|ui| {
            let (logo_r, _) = ui.allocate_exact_size(vec2(52.0, 52.0), Sense::hover());
            draw_app_logo(ui.painter(), logo_r.center(), 52.0);
            ui.add_space(10.0);
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(headline)
                            .family(bold_family())
                            .size(19.0)
                            .color(palette().text_primary),
                    );
                    ui.add_space(4.0);
                    signal_pill(ui, badge, accent);
                });
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(desc)
                            .size(12.5)
                            .color(palette().text_secondary),
                    )
                    .wrap(),
                );
            });
        });

        if let Some(rep) = sc.vm.replay {
            ui.add_space(14.0);
            hairline(ui);
            ui.add_space(10.0);
            let progress = if rep.total_sec > 0.0 {
                (rep.current_sec / rep.total_sec).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let progress_text = if rep.finished {
                if lang.is_en() {
                    format!("Replay ended · t = {:.1}s / {:.1}s", rep.current_sec, rep.total_sec)
                } else {
                    format!(
                        "回放结束 · t = {:.1}s / {:.1}s（可点「从头重播」）",
                        rep.current_sec, rep.total_sec
                    )
                }
            } else {
                format!("t = {:.1}s / {:.1}s", rep.current_sec, rep.total_sec)
            };
            ui.add(
                egui::ProgressBar::new(progress)
                    .desired_height(6.0)
                    .fill(palette().signal_replay)
                    .text(progress_text),
            );
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                let lbl = if rep.finished {
                    tr(lang, "已结束", "Ended")
                } else if rep.paused {
                    tr(lang, "继续播放", "Resume")
                } else {
                    tr(lang, "暂停", "Pause")
                };
                if accent_button(ui, lbl, vec2(84.0, 30.0)) && !rep.finished {
                    let _ = sc
                        .engine_tx
                        .try_send(AppCommand::ReplayControl(ReplayCommand::TogglePause));
                }
                if ghost_button(ui, tr(lang, "从头重播", "Restart"), vec2(84.0, 30.0)) {
                    let _ = sc
                        .engine_tx
                        .try_send(AppCommand::ReplayControl(ReplayCommand::Restart));
                }
                ui.add_space(6.0);
                for sp in [0.5_f32, 1.0, 2.0, 3.0, 5.0, 10.0] {
                    let sel = (rep.speed - sp).abs() < 0.05;
                    let col = if sel {
                        palette().signal_replay
                    } else {
                        palette().text_secondary
                    };
                    if text_action(ui, &format!("{sp}x"), col) {
                        let _ = sc
                            .engine_tx
                            .try_send(AppCommand::ReplayControl(ReplayCommand::SetSpeed(sp)));
                    }
                }
            });
        }
    });

    ui.add_space(12.0);

    // Frameless horizontal telemetry strip (vertical hairlines only!)
    let (conn_val, conn_col) = match &sc.vm.attach_status {
        AttachStatus::Ready { .. } => (tr(lang, "已就绪", "Ready"), palette().signal_ok),
        AttachStatus::Searching => (tr(lang, "等待中", "Waiting"), palette().text_secondary),
        AttachStatus::Attaching { .. } => (tr(lang, "连接中", "Syncing"), palette().signal_warn),
        AttachStatus::AccessDenied { .. } | AttachStatus::UnsupportedVersion { .. } => {
            (tr(lang, "异常", "Error"), palette().signal_crit)
        }
        AttachStatus::Disconnected { reason } if reason.starts_with("REPLAY_OPEN_FAILED:") => {
            (tr(lang, "回放失败", "Failed"), palette().signal_crit)
        }
        AttachStatus::Disconnected { .. } => (tr(lang, "已断开", "Offline"), palette().signal_warn),
        AttachStatus::Replay { .. } => (tr(lang, "回放中", "Replay"), palette().signal_replay),
    };
    let (role_val, role_col) = match sc.vm.role {
        RoleMode::Pilot => (tr(lang, "主驾", "PILOT"), palette().accent_text),
        RoleMode::Copilot => (tr(lang, "副驾", "COPILOT"), palette().signal_copilot),
        RoleMode::Standby => (tr(lang, "待机", "STBY"), palette().text_secondary),
    };
    let (audio_val, audio_col) = if sc.audio_status.pack_error.is_some() {
        (tr(lang, "语音包异常", "Pack Error"), palette().signal_crit)
    } else if sc.audio_status.pack_loading {
        (tr(lang, "加载中", "Loading"), palette().signal_warn)
    } else {
        let missing_audio = sc.audio_status.missing_clips_count > 0
            || sc.audio_status.missing_tokens_count > 0;
        match &sc.audio_status.device_state {
            AudioDeviceState::Ready { .. } if !missing_audio => (tr(lang, "就绪", "Ready"), palette().signal_ok),
            AudioDeviceState::Ready { .. } => (tr(lang, "缺音轨", "Missing"), palette().signal_warn),
            AudioDeviceState::Reconnecting => (tr(lang, "重连中", "Retry"), palette().signal_warn),
            AudioDeviceState::Unavailable { .. } => (tr(lang, "不可用", "N/A"), palette().signal_crit),
        }
    };
    let metrics = [
        (tr(lang, "游戏连接", "Game Link"), conn_val, conn_col),
        (tr(lang, "当前座位", "Seat Role"), role_val, role_col),
        (tr(lang, "航班阶段", "Flight Phase"), phase_label(sc.vm.phase, lang), palette().text_primary),
        (tr(lang, "音频引擎", "Audio Engine"), audio_val, audio_col),
    ];
    let strip_w = ui.available_width();
    let (strip_r, _) = ui.allocate_exact_size(vec2(strip_w, 48.0), Sense::hover());
    let col_w = strip_w / 4.0;
    for (i, (label, val, col)) in metrics.iter().enumerate() {
        let cx = strip_r.left() + col_w * i as f32 + 10.0;
        if i > 0 {
            let x = strip_r.left() + col_w * i as f32;
            ui.painter().line_segment(
                [pos2(x, strip_r.top() + 8.0), pos2(x, strip_r.bottom() - 8.0)],
                Stroke::new(1.0_f32, palette().hairline),
            );
        }
        ui.painter().text(
            pos2(cx, strip_r.top() + 20.0),
            Align2::LEFT_CENTER,
            *val,
            FontId::new(22.0, bold_family()),
            *col,
        );
        ui.painter().text(
            pos2(cx, strip_r.top() + 44.0),
            Align2::LEFT_CENTER,
            *label,
            FontId::proportional(11.5),
            palette().text_tertiary,
        );
    }

    ui.add_space(6.0);
    hairline(ui);
    ui.add_space(10.0);

    // Consumer-first Quick Controls (zero debug jargon or diagnostic dump on the home page!)
    let cfg = sc.store.snapshot();
    section_heading(
        ui,
        tr(lang, "常用快捷设置", "Quick Controls"),
        Some(tr(lang, "修改实时生效", "Applies immediately")),
    );

    let mut hud_vis = cfg.hud.visible;
    if toggle_row(
        ui,
        "ov_hud_vis",
        tr(lang, "显示顶部悬浮条", "Show Mini HUD"),
        tr(lang, "仅在驾驶舱自动浮出，遇险情仍会自动提醒", "Auto-shows in cockpit and wakes on critical alerts"),
        None,
        &mut hud_vis,
        true,
    ) {
        sc.store.mutate_config(false, false, |c| c.hud.visible = hud_vis);
    }

    let mut muted = cfg.audio.muted;
    let mute_sub = if lang.is_en() {
        if cfg.hotkeys.toggle_mute.trim().is_empty() {
            "Keep HUD captions while muting audio".to_string()
        } else {
            format!("Keep HUD captions while muting audio ({})", cfg.hotkeys.toggle_mute)
        }
    } else if cfg.hotkeys.toggle_mute.trim().is_empty() {
        "保留屏幕字幕，仅静音语音与提示音".to_string()
    } else {
        format!(
            "保留屏幕字幕，仅静音语音与提示音（快捷键 {}）",
            cfg.hotkeys.toggle_mute
        )
    };
    if toggle_row(
        ui,
        "ov_muted",
        tr(lang, "静音语音播报", "Mute Voice Callouts"),
        &mute_sub,
        None,
        &mut muted,
        true,
    ) {
        sc.store.mutate_config(false, false, |c| c.audio.muted = muted);
    }

    ui.add_space(10.0);
    ui.columns(2, |cols| {
        cols[0].label(
            RichText::new(tr(lang, "语音风格", "Voice Style"))
                .size(12.5)
                .color(palette().text_secondary),
        );
        cols[0].add_space(6.0);
        if lang.is_en() {
            Frame::new()
                .fill(palette().surface)
                .stroke(Stroke::new(1.0_f32, palette().hairline))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::symmetric(12, 9))
                .show(&mut cols[0], |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new("Pro Nav · English")
                            .size(12.5)
                            .color(palette().accent_text),
                    );
                });
        } else {
            let p_idx = if cfg.audio.voice_pack == VoicePackId::MemeCopilot { 1 } else { 0 };
            if let Some(new_idx) = segmented_control(&mut cols[0], "ov_pack_seg", &["专业导航", "搞怪副驾"], p_idx) {
                let next = if new_idx == 1 { VoicePackId::MemeCopilot } else { VoicePackId::ProNav };
                sc.store.mutate_config(false, false, |c| c.audio.voice_pack = next);
            }
        }

        cols[1].label(
            RichText::new(tr(lang, "播报详略档位", "Guidance Tier"))
                .size(12.5)
                .color(palette().text_secondary),
        );
        cols[1].add_space(6.0);
        let t_idx = match cfg.audio.tier {
            GuidanceTier::Minimal => 0,
            GuidanceTier::Standard => 1,
            GuidanceTier::Detailed => 2,
        };
        let t_labels = if lang.is_en() {
            ["Minimal", "Standard", "Detailed"]
        } else {
            ["极简", "标准", "详细"]
        };
        if let Some(new_idx) = segmented_control(&mut cols[1], "ov_tier_seg", &t_labels, t_idx) {
            let next = match new_idx {
                0 => GuidanceTier::Minimal,
                1 => GuidanceTier::Standard,
                _ => GuidanceTier::Detailed,
            };
            sc.store.mutate_config(false, false, |c| c.audio.tier = next);
        }
    });

    ui.add_space(14.0);
    hairline(ui);
    ui.add_space(12.0);
    render_mobile_status_section(ui, state, sc, lang);

    ui.add_space(8.0);
    // Quiet single-line helpful hint + subtle link to About troubleshooting
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(tr(
                lang,
                "提示：游戏内请设为「无边框窗口化」。遇到异常？",
                "Tip: use Borderless Windowed mode in-game. Having trouble?",
            ))
            .size(12.0)
            .color(palette().text_tertiary),
        );
        if text_action(
            ui,
            tr(lang, "前往故障排查 →", "Open Troubleshooting →"),
            palette().accent_text,
        ) {
            state.tab = SettingsTab::About;
            state.show_diagnostics = true;
        }
    });

    feedback_inline(ui, state.status_feedback.as_deref());
}

fn render_mobile_status_section(
    ui: &mut Ui,
    state: &mut SettingsState,
    sc: &mut SettingsContext<'_>,
    lang: UiLanguage,
) {
    section_heading(
        ui,
        tr(lang, "手机航空导航仪", "Mobile Navigator"),
        Some(nav_mode_label(sc.nav_mode, lang)),
    );
    Frame::new()
        .fill(palette().surface)
        .stroke(Stroke::new(1.0_f32, palette().hairline))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(tr(lang, "当前导航模式", "Current Mode"))
                        .size(12.5)
                        .color(palette().text_tertiary),
                );
                ui.add_space(8.0);
                ui.label(
                    RichText::new(nav_mode_label(sc.nav_mode, lang))
                        .size(13.0)
                        .color(palette().text_primary),
                );
            });
            if sc.nav_mode == NavDisplayMode::Mobile {
                ui.add_space(4.0);
                let (color, detail) = match sc.mobile_connection {
                    MobileConnectionState::Waiting => (
                        palette().signal_warn,
                        tr(lang, "等待手机扫码连接", "Waiting for phone to pair"),
                    ),
                    MobileConnectionState::Connected => (
                        palette().signal_ok,
                        tr(lang, "手机已连接并接管导航", "Phone connected and navigating"),
                    ),
                    MobileConnectionState::Fallback => (
                        palette().signal_warn,
                        tr(
                            lang,
                            "心跳超时，已临时切回电脑播报",
                            "Heartbeat lost — audio temporarily on PC",
                        ),
                    ),
                };
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 3.5, color);
                    ui.label(
                        RichText::new(mobile_connection_label(sc.mobile_connection, lang))
                            .size(12.5)
                            .color(palette().text_primary),
                    );
                    ui.label(
                        RichText::new(detail)
                            .size(11.5)
                            .color(palette().text_tertiary),
                    );
                });
            }
            if sc.nav_mode == NavDisplayMode::Mobile {
                ui.add_space(6.0);
                let mut lite_hud = sc.store.snapshot().mobile.lite_hud_enabled;
                if toggle_row(
                    ui,
                    "mobile_lite_hud_toggle",
                    tr(lang, "灵动岛简易 HUD", "Lite Dynamic-Island HUD"),
                    tr(
                        lang,
                        "手机模式下在桌面顶部保留极简状态胶囊，告警与转弯时自动展开",
                        "Shows a compact capsule atop the desktop in Mobile mode that expands for alerts and turns",
                    ),
                    None,
                    &mut lite_hud,
                    true,
                ) {
                    sc.store.mutate_config(false, false, |c| {
                        c.mobile.lite_hud_enabled = lite_hud;
                    });
                }
            }
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                let chooser_btn = if sc.nav_mode == NavDisplayMode::Mobile {
                    tr(lang, "查看二维码", "View QR Code")
                } else {
                    tr(lang, "切换导航模式…", "Switch Mode…")
                };
                if accent_button(ui, chooser_btn, vec2(128.0, 32.0)) {
                    *sc.on_open_mode_chooser = true;
                }
                if ghost_button(ui, tr(lang, "切回 HUD", "Switch to HUD"), vec2(108.0, 32.0)) {
                    if sc.nav_mode != NavDisplayMode::Hud {
                        sc.store.enter_hud_mode();
                        state.status_feedback = Some(
                            tr(
                                lang,
                                "已切回桌面 HUD 模式，手机导航服务已停止",
                                "Switched back to desktop HUD; mobile server stopped",
                            )
                            .to_string(),
                        );
                    } else {
                        state.status_feedback = Some(
                            tr(
                                lang,
                                "当前已是桌面 HUD 模式",
                                "Already in desktop HUD mode",
                            )
                            .to_string(),
                        );
                    }
                }
                if ghost_button(
                    ui,
                    tr(lang, "打开 themes 文件夹", "Open Themes Folder"),
                    vec2(156.0, 32.0),
                ) {
                    open_folder(&sc.paths.themes_dir);
                }
                if ghost_button(
                    ui,
                    tr(lang, "刷新主题", "Refresh Themes"),
                    vec2(104.0, 32.0),
                ) {
                    let msg = if sc.mobile_runtime.refresh_themes() {
                        tr(lang, "已刷新外置主题并推送到手机", "Themes reloaded & pushed to phone")
                    } else {
                        tr(lang, "手机服务未启动，将在下次启动时加载主题", "Mobile server stopped; themes load next start")
                    };
                    state.status_feedback = Some(msg.to_string());
                }
            });
        });
}

fn render_diagnostics_drawer_body(
    ui: &mut Ui,
    state: &mut SettingsState,
    sc: &mut SettingsContext<'_>,
    lang: UiLanguage,
) {
    match &sc.vm.attach_status {
        AttachStatus::Ready {
            pid,
            build_fingerprint,
            has_waypoints,
            way_probe_status,
        } => {
            hairline_kv(ui, tr(lang, "进程 PID", "Process PID"), &pid.to_string(), palette().text_primary, true);
            hairline_kv(ui, tr(lang, "游戏构建指纹", "Build Fingerprint"), build_fingerprint, palette().accent_text, true);
            let wp_txt = if lang.is_en() {
                format!(
                    "Core fields OK · Waypoints {} ({way_probe_status})",
                    if *has_waypoints { "active" } else { "fallback" }
                )
            } else {
                format!(
                    "全部核心字段通过 · 航点{} ({way_probe_status})",
                    if *has_waypoints { "已启用" } else { "回退算法" }
                )
            };
            hairline_kv(
                ui,
                tr(lang, "反射 / 航点探针", "Reflection / Way"),
                &wp_txt,
                if *has_waypoints { palette().signal_ok } else { palette().signal_warn },
                true,
            );
        }
        AttachStatus::UnsupportedVersion {
            pid,
            build_fingerprint,
            reason,
        } => {
            hairline_kv(ui, tr(lang, "进程 PID", "Process PID"), &pid.to_string(), palette().text_primary, true);
            hairline_kv(
                ui,
                tr(lang, "游戏构建指纹", "Build Fingerprint"),
                build_fingerprint.as_deref().unwrap_or(tr(lang, "未知", "Unknown")),
                palette().signal_warn,
                true,
            );
            hairline_kv(ui, tr(lang, "不匹配原因", "Mismatch Reason"), reason, palette().signal_crit, true);
        }
        AttachStatus::Disconnected { reason } => {
            let localized = if let Some(detail) = reason.strip_prefix("REPLAY_OPEN_FAILED:") {
                if lang.is_en() {
                    format!("Failed to open replay log: {detail}")
                } else {
                    format!("回放文件打开失败：{detail}")
                }
            } else {
                reason.clone()
            };
            hairline_kv(
                ui,
                tr(lang, "断开原因", "Disconnect Reason"),
                &localized,
                palette().signal_warn,
                true,
            );
        }
        AttachStatus::Replay {
            file_name,
            format_version,
            ..
        } => {
            hairline_kv(
                ui,
                tr(lang, "回放文件", "Replay File"),
                &format!("{file_name} ({format_version:?})"),
                palette().signal_replay,
                true,
            );
        }
        _ => {
            hairline_kv(
                ui,
                tr(lang, "游戏构建指纹", "Build Fingerprint"),
                tr(lang, "尚未连接游戏进程", "Not connected"),
                palette().text_tertiary,
                true,
            );
        }
    }

    let dev_desc = match &sc.audio_status.device_state {
        AudioDeviceState::Ready { device_name } => {
            if device_name.as_ref() == "Windows 默认音频设备" {
                tr(lang, "Windows 默认音频设备", "Default Windows Audio Device").to_string()
            } else {
                device_name.to_string()
            }
        }
        AudioDeviceState::Reconnecting => tr(lang, "正在重新连接默认输出设备…", "Reconnecting default output device…").to_string(),
        AudioDeviceState::Unavailable { reason } => {
            if lang.is_en() {
                format!("Unavailable: {reason}")
            } else {
                format!("不可用：{reason}")
            }
        }
    };
    hairline_kv(ui, tr(lang, "音频输出设备", "Audio Device"), &dev_desc, palette().text_primary, true);

    if let Some(err) = &sc.audio_status.pack_error {
        hairline_kv(
            ui,
            tr(lang, "语音包状态", "Voice Pack"),
            &if lang.is_en() {
                format!("Load failed: {err} (check assets/voicepacks)")
            } else {
                format!("加载失败：{err}（请检查 assets/voicepacks 目录是否完整）")
            },
            palette().signal_crit,
            true,
        );
    } else if sc.audio_status.pack_loading {
        hairline_kv(
            ui,
            tr(lang, "语音包状态", "Voice Pack"),
            tr(lang, "正在加载语音包…", "Loading voice pack…"),
            palette().text_secondary,
            true,
        );
    }

    let sess_txt = match (sc.vm.session, lang) {
        (SessionMode::Solo, UiLanguage::ZhCn) => "单人".to_string(),
        (SessionMode::Multi, UiLanguage::ZhCn) => format!("多人 {}人", sc.vm.crew_count),
        (SessionMode::Solo, UiLanguage::EnUs) => "Solo".to_string(),
        (SessionMode::Multi, UiLanguage::EnUs) => format!("Multi {}", sc.vm.crew_count),
    };
    let voice_summary = if lang.is_en() {
        format!(
            "{} · {} · {} · {:.1} MB RAM · missing clips {} · missing tokens {}",
            pack_label(sc.audio_status.active_pack, lang),
            tier_label(sc.vm.guidance_tier, lang),
            sess_txt,
            sc.audio_status.cache_ram_bytes as f32 / (1024.0 * 1024.0),
            sc.audio_status.missing_clips_count,
            sc.audio_status.missing_tokens_count
        )
    } else {
        format!(
            "{} · {} · {} · 缓存 {:.1} MB · 缺失句 {} 条 · 缺失词元 {} 个",
            pack_label(sc.audio_status.active_pack, lang),
            tier_label(sc.vm.guidance_tier, lang),
            sess_txt,
            sc.audio_status.cache_ram_bytes as f32 / (1024.0 * 1024.0),
            sc.audio_status.missing_clips_count,
            sc.audio_status.missing_tokens_count
        )
    };
    hairline_kv(
        ui,
        tr(lang, "当前语音与会话", "Voice & Session"),
        &voice_summary,
        palette().text_secondary,
        false,
    );

    ui.add_space(12.0);
    ui.horizontal_wrapped(|ui| {
        if accent_button(ui, tr(lang, "导出诊断包 (.zip)", "Export Diagnostics (.zip)"), vec2(158.0, 34.0)) {
            let exporting_feedback = tr(lang, "正在后台导出诊断包…", "Exporting diagnostics in background…");
            let monitors = enumerate_monitors();
            let paths = sc.paths.clone();
            let gl_renderer = sc.gl_renderer.to_string();
            let vm = sc.vm.clone();
            let audio_status = sc.audio_status.clone();
            let store = sc.store.clone();
            let settings_state = Arc::clone(sc.settings_state);
            let export_gen = crate::diagnostics::begin_diagnostics_export();
            state.export_gen = export_gen;
            state.status_feedback = Some(exporting_feedback.to_string());
            let spawn_res = std::thread::Builder::new()
                .name("tj-diag-export".to_string())
                .spawn(move || {
                    let message = match export_diagnostics_zip(
                        &paths,
                        &gl_renderer,
                        &monitors,
                        &vm,
                        &audio_status,
                    ) {
                        Ok(zip_path) => {
                            reveal_in_explorer(&zip_path);
                            let file_name = zip_path
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_else(|| "diagnostics.zip".to_string());
                            if lang.is_en() {
                                format!("Diagnostics exported: {file_name}")
                            } else {
                                format!("已导出诊断包：{file_name}")
                            }
                        }
                        Err(err) => {
                            tracing::error!(
                                err = %crate::diagnostics::sanitize_text(&err.to_string()),
                                "failed to export diagnostics zip from settings"
                            );
                            tr(
                                lang,
                                "导出诊断包失败，请查看日志",
                                "Diagnostics export failed — check log",
                            )
                            .to_string()
                        }
                    };
                    let is_latest = crate::diagnostics::is_latest_diagnostics_export(export_gen);
                    {
                        let mut st = settings_state.lock().unwrap_or_else(|e| e.into_inner());
                        if is_latest
                            && st.export_gen == export_gen
                            && st.status_feedback.as_deref() == Some(exporting_feedback)
                        {
                            st.status_feedback = Some(message.clone());
                        }
                    }
                    if is_latest {
                        store.notify_ui(UiNotify::Toast { message });
                    }
                });
            if spawn_res.is_err() {
                state.status_feedback = Some(
                    tr(lang, "导出失败：无法启动后台线程", "Export failed: could not spawn worker")
                        .to_string(),
                );
            }
        }
        if ghost_button(ui, tr(lang, "打开日志文件夹", "Open Log Folder"), vec2(118.0, 34.0)) {
            open_folder(&sc.paths.log_dir);
        }
        if ghost_button(ui, tr(lang, "复制环境摘要", "Copy Env Summary"), vec2(118.0, 34.0)) {
            let monitors = enumerate_monitors();
            let summary = build_env_summary(
                sc.paths,
                sc.gl_renderer,
                &monitors,
                sc.vm,
                sc.audio_status,
            );
            ui.ctx().copy_text(summary);
            state.status_feedback = Some(
                tr(
                    lang,
                    "已复制环境摘要（含 EXE SHA-256 指纹）",
                    "Environment summary copied (includes EXE SHA-256)",
                )
                .to_string(),
            );
        }
        if ghost_button(ui, tr(lang, "重连音频", "Reconnect Audio"), vec2(104.0, 34.0)) {
            sc.audio.send_command(AudioCommand::ForceReconnectDevice);
            state.status_feedback = Some(
                tr(lang, "已请求重新连接音频输出设备", "Requested audio device reconnect")
                    .to_string(),
            );
        }
    });
}

// ---------------------------------------------------------------------------
// Tab 2: Voice & Broadcast
// ---------------------------------------------------------------------------

fn render_tab_voice(ui: &mut Ui, state: &mut SettingsState, sc: &mut SettingsContext<'_>) {
    let cfg = sc.store.snapshot();
    let lang = cfg.general.language;

    page_title(
        ui,
        tr(lang, "语音与播报", "Voice & Audio"),
        tr(
            lang,
            "切换副驾人格风格、播报详略档位、提示音与 5 类播报开关，修改实时生效。",
            "Configure voice pack, guidance tier, earcons, and 5 alert categories live.",
        ),
    );

    // Primary focal point: single Pro English card in EN mode; dual ZH cards in ZH mode
    if lang.is_en() {
        voice_spotlight_card(
            ui,
            true,
            "Pro Nav · English",
            "Authoritative female English aviation voice (Chinese meme pack unavailable in EN)",
            palette().accent,
            false,
            VoicePackId::ProNavEn,
            lang,
            sc.store,
        );
    } else {
        ui.columns(2, |cols| {
            voice_spotlight_card(
                &mut cols[0],
                cfg.audio.voice_pack == VoicePackId::ProNav,
                "专业车机导航",
                "克制干练 · 高德导航与客机副驾质感",
                palette().accent,
                false,
                VoicePackId::ProNav,
                lang,
                sc.store,
            );
            voice_spotlight_card(
                &mut cols[1],
                cfg.audio.voice_pack == VoicePackId::MemeCopilot,
                "搞怪副驾 · 潮流梗",
                "情绪拉满 · P0 险情依然简短清晰",
                palette().signal_copilot,
                true,
                VoicePackId::MemeCopilot,
                lang,
                sc.store,
            );
        });
    }

    ui.add_space(26.0);

    // Segmented Tier Control
    let tier_hk = if cfg.hotkeys.cycle_guidance_tier.trim().is_empty() {
        tr(lang, "可在快捷键页绑定", "Bind in Hotkeys").to_string()
    } else if lang.is_en() {
        format!("Hotkey: {}", cfg.hotkeys.cycle_guidance_tier)
    } else {
        format!("也可随时按 {} 切换", cfg.hotkeys.cycle_guidance_tier)
    };
    section_heading(
        ui,
        tr(lang, "播报详略档位", "Guidance Tier"),
        Some(&tier_hk),
    );
    let tier_idx = match cfg.audio.tier {
        GuidanceTier::Minimal => 0,
        GuidanceTier::Standard => 1,
        GuidanceTier::Detailed => 2,
    };
    let tier_labels = if lang.is_en() {
        ["Minimal", "Standard · Rec", "Detailed"]
    } else {
        ["极简档", "标准档 · 推荐", "详细档"]
    };
    if let Some(new_idx) = segmented_control(ui, "voice_tier_seg", &tier_labels, tier_idx) {
        let next = match new_idx {
            0 => GuidanceTier::Minimal,
            1 => GuidanceTier::Standard,
            _ => GuidanceTier::Detailed,
        };
        sc.store.mutate_config(false, false, |c| c.audio.tier = next);
    }
    ui.add_space(6.0);
    let tier_desc = match (cfg.audio.tier, lang) {
        (GuidanceTier::Minimal, UiLanguage::ZhCn) => "仅播报高危应急、必做起降检查单与严重偏航。",
        (GuidanceTier::Standard, UiLanguage::ZhCn) => "在极简基础上增加里程节点、天气、低油量 / AP / 拉平指引。",
        (GuidanceTier::Detailed, UiLanguage::ZhCn) => "全量提示：包含具体未系带座号、积水 / 呕吐及微幅偏航提醒。",
        (GuidanceTier::Minimal, UiLanguage::EnUs) => "Critical emergencies, required checklists, and severe off-course only.",
        (GuidanceTier::Standard, UiLanguage::EnUs) => "Adds milestones, weather, low fuel, AP trip, speed & flare callouts.",
        (GuidanceTier::Detailed, UiLanguage::EnUs) => "Everything: seat numbers, cabin puddles/mess, and slight deviations.",
    };
    ui.label(
        RichText::new(tier_desc)
            .size(12.0)
            .color(palette().text_secondary),
    );

    ui.add_space(26.0);

    // Audio Output Hairline Group
    section_heading(ui, tr(lang, "音频输出", "Audio Output"), None);
    let mut vol_pct = (cfg.audio.volume * 100.0).round();
    let vol_txt = format!("{vol_pct:.0}%");
    ui.horizontal(|ui| {
        ui.allocate_ui(vec2(104.0, 26.0), |ui| {
            ui.label(
                RichText::new(tr(lang, "播报总音量", "Master Volume"))
                    .size(13.0)
                    .color(palette().text_primary),
            );
        });
        if slim_slider(
            ui,
            "voice_vol_slider",
            &mut vol_pct,
            0.0,
            100.0,
            1.0,
            &vol_txt,
        ) {
            let v = (vol_pct / 100.0).clamp(0.0, 1.0);
            sc.store.mutate_config(true, false, |c| c.audio.volume = v);
        }
    });
    ui.add_space(4.0);
    hairline(ui);

    let mut muted = cfg.audio.muted;
    if toggle_row(
        ui,
        "sw_muted",
        tr(lang, "静音语音播报", "Mute Voice Callouts"),
        tr(
            lang,
            "保留悬浮条文字字幕，仅静音语音与提示音",
            "Keep HUD captions visible while muting voice and earcons",
        ),
        None,
        &mut muted,
        true,
    ) {
        sc.store.mutate_config(false, false, |c| c.audio.muted = muted);
    }

    let mut earcon = cfg.audio.earcon_enabled;
    if toggle_row(
        ui,
        "sw_earcon",
        tr(lang, "分级航空提示音", "Tiered Aviation Earcons"),
        tr(
            lang,
            "常规单叮（A1） / 注意双音（B2） / 紧急双响（C1）",
            "Info chime (A1) / Caution dual-tone (B2) / Alarm (C1)",
        ),
        None,
        &mut earcon,
        true,
    ) {
        sc.store
            .mutate_config(false, false, |c| c.audio.earcon_enabled = earcon);
    }

    let mut crash_sb = cfg.audio.announce_crash_in_standby;
    if toggle_row(
        ui,
        "sw_crash_sb",
        tr(lang, "离座待机时播报坠毁 / 迫降", "Announce Crash / Ditch in Standby"),
        tr(
            lang,
            "不在驾驶座时仍提醒重大坠毁事件",
            "Still call out crash or water ditching when out of cockpit",
        ),
        None,
        &mut crash_sb,
        false,
    ) {
        sc.store
            .mutate_config(false, false, |c| c.audio.announce_crash_in_standby = crash_sb);
    }

    ui.add_space(26.0);

    // Public Mic Broadcast (virtual audio cable auxiliary output)
    let hk_label = cfg.hotkeys.toggle_mic_broadcast.as_str();
    let mic_hint = if hk_label.trim().is_empty() {
        tr(lang, "可在快捷键页绑定热键", "Bind hotkey in Hotkeys tab").to_string()
    } else if lang.is_en() {
        format!("Hotkey: {hk_label}")
    } else {
        format!("热键：{hk_label}")
    };
    section_heading(
        ui,
        tr(lang, "公麦播报（虚拟麦克风）", "Mic Broadcast (Virtual Mic)"),
        Some(&mic_hint),
    );
    if state.output_devices.is_none() {
        state.output_devices = Some(enumerate_output_devices());
    }
    let devices = state.output_devices.as_deref().unwrap_or(&[]);
    // Count virtual cables even if currently set as Windows default so the tip never contradicts the dropdown.
    let has_virtual = devices.iter().any(|d| d.is_virtual_hint);

    let mut mic_on = sc.store.is_mic_broadcast_enabled();
    let mic_sub = match (sc.audio.is_null(), mic_on, &sc.audio_status.mic_device_state) {
        (true, _, _) => tr(
            lang,
            "当前处于 --no-audio 无音频模式，无法开启公麦播报",
            "Audio is disabled (--no-audio); mic broadcast is unavailable",
        )
        .to_string(),
        (false, false, _) => tr(
            lang,
            "独立于本地静音；每次启动默认关闭（提示音阶段开启可能直接并入当前句）",
            "Independent from local mute; always boots OFF (during lead-in cue, applies immediately)",
        )
        .to_string(),
        (false, true, AudioDeviceState::Ready { device_name }) => {
            if lang.is_en() {
                format!("Live → {device_name}")
            } else {
                format!("推流中 → {device_name}")
            }
        }
        (false, true, AudioDeviceState::Unavailable { reason })
            if reason.as_ref() == "same_as_default" =>
        {
            tr(
                lang,
                "所选设备与默认播放设备相同，已阻止推流以防回声",
                "Matches default playback device — blocked to prevent echo",
            )
            .to_string()
        }
        (false, true, AudioDeviceState::Unavailable { reason })
            if reason.as_ref() == "device_not_found" =>
        {
            tr(
                lang,
                "未找到所选虚拟麦克风设备，请刷新或重选",
                "Selected virtual device not found — refresh or pick another",
            )
            .to_string()
        }
        (false, true, AudioDeviceState::Unavailable { reason })
            if reason.as_ref() != "disabled" && reason.as_ref() != "no_device_selected" =>
        {
            if lang.is_en() {
                format!("Unavailable: {reason}")
            } else {
                format!("虚拟麦不可用：{reason}")
            }
        }
        (false, true, _) => tr(
            lang,
            "等待虚拟麦克风设备就绪…",
            "Waiting for virtual mic endpoint…",
        )
        .to_string(),
    };
    if toggle_row(
        ui,
        "sw_mic_broadcast",
        tr(lang, "开启公麦播报（走游戏公开麦）", "Broadcast to Game Mic"),
        &mic_sub,
        if mic_on {
            Some(match &sc.audio_status.mic_device_state {
                AudioDeviceState::Ready { .. } => palette().signal_ok,
                _ => palette().signal_warn,
            })
        } else {
            None
        },
        &mut mic_on,
        true,
    ) {
        sc.store.set_mic_broadcast_enabled(mic_on);
    }

    ui.add_space(6.0);
    let current_dev = cfg.audio.mic_broadcast_device.clone();
    let selected_label = match current_dev.as_deref() {
        Some(name) => name.to_string(),
        None => tr(lang, "未选择输出设备", "No device selected").to_string(),
    };
    let mut refresh_devices = false;
    ui.horizontal(|ui| {
        ui.allocate_ui(vec2(104.0, 28.0), |ui| {
            ui.label(
                RichText::new(tr(lang, "虚拟声卡设备", "Output Device"))
                    .size(13.0)
                    .color(palette().text_primary),
            );
        });
        let combo_w = (ui.available_width() - 96.0).clamp(160.0, 380.0);
        egui::ComboBox::from_id_salt("mic_dev_combo")
            .width(combo_w)
            .selected_text(selected_label)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(
                        current_dev.is_none(),
                        tr(lang, "（不绑定设备）", "(None)"),
                    )
                    .clicked()
                {
                    if sc.store.is_mic_broadcast_enabled() {
                        sc.store.set_mic_broadcast_enabled(false);
                    }
                    sc.store.mutate_config(false, false, |c| {
                        c.audio.mic_broadcast_device = None;
                    });
                }
                for dev in devices {
                    let is_sel = current_dev
                        .as_deref()
                        .is_some_and(|n| n.eq_ignore_ascii_case(&dev.name));
                    let suffix = if dev.is_default {
                        tr(lang, " [默认 · 防回声禁用]", " [Default · blocked]")
                    } else if dev.is_virtual_hint {
                        tr(lang, " [推荐]", " [Virtual]")
                    } else {
                        ""
                    };
                    let lbl = format!("{}{suffix}", dev.name);
                    if ui
                        .add_enabled(!dev.is_default, egui::Button::selectable(is_sel, lbl))
                        .clicked()
                    {
                        sc.store.mutate_config(false, false, |c| {
                            c.audio.mic_broadcast_device = Some(dev.name.clone());
                        });
                    }
                }
            });
        if ghost_button(ui, tr(lang, "刷新设备", "Refresh"), vec2(84.0, 28.0)) {
            refresh_devices = true;
        }
    });
    if refresh_devices {
        state.output_devices = Some(enumerate_output_devices());
        sc.store.retry_mic_broadcast_if_enabled();
    }

    ui.add_space(6.0);
    let mut mic_vol_pct = (cfg.audio.mic_broadcast_volume * 100.0).round();
    let mic_vol_txt = format!("{mic_vol_pct:.0}%");
    ui.horizontal(|ui| {
        ui.allocate_ui(vec2(104.0, 26.0), |ui| {
            ui.label(
                RichText::new(tr(lang, "公麦音量", "Mic Volume"))
                    .size(13.0)
                    .color(palette().text_primary),
            );
        });
        if slim_slider(
            ui,
            "mic_vol_slider",
            &mut mic_vol_pct,
            0.0,
            100.0,
            1.0,
            &mic_vol_txt,
        ) {
            let v = (mic_vol_pct / 100.0).clamp(0.0, 1.0);
            sc.store
                .mutate_config(true, false, |c| c.audio.mic_broadcast_volume = v);
        }
    });

    if !has_virtual {
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(
                RichText::new(tr(
                    lang,
                    "未检测到虚拟声卡。如需将副驾语音送入公开麦，请先安装免费 VB-CABLE 并在上方选择 CABLE Input（游戏麦克风选 CABLE Output；自己的人声可用 Windows「侦听此设备」或 Voicemeeter 混入）。",
                    "No virtual audio cable detected. Install VB-CABLE, pick CABLE Input above, set game mic to CABLE Output, and route your own mic via Windows 'Listen to this device' or Voicemeeter.",
                ))
                .size(11.5)
                .color(palette().text_tertiary),
            )
            .wrap(),
        );
    }

    ui.add_space(26.0);

    // 5 Category Hairline Switches
    section_heading(
        ui,
        tr(lang, "分类播报", "Alert Categories"),
        Some(tr(lang, "5 类独立开关", "5 toggles")),
    );
    let mut cl = cfg.categories.checklists;
    let mut nav = cfg.categories.navigation;
    let mut eco = cfg.categories.economy_control;
    let mut haz = cfg.categories.hazards;
    let mut flavor = cfg.categories.landing_flavor;

    let c1 = toggle_row(
        ui,
        "cat_cl",
        tr(lang, "起降检查单", "Checklists"),
        tr(lang, "舱门、安全带、起落架与襟翼", "DOOR, BELT, GEAR & FLAP checks"),
        None,
        &mut cl,
        true,
    );
    let c2 = toggle_row(
        ui,
        "cat_nav",
        tr(lang, "航线与偏航导航", "Navigation & Route"),
        tr(lang, "里程节点、偏航修正与天气变化", "Milestones, turns, ridges, weather & briefings"),
        None,
        &mut nav,
        true,
    );
    let c3 = toggle_row(
        ui,
        "cat_eco",
        tr(lang, "操控与节能建议", "Speed & Economy"),
        tr(lang, "高油门、低油量、AP 断开与拉平", "Speed coaching, fuel, AP trip & flare"),
        None,
        &mut eco,
        true,
    );
    let c4 = toggle_row(
        ui,
        "cat_haz",
        tr(lang, "高危险情预警", "Hazards & Emergencies"),
        tr(lang, "失火、失压、失速、GPWS 与鸟群威胁", "FIRE, BRCH, STALL, GPWS & BIRD threats"),
        Some(palette().signal_crit),
        &mut haz,
        true,
    );
    let c5 = toggle_row(
        ui,
        "cat_flavor",
        tr(lang, "着陆评价与情绪", "Landing & Flavor"),
        tr(lang, "入座欢迎、轻 / 硬着陆反馈语", "Seat welcome and touchdown feedback"),
        None,
        &mut flavor,
        false,
    );

    if c1 || c2 || c3 || c4 || c5 {
        sc.store.mutate_config(false, false, |c| {
            c.categories.checklists = cl;
            c.categories.navigation = nav;
            c.categories.economy_control = eco;
            c.categories.hazards = haz;
            c.categories.landing_flavor = flavor;
        });
    }

    if !haz {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 3.5, palette().signal_warn);
            ui.label(
                RichText::new(tr(
                    lang,
                    "关闭「高危险情预警」后，将失去失火 / 失压 / 失速 / GPWS 语音告警。",
                    "Disabling Hazards mutes FIRE / BRCH / STALL / GPWS voice alerts.",
                ))
                .size(12.0)
                .color(palette().signal_warn),
            );
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn voice_spotlight_card(
    ui: &mut Ui,
    selected: bool,
    title: &str,
    tagline: &str,
    accent: Color32,
    energetic: bool,
    pack: VoicePackId,
    lang: UiLanguage,
    store: &AppConfigStore,
) {
    let fill = if selected {
        palette().surface_top
    } else {
        palette().surface
    };
    let border = if selected {
        color_with_alpha(accent, 0.70)
    } else {
        palette().hairline
    };
    let resp = Frame::new()
        .fill(fill)
        .stroke(Stroke::new(if selected { 1.4_f32 } else { 1.0_f32 }, border))
        .corner_radius(CornerRadius::same(13))
        .inner_margin(16.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(title)
                        .family(bold_family())
                        .size(16.0)
                        .color(palette().text_primary),
                );
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new(tagline)
                    .size(12.0)
                    .color(palette().text_secondary),
            );
            ui.add_space(10.0);
            let wave_w = ui.available_width();
            let (wave_r, _) = ui.allocate_exact_size(vec2(wave_w, 28.0), Sense::hover());
            draw_waveform_motif(
                ui.painter(),
                wave_r,
                color_with_alpha(accent, if selected { 0.42 } else { 0.18 }),
                energetic,
            );
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if selected {
                    selected_badge(ui, tr(lang, "当前已选", "Selected"), accent, 32.0);
                } else if accent_button(ui, tr(lang, "启用", "Enable"), vec2(88.0, 32.0)) {
                    store.mutate_config(false, false, |c| c.audio.voice_pack = pack);
                }
                if ghost_button(ui, tr(lang, "试听一句", "Audition"), vec2(92.0, 32.0)) {
                    if store.snapshot().audio.muted {
                        store.notify_ui(UiNotify::Toast {
                            message: tr(
                                lang,
                                "当前已静音，请先取消静音再试听",
                                "Voice is muted — unmute to audition",
                            )
                            .to_string(),
                        });
                    } else {
                        store.audition_next_clip(pack);
                    }
                }
            });
        });

    if selected {
        draw_top_specular_line(ui.painter(), resp.response.rect, 18.0, accent, 0.55);
    }
}

// ---------------------------------------------------------------------------
// Tab 3: Car-Nav HUD & Live Preview (NEVER edits hud.rs!)
// ---------------------------------------------------------------------------

fn render_tab_hud(ui: &mut Ui, state: &mut SettingsState, sc: &mut SettingsContext<'_>) {
    let cfg = sc.store.snapshot();
    let lang = cfg.general.language;
    let locked = sc.store.is_hud_locked();

    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(
                RichText::new(tr(lang, "车机悬浮条", "HUD Overlay"))
                    .family(bold_family())
                    .size(24.0)
                    .color(palette().text_primary),
            );
            ui.add_space(3.0);
            ui.label(
                RichText::new(tr(
                    lang,
                    "实时预览与外观设置；单屏叠层请将游戏设为无边框窗口化。",
                    "Live preview & layout; use Borderless Windowed mode in-game.",
                ))
                .size(12.5)
                .color(palette().text_secondary),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let lbl = if locked {
                tr(lang, "解锁位置拖动", "Unlock Drag")
            } else {
                tr(lang, "锁定点击穿透", "Lock HUD")
            };
            if accent_button(ui, lbl, vec2(124.0, 36.0)) {
                sc.store.toggle_hud_locked();
            }
        });
    });
    ui.add_space(18.0);

    // Horizon-gradient live preview stage using REAL render_hud untouched via UiBuilder!
    let avail_w = ui.available_width();
    let max_fit_scale = ((avail_w - 40.0) / HUD_CANVAS_W).clamp(0.80, 1.08);
    let preview_scale = cfg.hud.scale.min(max_fit_scale);
    let mut preview_cfg = cfg.clone();
    preview_cfg.hud.scale = preview_scale;
    let preview_vm = build_preview_vm(&preview_cfg);

    let stage_h = HUD_CANVAS_H * preview_scale + 70.0;
    let (stage_rect, _) = ui.allocate_exact_size(vec2(avail_w, stage_h), Sense::hover());
    let p = ui.painter();

    // Rounded backdrop with night-sky horizon gradient (inner rounded sky + bottom plane)
    let sky_top = Color32::from_rgb(0x0E, 0x1A, 0x2B);
    let sky_bot = Color32::from_rgb(0x13, 0x26, 0x3B);
    let hy = stage_rect.bottom() - 28.0;
    p.rect_filled(stage_rect, CornerRadius::same(14), sky_top);
    let mid_r = Rect::from_min_max(
        pos2(stage_rect.left() + 1.0, stage_rect.top() + 12.0),
        pos2(stage_rect.right() - 1.0, hy),
    );
    paint_vertical_gradient(p, mid_r, sky_top, sky_bot);
    p.rect_filled(
        Rect::from_min_max(pos2(stage_rect.left() + 1.0, hy), pos2(stage_rect.right() - 1.0, stage_rect.bottom() - 1.0)),
        CornerRadius { nw: 0, ne: 0, sw: 13, se: 13 },
        Color32::from_rgb(0x0A, 0x0F, 0x16),
    );
    draw_top_specular_line(
        p,
        Rect::from_min_size(pos2(stage_rect.left(), hy), vec2(stage_rect.width(), 2.0)),
        32.0,
        palette().accent,
        0.38,
    );
    p.rect_stroke(
        stage_rect,
        CornerRadius::same(14),
        Stroke::new(1.0_f32, palette().hairline),
        egui::StrokeKind::Inside,
    );
    p.text(
        pos2(stage_rect.center().x, stage_rect.top() + 18.0),
        Align2::CENTER_CENTER,
        tr(
            lang,
            "模拟游戏顶部夜空（实际运行背景完全透明）",
            "Simulated sky backdrop (transparent at runtime)",
        ),
        FontId::proportional(11.5),
        palette().text_tertiary,
    );

    let hud_w = HUD_CANVAS_W * preview_scale;
    let hud_h = HUD_CANVAS_H * preview_scale;
    let hud_rect = Rect::from_center_size(
        pos2(stage_rect.center().x, stage_rect.top() + 34.0 + hud_h * 0.5),
        vec2(hud_w, hud_h),
    );
    let act = ui
        .scope_builder(egui::UiBuilder::new().max_rect(hud_rect), |ui| {
            render_hud(
                ui,
                &preview_vm,
                &preview_cfg,
                1.0,
                locked,
                sc.store.is_mic_broadcast_enabled(),
                matches!(
                    sc.audio_status.mic_device_state,
                    AudioDeviceState::Ready { .. }
                ),
                None,
                ui.ctx().input(|i| i.time),
                false,
            )
        })
        .inner;
    // Keep preview animations running only while Settings is visible (avoid background 30 fps churn).
    if ui.ctx().input(|i| !i.viewport().minimized.unwrap_or(false)) {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
    }
    match act {
        HudAction::ResetPosition => {
            sc.store.reset_hud_pos();
            state.status_feedback = Some(
                tr(
                    lang,
                    "已重置悬浮条到主屏顶部居中",
                    "HUD reset to primary top-center",
                )
                .to_string(),
            );
        }
        HudAction::LockNow => {
            sc.store.set_hud_locked(true);
            state.status_feedback = Some(
                tr(lang, "已锁定点击穿透", "HUD locked (click-through)").to_string(),
            );
        }
        _ => {}
    }

    if cfg.hud.scale > max_fit_scale + 0.01 {
        ui.add_space(5.0);
        ui.label(
            RichText::new(tr(
                lang,
                "注：当前窗口较窄，预览已按窗口宽度收敛；实际悬浮条仍按设定比例渲染。",
                "Note: preview scaled down to fit window; actual HUD uses configured scale.",
            ))
            .size(11.5)
            .color(palette().text_tertiary),
        );
    }

    ui.add_space(24.0);

    // Side-by-side sleek sliders
    ui.columns(2, |cols| {
        let mut op_pct = (cfg.hud.opacity * 100.0).round();
        let op_txt = format!("{op_pct:.0}%");
        cols[0].label(
            RichText::new(tr(lang, "背景不透明度", "Background Opacity"))
                .size(13.0)
                .color(palette().text_primary),
        );
        cols[0].add_space(4.0);
        if slim_slider(
            &mut cols[0],
            "hud_opacity_slider",
            &mut op_pct,
            35.0,
            100.0,
            1.0,
            &op_txt,
        ) {
            let v = (op_pct / 100.0).clamp(0.35, 1.0);
            sc.store.mutate_config(true, false, |c| c.hud.opacity = v);
        }

        let mut scale_pct = (cfg.hud.scale * 100.0).round();
        let scale_txt = format!("{scale_pct:.0}%");
        cols[1].label(
            RichText::new(tr(lang, "悬浮条缩放", "HUD Scale"))
                .size(13.0)
                .color(palette().text_primary),
        );
        cols[1].add_space(4.0);
        if slim_slider(
            &mut cols[1],
            "hud_scale_slider",
            &mut scale_pct,
            80.0,
            140.0,
            5.0,
            &scale_txt,
        ) {
            let v = (scale_pct / 100.0).clamp(0.80, 1.40);
            sc.store.mutate_config(true, false, |c| c.hud.scale = v);
        }
    });

    ui.add_space(22.0);
    hairline(ui);
    ui.add_space(6.0);

    let mut vis = cfg.hud.visible;
    if toggle_row(
        ui,
        "hud_vis",
        tr(lang, "显示车机迷你悬浮条", "Show Mini HUD"),
        tr(lang, "关闭后仍保留语音播报", "Voice callouts remain active when hidden"),
        None,
        &mut vis,
        true,
    ) {
        sc.store.mutate_config(false, false, |c| c.hud.visible = vis);
    }
    let mut auto_only = cfg.hud.auto_show_cockpit_only;
    if toggle_row(
        ui,
        "hud_auto",
        tr(lang, "仅驾驶时自动浮出", "Show in Cockpit Only"),
        tr(
            lang,
            "离座自动收起，高危 P0 告警仍会自动亮起",
            "Hides in cabin/standby; wakes automatically on P0 alerts",
        ),
        None,
        &mut auto_only,
        true,
    ) {
        sc.store
            .mutate_config(false, false, |c| c.hud.auto_show_cockpit_only = auto_only);
    }

    ui.add_space(10.0);
    let monitors = enumerate_monitors();
    let active_mon = monitors
        .iter()
        .position(|m| m.is_primary)
        .map(|i| (i + 1, monitors[i]))
        .unwrap_or((1, monitors[0]));
    let dpi_pct = (active_mon.1.dpi as f32 / 96.0 * 100.0).round() as i32;

    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            let anchor_txt = match (cfg.hud.anchor, lang) {
                (HudAnchor::TopCenter, UiLanguage::ZhCn) => "顶部居中",
                (HudAnchor::Custom, UiLanguage::ZhCn) => "自定义",
                (HudAnchor::TopCenter, UiLanguage::EnUs) => "Top Center",
                (HudAnchor::Custom, UiLanguage::EnUs) => "Custom",
            };
            let pos_line = if lang.is_en() {
                format!("Position: {anchor_txt} · (X={}, Y={})", cfg.hud.pos_x, cfg.hud.pos_y)
            } else {
                format!("当前位置：{anchor_txt} · (X={}, Y={})", cfg.hud.pos_x, cfg.hud.pos_y)
            };
            let mon_line = if lang.is_en() {
                format!(
                    "Primary display #{} · {} × {} @ {}% DPI",
                    active_mon.0,
                    active_mon.1.bounds.width(),
                    active_mon.1.bounds.height(),
                    dpi_pct
                )
            } else {
                format!(
                    "主显示器 #{} · {} × {} @ {}% DPI（双屏可解锁拖动至副屏）",
                    active_mon.0,
                    active_mon.1.bounds.width(),
                    active_mon.1.bounds.height(),
                    dpi_pct
                )
            };
            ui.label(
                RichText::new(pos_line)
                    .size(12.5)
                    .color(palette().text_primary),
            );
            ui.label(
                RichText::new(mon_line)
                    .size(11.5)
                    .color(palette().text_tertiary),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ghost_button(ui, tr(lang, "重置到顶部居中", "Reset Top-Center"), vec2(138.0, 34.0)) {
                sc.store.reset_hud_pos();
                state.status_feedback = Some(
                    tr(
                        lang,
                        "已重置悬浮条位置到主屏顶部居中",
                        "HUD reset to primary top-center",
                    )
                    .to_string(),
                );
            }
        });
    });

    feedback_inline(ui, state.status_feedback.as_deref());
}

// ---------------------------------------------------------------------------
// Tab 4: Hotkeys & General
// ---------------------------------------------------------------------------

fn render_tab_hotkeys(ui: &mut Ui, state: &mut SettingsState, sc: &mut SettingsContext<'_>) {
    let cfg = sc.store.snapshot();
    let lang = cfg.general.language;

    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(
                RichText::new(tr(lang, "快捷键与常规", "Hotkeys & General"))
                    .family(bold_family())
                    .size(24.0)
                    .color(palette().text_primary),
            );
            ui.add_space(3.0);
            ui.label(
                RichText::new(tr(
                    lang,
                    "点击「修改」后直接按下新组合键，按 Esc 取消录制。",
                    "Click \"Edit\" and press a combo. Press Esc to cancel.",
                ))
                .size(12.5)
                .color(palette().text_secondary),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ghost_button(ui, tr(lang, "恢复默认快捷键", "Restore Defaults"), vec2(132.0, 34.0)) {
                state.capture = HotkeyCaptureState::Idle;
                sc.store.mutate_config(false, true, |c| {
                    c.hotkeys = tj_core::HotkeyConfig::default();
                });
                let defaults = tj_core::HotkeyConfig::default();
                state.status_feedback = Some(if lang.is_en() {
                    format!(
                        "Defaults restored: Mute {} / HUD {} / Drag {} / Voice {} / Tier {} / Mic {}",
                        defaults.toggle_mute,
                        defaults.toggle_hud,
                        defaults.toggle_drag_lock,
                        defaults.cycle_voice_pack,
                        defaults.cycle_guidance_tier,
                        defaults.toggle_mic_broadcast
                    )
                } else {
                    format!(
                        "已恢复默认快捷键：静音 {} / 悬浮条 {} / 解锁 {} / 风格 {} / 档位 {} / 公麦 {}",
                        defaults.toggle_mute,
                        defaults.toggle_hud,
                        defaults.toggle_drag_lock,
                        defaults.cycle_voice_pack,
                        defaults.cycle_guidance_tier,
                        defaults.toggle_mic_broadcast
                    )
                });
            }
        });
    });
    ui.add_space(20.0);

    let now_secs = ui.ctx().input(|i| i.time);
    let is_replay = sc.is_replay;
    if matches!(state.capture, HotkeyCaptureState::Listening { .. }) {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
    }

    section_heading(
        ui,
        tr(lang, "全局快捷键", "Global Hotkeys"),
        Some(tr(lang, "冲突状态实时如实呈现", "Live conflict check")),
    );

    for (idx, action) in HotkeyAction::ALL.iter().copied().enumerate() {
        let is_listening = matches!(
            state.capture,
            HotkeyCaptureState::Listening { action: a } if a == action
        );
        let conflict_owned: Option<String>;
        let (dot_color, status_text, is_long_conflict) = match sc.hotkey_statuses.get(&action) {
            Some(HotkeyRegStatus::Registered) => {
                (palette().signal_ok, tr(lang, "已生效", "Active"), false)
            }
            Some(HotkeyRegStatus::Conflict(conflict)) => {
                let msg = match conflict {
                    HotkeyConflict::InvalidFormat(err) => {
                        if lang.is_en() {
                            format!("Invalid syntax: {err}")
                        } else {
                            format!("无效格式：{err}")
                        }
                    }
                    HotkeyConflict::Duplicate(prev) => {
                        let lbl = prev.label_for(lang);
                        if lang.is_en() {
                            format!("Conflicts with \"{lbl}\"")
                        } else {
                            format!("与「{lbl}」重复")
                        }
                    }
                    HotkeyConflict::ManagerUnavailable => tr(
                        lang,
                        "热键管理器未初始化",
                        "Hotkey manager unavailable",
                    )
                    .to_string(),
                    HotkeyConflict::Occupied => tr(
                        lang,
                        "已被其他程序占用，请更换",
                        "Already in use by another app",
                    )
                    .to_string(),
                };
                let long = msg.chars().count() > 6;
                conflict_owned = Some(msg);
                (
                    palette().signal_crit,
                    conflict_owned.as_deref().unwrap_or(""),
                    long,
                )
            }
            Some(HotkeyRegStatus::Unbound) => {
                (palette().text_tertiary, tr(lang, "未绑定", "Unbound"), false)
            }
            Some(HotkeyRegStatus::DisabledReplay) => {
                (palette().text_tertiary, tr(lang, "回放禁用", "Replay off"), false)
            }
            None => {
                if action.get(&cfg.hotkeys).trim().is_empty() {
                    (palette().text_tertiary, tr(lang, "未绑定", "Unbound"), false)
                } else {
                    (palette().signal_warn, tr(lang, "注册中…", "Binding…"), false)
                }
            }
        };

        Frame::new()
            .fill(if is_listening {
                palette().accent_dim
            } else {
                Color32::TRANSPARENT
            })
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if text_action(ui, tr(lang, "清除", "Clear"), palette().text_tertiary) {
                            state.capture = HotkeyCaptureState::Idle;
                            sc.store.mutate_config(false, true, |c| {
                                action.set(&mut c.hotkeys, String::new());
                            });
                        }
                        if text_action(
                            ui,
                            if is_listening {
                                tr(lang, "取消", "Cancel")
                            } else {
                                tr(lang, "修改", "Edit")
                            },
                            palette().accent_text,
                        ) {
                            if is_listening {
                                state.capture = HotkeyCaptureState::Idle;
                                sc.shell.send_command(ShellCommand::ResumeAllHotkeys);
                            } else {
                                sc.shell.send_command(ShellCommand::SuspendAllHotkeys);
                                state.capture = HotkeyCaptureState::Listening { action };
                            }
                        }
                        if !is_long_conflict {
                            ui.add_space(4.0);
                            ui.label(RichText::new(status_text).size(11.5).color(dot_color));
                            let (dr, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                            ui.painter().circle_filled(dr.center(), 3.0, dot_color);
                        } else {
                            ui.add_space(4.0);
                            ui.label(RichText::new(tr(lang, "冲突", "Conflict")).size(11.5).color(dot_color));
                            let (dr, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                            ui.painter().circle_filled(dr.center(), 3.0, dot_color);
                        }

                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.allocate_ui(vec2(142.0, 26.0), |ui| {
                                ui.label(
                                    RichText::new(action.label_for(lang))
                                        .size(13.0)
                                        .color(palette().text_primary),
                                );
                            });
                            keycap_combo(ui, action.get(&cfg.hotkeys), is_listening, now_secs, lang);
                        });
                    });
                });
                if is_long_conflict {
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        ui.add_space(150.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(status_text).size(11.5).color(dot_color),
                            )
                            .wrap(),
                        );
                    });
                }
            });
        if idx + 1 < HotkeyAction::ALL.len() {
            hairline(ui);
        }
    }

    // Confirmation bar for duplicate/risky key binding
    if let HotkeyCaptureState::PendingConfirm {
        action,
        binding,
        warning,
        conflict_with,
    } = state.capture.clone()
    {
        ui.add_space(10.0);
        Frame::new()
            .fill(color_with_alpha(palette().signal_warn, 0.10))
            .stroke(Stroke::new(1.0_f32, color_with_alpha(palette().signal_warn, 0.45)))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(12.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(warning)
                        .size(12.5)
                        .color(palette().signal_warn),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if accent_button(ui, tr(lang, "确认替换", "Replace"), vec2(92.0, 30.0)) {
                        sc.store.mutate_config(false, true, |c| {
                            if let Some(other) = conflict_with {
                                other.set(&mut c.hotkeys, String::new());
                            }
                            action.set(&mut c.hotkeys, binding.clone());
                        });
                        state.capture = HotkeyCaptureState::Idle;
                    }
                    if ghost_button(ui, tr(lang, "取消", "Cancel"), vec2(74.0, 30.0)) {
                        state.capture = HotkeyCaptureState::Idle;
                        sc.shell.send_command(ShellCommand::ResumeAllHotkeys);
                    }
                });
            });
    }

    feedback_inline(ui, state.status_feedback.as_deref());

    ui.add_space(28.0);
    section_heading(ui, tr(lang, "语言与启动", "Language & Startup"), None);

    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(
                RichText::new(tr(lang, "外观主题", "Appearance"))
                    .size(13.0)
                    .color(palette().text_primary),
            );
            ui.label(
                RichText::new(tr(
                    lang,
                    "在北欧白浅色与黑曜石深色之间切换（仅影响设置与引导窗口）",
                    "Switch between Nordic Alabaster light and Obsidian dark (HUD stays dark glass)",
                ))
                .size(11.5)
                .color(palette().text_tertiary),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.allocate_ui(vec2(170.0, 32.0), |ui| {
                let theme_idx = if cfg.general.theme.is_light() { 1 } else { 0 };
                let labels = if lang.is_en() {
                    ["Dark", "Light"]
                } else {
                    ["深色", "浅色"]
                };
                if let Some(new_idx) = segmented_control(ui, "gen_theme_seg", &labels, theme_idx) {
                    let next = if new_idx == 1 {
                        UiTheme::Light
                    } else {
                        UiTheme::Dark
                    };
                    if next != cfg.general.theme {
                        sc.store.mutate_config(false, false, |c| {
                            c.general.theme = next;
                        });
                    }
                }
            });
        });
    });
    ui.add_space(8.0);
    hairline(ui);
    ui.add_space(8.0);

    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(
                RichText::new(tr(lang, "界面与语音语言", "Interface & Voice Language"))
                    .size(13.0)
                    .color(palette().text_primary),
            );
            ui.label(
                RichText::new(tr(
                    lang,
                    "英文模式自动切换为专业英文语音包",
                    "English mode automatically uses the Pro Nav (EN) voice pack",
                ))
                .size(11.5)
                .color(palette().text_tertiary),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.allocate_ui(vec2(170.0, 32.0), |ui| {
                let lang_idx = if lang.is_en() { 1 } else { 0 };
                if let Some(new_idx) = segmented_control(ui, "gen_lang_seg", &["中文", "English"], lang_idx) {
                    let next = if new_idx == 1 {
                        UiLanguage::EnUs
                    } else {
                        UiLanguage::ZhCn
                    };
                    if next != lang {
                        state.status_feedback = None;
                        sc.store.mutate_config(false, false, |c| {
                            if next == UiLanguage::EnUs && c.audio.voice_pack != VoicePackId::ProNavEn {
                                c.audio.last_zh_pack = Some(c.audio.voice_pack);
                            } else if next == UiLanguage::ZhCn && c.audio.voice_pack == VoicePackId::ProNavEn {
                                c.audio.voice_pack =
                                    c.audio.last_zh_pack.unwrap_or(VoicePackId::ProNav);
                            }
                            c.general.language = next;
                        });
                    }
                }
            });
        });
    });
    ui.add_space(8.0);
    hairline(ui);

    let mut launch_startup = cfg.general.launch_on_startup;
    if toggle_row(
        ui,
        "gen_startup",
        tr(lang, "开机自动启动", "Launch on Startup"),
        if is_replay {
            tr(lang, "回放模式已禁用写入系统开机自启项", "Disabled in replay mode")
        } else {
            tr(lang, "静默驻留系统托盘，不弹窗打扰", "Starts silently in the system tray")
        },
        None,
        &mut launch_startup,
        true,
    ) {
        if is_replay {
            state.status_feedback = Some(
                tr(
                    lang,
                    "回放模式不会修改系统开机自启注册表",
                    "Replay mode does not modify startup registry",
                )
                .to_string(),
            );
        } else if let Err(err) = startup::set_enabled(launch_startup) {
            state.status_feedback = Some(if lang.is_en() {
                format!("Failed to update startup setting: {err}")
            } else {
                format!("写入开机自启失败：{err}")
            });
        } else {
            sc.store.mutate_config(false, false, |c| {
                c.general.launch_on_startup = launch_startup;
            });
        }
    }

    let mut open_settings = cfg.general.open_settings_on_start;
    if toggle_row(
        ui,
        "gen_open_settings",
        tr(lang, "启动时自动打开设置窗口", "Open Settings on Launch"),
        tr(
            lang,
            "使用 --mode 参数跳过启动模式选择时生效；关闭后直接驻留托盘",
            "Applies when skipping the startup mode chooser via --mode; when off, stays in the tray",
        ),
        None,
        &mut open_settings,
        true,
    ) {
        sc.store.mutate_config(false, false, |c| {
            c.general.open_settings_on_start = open_settings;
        });
    }

    ui.add_space(12.0);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(
                RichText::new(tr(lang, "首次运行引导", "Setup Guide"))
                    .size(13.0)
                    .color(palette().text_primary),
            );
            ui.label(
                RichText::new(tr(
                    lang,
                    "随时重新浏览功能介绍、无边框显示示意与风格选择",
                    "Revisit overview, borderless display guide, and voice setup",
                ))
                .size(11.5)
                .color(palette().text_tertiary),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ghost_button(ui, tr(lang, "重新查看引导", "Reopen Guide"), vec2(124.0, 34.0)) {
                if !matches!(state.capture, HotkeyCaptureState::Idle) {
                    state.capture = HotkeyCaptureState::Idle;
                    sc.shell.send_command(ShellCommand::ResumeAllHotkeys);
                }
                *sc.on_reopen_onboarding = true;
            }
        });
    });
}

// ---------------------------------------------------------------------------
// Tab 5: About & Fingerprints
// ---------------------------------------------------------------------------

fn render_tab_about(ui: &mut Ui, state: &mut SettingsState, sc: &mut SettingsContext<'_>) {
    let lang = sc.store.snapshot().general.language;

    // Clean, balanced brand nameplate
    spotlight_card(ui, palette().accent, 18.0, |ui| {
        ui.horizontal(|ui| {
            let (logo_r, _) = ui.allocate_exact_size(vec2(52.0, 52.0), Sense::hover());
            draw_app_logo(ui.painter(), logo_r.center(), 52.0);
            ui.add_space(12.0);
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(APP_NAME)
                            .family(bold_family())
                            .size(24.0)
                            .color(palette().text_primary),
                    );
                    ui.add_space(6.0);
                    signal_pill(
                        ui,
                        &format!("v{}", env!("CARGO_PKG_VERSION")),
                        palette().accent,
                    );
                    signal_pill(ui, "MIT", palette().signal_ok);
                });
                ui.add_space(3.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(tr(
                            lang,
                            "《ALL PASSENGERS BUCKLE UP》Demo 飞行导航与离线语音副驾。",
                            "Offline flight navigation & voice copilot for ALL PASSENGERS BUCKLE UP Demo.",
                        ))
                        .size(12.5)
                        .color(palette().text_secondary),
                    )
                    .wrap(),
                );
            });
        });
    });

    ui.add_space(18.0);
    section_heading(ui, tr(lang, "项目信息", "Project"), None);
    copy_hairline_row(ui, tr(lang, "作者 / 维护者", "Author"), APP_AUTHOR, palette().text_primary, lang, state, true);
    copy_hairline_row(ui, tr(lang, "GitHub 主页", "GitHub"), APP_AUTHOR_URL, palette().text_secondary, lang, state, true);
    copy_hairline_row(ui, tr(lang, "项目源码仓库", "Repository"), APP_REPO_URL, palette().text_secondary, lang, state, false);

    ui.add_space(18.0);
    // Progressive disclosure drawer 1: Troubleshooting & Diagnostics (moved off Overview!)
    let mut show_diag = state.show_diagnostics;
    disclosure_header(
        ui,
        &mut show_diag,
        tr(lang, "故障排查与诊断工具", "Troubleshooting & Diagnostics"),
        tr(
            lang,
            "音频重连、日志目录、导出脱敏诊断包与连接详情",
            "Reconnect audio, open logs, export sanitized diagnostics & telemetry",
        ),
    );
    state.show_diagnostics = show_diag;
    if show_diag {
        ui.add_space(8.0);
        Frame::new()
            .fill(palette().surface_inset)
            .stroke(Stroke::new(1.0_f32, palette().hairline))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(14.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                render_diagnostics_drawer_body(ui, state, sc, lang);
            });
    }

    ui.add_space(10.0);
    // Progressive disclosure drawer 2: Checksums & Developer Metadata (collapsed by default)
    let mut show_fp = state.show_fingerprints;
    disclosure_header(
        ui,
        &mut show_fp,
        tr(lang, "程序校验与技术信息", "Checksums & Technical Info"),
        tr(
            lang,
            "EXE SHA-256 指纹、App ID、游戏构建指纹与技术栈",
            "Executable SHA-256, App ID, game build fingerprint & tech stack",
        ),
    );
    state.show_fingerprints = show_fp;
    if show_fp {
        let sha256 = app_exe_sha256();
        let short_sha = if sha256.len() >= 12 { &sha256[..12] } else { &sha256 };
        ui.add_space(8.0);
        Frame::new()
            .fill(palette().surface_inset)
            .stroke(Stroke::new(1.0_f32, palette().hairline))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(14.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                copy_hairline_row(ui, tr(lang, "应用标识 (App ID)", "App ID"), APP_ID, palette().text_primary, lang, state, true);
                copy_hairline_row(
                    ui,
                    tr(lang, "可执行文件", "Executable"),
                    &format!(
                        "{APP_EXE_NAME} · {} {} · {APP_LICENSE}",
                        std::env::consts::OS,
                        std::env::consts::ARCH
                    ),
                    palette().text_secondary,
                    lang,
                    state,
                    true,
                );
                let game_fp = match &sc.vm.attach_status {
                    AttachStatus::Ready { build_fingerprint, .. } => Some(build_fingerprint.as_str()),
                    AttachStatus::UnsupportedVersion { build_fingerprint, .. } => build_fingerprint.as_deref(),
                    _ => None,
                };
                if let Some(fp) = game_fp {
                    copy_hairline_row(ui, tr(lang, "游戏构建指纹", "Game Build ID"), fp, palette().signal_ok, lang, state, true);
                } else {
                    hairline_kv(
                        ui,
                        tr(lang, "游戏构建指纹", "Game Build ID"),
                        tr(lang, "暂未连接游戏（进入游戏后自动显示）", "Not connected (shown once game runs)"),
                        palette().text_tertiary,
                        true,
                    );
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(tr(lang, "EXE SHA-256", "EXE SHA-256"))
                            .family(bold_family())
                            .size(12.5)
                            .color(palette().text_primary),
                    );
                    let short_lbl = if lang.is_en() {
                        format!("short {short_sha}")
                    } else {
                        format!("短指纹 {short_sha}")
                    };
                    signal_pill(ui, &short_lbl, palette().accent);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ghost_button(ui, tr(lang, "复制完整哈希", "Copy SHA-256"), vec2(114.0, 28.0)) {
                            ui.ctx().copy_text(sha256.to_string());
                            state.status_feedback = Some(
                                tr(lang, "已复制完整 EXE SHA-256 指纹", "Copied full EXE SHA-256").to_string(),
                            );
                        }
                    });
                });
                ui.add_space(6.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(&sha256)
                            .monospace()
                            .size(11.0)
                            .color(palette().accent_text),
                    )
                    .selectable(true)
                    .wrap(),
                );
                ui.add_space(10.0);
                hairline(ui);
                ui.add_space(8.0);
                let target_line = if lang.is_en() {
                    format!("Target: {APP_TARGET_GAME}")
                } else {
                    format!("适配目标：{APP_TARGET_GAME}")
                };
                ui.label(
                    RichText::new(target_line)
                        .size(11.5)
                        .color(palette().text_secondary),
                );
                ui.label(
                    RichText::new("Rust 2021 · egui 0.33 · eframe · rodio · tray-icon · global-hotkey · windows-rs · sha2 · zip")
                        .size(11.0)
                        .color(palette().text_tertiary),
                );
            });
    }

    feedback_inline(ui, state.status_feedback.as_deref());
}

#[allow(clippy::too_many_arguments)]
fn copy_hairline_row(
    ui: &mut Ui,
    label: &str,
    value: &str,
    color: Color32,
    lang: UiLanguage,
    state: &mut SettingsState,
    divider: bool,
) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if text_action(ui, tr(lang, "复制", "Copy"), palette().accent_text) {
                ui.ctx().copy_text(value.to_string());
                state.status_feedback = Some(if lang.is_en() {
                    format!("Copied \"{label}\"")
                } else {
                    format!("已复制「{label}」")
                });
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.allocate_ui(vec2(138.0, 20.0), |ui| {
                    ui.label(
                        RichText::new(label)
                            .size(12.5)
                            .color(palette().text_tertiary),
                    );
                });
                ui.add(
                    egui::Label::new(RichText::new(value).size(12.5).color(color))
                        .selectable(true)
                        .wrap(),
                );
            });
        });
    });
    ui.add_space(6.0);
    if divider {
        hairline(ui);
    }
}

/// Builds a realistic in-flight sample view model exclusively for the Settings HUD preview.
fn build_preview_vm(cfg: &UserConfig) -> UiViewModel {
    let caption = match cfg.audio.voice_pack {
        VoicePackId::ProNav => "已进入进近阶段，轮襟就位，注意自动驾驶已断开",
        VoicePackId::MemeCopilot => "2.4 公里落地啦，轮襟放好了，AP 断了别发呆",
        VoicePackId::ProNavEn => "APP active · GEAR & FLAP set · AP disengaged",
    };
    UiViewModel {
        updated_at_ms: 0,
        attach_status: AttachStatus::Ready {
            pid: 12345,
            build_fingerprint: "preview".to_string(),
            has_waypoints: true,
            way_probe_status: "preview".to_string(),
        },
        replay: None,
        role: RoleMode::Pilot,
        session: SessionMode::Multi,
        crew_count: 3,
        phase: FlightPhase::Approach,
        guidance_tier: cfg.audio.tier,
        active_voice_pack: cfg.audio.voice_pack,
        muted: cfg.audio.muted,
        nav: NavViewModel {
            rem_km: Some(2.4),
            eta_sec: Some(78),
            off_route_m: 145.0,
            turn_direction: Some(TurnDirection::Left),
            turn_severity: OffRouteSeverity::Moderate,
            nav_source: None,
            heading_deg: Some(274.0),
            weather: None,
            threat: None,
        },
        telemetry: Some(TelemetryStrip {
            alt_m: 185.0,
            speed_mps: 62.0,
            vs_mps: -4.2,
            fuel_pct: 68,
            hull_pct: 92,
            hull_dropping: false,
            throttle_pct: 54,
            ap_on: false,
            gear_down: true,
            flaps_down: true,
            belt_on: true,
            endurance_sec: Some(420),
            pax_seated: Some(12),
            pax_unbuckled: Some(0),
            pitch_deg: 0.0,
            roll_deg: 0.0,
            ap_heading: None,
            ap_altitude: None,
            ice_l: 0.0,
            ice_r: 0.0,
        }),
        checklist: ChecklistDots {
            doors: ChecklistDotStatus::Ok,
            belts: ChecklistDotStatus::Ok,
            gear: ChecklistDotStatus::Ok,
            flaps: ChecklistDotStatus::Ok,
            ap: ChecklistDotStatus::Warning,
        },
        active_alerts: Vec::new(),
        caption_pill: Some(CaptionPill {
            text: caption.to_string(),
            priority: Priority::P2Normal,
            icon: AlertIconKind::Nav,
            clip_id: ClipId::ApproachGearMissing,
            extra_active_count: 0,
            shown_at_ms: 0,
            expires_at_ms: u64::MAX,
        }),
        map: None,
        standby_p0_wakeup: false,
        diagnostics: EngineDiagnostics::default(),
    }
}
