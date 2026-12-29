use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Mesh, Painter,
    Rect, RichText, Sense, Shape, Stroke, Ui,
};

use crate::ui::fonts::{bold_family, digits_family};
use crate::ui::theme::{color_with_alpha, palette};

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 { ((x as f32) + ((y as f32) - (x as f32)) * t).round() as u8 };
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

/// Clean disclosure drawer header for advanced/troubleshooting sections (progressive disclosure).
pub fn disclosure_header(
    ui: &mut Ui,
    open: &mut bool,
    title: &str,
    subtitle: &str,
) -> bool {
    let w = ui.available_width();
    let h = if subtitle.is_empty() { 42.0 } else { 50.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.clicked() {
        *open = !*open;
    }
    let p = ui.painter();
    let fill = if resp.hovered() || *open {
        palette().surface_hover
    } else {
        palette().surface
    };
    p.rect_filled(rect, CornerRadius::same(10), fill);
    p.rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(
            1.0_f32,
            if *open {
                color_with_alpha(palette().accent, 0.35)
            } else {
                palette().hairline
            },
        ),
        egui::StrokeKind::Inside,
    );
    let cy = rect.center().y;
    // Crisp chevron arrow (collapsed '>' / expanded 'v')
    let cx = rect.left() + 18.0;
    let chev_col = if *open {
        palette().accent_text
    } else {
        palette().text_secondary
    };
    let pts = if *open {
        vec![pos2(cx - 4.0, cy - 2.0), pos2(cx, cy + 2.5), pos2(cx + 4.0, cy - 2.0)]
    } else {
        vec![pos2(cx - 2.0, cy - 4.0), pos2(cx + 2.5, cy), pos2(cx - 2.0, cy + 4.0)]
    };
    p.add(Shape::line(pts, Stroke::new(1.6_f32, chev_col)));
    p.text(
        pos2(rect.left() + 34.0, if subtitle.is_empty() { cy } else { cy - 7.5 }),
        Align2::LEFT_CENTER,
        title,
        FontId::new(13.0, bold_family()),
        palette().text_primary,
    );
    if !subtitle.is_empty() {
        p.text(
            pos2(rect.left() + 34.0, cy + 9.0),
            Align2::LEFT_CENTER,
            subtitle,
            FontId::proportional(11.5),
            palette().text_tertiary,
        );
    }
    *open
}

/// Tinted selected state badge with a crisp vector checkmark (avoids Unicode font tofu).
pub fn selected_badge(ui: &mut Ui, label: &str, accent: Color32, height: f32) {
    let font = FontId::new(12.5, bold_family());
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, accent);
    let w = galley.size().x + 36.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w, height), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(8), color_with_alpha(accent, 0.15));
    p.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0_f32, color_with_alpha(accent, 0.55)),
        egui::StrokeKind::Inside,
    );
    let cx = rect.left() + 14.0;
    let cy = rect.center().y;
    p.add(Shape::line(
        vec![
            pos2(cx - 4.0, cy + 0.2),
            pos2(cx - 1.0, cy + 3.2),
            pos2(cx + 4.5, cy - 3.0),
        ],
        Stroke::new(1.8_f32, accent),
    ));
    p.galley(
        pos2(rect.left() + 24.0, rect.center().y - galley.size().y * 0.5),
        galley,
        accent,
    );
}

/// Crisp 1px horizontal divider replacing nested card outlines.
pub fn hairline(ui: &mut Ui) {
    let w = ui.available_width().max(1.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
    ui.painter().line_segment(
        [rect.left_center(), rect.right_center()],
        Stroke::new(1.0_f32, palette().hairline),
    );
}

/// Open section heading (T3 typography + optional quiet right-aligned hint).
pub fn section_heading(ui: &mut Ui, title: &str, hint: Option<&str>) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(title)
                .family(bold_family())
                .size(13.5)
                .color(palette().text_primary),
        );
        if let Some(text) = hint {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(text)
                        .size(11.5)
                        .color(palette().text_tertiary),
                );
            });
        }
    });
    ui.add_space(6.0);
}

/// Page header (T1 title + concise subtitle).
pub fn page_title(ui: &mut Ui, title: &str, subtitle: &str) {
    ui.label(
        RichText::new(title)
            .family(bold_family())
            .size(24.0)
            .color(palette().text_primary),
    );
    ui.add_space(3.0);
    ui.label(
        RichText::new(subtitle)
            .size(12.5)
            .color(palette().text_secondary),
    );
    ui.add_space(18.0);
}

