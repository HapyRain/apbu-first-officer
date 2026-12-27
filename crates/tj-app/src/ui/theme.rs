use egui::{vec2, Color32, Context, CornerRadius, Stroke, Visuals};

/// Unified "Obsidian Cockpit" palette for APBU First Officer desktop & HUD surfaces.
pub mod ui_palette {
    use egui::Color32;

    // 80% Obsidian neutrals & surface ladder
    pub const BG_WINDOW: Color32 = Color32::from_rgb(0x0B, 0x0D, 0x11);
    pub const BG_SIDEBAR: Color32 = Color32::from_rgb(0x0E, 0x11, 0x16);
    pub const SURFACE: Color32 = Color32::from_rgb(0x13, 0x17, 0x1F);
    pub const SURFACE_TOP: Color32 = Color32::from_rgb(0x18, 0x1E, 0x29);
    pub const SURFACE_HOVER: Color32 = Color32::from_rgb(0x1A, 0x20, 0x2B);
    pub const SURFACE_INSET: Color32 = Color32::from_rgb(0x0F, 0x12, 0x18);
    pub const KEYCAP_BASE: Color32 = Color32::from_rgb(0x06, 0x08, 0x0B);
    pub const KEYCAP_FACE: Color32 = Color32::from_rgb(0x18, 0x1D, 0x26);
    pub const KEYCAP_TOP_BEVEL: Color32 = Color32::from_rgb(0x3A, 0x45, 0x5A);
    pub const HAIRLINE: Color32 = Color32::from_rgb(0x1E, 0x24, 0x30);
    pub const HAIRLINE_STRONG: Color32 = Color32::from_rgb(0x2F, 0x38, 0x48);
    pub const CONTROL_TRACK: Color32 = Color32::from_rgb(0x23, 0x2A, 0x36);

    // 15% Neutral text ladder
    pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xF3, 0xF5, 0xF8);
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0x9C, 0xA5, 0xB4);
    pub const TEXT_TERTIARY: Color32 = Color32::from_rgb(0x69, 0x73, 0x84);

    // 5% Single primary accent + restrained semantic signals
    pub const ACCENT: Color32 = Color32::from_rgb(0x38, 0xBD, 0xF8);
    pub const ACCENT_BTN: Color32 = Color32::from_rgb(0x0E, 0x74, 0xB5);
    pub const ACCENT_BTN_HOVER: Color32 = Color32::from_rgb(0x12, 0x87, 0xCE);
    pub const ACCENT_DIM: Color32 = Color32::from_rgb(0x0F, 0x29, 0x3B);
    pub const ACCENT_TEXT: Color32 = Color32::from_rgb(0x7D, 0xD3, 0xFC);

    pub const SIGNAL_OK: Color32 = Color32::from_rgb(0x34, 0xD3, 0x99);
    pub const SIGNAL_WARN: Color32 = Color32::from_rgb(0xFB, 0xBF, 0x24);
    pub const SIGNAL_CRIT: Color32 = Color32::from_rgb(0xF8, 0x71, 0x71);
    pub const SIGNAL_REPLAY: Color32 = Color32::from_rgb(0xC0, 0x84, 0xFC);
    pub const SIGNAL_COPILOT: Color32 = Color32::from_rgb(0xA7, 0x8B, 0xFA);
}

pub fn color_with_alpha(c: Color32, alpha_f32: f32) -> Color32 {
    let a = (alpha_f32.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

/// Applies the refined Obsidian Cockpit visuals for Settings & Onboarding viewports only.
pub fn apply_settings_visuals(ctx: &Context) {
    let mut visuals = Visuals::dark();
    visuals.window_fill = ui_palette::BG_WINDOW;
    visuals.panel_fill = ui_palette::BG_WINDOW;
    visuals.faint_bg_color = ui_palette::SURFACE;
    visuals.extreme_bg_color = ui_palette::SURFACE_INSET;
    visuals.override_text_color = None;
    visuals.hyperlink_color = ui_palette::ACCENT_TEXT;
    visuals.selection.bg_fill = ui_palette::ACCENT_DIM;
    visuals.selection.stroke = Stroke::new(1.0_f32, ui_palette::ACCENT);

    visuals.widgets.noninteractive.bg_fill = ui_palette::SURFACE;
    visuals.widgets.noninteractive.bg_stroke = Stroke::NONE;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, ui_palette::TEXT_SECONDARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);

    visuals.widgets.inactive.bg_fill = ui_palette::SURFACE;
    visuals.widgets.inactive.bg_stroke = Stroke::NONE;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, ui_palette::TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

    visuals.widgets.hovered.bg_fill = ui_palette::SURFACE_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::NONE;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, ui_palette::TEXT_PRIMARY);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

    visuals.widgets.active.bg_fill = ui_palette::ACCENT_DIM;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ui_palette::ACCENT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5_f32, ui_palette::TEXT_PRIMARY);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    visuals.window_corner_radius = CornerRadius::same(10);
    ctx.set_visuals(visuals);
    ctx.style_mut(|style| {
        style.spacing.button_padding = vec2(12.0, 6.0);
        style.spacing.item_spacing = vec2(8.0, 8.0);
        style.spacing.interact_size = vec2(40.0, 28.0);
        style.spacing.scroll.bar_width = 5.0;
        style.spacing.scroll.floating = true;
    });
}
