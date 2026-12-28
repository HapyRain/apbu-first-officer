use egui::{pos2, vec2, Color32, Painter, Pos2, Rect, Shape, Stroke};
use tj_core::AlertIconKind;

/// Draws a vector alert icon using `egui::Painter` (zero Unicode color emoji).
pub fn draw_alert_icon(painter: &Painter, center: Pos2, size: f32, kind: AlertIconKind, color: Color32) {
    let r = size * 0.44;
    let stroke = Stroke::new((size * 0.11).max(1.2), color);

    match kind {
        AlertIconKind::Fire => {
            let flame = vec![
                pos2(center.x, center.y - r * 1.05),
                pos2(center.x + r * 0.72, center.y + r * 0.15),
                pos2(center.x + r * 0.48, center.y + r * 0.85),
                pos2(center.x, center.y + r * 0.98),
                pos2(center.x - r * 0.48, center.y + r * 0.85),
                pos2(center.x - r * 0.72, center.y + r * 0.15),
            ];
            painter.add(Shape::convex_polygon(flame, color, Stroke::NONE));
            let inner = vec![
                pos2(center.x, center.y - r * 0.25),
                pos2(center.x + r * 0.30, center.y + r * 0.45),
                pos2(center.x, center.y + r * 0.75),
                pos2(center.x - r * 0.30, center.y + r * 0.45),
            ];
            painter.add(Shape::convex_polygon(
                inner,
                Color32::from_rgb(0xFE, 0xE2, 0x8A),
                Stroke::NONE,
            ));
        }
        AlertIconKind::Ice => {
            for i in 0..3 {
                let ang = (i as f32) * std::f32::consts::PI / 3.0;
                let dir = vec2(ang.cos(), ang.sin()) * r;
                painter.line_segment([center - dir, center + dir], stroke);
            }
            painter.circle_filled(center, r * 0.22, color);
        }
        AlertIconKind::Breach => {
            let half = vec2(r * 0.82, r * 0.82);
            painter.rect_stroke(
                Rect::from_min_max(center - half, center + half),
                2.0,
                stroke,
                egui::StrokeKind::Middle,
            );
            let crack = vec![
                pos2(center.x - r * 0.45, center.y - r * 0.75),
                pos2(center.x - r * 0.05, center.y - r * 0.15),
                pos2(center.x + r * 0.22, center.y + r * 0.10),
                pos2(center.x - r * 0.10, center.y + r * 0.75),
            ];
            painter.add(Shape::line(crack, stroke));
        }
        AlertIconKind::Power => {
            let bolt = vec![
                pos2(center.x + r * 0.15, center.y - r),
                pos2(center.x - r * 0.55, center.y + r * 0.1),
                pos2(center.x + r * 0.02, center.y + r * 0.1),
                pos2(center.x - r * 0.18, center.y + r),
                pos2(center.x + r * 0.58, center.y - r * 0.15),
                pos2(center.x + r * 0.02, center.y - r * 0.15),
            ];
            painter.add(Shape::convex_polygon(bolt, color, Stroke::NONE));
        }
        AlertIconKind::Engine => {
            painter.circle_stroke(center, r * 0.82, stroke);
            for i in 0..4 {
                let ang = (i as f32) * std::f32::consts::FRAC_PI_2 + 0.4;
                let dir = vec2(ang.cos(), ang.sin()) * (r * 0.72);
                painter.line_segment([center, center + dir], stroke);
            }
            painter.circle_filled(center, r * 0.24, color);
        }
        AlertIconKind::BirdThreat | AlertIconKind::UnknownThreat | AlertIconKind::Stall | AlertIconKind::Gpws => {
            let tri = vec![
                pos2(center.x, center.y - r),
                pos2(center.x + r * 0.96, center.y + r * 0.82),
                pos2(center.x - r * 0.96, center.y + r * 0.82),
            ];
            painter.add(Shape::convex_polygon(tri, Color32::TRANSPARENT, stroke));
            painter.line_segment(
                [
                    pos2(center.x, center.y - r * 0.32),
                    pos2(center.x, center.y + r * 0.25),
                ],
                stroke,
            );
            painter.circle_filled(pos2(center.x, center.y + r * 0.56), (r * 0.16).max(1.2), color);
        }
        AlertIconKind::Door => {
            let rect = Rect::from_center_size(center, vec2(r * 1.15, r * 1.65));
            painter.rect_stroke(rect, 1.5, stroke, egui::StrokeKind::Middle);
            painter.circle_filled(pos2(center.x + r * 0.28, center.y), r * 0.14, color);
        }
        AlertIconKind::Gear => {
            painter.circle_stroke(pos2(center.x, center.y + r * 0.18), r * 0.55, stroke);
            painter.line_segment(
                [
                    pos2(center.x, center.y - r * 0.9),
                    pos2(center.x, center.y - r * 0.35),
                ],
                stroke,
            );
        }
        AlertIconKind::Flaps => {
            painter.line_segment(
                [
                    pos2(center.x - r * 0.85, center.y - r * 0.15),
                    pos2(center.x + r * 0.05, center.y - r * 0.15),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(center.x + r * 0.05, center.y - r * 0.15),
                    pos2(center.x + r * 0.85, center.y + r * 0.45),
                ],
                stroke,
            );
        }
        AlertIconKind::Fuel => {
            let rect = Rect::from_center_size(center, vec2(r * 1.1, r * 1.45));
            painter.rect_stroke(rect, 1.5, stroke, egui::StrokeKind::Middle);
            painter.rect_filled(
                Rect::from_min_max(
                    pos2(rect.left() + 2.0, center.y),
                    pos2(rect.right() - 2.0, rect.bottom() - 2.0),
                ),
                1.0,
                color,
            );
        }
        AlertIconKind::Nav => {
            let pts = vec![
                pos2(center.x, center.y - r),
                pos2(center.x + r * 0.78, center.y + r * 0.85),
                pos2(center.x, center.y + r * 0.35),
                pos2(center.x - r * 0.78, center.y + r * 0.85),
            ];
            painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        AlertIconKind::Weather => {
            painter.circle_filled(pos2(center.x - r * 0.32, center.y + r * 0.1), r * 0.42, color);
            painter.circle_filled(pos2(center.x + r * 0.25, center.y + r * 0.15), r * 0.36, color);
            painter.circle_filled(pos2(center.x - r * 0.02, center.y - r * 0.22), r * 0.46, color);
        }
        AlertIconKind::CheckOk => {
            let pts = vec![
                pos2(center.x - r * 0.65, center.y + r * 0.05),
                pos2(center.x - r * 0.18, center.y + r * 0.55),
                pos2(center.x + r * 0.72, center.y - r * 0.52),
            ];
            painter.add(Shape::line(pts, stroke));
        }
        AlertIconKind::Info => {
            painter.circle_stroke(center, r * 0.88, stroke);
            painter.circle_filled(pos2(center.x, center.y - r * 0.38), (r * 0.14).max(1.1), color);
            painter.line_segment(
                [
                    pos2(center.x, center.y - r * 0.08),
                    pos2(center.x, center.y + r * 0.48),
                ],
                stroke,
            );
        }
    }
}

/// Draws a small vector speaker icon (with optional red slash when muted).
pub fn draw_speaker_icon(painter: &Painter, center: Pos2, size: f32, color: Color32, muted: bool) {
    let r = size * 0.42;
    let body = vec![
        pos2(center.x - r * 0.85, center.y - r * 0.32),
        pos2(center.x - r * 0.35, center.y - r * 0.32),
        pos2(center.x + r * 0.15, center.y - r * 0.82),
        pos2(center.x + r * 0.15, center.y + r * 0.82),
        pos2(center.x - r * 0.35, center.y + r * 0.32),
        pos2(center.x - r * 0.85, center.y + r * 0.32),
    ];
    painter.add(Shape::convex_polygon(body, color, Stroke::NONE));

    let st = Stroke::new((size * 0.11).max(1.2), color);
    if muted {
        painter.line_segment(
            [
                pos2(center.x + r * 0.38, center.y - r * 0.35),
                pos2(center.x + r * 0.95, center.y + r * 0.35),
            ],
            st,
        );
        painter.line_segment(
            [
                pos2(center.x + r * 0.95, center.y - r * 0.35),
                pos2(center.x + r * 0.38, center.y + r * 0.35),
            ],
            st,
        );
    } else {
        painter.line_segment(
            [
                pos2(center.x + r * 0.45, center.y - r * 0.38),
                pos2(center.x + r * 0.62, center.y),
            ],
            st,
        );
        painter.line_segment(
            [
                pos2(center.x + r * 0.62, center.y),
                pos2(center.x + r * 0.45, center.y + r * 0.38),
            ],
            st,
        );
    }
}

/// Draws a crisp padlock icon (locked or unlocked).
pub fn draw_lock_icon(painter: &Painter, center: Pos2, size: f32, color: Color32, locked: bool) {
    let r = size * 0.42;
    let st = Stroke::new((size * 0.12).max(1.2), color);
    let body = Rect::from_center_size(pos2(center.x, center.y + r * 0.25), vec2(r * 1.45, r * 1.05));
    painter.rect_stroke(body, 1.5, st, egui::StrokeKind::Middle);
    if locked {
        painter.line_segment(
            [
                pos2(center.x - r * 0.42, center.y - r * 0.28),
                pos2(center.x - r * 0.42, center.y - r * 0.72),
            ],
            st,
        );
        painter.line_segment(
            [
                pos2(center.x - r * 0.42, center.y - r * 0.72),
                pos2(center.x + r * 0.42, center.y - r * 0.72),
            ],
            st,
        );
        painter.line_segment(
            [
                pos2(center.x + r * 0.42, center.y - r * 0.72),
                pos2(center.x + r * 0.42, center.y - r * 0.28),
            ],
            st,
        );
    } else {
        painter.line_segment(
            [
                pos2(center.x - r * 0.42, center.y - r * 0.28),
                pos2(center.x - r * 0.42, center.y - r * 0.85),
            ],
            st,
        );
        painter.line_segment(
            [
                pos2(center.x - r * 0.42, center.y - r * 0.85),
                pos2(center.x + r * 0.35, center.y - r * 0.85),
            ],
            st,
        );
    }
}

/// Draws a crosshair/target reset icon.
pub fn draw_crosshair_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let r = size * 0.4;
    let st = Stroke::new((size * 0.11).max(1.2), color);
    painter.circle_stroke(center, r * 0.65, st);
    painter.line_segment([pos2(center.x - r, center.y), pos2(center.x + r, center.y)], st);
    painter.line_segment([pos2(center.x, center.y - r), pos2(center.x, center.y + r)], st);
}

