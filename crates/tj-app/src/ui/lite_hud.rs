//! Desktop "dynamic island" lite HUD renderer for mobile navigator mode.
//!
//! Renders a clean single-layer capsule horizontally centered at the top of the same
//! `HUD_CANVAS_W x HUD_CANVAS_H * scale` transparent Root HUD canvas used by
//! [`crate::ui::hud::render_hud`], so the renderer swaps cleanly without resizing the Win32
//! window (avoiding DWM flicker). The pill morphs smoothly between a `54x30` collapsed status
//! icon, a content-fitted single-row capsule (`320..=508 x 40`), and a two-row capsule
//! (`508 x 60`) for long messages, with a 2.5 s read-hold queue (P0 preempts immediately).

use std::collections::VecDeque;
use std::time::Instant;

use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, FontId, Id, Painter, Pos2, Rect, Sense, Shape,
    Stroke, Ui,
};
use tj_core::{
    AlertIconKind, OffRouteSeverity, Priority, ThreatKind, TurnDirection, UiLanguage, UiViewModel,
    UserConfig,
};

use crate::ui::fonts::{bold_family, digits_family};
use crate::ui::hud::{HudAction, ToastBanner, HUD_CANVAS_H, HUD_CANVAS_W};
use crate::ui::i18n::tr;
use crate::ui::icons::{draw_alert_icon, draw_dashed_rect, draw_lock_icon};
use crate::ui::theme::{color_with_alpha, ui_palette};

const COLLAPSED_W: f32 = 54.0;
const COLLAPSED_H: f32 = 30.0;
const EXPANDED_MIN_W: f32 = 320.0;
const EXPANDED_MAX_W: f32 = 508.0;
const EXPANDED_H_SINGLE: f32 = 40.0;
const EXPANDED_H_DOUBLE: f32 = 60.0;
const TOP_MARGIN: f32 = 8.0;

/// Expand animation duration (seconds).
const EXPAND_SECS: f32 = 0.200;
/// How long the pill stays open after all events and queued items clear (seconds).
const HOLD_SECS: f32 = 1.800;
/// Collapse animation duration after the hold expires (seconds).
const COLLAPSE_SECS: f32 = 0.280;
/// Minimum stable reading duration for non-P0 messages (seconds).
const MIN_READ_SECS: f32 = 2.500;
/// Maximum number of non-P0 messages buffered in the FIFO read-hold queue.
const MAX_QUEUED_MESSAGES: usize = 3;
/// Exponential smoothing speed for adaptive width/height morphing.
const SIZE_SMOOTH_RATE: f32 = 14.0;

// Clean single-layer obsidian-glass palette (zero degenerate outer halos or sheen overdraw).
const ISLAND_BG: (u8, u8, u8) = (0x0B, 0x11, 0x1B);
const ISLAND_BG_P0: (u8, u8, u8) = (0x26, 0x0B, 0x10);
const ISLAND_CYAN: Color32 = Color32::from_rgb(0x38, 0xBD, 0xF8);
const ISLAND_EMERALD: Color32 = Color32::from_rgb(0x34, 0xD3, 0x99);
const ISLAND_AMBER: Color32 = Color32::from_rgb(0xFB, 0xBF, 0x24);
const ISLAND_CRIMSON: Color32 = Color32::from_rgb(0xF8, 0x71, 0x71);
const ISLAND_SLATE_DIM: Color32 = Color32::from_rgb(0x85, 0x95, 0xAB);
const ISLAND_DIVIDER: Color32 = Color32::from_rgb(0x28, 0x35, 0x4A);

/// Phone-link state shown by the breathing connection micro-dot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LiteHudConnection {
    /// Waiting / standby, no phone paired yet (amber dot).
    #[default]
    Standby,
    /// Phone paired and heartbeating (green dot).
    Connected,
    /// Phone link lost; audio fell back to PC (amber dot).
    Fallback,
}

/// Logical message scheduled into the lite island read-hold queue.
#[derive(Debug, Clone, PartialEq)]
pub struct LiteHudMessage {
    pub signature: String,
    pub priority: Priority,
    pub accent: Color32,
    pub icon: AlertIconKind,
    pub turn: Option<TurnDirection>,
    pub text: String,
    /// Optional right-side priority badge (`P0`, `P0 +1`, `P1`, etc.).
    pub badge: Option<String>,
    pub pulsing: bool,
    pub is_live_turn: bool,
}

#[derive(Debug, Clone)]
struct DisplayedEntry {
    msg: LiteHudMessage,
    shown_at: Instant,
}

/// Expand/collapse animation, adaptive size smoothing, and 2.5 s read-hold queue state.
///
/// Timing:
/// - activity seen -> expand 0 -> 1 over 200 ms (ease-out cubic)
/// - non-P0 message -> held for at least 2.5 s (latest new message parked in `queued_next`)
/// - P0 message -> preempts immediately
/// - all events & queue gone -> hold last message for 1.8 s
/// - hold expired -> collapse 1 -> 0 over 280 ms (soft ease-out settle)
#[derive(Debug, Clone)]
pub struct LiteHudAnimState {
    /// Eased visual expansion, `0.0` (collapsed) ..= `1.0` (expanded).
    pub expand_t: f32,
    /// Wall-clock time of the last frame where activity was present.
    pub last_active_at: Option<Instant>,
    /// Smoothed expanded capsule width (unscaled logical px).
    pub expanded_w: f32,
    /// Smoothed expanded capsule height (unscaled logical px).
    pub expanded_h: f32,
    /// Linear (pre-easing) expansion progress in `0.0..=1.0`.
    expand_linear: f32,
    /// Previous tick instant, used to derive frame `dt`.
    last_tick_at: Option<Instant>,
    /// Previous size-smoothing instant.
    last_size_tick_at: Option<Instant>,
    /// Currently displayed message protected by the 2.5 s read-hold rule.
    displayed: Option<DisplayedEntry>,
    /// FIFO queue (up to 3) of waiting non-P0 messages while `displayed` is held.
    queued_next: VecDeque<LiteHudMessage>,
    /// Last displayed message kept visible during the 1.8 s hold & 280 ms collapse tail.
    last_rendered: Option<LiteHudMessage>,
}

impl Default for LiteHudAnimState {
    fn default() -> Self {
        Self::new()
    }
}

impl LiteHudAnimState {
    pub fn new() -> Self {
        Self {
            expand_t: 0.0,
            last_active_at: None,
            expanded_w: EXPANDED_MIN_W,
            expanded_h: EXPANDED_H_SINGLE,
            expand_linear: 0.0,
            last_tick_at: None,
            last_size_tick_at: None,
            displayed: None,
            queued_next: VecDeque::new(),
            last_rendered: None,
        }
    }

