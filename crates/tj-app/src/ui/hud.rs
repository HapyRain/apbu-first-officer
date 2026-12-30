use std::sync::Mutex;
use std::time::{Duration, Instant};

use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, FontId, Id, Mesh, Painter, Rect, Sense, Shape,
    Stroke, Ui,
};
use tj_core::{
    AlertIconKind, AttachStatus, ChecklistDotStatus, FlightPhase, OffRouteSeverity, Priority,
    RoleMode, SessionMode, ThreatKind, TurnDirection, UiLanguage, UiViewModel, UserConfig,
    WeatherKind,
};

use crate::ui::fonts::{bold_family, digits_family};
use crate::ui::i18n::{phase_label, role_label, tier_short, tr};
use crate::ui::icons::{
    draw_alert_icon, draw_crosshair_icon, draw_dashed_rect, draw_lock_icon, draw_speaker_icon,
};
use crate::ui::theme::{color_with_alpha, ui_palette};

pub const HUD_CANVAS_W: f32 = 540.0;
/// Top margin (10) + bar (64) + gap (4) + caption pill (28) + bottom margin (10) = 116.
/// Keeps the pill's rounded lower corners and glow cleanly inside the window.
pub const HUD_CANVAS_H: f32 = 116.0;
pub const HUD_BAR_W: f32 = 520.0;
pub const HUD_BAR_H: f32 = 64.0;
pub const HUD_MARGIN: f32 = 10.0;
pub const HUD_GAP: f32 = 4.0;
pub const HUD_PILL_H: f32 = 28.0;

// Dedicated glass-avionics surface colors (local to HUD; keeps Settings/Onboarding independent).
const GLASS_TOP: (u8, u8, u8) = (0x10, 0x16, 0x22);
const GLASS_BOT: (u8, u8, u8) = (0x09, 0x0D, 0x14);
const GLASS_ROLE_BG: (u8, u8, u8) = (0x14, 0x1B, 0x28);
const HUD_CYAN: Color32 = Color32::from_rgb(0x38, 0xBD, 0xF8);
const HUD_VIOLET: Color32 = Color32::from_rgb(0xA7, 0x8B, 0xFA);
const HUD_EMERALD: Color32 = Color32::from_rgb(0x34, 0xD3, 0x99);
const HUD_AMBER: Color32 = Color32::from_rgb(0xFB, 0xBF, 0x24);
const HUD_CRIMSON: Color32 = Color32::from_rgb(0xF8, 0x71, 0x71);
const HUD_REPLAY: Color32 = Color32::from_rgb(0xC0, 0x84, 0xFC);
const HUD_SLATE_DIM: Color32 = Color32::from_rgb(0x85, 0x95, 0xAB);
const HUD_DIVIDER: Color32 = Color32::from_rgb(0x23, 0x2E, 0x42);

/// Actions triggered by clicking the unlocked drag overlay controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudAction {
    None,
    DragStarted,
    Dragging,
    DragEnded,
    ResetPosition,
    LockNow,
}

/// Active transient toast message displayed in Zone D (2.5s).
#[derive(Debug, Clone)]
pub struct ToastBanner {
    pub text: String,
    pub expires_at: Instant,
}

/// Renders the fixed-canvas `540 x 116 * scale` glass-avionics Root HUD overlay.
#[allow(clippy::too_many_arguments)]
pub fn render_hud(
    ui: &mut Ui,
    vm: &UiViewModel,
    cfg: &UserConfig,
    alpha: f32,
    hud_locked: bool,
    mic_broadcast_active: bool,
    mic_broadcast_ready: bool,
    toast: Option<&ToastBanner>,
    now_secs: f64,
    unsupported_banner_active: bool,
) -> HudAction {
    let scale = cfg.hud.scale.clamp(0.80, 1.40);
    let s = |v: f32| v * scale;
    let a = alpha.clamp(0.0, 1.0);
    let base_op = cfg.hud.opacity.clamp(0.35, 1.0) * a;

    let origin = ui.min_rect().min;
    let canvas_rect = Rect::from_min_size(origin, vec2(s(HUD_CANVAS_W), s(HUD_CANVAS_H)));
    let bar_rect = Rect::from_min_size(
        pos2(origin.x + s(HUD_MARGIN), origin.y + s(HUD_MARGIN)),
        vec2(s(HUD_BAR_W), s(HUD_BAR_H)),
    );
    let pill_rect = Rect::from_min_size(
        pos2(bar_rect.left(), bar_rect.bottom() + s(HUD_GAP)),
        vec2(s(HUD_BAR_W), s(HUD_PILL_H)),
    );

    let painter = ui.painter();
    let mut action = HudAction::None;

    let has_p0 = vm
        .active_alerts
        .iter()
        .any(|al| al.severity == Priority::P0Critical)
        || vm
            .caption_pill
            .as_ref()
            .is_some_and(|p| p.priority == Priority::P0Critical);
    let has_p1 = !has_p0
        && (vm
            .active_alerts
            .iter()
            .any(|al| al.severity == Priority::P1High)
            || vm
                .caption_pill
                .as_ref()
                .is_some_and(|p| p.priority == Priority::P1High));

    let role_accent = match &vm.attach_status {
        AttachStatus::Replay { .. } => HUD_REPLAY,
        AttachStatus::AccessDenied { .. } | AttachStatus::UnsupportedVersion { .. } => HUD_CRIMSON,
        AttachStatus::Disconnected { .. } | AttachStatus::Attaching { .. } => HUD_AMBER,
        AttachStatus::Searching => HUD_SLATE_DIM,
        AttachStatus::Ready { .. } => match vm.role {
            RoleMode::Pilot => HUD_CYAN,
            RoleMode::Copilot => HUD_VIOLET,
            RoleMode::Standby => HUD_SLATE_DIM,
        },
    };
    let bar_accent = if has_p0 {
        HUD_CRIMSON
    } else if has_p1 || vm.nav.threat.is_some() {
        HUD_AMBER
    } else {
        role_accent
    };

    // 1. Subtle outer glow halo during P0 / P1 / active threat
    let bar_radius = CornerRadius::same(s(12.0).round() as u8);
    if has_p0 {
        let pulse = 0.45 + 0.55 * (((now_secs * 2.4 * std::f64::consts::TAU).sin() as f32) * 0.5 + 0.5);
        painter.rect_stroke(
            bar_rect.expand(s(2.0)),
            CornerRadius::same(s(14.0).round() as u8),
            Stroke::new(s(3.5), color_with_alpha(HUD_CRIMSON, 0.24 * pulse * a)),
            egui::StrokeKind::Outside,
        );
    } else if has_p1 {
        let pulse = 0.5 + 0.5 * (((now_secs * 1.1 * std::f64::consts::TAU).sin() as f32) * 0.5 + 0.5);
        painter.rect_stroke(
            bar_rect.expand(s(1.2)),
            CornerRadius::same(s(13.0).round() as u8),
            Stroke::new(s(2.0), color_with_alpha(HUD_AMBER, 0.16 * pulse * a)),
            egui::StrokeKind::Outside,
        );
    }

    // 2. Layered Obsidian glass backdrop: 3 strictly non-overlapping bands so semi-transparent
    // alpha never double-blends or creates a dark 1px seam across the bar.
    let top_a = (base_op * 0.96).clamp(0.0, 0.96);
    let bot_a = (base_op * 0.99).clamp(0.0, 0.99);
    let top_col = rgb_alpha(if has_p0 { (0x2A, 0x0E, 0x12) } else { GLASS_TOP }, top_a);
    let bot_col = rgb_alpha(if has_p0 { (0x14, 0x07, 0x0A) } else { GLASS_BOT }, bot_a);
    let r_u8 = s(12.0).round() as u8;
    let cap_h = s(12.0);
    let top_cap = Rect::from_min_max(bar_rect.min, pos2(bar_rect.right(), bar_rect.top() + cap_h));
    let mid_band = Rect::from_min_max(
        pos2(bar_rect.left(), bar_rect.top() + cap_h),
        pos2(bar_rect.right(), bar_rect.bottom() - cap_h),
    );
    let bot_cap = Rect::from_min_max(
        pos2(bar_rect.left(), bar_rect.bottom() - cap_h),
        bar_rect.right_bottom(),
    );
    painter.rect_filled(
        top_cap,
        CornerRadius { nw: r_u8, ne: r_u8, sw: 0, se: 0 },
        top_col,
    );
    paint_v_gradient(painter, mid_band, top_col, bot_col);
    painter.rect_filled(
        bot_cap,
        CornerRadius { nw: 0, ne: 0, sw: r_u8, se: r_u8 },
        bot_col,
    );

    // 3. Border + animated top specular sheen sweep
    if !hud_locked {
        draw_dashed_rect(
            painter,
            bar_rect.expand(s(1.5)),
            color_with_alpha(HUD_CYAN, a),
            s(1.5),
            s(6.0),
        );
    } else if has_p0 {
        let pulse = 0.50 + 0.50 * (((now_secs * 2.4 * std::f64::consts::TAU).sin() as f32) * 0.5 + 0.5);
        painter.rect_stroke(
            bar_rect,
            bar_radius,
            Stroke::new(s(1.6), color_with_alpha(HUD_CRIMSON, (0.55 + 0.45 * pulse) * a)),
            egui::StrokeKind::Inside,
        );
    } else {
        painter.rect_stroke(
            bar_rect,
            bar_radius,
            Stroke::new(s(1.0), color_with_alpha(HUD_DIVIDER, 0.92 * a)),
            egui::StrokeKind::Inside,
        );
    }

    // Center-fading specular rim along top edge
    draw_specular_line(
        painter,
        pos2(bar_rect.left() + s(18.0), bar_rect.top() + s(1.0)),
        pos2(bar_rect.right() - s(18.0), bar_rect.top() + s(1.0)),
        bar_accent,
        (if has_p0 { 0.85 } else { 0.48 }) * a,
        s(1.4),
    );

    // Subtle gliding scan sheen along top rim (slow when calm, crisp when alert)
    let sweep_period = if has_p0 { 1.35 } else if has_p1 { 2.4 } else { 6.5 };
    let sweep_t = (now_secs / sweep_period).fract() as f32;
    let sheen_span = bar_rect.width() * 0.24;
    let travel_min = bar_rect.left() + s(14.0);
    let travel_max = bar_rect.right() - s(14.0) - sheen_span;
    if travel_max > travel_min {
        let sx = travel_min + (travel_max - travel_min) * sweep_t;
        let edge_fade = (sweep_t * std::f32::consts::PI).sin().clamp(0.0, 1.0);
        let sheen_a = (if has_p0 { 0.90 } else if has_p1 { 0.55 } else { 0.26 }) * edge_fade * a;
        draw_specular_line(
            painter,
            pos2(sx, bar_rect.top() + s(1.2)),
            pos2(sx + sheen_span, bar_rect.top() + s(1.2)),
            if has_p0 { Color32::WHITE } else { bar_accent },
            sheen_a,
            s(1.8),
        );
    }

    // Delicate avionics corner reticle brackets
    draw_reticle_corners(
        painter,
        bar_rect.shrink(s(3.0)),
        s(6.5),
        color_with_alpha(bar_accent, (if has_p0 { 0.90 } else { 0.42 }) * a),
        s(1.2),
    );

    // 4. Zone geometry (sum = HUD_BAR_W = 520.0; give Zone A 116 px so sub-line + MIC badge breathe)
    let zone_a_rect = Rect::from_min_size(bar_rect.min, vec2(s(116.0), bar_rect.height()));
    let zone_b_rect = Rect::from_min_size(
        pos2(zone_a_rect.right(), bar_rect.top()),
        vec2(s(202.0), bar_rect.height()),
    );
    let zone_c_rect = Rect::from_min_size(
        pos2(zone_b_rect.right(), bar_rect.top()),
        vec2(bar_rect.right() - zone_b_rect.right(), bar_rect.height()),
    );

    let div_col = color_with_alpha(HUD_DIVIDER, 0.80 * a);
    for dx in [zone_a_rect.right(), zone_b_rect.right()] {
        painter.line_segment(
            [pos2(dx, bar_rect.top() + s(11.0)), pos2(dx, bar_rect.bottom() - s(11.0))],
            Stroke::new(s(1.0), div_col),
        );
    }

    // 5. Render Zones A / B / C
    let lang = cfg.general.language;
    draw_zone_a(
        painter,
        zone_a_rect,
        vm,
        lang,
        scale,
        a,
        base_op,
        mic_broadcast_active,
        mic_broadcast_ready,
        now_secs,
    );
    draw_zone_b(painter, zone_b_rect, vm, lang, scale, a, now_secs);
    draw_zone_c(painter, zone_c_rect, vm, lang, scale, a, now_secs);

    // 6. Render Zone D (unlocked drag toolbar OR animated capsule pill)
    if !hud_locked {
        let drag_resp = ui.interact(bar_rect, Id::new("hud_drag_area"), Sense::drag());
        if drag_resp.drag_started() {
            action = HudAction::DragStarted;
        } else if drag_resp.dragged() {
            action = HudAction::Dragging;
        } else if drag_resp.drag_stopped() {
            action = HudAction::DragEnded;
        }
        let bar_act = draw_unlock_toolbar(ui, pill_rect, lang, scale, a);
        if bar_act != HudAction::None {
            action = bar_act;
        }
    } else if unsupported_banner_active {
        draw_pill(
            painter,
            pill_rect,
            (0x3D, 0x0E, 0x13, 0xF0),
            AlertIconKind::Info,
            HUD_CRIMSON,
            tr(
                lang,
                "当前游戏版本暂未适配，请等待更新或导出诊断包反馈",
                "Game build unsupported — update or export diagnostics",
            ),
            0,
            false,
            false,
            Priority::P0Critical,
            scale,
            a,
            now_secs,
        );
    } else {
        draw_zone_d_pill(painter, pill_rect, vm, toast, scale, a, now_secs);
    }

    ui.allocate_rect(canvas_rect, Sense::hover());
    action
}