/// Draws a crisp vector APBU First Officer aviation/navigation emblem (zero bitmap/emoji dependencies).
pub fn draw_app_logo(painter: &Painter, center: Pos2, size: f32) {
    let rect = Rect::from_center_size(center, vec2(size, size));
    let radius = (size * 0.24).round().clamp(4.0, 16.0) as u8;

    // Deep sky-to-navy layered badge
    painter.rect_filled(rect, egui::CornerRadius::same(radius), Color32::from_rgb(0x0B, 0x24, 0x3D));
    painter.rect_filled(
        rect.shrink(size * 0.06),
        egui::CornerRadius::same(radius.saturating_sub(1)),
        Color32::from_rgb(0x0E, 0x34, 0x59),
    );
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same(radius),
        Stroke::new((size * 0.045).max(1.2), Color32::from_rgb(0x38, 0xBD, 0xF8)),
        egui::StrokeKind::Inside,
    );

    // Subtle radar horizon arc inside the lower half
    let arc_y = center.y + size * 0.16;
    let arc_half = size * 0.28;
    painter.line_segment(
        [pos2(center.x - arc_half, arc_y), pos2(center.x + arc_half, arc_y)],
        Stroke::new((size * 0.032).max(1.0), Color32::from_rgba_unmultiplied(0x38, 0xBD, 0xF8, 85)),
    );

    // Stylized forward navigation delta wing / aircraft silhouette
    let nose = pos2(center.x, center.y - size * 0.27);
    let left_wing = pos2(center.x - size * 0.28, center.y + size * 0.20);
    let notch = pos2(center.x, center.y + size * 0.06);
    let right_wing = pos2(center.x + size * 0.28, center.y + size * 0.20);
    let left_pts = vec![nose, notch, left_wing];
    let right_pts = vec![nose, right_wing, notch];
    painter.add(Shape::convex_polygon(
        left_pts,
        Color32::from_rgb(0x38, 0xBD, 0xF8),
        Stroke::NONE,
    ));
    painter.add(Shape::convex_polygon(
        right_pts,
        Color32::from_rgb(0xE0, 0xF2, 0xFE),
        Stroke::NONE,
    ));

    // Tiny green beacon dot near top-right corner indicating live telemetry
    painter.circle_filled(
        pos2(center.x + size * 0.25, center.y - size * 0.25),
        (size * 0.07).max(2.0),
        Color32::from_rgb(0x22, 0xC5, 0x5E),
    );
}