    /// Updates the read-hold queue and advances the expand/collapse animation.
    ///
    /// Returns `true` while active, queued, expanding, holding, or collapsing (caller keeps
    /// scheduling repaints); returns `false` once fully collapsed and idle.
    pub fn update_with_message(
        &mut self,
        incoming: Option<LiteHudMessage>,
        now: Instant,
    ) -> bool {
        match incoming {
            None => {
                if let Some(cur) = &self.displayed {
                    let elapsed = now.saturating_duration_since(cur.shown_at).as_secs_f32();
                    if elapsed >= MIN_READ_SECS {
                        if let Some(next) = self.queued_next.pop_front() {
                            self.last_rendered = Some(next.clone());
                            self.displayed = Some(DisplayedEntry {
                                msg: next,
                                shown_at: now,
                            });
                        } else {
                            self.displayed = None;
                        }
                    }
                } else if let Some(next) = self.queued_next.pop_front() {
                    self.last_rendered = Some(next.clone());
                    self.displayed = Some(DisplayedEntry {
                        msg: next,
                        shown_at: now,
                    });
                }
            }
            Some(msg) => {
                let mut replace_now = false;
                let mut in_place = false;
                let mut enqueue = false;
                let mut clear_queue = false;
                match &self.displayed {
                    None => {
                        replace_now = true;
                        clear_queue = true;
                    }
                    Some(cur) if msg.priority == Priority::P0Critical => {
                        if cur.msg.priority == Priority::P0Critical
                            && cur.msg.signature == msg.signature
                        {
                            in_place = true;
                        } else {
                            replace_now = true;
                            clear_queue = true;
                        }
                    }
                    Some(cur)
                        if !self.queued_next.is_empty()
                            && now.saturating_duration_since(cur.shown_at).as_secs_f32()
                                >= MIN_READ_SECS =>
                    {
                        replace_now = true;
                    }
                    Some(cur) if cur.msg.signature == msg.signature => {
                        in_place = true;
                    }
                    Some(cur)
                        if cur.msg.is_live_turn
                            && msg.is_live_turn
                            && cur.msg.priority == msg.priority =>
                    {
                        in_place = true;
                    }
                    Some(cur)
                        if now.saturating_duration_since(cur.shown_at).as_secs_f32()
                            >= MIN_READ_SECS =>
                    {
                        replace_now = true;
                    }
                    Some(_) => {
                        enqueue = true;
                    }
                }
                if replace_now {
                    if clear_queue {
                        self.queued_next.clear();
                        self.last_rendered = Some(msg.clone());
                        self.displayed = Some(DisplayedEntry {
                            msg,
                            shown_at: now,
                        });
                    } else if let Some(front) = self.queued_next.pop_front() {
                        // Promote FIFO head first, keeping the incoming message behind it if distinct.
                        if msg.signature != front.signature {
                            self.enqueue_unique(msg);
                        }
                        self.last_rendered = Some(front.clone());
                        self.displayed = Some(DisplayedEntry {
                            msg: front,
                            shown_at: now,
                        });
                    } else {
                        self.last_rendered = Some(msg.clone());
                        self.displayed = Some(DisplayedEntry {
                            msg,
                            shown_at: now,
                        });
                    }
                } else if in_place {
                    self.last_rendered = Some(msg.clone());
                    if let Some(cur) = &mut self.displayed {
                        cur.msg = msg;
                    }
                } else if enqueue {
                    self.enqueue_unique(msg);
                }
            }
        }

        let active = self.displayed.is_some() || !self.queued_next.is_empty();
        let keep_animating = self.update(active, now);
        if !keep_animating && !active {
            self.last_rendered = None;
            self.expanded_w = EXPANDED_MIN_W;
            self.expanded_h = EXPANDED_H_SINGLE;
            self.last_size_tick_at = None;
        }
        keep_animating
    }

    fn enqueue_unique(&mut self, msg: LiteHudMessage) {
        if let Some(existing) = self
            .queued_next
            .iter_mut()
            .find(|item| item.signature == msg.signature)
        {
            *existing = msg;
            return;
        }
        if self.queued_next.len() >= MAX_QUEUED_MESSAGES {
            self.queued_next.pop_front();
        }
        self.queued_next.push_back(msg);
    }

    /// Returns the message currently displayed (or held during collapse tail).
    pub fn current_message(&self) -> Option<&LiteHudMessage> {
        self.displayed
            .as_ref()
            .map(|d| &d.msg)
            .or(self.last_rendered.as_ref())
    }

    /// Number of waiting non-P0 messages behind the currently held one.
    pub fn queued_count(&self) -> usize {
        self.queued_next.len()
    }

    /// Whether a subsequent non-P0 message is waiting for the 2.5 s read-hold window to expire.
    #[cfg(test)]
    pub fn has_queued_next(&self) -> bool {
        !self.queued_next.is_empty()
    }

    /// Smoothly interpolates `expanded_w` and `expanded_h` toward the measured target size.
    pub fn smooth_target_size(&mut self, target_w: f32, target_h: f32, now: Instant) {
        let tw = target_w.clamp(EXPANDED_MIN_W, EXPANDED_MAX_W);
        let th = target_h.clamp(EXPANDED_H_SINGLE, EXPANDED_H_DOUBLE);
        let dt = self
            .last_size_tick_at
            .map(|prev| now.saturating_duration_since(prev).as_secs_f32().clamp(0.0, 0.1))
            .unwrap_or(0.0);
        self.last_size_tick_at = Some(now);
        if dt <= 0.0 {
            self.expanded_w = tw;
            self.expanded_h = th;
            return;
        }
        let k = 1.0 - (-dt * SIZE_SMOOTH_RATE).exp();
        self.expanded_w = lerp(self.expanded_w, tw, k);
        self.expanded_h = lerp(self.expanded_h, th, k);
    }

    /// Advances the expand/collapse animation using the frame instant `now`.
    ///
    /// Returns `true` while the pill is active, expanding, holding, or collapsing (the caller
    /// should keep scheduling repaints); returns `false` once fully collapsed and idle.
    pub fn update(&mut self, active: bool, now: Instant) -> bool {
        let dt = self
            .last_tick_at
            .map(|prev| now.saturating_duration_since(prev).as_secs_f32())
            .unwrap_or(0.0);
        self.last_tick_at = Some(now);

        let mut collapsing_progress: Option<f32> = None;
        if active {
            if self.last_active_at.is_none() {
                self.expand_linear = 0.0;
            } else if self.expand_linear < 1.0 {
                self.expand_linear = (self.expand_linear + dt / EXPAND_SECS).min(1.0);
            }
            self.last_active_at = Some(now);
        } else if let Some(last) = self.last_active_at {
            let since = now.saturating_duration_since(last).as_secs_f32();
            if since < HOLD_SECS {
                if self.expand_linear < 1.0 {
                    self.expand_linear = (self.expand_linear + dt / EXPAND_SECS).min(1.0);
                }
            } else {
                let p = ((since - HOLD_SECS) / COLLAPSE_SECS).clamp(0.0, 1.0);
                collapsing_progress = Some(p);
                self.expand_linear = 1.0 - p;
                if p >= 1.0 - 1e-5 {
                    self.expand_linear = 0.0;
                    self.last_active_at = None;
                    collapsing_progress = None;
                }
            }
        } else {
            self.expand_linear = 0.0;
        }

        self.expand_t = match collapsing_progress {
            Some(p) => 1.0 - ease_out_cubic(p),
            None => ease_out_cubic(self.expand_linear),
        };
        active || self.expand_t > 0.0
    }
}

/// Safe corner radius strictly below `pill_h * 0.45` to avoid degenerate full-radius corners
/// on transparent egui/DWM OpenGL windows.
pub fn safe_corner_radius(pill_h: f32) -> u8 {
    let raw = (pill_h * 0.40).clamp(8.0, 15.0).round();
    let max_safe = (pill_h * 0.44).floor().max(1.0);
    raw.min(max_safe) as u8
}

/// Pure target-layout sizing helper (unscaled logical px).
/// Returns `(target_w, target_h, use_two_lines)`.
pub fn compute_target_layout(
    single_line_text_w: f32,
    left_overhead: f32,
    right_overhead: f32,
) -> (f32, f32, bool) {
    let max_single_text_w = (EXPANDED_MAX_W - left_overhead - right_overhead).max(1.0);
    if single_line_text_w <= max_single_text_w {
        let target_w = (left_overhead + single_line_text_w + right_overhead)
            .clamp(EXPANDED_MIN_W, EXPANDED_MAX_W);
        (target_w, EXPANDED_H_SINGLE, false)
    } else {
        (EXPANDED_MAX_W, EXPANDED_H_DOUBLE, true)
    }
}

