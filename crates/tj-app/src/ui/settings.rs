use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Rect, RichText,
    ScrollArea, Sense, Stroke, Ui,
};
use tj_audio::{AudioCommand, AudioDeviceState, AudioStatus, VoiceOutput};
use tj_core::{
    AlertIconKind, AppCommand, AttachStatus, CaptionPill, ChecklistDotStatus, ChecklistDots,
    ClipId, EngineDiagnostics, FlightPhase, GuidanceTier, HudAnchor, NavViewModel, OffRouteSeverity,
    Priority, ReplayCommand, RoleMode, SessionMode, TelemetryStrip, TurnDirection, UiViewModel,
    UserConfig, VoicePackId,
};

use crate::config_store::{AppConfigStore, UiNotify};
use crate::diagnostics::{
    app_exe_sha256, build_env_summary, export_diagnostics_zip, open_folder, reveal_in_explorer,
    APP_AUTHOR, APP_AUTHOR_URL, APP_EXE_NAME, APP_ID, APP_LICENSE, APP_NAME, APP_REPO_URL,
    APP_TARGET_GAME,
};
use crate::paths::AppPaths;
use crate::shell::{HotkeyAction, HotkeyRegStatus, ShellCommand, ShellHandle};
use crate::startup;
use crate::ui::controls::{
    accent_button, draw_top_specular_line, draw_waveform_motif, ghost_button, hairline,
    keycap_combo, page_title, paint_vertical_gradient, section_heading, segmented_control,
    signal_pill, slim_slider, spotlight_card, text_action, toggle_row,
};
use crate::ui::fonts::bold_family;
use crate::ui::hotkey_capture::{poll_capture_event, CaptureOutcome, HotkeyCaptureState};
use crate::ui::hud::{render_hud, HudAction, HUD_CANVAS_H, HUD_CANVAS_W};
use crate::ui::icons::{draw_app_logo, draw_nav_icon, NavIconKind};
use crate::ui::theme::{apply_settings_visuals, color_with_alpha, ui_palette};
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
}

pub fn render_settings(ctx: &egui::Context, state: &mut SettingsState, sc: &mut SettingsContext<'_>) {
    apply_settings_visuals(ctx);
    let cfg = sc.store.snapshot();

    // Handle active hotkey capture strictly while on the Hotkeys & General tab.
    if state.tab == SettingsTab::HotkeysGeneral {
        if let HotkeyCaptureState::Listening { action } = state.capture {
            let events = ctx.input(|i| i.events.clone());
            match poll_capture_event(
                &events,
                action,
                &cfg.hotkeys,
                crate::win32::is_win_key_down(),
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
                    state.status_feedback = Some(format!("已绑定 {} -> {binding}", action.label()));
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
        .frame(Frame::new().fill(ui_palette::BG_SIDEBAR).inner_margin(16.0))
        .show(ctx, |ui| {
            // Right hairline edge separator
            let panel_rect = ui.max_rect();
            ui.painter().line_segment(
                [
                    pos2(panel_rect.right() + 16.0, panel_rect.top() - 16.0),
                    pos2(panel_rect.right() + 16.0, panel_rect.bottom() + 16.0),
                ],
                Stroke::new(1.0_f32, ui_palette::HAIRLINE),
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
                        RichText::new(APP_NAME)
                            .family(bold_family())
                            .size(15.5)
                            .color(ui_palette::TEXT_PRIMARY),
                    );
                    ui.label(
                        RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                            .size(11.5)
                            .color(ui_palette::TEXT_TERTIARY),
                    );
                });
            });

            ui.add_space(24.0);
            nav_row(ui, &mut state.tab, SettingsTab::Connection, NavIconKind::Overview, "概览");
            ui.add_space(10.0);
            hairline(ui);
            ui.add_space(10.0);
            nav_row(ui, &mut state.tab, SettingsTab::Voice, NavIconKind::Voice, "语音与播报");
            nav_row(ui, &mut state.tab, SettingsTab::Hud, NavIconKind::Hud, "车机悬浮条");
            nav_row(
                ui,
                &mut state.tab,
                SettingsTab::HotkeysGeneral,
                NavIconKind::Hotkeys,
                "快捷键与常规",
            );
            ui.add_space(10.0);
            hairline(ui);
            ui.add_space(10.0);
            nav_row(ui, &mut state.tab, SettingsTab::About, NavIconKind::About, "关于");

            // Minimal footer status dot (no heavy box)
            ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                ui.add_space(2.0);
                draw_sidebar_footer_status(ui, sc.vm);
                ui.add_space(10.0);
                hairline(ui);
            });
        });

    if state.tab != prev_tab {
        state.status_feedback = None;
        if !matches!(state.capture, HotkeyCaptureState::Idle) {
            state.capture = HotkeyCaptureState::Idle;
            sc.shell.send_command(ShellCommand::ResumeAllHotkeys);
        }
    }

    // Open spacious central canvas
    egui::CentralPanel::default()
        .frame(Frame::new().fill(ui_palette::BG_WINDOW).inner_margin(28.0))
        .show(ctx, |ui| {
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let content_w = ui.available_width().min(MAX_CONTENT_WIDTH);
                    ui.set_max_width(content_w);
                    match state.tab {
                        SettingsTab::Connection => render_tab_connection(ui, state, sc),
                        SettingsTab::Voice => render_tab_voice(ui, sc),
                        SettingsTab::Hud => render_tab_hud(ui, state, sc),
                        SettingsTab::HotkeysGeneral => render_tab_hotkeys(ui, state, sc),
                        SettingsTab::About => render_tab_about(ui, state, sc),
                    }
                    ui.add_space(16.0);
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
    let hovered = resp.hovered();

    if selected {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(8), ui_palette::ACCENT_DIM);
        let bar = Rect::from_min_size(pos2(rect.left(), rect.top() + 9.0), vec2(2.5, 18.0));
        ui.painter()
            .rect_filled(bar, CornerRadius::same(2), ui_palette::ACCENT);
    } else if hovered {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(8), ui_palette::SURFACE_HOVER);
    }

    let icon_color = if selected {
        ui_palette::ACCENT
    } else if hovered {
        ui_palette::TEXT_SECONDARY
    } else {
        ui_palette::TEXT_TERTIARY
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
            ui_palette::TEXT_PRIMARY
        } else {
            ui_palette::TEXT_SECONDARY
        },
    );

    if resp.clicked() {
        *current = target;
    }
    ui.add_space(2.0);
}