/// Soft tinted pill badge without harsh wireframe borders.
pub fn signal_pill(ui: &mut Ui, text: &str, color: Color32) {
    let text_color = if palette().is_light && color == palette().accent {
        palette().accent_text
    } else {
        color
    };
    Frame::new()
        .fill(color_with_alpha(color, 0.13))
        .stroke(Stroke::new(1.0_f32, color_with_alpha(color, 0.28)))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.5).strong().color(text_color));
        });
}

/// Primary sky-blue action button (calm fill, subtle highlight border).
pub fn accent_button(ui: &mut Ui, label: &str, min_size: egui::Vec2) -> bool {
    let (rect, resp) = ui.allocate_exact_size(min_size, Sense::click());
    let fill = if resp.is_pointer_button_down_on() {
        palette().accent_btn_active
    } else if resp.hovered() {
        palette().accent_btn_hover
    } else {
        palette().accent_btn
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(8), fill);
    p.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(
            1.0_f32,
            color_with_alpha(palette().accent, if resp.hovered() { 0.85 } else { 0.45 }),
        ),
        egui::StrokeKind::Inside,
    );
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::new(13.0, bold_family()),
        palette().on_accent,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Quiet secondary button (surface tint on hover, soft hairline border in light mode).
pub fn ghost_button(ui: &mut Ui, label: &str, min_size: egui::Vec2) -> bool {
    let (rect, resp) = ui.allocate_exact_size(min_size, Sense::click());
    let fill = if resp.is_pointer_button_down_on() {
        palette().accent_dim
    } else if resp.hovered() {
        palette().surface_hover
    } else {
        palette().surface
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(8), fill);
    p.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(
            1.0_f32,
            if resp.hovered() {
                palette().hairline_strong
            } else {
                palette().hairline
            },
        ),
        egui::StrokeKind::Inside,
    );
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(12.5),
        if resp.hovered() {
            palette().text_primary
        } else {
            palette().text_secondary
        },
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Subtle inline link-style action button (e.g. "复制", "修改", "清除").
pub fn text_action(ui: &mut Ui, label: &str, color: Color32) -> bool {
    let font = FontId::proportional(12.5);
    let measured = ui.painter().layout_no_wrap(label.to_string(), font.clone(), color);
    let desired = measured.size() + vec2(12.0, 8.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    let draw_color = if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), palette().surface_hover);
        palette().text_primary
    } else {
        color
    };
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, label, font, draw_color);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Draws a 3-segment fading glass highlight line along the top edge of a spotlight stage.
pub fn draw_top_specular_line(painter: &Painter, rect: Rect, inset: f32, accent: Color32, alpha: f32) {
    let y = rect.top() + 0.8;
    let x0 = rect.left() + inset;
    let x1 = rect.right() - inset;
    if x1 <= x0 {
        return;
    }
    let xm = (x0 + x1) * 0.5;
    let c0 = color_with_alpha(accent, 0.0);
    let c1 = color_with_alpha(accent, alpha);
    let mut mesh = Mesh::default();
    mesh.colored_vertex(pos2(x0, y - 0.6), c0);
    mesh.colored_vertex(pos2(xm, y - 0.6), c1);
    mesh.colored_vertex(pos2(xm, y + 0.6), c1);
    mesh.colored_vertex(pos2(x0, y + 0.6), c0);
    mesh.colored_vertex(pos2(x1, y - 0.6), c0);
    mesh.colored_vertex(pos2(x1, y + 0.6), c0);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    mesh.add_triangle(1, 4, 5);
    mesh.add_triangle(1, 5, 2);
    painter.add(Shape::mesh(mesh));
}

/// Paints a smooth vertical mesh gradient fill inside a rounded-look rectangle.
pub fn paint_vertical_gradient(painter: &Painter, rect: Rect, top: Color32, bottom: Color32) {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(mesh));
}