/// Pure predicate deciding whether the lite HUD should be in its expanded state.
///
/// Expands for P0/P1 active alerts, any active caption, off-route turn guidance, or a threat.
#[cfg(test)]
pub fn should_expand_lite_hud(vm: &UiViewModel, has_active_caption: bool) -> bool {
    if has_active_caption {
        return true;
    }
    if vm
        .active_alerts
        .iter()
        .any(|al| matches!(al.severity, Priority::P0Critical | Priority::P1High))
    {
        return true;
    }
    let off_route_turn =
        vm.nav.turn_direction.is_some() && vm.nav.turn_severity != OffRouteSeverity::OnCourse;
    off_route_turn || vm.nav.threat.is_some()
}

/// Returns the active toast to render in the lite HUD when unexpired and not preempted by a
/// currently displayed P0 emergency alert (matching `hud.rs`).
fn active_toast_override<'a>(
    toast: Option<&'a ToastBanner>,
    base_msg: Option<&LiteHudMessage>,
    now: Instant,
) -> Option<&'a ToastBanner> {
    let t = toast.filter(|t| now < t.expires_at)?;
    let p0_active = base_msg.is_some_and(|m| m.priority == Priority::P0Critical);
    (!p0_active).then_some(t)
}

fn toast_message(toast: &ToastBanner) -> LiteHudMessage {
    LiteHudMessage {
        signature: "toast".to_string(),
        priority: Priority::P3Low,
        accent: ISLAND_CYAN,
        icon: AlertIconKind::Info,
        turn: None,
        text: toast.text.clone(),
        badge: None,
        pulsing: false,
        is_live_turn: false,
    }
}