#[allow(clippy::too_many_arguments)]
fn draw_zone_a(
    painter: &Painter,
    rect: Rect,
    vm: &UiViewModel,
    lang: UiLanguage,
    scale: f32,
    alpha: f32,
    base_op: f32,
    mic_broadcast_active: bool,
    mic_broadcast_ready: bool,
    now_secs: f64,
) {
    let s = |v: f32| v * scale;
    let inner = rect.shrink2(vec2(s(8.0), s(9.0)));

    let (dot_color, role_text) = match &vm.attach_status {
        AttachStatus::Searching => (HUD_SLATE_DIM, tr(lang, "等待游戏", "WAIT")),
        AttachStatus::Attaching { .. } => (HUD_AMBER, tr(lang, "连接中", "SYNC")),
        AttachStatus::AccessDenied { .. } => (HUD_CRIMSON, tr(lang, "权限不足", "ADMIN")),
        AttachStatus::UnsupportedVersion { .. } => (HUD_CRIMSON, tr(lang, "未适配", "VER?")),
        AttachStatus::Disconnected { .. } => (HUD_AMBER, tr(lang, "已断开", "DISC")),
        AttachStatus::Replay { .. } => (HUD_REPLAY, role_label(vm.role, lang)),
        AttachStatus::Ready { .. } => (
            match vm.role {
                RoleMode::Pilot => HUD_EMERALD,
                RoleMode::Copilot => HUD_VIOLET,
                RoleMode::Standby => HUD_SLATE_DIM,
            },
            role_label(vm.role, lang),
        ),
    };

    painter.rect_filled(
        inner,
        CornerRadius::same(s(8.0).round() as u8),
        rgb_alpha(GLASS_ROLE_BG, (base_op * 0.85).clamp(0.0, 0.90)),
    );
    painter.rect_stroke(
        inner,
        CornerRadius::same(s(8.0).round() as u8),
        Stroke::new(s(0.9), color_with_alpha(dot_color, 0.28 * alpha)),
        egui::StrokeKind::Inside,
    );

    // Breathing radar beacon dot
    let dot_pos = pos2(inner.left() + s(11.0), inner.top() + s(15.0));
    let breathe = 0.5 + 0.5 * ((now_secs * 0.65 * std::f64::consts::TAU).sin() as f32);
    if matches!(vm.attach_status, AttachStatus::Ready { .. } | AttachStatus::Replay { .. }) {
        painter.circle_filled(
            dot_pos,
            s(3.6 + 2.8 * breathe),
            color_with_alpha(dot_color, (0.28 * (1.0 - breathe * 0.65)) * alpha),
        );
    }
    painter.circle_filled(dot_pos, s(3.4), color_with_alpha(dot_color, alpha));

    let role_font_size = if role_text.chars().count() >= 4 {
        s(10.8)
    } else {
        s(13.2)
    };
    let text_x = dot_pos.x + s(8.0);
    let max_text_right = if vm.muted {
        inner.right() - s(19.0)
    } else {
        inner.right() - s(5.0)
    };
    let text_clip = Rect::from_min_max(
        pos2(text_x, inner.top()),
        pos2(max_text_right.max(text_x), inner.bottom()),
    );
    painter.with_clip_rect(text_clip).text(
        pos2(text_x, inner.top() + s(15.0)),
        Align2::LEFT_CENTER,
        role_text,
        FontId::new(role_font_size, bold_family()),
        color_with_alpha(ui_palette::TEXT_PRIMARY, alpha),
    );

    if vm.muted {
        draw_speaker_icon(
            painter,
            pos2(inner.right() - s(9.5), inner.top() + s(15.0)),
            s(12.0),
            color_with_alpha(HUD_CRIMSON, alpha),
            true,
        );
    }

    // Bottom sub-line: session + tier or replay readout
    let sub_text = if let Some(rep) = &vm.replay {
        let pfx = tr(lang, "回放", "RPL");
        format!("{pfx} {:.1}x{}", rep.speed, if rep.paused { " ‖" } else { "" })
    } else {
        let tier_txt = tier_short(vm.guidance_tier, lang);
        match (vm.session, lang) {
            (SessionMode::Solo, UiLanguage::ZhCn) => format!("单人 · {tier_txt}"),
            (SessionMode::Multi, UiLanguage::ZhCn) => format!("多人{} · {tier_txt}", vm.crew_count),
            (SessionMode::Solo, UiLanguage::EnUs) => format!("SOLO · {tier_txt}"),
            (SessionMode::Multi, UiLanguage::EnUs) => format!("MULTI {} · {tier_txt}", vm.crew_count),
        }
    };
    let sub_color = if vm.replay.is_some() {
        HUD_REPLAY
    } else {
        ui_palette::TEXT_SECONDARY
    };
    let sub_right = if mic_broadcast_active {
        let badge_w = s(if lang.is_en() { 26.0 } else { 28.0 });
        let badge_col = if mic_broadcast_ready {
            HUD_EMERALD
        } else {
            HUD_AMBER
        };
        let badge_r = Rect::from_min_size(
            pos2(inner.right() - badge_w - s(4.0), inner.bottom() - s(17.5)),
            vec2(badge_w, s(12.5)),
        );
        painter.rect_filled(
            badge_r,
            CornerRadius::same(s(3.5).round() as u8),
            color_with_alpha(badge_col, 0.22 * alpha),
        );
        painter.rect_stroke(
            badge_r,
            CornerRadius::same(s(3.5).round() as u8),
            Stroke::new(s(0.8), color_with_alpha(badge_col, 0.72 * alpha)),
            egui::StrokeKind::Inside,
        );
        painter.text(
            badge_r.center(),
            Align2::CENTER_CENTER,
            tr(lang, "公麦", "MIC"),
            FontId::new(s(8.0), bold_family()),
            color_with_alpha(badge_col, alpha),
        );
        badge_r.left() - s(3.0)
    } else {
        inner.right() - s(4.0)
    };
    let sub_x = inner.left() + s(8.0);
    let sub_font = FontId::proportional(s(9.6));
    let sub_max_w = (sub_right - sub_x).max(0.0);
    let sub_shown = truncate_with_ellipsis(painter, &sub_text, &sub_font, sub_max_w);
    painter.text(
        pos2(sub_x, inner.bottom() - s(11.5)),
        Align2::LEFT_CENTER,
        sub_shown,
        sub_font,
        color_with_alpha(sub_color, 0.90 * alpha),
    );
}

