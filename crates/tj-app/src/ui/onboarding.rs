use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, RichText, Sense,
    Stroke, Ui,
};
use tj_core::{GuidanceTier, UiLanguage, VoicePackId};

use crate::config_store::AppConfigStore;
use crate::diagnostics::{APP_AUTHOR, APP_LICENSE, APP_NAME};
use crate::startup;
use crate::ui::controls::{
    accent_button, draw_single_keycap, draw_top_specular_line, draw_waveform_motif, ghost_button,
    hairline, segmented_control, toggle_switch,
};
use crate::ui::fonts::bold_family;
use crate::ui::i18n::tr;
use crate::ui::icons::{draw_app_logo, draw_mini_display_diagram, draw_nav_icon, NavIconKind};
use crate::ui::theme::{apply_settings_visuals, color_with_alpha, ui_palette};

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
    apply_settings_visuals(ctx);
    let mut outcome = OnboardingOutcome::StayOpen;
    let cfg = store.snapshot();
    let lang = cfg.general.language;

    egui::CentralPanel::default()
        .frame(Frame::new().fill(ui_palette::BG_WINDOW).inner_margin(30.0))
        .show(ctx, |ui| {
            // Top bar: step rail + compact language switcher
            ui.horizontal(|ui| {
                ui.allocate_ui(vec2(ui.available_width() - 126.0, 28.0), |ui| {
                    draw_step_rail(ui, state.step, lang);
                });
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
            ui.add_space(22.0);

            match state.step {
                0 => render_step_safety(ui, lang),
                1 => render_step_display(ui, lang),
                _ => render_step_voice(ui, state, lang, &cfg.audio.voice_pack, &cfg.audio.tier, store),
            }

            // Bottom hairline navigation bar
            ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                ui.horizontal(|ui| match state.step {
                    0 => {
                        if ghost_button(ui, tr(lang, "退出", "Quit"), vec2(78.0, 36.0)) {
                            outcome = OnboardingOutcome::QuitApp;
                        }
                        ui.add_space(12.0);
                        ui.label(
                            RichText::new(format!("by {APP_AUTHOR} · {APP_LICENSE}"))
                                .size(11.5)
                                .color(ui_palette::TEXT_TERTIARY),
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
                ui.add_space(12.0);
                hairline(ui);
            });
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
                    ui_palette::SIGNAL_OK
                } else {
                    ui_palette::HAIRLINE_STRONG
                },
            ),
        );
    }

    for (i, label) in steps.iter().enumerate() {
        let active = i == current as usize;
        let done = i < current as usize;
        let dot_c = if active {
            ui_palette::ACCENT
        } else if done {
            ui_palette::SIGNAL_OK
        } else {
            ui_palette::HAIRLINE_STRONG
        };
        let cx = xs[i] - 32.0;
        if active {
            p.circle_filled(pos2(cx, cy), 8.0, color_with_alpha(ui_palette::ACCENT, 0.22));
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
                ui_palette::TEXT_PRIMARY
            } else if done {
                ui_palette::SIGNAL_OK
            } else {
                ui_palette::TEXT_TERTIARY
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
            color_with_alpha(ui_palette::ACCENT, 0.08),
        );
        draw_app_logo(ui.painter(), logo_r.center(), 64.0);
        ui.add_space(14.0);
        ui.label(
            RichText::new(tr(lang, "你的飞行出行导航副驾", "Your Flight Navigation Copilot"))
                .family(bold_family())
                .size(26.0)
                .color(ui_palette::TEXT_PRIMARY),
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
                .color(ui_palette::TEXT_SECONDARY),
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
                "实时追踪航线里程、预计到达时间、航向偏离与前方威胁。",
                "Tracks distance, ETA, off-course guidance, ridges, and threats.",
            ),
            ui_palette::ACCENT,
        );
        feature_pillar(
            &mut cols[1],
            NavIconKind::Hud,
            tr(lang, "检查单与险情", "Checklists & Alerts"),
            tr(
                lang,
                "覆盖起降检查单、客舱异常与突发险情，关键时刻不遗漏。",
                "Covers DOOR, BELT, GEAR, FLAP, AP, fires, breaches, and stalls.",
            ),
            ui_palette::SIGNAL_OK,
        );
        feature_pillar(
            &mut cols[2],
            NavIconKind::Voice,
            tr(lang, "双风格语音", "Voice Callouts"),
            tr(
                lang,
                "支持专业导航与搞怪副驾自由切换，配合分级航空提示音。",
                "Chinese Pro/Meme packs or single authoritative English Pro pack.",
            ),
            ui_palette::SIGNAL_COPILOT,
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
                .color(ui_palette::TEXT_PRIMARY),
        );
        ui.add_space(6.0);
        ui.add(
            egui::Label::new(
                RichText::new(body)
                    .size(12.0)
                    .color(ui_palette::TEXT_SECONDARY),
            )
            .wrap(),
        );
    });
}

