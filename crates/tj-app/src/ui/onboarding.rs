use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, RichText, Sense,
    Stroke, Ui,
};
use tj_core::{GuidanceTier, UiLanguage, UiTheme, VoicePackId};

use crate::config_store::AppConfigStore;
use crate::diagnostics::{APP_AUTHOR, APP_LICENSE, APP_NAME};
use crate::startup;
use crate::ui::controls::{
    accent_button, draw_single_keycap, draw_top_specular_line, draw_waveform_motif, ghost_button,
    hairline, segmented_control, selected_badge, toggle_switch,
};
use crate::ui::fonts::bold_family;
use crate::ui::i18n::tr;
use crate::ui::icons::{draw_app_logo, draw_mini_display_diagram, draw_nav_icon, NavIconKind};
use crate::ui::theme::{apply_settings_visuals, color_with_alpha, palette};

#[derive(Debug, Default)]
pub struct OnboardingState {
    pub step: u8, // 0, 1, 2
    pub launch_on_startup: bool,
    pub error_msg: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnboardingOutcome {
    StayOpen,
    Completed,
    QuitApp,
}

pub fn render_onboarding(
    ctx: &egui::Context,
    state: &mut OnboardingState,
    store: &AppConfigStore,
    is_replay: bool,
) -> OnboardingOutcome {
    let cfg = store.snapshot();
    let lang = cfg.general.language;
    let theme = cfg.general.theme;
    apply_settings_visuals(ctx, theme);
    let mut outcome = OnboardingOutcome::StayOpen;

    // Fill full background first so panel gaps never expose transparent clear color.
    ctx.layer_painter(egui::LayerId::background()).rect_filled(
        ctx.content_rect(),
        0.0,
        palette().bg_window,
    );

    // Top bar reserved strictly outside CentralPanel so content can never collide with controls.
    egui::TopBottomPanel::top("onb_top")
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(palette().bg_window)
                .inner_margin(egui::Margin {
                    left: 30,
                    right: 30,
                    top: 16,
                    bottom: 8,
                }),
        )
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.allocate_ui(vec2((ui.available_width() - 224.0).max(120.0), 38.0), |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(5.0);
                        draw_step_rail(ui, state.step, lang);
                    });
                });
                ui.allocate_ui(vec2(104.0, 38.0), |ui| {
                    let theme_idx = if theme.is_light() { 1 } else { 0 };
                    let labels = if lang.is_en() {
                        ["Dark", "Light"]
                    } else {
                        ["深色", "浅色"]
                    };
                    if let Some(new_idx) = segmented_control(ui, "onb_theme_seg", &labels, theme_idx) {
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
                ui.add_space(4.0);
                ui.allocate_ui(vec2(102.0, 38.0), |ui| {
                    let lang_idx = if lang.is_en() { 1 } else { 0 };
                    if let Some(new_idx) = segmented_control(ui, "onb_lang_seg", &["中文", "EN"], lang_idx) {
                        let next = if new_idx == 1 {
                            UiLanguage::EnUs
                        } else {
                            UiLanguage::ZhCn
                        };
                        if next != lang {
                            state.error_msg = None;
                            store.mutate_config(false, false, |c| {
                                c.general.language = next;
                            });
                        }
                    }
                });
            });
        });

    // Bottom navigation footer reserved strictly outside CentralPanel (guarantees zero overlap).
    egui::TopBottomPanel::bottom("onb_footer")
        .show_separator_line(false)
        .exact_height(64.0)
        .frame(
            Frame::new()
                .fill(palette().bg_window)
                .inner_margin(egui::Margin {
                    left: 30,
                    right: 30,
                    top: 0,
                    bottom: 14,
                }),
        )
        .show(ctx, |ui| {
            hairline(ui);
            ui.add_space(11.0);
            ui.horizontal(|ui| match state.step {
                0 => {
                    if ghost_button(ui, tr(lang, "退出", "Quit"), vec2(78.0, 36.0)) {
                        outcome = OnboardingOutcome::QuitApp;
                    }
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new(format!("by {APP_AUTHOR} · {APP_LICENSE}"))
                            .size(11.5)
                            .color(palette().text_tertiary),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if accent_button(
                            ui,
                            tr(lang, "我已了解，下一步 →", "Got it, Next →"),
                            vec2(158.0, 36.0),
                        ) {
                            state.step = 1;
                        }
                    });
                }
                1 => {
                    if ghost_button(ui, tr(lang, "← 上一步", "← Back"), vec2(96.0, 36.0)) {
                        state.step = 0;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if accent_button(ui, tr(lang, "下一步 →", "Next →"), vec2(126.0, 36.0)) {
                            state.step = 2;
                        }
                    });
                }
                _ => {
                    if ghost_button(ui, tr(lang, "← 上一步", "← Back"), vec2(96.0, 36.0)) {
                        state.step = 1;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if accent_button(ui, tr(lang, "开始飞行", "Start Flying"), vec2(126.0, 36.0)) {
                            if is_replay {
                                // Replay mode is strictly side-effect free: never touch HKCU Run.
                                state.error_msg = None;
                                store.mutate_config(false, false, |c| {
                                    c.onboarding_completed = true;
                                });
                                outcome = OnboardingOutcome::Completed;
                            } else {
                                match startup::set_enabled(state.launch_on_startup) {
                                    Ok(()) => {
                                        state.error_msg = None;
                                        store.mutate_config(false, false, |c| {
                                            c.onboarding_completed = true;
                                            c.general.launch_on_startup = state.launch_on_startup;
                                        });
                                        outcome = OnboardingOutcome::Completed;
                                    }
                                    Err(err) => {
                                        tracing::error!(
                                            %err,
                                            enabled = state.launch_on_startup,
                                            "failed to update launch-on-startup during onboarding"
                                        );
                                        state.error_msg = Some(if lang.is_en() {
                                            format!("Failed to update startup setting: {err}")
                                        } else {
                                            format!("更新开机自启失败：{err}")
                                        });
                                    }
                                }
                            }
                        }
                    });
                }
            });
        });

    egui::CentralPanel::default()
        .frame(
            Frame::new()
                .fill(palette().bg_window)
                .inner_margin(egui::Margin {
                    left: 30,
                    right: 30,
                    top: 12,
                    bottom: 10,
                }),
        )
        .show(ctx, |ui| match state.step {
            0 => render_step_safety(ui, lang),
            1 => render_step_display(ui, lang, &cfg.hotkeys),
            _ => render_step_voice(ui, state, lang, &cfg.audio.voice_pack, &cfg.audio.tier, &cfg.hotkeys, store),
        });

    outcome
}