fn draw_sidebar_footer_status(ui: &mut Ui, vm: &UiViewModel) {
    let (dot, txt) = match &vm.attach_status {
        AttachStatus::Searching => (ui_palette::TEXT_TERTIARY, "等待游戏"),
        AttachStatus::Attaching { .. } => (ui_palette::SIGNAL_WARN, "正在连接…"),
        AttachStatus::Ready { .. } => (ui_palette::SIGNAL_OK, "已连接"),
        AttachStatus::AccessDenied { .. } => (ui_palette::SIGNAL_CRIT, "权限不足"),
        AttachStatus::UnsupportedVersion { .. } => (ui_palette::SIGNAL_CRIT, "版本未适配"),
        AttachStatus::Disconnected { .. } => (ui_palette::SIGNAL_WARN, "已断开"),
        AttachStatus::Replay { .. } => (ui_palette::SIGNAL_REPLAY, "离线回放"),
    };
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
        ui.painter()
            .circle_filled(r.center(), 6.0, color_with_alpha(dot, 0.20));
        ui.painter().circle_filled(r.center(), 3.2, dot);
        ui.label(RichText::new(txt).size(12.0).color(ui_palette::TEXT_SECONDARY));
    });
}

fn feedback_inline(ui: &mut Ui, msg: Option<&str>) {
    if let Some(text) = msg {
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(6.0, 6.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 3.0, ui_palette::ACCENT);
            ui.label(
                RichText::new(text)
                    .size(12.0)
                    .color(ui_palette::ACCENT_TEXT),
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
                    .color(ui_palette::TEXT_TERTIARY),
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
    page_title(
        ui,
        "概览与连接",
        "实时查看游戏连接状态、当前航班阶段与音频健康度。",
    );

    let (accent, headline, badge, desc) = match &sc.vm.attach_status {
        AttachStatus::Searching => (
            ui_palette::ACCENT,
            "等待游戏启动",
            "待连接",
            "专为《ALL PASSENGERS BUCKLE UP》Demo 打造的飞行出行导航副驾。启动游戏后自动连接，提供顶部悬浮条与分级语音提醒。",
        ),
        AttachStatus::Attaching { .. } => (
            ui_palette::SIGNAL_WARN,
            "正在连接游戏进程",
            "校验反射结构",
            "正在校验 UE 5.8 反射字段与内存布局，通常 1–2 秒内完成。",
        ),
        AttachStatus::Ready { .. } => (
            ui_palette::SIGNAL_OK,
            "已连接 · 实时护航中",
            "实时同步",
            "正在追踪航线里程、偏航修正、起降检查单与客舱险情，并通过语音与悬浮条协同提示。",
        ),
        AttachStatus::AccessDenied { .. } => (
            ui_palette::SIGNAL_CRIT,
            "无法读取游戏进程",
            "权限不足",
            crate::ui::ACCESS_DENIED_GUIDANCE,
        ),
        AttachStatus::UnsupportedVersion { .. } => (
            ui_palette::SIGNAL_CRIT,
            "当前游戏版本暂未适配",
            "已暂停播报",
            "为避免误报，已暂停遥测语音与悬浮条提示。请点击下方「导出诊断包」反馈版本信息。",
        ),
        AttachStatus::Disconnected { reason } if reason.starts_with("回放文件打开失败") => (
            ui_palette::SIGNAL_CRIT,
            "回放文件打开失败",
            "无法读取日志",
            "请检查 --replay 参数指向的快照日志路径是否存在、可读；修正后重新启动即可。",
        ),
        AttachStatus::Disconnected { .. } => (
            ui_palette::SIGNAL_WARN,
            "游戏连接已断开",
            "等待重新启动",
            "重启游戏后将自动重新连接，无需重启 APBU First Officer。",
        ),
        AttachStatus::Replay { .. } => (
            ui_palette::SIGNAL_REPLAY,
            "离线回放模式",
            "重播快照日志",
            "正在回放本地飞行快照日志，可直接暂停、重播或调节播放倍速。",
        ),
    };

    // Single focal Hero Spotlight Stage
    spotlight_card(ui, accent, 20.0, |ui| {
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
                            .color(ui_palette::TEXT_PRIMARY),
                    );
                    ui.add_space(4.0);
                    signal_pill(ui, badge, accent);
                });
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(desc)
                            .size(12.5)
                            .color(ui_palette::TEXT_SECONDARY),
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
                format!(
                    "回放结束 · t = {:.1}s / {:.1}s（可点「从头重播」）",
                    rep.current_sec, rep.total_sec
                )
            } else {
                format!("t = {:.1}s / {:.1}s", rep.current_sec, rep.total_sec)
            };
            ui.add(
                egui::ProgressBar::new(progress)
                    .desired_height(6.0)
                    .fill(ui_palette::SIGNAL_REPLAY)
                    .text(progress_text),
            );
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                let lbl = if rep.finished {
                    "已结束"
                } else if rep.paused {
                    "继续播放"
                } else {
                    "暂停"
                };
                if accent_button(ui, lbl, vec2(84.0, 30.0)) && !rep.finished {
                    let _ = sc
                        .engine_tx
                        .try_send(AppCommand::ReplayControl(ReplayCommand::TogglePause));
                }
                if ghost_button(ui, "从头重播", vec2(84.0, 30.0)) {
                    let _ = sc
                        .engine_tx
                        .try_send(AppCommand::ReplayControl(ReplayCommand::Restart));
                }
                ui.add_space(6.0);
                for sp in [0.5_f32, 1.0, 2.0, 3.0, 5.0, 10.0] {
                    let sel = (rep.speed - sp).abs() < 0.05;
                    let col = if sel {
                        ui_palette::SIGNAL_REPLAY
                    } else {
                        ui_palette::TEXT_SECONDARY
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

    ui.add_space(22.0);

    // Frameless horizontal telemetry strip (vertical hairlines only!)
    let (conn_val, conn_col) = match &sc.vm.attach_status {
        AttachStatus::Ready { .. } => ("已就绪", ui_palette::SIGNAL_OK),
        AttachStatus::Searching => ("等待中", ui_palette::TEXT_SECONDARY),
        AttachStatus::Attaching { .. } => ("连接中", ui_palette::SIGNAL_WARN),
        AttachStatus::AccessDenied { .. } | AttachStatus::UnsupportedVersion { .. } => {
            ("异常", ui_palette::SIGNAL_CRIT)
        }
        AttachStatus::Disconnected { reason } if reason.starts_with("回放文件打开失败") => {
            ("回放失败", ui_palette::SIGNAL_CRIT)
        }
        AttachStatus::Disconnected { .. } => ("已断开", ui_palette::SIGNAL_WARN),
        AttachStatus::Replay { .. } => ("回放中", ui_palette::SIGNAL_REPLAY),
    };
    let (role_val, role_col) = match sc.vm.role {
        RoleMode::Pilot => ("主驾", ui_palette::ACCENT_TEXT),
        RoleMode::Copilot => ("副驾", ui_palette::SIGNAL_COPILOT),
        RoleMode::Standby => ("待机", ui_palette::TEXT_SECONDARY),
    };
    let (audio_val, audio_col) = if sc.audio_status.pack_error.is_some() {
        ("语音包异常", ui_palette::SIGNAL_CRIT)
    } else if sc.audio_status.pack_loading {
        ("加载中", ui_palette::SIGNAL_WARN)
    } else {
        let missing_audio = sc.audio_status.missing_clips_count > 0
            || sc.audio_status.missing_tokens_count > 0;
        match &sc.audio_status.device_state {
            AudioDeviceState::Ready { .. } if !missing_audio => ("就绪", ui_palette::SIGNAL_OK),
            AudioDeviceState::Ready { .. } => ("缺音轨", ui_palette::SIGNAL_WARN),
            AudioDeviceState::Reconnecting => ("重连中", ui_palette::SIGNAL_WARN),
            AudioDeviceState::Unavailable { .. } => ("不可用", ui_palette::SIGNAL_CRIT),
        }
    };
    let metrics = [
        ("游戏连接", conn_val, conn_col),
        ("当前座位", role_val, role_col),
        ("航班阶段", phase_label(sc.vm.phase), ui_palette::TEXT_PRIMARY),
        ("音频引擎", audio_val, audio_col),
    ];
    let strip_w = ui.available_width();
    let (strip_r, _) = ui.allocate_exact_size(vec2(strip_w, 60.0), Sense::hover());
    let col_w = strip_w / 4.0;
    for (i, (label, val, col)) in metrics.iter().enumerate() {
        let cx = strip_r.left() + col_w * i as f32 + 10.0;
        if i > 0 {
            let x = strip_r.left() + col_w * i as f32;
            ui.painter().line_segment(
                [pos2(x, strip_r.top() + 8.0), pos2(x, strip_r.bottom() - 8.0)],
                Stroke::new(1.0_f32, ui_palette::HAIRLINE),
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
            ui_palette::TEXT_TERTIARY,
        );
    }

    ui.add_space(10.0);
    hairline(ui);
    ui.add_space(24.0);

    // Open hairline details list
    section_heading(ui, "连接与遥测详情", Some("文字支持鼠标选中复制"));
    match &sc.vm.attach_status {
        AttachStatus::Ready {
            pid,
            build_fingerprint,
            has_waypoints,
            way_probe_status,
        } => {
            hairline_kv(ui, "进程 PID", &pid.to_string(), ui_palette::TEXT_PRIMARY, true);
            hairline_kv(ui, "游戏构建指纹", build_fingerprint, ui_palette::ACCENT_TEXT, true);
            hairline_kv(
                ui,
                "反射 / 航点探针",
                &format!(
                    "全部核心字段通过 · 航点{} ({way_probe_status})",
                    if *has_waypoints { "已启用" } else { "回退算法" }
                ),
                if *has_waypoints { ui_palette::SIGNAL_OK } else { ui_palette::SIGNAL_WARN },
                true,
            );
        }
        AttachStatus::UnsupportedVersion {
            pid,
            build_fingerprint,
            reason,
        } => {
            hairline_kv(ui, "进程 PID", &pid.to_string(), ui_palette::TEXT_PRIMARY, true);
            hairline_kv(
                ui,
                "游戏构建指纹",
                build_fingerprint.as_deref().unwrap_or("未知"),
                ui_palette::SIGNAL_WARN,
                true,
            );
            hairline_kv(ui, "不匹配原因", reason, ui_palette::SIGNAL_CRIT, true);
        }
        AttachStatus::Disconnected { reason } => {
            hairline_kv(ui, "断开原因", reason, ui_palette::SIGNAL_WARN, true);
        }
        AttachStatus::Replay {
            file_name,
            format_version,
            ..
        } => {
            hairline_kv(
                ui,
                "回放文件",
                &format!("{file_name} ({format_version:?})"),
                ui_palette::SIGNAL_REPLAY,
                true,
            );
        }
        _ => {
            hairline_kv(
                ui,
                "游戏构建指纹",
                "尚未连接游戏进程",
                ui_palette::TEXT_TERTIARY,
                true,
            );
        }
    }

    let dev_desc = match &sc.audio_status.device_state {
        AudioDeviceState::Ready { device_name } => device_name.to_string(),
        AudioDeviceState::Reconnecting => "正在重新连接默认输出设备…".to_string(),
        AudioDeviceState::Unavailable { reason } => format!("不可用：{reason}"),
    };
    hairline_kv(ui, "音频输出设备", &dev_desc, ui_palette::TEXT_PRIMARY, true);

    if let Some(err) = &sc.audio_status.pack_error {
        hairline_kv(
            ui,
            "语音包状态",
            &format!("加载失败：{err}（请检查 assets/voicepacks 目录是否完整）"),
            ui_palette::SIGNAL_CRIT,
            true,
        );
    } else if sc.audio_status.pack_loading {
        hairline_kv(
            ui,
            "语音包状态",
            "正在加载语音包…",
            ui_palette::TEXT_SECONDARY,
            true,
        );
    }

    let sess_cn = match sc.vm.session {
        SessionMode::Solo => "单人".to_string(),
        SessionMode::Multi => format!("多人 {}人", sc.vm.crew_count),
    };
    hairline_kv(
        ui,
        "当前语音与会话",
        &format!(
            "{} · {} · {} · 缓存 {:.1} MB · 缺失句 {} 条 · 缺失词元 {} 个",
            pack_label(sc.audio_status.active_pack),
            tier_label(sc.vm.guidance_tier),
            sess_cn,
            sc.audio_status.cache_ram_bytes as f32 / (1024.0 * 1024.0),
            sc.audio_status.missing_clips_count,
            sc.audio_status.missing_tokens_count
        ),
        ui_palette::TEXT_SECONDARY,
        false,
    );

    ui.add_space(20.0);
    // Clean single action row
    ui.horizontal_wrapped(|ui| {
        if accent_button(ui, "导出诊断包 (.zip)", vec2(150.0, 36.0)) {
            // P8: export on a background thread (multi-MB log tails + sanitizing) and report
            // completion through both the Settings inline feedback and a toast, so the settings
            // UI never hitches on click and the inline line doesn't stay stuck on "exporting".
            const EXPORTING_FEEDBACK: &str = "正在后台导出诊断包…";
            let monitors = enumerate_monitors();
            let paths = sc.paths.clone();
            let gl_renderer = sc.gl_renderer.to_string();
            let vm = sc.vm.clone();
            let audio_status = sc.audio_status.clone();
            let store = sc.store.clone();
            let settings_state = Arc::clone(sc.settings_state);
            state.status_feedback = Some(EXPORTING_FEEDBACK.to_string());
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
                            format!("已导出诊断包：{}", zip_path.display())
                        }
                        Err(err) => {
                            tracing::error!(%err, "failed to export diagnostics zip from settings");
                            format!("导出诊断包失败：{err}")
                        }
                    };
                    {
                        let mut st = settings_state.lock().unwrap_or_else(|e| e.into_inner());
                        // Only replace our own placeholder: if the user triggered a newer
                        // action meanwhile, keep that message instead of clobbering it.
                        if st.status_feedback.as_deref() == Some(EXPORTING_FEEDBACK) {
                            st.status_feedback = Some(message.clone());
                        }
                    }
                    store.notify_ui(UiNotify::Toast { message });
                });
            if spawn_res.is_err() {
                state.status_feedback = Some("导出失败：无法启动后台线程".to_string());
            }
        }
        if ghost_button(ui, "打开日志文件夹", vec2(124.0, 36.0)) {
            open_folder(&sc.paths.log_dir);
        }
        if ghost_button(ui, "复制环境摘要", vec2(118.0, 36.0)) {
            let monitors = enumerate_monitors();
            let summary = build_env_summary(
                sc.paths,
                sc.gl_renderer,
                &monitors,
                sc.vm,
                sc.audio_status,
            );
            ui.ctx().copy_text(summary);
            state.status_feedback = Some("已复制环境摘要（含 EXE SHA-256 指纹）".to_string());
        }
        if ghost_button(ui, "重连音频", vec2(92.0, 36.0)) {
            sc.audio.send_command(AudioCommand::ForceReconnectDevice);
            state.status_feedback = Some("已请求重新连接音频输出设备".to_string());
        }
    });
    feedback_inline(ui, state.status_feedback.as_deref());
}

