use std::sync::Arc;

use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke,
    TextStyle, Theme, Visuals,
};

use crate::model::ThemeMode;

pub const FONT_FAMILY_SEMIBOLD: &str = "SemiBold";

pub fn semibold_family() -> FontFamily {
    FontFamily::Name(FONT_FAMILY_SEMIBOLD.into())
}

pub fn build_font_definitions() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();

    fonts.font_data.insert(
        "inter_regular".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../assets/fonts/Inter-Regular.otf"
        ))),
    );
    fonts.font_data.insert(
        "inter_semibold".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../assets/fonts/Inter-SemiBold.otf"
        ))),
    );
    fonts.font_data.insert(
        "jetbrains_mono".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../assets/fonts/JetBrainsMono-Regular.ttf"
        ))),
    );

    // Primary UI typeface: Inter Regular, preserving egui's built-in fallbacks (symbols/emoji).
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "inter_regular".to_owned());

    // Monospace typeface: JetBrains Mono, preserving egui's built-in fallbacks.
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, "jetbrains_mono".to_owned());

    // SemiBold family for crisp headings & brand title, falling back to Inter Regular + defaults.
    let mut semibold_stack = vec!["inter_semibold".to_owned()];
    if let Some(prop) = fonts.families.get(&FontFamily::Proportional) {
        semibold_stack.extend(prop.iter().cloned());
    }
    fonts.families.insert(semibold_family(), semibold_stack);

    fonts
}

pub fn install_fonts(ctx: &egui::Context) {
    ctx.set_fonts(build_font_definitions());
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("shipdeck_fonts_installed"), true));
}