fn draw_step_rail(ui: &mut Ui, current: u8, lang: UiLanguage) {
    let steps = if lang.is_en() {
        ["Overview", "Display", "Voice"]
    } else {
        ["功能介绍", "显示准备", "风格与起飞"]
    };
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 28.0), Sense::hover());
    let p = ui.painter();
    let cy = rect.center().y;
    let xs = [rect.left() + 64.0, rect.center().x, rect.right() - 70.0];

    for i in 0..2 {
        let done = i < current as usize;
        p.line_segment(
            [pos2(xs[i] + 44.0, cy), pos2(xs[i + 1] - 44.0, cy)],
            Stroke::new(
                1.5_f32,
                if done {
                    palette().signal_ok
                } else {
                    palette().hairline_strong
                },
            ),
        );
    }

    for (i, label) in steps.iter().enumerate() {
        let active = i == current as usize;
        let done = i < current as usize;
        let dot_c = if active {
            palette().accent
        } else if done {
            palette().signal_ok
        } else {
            palette().hairline_strong
        };
        let cx = xs[i] - 32.0;
        if active {
            p.circle_filled(pos2(cx, cy), 8.0, color_with_alpha(palette().accent, 0.22));
        }
        p.circle_filled(pos2(cx, cy), 4.0, dot_c);
        p.text(
            pos2(cx + 12.0, cy),
            Align2::LEFT_CENTER,
            *label,
            FontId::new(
                12.0,
                if active {
                    bold_family()
                } else {
                    egui::FontFamily::Proportional
                },
            ),
            if active {
                palette().text_primary
            } else if done {
                palette().signal_ok
            } else {
                palette().text_tertiary
            },
        );
    }
}

