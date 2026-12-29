use std::cell::Cell;

use egui::{vec2, Color32, Context, CornerRadius, Stroke, Visuals};
use tj_core::UiTheme;

/// Legacy static dark constants retained for the transparent in-game HUD overlay (`hud.rs`),
/// which always renders light text over dark translucent glass regardless of desktop theme.
pub mod ui_palette {
    use egui::Color32;

    pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xF3, 0xF5, 0xF8);
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0xA3, 0xAD, 0xBC);
}

/// Complete semantic color token set for Settings & Onboarding windows.
#[derive(Debug, Clone, Copy)]
pub struct UiPalette {
    pub is_light: bool,
    pub bg_window: Color32,
    pub bg_sidebar: Color32,
    pub surface: Color32,
    pub surface_top: Color32,
    pub surface_hover: Color32,
    pub surface_inset: Color32,
    pub keycap_base: Color32,
    pub keycap_face: Color32,
    pub keycap_top_bevel: Color32,
    pub hairline: Color32,
    pub hairline_strong: Color32,
    pub control_track: Color32,

    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_tertiary: Color32,
    pub on_accent: Color32,
    pub knob_fill: Color32,
    pub knob_shadow: Color32,

    pub accent: Color32,
    pub accent_btn: Color32,
    pub accent_btn_hover: Color32,
    pub accent_btn_active: Color32,
    pub accent_dim: Color32,
    pub accent_text: Color32,

    pub signal_ok: Color32,
    pub signal_warn: Color32,
    pub signal_crit: Color32,
    pub signal_replay: Color32,
    pub signal_copilot: Color32,
}

/// "Obsidian Cockpit" dark palette (default).
pub const DARK_PALETTE: UiPalette = UiPalette {
    is_light: false,
    bg_window: Color32::from_rgb(0x0B, 0x0D, 0x11),
    bg_sidebar: Color32::from_rgb(0x0E, 0x11, 0x16),
    surface: Color32::from_rgb(0x13, 0x17, 0x1F),
    surface_top: Color32::from_rgb(0x18, 0x1E, 0x29),
    surface_hover: Color32::from_rgb(0x1A, 0x20, 0x2B),
    surface_inset: Color32::from_rgb(0x0F, 0x12, 0x18),
    keycap_base: Color32::from_rgb(0x06, 0x08, 0x0B),
    keycap_face: Color32::from_rgb(0x18, 0x1D, 0x26),
    keycap_top_bevel: Color32::from_rgb(0x3A, 0x45, 0x5A),
    hairline: Color32::from_rgb(0x1E, 0x24, 0x30),
    hairline_strong: Color32::from_rgb(0x2F, 0x38, 0x48),
    control_track: Color32::from_rgb(0x23, 0x2A, 0x36),

    text_primary: Color32::from_rgb(0xF3, 0xF5, 0xF8),
    text_secondary: Color32::from_rgb(0xA3, 0xAD, 0xBC),
    text_tertiary: Color32::from_rgb(0x82, 0x8F, 0xA3),
    on_accent: Color32::from_rgb(0xF3, 0xF5, 0xF8),
    knob_fill: Color32::from_rgb(0xF8, 0xFA, 0xFC),
    knob_shadow: Color32::from_rgba_premultiplied(0, 0, 0, 95),

    accent: Color32::from_rgb(0x38, 0xBD, 0xF8),
    accent_btn: Color32::from_rgb(0x0E, 0x74, 0xB5),
    accent_btn_hover: Color32::from_rgb(0x0E, 0x6A, 0xA6),
    accent_btn_active: Color32::from_rgb(0x0B, 0x5D, 0x94),
    accent_dim: Color32::from_rgb(0x0F, 0x29, 0x3B),
    accent_text: Color32::from_rgb(0x7D, 0xD3, 0xFC),

    signal_ok: Color32::from_rgb(0x34, 0xD3, 0x99),
    signal_warn: Color32::from_rgb(0xFB, 0xBF, 0x24),
    signal_crit: Color32::from_rgb(0xF8, 0x71, 0x71),
    signal_replay: Color32::from_rgb(0xC0, 0x84, 0xFC),
    signal_copilot: Color32::from_rgb(0xA7, 0x8B, 0xFA),
};