fn ensure_fonts_installed(ctx: &egui::Context) {
    let installed = ctx.data(|d| {
        d.get_temp::<bool>(egui::Id::unique("shipdeck_fonts_installed"))
            .unwrap_or(false)
    });
    if !installed {
        install_fonts(ctx);
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ThemeTokens {
    pub is_dark: bool,
    pub bg_canvas: Color32,
    pub bg_rail: Color32,
    pub bg_surface: Color32,
    pub bg_surface_elevated: Color32,
    pub bg_input: Color32,
    pub border_subtle: Color32,
    pub border_focus: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent_primary: Color32,
    pub accent_primary_hover: Color32,
    pub accent_mint: Color32,
    pub accent_amber: Color32,
    pub accent_sky: Color32,
    pub accent_coral: Color32,
}

impl ThemeTokens {
    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::dark(),
            ThemeMode::Light => Self::light(),
        }
    }

    pub fn dark() -> Self {
        Self {
            is_dark: true,
            bg_canvas: Color32::from_rgb(0x0D, 0x0F, 0x14),
            bg_rail: Color32::from_rgb(0x12, 0x15, 0x1C),
            bg_surface: Color32::from_rgb(0x17, 0x1B, 0x24),
            bg_surface_elevated: Color32::from_rgb(0x1E, 0x24, 0x30),
            bg_input: Color32::from_rgb(0x0B, 0x0D, 0x12),
            border_subtle: Color32::from_rgb(0x24, 0x2A, 0x38),
            border_focus: Color32::from_rgb(0x7C, 0x5C, 0xFF),
            text_primary: Color32::from_rgb(0xF3, 0xF5, 0xF9),
            text_secondary: Color32::from_rgb(0x9C, 0xA3, 0xB5),
            text_muted: Color32::from_rgb(0x63, 0x6B, 0x7E),
            accent_primary: Color32::from_rgb(0x7C, 0x5C, 0xFF),
            accent_primary_hover: Color32::from_rgb(0x91, 0x75, 0xFF),
            accent_mint: Color32::from_rgb(0x22, 0xD3, 0x99),
            accent_amber: Color32::from_rgb(0xF5, 0x9E, 0x0B),
            accent_sky: Color32::from_rgb(0x38, 0xBD, 0xF8),
            accent_coral: Color32::from_rgb(0xFB, 0x71, 0x85),
        }
    }

    pub fn light() -> Self {
        Self {
            is_dark: false,
            bg_canvas: Color32::from_rgb(0xF6, 0xF7, 0xFA),
            bg_rail: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            bg_surface: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            bg_surface_elevated: Color32::from_rgb(0xEE, 0xF1, 0xF7),
            bg_input: Color32::from_rgb(0xF1, 0xF3, 0xF8),
            border_subtle: Color32::from_rgb(0xE2, 0xE6, 0xF0),
            border_focus: Color32::from_rgb(0x63, 0x44, 0xF5),
            text_primary: Color32::from_rgb(0x11, 0x18, 0x27),
            text_secondary: Color32::from_rgb(0x4B, 0x55, 0x63),
            text_muted: Color32::from_rgb(0x8B, 0x95, 0xA7),
            accent_primary: Color32::from_rgb(0x63, 0x44, 0xF5),
            accent_primary_hover: Color32::from_rgb(0x52, 0x35, 0xDC),
            accent_mint: Color32::from_rgb(0x10, 0xB9, 0x81),
            accent_amber: Color32::from_rgb(0xD9, 0x77, 0x06),
            accent_sky: Color32::from_rgb(0x02, 0x84, 0xC7),
            accent_coral: Color32::from_rgb(0xE1, 0x1D, 0x48),
        }
    }

    pub fn hover_surface(&self) -> Color32 {
        if self.is_dark {
            Color32::from_rgb(0x27, 0x2F, 0x3F)
        } else {
            Color32::from_rgb(0xE4, 0xE8, 0xF2)
        }
    }

    pub fn pressed_surface(&self) -> Color32 {
        if self.is_dark {
            Color32::from_rgb(0x2E, 0x37, 0x4A)
        } else {
            Color32::from_rgb(0xD7, 0xDD, 0xEC)
        }
    }

    /// High-contrast keyboard focus ring color.
    /// Uses a contrasting ring when drawn around solid accent-filled buttons so focus stays unmistakable.
    pub fn focus_ring_color(&self, on_filled_accent: bool) -> Color32 {
        if on_filled_accent {
            if self.is_dark {
                Color32::from_rgb(0xE0, 0xE7, 0xFF)
            } else {
                Color32::from_rgb(0x1E, 0x1B, 0x4B)
            }
        } else {
            self.border_focus
        }
    }

    /// Smoothly blends every color token between two palettes (used for Dark <-> Light crossfade).
    pub fn lerp(from: &Self, to: &Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        if t <= 0.0 {
            return *from;
        }
        if t >= 1.0 {
            return *to;
        }
        Self {
            is_dark: if t >= 0.5 { to.is_dark } else { from.is_dark },
            bg_canvas: blend_color(from.bg_canvas, to.bg_canvas, t),
            bg_rail: blend_color(from.bg_rail, to.bg_rail, t),
            bg_surface: blend_color(from.bg_surface, to.bg_surface, t),
            bg_surface_elevated: blend_color(from.bg_surface_elevated, to.bg_surface_elevated, t),
            bg_input: blend_color(from.bg_input, to.bg_input, t),
            border_subtle: blend_color(from.border_subtle, to.border_subtle, t),
            border_focus: blend_color(from.border_focus, to.border_focus, t),
            text_primary: blend_color(from.text_primary, to.text_primary, t),
            text_secondary: blend_color(from.text_secondary, to.text_secondary, t),
            text_muted: blend_color(from.text_muted, to.text_muted, t),
            accent_primary: blend_color(from.accent_primary, to.accent_primary, t),
            accent_primary_hover: blend_color(
                from.accent_primary_hover,
                to.accent_primary_hover,
                t,
            ),
            accent_mint: blend_color(from.accent_mint, to.accent_mint, t),
            accent_amber: blend_color(from.accent_amber, to.accent_amber, t),
            accent_sky: blend_color(from.accent_sky, to.accent_sky, t),
            accent_coral: blend_color(from.accent_coral, to.accent_coral, t),
        }
    }
}

pub fn apply_theme(ctx: &egui::Context, mode: ThemeMode) -> ThemeTokens {
    let t = ThemeTokens::for_mode(mode);
    apply_theme_tokens(ctx, mode, &t);
    t
}