fn render_step_safety(ui: &mut Ui, lang: UiLanguage) {
    ui.add_space(16.0);
    ui.vertical_centered(|ui| {
        let (logo_r, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
        ui.painter().circle_filled(
            logo_r.center(),
            44.0,
            color_with_alpha(palette().accent, 0.08),
        );
        draw_app_logo(ui.painter(), logo_r.center(), 64.0);
        ui.add_space(14.0);
        ui.label(
            RichText::new(tr(lang, "你的飞行出行导航副驾", "Your Flight Navigation Copilot"))
                .family(bold_family())
                .size(26.0)
                .color(palette().text_primary),
        );
        ui.add_space(6.0);
        let subtitle = if lang.is_en() {
            format!("{APP_NAME} · Built for ALL PASSENGERS BUCKLE UP Demo")
        } else {
            format!("{APP_NAME} · 专为《ALL PASSENGERS BUCKLE UP》Demo 打造")
        };
        ui.label(
            RichText::new(subtitle)
                .size(13.0)
                .color(palette().text_secondary),
        );
    });

    ui.add_space(34.0);
    hairline(ui);
    ui.add_space(26.0);

    ui.columns(3, |cols| {
        feature_pillar(
            &mut cols[0],
            NavIconKind::Overview,
            tr(lang, "智能导航", "Live Navigation"),
            tr(
                lang,
                "追踪航线里程、预计到达时间，\n实时提示航向偏离与前方威胁。",
                "Tracks distance, ETA, off-course guidance, ridges, and threats.",
            ),
            palette().accent,
        );
        feature_pillar(
            &mut cols[1],
            NavIconKind::Hud,
            tr(lang, "检查单与险情", "Checklists & Alerts"),
            tr(
                lang,
                "覆盖起降检查单与客舱异常，\n关键险情绝不遗漏。",
                "Covers DOOR, BELT, GEAR, FLAP, AP, fires, breaches, and stalls.",
            ),
            palette().signal_ok,
        );
        feature_pillar(
            &mut cols[2],
            NavIconKind::Voice,
            tr(lang, "双风格语音", "Voice Callouts"),
            tr(
                lang,
                "专业导航与搞怪副驾自由切换，\n配合分级航空提示音。",
                "Chinese Pro/Meme packs or single authoritative English Pro pack.",
            ),
            palette().signal_copilot,
        );
    });
}

fn feature_pillar(ui: &mut Ui, icon: NavIconKind, title: &str, body: &str, accent: Color32) {
    ui.vertical_centered(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
        draw_nav_icon(ui.painter(), r.center(), 24.0, icon, accent);
        ui.add_space(10.0);
        ui.label(
            RichText::new(title)
                .family(bold_family())
                .size(14.5)
                .color(palette().text_primary),
        );
        ui.add_space(6.0);
        ui.add(
            egui::Label::new(
                RichText::new(body)
                    .size(12.0)
                    .color(palette().text_secondary),
            )
            .wrap(),
        );
    });
}

fn render_step_display(ui: &mut Ui, lang: UiLanguage, hotkeys: &tj_core::HotkeyConfig) {
    ui.vertical_centered(|ui| {
        ui.label(
            RichText::new(tr(lang, "设置无边框窗口化", "Use Borderless Windowed"))
                .family(bold_family())
                .size(22.0)
                .color(palette().text_primary),
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new(tr(
                lang,
                "游戏设置 → 显示 → 窗口模式 → 无边框窗口化",
                "Game Settings → Display → Window Mode → Borderless",
            ))
            .size(13.0)
            .color(palette().accent_text),
        );
    });
    ui.add_space(18.0);

    let diag_w = ui.available_width();
    let (diag_rect, _) = ui.allocate_exact_size(vec2(diag_w, 224.0), Sense::hover());
    draw_mini_display_diagram(ui.painter(), diag_rect, lang);

    ui.add_space(16.0);
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 5.0;
        let drag_tip = if lang.is_en() {
            format!(
                "•  Multi-monitor: press {} anytime to unlock and drag the HUD.",
                hotkeys.toggle_drag_lock
            )
        } else {
            format!(
                "•  双屏玩家可随时按 {} 解锁拖动至副屏。",
                hotkeys.toggle_drag_lock
            )
        };
        for line in [
            tr(
                lang,
                "•  语音播报不受任何显示模式限制。",
                "•  Voice callouts work in every display mode.",
            ),
            tr(
                lang,
                "•  独占全屏会遮盖悬浮条，切回「无边框窗口化」即可显示。",
                "•  Exclusive fullscreen hides overlays — switch to Borderless Windowed.",
            ),
            drag_tip.as_str(),
        ] {
            ui.label(
                RichText::new(line)
                    .size(12.0)
                    .color(palette().text_secondary),
            );
        }
    });
}