/// "Nordic Alabaster" Swiss aviation light palette (sourced via ui-ux-pro-max, WCAG AA/AAA tuned).
/// Soft alabaster canvas + crisp white elevated cards + deep slate ink + cerulean cockpit accent.
pub const LIGHT_PALETTE: UiPalette = UiPalette {
    is_light: true,
    bg_window: Color32::from_rgb(0xF3, 0xF5, 0xF8),
    bg_sidebar: Color32::from_rgb(0xEA, 0xEE, 0xF3),
    surface: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    surface_top: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    surface_hover: Color32::from_rgb(0xE9, 0xEE, 0xF5),
    surface_inset: Color32::from_rgb(0xEE, 0xF2, 0xF6),
    keycap_base: Color32::from_rgb(0xCB, 0xD5, 0xE1),
    keycap_face: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    keycap_top_bevel: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    hairline: Color32::from_rgb(0xDC, 0xE2, 0xEA),
    hairline_strong: Color32::from_rgb(0xC4, 0xCD, 0xD9),
    control_track: Color32::from_rgb(0xCF, 0xD7, 0xE2),

    text_primary: Color32::from_rgb(0x0F, 0x17, 0x2A),
    text_secondary: Color32::from_rgb(0x3F, 0x4B, 0x5C),
    text_tertiary: Color32::from_rgb(0x52, 0x60, 0x72),
    on_accent: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    knob_fill: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    knob_shadow: Color32::from_rgba_premultiplied(2, 4, 7, 42),

    accent: Color32::from_rgb(0x02, 0x84, 0xC7),
    accent_btn: Color32::from_rgb(0x03, 0x69, 0xA1),
    accent_btn_hover: Color32::from_rgb(0x07, 0x59, 0x85),
    accent_btn_active: Color32::from_rgb(0x0C, 0x4A, 0x6E),
    accent_dim: Color32::from_rgb(0xE0, 0xF2, 0xFE),
    accent_text: Color32::from_rgb(0x03, 0x69, 0xA1),

    signal_ok: Color32::from_rgb(0x04, 0x78, 0x57),
    signal_warn: Color32::from_rgb(0xB4, 0x53, 0x09),
    signal_crit: Color32::from_rgb(0xB9, 0x1C, 0x1C),
    signal_replay: Color32::from_rgb(0x7E, 0x22, 0xCE),
    signal_copilot: Color32::from_rgb(0x6D, 0x28, 0xD9),
};

thread_local! {
    static ACTIVE_THEME: Cell<UiTheme> = const { Cell::new(UiTheme::Dark) };
}

/// Returns the active desktop palette for the current render frame.
pub fn palette() -> &'static UiPalette {
    match ACTIVE_THEME.get() {
        UiTheme::Dark => &DARK_PALETTE,
        UiTheme::Light => &LIGHT_PALETTE,
    }
}

pub fn color_with_alpha(c: Color32, alpha_f32: f32) -> Color32 {
    let a = (alpha_f32.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

/// Applies the selected desktop visuals (Obsidian Dark or Nordic Alabaster Light)
/// for Settings & Onboarding viewports only.
pub fn apply_settings_visuals(ctx: &Context, theme: UiTheme) {
    ACTIVE_THEME.set(theme);
    let p = palette();
    let mut visuals = if p.is_light {
        Visuals::light()
    } else {
        Visuals::dark()
    };
    visuals.window_fill = p.bg_window;
    visuals.panel_fill = p.bg_window;
    visuals.faint_bg_color = p.surface;
    visuals.extreme_bg_color = p.surface_inset;
    visuals.override_text_color = None;
    visuals.hyperlink_color = p.accent_text;
    visuals.selection.bg_fill = p.accent_dim;
    visuals.selection.stroke = Stroke::new(1.0_f32, p.accent);

    visuals.widgets.noninteractive.bg_fill = p.surface;
    visuals.widgets.noninteractive.bg_stroke = Stroke::NONE;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_secondary);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);

    // Keep light-theme native widgets (ComboBox, ProgressBar) crisp white/alabaster instead of
    // hijacking them with dark slate scrollbar fills.
    visuals.widgets.inactive.bg_fill = p.surface;
    visuals.widgets.inactive.bg_stroke = if p.is_light {
        Stroke::new(1.0_f32, Color32::from_rgb(0x85, 0x95, 0xAA))
    } else {
        Stroke::NONE
    };
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

    visuals.widgets.hovered.bg_fill = p.surface_hover;
    visuals.widgets.hovered.bg_stroke = if p.is_light {
        Stroke::new(1.0_f32, Color32::from_rgb(0x4B, 0x5A, 0x6E))
    } else {
        Stroke::NONE
    };
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

    visuals.widgets.active.bg_fill = p.accent_dim;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5_f32, p.text_primary);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    visuals.window_corner_radius = CornerRadius::same(10);
    ctx.set_visuals(visuals);
    ctx.style_mut(|style| {
        style.spacing.button_padding = vec2(12.0, 6.0);
        style.spacing.item_spacing = vec2(8.0, 8.0);
        style.spacing.interact_size = vec2(40.0, 28.0);
        style.spacing.scroll = egui::style::ScrollStyle {
            floating: true,
            bar_width: 5.0,
            floating_width: 4.0,
            handle_min_length: 28.0,
            bar_inner_margin: 4.0,
            bar_outer_margin: 2.0,
            floating_allocated_width: 0.0,
            foreground_color: true,
            dormant_background_opacity: 0.0,
            active_background_opacity: 0.0,
            interact_background_opacity: 0.0,
            dormant_handle_opacity: if p.is_light { 0.34 } else { 0.16 },
            active_handle_opacity: if p.is_light { 0.56 } else { 0.36 },
            interact_handle_opacity: if p.is_light { 0.78 } else { 0.56 },
        };
    });
}