pub fn apply_theme_tokens(ctx: &egui::Context, mode: ThemeMode, t: &ThemeTokens) {
    ensure_fonts_installed(ctx);
    super::icon::ensure_svg_loaders_installed(ctx);
    let egui_theme = match mode {
        ThemeMode::Dark => Theme::Dark,
        ThemeMode::Light => Theme::Light,
    };
    ctx.set_theme(egui_theme);

    let mut style = (*ctx.style_of(egui_theme)).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 7.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.5);
    style.spacing.window_margin = Margin::same(12);
    style.spacing.indent = 16.0;
    style.spacing.combo_width = 180.0;
    style.spacing.scroll.bar_width = 7.0;
    // Scrolling stops hard at the content edges. egui 0.37 ships with
    // iOS-style rubber-banding: past the first/last item the page keeps
    // stretching (up to a third of the viewport) and springs back, which
    // reads as scrolling "keeps going" past the end. Keep native trackpad
    // momentum and the built-in wheel smoothing, but never leave the bounds.
    style.spacing.scroll.kinetic.rubber_band = false;
    // Touch-drag releases coast briefly instead of gliding loose.
    style.spacing.scroll.kinetic.decay_time = 0.25;

    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(16.0, semibold_family()),
    );
    style.text_styles.insert(
        TextStyle::Body,
        FontId::proportional(13.0),
    );
    style.text_styles.insert(
        TextStyle::Button,
        FontId::proportional(12.5),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::proportional(11.0),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::monospace(12.0),
    );

    let mut visuals = if t.is_dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.panel_fill = t.bg_canvas;
    visuals.window_fill = t.bg_surface;
    visuals.faint_bg_color = t.bg_surface_elevated;
    visuals.extreme_bg_color = t.bg_input;
    visuals.code_bg_color = t.bg_input;
    visuals.override_text_color = Some(t.text_primary);
    visuals.hyperlink_color = t.accent_sky;
    visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);
    visuals.selection.bg_fill = color_with_alpha(t.accent_primary, 75);
    visuals.selection.stroke = Stroke::new(1.5, t.border_focus);
    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.window_stroke = Stroke::new(1.0, t.border_subtle);
    visuals.menu_corner_radius = CornerRadius::same(8);

    visuals.widgets.noninteractive.bg_fill = t.bg_surface;
    visuals.widgets.noninteractive.weak_bg_fill = t.bg_surface;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, t.border_subtle);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, t.text_secondary);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(6);

    visuals.widgets.inactive.bg_fill = t.bg_surface_elevated;
    visuals.widgets.inactive.weak_bg_fill = t.bg_surface_elevated;
    visuals.widgets.inactive.bg_stroke = Stroke::new(
        1.0,
        if t.is_dark {
            Color32::from_rgb(0x32, 0x3A, 0x4D)
        } else {
            t.border_subtle
        },
    );
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, t.text_primary);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);

    visuals.widgets.hovered.bg_fill = t.hover_surface();
    visuals.widgets.hovered.weak_bg_fill = visuals.widgets.hovered.bg_fill;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.2, t.accent_primary);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, t.text_primary);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);

    visuals.widgets.active.bg_fill = color_with_alpha(
        t.accent_primary,
        if t.is_dark { 62 } else { 48 },
    );
    visuals.widgets.active.weak_bg_fill = visuals.widgets.active.bg_fill;
    visuals.widgets.active.bg_stroke = Stroke::new(1.8, t.border_focus);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, t.text_primary);
    visuals.widgets.active.corner_radius = CornerRadius::same(6);

    visuals.widgets.open.bg_fill = t.hover_surface();
    visuals.widgets.open.weak_bg_fill = t.hover_surface();
    visuals.widgets.open.bg_stroke = Stroke::new(1.3, t.border_focus);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, t.text_primary);
    visuals.widgets.open.corner_radius = CornerRadius::same(6);

    style.visuals = visuals;
    ctx.set_style_of(egui_theme, style);
}

pub fn parse_hex_color(hex: &str) -> Option<Color32> {
    let clean = hex.trim().strip_prefix('#')?;
    if clean.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&clean[0..2], 16).ok()?;
    let g = u8::from_str_radix(&clean[2..4], 16).ok()?;
    let b = u8::from_str_radix(&clean[4..6], 16).ok()?;
    Some(Color32::from_rgb(r, g, b))
}

pub fn color_with_alpha(c: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
}

pub fn blend_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    let r = (f32::from(a.r()) * inv + f32::from(b.r()) * t).round() as u8;
    let g = (f32::from(a.g()) * inv + f32::from(b.g()) * t).round() as u8;
    let bl = (f32::from(a.b()) * inv + f32::from(b.b()) * t).round() as u8;
    let al = (f32::from(a.a()) * inv + f32::from(b.a()) * t).round() as u8;
    Color32::from_rgba_unmultiplied(r, g, bl, al)
}

pub fn lighten_color(c: Color32, amount: f32) -> Color32 {
    let mixed = blend_color(c, Color32::WHITE, amount);
    Color32::from_rgba_unmultiplied(mixed.r(), mixed.g(), mixed.b(), c.a())
}

pub fn darken_color(c: Color32, amount: f32) -> Color32 {
    let mixed = blend_color(c, Color32::BLACK, amount);
    Color32::from_rgba_unmultiplied(mixed.r(), mixed.g(), mixed.b(), c.a())
}