/// Monochrome 16x16 sidebar icon kinds for the Obsidian Cockpit Settings window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavIconKind {
    Overview,
    Voice,
    Hud,
    Hotkeys,
    About,
}

/// Draws a crisp 16x16 single-color vector icon for Settings navigation rows.
pub fn draw_nav_icon(painter: &Painter, center: Pos2, size: f32, kind: NavIconKind, color: Color32) {
    let r = size * 0.44;
    let st = Stroke::new(1.4_f32, color);
    match kind {
        NavIconKind::Overview => {
            painter.circle_stroke(center, r * 0.92, st);
            painter.circle_stroke(center, r * 0.48, Stroke::new(1.1_f32, color));
            painter.circle_filled(center, 1.8, color);
        }
        NavIconKind::Voice => {
            for (dx, h) in [(-r * 0.62, r * 0.50), (0.0, r * 0.92), (r * 0.62, r * 0.64)] {
                painter.line_segment(
                    [pos2(center.x + dx, center.y - h), pos2(center.x + dx, center.y + h)],
                    Stroke::new(1.7_f32, color),
                );
            }
        }
        NavIconKind::Hud => {
            let box_r = Rect::from_center_size(center, vec2(r * 1.95, r * 1.38));
            painter.rect_stroke(box_r, 3.0, st, egui::StrokeKind::Inside);
            painter.line_segment(
                [pos2(center.x - r * 0.48, box_r.top() + r * 0.44), pos2(center.x + r * 0.48, box_r.top() + r * 0.44)],
                Stroke::new(2.0_f32, color),
            );
        }
        NavIconKind::Hotkeys => {
            let kb = Rect::from_center_size(center, vec2(r * 2.0, r * 1.38));
            painter.rect_stroke(kb, 3.0, st, egui::StrokeKind::Inside);
            for dy in [-r * 0.24, r * 0.22] {
                for dx in [-r * 0.48, 0.0, r * 0.48] {
                    painter.circle_filled(pos2(center.x + dx, center.y + dy), 1.0, color);
                }
            }
        }
        NavIconKind::About => {
            painter.circle_stroke(center, r * 0.92, st);
            painter.circle_filled(pos2(center.x, center.y - r * 0.36), 1.25, color);
            painter.line_segment(
                [pos2(center.x, center.y - r * 0.02), pos2(center.x, center.y + r * 0.50)],
                Stroke::new(1.5_f32, color),
            );
        }
    }
}