// ---------------------------------------------------------------------------
// Tab 2: Voice & Broadcast
// ---------------------------------------------------------------------------

fn render_tab_voice(ui: &mut Ui, sc: &mut SettingsContext<'_>) {
    page_title(
        ui,
        "语音与播报",
        "切换副驾人格风格、播报详略档位、提示音与 5 类播报开关，修改实时生效。",
    );

    let cfg = sc.store.snapshot();

    // Primary focal point: dual Voice Pack Spotlight Showdown
    ui.columns(2, |cols| {
        voice_spotlight_card(
            &mut cols[0],
            cfg.audio.voice_pack == VoicePackId::ProNav,
            "专业车机导航",
            "克制干练 · 高德导航与客机副驾质感",
            ui_palette::ACCENT,
            false,
            VoicePackId::ProNav,
            sc.store,
        );
        voice_spotlight_card(
            &mut cols[1],
            cfg.audio.voice_pack == VoicePackId::MemeCopilot,
            "搞怪副驾 · 潮流梗",
            "情绪拉满 · P0 险情依然简短清晰",
            ui_palette::SIGNAL_COPILOT,
            true,
            VoicePackId::MemeCopilot,
            sc.store,
        );
    });

    ui.add_space(26.0);

    // Segmented Tier Control
    section_heading(ui, "播报详略档位", Some("也可随时按 Ctrl+Alt+G 切换"));
    let tier_idx = match cfg.audio.tier {
        GuidanceTier::Minimal => 0,
        GuidanceTier::Standard => 1,
        GuidanceTier::Detailed => 2,
    };
    if let Some(new_idx) =
        segmented_control(ui, "voice_tier_seg", &["极简档", "标准档 · 推荐", "详细档"], tier_idx)
    {
        let next = match new_idx {
            0 => GuidanceTier::Minimal,
            1 => GuidanceTier::Standard,
            _ => GuidanceTier::Detailed,
        };
        sc.store.mutate_config(false, false, |c| c.audio.tier = next);
    }
    ui.add_space(6.0);
    let tier_desc = match cfg.audio.tier {
        GuidanceTier::Minimal => "仅播报高危应急、必做起降检查单与严重偏航。",
        GuidanceTier::Standard => "在极简基础上增加里程节点、天气、低油量 / AP / 拉平指引。",
        GuidanceTier::Detailed => "全量提示：包含具体未系带座号、积水 / 呕吐及微幅偏航提醒。",
    };
    ui.label(
        RichText::new(tier_desc)
            .size(12.0)
            .color(ui_palette::TEXT_SECONDARY),
    );

    ui.add_space(26.0);

    // Audio Output Hairline Group
    section_heading(ui, "音频输出", None);
    let mut vol_pct = (cfg.audio.volume * 100.0).round();
    let vol_txt = format!("{vol_pct:.0}%");
    ui.horizontal(|ui| {
        ui.allocate_ui(vec2(104.0, 26.0), |ui| {
            ui.label(
                RichText::new("播报总音量")
                    .size(13.0)
                    .color(ui_palette::TEXT_PRIMARY),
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
        "静音语音播报",
        "保留悬浮条文字字幕，仅静音语音与提示音",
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
        "分级航空提示音",
        "常规单叮（A1） / 注意双音（B2） / 紧急双响（C1）",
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
        "离座待机时播报坠毁 / 迫降",
        "不在驾驶座时仍提醒重大坠毁事件",
        None,
        &mut crash_sb,
        false,
    ) {
        sc.store
            .mutate_config(false, false, |c| c.audio.announce_crash_in_standby = crash_sb);
    }

    ui.add_space(26.0);

    // 5 Category Hairline Switches (clean, zero rainbow borders)
    section_heading(ui, "分类播报", Some("5 类独立开关"));
    let mut cl = cfg.categories.checklists;
    let mut nav = cfg.categories.navigation;
    let mut eco = cfg.categories.economy_control;
    let mut haz = cfg.categories.hazards;
    let mut flavor = cfg.categories.landing_flavor;

    let c1 = toggle_row(ui, "cat_cl", "起降检查单", "舱门、安全带、起落架与襟翼", None, &mut cl, true);
    let c2 = toggle_row(ui, "cat_nav", "航线与偏航导航", "里程节点、偏航修正与天气变化", None, &mut nav, true);
    let c3 = toggle_row(ui, "cat_eco", "操控与节能建议", "高油门、低油量、AP 断开与拉平", None, &mut eco, true);
    let c4 = toggle_row(
        ui,
        "cat_haz",
        "高危险情预警",
        "失火、失压、失速、GPWS 与鸟群威胁",
        Some(ui_palette::SIGNAL_CRIT),
        &mut haz,
        true,
    );
    let c5 = toggle_row(
        ui,
        "cat_flavor",
        "着陆评价与情绪",
        "入座欢迎、轻 / 硬着陆反馈语",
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
            ui.painter().circle_filled(r.center(), 3.5, ui_palette::SIGNAL_WARN);
            ui.label(
                RichText::new("关闭「高危险情预警」后，将失去失火 / 失压 / 失速 / GPWS 语音告警。")
                    .size(12.0)
                    .color(ui_palette::SIGNAL_WARN),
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
    store: &AppConfigStore,
) {
    let fill = if selected {
        ui_palette::SURFACE_TOP
    } else {
        ui_palette::SURFACE
    };
    let border = if selected {
        color_with_alpha(accent, 0.70)
    } else {
        ui_palette::HAIRLINE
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
                        .color(ui_palette::TEXT_PRIMARY),
                );
                if selected {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        signal_pill(ui, "当前", accent);
                    });
                }
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new(tagline)
                    .size(12.0)
                    .color(ui_palette::TEXT_SECONDARY),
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
                    if ghost_button(ui, "已启用", vec2(88.0, 32.0)) {
                        store.mutate_config(false, false, |c| c.audio.voice_pack = pack);
                    }
                } else if accent_button(ui, "启用", vec2(88.0, 32.0)) {
                    store.mutate_config(false, false, |c| c.audio.voice_pack = pack);
                }
                if ghost_button(ui, "试听一句", vec2(92.0, 32.0)) {
                    store.audition_next_clip(pack);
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
    let locked = sc.store.is_hud_locked();

    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(
                RichText::new("车机悬浮条")
                    .family(bold_family())
                    .size(24.0)
                    .color(ui_palette::TEXT_PRIMARY),
            );
            ui.add_space(3.0);
            ui.label(
                RichText::new("实时预览与外观设置；单屏叠层请将游戏设为无边框窗口化。")
                    .size(12.5)
                    .color(ui_palette::TEXT_SECONDARY),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let lbl = if locked { "解锁位置拖动" } else { "锁定点击穿透" };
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
        ui_palette::ACCENT,
        0.38,
    );
    p.rect_stroke(
        stage_rect,
        CornerRadius::same(14),
        Stroke::new(1.0_f32, ui_palette::HAIRLINE),
        egui::StrokeKind::Inside,
    );
    p.text(
        pos2(stage_rect.center().x, stage_rect.top() + 18.0),
        Align2::CENTER_CENTER,
        "模拟游戏顶部夜空（实际运行背景完全透明）",
        FontId::proportional(11.5),
        ui_palette::TEXT_TERTIARY,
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
                None,
                ui.ctx().input(|i| i.time),
                false,
            )
        })
        .inner;
    // Keep the preview's scan sheen, wave chevrons, and speaking waveform animated inside Settings.
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
    match act {
        HudAction::ResetPosition => {
            sc.store.reset_hud_pos();
            state.status_feedback = Some("已重置悬浮条到主屏顶部居中".to_string());
        }
        HudAction::LockNow => {
            sc.store.set_hud_locked(true);
            state.status_feedback = Some("已锁定点击穿透".to_string());
        }
        _ => {}
    }

    if cfg.hud.scale > max_fit_scale + 0.01 {
        ui.add_space(5.0);
        ui.label(
            RichText::new("注：当前窗口较窄，预览已按窗口宽度收敛；实际悬浮条仍按设定比例渲染。")
                .size(11.5)
                .color(ui_palette::TEXT_TERTIARY),
        );
    }

    ui.add_space(24.0);

    // Side-by-side sleek sliders
    ui.columns(2, |cols| {
        let mut op_pct = (cfg.hud.opacity * 100.0).round();
        let op_txt = format!("{op_pct:.0}%");
        cols[0].label(
            RichText::new("背景不透明度")
                .size(13.0)
                .color(ui_palette::TEXT_PRIMARY),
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
            RichText::new("悬浮条缩放")
                .size(13.0)
                .color(ui_palette::TEXT_PRIMARY),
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
    if toggle_row(ui, "hud_vis", "显示车机迷你悬浮条", "关闭后仍保留语音播报", None, &mut vis, true) {
        sc.store.mutate_config(false, false, |c| c.hud.visible = vis);
    }
    let mut auto_only = cfg.hud.auto_show_cockpit_only;
    if toggle_row(
        ui,
        "hud_auto",
        "仅驾驶时自动浮出",
        "离座自动收起，高危 P0 告警仍会自动亮起",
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
            let anchor_cn = match cfg.hud.anchor {
                HudAnchor::TopCenter => "顶部居中",
                HudAnchor::Custom => "自定义",
            };
            ui.label(
                RichText::new(format!(
                    "当前位置：{anchor_cn} · (X={}, Y={})",
                    cfg.hud.pos_x, cfg.hud.pos_y
                ))
                .size(12.5)
                .color(ui_palette::TEXT_PRIMARY),
            );
            ui.label(
                RichText::new(format!(
                    "主显示器 #{} · {} × {} @ {}% DPI（双屏可解锁拖动至副屏）",
                    active_mon.0,
                    active_mon.1.bounds.width(),
                    active_mon.1.bounds.height(),
                    dpi_pct
                ))
                .size(11.5)
                .color(ui_palette::TEXT_TERTIARY),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ghost_button(ui, "重置到顶部居中", vec2(132.0, 34.0)) {
                sc.store.reset_hud_pos();
                state.status_feedback = Some("已重置悬浮条位置到主屏顶部居中".to_string());
            }
        });
    });

    feedback_inline(ui, state.status_feedback.as_deref());
}

// ---------------------------------------------------------------------------
// Tab 4: Hotkeys & General
// ---------------------------------------------------------------------------

fn render_tab_hotkeys(ui: &mut Ui, state: &mut SettingsState, sc: &mut SettingsContext<'_>) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(
                RichText::new("快捷键与常规")
                    .family(bold_family())
                    .size(24.0)
                    .color(ui_palette::TEXT_PRIMARY),
            );
            ui.add_space(3.0);
            ui.label(
                RichText::new("点击「修改」后直接按下新组合键，按 Esc 取消录制。")
                    .size(12.5)
                    .color(ui_palette::TEXT_SECONDARY),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ghost_button(ui, "恢复默认快捷键", vec2(126.0, 34.0)) {
                state.capture = HotkeyCaptureState::Idle;
                sc.store.mutate_config(false, true, |c| {
                    c.hotkeys = tj_core::HotkeyConfig::default();
                });
                let defaults = tj_core::HotkeyConfig::default();
                state.status_feedback = Some(format!(
                    "已恢复默认快捷键：静音 {} / 悬浮条 {} / 解锁 {} / 风格 {} / 档位 {}",
                    defaults.toggle_mute,
                    defaults.toggle_hud,
                    defaults.toggle_drag_lock,
                    defaults.cycle_voice_pack,
                    defaults.cycle_guidance_tier
                ));
            }
        });
    });
    ui.add_space(20.0);

    let cfg = sc.store.snapshot();
    let now_secs = ui.ctx().input(|i| i.time);
    let is_replay = matches!(sc.vm.attach_status, AttachStatus::Replay { .. });
    if matches!(state.capture, HotkeyCaptureState::Listening { .. }) {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
    }

    section_heading(ui, "全局快捷键", Some("冲突状态实时如实呈现"));

    for (idx, action) in HotkeyAction::ALL.iter().copied().enumerate() {
        let is_listening = matches!(
            state.capture,
            HotkeyCaptureState::Listening { action: a } if a == action
        );
        let (dot_color, status_text, is_long_conflict) = match sc.hotkey_statuses.get(&action) {
            Some(HotkeyRegStatus::Registered) => (ui_palette::SIGNAL_OK, "已生效", false),
            Some(HotkeyRegStatus::Conflict(msg)) => {
                (ui_palette::SIGNAL_CRIT, msg.as_str(), msg.chars().count() > 6)
            }
            Some(HotkeyRegStatus::Unbound) => (ui_palette::TEXT_TERTIARY, "未绑定", false),
            Some(HotkeyRegStatus::DisabledReplay) => (ui_palette::TEXT_TERTIARY, "回放禁用", false),
            None => {
                if action.get(&cfg.hotkeys).trim().is_empty() {
                    (ui_palette::TEXT_TERTIARY, "未绑定", false)
                } else {
                    (ui_palette::SIGNAL_WARN, "注册中…", false)
                }
            }
        };

        Frame::new()
            .fill(if is_listening {
                ui_palette::ACCENT_DIM
            } else {
                Color32::TRANSPARENT
            })
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    // Allocate right-side actions FIRST so long bindings/status never push buttons off.
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if text_action(ui, "清除", ui_palette::TEXT_TERTIARY) {
                            state.capture = HotkeyCaptureState::Idle;
                            sc.store.mutate_config(false, true, |c| {
                                action.set(&mut c.hotkeys, String::new());
                            });
                        }
                        if text_action(
                            ui,
                            if is_listening { "取消" } else { "修改" },
                            ui_palette::ACCENT_TEXT,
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
                            ui.label(RichText::new("冲突").size(11.5).color(dot_color));
                            let (dr, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                            ui.painter().circle_filled(dr.center(), 3.0, dot_color);
                        }

                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.allocate_ui(vec2(126.0, 26.0), |ui| {
                                ui.label(
                                    RichText::new(action.label())
                                        .size(13.0)
                                        .color(ui_palette::TEXT_PRIMARY),
                                );
                            });
                            keycap_combo(ui, action.get(&cfg.hotkeys), is_listening, now_secs);
                        });
                    });
                });
                if is_long_conflict {
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        ui.add_space(134.0);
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
            .fill(color_with_alpha(ui_palette::SIGNAL_WARN, 0.10))
            .stroke(Stroke::new(1.0_f32, color_with_alpha(ui_palette::SIGNAL_WARN, 0.45)))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(12.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(warning)
                        .size(12.5)
                        .color(ui_palette::SIGNAL_WARN),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if accent_button(ui, "确认替换", vec2(92.0, 30.0)) {
                        sc.store.mutate_config(false, true, |c| {
                            if let Some(other) = conflict_with {
                                other.set(&mut c.hotkeys, String::new());
                            }
                            action.set(&mut c.hotkeys, binding.clone());
                        });
                        state.capture = HotkeyCaptureState::Idle;
                    }
                    if ghost_button(ui, "取消", vec2(74.0, 30.0)) {
                        state.capture = HotkeyCaptureState::Idle;
                        sc.shell.send_command(ShellCommand::ResumeAllHotkeys);
                    }
                });
            });
    }

    feedback_inline(ui, state.status_feedback.as_deref());

    ui.add_space(28.0);
    section_heading(ui, "启动与引导", None);

    let mut launch_startup = cfg.general.launch_on_startup;
    if toggle_row(
        ui,
        "gen_startup",
        "开机自动启动",
        if is_replay {
            "回放模式已禁用写入系统开机自启项"
        } else {
            "静默驻留系统托盘，不弹窗打扰"
        },
        None,
        &mut launch_startup,
        true,
    ) {
        if is_replay {
            state.status_feedback = Some("回放模式不会修改系统开机自启注册表".to_string());
        } else if let Err(err) = startup::set_enabled(launch_startup) {
            state.status_feedback = Some(format!("写入开机自启失败：{err}"));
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
        "启动时自动打开设置窗口",
        "关闭后每次启动直接静默驻留托盘",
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
                RichText::new("首次运行引导")
                    .size(13.0)
                    .color(ui_palette::TEXT_PRIMARY),
            );
            ui.label(
                RichText::new("随时重新浏览功能介绍、无边框显示示意与风格选择")
                    .size(11.5)
                    .color(ui_palette::TEXT_TERTIARY),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ghost_button(ui, "重新查看引导", vec2(120.0, 34.0)) {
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
    let sha256 = app_exe_sha256();
    let short_sha = if sha256.len() >= 12 {
        &sha256[..12]
    } else {
        &sha256
    };

    // Single focal Brand Nameplate
    spotlight_card(ui, ui_palette::ACCENT, 22.0, |ui| {
        ui.horizontal(|ui| {
            let (logo_r, _) = ui.allocate_exact_size(vec2(58.0, 58.0), Sense::hover());
            draw_app_logo(ui.painter(), logo_r.center(), 58.0);
            ui.add_space(12.0);
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(APP_NAME)
                            .family(bold_family())
                            .size(28.0)
                            .color(ui_palette::TEXT_PRIMARY),
                    );
                    ui.add_space(6.0);
                    signal_pill(
                        ui,
                        &format!("v{}", env!("CARGO_PKG_VERSION")),
                        ui_palette::ACCENT,
                    );
                    signal_pill(ui, "MIT", ui_palette::SIGNAL_OK);
                });
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "《ALL PASSENGERS BUCKLE UP》Demo 飞行出行导航与语音副驾。",
                        )
                        .size(13.0)
                        .color(ui_palette::TEXT_SECONDARY),
                    )
                    .wrap(),
                );
            });
        });
    });

    ui.add_space(24.0);
    section_heading(ui, "身份与开源信息", Some("点击右侧一键复制"));

    copy_hairline_row(ui, "作者 / 维护者", APP_AUTHOR, ui_palette::TEXT_PRIMARY, state, true);
    copy_hairline_row(ui, "GitHub 主页", APP_AUTHOR_URL, ui_palette::ACCENT_TEXT, state, true);
    copy_hairline_row(ui, "项目源码仓库", APP_REPO_URL, ui_palette::ACCENT_TEXT, state, true);
    copy_hairline_row(ui, "应用标识 (App ID)", APP_ID, ui_palette::TEXT_PRIMARY, state, true);
    copy_hairline_row(
        ui,
        "可执行文件",
        &format!(
            "{APP_EXE_NAME} · {} {} · {APP_LICENSE}",
            std::env::consts::OS,
            std::env::consts::ARCH
        ),
        ui_palette::TEXT_SECONDARY,
        state,
        true,
    );

    let game_fp = match &sc.vm.attach_status {
        AttachStatus::Ready { build_fingerprint, .. } => Some(build_fingerprint.as_str()),
        AttachStatus::UnsupportedVersion { build_fingerprint, .. } => build_fingerprint.as_deref(),
        _ => None,
    };
    if let Some(fp) = game_fp {
        copy_hairline_row(ui, "游戏构建指纹", fp, ui_palette::SIGNAL_OK, state, false);
    } else {
        hairline_kv(
            ui,
            "游戏构建指纹",
            "暂未连接游戏（进入游戏后自动显示）",
            ui_palette::TEXT_TERTIARY,
            false,
        );
    }

    ui.add_space(22.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("当前 EXE SHA-256 指纹")
                .family(bold_family())
                .size(13.5)
                .color(ui_palette::TEXT_PRIMARY),
        );
        ui.add_space(4.0);
        signal_pill(ui, &format!("短指纹 {short_sha}"), ui_palette::ACCENT);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ghost_button(ui, "复制 SHA-256", vec2(114.0, 30.0)) {
                ui.ctx().copy_text(sha256.to_string());
                state.status_feedback = Some("已复制完整 EXE SHA-256 指纹".to_string());
            }
        });
    });
    ui.add_space(8.0);
    Frame::new()
        .fill(ui_palette::SURFACE_INSET)
        .stroke(Stroke::new(1.0_f32, ui_palette::HAIRLINE))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(
                egui::Label::new(
                    RichText::new(&sha256)
                        .monospace()
                        .size(11.5)
                        .color(ui_palette::ACCENT_TEXT),
                )
                .selectable(true)
                .wrap(),
            );
        });

    feedback_inline(ui, state.status_feedback.as_deref());

    ui.add_space(22.0);
    hairline(ui);
    ui.add_space(14.0);
    ui.add(
        egui::Label::new(
            RichText::new(format!("适配目标：{APP_TARGET_GAME}"))
                .size(11.5)
                .color(ui_palette::TEXT_SECONDARY),
        )
        .wrap(),
    );
    ui.add_space(8.0);
    ui.label(
        RichText::new("Rust 2021 · egui 0.33 · eframe · rodio · tray-icon · global-hotkey · windows-rs · sha2 · zip")
            .size(11.5)
            .color(ui_palette::TEXT_TERTIARY),
    );
}