fn draw_zone_b(
    painter: &Painter,
    rect: Rect,
    vm: &UiViewModel,
    lang: UiLanguage,
    scale: f32,
    alpha: f32,
    now_secs: f64,
) {
    let s = |v: f32| v * scale;
    let x0 = rect.left() + s(10.0);
    let top_y = rect.top() + s(19.5);
    let bot_y = rect.bottom() - s(15.0);

    // Phase badge pinned cleanly at top-right of Zone B
    let phase_color = match vm.phase {
        FlightPhase::Lobby => HUD_SLATE_DIM,
        FlightPhase::Boarding => HUD_AMBER,
        FlightPhase::Takeoff => HUD_CYAN,
        FlightPhase::Cruise => HUD_EMERALD,
        FlightPhase::Approach => HUD_AMBER,
        FlightPhase::Landed => HUD_EMERALD,
        FlightPhase::Results => HUD_VIOLET,
        FlightPhase::GameOver => HUD_CRIMSON,
    };
    let phase_txt = phase_label(vm.phase, lang);
    let badge_w = if lang.is_en() { s(40.0) } else { s(32.0) };
    let badge_rect = Rect::from_min_size(
        pos2(rect.right() - badge_w - s(9.0), top_y - s(8.5)),
        vec2(badge_w, s(17.0)),
    );
    painter.rect_filled(
        badge_rect,
        CornerRadius::same(s(4.5).round() as u8),
        color_with_alpha(phase_color, 0.16 * alpha),
    );
    painter.rect_stroke(
        badge_rect,
        CornerRadius::same(s(4.5).round() as u8),
        Stroke::new(s(0.9), color_with_alpha(phase_color, 0.45 * alpha)),
        egui::StrokeKind::Inside,
    );
    painter.text(
        badge_rect.center(),
        Align2::CENTER_CENTER,
        phase_txt,
        FontId::proportional(if lang.is_en() { s(8.6) } else { s(9.5) }),
        color_with_alpha(phase_color, alpha),
    );

    // Upper primary navigation focal readout
    match vm.phase {
        FlightPhase::Takeoff | FlightPhase::Cruise | FlightPhase::Approach => {
            let (dist_str, unit_str) = match vm.nav.rem_km {
                Some(km) if km < 1.0 => (format!("{:.0}", (km * 1000.0).max(0.0)), "m"),
                Some(km) => (format!("{km:.1}"), "km"),
                None => ("--".to_string(), "km"),
            };
            let galley = painter.layout_no_wrap(
                dist_str,
                FontId::new(s(22.0), digits_family()),
                color_with_alpha(ui_palette::TEXT_PRIMARY, alpha),
            );
            let dist_w = galley.size().x;
            painter.galley(
                pos2(x0, top_y - galley.size().y * 0.52),
                galley,
                color_with_alpha(ui_palette::TEXT_PRIMARY, alpha),
            );
            painter.text(
                pos2(x0 + dist_w + s(2.5), top_y + s(3.5)),
                Align2::LEFT_CENTER,
                unit_str,
                FontId::proportional(s(10.0)),
                color_with_alpha(HUD_SLATE_DIM, alpha),
            );

            // Compact ETA + optional HDG tag clipped cleanly left of the phase badge
            let eta_x = (x0 + dist_w + s(24.0)).max(x0 + s(72.0));
            let eta_clip = Rect::from_min_max(
                pos2(eta_x, rect.top()),
                pos2((rect.right() - s(52.0)).max(eta_x), rect.bottom()),
            );
            let eta_painter = painter.with_clip_rect(eta_clip);
            let eta_text = match vm.nav.eta_sec {
                Some(sec) => format!("{:02}:{:02}", sec / 60, sec % 60),
                None => "--:--".to_string(),
            };
            eta_painter.text(
                pos2(eta_x, top_y - s(3.5)),
                Align2::LEFT_CENTER,
                format!("ETA {eta_text}"),
                FontId::new(s(11.0), digits_family()),
                color_with_alpha(HUD_CYAN, 0.95 * alpha),
            );
            if let Some(hdg) = vm.nav.heading_deg {
                let hdg_norm = ((hdg.round() as i32) % 360 + 360) % 360;
                eta_painter.text(
                    pos2(eta_x, top_y + s(8.5)),
                    Align2::LEFT_CENTER,
                    format!("HDG {hdg_norm:03}°"),
                    FontId::new(s(8.4), digits_family()),
                    color_with_alpha(HUD_SLATE_DIM, 0.90 * alpha),
                );
            }
        }
        FlightPhase::Boarding => {
            let pax_seated = vm.telemetry.and_then(|t| t.pax_seated);
            let pax_unb = vm.telemetry.and_then(|t| t.pax_unbuckled).unwrap_or(0);
            let pax_label = pax_seated
                .map(|n| {
                    if lang.is_en() {
                        format!("PAX {n}")
                    } else {
                        format!("登机 {n} 人")
                    }
                })
                .unwrap_or_else(|| tr(lang, "登机准备中", "BOARDING").to_string());
            let pg = painter.layout_no_wrap(
                pax_label,
                FontId::new(s(15.0), bold_family()),
                color_with_alpha(ui_palette::TEXT_PRIMARY, alpha),
            );
            let pax_w = pg.size().x;
            painter.galley(
                pos2(x0, top_y - pg.size().y * 0.5),
                pg,
                color_with_alpha(ui_palette::TEXT_PRIMARY, alpha),
            );
            if pax_unb > 0 {
                let unb_x = x0 + pax_w + s(8.0);
                let unb_clip = Rect::from_min_max(
                    pos2(unb_x, rect.top()),
                    pos2((badge_rect.left() - s(4.0)).max(unb_x), rect.bottom()),
                );
                let unb_txt = if lang.is_en() {
                    format!("UNBELT {pax_unb}")
                } else {
                    format!("未系带 {pax_unb}")
                };
                painter.with_clip_rect(unb_clip).text(
                    pos2(unb_x, top_y + s(1.0)),
                    Align2::LEFT_CENTER,
                    unb_txt,
                    FontId::proportional(s(10.0)),
                    color_with_alpha(HUD_AMBER, alpha),
                );
            }
        }
        FlightPhase::Landed | FlightPhase::Results => {
            let clip = Rect::from_min_max(
                pos2(x0, rect.top()),
                pos2((badge_rect.left() - s(4.0)).max(x0), rect.bottom()),
            );
            painter.with_clip_rect(clip).text(
                pos2(x0, top_y),
                Align2::LEFT_CENTER,
                tr(lang, "已到达 · 本航段完成", "ARRIVED"),
                FontId::new(s(13.0), bold_family()),
                color_with_alpha(HUD_EMERALD, alpha),
            );
        }
        FlightPhase::GameOver => {
            let clip = Rect::from_min_max(
                pos2(x0, rect.top()),
                pos2((badge_rect.left() - s(4.0)).max(x0), rect.bottom()),
            );
            painter.with_clip_rect(clip).text(
                pos2(x0, top_y),
                Align2::LEFT_CENTER,
                tr(lang, "本航段已终止", "FLIGHT ENDED"),
                FontId::new(s(13.0), bold_family()),
                color_with_alpha(HUD_CRIMSON, alpha),
            );
        }
        FlightPhase::Lobby => {
            let msg = match vm.attach_status {
                AttachStatus::Searching => tr(lang, "等待游戏启动…", "WAIT FOR GAME…"),
                _ => tr(lang, "等待入座驾驶舱", "SEAT IN COCKPIT"),
            };
            let clip = Rect::from_min_max(
                pos2(x0, rect.top()),
                pos2((badge_rect.left() - s(4.0)).max(x0), rect.bottom()),
            );
            painter.with_clip_rect(clip).text(
                pos2(x0, top_y),
                Align2::LEFT_CENTER,
                msg,
                FontId::new(s(12.2), bold_family()),
                color_with_alpha(ui_palette::TEXT_SECONDARY, alpha),
            );
        }
    }

    // Lower guidance ribbon: Threat radar > Off-route wave chevrons > Weather / On-course
    if let Some(threat) = vm.nav.threat {
        let dir_str = if threat.rel_bearing_deg < -10.0 {
            if lang.is_en() {
                format!("L {:.0}°", -threat.rel_bearing_deg)
            } else {
                format!("左 {:.0}°", -threat.rel_bearing_deg)
            }
        } else if threat.rel_bearing_deg > 10.0 {
            if lang.is_en() {
                format!("R {:.0}°", threat.rel_bearing_deg)
            } else {
                format!("右 {:.0}°", threat.rel_bearing_deg)
            }
        } else {
            tr(lang, "正前", "AHD").to_string()
        };
        let kind_str = if matches!(threat.kind, ThreatKind::Birds) {
            tr(lang, "鸟群", "BIRD")
        } else {
            tr(lang, "威胁", "THRT")
        };
        let threat_col = if threat.dist_m < 220.0 { HUD_CRIMSON } else { HUD_AMBER };
        let pulse = 0.5 + 0.5 * (((now_secs * 3.0 * std::f64::consts::TAU).sin() as f32) * 0.5 + 0.5);
        let icon_pos = pos2(x0 + s(7.0), bot_y);
        painter.circle_filled(
            icon_pos,
            s(7.5 + 2.5 * pulse),
            color_with_alpha(threat_col, 0.22 * (1.0 - pulse * 0.5) * alpha),
        );
        draw_alert_icon(
            painter,
            icon_pos,
            s(12.0),
            if matches!(threat.kind, ThreatKind::Birds) {
                AlertIconKind::BirdThreat
            } else {
                AlertIconKind::UnknownThreat
            },
            color_with_alpha(threat_col, alpha),
        );
        let tip = if threat.closing_mps > 15.0 {
            format!("{dir_str} {kind_str} {:.0}m · {:+.0}m/s", threat.dist_m.max(0.0), threat.closing_mps)
        } else {
            format!("{dir_str} {kind_str} {:.0}m", threat.dist_m.max(0.0))
        };
        let bot_clip = Rect::from_min_max(
            pos2(x0 + s(19.0), rect.top()),
            pos2(rect.right() - s(6.0), rect.bottom()),
        );
        painter.with_clip_rect(bot_clip).text(
            pos2(x0 + s(19.0), bot_y),
            Align2::LEFT_CENTER,
            tip,
            FontId::proportional(s(10.6)),
            color_with_alpha(threat_col, alpha),
        );
        return;
    }

    match (vm.nav.turn_severity, vm.nav.turn_direction) {
        (OffRouteSeverity::Moderate | OffRouteSeverity::Severe, Some(TurnDirection::Left)) => {
            let color = if vm.nav.turn_severity == OffRouteSeverity::Severe {
                HUD_CRIMSON
            } else {
                HUD_AMBER
            };
            draw_wave_chevrons(painter, pos2(x0 + s(13.0), bot_y), s(10.5), true, color, alpha, now_secs);
            let dev_center = pos2(rect.right() - s(24.0), bot_y);
            let txt_clip = Rect::from_min_max(
                pos2(x0 + s(30.0), rect.top()),
                pos2((dev_center.x - s(18.0)).max(x0 + s(30.0)), rect.bottom()),
            );
            let txt = if lang.is_en() {
                format!("TURN L · R {:.0}m", vm.nav.off_route_m)
            } else {
                format!("左转 · 偏右 {:.0}m", vm.nav.off_route_m)
            };
            painter.with_clip_rect(txt_clip).text(
                pos2(x0 + s(30.0), bot_y),
                Align2::LEFT_CENTER,
                txt,
                FontId::proportional(s(10.2)),
                color_with_alpha(color, alpha),
            );
            draw_dev_bar(painter, dev_center, s(28.0), -1.0, vm.nav.off_route_m, color, scale, alpha);
        }
        (OffRouteSeverity::Moderate | OffRouteSeverity::Severe, Some(TurnDirection::Right)) => {
            let color = if vm.nav.turn_severity == OffRouteSeverity::Severe {
                HUD_CRIMSON
            } else {
                HUD_AMBER
            };
            draw_wave_chevrons(painter, pos2(x0 + s(13.0), bot_y), s(10.5), false, color, alpha, now_secs);
            let dev_center = pos2(rect.right() - s(24.0), bot_y);
            let txt_clip = Rect::from_min_max(
                pos2(x0 + s(30.0), rect.top()),
                pos2((dev_center.x - s(18.0)).max(x0 + s(30.0)), rect.bottom()),
            );
            let txt = if lang.is_en() {
                format!("TURN R · L {:.0}m", vm.nav.off_route_m)
            } else {
                format!("右转 · 偏左 {:.0}m", vm.nav.off_route_m)
            };
            painter.with_clip_rect(txt_clip).text(
                pos2(x0 + s(30.0), bot_y),
                Align2::LEFT_CENTER,
                txt,
                FontId::proportional(s(10.2)),
                color_with_alpha(color, alpha),
            );
            draw_dev_bar(painter, dev_center, s(28.0), 1.0, vm.nav.off_route_m, color, scale, alpha);
        }
        (OffRouteSeverity::Moderate | OffRouteSeverity::Severe, Some(TurnDirection::Unknown)) => {
            let color = if vm.nav.turn_severity == OffRouteSeverity::Severe {
                HUD_CRIMSON
            } else {
                HUD_AMBER
            };
            painter.circle_filled(pos2(x0 + s(5.0), bot_y), s(3.2), color_with_alpha(color, alpha));
            let txt = if lang.is_en() {
                format!("OFF CRS {:.0}m", vm.nav.off_route_m)
            } else {
                format!("偏离航线 {:.0}m", vm.nav.off_route_m)
            };
            painter.text(
                pos2(x0 + s(14.0), bot_y),
                Align2::LEFT_CENTER,
                txt,
                FontId::proportional(s(10.4)),
                color_with_alpha(color, alpha),
            );
        }
        (OffRouteSeverity::Slight, _) => {
            painter.rect_filled(
                Rect::from_center_size(pos2(x0 + s(5.0), bot_y), vec2(s(8.0), s(2.5))),
                CornerRadius::same(1),
                color_with_alpha(HUD_CYAN, alpha),
            );
            let txt = if lang.is_en() {
                format!("SLIGHT {:.0}m", vm.nav.off_route_m)
            } else {
                format!("轻微偏距 {:.0}m", vm.nav.off_route_m)
            };
            painter.text(
                pos2(x0 + s(14.0), bot_y),
                Align2::LEFT_CENTER,
                txt,
                FontId::proportional(s(10.2)),
                color_with_alpha(ui_palette::TEXT_SECONDARY, alpha),
            );
        }
        _ => {
            painter.rect_filled(
                Rect::from_center_size(pos2(x0 + s(5.0), bot_y), vec2(s(8.0), s(2.5))),
                CornerRadius::same(1),
                color_with_alpha(HUD_EMERALD, alpha),
            );
            let txt = if vm.nav.off_route_m > 30.0 {
                if lang.is_en() {
                    format!("ON CRS · {:.0}m", vm.nav.off_route_m)
                } else {
                    format!("航向稳定 · 偏距 {:.0}m", vm.nav.off_route_m)
                }
            } else {
                tr(lang, "航向稳定", "ON CRS").to_string()
            };
        let has_weather_chip = matches!(
            vm.nav.turn_severity,
            OffRouteSeverity::OnCourse | OffRouteSeverity::Slight
        ) && vm.nav.weather.is_some_and(|w| w != WeatherKind::Clear);
        let bot_clip_right = if has_weather_chip {
            rect.right() - badge_w - s(13.0)
        } else {
            rect.right() - s(6.0)
        };
        let bot_clip = Rect::from_min_max(
            pos2(x0 + s(12.0), rect.top()),
            pos2(bot_clip_right.max(x0 + s(12.0)), rect.bottom()),
        );
        painter.with_clip_rect(bot_clip).text(
            pos2(x0 + s(14.0), bot_y),
            Align2::LEFT_CENTER,
            txt,
            FontId::proportional(s(10.4)),
            color_with_alpha(HUD_EMERALD, 0.92 * alpha),
        );
        }
    }

    // Compact weather chip pinned at bottom-right of Zone B when non-Clear and no off-route bar
    if matches!(vm.nav.turn_severity, OffRouteSeverity::OnCourse | OffRouteSeverity::Slight) {
        if let Some(w) = vm.nav.weather {
            let w_info = match w {
                WeatherKind::Clear => None,
                WeatherKind::Turbulence => Some((tr(lang, "湍流", "TURB"), HUD_AMBER)),
                WeatherKind::Storm => Some((tr(lang, "雷暴", "STRM"), HUD_CRIMSON)),
                WeatherKind::Ice => Some((tr(lang, "结冰", "ICE"), HUD_CYAN)),
                WeatherKind::AirPockets => Some((tr(lang, "气穴", "AIR"), HUD_VIOLET)),
            };
            if let Some((wl, wc)) = w_info {
                let wr = Rect::from_min_size(
                    pos2(rect.right() - badge_w - s(9.0), bot_y - s(7.5)),
                    vec2(badge_w, s(15.0)),
                );
                painter.rect_filled(wr, CornerRadius::same(s(3.5).round() as u8), color_with_alpha(wc, 0.16 * alpha));
                painter.rect_stroke(wr, CornerRadius::same(s(3.5).round() as u8), Stroke::new(s(0.8), color_with_alpha(wc, 0.45 * alpha)), egui::StrokeKind::Inside);
                painter.text(wr.center(), Align2::CENTER_CENTER, wl, FontId::proportional(s(8.6)), color_with_alpha(wc, alpha));
            }
        }
    }
}