/// Primary glass-top-lit Hero spotlight container (at most 1 per page).
pub fn spotlight_card(ui: &mut Ui, accent: Color32, padding: f32, add_contents: impl FnOnce(&mut Ui)) {
    let resp = Frame::new()
        .fill(palette().surface)
        .stroke(Stroke::new(1.0_f32, palette().hairline))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(padding)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        });
    let rect = resp.response.rect;
    // Subtle ambient wash on dark surfaces only (light cards stay razor-pure paper white).
    if !palette().is_light {
        let wash_h = (rect.height() - 18.0).clamp(0.0, 72.0);
        if wash_h > 4.0 {
            let wash = Rect::from_min_size(pos2(rect.left() + 12.0, rect.top() + 1.0), vec2(rect.width() - 24.0, wash_h));
            paint_vertical_gradient(
                ui.painter(),
                wash,
                color_with_alpha(accent, 0.065),
                color_with_alpha(accent, 0.0),
            );
        }
    }
    draw_top_specular_line(
        ui.painter(),
        rect,
        24.0,
        accent,
        if palette().is_light { 0.45 } else { 0.60 },
    );
}

/// Smooth animated iOS/macOS capsule toggle switch (`38 x 20` visual, `44 x 28` hit area).
pub fn toggle_switch(ui: &mut Ui, value: &mut bool, id_salt: impl std::hash::Hash) -> bool {
    let desired = vec2(44.0, 28.0);
    let (hit_rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    if resp.clicked() {
        *value = !*value;
    }
    let id = ui.make_persistent_id(id_salt);
    let t = ui.ctx().animate_bool(id, *value);

    let track = Rect::from_center_size(hit_rect.center(), vec2(38.0, 20.0));
    let track_color = lerp_color(palette().control_track, palette().accent_btn, t);
    let p = ui.painter();
    p.rect_filled(track, CornerRadius::same(10), track_color);
    let stroke_c = lerp_color(palette().hairline_strong, palette().accent, t);
    p.rect_stroke(
        track,
        CornerRadius::same(10),
        Stroke::new(1.0_f32, stroke_c),
        egui::StrokeKind::Inside,
    );

    let knob_x = egui::lerp((track.left() + 10.0)..=(track.right() - 10.0), t);
    let knob_center = pos2(knob_x, track.center().y);
    // Soft drop shadow
    p.circle_filled(
        knob_center + vec2(0.0, 1.2),
        7.5,
        palette().knob_shadow,
    );
    p.circle_filled(knob_center, 7.0, palette().knob_fill);
    if resp.hovered() {
        p.circle_stroke(
            knob_center,
            9.5,
            Stroke::new(1.2_f32, color_with_alpha(palette().accent, 0.35)),
        );
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Borderless hairline setting row with optional semantic dot, subtitle, and right toggle.
pub fn toggle_row(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    title: &str,
    subtitle: &str,
    dot_color: Option<Color32>,
    value: &mut bool,
    show_divider: bool,
) -> bool {
    let mut changed = false;
    let w = ui.available_width();
    let row_h = if subtitle.is_empty() { 44.0 } else { 52.0 };
    let (row_rect, row_resp) = ui.allocate_exact_size(vec2(w, row_h), Sense::click());
    let row_resp = row_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if row_resp.hovered() {
        ui.painter()
            .rect_filled(row_rect, CornerRadius::same(8), palette().surface_hover);
    }
    if row_resp.clicked() {
        *value = !*value;
        changed = true;
    }
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(row_rect.shrink2(vec2(10.0, 0.0))),
        |ui| {
            ui.horizontal_centered(|ui| {
                if let Some(c) = dot_color {
                    let (dr, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                    ui.painter().circle_filled(dr.center(), 3.2, c);
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let top_pad = if subtitle.is_empty() { 13.0 } else { 8.0 };
                    ui.add_space(top_pad);
                    ui.label(
                        RichText::new(title)
                            .size(13.0)
                            .color(palette().text_primary),
                    );
                    if !subtitle.is_empty() {
                        ui.label(
                            RichText::new(subtitle)
                                .size(11.5)
                                .color(palette().text_tertiary),
                        );
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if toggle_switch(ui, value, id_salt) {
                        changed = true;
                    }
                });
            });
        },
    );
    if show_divider {
        hairline(ui);
    }
    changed
}

/// Animated pill segmented control replacing multi-box selectors.
pub fn segmented_control(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    items: &[&str],
    selected_idx: usize,
) -> Option<usize> {
    if items.is_empty() {
        return None;
    }
    let count = items.len();
    let w = ui.available_width();
    let h = 38.0;
    let (outer, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let p = ui.painter();
    p.rect_filled(outer, CornerRadius::same(10), palette().surface);
    p.rect_stroke(
        outer,
        CornerRadius::same(10),
        Stroke::new(1.0_f32, palette().hairline),
        egui::StrokeKind::Inside,
    );

    let inner = outer.shrink(3.0);
    let seg_w = inner.width() / count as f32;
    let id = ui.make_persistent_id(id_salt);
    let anim_idx = ui
        .ctx()
        .animate_value_with_time(id, selected_idx.min(count - 1) as f32, 0.14);

    // Animated active pill indicator
    let pill = Rect::from_min_size(
        pos2(inner.left() + seg_w * anim_idx, inner.top()),
        vec2(seg_w, inner.height()),
    );
    p.rect_filled(pill, CornerRadius::same(7), palette().accent_dim);
    p.rect_stroke(
        pill,
        CornerRadius::same(7),
        Stroke::new(1.0_f32, color_with_alpha(palette().accent, 0.50)),
        egui::StrokeKind::Inside,
    );

    let mut clicked_idx = None;
    for (i, label) in items.iter().enumerate() {
        let seg_r = Rect::from_min_size(
            pos2(inner.left() + seg_w * i as f32, inner.top()),
            vec2(seg_w, inner.height()),
        );
        let resp = ui.interact(seg_r, id.with(i), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let is_sel = i == selected_idx;
        let color = if is_sel || resp.hovered() {
            palette().text_primary
        } else {
            palette().text_secondary
        };
        p.text(
            seg_r.center(),
            Align2::CENTER_CENTER,
            *label,
            FontId::new(
                12.5,
                if is_sel {
                    bold_family()
                } else {
                    egui::FontFamily::Proportional
                },
            ),
            color,
        );
        if resp.clicked() && !is_sel {
            clicked_idx = Some(i);
        }
    }
    clicked_idx
}

/// Sleek 4px glowing slider with circular ringed knob and right-aligned tabular readout.
pub fn slim_slider(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    value: &mut f32,
    min: f32,
    max: f32,
    step: f32,
    readout: &str,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let readout_w = 52.0;
        let track_w = (ui.available_width() - readout_w - 10.0).max(80.0);
        let (hit, resp) = ui.allocate_exact_size(vec2(track_w, 26.0), Sense::click_and_drag());
        let pad_x = 9.0;
        let x0 = hit.left() + pad_x;
        let x1 = hit.right() - pad_x;

        if (resp.clicked() || resp.dragged()) && x1 > x0 {
            if let Some(pointer) = resp.interact_pointer_pos() {
                let frac = ((pointer.x - x0) / (x1 - x0)).clamp(0.0, 1.0);
                let raw = min + (max - min) * frac;
                let snapped = if step > 0.0 {
                    ((raw / step).round() * step).clamp(min, max)
                } else {
                    raw.clamp(min, max)
                };
                if (snapped - *value).abs() > 1e-4 {
                    *value = snapped;
                    changed = true;
                }
            }
        }

        let frac = ((*value - min) / (max - min).max(1e-5)).clamp(0.0, 1.0);
        let knob_x = x0 + (x1 - x0) * frac;
        let cy = hit.center().y;
        let p = ui.painter();

        // Full base track
        let base_r = Rect::from_min_max(pos2(x0, cy - 2.0), pos2(x1, cy + 2.0));
        p.rect_filled(base_r, CornerRadius::same(2), palette().control_track);

        // Filled active track
        if frac > 0.0 {
            let fill_r = Rect::from_min_max(pos2(x0, cy - 2.0), pos2(knob_x, cy + 2.0));
            p.rect_filled(fill_r, CornerRadius::same(2), palette().accent);
        }

        // Glow aura on hover/drag
        let active = resp.hovered() || resp.dragged();
        let _ = id_salt;
        if active {
            p.circle_filled(
                pos2(knob_x, cy),
                12.0,
                color_with_alpha(palette().accent, 0.18),
            );
        }
        let radius = if active { 8.0 } else { 7.0 };
        p.circle_filled(pos2(knob_x, cy), radius, palette().knob_fill);
        p.circle_stroke(
            pos2(knob_x, cy),
            radius,
            Stroke::new(2.0_f32, palette().accent),
        );

        ui.allocate_ui_with_layout(
            vec2(readout_w, 26.0),
            Layout::right_to_left(Align::Center),
            |ui| {
                ui.label(
                    RichText::new(readout)
                        .family(digits_family())
                        .size(15.0)
                        .color(palette().text_primary),
                );
            },
        );
    });
    changed
}

/// Renders a physical dual-layer keycap combo like `[Ctrl] + [Alt] + [M]`.
pub fn keycap_combo(
    ui: &mut Ui,
    binding: &str,
    listening: bool,
    now_secs: f64,
    lang: tj_core::UiLanguage,
) {
    if listening {
        let pulse = 0.45 + 0.55 * (((now_secs * 2.5 * std::f64::consts::TAU).sin() as f32) * 0.5 + 0.5);
        Frame::new()
            .fill(palette().accent_dim)
            .stroke(Stroke::new(1.2_f32, color_with_alpha(palette().accent, pulse)))
            .corner_radius(CornerRadius::same(7))
            .inner_margin(egui::Margin::symmetric(12, 4))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(crate::ui::i18n::tr(
                        lang,
                        "按下新组合键 · Esc 取消",
                        "Press combo · Esc to cancel",
                    ))
                    .size(12.0)
                    .color(palette().accent_text),
                );
            });
        return;
    }

    let trimmed = binding.trim();
    if trimmed.is_empty() {
        ui.label(
            RichText::new(crate::ui::i18n::tr(lang, "未绑定", "Unbound"))
                .size(12.0)
                .color(palette().text_tertiary),
        );
        return;
    }

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        for (i, part) in trimmed.split('+').map(str::trim).filter(|s| !s.is_empty()).enumerate() {
            if i > 0 {
                ui.label(
                    RichText::new("+")
                        .size(11.5)
                        .color(palette().text_tertiary),
                );
            }
            draw_single_keycap(ui, part);
        }
    });
}