/// Renders the dynamic-island pill onto the shared `540 x 116 * scale` transparent Root HUD
/// canvas, centered horizontally at the top.
#[allow(clippy::too_many_arguments)]
pub fn render_lite_hud(
    ui: &mut Ui,
    vm: &UiViewModel,
    cfg: &UserConfig,
    anim: &mut LiteHudAnimState,
    connection: LiteHudConnection,
    alpha: f32,
    hud_locked: bool,
    toast: Option<&ToastBanner>,
    now_secs: f64,
    now: Instant,
) -> HudAction {
    let scale = cfg.hud.scale.clamp(0.80, 1.40);
    let s = |v: f32| v * scale;
    let a = alpha.clamp(0.0, 1.0);
    let base_op = cfg.hud.opacity.clamp(0.35, 1.0) * a;
    let lang = cfg.general.language;

    let painter = ui.painter();

    // Resolve active/held display content and measure ideal expanded size before painting.
    // Transient desktop toasts override non-P0 states so hotkey and startup errors stay visible;
    // P0 emergencies remain strictly above toast (matching `hud.rs`).
    let base_msg = anim.current_message().cloned();
    let toast_override = active_toast_override(toast, base_msg.as_ref(), now);
    let is_toast = toast_override.is_some();
    let t = if is_toast {
        1.0
    } else {
        anim.expand_t.clamp(0.0, 1.0)
    };
    let active_msg = if let Some(toast) = toast_override {
        toast_message(toast)
    } else {
        base_msg.unwrap_or_else(|| standby_message(lang, connection))
    };
    let queued_count = anim.queued_count();
    let has_queued = !is_toast && queued_count > 0;

    let unscaled_text_font = FontId::new(12.0, bold_family());
    let text_font = FontId::new(s(12.0), bold_family());
    let dist_txt = format_remaining(vm.nav.rem_km);
    let dist_font = FontId::new(s(12.2), digits_family());
    let unscaled_dist_font = FontId::new(12.2, digits_family());
    let badge_font = FontId::new(s(10.5), digits_family());
    let unscaled_badge_font = FontId::new(10.5, digits_family());
    let queue_font = FontId::new(s(9.5), digits_family());

    let left_overhead = if active_msg.turn.is_some() { 52.0 } else { 40.0 };
    let queue_extra_w = if has_queued { 30.0 } else { 0.0 };
    let right_overhead = if is_toast {
        14.0
    } else if let Some(ref btxt) = active_msg.badge {
        let bw = (painter
            .layout_no_wrap(btxt.clone(), unscaled_badge_font.clone(), Color32::WHITE)
            .size()
            .x
            + 12.0)
            .max(30.0);
        10.0 + bw + 8.0 + queue_extra_w
    } else {
        let dw = painter
            .layout_no_wrap(dist_txt.clone(), unscaled_dist_font, Color32::WHITE)
            .size()
            .x;
        12.0 + dw + 8.0 + queue_extra_w
    };
    let single_text_w = painter
        .layout_no_wrap(active_msg.text.clone(), unscaled_text_font, Color32::WHITE)
        .size()
        .x;
    let (target_w, target_h, use_two_lines) =
        compute_target_layout(single_text_w, left_overhead, right_overhead);
    let (pill_w, pill_h) = if is_toast {
        (s(target_w), s(target_h))
    } else {
        if t > 0.001 {
            anim.smooth_target_size(target_w, target_h, now);
        }
        (
            s(lerp(COLLAPSED_W, anim.expanded_w, t)),
            s(lerp(COLLAPSED_H, anim.expanded_h, t)),
        )
    };

    let origin = ui.min_rect().min;
    let canvas_rect = Rect::from_min_size(origin, vec2(s(HUD_CANVAS_W), s(HUD_CANVAS_H)));
    let pill_rect = Rect::from_min_size(
        pos2(
            origin.x + (s(HUD_CANVAS_W) - pill_w) * 0.5,
            origin.y + s(TOP_MARGIN),
        ),
        vec2(pill_w, pill_h),
    );
    let corner = CornerRadius::same(safe_corner_radius(pill_h));

    let has_p0 = active_msg.priority == Priority::P0Critical;
    let has_p1 = active_msg.priority == Priority::P1High;
    let p0_pulse =
        0.45 + 0.55 * (((now_secs * 2.4 * std::f64::consts::TAU).sin() as f32) * 0.5 + 0.5);
    let p1_pulse =
        0.50 + 0.50 * (((now_secs * 1.1 * std::f64::consts::TAU).sin() as f32) * 0.5 + 0.5);

    // 1. Clean single-layer capsule fill (no inner overdraw, no sheen clip, no outer halo).
    let bg_col = rgb_alpha(
        if has_p0 && t > 0.1 {
            ISLAND_BG_P0
        } else {
            ISLAND_BG
        },
        (base_op * 0.96).clamp(0.0, 0.96),
    );
    painter.rect_filled(pill_rect, corner, bg_col);

    // 2. Single middle stroke border (dashed only when unlocked for drag positioning).
    if !hud_locked {
        draw_dashed_rect(
            painter,
            pill_rect.expand(s(2.0)),
            color_with_alpha(ISLAND_CYAN, base_op),
            s(1.5),
            s(6.0),
        );
    } else {
        let border_col = if has_p0 && t > 0.1 {
            color_with_alpha(ISLAND_CRIMSON, (0.58 + 0.42 * p0_pulse) * base_op)
        } else if has_p1 && t > 0.1 {
            color_with_alpha(ISLAND_AMBER, (0.45 + 0.35 * p1_pulse) * base_op)
        } else if is_toast {
            color_with_alpha(ISLAND_CYAN, 0.72 * base_op)
        } else {
            color_with_alpha(ISLAND_DIVIDER, 0.92 * base_op)
        };
        painter.rect_stroke(
            pill_rect,
            corner,
            Stroke::new(s(1.0), border_col),
            egui::StrokeKind::Middle,
        );
    }

    // 3. Content (staggered cross-fade, cleanly clipped to the morphing capsule).
    let content_painter = painter.with_clip_rect(pill_rect);

    let collapsed_a = base_op * (1.0 - (t / 0.30).clamp(0.0, 1.0));
    if collapsed_a > 0.004 {
        let center = pill_rect.center();
        draw_plane_icon(
            &content_painter,
            pos2(center.x - s(6.0), center.y),
            s(14.0),
            collapsed_a,
        );
        draw_connection_dot(
            &content_painter,
            pos2(center.x + s(11.0), center.y),
            s(2.6),
            connection,
            collapsed_a,
            now_secs,
        );
    }

    let expanded_a = base_op * ((t - 0.35) / 0.65).clamp(0.0, 1.0);
    if expanded_a > 0.004 {
        let cy = pill_rect.center().y;

        // Left priority icon badge.
        let ic_center = pos2(pill_rect.left() + s(21.0), cy);
        let ic_r = s(11.0);
        if active_msg.pulsing {
            content_painter.circle_stroke(
                ic_center,
                ic_r + s(2.0 + 2.0 * p0_pulse),
                Stroke::new(
                    s(1.5),
                    color_with_alpha(ISLAND_CRIMSON, 0.45 * (1.0 - 0.5 * p0_pulse) * expanded_a),
                ),
            );
        }
        content_painter.circle_filled(
            ic_center,
            ic_r,
            color_with_alpha(active_msg.accent, 0.18 * expanded_a),
        );
        content_painter.circle_stroke(
            ic_center,
            ic_r,
            Stroke::new(s(1.0), color_with_alpha(active_msg.accent, 0.52 * expanded_a)),
        );
        draw_alert_icon(
            &content_painter,
            ic_center,
            s(13.0),
            active_msg.icon,
            color_with_alpha(
                if active_msg.pulsing {
                    Color32::WHITE
                } else {
                    active_msg.accent
                },
                expanded_a,
            ),
        );

        let text_x = if let Some(dir) = active_msg.turn {
            draw_turn_arrow(
                &content_painter,
                pos2(pill_rect.left() + s(40.0), cy),
                s(11.0),
                dir,
                color_with_alpha(active_msg.accent, expanded_a),
            );
            pill_rect.left() + s(52.0)
        } else {
            pill_rect.left() + s(40.0)
        };

        // Right slot: priority badge / remaining distance + optional `+N` queue indicator.
        let mut cursor_right = pill_rect.right() - s(10.0);
        if has_queued {
            let qtxt = format!("+{queued_count}");
            let qg = content_painter.layout_no_wrap(
                qtxt.clone(),
                queue_font.clone(),
                color_with_alpha(ISLAND_CYAN, expanded_a),
            );
            let qw = (qg.size().x + s(10.0)).max(s(24.0));
            let qr = Rect::from_min_size(
                pos2(cursor_right - qw, cy - s(8.5)),
                vec2(qw, s(17.0)),
            );
            let qcr = CornerRadius::same(s(4.0).round() as u8);
            content_painter.rect_filled(qr, qcr, color_with_alpha(ISLAND_CYAN, 0.16 * expanded_a));
            content_painter.rect_stroke(
                qr,
                qcr,
                Stroke::new(s(0.8), color_with_alpha(ISLAND_CYAN, 0.55 * expanded_a)),
                egui::StrokeKind::Middle,
            );
            content_painter.text(
                qr.center(),
                Align2::CENTER_CENTER,
                qtxt,
                queue_font,
                color_with_alpha(ISLAND_CYAN, expanded_a),
            );
            cursor_right = qr.left() - s(5.0);
        }

        let text_right = if is_toast {
            pill_rect.right() - s(14.0)
        } else if let Some(ref badge_txt) = active_msg.badge {
            let badge_col = if has_p0 { ISLAND_CRIMSON } else { ISLAND_AMBER };
            let g = content_painter.layout_no_wrap(
                badge_txt.clone(),
                badge_font.clone(),
                color_with_alpha(Color32::WHITE, expanded_a),
            );
            let bw = (g.size().x + s(12.0)).max(s(30.0));
            let br = Rect::from_min_size(pos2(cursor_right - bw, cy - s(10.0)), vec2(bw, s(20.0)));
            let cr = CornerRadius::same(s(5.0).round() as u8);
            content_painter.rect_filled(br, cr, color_with_alpha(badge_col, 0.28 * expanded_a));
            content_painter.rect_stroke(
                br,
                cr,
                Stroke::new(s(1.0), color_with_alpha(badge_col, 0.80 * expanded_a)),
                egui::StrokeKind::Middle,
            );
            content_painter.text(
                br.center(),
                Align2::CENTER_CENTER,
                badge_txt,
                badge_font,
                color_with_alpha(Color32::WHITE, expanded_a),
            );
            br.left() - s(8.0)
        } else {
            let right_x = cursor_right - s(2.0);
            let g = content_painter.layout_no_wrap(
                dist_txt.clone(),
                dist_font.clone(),
                color_with_alpha(ui_palette::TEXT_PRIMARY, expanded_a),
            );
            content_painter.text(
                pos2(right_x, cy),
                Align2::RIGHT_CENTER,
                dist_txt,
                dist_font,
                color_with_alpha(ui_palette::TEXT_PRIMARY, expanded_a),
            );
            right_x - g.size().x - s(8.0)
        };

        let max_text_w = (text_right - text_x).max(s(40.0));
        let text_col = color_with_alpha(ui_palette::TEXT_PRIMARY, expanded_a);
        let text_clip = Rect::from_min_max(
            pos2(text_x, pill_rect.top() + s(2.0)),
            pos2(text_right.max(text_x), pill_rect.bottom() - s(2.0)),
        );
        let text_painter = content_painter.with_clip_rect(text_clip);
        if use_two_lines {
            let mut job = LayoutJob::single_section(
                active_msg.text.clone(),
                TextFormat {
                    font_id: text_font,
                    color: text_col,
                    line_height: Some(s(16.5)),
                    ..Default::default()
                },
            );
            job.wrap = TextWrapping {
                max_width: max_text_w,
                max_rows: 2,
                break_anywhere: false,
                overflow_character: Some('…'),
            };
            let galley = text_painter.layout_job(job);
            let text_top = cy - galley.size().y * 0.5;
            text_painter.galley(pos2(text_x, text_top), galley, text_col);
        } else {
            let shown = truncate_to_width(&text_painter, &active_msg.text, &text_font, max_text_w);
            text_painter.text(pos2(text_x, cy), Align2::LEFT_CENTER, shown, text_font, text_col);
        }
    }

    // 4. Unlocked overlay: drag anywhere on the pill, right-click or button to lock.
    let mut action = HudAction::None;
    if !hud_locked {
        let drag_resp = ui.interact(
            pill_rect,
            Id::new("lite_hud_drag_area"),
            Sense::click_and_drag(),
        );
        if drag_resp.drag_started() {
            action = HudAction::DragStarted;
        } else if drag_resp.dragged() {
            action = HudAction::Dragging;
        } else if drag_resp.drag_stopped() {
            action = HudAction::DragEnded;
        }
        if drag_resp.secondary_clicked() {
            action = HudAction::LockNow;
        }

        // Place lock button centered below the pill so it never clips off the 540px canvas
        // even when the pill expands to 508px (8 + 60 + 6 + 22 = 96 <= 116).
        let lock_w = s(64.0);
        let lock_h = s(22.0);
        let lock_rect = Rect::from_min_size(
            pos2(
                pill_rect.center().x - lock_w * 0.5,
                pill_rect.bottom() + s(6.0),
            ),
            vec2(lock_w, lock_h),
        );
        let lock_resp = ui.interact(lock_rect, Id::new("lite_hud_lock_btn"), Sense::click());
        let lock_cr = CornerRadius::same(s(6.0).round() as u8);
        let hovered = lock_resp.hovered();
        painter.rect_filled(
            lock_rect,
            lock_cr,
            rgb_alpha(ISLAND_BG, (if hovered { 0.98 } else { 0.90 }) * base_op),
        );
        painter.rect_stroke(
            lock_rect,
            lock_cr,
            Stroke::new(
                s(1.0),
                color_with_alpha(ISLAND_CYAN, (if hovered { 0.95 } else { 0.65 }) * base_op),
            ),
            egui::StrokeKind::Middle,
        );
        draw_lock_icon(
            painter,
            pos2(lock_rect.left() + s(13.0), lock_rect.center().y),
            s(10.5),
            color_with_alpha(ISLAND_CYAN, base_op),
            true,
        );
        painter.text(
            pos2(lock_rect.left() + s(24.0), lock_rect.center().y),
            Align2::LEFT_CENTER,
            tr(lang, "锁定", "LOCK"),
            FontId::proportional(s(10.0)),
            color_with_alpha(ui_palette::TEXT_PRIMARY, base_op),
        );
        if lock_resp.clicked() {
            action = HudAction::LockNow;
        }
    }

    ui.allocate_rect(canvas_rect, Sense::hover());
    action
}