fn draw_zone_c(
    painter: &Painter,
    rect: Rect,
    vm: &UiViewModel,
    lang: UiLanguage,
    scale: f32,
    alpha: f32,
    now_secs: f64,
) {
    let s = |v: f32| v * scale;
    let x0 = rect.left() + s(9.0);
    let top_y = rect.top() + s(20.5);
    let bot_y = rect.bottom() - s(16.5);
    let dot_gap = if lang.is_en() { s(1.8) } else { s(2.0) };
    let dot_widths: [f32; 5] = if lang.is_en() {
        [s(24.5), s(23.0), s(24.5), s(24.0), s(17.0)]
    } else {
        [s(16.5); 5]
    };
    let dots_total_w = dot_widths.iter().sum::<f32>() + dot_gap * 4.0;
    let dots_start_x = rect.right() - s(8.0) - dots_total_w;

    if let Some(tel) = vm.telemetry {
        let lbl_font = FontId::new(s(8.6), digits_family());
        let val_font = FontId::new(s(11.2), digits_family());

        draw_tel_pair(painter, pos2(x0, top_y), "H", &format!("{:.0}", tel.alt_m), &lbl_font, &val_font, ui_palette::TEXT_PRIMARY, s, alpha);
        draw_tel_pair(painter, pos2(x0 + s(54.0), top_y), "S", &format!("{:.0}", tel.speed_mps * tj_core::MPS_TO_KMH), &lbl_font, &val_font, ui_palette::TEXT_PRIMARY, s, alpha);

        let vs_color = if vm.phase == FlightPhase::Approach {
            if tel.vs_mps <= -7.0 {
                HUD_CRIMSON
            } else if tel.vs_mps < -2.2 {
                HUD_AMBER
            } else {
                HUD_EMERALD
            }
        } else {
            ui_palette::TEXT_PRIMARY
        };
        draw_tel_pair(
            painter,
            pos2(x0 + s(106.0), top_y),
            "VS",
            &format!("{:+.1}", tel.vs_mps),
            &lbl_font,
            &val_font,
            vs_color,
            s,
            alpha,
        );

        // Lower left: compact Fuel bar + Hull readout (with red strobe on active hull bleed)
        let small_df = FontId::new(if lang.is_en() { s(7.6) } else { s(8.8) }, digits_family());
        let fuel_col = if tel.fuel_pct < 15 {
            HUD_CRIMSON
        } else if tel.fuel_pct < 25 {
            HUD_AMBER
        } else {
            HUD_EMERALD
        };
        let fuel_txt = if lang.is_en() {
            format!("F{}%", tel.fuel_pct)
        } else {
            format!("油{}%", tel.fuel_pct)
        };
        let fg = painter.layout_no_wrap(fuel_txt, small_df.clone(), color_with_alpha(fuel_col, alpha));
        let fw = fg.size().x;
        let fh = fg.size().y;
        painter.galley(pos2(x0, bot_y - fh * 0.5 - s(3.0)), fg, color_with_alpha(fuel_col, alpha));

        let hull_flash = tel.hull_dropping && ((now_secs * 3.5).fract() < 0.5);
        let hull_col = if hull_flash || tel.hull_pct < 45 {
            HUD_CRIMSON
        } else if tel.hull_pct < 75 {
            HUD_AMBER
        } else {
            ui_palette::TEXT_SECONDARY
        };
        let hull_txt = if lang.is_en() {
            format!("H{}%", tel.hull_pct)
        } else {
            format!("机{}%", tel.hull_pct)
        };
        let hg = painter.layout_no_wrap(hull_txt, small_df, color_with_alpha(hull_col, alpha));
        let hw = hg.size().x;
        let hh = hg.size().y;
        let hull_x = (x0 + fw + s(if lang.is_en() { 4.5 } else { 7.0 })).min(dots_start_x - s(3.5) - hw);
        painter.galley(pos2(hull_x, bot_y - hh * 0.5 - s(3.0)), hg, color_with_alpha(hull_col, alpha));

        // Dual thin avionics micro-bars underneath fuel and hull labels
        let fbar_r = Rect::from_min_size(pos2(x0, bot_y + s(4.0)), vec2(fw.clamp(s(20.0), s(36.0)), s(2.6)));
        draw_mini_bar(painter, fbar_r, tel.fuel_pct as f32 / 100.0, fuel_col, alpha);
        let hbar_r = Rect::from_min_size(pos2(hull_x, bot_y + s(4.0)), vec2(hw.clamp(s(20.0), s(36.0)), s(2.6)));
        draw_mini_bar(painter, hbar_r, tel.hull_pct as f32 / 100.0, hull_col, alpha);
    } else {
        painter.text(
            pos2(x0, top_y),
            Align2::LEFT_CENTER,
            "H ---   S ---   VS ---",
            FontId::new(s(10.5), digits_family()),
            color_with_alpha(HUD_SLATE_DIM, alpha),
        );
        painter.text(
            pos2(x0, bot_y),
            Align2::LEFT_CENTER,
            tr(lang, "油--%   机--%", "FU--%  HL--%"),
            FontId::new(s(8.4), digits_family()),
            color_with_alpha(HUD_SLATE_DIM, alpha),
        );
    }

    // Lower right: sleek glass 5-pill checklist strip (ZH: 门 带 轮 襟 AP / EN: DOOR BELT GEAR FLAP AP)
    let dots: [(&str, ChecklistDotStatus); 5] = if lang.is_en() {
        [
            ("DOOR", vm.checklist.doors),
            ("BELT", vm.checklist.belts),
            ("GEAR", vm.checklist.gear),
            ("FLAP", vm.checklist.flaps),
            ("AP", vm.checklist.ap),
        ]
    } else {
        [
            ("门", vm.checklist.doors),
            ("带", vm.checklist.belts),
            ("轮", vm.checklist.gear),
            ("襟", vm.checklist.flaps),
            ("AP", vm.checklist.ap),
        ]
    };
    let mut cur_x = dots_start_x;
    for (i, (label, status)) in dots.iter().enumerate() {
        let dw = dot_widths[i];
        let dr = Rect::from_min_size(pos2(cur_x, bot_y - s(8.0)), vec2(dw, s(16.0)));
        cur_x += dw + dot_gap;
        let (bg, border, fg) = match status {
            ChecklistDotStatus::Ok => (
                color_with_alpha(HUD_EMERALD, 0.14 * alpha),
                color_with_alpha(HUD_EMERALD, 0.42 * alpha),
                color_with_alpha(HUD_EMERALD, alpha),
            ),
            ChecklistDotStatus::Warning => {
                let p = 0.65 + 0.35 * (((now_secs * 1.4 * std::f64::consts::TAU).sin() as f32) * 0.5 + 0.5);
                (
                    color_with_alpha(HUD_AMBER, 0.18 * p * alpha),
                    color_with_alpha(HUD_AMBER, 0.55 * p * alpha),
                    color_with_alpha(HUD_AMBER, alpha),
                )
            }
            ChecklistDotStatus::Critical => {
                let blink = if (now_secs * 3.0).fract() < 0.55 { 0.85 } else { 0.28 };
                (
                    color_with_alpha(HUD_CRIMSON, blink * alpha),
                    color_with_alpha(HUD_CRIMSON, alpha),
                    color_with_alpha(Color32::WHITE, alpha),
                )
            }
            ChecklistDotStatus::NotApplicable => (
                color_with_alpha(HUD_DIVIDER, 0.28 * alpha),
                color_with_alpha(HUD_DIVIDER, 0.55 * alpha),
                color_with_alpha(HUD_SLATE_DIM, 0.80 * alpha),
            ),
        };
        let cr = CornerRadius::same(s(4.0).round() as u8);
        painter.rect_filled(dr, cr, bg);
        painter.rect_stroke(dr, cr, Stroke::new(s(0.8), border), egui::StrokeKind::Inside);
        let font = if lang.is_en() {
            FontId::new(s(7.0), digits_family())
        } else {
            FontId::proportional(s(8.8))
        };
        painter.text(dr.center(), Align2::CENTER_CENTER, *label, font, fg);
    }
}