/// Single tactile keycap badge (dark underside wall + beveled top edge).
pub fn draw_single_keycap(ui: &mut Ui, label: &str) {
    let font = FontId::new(12.0, egui::FontFamily::Monospace);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, palette().text_primary);
    let w = (galley.size().x + 16.0).max(26.0);
    let h = 24.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w, h + 2.0), Sense::hover());
    let face = Rect::from_min_size(rect.min, vec2(w, h));
    let wall = face.translate(vec2(0.0, 2.0));
    let p = ui.painter();
    p.rect_filled(wall, CornerRadius::same(6), palette().keycap_base);
    p.rect_filled(face, CornerRadius::same(6), palette().keycap_face);
    p.rect_stroke(
        face,
        CornerRadius::same(6),
        Stroke::new(1.0_f32, palette().hairline_strong),
        egui::StrokeKind::Inside,
    );
    p.line_segment(
        [
            pos2(face.left() + 6.0, face.top() + 1.0),
            pos2(face.right() - 6.0, face.top() + 1.0),
        ],
        Stroke::new(1.0_f32, palette().keycap_top_bevel),
    );
    p.galley(
        face.center() - galley.size() * 0.5,
        galley,
        palette().text_primary,
    );
}

/// Decorative voice equalizer bars painted softly on voice pack spotlight cards.
pub fn draw_waveform_motif(painter: &Painter, rect: Rect, color: Color32, energetic: bool) {
    let heights: &[f32] = if energetic {
        &[0.25, 0.65, 0.95, 0.45, 0.88, 0.60, 1.0, 0.40, 0.72, 0.30, 0.55, 0.22]
    } else {
        &[0.20, 0.38, 0.58, 0.42, 0.72, 0.50, 0.62, 0.34, 0.48, 0.26, 0.30, 0.18]
    };
    let n = heights.len() as f32;
    let step = rect.width() / n;
    let bar_w = (step * 0.42).clamp(2.0, 4.0);
    let cy = rect.center().y;
    for (i, h_frac) in heights.iter().enumerate() {
        let x = rect.left() + (i as f32 + 0.5) * step;
        let half_h = (rect.height() * 0.46 * h_frac).max(2.0);
        let r = Rect::from_center_size(pos2(x, cy), vec2(bar_w, half_h * 2.0));
        painter.rect_filled(r, CornerRadius::same(2), color);
    }
}