// ---------------------------------------------------------------------------
// Content selection
// ---------------------------------------------------------------------------

/// Builds the incoming [`LiteHudMessage`] from the current [`UiViewModel`], or `None` when idle.
pub fn select_incoming_message(vm: &UiViewModel, lang: UiLanguage) -> Option<LiteHudMessage> {
    let caption = vm.caption_pill.as_ref();
    let p0_alert = vm
        .active_alerts
        .iter()
        .find(|al| al.severity == Priority::P0Critical);
    let p1_alert = vm
        .active_alerts
        .iter()
        .find(|al| al.severity == Priority::P1High);

    let p0_cap = caption.filter(|c| c.priority == Priority::P0Critical);
    if p0_alert.is_some() || p0_cap.is_some() {
        let icon = p0_cap
            .map(|c| c.icon)
            .or_else(|| p0_alert.map(|a| a.icon))
            .unwrap_or(AlertIconKind::Info);
        let text = p0_cap
            .map(|c| c.text.clone())
            .or_else(|| p0_alert.map(|a| a.label.clone()))
            .unwrap_or_default();
        let signature = if let Some(cap) = p0_cap {
            format!("p0:cap:{}:{}", cap.clip_id.as_str(), cap.text)
        } else if let Some(al) = p0_alert {
            format!("p0:al:{}:{}", al.key, al.label)
        } else {
            "p0".to_string()
        };
        let alert_extra = vm.active_alerts.len().saturating_sub(1).min(u8::MAX as usize) as u8;
        let extra = alert_extra.max(p0_cap.map(|c| c.extra_active_count).unwrap_or(0));
        let badge = if extra > 0 {
            format!("P0 +{extra}")
        } else {
            "P0".to_string()
        };
        return Some(LiteHudMessage {
            signature,
            priority: Priority::P0Critical,
            accent: ISLAND_CRIMSON,
            icon,
            turn: None,
            text,
            badge: Some(badge),
            pulsing: true,
            is_live_turn: false,
        });
    }

    let p1_cap = caption.filter(|c| c.priority == Priority::P1High);
    if p1_alert.is_some() || p1_cap.is_some() {
        let icon = p1_cap
            .map(|c| c.icon)
            .or_else(|| p1_alert.map(|a| a.icon))
            .unwrap_or(AlertIconKind::Info);
        let text = p1_cap
            .map(|c| c.text.clone())
            .or_else(|| p1_alert.map(|a| a.label.clone()))
            .unwrap_or_default();
        let signature = if let Some(cap) = p1_cap {
            format!("p1:cap:{}:{}", cap.clip_id.as_str(), cap.text)
        } else if let Some(al) = p1_alert {
            format!("p1:al:{}:{}", al.key, al.label)
        } else {
            "p1".to_string()
        };
        return Some(LiteHudMessage {
            signature,
            priority: Priority::P1High,
            accent: ISLAND_AMBER,
            icon,
            turn: None,
            text,
            badge: Some("P1".to_string()),
            pulsing: false,
            is_live_turn: false,
        });
    }

    let turn_active =
        vm.nav.turn_direction.is_some() && vm.nav.turn_severity != OffRouteSeverity::OnCourse;
    if turn_active {
        let dir = vm.nav.turn_direction;
        if let Some(cap) = caption {
            return Some(LiteHudMessage {
                signature: format!("cap:{}:{}:{}", cap.clip_id.as_str(), cap.priority as u8, cap.text),
                priority: cap.priority,
                accent: ISLAND_CYAN,
                icon: cap.icon,
                turn: dir,
                text: cap.text.clone(),
                badge: None,
                pulsing: false,
                is_live_turn: false,
            });
        }
        let text = match (vm.nav.turn_severity, dir) {
            (OffRouteSeverity::Moderate | OffRouteSeverity::Severe, Some(TurnDirection::Left)) => {
                if lang.is_en() {
                    format!("TURN L · R {:.0}m", vm.nav.off_route_m)
                } else {
                    format!("左转 · 偏右 {:.0}m", vm.nav.off_route_m)
                }
            }
            (OffRouteSeverity::Moderate | OffRouteSeverity::Severe, Some(TurnDirection::Right)) => {
                if lang.is_en() {
                    format!("TURN R · L {:.0}m", vm.nav.off_route_m)
                } else {
                    format!("右转 · 偏左 {:.0}m", vm.nav.off_route_m)
                }
            }
            (OffRouteSeverity::Moderate | OffRouteSeverity::Severe, Some(TurnDirection::Unknown)) => {
                if lang.is_en() {
                    format!("OFF CRS {:.0}m", vm.nav.off_route_m)
                } else {
                    format!("偏离航线 {:.0}m", vm.nav.off_route_m)
                }
            }
            (OffRouteSeverity::Slight, _) => {
                if lang.is_en() {
                    format!("SLIGHT {:.0}m", vm.nav.off_route_m)
                } else {
                    format!("轻微偏距 {:.0}m", vm.nav.off_route_m)
                }
            }
            _ => tr(lang, "航向稳定", "ON CRS").to_string(),
        };
        return Some(LiteHudMessage {
            signature: format!("turn:{dir:?}:{:?}", vm.nav.turn_severity),
            priority: Priority::P2Normal,
            accent: ISLAND_CYAN,
            icon: AlertIconKind::Nav,
            turn: dir,
            text,
            badge: None,
            pulsing: false,
            is_live_turn: true,
        });
    }

    if let Some(threat) = vm.nav.threat {
        let threat_icon = if matches!(threat.kind, ThreatKind::Birds) {
            AlertIconKind::BirdThreat
        } else {
            AlertIconKind::UnknownThreat
        };
        let icon = caption.map(|c| c.icon).unwrap_or(threat_icon);
        let (signature, text, priority) = if let Some(cap) = caption {
            (
                format!("cap:{}:{}:{}", cap.clip_id.as_str(), cap.priority as u8, cap.text),
                cap.text.clone(),
                cap.priority,
            )
        } else {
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
            let msg = if threat.closing_mps > 15.0 {
                format!(
                    "{dir_str} {kind_str} {:.0}m · {:+.0}m/s",
                    threat.dist_m.max(0.0),
                    threat.closing_mps
                )
            } else {
                format!("{dir_str} {kind_str} {:.0}m", threat.dist_m.max(0.0))
            };
            (format!("threat:{:?}", threat.kind), msg, Priority::P2Normal)
        };
        return Some(LiteHudMessage {
            signature,
            priority,
            accent: ISLAND_AMBER,
            icon,
            turn: None,
            text,
            badge: None,
            pulsing: false,
            is_live_turn: false,
        });
    }

    if let Some(cap) = caption {
        let accent = if cap.priority == Priority::P2Normal {
            ISLAND_CYAN
        } else {
            ISLAND_SLATE_DIM
        };
        return Some(LiteHudMessage {
            signature: format!("cap:{}:{}:{}", cap.clip_id.as_str(), cap.priority as u8, cap.text),
            priority: cap.priority,
            accent,
            icon: cap.icon,
            turn: None,
            text: cap.text.clone(),
            badge: None,
            pulsing: false,
            is_live_turn: false,
        });
    }

    None
}