fn draw_zone_d_pill(
    painter: &Painter,
    rect: Rect,
    vm: &UiViewModel,
    toast: Option<&ToastBanner>,
    scale: f32,
    alpha: f32,
    now_secs: f64,
) {
    if let Some(p0_lamp) = vm
        .active_alerts
        .iter()
        .find(|al| al.severity == Priority::P0Critical)
    {
        let extra = vm.active_alerts.len().saturating_sub(1) as u8;
        let (text, speaking) = if let Some(cap) = vm
            .caption_pill
            .as_ref()
            .filter(|c| c.priority == Priority::P0Critical)
        {
            (cap.text.as_str(), true)
        } else {
            (p0_lamp.label.as_str(), false)
        };
        draw_pill(
            painter,
            rect,
            (0x47, 0x0E, 0x13, 0xF2),
            p0_lamp.icon,
            HUD_CRIMSON,
            text,
            extra,
            speaking,
            false,
            Priority::P0Critical,
            scale,
            alpha,
            now_secs,
        );
        return;
    }

    // Show transient user-action Toasts (e.g. mic/mute toggle) above non-P0 lamps/captions so
    // hotkey feedback is never silently swallowed; P0 emergencies always remain strictly on top.
    if let Some(t) = toast {
        if Instant::now() < t.expires_at {
            draw_pill(
                painter,
                rect,
                (0x11, 0x1B, 0x2A, 0xEB),
                AlertIconKind::Info,
                HUD_CYAN,
                &t.text,
                0,
                false,
                true,
                Priority::P3Low,
                scale,
                alpha,
                now_secs,
            );
            return;
        }
    }

    // Keep active P1 warning lamps visible over routine P2/P3 captions.
    let has_p1_lamp = vm
        .active_alerts
        .iter()
        .any(|al| al.severity <= Priority::P1High);
    if let Some(cap) = vm
        .caption_pill
        .as_ref()
        .filter(|c| !has_p1_lamp || c.priority <= Priority::P1High)
    {
        let (bg, accent) = match cap.priority {
            Priority::P0Critical => ((0x47, 0x0E, 0x13, 0xF2), HUD_CRIMSON),
            Priority::P1High => ((0x3E, 0x20, 0x09, 0xEE), HUD_AMBER),
            Priority::P2Normal => ((0x0F, 0x1E, 0x33, 0xEC), HUD_CYAN),
            Priority::P3Low => ((0x13, 0x1A, 0x26, 0xE6), ui_palette::TEXT_SECONDARY),
        };
        draw_pill(
            painter,
            rect,
            bg,
            cap.icon,
            accent,
            &cap.text,
            cap.extra_active_count,
            true,
            false,
            cap.priority,
            scale,
            alpha,
            now_secs,
        );
        return;
    }

    if !vm.active_alerts.is_empty() {
        let idx = ((now_secs / 2.5) as usize) % vm.active_alerts.len();
        let lamp = &vm.active_alerts[idx];
        let (bg, accent) = match lamp.severity {
            Priority::P0Critical => ((0x47, 0x0E, 0x13, 0xF2), HUD_CRIMSON),
            Priority::P1High => ((0x3E, 0x20, 0x09, 0xEE), HUD_AMBER),
            Priority::P2Normal => ((0x0F, 0x1E, 0x33, 0xEC), HUD_CYAN),
            Priority::P3Low => ((0x13, 0x1A, 0x26, 0xE6), ui_palette::TEXT_SECONDARY),
        };
        draw_pill(
            painter,
            rect,
            bg,
            lamp.icon,
            accent,
            &lamp.label,
            vm.active_alerts.len().saturating_sub(1) as u8,
            false,
            false,
            lamp.severity,
            scale,
            alpha,
            now_secs,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_pill(
    painter: &Painter,
    rect: Rect,
    bg: (u8, u8, u8, u8),
    icon: AlertIconKind,
    accent: Color32,
    text: &str,
    extra_count: u8,
    speaking: bool,
    is_toast: bool,
    priority: Priority,
    scale: f32,
    alpha: f32,
    now_secs: f64,
) {
    let s = |v: f32| v * scale;
    let cr = CornerRadius::same(s(8.0).round() as u8);
    let bg_a = Color32::from_rgba_unmultiplied(bg.0, bg.1, bg.2, (bg.3 as f32 * alpha).round() as u8);

    // P0 outer pulse halo
    let is_p0 = priority == Priority::P0Critical;
    let is_p1 = priority == Priority::P1High;
    if is_p0 {
        let pulse = 0.4 + 0.6 * (((now_secs * 2.4 * std::f64::consts::TAU).sin() as f32) * 0.5 + 0.5);
        painter.rect_stroke(
            rect.expand(s(1.2)),
            CornerRadius::same(s(9.0).round() as u8),
            Stroke::new(s(2.0), color_with_alpha(accent, 0.28 * pulse * alpha)),
            egui::StrokeKind::Outside,
        );
    }

    painter.rect_filled(rect, cr, bg_a);
    painter.rect_stroke(
        rect,
        cr,
        Stroke::new(s(1.0), color_with_alpha(accent, (if is_p0 { 0.78 } else if is_p1 { 0.58 } else { 0.40 }) * alpha)),
        egui::StrokeKind::Inside,
    );

    // Crisp left priority bar
    let bar = Rect::from_min_size(
        pos2(rect.left() + s(4.0), rect.top() + s(6.0)),
        vec2(s(2.6), rect.height() - s(12.0)),
    );
    painter.rect_filled(bar, CornerRadius::same(2), color_with_alpha(accent, alpha));

    // P0 / P1 edge sweep highlight along bottom of pill
    if is_p0 || is_p1 {
        let period = if is_p0 { 1.1 } else { 2.0 };
        let t = (now_secs / period).fract() as f32;
        let span = rect.width() * 0.28;
        let sx = rect.left() + s(8.0) + (rect.width() - s(16.0) - span) * t;
        let fade = (t * std::f32::consts::PI).sin().clamp(0.0, 1.0);
        draw_specular_line(
            painter,
            pos2(sx, rect.bottom() - s(1.3)),
            pos2(sx + span, rect.bottom() - s(1.3)),
            if is_p0 { Color32::WHITE } else { accent },
            fade * (if is_p0 { 0.75 } else { 0.45 }) * alpha,
            s(1.5),
        );
    }

    // Icon inside soft circular badge
    let ic_center = pos2(rect.left() + s(20.0), rect.center().y);
    painter.circle_filled(ic_center, s(8.8), color_with_alpha(accent, 0.16 * alpha));
    draw_alert_icon(
        painter,
        ic_center,
        s(12.0),
        icon,
        color_with_alpha(if is_p0 { Color32::WHITE } else { accent }, alpha),
    );

    // Live 3-bar speaking waveform indicator when caption speech is active
    let mut text_x = rect.left() + s(35.0);
    if speaking {
        for i in 0..3 {
            let phase = now_secs * 9.0 + i as f64 * 1.45;
            let h = s(3.0 + 4.5 * ((phase.sin() as f32) * 0.5 + 0.5));
            let bx = text_x + i as f32 * s(3.6);
            let br = Rect::from_center_size(pos2(bx, rect.center().y), vec2(s(2.0), h * 2.0));
            painter.rect_filled(br, CornerRadius::same(1), color_with_alpha(accent, 0.85 * alpha));
        }
        text_x += s(14.0);
    }

    let text_right = if extra_count > 0 {
        rect.right() - s(56.0)
    } else if is_toast {
        rect.right() - s(12.0)
    } else {
        rect.right() - s(10.0)
    };
    let max_text_w = (text_right - text_x).max(0.0);
    let font = FontId::new(s(11.3), bold_family());
    let display_text = truncate_with_ellipsis(painter, text, &font, max_text_w);
    let clip = Rect::from_min_max(pos2(text_x, rect.top()), pos2(text_right.max(text_x), rect.bottom()));
    painter.with_clip_rect(clip).text(
        pos2(text_x, rect.center().y),
        Align2::LEFT_CENTER,
        display_text,
        font,
        color_with_alpha(ui_palette::TEXT_PRIMARY, alpha),
    );

    if extra_count > 0 {
        let badge_rect = Rect::from_min_size(
            pos2(rect.right() - s(50.0), rect.center().y - s(8.5)),
            vec2(s(42.0), s(17.0)),
        );
        painter.rect_filled(
            badge_rect,
            CornerRadius::same(s(4.5).round() as u8),
            color_with_alpha(accent, 0.22 * alpha),
        );
        painter.rect_stroke(
            badge_rect,
            CornerRadius::same(s(4.5).round() as u8),
            Stroke::new(s(0.8), color_with_alpha(accent, 0.50 * alpha)),
            egui::StrokeKind::Inside,
        );
        painter.text(
            badge_rect.center(),
            Align2::CENTER_CENTER,
            format!("+{extra_count}"),
            FontId::new(s(9.8), digits_family()),
            color_with_alpha(ui_palette::TEXT_PRIMARY, alpha),
        );
    }
}

// ---------------------------------------------------------------------------
// Micro-visual helpers
// ---------------------------------------------------------------------------

fn rgb_alpha(rgb: (u8, u8, u8), alpha_f32: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(rgb.0, rgb.1, rgb.2, (alpha_f32.clamp(0.0, 1.0) * 255.0).round() as u8)
}

fn paint_v_gradient(painter: &Painter, rect: Rect, top: Color32, bottom: Color32) {
    if rect.height() <= 0.5 {
        return;
    }
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(mesh));
}

fn draw_specular_line(painter: &Painter, a: egui::Pos2, b: egui::Pos2, color: Color32, peak_alpha: f32, thickness: f32) {
    if b.x <= a.x {
        return;
    }
    let mid_x = (a.x + b.x) * 0.5;
    let hh = thickness * 0.5;
    let c0 = color_with_alpha(color, 0.0);
    let c1 = color_with_alpha(color, peak_alpha);
    let mut mesh = Mesh::default();
    mesh.colored_vertex(pos2(a.x, a.y - hh), c0);
    mesh.colored_vertex(pos2(mid_x, a.y - hh), c1);
    mesh.colored_vertex(pos2(mid_x, a.y + hh), c1);
    mesh.colored_vertex(pos2(a.x, a.y + hh), c0);
    mesh.colored_vertex(pos2(b.x, b.y - hh), c0);
    mesh.colored_vertex(pos2(b.x, b.y + hh), c0);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    mesh.add_triangle(1, 4, 5);
    mesh.add_triangle(1, 5, 2);
    painter.add(Shape::mesh(mesh));
}

fn draw_reticle_corners(painter: &Painter, rect: Rect, len: f32, color: Color32, width: f32) {
    let st = Stroke::new(width, color);
    // Top-left
    painter.line_segment([rect.left_top(), pos2(rect.left() + len, rect.top())], st);
    painter.line_segment([rect.left_top(), pos2(rect.left(), rect.top() + len)], st);
    // Top-right
    painter.line_segment([rect.right_top(), pos2(rect.right() - len, rect.top())], st);
    painter.line_segment([rect.right_top(), pos2(rect.right(), rect.top() + len)], st);
    // Bottom-left
    painter.line_segment([rect.left_bottom(), pos2(rect.left() + len, rect.bottom())], st);
    painter.line_segment([rect.left_bottom(), pos2(rect.left(), rect.bottom() - len)], st);
    // Bottom-right
    painter.line_segment([rect.right_bottom(), pos2(rect.right() - len, rect.bottom())], st);
    painter.line_segment([rect.right_bottom(), pos2(rect.right(), rect.bottom() - len)], st);
}

/// 3-chevron cascading directional wave pointing left or right.
fn draw_wave_chevrons(
    painter: &Painter,
    center: egui::Pos2,
    size: f32,
    left: bool,
    color: Color32,
    alpha: f32,
    now_secs: f64,
) {
    let dir = if left { -1.0_f32 } else { 1.0_f32 };
    let st_w = (size * 0.16).max(1.4);
    for i in 0..3 {
        let wave = ((now_secs * 2.2 - i as f64 * 0.28).fract() * std::f64::consts::TAU).sin() as f32;
        let a = (0.30 + 0.70 * (wave * 0.5 + 0.5)) * alpha;
        let x_off = (i as f32 - 1.0) * size * 0.48 * dir;
        let tip = pos2(center.x + x_off + dir * size * 0.22, center.y);
        let top = pos2(center.x + x_off - dir * size * 0.16, center.y - size * 0.34);
        let bot = pos2(center.x + x_off - dir * size * 0.16, center.y + size * 0.34);
        painter.add(Shape::line(vec![top, tip, bot], Stroke::new(st_w, color_with_alpha(color, a))));
    }
}

/// Mini center-zero lateral deviation meter bar (`dir = -1` left turn needed / `+1` right turn).
#[allow(clippy::too_many_arguments)]
fn draw_dev_bar(
    painter: &Painter,
    center: egui::Pos2,
    width: f32,
    dir: f32,
    off_route_m: f32,
    color: Color32,
    scale: f32,
    alpha: f32,
) {
    let s = |v: f32| v * scale;
    let track = Rect::from_center_size(center, vec2(width, s(3.0)));
    let cr = CornerRadius::same(s(2.0).round() as u8);
    painter.rect_filled(track, cr, color_with_alpha(HUD_DIVIDER, 0.90 * alpha));
    let mag = (off_route_m / 600.0).clamp(0.18, 1.0) * (width * 0.5);
    let (x0, x1) = if dir < 0.0 {
        (center.x, center.x + mag)
    } else {
        (center.x - mag, center.x)
    };
    painter.rect_filled(
        Rect::from_min_max(pos2(x0, track.top()), pos2(x1, track.bottom())),
        cr,
        color_with_alpha(color, alpha),
    );
    painter.line_segment(
        [pos2(center.x, track.top() - s(1.5)), pos2(center.x, track.bottom() + s(1.5))],
        Stroke::new(s(1.0), color_with_alpha(ui_palette::TEXT_PRIMARY, 0.70 * alpha)),
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_tel_pair(
    painter: &Painter,
    pos: egui::Pos2,
    label: &str,
    value: &str,
    lbl_font: &FontId,
    val_font: &FontId,
    val_color: Color32,
    s: impl Fn(f32) -> f32,
    alpha: f32,
) {
    let lg = painter.layout_no_wrap(label.to_owned(), lbl_font.clone(), color_with_alpha(HUD_SLATE_DIM, alpha));
    let lw = lg.size().x;
    let lh = lg.size().y;
    painter.galley(pos2(pos.x, pos.y - lh * 0.45), lg, color_with_alpha(HUD_SLATE_DIM, alpha));
    painter.text(
        pos2(pos.x + lw + s(2.5), pos.y),
        Align2::LEFT_CENTER,
        value,
        val_font.clone(),
        color_with_alpha(val_color, alpha),
    );
}

fn draw_mini_bar(painter: &Painter, rect: Rect, frac: f32, color: Color32, alpha: f32) {
    painter.rect_filled(rect, CornerRadius::same(2), color_with_alpha(HUD_DIVIDER, 0.78 * alpha));
    let f = frac.clamp(0.0, 1.0);
    if f > 0.01 {
        painter.rect_filled(
            Rect::from_min_size(rect.min, vec2(rect.width() * f, rect.height())),
            CornerRadius::same(2),
            color_with_alpha(color, alpha),
        );
    }
}

const TRUNC_CACHE_CAP: usize = 8;

#[derive(Clone)]
struct TruncCacheEntry {
    text: String,
    max_width_bits: u32,
    font_size_bits: u32,
    is_bold: bool,
    value: String,
}

/// Last few `(text, max_width, font.size, is_bold)` → truncated-string results. A caption stays
/// unchanged for many frames (or seconds while speaking), so this hits on virtually every HUD frame.
static TRUNC_CACHE: Mutex<Vec<TruncCacheEntry>> = Mutex::new(Vec::new());

fn truncate_with_ellipsis(
    painter: &Painter,
    text: &str,
    font: &FontId,
    max_width: f32,
) -> String {
    if max_width <= 0.0 {
        return String::new();
    }
    let width_bits = max_width.to_bits();
    let font_bits = font.size.to_bits();
    let is_bold = font.family == bold_family();
    if let Ok(cache) = TRUNC_CACHE.lock() {
        if let Some(entry) = cache.iter().find(|e| {
            e.max_width_bits == width_bits
                && e.font_size_bits == font_bits
                && e.is_bold == is_bold
                && e.text == text
        }) {
            return entry.value.clone();
        }
    }

    let value = compute_truncated_with_ellipsis(painter, text, font, max_width);
    if let Ok(mut cache) = TRUNC_CACHE.lock() {
        if cache.len() >= TRUNC_CACHE_CAP {
            cache.remove(0);
        }
        cache.push(TruncCacheEntry {
            text: text.to_owned(),
            max_width_bits: width_bits,
            font_size_bits: font_bits,
            is_bold,
            value: value.clone(),
        });
    }
    value
}

/// Measures the full text once; if it overflows, binary-searches the longest prefix (on UTF-8
/// char boundaries) that fits together with the ellipsis — O(log n) layouts instead of O(n).
fn compute_truncated_with_ellipsis(
    painter: &Painter,
    text: &str,
    font: &FontId,
    max_width: f32,
) -> String {
    let measure = |s: &str| {
        painter
            .layout_no_wrap(s.to_owned(), font.clone(), Color32::WHITE)
            .size()
            .x
    };
    if measure(text) <= max_width {
        return text.to_owned();
    }
    let ellipsis = "…";
    let ell_w = measure(ellipsis);
    if ell_w >= max_width {
        return ellipsis.to_owned();
    }
    // boundaries[k] = byte offset just past the first k chars.
    let boundaries: Vec<usize> = text
        .char_indices()
        .map(|(i, _)| i)
        .chain(std::iter::once(text.len()))
        .collect();
    let total_chars = boundaries.len() - 1;
    let mut lo = 0usize;
    let mut hi = total_chars;
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if measure(&text[..boundaries[mid]]) + ell_w <= max_width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let mut out = String::with_capacity(boundaries[lo] + ellipsis.len());
    out.push_str(&text[..boundaries[lo]]);
    out.push_str(ellipsis);
    out
}

fn draw_unlock_toolbar(
    ui: &mut Ui,
    rect: Rect,
    lang: UiLanguage,
    scale: f32,
    alpha: f32,
) -> HudAction {
    let s = |v: f32| v * scale;
    let painter = ui.painter();
    painter.rect_filled(
        rect,
        CornerRadius::same(s(8.0).round() as u8),
        rgb_alpha(GLASS_TOP, 0.94 * alpha),
    );
    painter.rect_stroke(
        rect,
        CornerRadius::same(s(8.0).round() as u8),
        Stroke::new(s(1.0), color_with_alpha(HUD_CYAN, 0.85 * alpha)),
        egui::StrokeKind::Inside,
    );

    // Subtle drag-grip dots on left
    for row in 0..2 {
        for col in 0..2 {
            painter.circle_filled(
                pos2(
                    rect.left() + s(11.0) + col as f32 * s(3.8),
                    rect.center().y + (row as f32 - 0.5) * s(4.2),
                ),
                s(1.1),
                color_with_alpha(HUD_CYAN, 0.70 * alpha),
            );
        }
    }

    painter.text(
        pos2(rect.left() + s(24.0), rect.center().y),
        Align2::LEFT_CENTER,
        tr(lang, "拖动主条调整悬浮条位置", "Drag bar to move HUD"),
        FontId::proportional(s(10.8)),
        color_with_alpha(HUD_CYAN, alpha),
    );

    let reset_rect = Rect::from_min_size(
        pos2(rect.right() - s(166.0), rect.center().y - s(10.0)),
        vec2(s(76.0), s(20.0)),
    );
    let lock_rect = Rect::from_min_size(
        pos2(rect.right() - s(84.0), rect.center().y - s(10.0)),
        vec2(s(76.0), s(20.0)),
    );

    let reset_resp = ui.interact(reset_rect, Id::new("hud_reset_btn"), Sense::click());
    painter.rect_filled(
        reset_rect,
        CornerRadius::same(s(5.0).round() as u8),
        if reset_resp.hovered() {
            Color32::from_rgb(0x22, 0x2F, 0x45)
        } else {
            Color32::from_rgb(0x18, 0x22, 0x33)
        },
    );
    draw_crosshair_icon(
        painter,
        pos2(reset_rect.left() + s(12.0), reset_rect.center().y),
        s(11.0),
        ui_palette::TEXT_PRIMARY,
    );
    painter.text(
        pos2(reset_rect.left() + s(22.0), reset_rect.center().y),
        Align2::LEFT_CENTER,
        tr(lang, "居中复位", "Center"),
        FontId::proportional(s(10.0)),
        ui_palette::TEXT_PRIMARY,
    );

    let lock_resp = ui.interact(lock_rect, Id::new("hud_lock_btn"), Sense::click());
    painter.rect_filled(
        lock_rect,
        CornerRadius::same(s(5.0).round() as u8),
        if lock_resp.hovered() {
            Color32::from_rgb(0x12, 0x5E, 0x43)
        } else {
            Color32::from_rgb(0x0E, 0x47, 0x33)
        },
    );
    draw_lock_icon(
        painter,
        pos2(lock_rect.left() + s(12.0), lock_rect.center().y),
        s(11.0),
        HUD_EMERALD,
        true,
    );
    painter.text(
        pos2(lock_rect.left() + s(22.0), lock_rect.center().y),
        Align2::LEFT_CENTER,
        tr(lang, "完成锁定", "Lock"),
        FontId::proportional(s(10.0)),
        ui_palette::TEXT_PRIMARY,
    );

    if reset_resp.clicked() {
        HudAction::ResetPosition
    } else if lock_resp.clicked() {
        HudAction::LockNow
    } else {
        HudAction::None
    }
}

pub fn make_toast(text: impl Into<String>) -> ToastBanner {
    ToastBanner {
        text: text.into(),
        expires_at: Instant::now() + Duration::from_millis(2500),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hud_canvas_fits_bar_and_caption_pill() {
        let bar_bottom = HUD_MARGIN + HUD_BAR_H;
        let pill_top = bar_bottom + HUD_GAP;
        let pill_bottom = pill_top + HUD_PILL_H;
        assert!(
            pill_bottom < HUD_CANVAS_H,
            "caption pill bottom {pill_bottom} must stay inside canvas height {HUD_CANVAS_H}"
        );
        assert!(HUD_CANVAS_H - pill_bottom >= 8.0);
        let bar_right = HUD_MARGIN + HUD_BAR_W;
        assert!(bar_right <= HUD_CANVAS_W);
    }
}