fn render_step_voice(
    ui: &mut Ui,
    state: &mut OnboardingState,
    lang: UiLanguage,
    active_pack: &VoicePackId,
    active_tier: &GuidanceTier,
    hotkeys: &tj_core::HotkeyConfig,
    store: &AppConfigStore,
) {
    ui.label(
        RichText::new(tr(lang, "选择副驾风格并起飞", "Voice & Ready for Takeoff"))
            .family(bold_family())
            .size(22.0)
            .color(palette().text_primary),
    );
    ui.add_space(4.0);
    ui.label(
        RichText::new(tr(
            lang,
            "之后可随时在系统托盘或通过快捷键切换。",
            "You can adjust these anytime from the system tray or hotkeys.",
        ))
        .size(12.5)
        .color(palette().text_secondary),
    );
    ui.add_space(12.0);

    if lang.is_en() {
        onb_pack_card(
            ui,
            true,
            "Pro Nav · English",
            "Authoritative female English aviation voice",
            palette().accent,
            false,
            VoicePackId::ProNavEn,
            lang,
            store,
        );
    } else {
        ui.columns(2, |cols| {
            onb_pack_card(
                &mut cols[0],
                *active_pack == VoicePackId::ProNav,
                "专业车机导航",
                "克制干练 · 航空副驾质感",
                palette().accent,
                false,
                VoicePackId::ProNav,
                lang,
                store,
            );
            onb_pack_card(
                &mut cols[1],
                *active_pack == VoicePackId::MemeCopilot,
                "搞怪副驾 · 潮流梗",
                "情绪拉满 · P0 依然清晰严肃",
                palette().signal_copilot,
                true,
                VoicePackId::MemeCopilot,
                lang,
                store,
            );
        });
    }

    ui.add_space(14.0);
    let tier_idx = match active_tier {
        GuidanceTier::Minimal => 0,
        GuidanceTier::Standard => 1,
        GuidanceTier::Detailed => 2,
    };
    let tier_labels = if lang.is_en() {
        ["Minimal", "Standard · Rec", "Detailed"]
    } else {
        ["极简", "标准 · 推荐", "详细"]
    };
    if let Some(new_idx) = segmented_control(ui, "onb_tier_seg", &tier_labels, tier_idx) {
        let next = match new_idx {
            0 => GuidanceTier::Minimal,
            1 => GuidanceTier::Standard,
            _ => GuidanceTier::Detailed,
        };
        store.mutate_config(false, false, |c| c.audio.tier = next);
    }

    ui.add_space(14.0);
    ui.horizontal_wrapped(|ui| {
        let items = [
            (tr(lang, "静音", "Mute"), hotkeys.toggle_mute.as_str()),
            (tr(lang, "公麦", "Mic"), hotkeys.toggle_mic_broadcast.as_str()),
            (tr(lang, "显隐", "HUD"), hotkeys.toggle_hud.as_str()),
            (tr(lang, "拖动", "Drag"), hotkeys.toggle_drag_lock.as_str()),
            (tr(lang, "风格", "Voice"), hotkeys.cycle_voice_pack.as_str()),
            (tr(lang, "档位", "Tier"), hotkeys.cycle_guidance_tier.as_str()),
        ];
        for (desc, combo) in items {
            if combo.trim().is_empty() {
                continue;
            }
            ui.label(RichText::new(desc).size(11.0).color(palette().text_tertiary));
            draw_single_keycap(ui, combo);
            ui.add_space(4.0);
        }
    });

    ui.add_space(12.0);
    hairline(ui);
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        toggle_switch(ui, &mut state.launch_on_startup, "onb_startup_sw");
        ui.label(
            RichText::new(tr(
                lang,
                "开机自动启动（静默驻留系统托盘）",
                "Launch on Windows startup (silently in tray)",
            ))
            .size(13.0)
            .color(palette().text_primary),
        );
    });

    if let Some(err) = &state.error_msg {
        ui.add_space(6.0);
        ui.label(RichText::new(err).size(12.0).color(palette().signal_crit));
    }
}

#[allow(clippy::too_many_arguments)]
fn onb_pack_card(
    ui: &mut Ui,
    selected: bool,
    title: &str,
    desc: &str,
    accent: Color32,
    energetic: bool,
    pack: VoicePackId,
    lang: UiLanguage,
    store: &AppConfigStore,
) {
    let resp = Frame::new()
        .fill(if selected {
            palette().surface_top
        } else {
            palette().surface
        })
        .stroke(Stroke::new(
            if selected { 1.4_f32 } else { 1.0_f32 },
            if selected {
                color_with_alpha(accent, 0.70)
            } else {
                palette().hairline
            },
        ))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(15.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(title)
                    .family(bold_family())
                    .size(15.5)
                    .color(palette().text_primary),
            );
            ui.add_space(2.0);
            ui.label(
                RichText::new(desc)
                    .size(12.0)
                    .color(palette().text_secondary),
            );
            ui.add_space(8.0);
            let wave_w = ui.available_width();
            let (wave_r, _) = ui.allocate_exact_size(vec2(wave_w, 22.0), Sense::hover());
            draw_waveform_motif(
                ui.painter(),
                wave_r,
                color_with_alpha(accent, if selected { 0.42 } else { 0.16 }),
                energetic,
            );
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if selected {
                    selected_badge(ui, tr(lang, "当前已选", "Selected"), accent, 30.0);
                } else if accent_button(ui, tr(lang, "选择此风格", "Select"), vec2(92.0, 30.0)) {
                    store.mutate_config(false, false, |c| c.audio.voice_pack = pack);
                }
                if ghost_button(ui, tr(lang, "试听一句", "Audition"), vec2(88.0, 30.0)) {
                    store.audition_next_clip(pack);
                }
            });
        });
    if selected {
        draw_top_specular_line(ui.painter(), resp.response.rect, 18.0, accent, 0.55);
    }
}