fn standby_message(lang: UiLanguage, connection: LiteHudConnection) -> LiteHudMessage {
    let (text, accent) = match connection {
        LiteHudConnection::Connected => (
            tr(lang, "手机导航已连接", "MOBILE NAV CONNECTED"),
            ISLAND_CYAN,
        ),
        LiteHudConnection::Fallback => (
            tr(lang, "手机断连 · 电脑播报", "PHONE LOST · PC AUDIO"),
            ISLAND_AMBER,
        ),
        LiteHudConnection::Standby => (
            tr(lang, "手机导航待机", "MOBILE NAV STANDBY"),
            ISLAND_CYAN,
        ),
    };
    LiteHudMessage {
        signature: "standby".to_string(),
        priority: Priority::P3Low,
        accent,
        icon: AlertIconKind::Info,
        turn: None,
        text: text.to_string(),
        badge: None,
        pulsing: false,
        is_live_turn: false,
    }
}

// ---------------------------------------------------------------------------
// Micro-visual helpers
// ---------------------------------------------------------------------------

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn ease_out_cubic(q: f32) -> f32 {
    let q = q.clamp(0.0, 1.0);
    1.0 - (1.0 - q).powi(3)
}

fn rgb_alpha(rgb: (u8, u8, u8), alpha_f32: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(
        rgb.0,
        rgb.1,
        rgb.2,
        (alpha_f32.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

/// Tiny two-tone delta-jet aviation glyph for the collapsed capsule.
fn draw_plane_icon(painter: &Painter, center: Pos2, size: f32, alpha: f32) {
    let r = size * 0.5;
    let nose = pos2(center.x, center.y - r);
    let notch = pos2(center.x, center.y + r * 0.34);
    let left_wing = pos2(center.x - r * 0.86, center.y + r * 0.78);
    let right_wing = pos2(center.x + r * 0.86, center.y + r * 0.78);
    painter.add(Shape::convex_polygon(
        vec![nose, notch, left_wing],
        color_with_alpha(Color32::from_rgb(0xE0, 0xF2, 0xFE), alpha),
        Stroke::NONE,
    ));
    painter.add(Shape::convex_polygon(
        vec![nose, right_wing, notch],
        color_with_alpha(ISLAND_CYAN, alpha),
        Stroke::NONE,
    ));
}

fn draw_connection_dot(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    connection: LiteHudConnection,
    alpha: f32,
    now_secs: f64,
) {
    let color = match connection {
        LiteHudConnection::Connected => ISLAND_EMERALD,
        LiteHudConnection::Fallback | LiteHudConnection::Standby => ISLAND_AMBER,
    };
    let breathe = 0.5 + 0.5 * ((now_secs * 0.65 * std::f64::consts::TAU).sin() as f32);
    painter.circle_filled(
        center,
        radius + (radius * 0.95) * breathe,
        color_with_alpha(color, 0.30 * (1.0 - 0.65 * breathe) * alpha),
    );
    painter.circle_filled(center, radius, color_with_alpha(color, alpha));
}

/// Compact bent navigation arrow pointing left/right (or a neutral off-course glyph).
fn draw_turn_arrow(
    painter: &Painter,
    center: Pos2,
    size: f32,
    dir: TurnDirection,
    color: Color32,
) {
    let r = size * 0.5;
    let st = Stroke::new((size * 0.16).max(1.6), color);
    match dir {
        TurnDirection::Left | TurnDirection::Right => {
            let sign = if dir == TurnDirection::Left {
                -1.0_f32
            } else {
                1.0_f32
            };
            let stem_bottom = pos2(center.x - sign * r * 0.35, center.y + r);
            let bend = pos2(center.x - sign * r * 0.35, center.y - r * 0.20);
            let tip = pos2(center.x + sign * r * 0.78, center.y - r * 0.20);
            painter.add(Shape::line(vec![stem_bottom, bend, tip], st));
            painter.line_segment([tip, pos2(tip.x - sign * r * 0.52, tip.y - r * 0.46)], st);
            painter.line_segment([tip, pos2(tip.x - sign * r * 0.52, tip.y + r * 0.46)], st);
        }
        TurnDirection::Unknown => {
            painter.circle_stroke(center, r * 0.72, st);
            painter.circle_filled(center, r * 0.16, color);
        }
    }
}

fn format_remaining(rem_km: Option<f32>) -> String {
    match rem_km {
        Some(km) if km.is_finite() && km >= 0.0 => {
            if km < 1.0 {
                format!("{:.0} m", km * 1000.0)
            } else {
                format!("{km:.1} km")
            }
        }
        _ => "-- km".to_string(),
    }
}

/// Measures once; if the text overflows, binary-searches the longest prefix (on UTF-8 char
/// boundaries) that fits together with the ellipsis.
fn truncate_to_width(painter: &Painter, text: &str, font: &FontId, max_width: f32) -> String {
    if max_width <= 0.0 {
        return String::new();
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tj_core::{
        ActiveAlertLamp, AttachStatus, ChecklistDots, EngineDiagnostics, FlightPhase, GuidanceTier,
        NavViewModel, RoleMode, SessionMode, ThreatHudIndicator, VoicePackId,
    };

    fn test_vm() -> UiViewModel {
        UiViewModel {
            updated_at_ms: 0,
            attach_status: AttachStatus::Searching,
            replay: None,
            role: RoleMode::Standby,
            session: SessionMode::Solo,
            crew_count: 1,
            phase: FlightPhase::Lobby,
            guidance_tier: GuidanceTier::Standard,
            active_voice_pack: VoicePackId::ProNav,
            muted: false,
            nav: NavViewModel::default(),
            telemetry: None,
            checklist: ChecklistDots::default(),
            active_alerts: Vec::new(),
            caption_pill: None,
            map: None,
            standby_p0_wakeup: false,
            diagnostics: EngineDiagnostics::default(),
        }
    }

    fn alert(severity: Priority) -> ActiveAlertLamp {
        ActiveAlertLamp {
            key: "test".to_string(),
            label: "TEST".to_string(),
            severity,
            icon: AlertIconKind::Info,
        }
    }

    fn msg(sig: &str, priority: Priority, text: &str) -> LiteHudMessage {
        LiteHudMessage {
            signature: sig.to_string(),
            priority,
            accent: ISLAND_CYAN,
            icon: AlertIconKind::Info,
            turn: None,
            text: text.to_string(),
            badge: if priority == Priority::P0Critical {
                Some("P0".to_string())
            } else {
                None
            },
            pulsing: priority == Priority::P0Critical,
            is_live_turn: false,
        }
    }

    #[test]
    fn safe_corner_radius_stays_below_half_height() {
        for scale in [0.80_f32, 1.0, 1.2, 1.4] {
            for h in [COLLAPSED_H, EXPANDED_H_SINGLE, EXPANDED_H_DOUBLE] {
                let pill_h = h * scale;
                let r = safe_corner_radius(pill_h) as f32;
                assert!(
                    r < pill_h * 0.45,
                    "corner radius {r} must be < 0.45 * {pill_h} (scale={scale}, h={h})"
                );
                assert!(r >= 1.0);
            }
        }
        assert!(safe_corner_radius(16.0) as f32 <= 16.0 * 0.44);
    }

    #[test]
    fn adaptive_size_expands_width_and_wraps_two_lines_without_ellipsis() {
        let left = 40.0;
        let right = 70.0;
        let (w_short, h_short, two_short) = compute_target_layout(80.0, left, right);
        assert_eq!(w_short, EXPANDED_MIN_W);
        assert_eq!(h_short, EXPANDED_H_SINGLE);
        assert!(!two_short);

        let (w_mid, h_mid, two_mid) = compute_target_layout(300.0, left, right);
        assert_eq!(w_mid, 410.0);
        assert_eq!(h_mid, EXPANDED_H_SINGLE);
        assert!(!two_mid);

        let (w_long, h_long, two_long) = compute_target_layout(520.0, left, right);
        assert_eq!(w_long, EXPANDED_MAX_W);
        assert_eq!(h_long, EXPANDED_H_DOUBLE);
        assert!(two_long);

        // Verify two-line LayoutJob wraps a 30+ char Chinese prompt without ellipsis.
        let ctx = egui::Context::default();
        let long_text = "前方约 2.5 公里出现山脊障碍，建议立即拉升至 1200 米并注意空速变化";
        let _ = ctx.run(Default::default(), |ctx| {
            let max_w = EXPANDED_MAX_W - left - right;
            let mut job = LayoutJob::single_section(
                long_text.to_string(),
                TextFormat {
                    font_id: FontId::proportional(12.0),
                    color: Color32::WHITE,
                    ..Default::default()
                },
            );
            job.wrap = TextWrapping {
                max_width: max_w,
                max_rows: 2,
                break_anywhere: false,
                overflow_character: Some('…'),
            };
            let galley = ctx.fonts_mut(|f| f.layout_job(job));
            assert!(!galley.elided, "30+ char message should fit in 2 lines without ellipsis");
            assert!(galley.rows.len() <= 2);
        });
    }

    #[test]
    fn read_hold_protects_non_p0_for_2500ms_while_p0_preempts_immediately() {
        let t0 = Instant::now();
        let mut st = LiteHudAnimState::new();

        let m1 = msg("m1", Priority::P2Normal, "第一条导航提示");
        let m2 = msg("m2", Priority::P1High, "第二条高优先提示");
        let p0 = msg("p0", Priority::P0Critical, "失速！立即拉起！");

        assert!(st.update_with_message(Some(m1.clone()), t0));
        assert_eq!(st.current_message().unwrap().signature, "m1");
        assert!(!st.has_queued_next());

        // 1.0 s later, non-P0 m2 must be parked in queued_next without displacing m1.
        let t1 = t0 + Duration::from_millis(1000);
        assert!(st.update_with_message(Some(m2.clone()), t1));
        assert_eq!(st.current_message().unwrap().signature, "m1");
        assert!(st.has_queued_next());

        // 2.4 s later, m1 is still protected.
        let t24 = t0 + Duration::from_millis(2400);
        assert!(st.update_with_message(Some(m2.clone()), t24));
        assert_eq!(st.current_message().unwrap().signature, "m1");
        assert!(st.has_queued_next());

        // At 2.5 s, m2 promotes automatically.
        let t25 = t0 + Duration::from_millis(2500);
        assert!(st.update_with_message(Some(m2.clone()), t25));
        assert_eq!(st.current_message().unwrap().signature, "m2");
        assert!(!st.has_queued_next());

        // FIFO queue buffers up to 3 distinct non-P0 messages without dropping the head.
        let m3 = msg("m3", Priority::P2Normal, "第三条");
        let m4 = msg("m4", Priority::P2Normal, "第四条");
        assert!(st.update_with_message(Some(m3), t25 + Duration::from_millis(100)));
        assert!(st.update_with_message(Some(m4), t25 + Duration::from_millis(200)));
        assert_eq!(st.queued_count(), 2);
        assert!(st.update_with_message(None, t25 + Duration::from_millis(2500)));
        assert_eq!(st.current_message().unwrap().signature, "m3");
        assert_eq!(st.queued_count(), 1);

        // P0 preempts immediately and clears queued non-P0 items.
        let tp0 = t25 + Duration::from_millis(2700);
        assert!(st.update_with_message(Some(p0), tp0));
        assert_eq!(st.current_message().unwrap().signature, "p0");
        assert!(!st.has_queued_next());
    }

    #[test]
    fn should_expand_false_when_idle() {
        let vm = test_vm();
        assert!(!should_expand_lite_hud(&vm, false));
    }

    #[test]
    fn should_expand_on_active_caption() {
        let vm = test_vm();
        assert!(should_expand_lite_hud(&vm, true));
    }

    #[test]
    fn should_expand_on_p0_or_p1_alerts_only() {
        let mut vm = test_vm();
        vm.active_alerts = vec![alert(Priority::P2Normal)];
        assert!(!should_expand_lite_hud(&vm, false));
        vm.active_alerts = vec![alert(Priority::P3Low)];
        assert!(!should_expand_lite_hud(&vm, false));

        vm.active_alerts = vec![alert(Priority::P1High)];
        assert!(should_expand_lite_hud(&vm, false));

        vm.active_alerts = vec![alert(Priority::P0Critical)];
        assert!(should_expand_lite_hud(&vm, false));

        vm.active_alerts = vec![alert(Priority::P2Normal), alert(Priority::P1High)];
        assert!(should_expand_lite_hud(&vm, false));
    }

    #[test]
    fn should_expand_on_off_route_turn_guidance_only() {
        let mut vm = test_vm();
        vm.nav.turn_direction = Some(TurnDirection::Left);
        vm.nav.turn_severity = OffRouteSeverity::OnCourse;
        assert!(!should_expand_lite_hud(&vm, false));

        for severity in [
            OffRouteSeverity::Slight,
            OffRouteSeverity::Moderate,
            OffRouteSeverity::Severe,
        ] {
            vm.nav.turn_severity = severity;
            assert!(
                should_expand_lite_hud(&vm, false),
                "severity {severity:?} with turn direction should expand"
            );
        }

        vm.nav.turn_direction = None;
        vm.nav.turn_severity = OffRouteSeverity::Severe;
        assert!(!should_expand_lite_hud(&vm, false));
    }

    #[test]
    fn should_expand_on_threat() {
        let mut vm = test_vm();
        vm.nav.threat = Some(ThreatHudIndicator {
            kind: ThreatKind::Birds,
            dist_m: 180.0,
            rel_bearing_deg: -15.0,
            delta_alt_m: 10.0,
            closing_mps: 20.0,
        });
        assert!(should_expand_lite_hud(&vm, false));
    }

    #[test]
    fn anim_starts_collapsed() {
        let mut st = LiteHudAnimState::new();
        assert_eq!(st.expand_t, 0.0);
        assert!(st.last_active_at.is_none());
        let t0 = Instant::now();
        assert!(!st.update(false, t0));
        assert_eq!(st.expand_t, 0.0);
    }

    #[test]
    fn anim_expands_over_200ms_with_easing() {
        let t0 = Instant::now();
        let mut st = LiteHudAnimState::new();
        assert!(st.update(true, t0));
        assert_eq!(st.expand_t, 0.0);
        assert!(st.last_active_at.is_some());

        let half = t0 + Duration::from_millis(100);
        assert!(st.update(true, half));
        assert!(st.expand_t > 0.5 && st.expand_t < 1.0);

        let full = t0 + Duration::from_millis(200);
        assert!(st.update(true, full));
        assert!((st.expand_t - 1.0).abs() < 1e-4);

        assert!(st.update(true, full + Duration::from_millis(500)));
        assert!((st.expand_t - 1.0).abs() < 1e-4);
    }

    #[test]
    fn anim_holds_1800ms_then_collapses_over_280ms() {
        let t0 = Instant::now();
        let mut st = LiteHudAnimState::new();
        st.update(true, t0);
        let last_active = t0 + Duration::from_millis(200);
        assert!(st.update(true, last_active));
        assert!((st.expand_t - 1.0).abs() < 1e-4);

        let hold_mid = last_active + Duration::from_millis(900);
        assert!(st.update(false, hold_mid));
        assert!((st.expand_t - 1.0).abs() < 1e-4);

        let hold_end = last_active + Duration::from_millis(1800);
        assert!(st.update(false, hold_end));
        assert!((st.expand_t - 1.0).abs() < 1e-4);

        let collapse_mid = hold_end + Duration::from_millis(140);
        assert!(st.update(false, collapse_mid));
        assert!(st.expand_t > 0.0 && st.expand_t < 1.0);

        let collapsed = hold_end + Duration::from_millis(280);
        assert!(!st.update(false, collapsed));
        assert_eq!(st.expand_t, 0.0);
        assert!(st.last_active_at.is_none());

        assert!(!st.update(false, collapsed + Duration::from_millis(100)));
        assert_eq!(st.expand_t, 0.0);
    }

    #[test]
    fn anim_reactivates_smoothly_during_collapse() {
        let t0 = Instant::now();
        let mut st = LiteHudAnimState::new();
        st.update(true, t0);
        let last_active = t0 + Duration::from_millis(200);
        st.update(true, last_active);
        let hold_end = last_active + Duration::from_millis(1800);
        st.update(false, hold_end);
        let mid = hold_end + Duration::from_millis(140);
        st.update(false, mid);
        let mid_t = st.expand_t;
        assert!(mid_t > 0.0 && mid_t < 1.0);

        assert!(st.update(true, mid + Duration::from_millis(16)));
        assert!(st.expand_t > mid_t);
        assert!(st.expand_t < 1.0);
        assert!(st.update(true, mid + Duration::from_millis(200)));
        assert!((st.expand_t - 1.0).abs() < 1e-4);
    }

    #[test]
    fn anim_fresh_activation_after_idle_starts_from_zero() {
        let t0 = Instant::now();
        let mut st = LiteHudAnimState::new();
        st.update(true, t0);
        let last_active = t0 + Duration::from_millis(200);
        st.update(true, last_active);
        let collapsed = last_active + Duration::from_millis(1800 + 300);
        assert!(!st.update(false, collapsed));
        assert_eq!(st.expand_t, 0.0);

        let reactivated = collapsed + Duration::from_secs(10);
        assert!(st.update(true, reactivated));
        assert_eq!(st.expand_t, 0.0);
        assert!(st.update(true, reactivated + Duration::from_millis(100)));
        assert!(st.expand_t > 0.5 && st.expand_t < 1.0);
    }

    #[test]
    fn queued_message_is_not_starved_by_persistent_identical_signature() {
        let t0 = Instant::now();
        let mut st = LiteHudAnimState::new();

        let mut turn = msg("turn:Left:Moderate", Priority::P2Normal, "左转 · 偏右 120m");
        turn.is_live_turn = true;
        let queued = msg("cap:info:2:航向提示", Priority::P2Normal, "前方有气流");

        // Show persistent turn signature at t=0.
        assert!(st.update_with_message(Some(turn.clone()), t0));
        assert_eq!(st.current_message().unwrap().signature, turn.signature);

        // Enqueue a distinct non-P0 message during the read-hold window.
        assert!(st.update_with_message(Some(queued.clone()), t0 + Duration::from_millis(500)));
        assert_eq!(st.current_message().unwrap().signature, turn.signature);
        assert_eq!(st.queued_count(), 1);

        // Persistent turn keeps arriving before MIN_READ_SECS: stays on turn, no duplicate queued.
        assert!(st.update_with_message(Some(turn.clone()), t0 + Duration::from_millis(2400)));
        assert_eq!(st.current_message().unwrap().signature, turn.signature);
        assert_eq!(st.queued_count(), 1);

        // Once MIN_READ_SECS elapses, even the identical active turn must yield to queued_next
        // and re-enqueue itself behind the promoted head without duplicating.
        let t25 = t0 + Duration::from_millis(2500);
        assert!(st.update_with_message(Some(turn.clone()), t25));
        assert_eq!(st.current_message().unwrap().signature, queued.signature);
        assert_eq!(st.queued_count(), 1);

        // Repeated identical turn while queued message is protected must not duplicate or thrash.
        assert!(st.update_with_message(Some(turn.clone()), t25 + Duration::from_millis(200)));
        assert_eq!(st.current_message().unwrap().signature, queued.signature);
        assert_eq!(st.queued_count(), 1);

        // After another MIN_READ_SECS, the persistent turn returns cleanly and drains the queue.
        let t50 = t25 + Duration::from_millis(2500);
        assert!(st.update_with_message(Some(turn.clone()), t50));
        assert_eq!(st.current_message().unwrap().signature, turn.signature);
        assert_eq!(st.queued_count(), 0);
    }

    #[test]
    fn active_toast_override_respects_expiry_and_p0_priority() {
        let now = Instant::now();
        let active_toast = ToastBanner {
            text: "已静音".to_string(),
            expires_at: now + Duration::from_millis(1000),
        };
        let expired_toast = ToastBanner {
            text: "已过期".to_string(),
            expires_at: now,
        };
        let p2 = msg("p2", Priority::P2Normal, "航向提示");
        let p0 = msg("p0", Priority::P0Critical, "失速！立即拉起！");

        assert!(active_toast_override(Some(&active_toast), None, now).is_some());
        assert!(active_toast_override(Some(&active_toast), Some(&p2), now).is_some());
        assert!(active_toast_override(Some(&active_toast), Some(&p0), now).is_none());
        assert!(active_toast_override(Some(&expired_toast), Some(&p2), now).is_none());
    }

    #[test]
    fn format_remaining_handles_units_and_missing() {
        assert_eq!(format_remaining(Some(12.5)), "12.5 km");
        assert_eq!(format_remaining(Some(0.85)), "850 m");
        assert_eq!(format_remaining(None), "-- km");
        assert_eq!(format_remaining(Some(f32::NAN)), "-- km");
    }
}