fn render_step_display(ui: &mut Ui, lang: UiLanguage) {
    ui.vertical_centered(|ui| {
        ui.label(
            RichText::new(tr(lang, "设置无边框窗口化", "Use Borderless Windowed"))
                .family(bold_family())
                .size(22.0)
                .color(ui_palette::TEXT_PRIMARY),
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new(tr(
                lang,
                "游戏设置 → 显示 → 窗口模式 → 无边框窗口化",
                "Game Settings → Display → Window Mode → Borderless",
            ))
            .size(13.0)
            .color(ui_palette::ACCENT_TEXT),
        );
    });
    ui.add_space(18.0);

    let diag_w = ui.available_width();
    let (diag_rect, _) = ui.allocate_exact_size(vec2(diag_w, 250.0), Sense::hover());
    draw_mini_display_diagram(ui.painter(), diag_rect, lang);

    ui.add_space(18.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(tr(
                lang,
                "• 语音播报不受任何显示模式限制；",
                "• Voice callouts work in every display mode;",
            ))
            .size(12.0)
            .color(ui_palette::TEXT_SECONDARY),
        );
        ui.label(
            RichText::new(tr(
                lang,
                "• 独占全屏会遮盖悬浮条，切回无边框窗口化即可显示；",
                "• Exclusive fullscreen hides overlays — switch to Borderless;",
            ))
            .size(12.0)
            .color(ui_palette::TEXT_SECONDARY),
        );
        ui.label(
            RichText::new(tr(
                lang,
                "• 双屏玩家可随时按 Ctrl+Alt+L 解锁拖动至副屏。",
                "• Multi-monitor: press Ctrl+Alt+L to drag HUD.",
            ))
            .size(12.0)
            .color(ui_palette::TEXT_SECONDARY),
        );
    });
}

fn render_step_voice(
    ui: &mut Ui,
    state: &mut OnboardingState,
    lang: UiLanguage,
    active_pack: &VoicePackId,
    active_tier: &GuidanceTier,
    store: &AppConfigStore,
) {
    ui.label(
        RichText::new(tr(lang, "选择副驾风格并起飞", "Voice & Ready for Takeoff"))
            .family(bold_family())
            .size(22.0)
            .color(ui_palette::TEXT_PRIMARY),
    );
    ui.add_space(4.0);
    ui.label(
        RichText::new(tr(
            lang,
            "之后可随时在系统托盘或通过快捷键切换。",
            "You can adjust these anytime from the system tray or hotkeys.",
        ))
        .size(12.5)
        .color(ui_palette::TEXT_SECONDARY),
    );
    ui.add_space(18.0);

    if lang.is_en() {
        onb_pack_card(
            ui,
            true,
            "Pro Nav · English",
            "Authoritative Seed-TTS 2.0 female voice (single verified pack)",
            ui_palette::ACCENT,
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
                ui_palette::ACCENT,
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
                ui_palette::SIGNAL_COPILOT,
                true,
                VoicePackId::MemeCopilot,
                lang,
                store,
            );
        });
    }

    ui.add_space(18.0);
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

    ui.add_space(18.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(tr(lang, "快捷控制  静音", "Hotkeys  Mute"))
                .size(12.0)
                .color(ui_palette::TEXT_TERTIARY),
        );
        draw_single_keycap(ui, "Ctrl+Alt+Shift+M");
        ui.add_space(6.0);
        ui.label(
            RichText::new(tr(lang, "其余 Ctrl+Alt+", "Others Ctrl+Alt+"))
                .size(12.0)
                .color(ui_palette::TEXT_TERTIARY),
        );
        let shortcuts = if lang.is_en() {
            [("H", "HUD"), ("L", "Drag"), ("V", "Voice"), ("G", "Tier")]
        } else {
            [("H", "显隐"), ("L", "拖动"), ("V", "风格"), ("G", "档位")]
        };
        for (k, desc) in shortcuts {
            draw_single_keycap(ui, k);
            ui.label(RichText::new(desc).size(12.0).color(ui_palette::TEXT_SECONDARY));
            ui.add_space(6.0);
        }
    });

    ui.add_space(18.0);
    hairline(ui);
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        toggle_switch(ui, &mut state.launch_on_startup, "onb_startup_sw");
        ui.label(
            RichText::new(tr(
                lang,
                "开机自动启动（静默驻留系统托盘）",
                "Launch on Windows startup (silently in tray)",
            ))
            .size(13.0)
            .color(ui_palette::TEXT_PRIMARY),
        );
    });

    if let Some(err) = &state.error_msg {
        ui.add_space(6.0);
        ui.label(RichText::new(err).size(12.0).color(ui_palette::SIGNAL_CRIT));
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
            ui_palette::SURFACE_TOP
        } else {
            ui_palette::SURFACE
        })
        .stroke(Stroke::new(
            if selected { 1.4_f32 } else { 1.0_f32 },
            if selected {
                color_with_alpha(accent, 0.70)
            } else {
                ui_palette::HAIRLINE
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
                    .color(ui_palette::TEXT_PRIMARY),
            );
            ui.add_space(2.0);
            ui.label(
                RichText::new(desc)
                    .size(12.0)
                    .color(ui_palette::TEXT_SECONDARY),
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
                    if ghost_button(ui, tr(lang, "已选", "Selected"), vec2(82.0, 30.0)) {
                        store.mutate_config(false, false, |c| c.audio.voice_pack = pack);
                    }
                } else if accent_button(ui, tr(lang, "选择", "Select"), vec2(82.0, 30.0)) {
                    store.mutate_config(false, false, |c| c.audio.voice_pack = pack);
                }
                if ghost_button(ui, tr(lang, "试听一句", "Audition"), vec2(92.0, 30.0)) {
                    store.audition_next_clip(pack);
                }
            });
        });
    if selected {
        draw_top_specular_line(ui.painter(), resp.response.rect, 18.0, accent, 0.55);
    }
}