fn copy_hairline_row(
    ui: &mut Ui,
    label: &str,
    value: &str,
    color: Color32,
    state: &mut SettingsState,
    divider: bool,
) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        // Reserve right-side copy action FIRST so long wrapping text never displaces it.
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if text_action(ui, "复制", ui_palette::ACCENT_TEXT) {
                ui.ctx().copy_text(value.to_string());
                state.status_feedback = Some(format!("已复制「{label}」"));
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.allocate_ui(vec2(138.0, 20.0), |ui| {
                    ui.label(
                        RichText::new(label)
                            .size(12.5)
                            .color(ui_palette::TEXT_TERTIARY),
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
        standby_p0_wakeup: false,
        diagnostics: EngineDiagnostics::default(),
    }
}

fn phase_label(p: FlightPhase) -> &'static str {
    match p {
        FlightPhase::Lobby => "大厅",
        FlightPhase::Boarding => "登机",
        FlightPhase::Takeoff => "起飞",
        FlightPhase::Cruise => "巡航",
        FlightPhase::Approach => "进近",
        FlightPhase::Landed => "着陆",
        FlightPhase::Results => "结算",
        FlightPhase::GameOver => "结束",
    }
}

fn pack_label(p: VoicePackId) -> &'static str {
    match p {
        VoicePackId::ProNav => "专业车机导航",
        VoicePackId::MemeCopilot => "搞怪副驾",
    }
}

fn tier_label(t: GuidanceTier) -> &'static str {
    match t {
        GuidanceTier::Minimal => "极简档",
        GuidanceTier::Standard => "标准档",
        GuidanceTier::Detailed => "详细档",
    }
}