/// Draws a miniature borderless-windowed monitor diagram with horizon gradient and stand.
pub fn draw_mini_display_diagram(painter: &Painter, rect: Rect, lang: tj_core::UiLanguage) {
    // Monitor stand shadow + neck + base
    let stand_top = rect.bottom() - 22.0;
    let neck = Rect::from_center_size(pos2(rect.center().x, stand_top + 7.0), vec2(32.0, 14.0));
    let base = Rect::from_center_size(pos2(rect.center().x, stand_top + 16.0), vec2(116.0, 6.0));
    painter.rect_filled(neck, egui::CornerRadius::same(2), Color32::from_rgb(0x16, 0x1C, 0x26));
    painter.rect_filled(base, egui::CornerRadius::same(3), Color32::from_rgb(0x1F, 0x27, 0x35));

    // Monitor outer bezel (leaving space for stand)
    let bezel = Rect::from_min_max(rect.min, pos2(rect.right(), stand_top + 2.0));
    painter.rect_filled(bezel, egui::CornerRadius::same(12), Color32::from_rgb(0x0E, 0x12, 0x19));
    painter.rect_stroke(
        bezel,
        egui::CornerRadius::same(12),
        Stroke::new(1.2_f32, Color32::from_rgb(0x2F, 0x38, 0x48)),
        egui::StrokeKind::Inside,
    );

    // Night-sky vertical mesh gradient viewport
    let screen = bezel.shrink(9.0);
    let mut sky = egui::Mesh::default();
    let top_c = Color32::from_rgb(0x0F, 0x1B, 0x2D);
    let bot_c = Color32::from_rgb(0x14, 0x29, 0x42);
    sky.colored_vertex(screen.left_top(), top_c);
    sky.colored_vertex(screen.right_top(), top_c);
    sky.colored_vertex(screen.right_bottom(), bot_c);
    sky.colored_vertex(screen.left_bottom(), bot_c);
    sky.add_triangle(0, 1, 2);
    sky.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(sky));

    // Lower horizon plane
    let horizon_y = screen.top() + screen.height() * 0.68;
    let ground_r = Rect::from_min_max(pos2(screen.left(), horizon_y), screen.right_bottom());
    painter.rect_filled(ground_r, egui::CornerRadius::ZERO, Color32::from_rgb(0x0B, 0x10, 0x18));
    // Soft glowing horizon line (3-segment fade)
    let hl_l = pos2(screen.left(), horizon_y);
    let hl_r = pos2(screen.right(), horizon_y);
    let mut hl = egui::Mesh::default();
    let c0 = Color32::from_rgba_unmultiplied(0x38, 0xBD, 0xF8, 0);
    let c1 = Color32::from_rgba_unmultiplied(0x38, 0xBD, 0xF8, 120);
    hl.colored_vertex(pos2(hl_l.x, hl_l.y - 0.8), c0);
    hl.colored_vertex(pos2(screen.center().x, hl_l.y - 0.8), c1);
    hl.colored_vertex(pos2(screen.center().x, hl_l.y + 0.8), c1);
    hl.colored_vertex(pos2(hl_l.x, hl_l.y + 0.8), c0);
    hl.colored_vertex(pos2(hl_r.x, hl_r.y - 0.8), c0);
    hl.colored_vertex(pos2(hl_r.x, hl_r.y + 0.8), c0);
    hl.add_triangle(0, 1, 2);
    hl.add_triangle(0, 2, 3);
    hl.add_triangle(1, 4, 5);
    hl.add_triangle(1, 5, 2);
    painter.add(Shape::mesh(hl));

    // Subtle game top prompt box (TrashJet autopilot indicator)
    let game_tip = Rect::from_center_size(
        pos2(screen.center().x, screen.top() + 18.0),
        vec2(screen.width() * 0.28, 12.0),
    );
    painter.rect_filled(
        game_tip,
        egui::CornerRadius::same(3),
        Color32::from_rgba_unmultiplied(0x94, 0xA3, 0xB8, 42),
    );

    // APBU First Officer HUD strip right below game tip with subtle halo
    let hud_w = (screen.width() * 0.56).min(300.0);
    let hud_rect = Rect::from_center_size(
        pos2(screen.center().x, screen.top() + 49.0),
        vec2(hud_w, 32.0),
    );
    painter.rect_filled(
        hud_rect.expand(4.0),
        egui::CornerRadius::same(10),
        Color32::from_rgba_unmultiplied(0x38, 0xBD, 0xF8, 22),
    );
    painter.rect_filled(hud_rect, egui::CornerRadius::same(7), Color32::from_rgb(0x0D, 0x13, 0x1D));
    painter.rect_stroke(
        hud_rect,
        egui::CornerRadius::same(7),
        Stroke::new(1.3_f32, Color32::from_rgb(0x38, 0xBD, 0xF8)),
        egui::StrokeKind::Inside,
    );
    let za = Rect::from_min_size(hud_rect.min + vec2(5.0, 6.0), vec2(hud_w * 0.22, 20.0));
    painter.rect_filled(za, egui::CornerRadius::same(4), Color32::from_rgb(0x16, 0x20, 0x32));
    painter.circle_filled(za.left_center() + vec2(7.0, 0.0), 3.0, Color32::from_rgb(0x34, 0xD3, 0x99));
    painter.line_segment(
        [
            pos2(hud_rect.left() + hud_w * 0.30, hud_rect.center().y - 6.0),
            pos2(hud_rect.left() + hud_w * 0.55, hud_rect.center().y - 6.0),
        ],
        Stroke::new(3.0_f32, Color32::from_rgb(0xF3, 0xF5, 0xF8)),
    );
    painter.line_segment(
        [
            pos2(hud_rect.left() + hud_w * 0.30, hud_rect.center().y + 5.0),
            pos2(hud_rect.left() + hud_w * 0.48, hud_rect.center().y + 5.0),
        ],
        Stroke::new(2.0_f32, Color32::from_rgb(0x38, 0xBD, 0xF8)),
    );
    painter.line_segment(
        [
            pos2(hud_rect.left() + hud_w * 0.66, hud_rect.center().y),
            pos2(hud_rect.right() - 12.0, hud_rect.center().y),
        ],
        Stroke::new(3.0_f32, Color32::from_rgb(0x34, 0xD3, 0x99)),
    );

    // Caption pill beneath HUD bar
    let pill_rect = Rect::from_center_size(
        pos2(screen.center().x, screen.top() + 78.0),
        vec2(hud_w * 0.88, 13.0),
    );
    painter.rect_filled(
        pill_rect,
        egui::CornerRadius::same(4),
        Color32::from_rgb(0x15, 0x29, 0x47),
    );

    painter.text(
        pos2(screen.center().x, horizon_y + (screen.bottom() - horizon_y) * 0.52),
        egui::Align2::CENTER_CENTER,
        crate::ui::i18n::tr(
            lang,
            "无边框窗口化 · 悬浮条置顶且点击穿透",
            "Borderless · HUD on top & click-through",
        ),
        egui::FontId::proportional(12.0),
        Color32::from_rgb(0x9C, 0xA5, 0xB4),
    );
}

/// Draws a dashed rectangle outline (used in unlocked HUD drag mode).
pub fn draw_dashed_rect(painter: &Painter, rect: Rect, color: Color32, width: f32, dash: f32) {
    let st = Stroke::new(width, color);
    let edges = [
        (rect.left_top(), rect.right_top()),
        (rect.right_top(), rect.right_bottom()),
        (rect.right_bottom(), rect.left_bottom()),
        (rect.left_bottom(), rect.left_top()),
    ];
    for (a, b) in edges {
        let delta = b - a;
        let len = delta.length();
        if len <= 0.1 {
            continue;
        }
        let dir = delta / len;
        let mut t = 0.0;
        while t < len {
            let end = (t + dash).min(len);
            painter.line_segment([a + dir * t, a + dir * end], st);
            t += dash * 2.0;
        }
    }
}
