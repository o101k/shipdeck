use egui::{
    Color32, CornerRadius, FontFamily, FontId, Frame, Margin, Pos2, Rect, Response, RichText,
    Sense, Stroke, StrokeKind, Ui, Vec2, Widget,
};

use crate::model::{MissionStatus, StageKind};

use super::theme::{
    ThemeTokens, color_with_alpha, darken_color, lighten_color, semibold_family,
};

fn expand_corner_radius(r: CornerRadius, delta: u8) -> CornerRadius {
    CornerRadius {
        nw: r.nw.saturating_add(delta),
        ne: r.ne.saturating_add(delta),
        sw: r.sw.saturating_add(delta),
        se: r.se.saturating_add(delta),
    }
}

/// Paints a crisp, accessible keyboard focus ring around `rect` without causing any layout shift.
pub fn paint_focus_ring(
    ui: &Ui,
    rect: Rect,
    corner_radius: CornerRadius,
    tokens: &ThemeTokens,
    on_filled_accent: bool,
) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let ring_col = tokens.focus_ring_color(on_filled_accent);
    let painter = ui.painter();
    // Soft outer halo for contrast against any background
    painter.rect_stroke(
        rect.expand(2.5),
        expand_corner_radius(corner_radius, 3),
        Stroke::new(2.0, color_with_alpha(ring_col, 75)),
        StrokeKind::Outside,
    );
    // Crisp primary focus ring
    painter.rect_stroke(
        rect.expand(1.0),
        expand_corner_radius(corner_radius, 1),
        Stroke::new(2.0, ring_col),
        StrokeKind::Outside,
    );
}

/// Applies shared keyboard & pointer accessibility behaviors to an interactive widget response:
/// - Scrolls the widget into view when it newly receives keyboard focus (Tab / Shift+Tab / arrows)
/// - Paints a high-contrast outer focus ring while focused
/// - Sets pointing-hand cursor on hover when enabled, or not-allowed cursor when disabled
pub fn finalize_interactive_response(
    ui: &Ui,
    resp: &Response,
    corner_radius: CornerRadius,
    tokens: &ThemeTokens,
    on_filled_accent: bool,
) {
    if resp.gained_focus() {
        resp.scroll_to_me(None);
    }
    if resp.has_focus() {
        paint_focus_ring(ui, resp.rect, corner_radius, tokens, on_filled_accent);
    }
    if resp.enabled() && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    } else if !resp.enabled() && resp.contains_pointer() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::NotAllowed);
    }
}

/// Enhances built-in egui widgets (e.g. `Checkbox`, `ComboBox`, `TextEdit`, `menu_button`)
/// with scroll-into-view on focus and a matching outer focus ring.
pub fn enhance_standard_focus(
    ui: &Ui,
    resp: &Response,
    corner_radius: u8,
    tokens: &ThemeTokens,
) {
    if resp.gained_focus() {
        resp.scroll_to_me(None);
    }
    if resp.has_focus() {
        paint_focus_ring(ui, resp.rect, CornerRadius::same(corner_radius), tokens, false);
    }
}

/// Visual tone for [`StyledButton`], with full idle, hover, pressed/click, focus, and disabled states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonTone {
    /// Solid primary Electric Violet CTA with white text.
    Primary,
    /// Solid filled accent CTA (e.g. Mint Save/Start, Coral Confirm Delete) with white text.
    SolidAccent(Color32),
    /// Tinted accent button with accent border and accent/primary text.
    SoftAccent(Color32),
    /// Surface button (elevated surface + subtle border).
    Secondary,
    /// Transparent until hovered, pressed, or selected.
    Ghost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ButtonFontStyle {
    Regular,
    SemiBold,
    Monospace,
    Italic,
}

/// Accessible button widget with consistent hover, pressed/click, keyboard focus ring,
/// toggle semantics (`selected`), and disabled feedback across Light and Dark themes.
#[must_use = "Add StyledButton with `ui.add(...)` or `ui.add_enabled(...)`"]
pub struct StyledButton<'a> {
    tokens: &'a ThemeTokens,
    label: String,
    tone: ButtonTone,
    font_size: f32,
    font_style: ButtonFontStyle,
    text_color_override: Option<Color32>,
    fill_override: Option<Color32>,
    corner_radius: u8,
    min_size: Vec2,
    padding: Vec2,
    selected: Option<bool>,
    selected_accent: Option<Color32>,
    accessible_label: Option<String>,
}

impl<'a> StyledButton<'a> {
    pub fn new(tokens: &'a ThemeTokens, label: impl Into<String>, tone: ButtonTone) -> Self {
        Self {
            tokens,
            label: label.into(),
            tone,
            font_size: 12.0,
            font_style: ButtonFontStyle::Regular,
            text_color_override: None,
            fill_override: None,
            corner_radius: 8,
            min_size: Vec2::ZERO,
            padding: Vec2::new(10.0, 5.5),
            selected: None,
            selected_accent: None,
            accessible_label: None,
        }
    }

    pub fn font_size(mut self, size: f32) -> Self {
        self.font_size = size;
        self
    }

    pub fn strong(mut self) -> Self {
        self.font_style = ButtonFontStyle::SemiBold;
        self
    }

    pub fn monospace(mut self) -> Self {
        self.font_style = ButtonFontStyle::Monospace;
        self
    }

    pub fn italics(mut self) -> Self {
        self.font_style = ButtonFontStyle::Italic;
        self
    }

    pub fn text_color(mut self, color: Color32) -> Self {
        self.text_color_override = Some(color);
        self
    }

    pub fn fill_override(mut self, fill: Color32) -> Self {
        self.fill_override = Some(fill);
        self
    }

    pub fn corner_radius(mut self, radius: u8) -> Self {
        self.corner_radius = radius;
        self
    }

    pub fn min_size(mut self, min_size: Vec2) -> Self {
        self.min_size = min_size;
        self
    }

    pub fn padding(mut self, padding: Vec2) -> Self {
        self.padding = padding;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }

    pub fn selected_accent(mut self, accent: Color32) -> Self {
        self.selected_accent = Some(accent);
        self
    }

    pub fn accessible_label(mut self, label: impl Into<String>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }
}

impl Widget for StyledButton<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let tokens = self.tokens;
        let enabled = ui.is_enabled();
        let is_selected = self.selected.unwrap_or(false);

        let font_id = match self.font_style {
            ButtonFontStyle::Regular => FontId::proportional(self.font_size),
            ButtonFontStyle::SemiBold => FontId::new(self.font_size, semibold_family()),
            ButtonFontStyle::Monospace => FontId::monospace(self.font_size),
            ButtonFontStyle::Italic => FontId::new(self.font_size, FontFamily::Proportional),
        };

        let mut job = egui::text::LayoutJob::default();
        job.append(
            &self.label,
            0.0,
            egui::TextFormat {
                font_id,
                color: Color32::PLACEHOLDER,
                italics: self.font_style == ButtonFontStyle::Italic,
                ..Default::default()
            },
        );
        let galley = ui.painter().layout_job(job);

        let desired_size = Vec2::new(
            (galley.size().x + self.padding.x * 2.0).max(self.min_size.x),
            (galley.size().y + self.padding.y * 2.0).max(self.min_size.y),
        );

        let (rect, resp) = ui.allocate_exact_size(desired_size, Sense::click());
        let acc_name = self
            .accessible_label
            .as_deref()
            .unwrap_or(self.label.as_str());
        resp.widget_info(|| match self.selected {
            Some(sel) => egui::WidgetInfo::selected(egui::Role::Button, enabled, sel, acc_name),
            None => egui::WidgetInfo::labeled(egui::Role::Button, enabled, acc_name),
        });

        let hovered = enabled && resp.hovered();
        let pressed = enabled && resp.is_pointer_button_down_on();
        let on_filled_accent = matches!(self.tone, ButtonTone::Primary | ButtonTone::SolidAccent(_));

        if ui.is_rect_visible(rect) {
            let sel_accent = self.selected_accent.unwrap_or(tokens.accent_primary);
            let (mut fill, mut stroke, mut text_col) = match self.tone {
                ButtonTone::Primary => {
                    let base = tokens.accent_primary;
                    let fill = if pressed {
                        darken_color(base, 0.18)
                    } else if hovered {
                        if tokens.is_dark {
                            tokens.accent_primary_hover
                        } else {
                            darken_color(base, 0.08)
                        }
                    } else {
                        base
                    };
                    let stroke = if pressed {
                        Stroke::new(1.5, lighten_color(base, 0.28))
                    } else if hovered {
                        Stroke::new(1.2, lighten_color(base, 0.22))
                    } else {
                        Stroke::new(1.0, tokens.accent_primary_hover)
                    };
                    (fill, stroke, Color32::WHITE)
                }
                ButtonTone::SolidAccent(accent) => {
                    let fill = if pressed {
                        darken_color(accent, 0.20)
                    } else if hovered {
                        if tokens.is_dark {
                            lighten_color(accent, 0.11)
                        } else {
                            darken_color(accent, 0.09)
                        }
                    } else {
                        accent
                    };
                    let stroke = if pressed {
                        Stroke::new(1.4, lighten_color(accent, 0.25))
                    } else if hovered {
                        Stroke::new(1.2, lighten_color(accent, 0.20))
                    } else {
                        Stroke::new(1.0, darken_color(accent, 0.10))
                    };
                    (fill, stroke, Color32::WHITE)
                }
                ButtonTone::SoftAccent(accent) => {
                    let fill = if pressed {
                        color_with_alpha(accent, if tokens.is_dark { 74 } else { 58 })
                    } else if hovered {
                        color_with_alpha(accent, if tokens.is_dark { 52 } else { 38 })
                    } else if is_selected {
                        color_with_alpha(accent, if tokens.is_dark { 42 } else { 32 })
                    } else {
                        color_with_alpha(accent, if tokens.is_dark { 24 } else { 20 })
                    };
                    let stroke = if pressed {
                        Stroke::new(1.5, accent)
                    } else if hovered {
                        Stroke::new(1.25, accent)
                    } else if is_selected {
                        Stroke::new(1.3, accent)
                    } else {
                        Stroke::new(1.0, color_with_alpha(accent, 110))
                    };
                    let text_col = if hovered || pressed {
                        if tokens.is_dark {
                            lighten_color(accent, 0.15)
                        } else {
                            darken_color(accent, 0.12)
                        }
                    } else {
                        accent
                    };
                    (fill, stroke, text_col)
                }
                ButtonTone::Secondary => {
                    let idle_fill = self.fill_override.unwrap_or(tokens.bg_surface_elevated);
                    let fill = if is_selected {
                        if pressed {
                            color_with_alpha(sel_accent, if tokens.is_dark { 64 } else { 48 })
                        } else if hovered {
                            color_with_alpha(sel_accent, if tokens.is_dark { 50 } else { 36 })
                        } else {
                            color_with_alpha(sel_accent, if tokens.is_dark { 38 } else { 28 })
                        }
                    } else if pressed {
                        tokens.pressed_surface()
                    } else if hovered {
                        tokens.hover_surface()
                    } else {
                        idle_fill
                    };
                    let stroke = if pressed {
                        Stroke::new(1.4, sel_accent)
                    } else if hovered {
                        Stroke::new(1.15, sel_accent)
                    } else if is_selected {
                        Stroke::new(1.25, sel_accent)
                    } else {
                        Stroke::new(1.0, tokens.border_subtle)
                    };
                    let text_col = if is_selected || hovered || pressed {
                        tokens.text_primary
                    } else {
                        tokens.text_secondary
                    };
                    (fill, stroke, text_col)
                }
                ButtonTone::Ghost => {
                    let fill = if pressed {
                        color_with_alpha(sel_accent, if tokens.is_dark { 58 } else { 42 })
                    } else if is_selected {
                        if hovered {
                            color_with_alpha(sel_accent, if tokens.is_dark { 62 } else { 46 })
                        } else {
                            self.fill_override.unwrap_or_else(|| {
                                color_with_alpha(sel_accent, if tokens.is_dark { 46 } else { 34 })
                            })
                        }
                    } else if hovered {
                        if tokens.is_dark {
                            color_with_alpha(tokens.text_primary, 18)
                        } else {
                            color_with_alpha(tokens.text_primary, 14)
                        }
                    } else {
                        Color32::TRANSPARENT
                    };
                    let stroke = if pressed {
                        Stroke::new(1.2, sel_accent)
                    } else if is_selected {
                        Stroke::new(1.0, color_with_alpha(sel_accent, 150))
                    } else if hovered {
                        Stroke::new(1.0, color_with_alpha(tokens.border_subtle, 220))
                    } else {
                        Stroke::NONE
                    };
                    let text_col = if is_selected || hovered || pressed {
                        tokens.text_primary
                    } else {
                        tokens.text_secondary
                    };
                    (fill, stroke, text_col)
                }
            };

            if let Some(override_col) = self.text_color_override {
                text_col = if hovered || pressed {
                    if tokens.is_dark && override_col != Color32::WHITE {
                        lighten_color(override_col, 0.14)
                    } else {
                        override_col
                    }
                } else {
                    override_col
                };
            }

            if !enabled {
                fill = fill.gamma_multiply(0.45);
                stroke.color = stroke.color.gamma_multiply(0.45);
                text_col = text_col.gamma_multiply(0.48);
            }

            let radius = CornerRadius::same(self.corner_radius);
            let paint_rect = if pressed { rect.shrink(0.5) } else { rect };
            let painter = ui.painter();
            if fill != Color32::TRANSPARENT {
                painter.rect_filled(paint_rect, radius, fill);
            }
            if stroke != Stroke::NONE {
                painter.rect_stroke(paint_rect, radius, stroke, StrokeKind::Inside);
            }

            let press_y = if pressed { 1.0 } else { 0.0 };
            let text_pos = Pos2::new(
                rect.center().x - galley.size().x * 0.5,
                rect.center().y - galley.size().y * 0.5 + press_y,
            );
            painter.galley(text_pos, galley, text_col);
        }

        finalize_interactive_response(
            ui,
            &resp,
            CornerRadius::same(self.corner_radius),
            tokens,
            on_filled_accent,
        );

        resp
    }
}

/// Visual configuration for [`interactive_card`].
#[derive(Debug, Clone, Copy)]
pub struct InteractiveCardStyle {
    pub accent: Color32,
    pub selected: Option<bool>,
    pub corner_radius: u8,
    pub inner_margin: Margin,
    pub fill_width: bool,
    pub idle_fill: Option<Color32>,
    pub idle_border: Option<Color32>,
    pub selected_stroke_width: f32,
}

impl InteractiveCardStyle {
    pub fn new(accent: Color32) -> Self {
        Self {
            accent,
            selected: None,
            corner_radius: 10,
            inner_margin: Margin::same(12),
            fill_width: true,
            idle_fill: None,
            idle_border: None,
            selected_stroke_width: 1.5,
        }
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }

    pub fn corner_radius(mut self, radius: u8) -> Self {
        self.corner_radius = radius;
        self
    }

    pub fn inner_margin(mut self, margin: Margin) -> Self {
        self.inner_margin = margin;
        self
    }

    pub fn fill_width(mut self, fill_width: bool) -> Self {
        self.fill_width = fill_width;
        self
    }

    pub fn idle_fill(mut self, fill: Color32) -> Self {
        self.idle_fill = Some(fill);
        self
    }

    pub fn idle_border(mut self, border: Color32) -> Self {
        self.idle_border = Some(border);
        self
    }

    pub fn selected_stroke_width(mut self, width: f32) -> Self {
        self.selected_stroke_width = width;
        self
    }
}

/// Renders an interactive clickable/focusable card with zero-lag hover, pressed/click,
/// keyboard focus ring, Enter/Space activation, and proper AccessKit metadata.
pub fn interactive_card(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    style: InteractiveCardStyle,
    accessible_label: &str,
    add_contents: impl FnOnce(&mut Ui),
) -> Response {
    interactive_card_with_label_id(ui, tokens, style, Some(accessible_label), |ui| {
        add_contents(ui);
        None
    })
}

/// Like [`interactive_card`], but the content closure returns the [`egui::Id`] of an inner
/// `Label` that names the card via `labelled_by` (avoiding duplicate AccessKit labels).
pub fn interactive_card_labelled_by(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    style: InteractiveCardStyle,
    add_contents: impl FnOnce(&mut Ui) -> egui::Id,
) -> Response {
    interactive_card_with_label_id(ui, tokens, style, None, |ui| Some(add_contents(ui)))
}

fn interactive_card_with_label_id(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    style: InteractiveCardStyle,
    accessible_label: Option<&str>,
    add_contents: impl FnOnce(&mut Ui) -> Option<egui::Id>,
) -> Response {
    let is_selected = style.selected.unwrap_or(false);
    let radius = CornerRadius::same(style.corner_radius);
    let base_stroke_w = if is_selected {
        style.selected_stroke_width
    } else {
        1.0
    };

    let mut prepared = Frame::new()
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::new(base_stroke_w, Color32::TRANSPARENT))
        .corner_radius(radius)
        .inner_margin(style.inner_margin)
        .begin(ui);

    if style.fill_width {
        prepared
            .content_ui
            .set_min_width(prepared.content_ui.available_width());
    }
    let label_id = add_contents(&mut prepared.content_ui);

    // Allocate directly with Sense::click() in one call (avoiding Frame::allocate_space's
    // Sense::hover(), which would call ignore_focus and clear keyboard focus each frame).
    let outer_rect = prepared.frame.outer_rect(prepared.content_ui.min_rect());
    let resp = ui.allocate_rect(outer_rect, Sense::click());
    let enabled = ui.is_enabled();
    let hovered = enabled && resp.hovered();
    let pressed = enabled && resp.is_pointer_button_down_on();

    let idle_fill = style.idle_fill.unwrap_or(tokens.bg_surface_elevated);
    let idle_border = style.idle_border.unwrap_or(tokens.border_subtle);

    let fill = if pressed {
        color_with_alpha(style.accent, if tokens.is_dark { 54 } else { 42 })
    } else if is_selected {
        color_with_alpha(
            style.accent,
            if hovered {
                if tokens.is_dark { 44 } else { 34 }
            } else if tokens.is_dark {
                32
            } else {
                24
            },
        )
    } else if hovered {
        tokens.hover_surface()
    } else {
        idle_fill
    };

    let stroke = if pressed {
        Stroke::new(style.selected_stroke_width.max(1.5), style.accent)
    } else if is_selected {
        Stroke::new(style.selected_stroke_width, style.accent)
    } else if hovered {
        Stroke::new(1.2, style.accent)
    } else {
        Stroke::new(1.0, idle_border)
    };

    prepared.frame.fill = fill;
    prepared.frame.stroke = stroke;
    prepared.paint(ui);

    let fallback_label = accessible_label.unwrap_or("");
    resp.widget_info(|| match style.selected {
        Some(sel) => egui::WidgetInfo::selected(egui::Role::Button, enabled, sel, fallback_label),
        None => egui::WidgetInfo::labeled(egui::Role::Button, enabled, fallback_label),
    });
    let resp = if let Some(id) = label_id {
        resp.labelled_by(id)
    } else {
        resp
    };

    finalize_interactive_response(ui, &resp, radius, tokens, false);

    resp
}

pub fn section_card<R>(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    Frame::new()
        .fill(tokens.bg_surface)
        .stroke(Stroke::new(1.0, tokens.border_subtle))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add_contents(ui)
        })
        .inner
}

pub fn accent_card<R>(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    accent: Color32,
    muted: bool,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let fill = if muted {
        color_with_alpha(tokens.bg_surface, 150)
    } else {
        tokens.bg_surface_elevated
    };
    let strip_color = if muted {
        tokens.text_muted
    } else {
        accent
    };

    let resp = Frame::new()
        .fill(fill)
        .stroke(Stroke::new(
            1.0,
            if muted {
                tokens.border_subtle
            } else {
                color_with_alpha(accent, 70)
            },
        ))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin {
            left: 15,
            right: 11,
            top: 9,
            bottom: 9,
        })
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add_contents(ui)
        });

    let rect = resp.response.rect;
    let strip_rect = Rect::from_min_max(
        Pos2::new(rect.left() + 1.0, rect.top() + 4.0),
        Pos2::new(rect.left() + 4.5, rect.bottom() - 4.0),
    );
    ui.painter()
        .rect_filled(strip_rect, CornerRadius::same(2), strip_color);

    resp.inner
}

pub fn selectable_accent_card(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    accent: Color32,
    selected: bool,
    muted: bool,
    add_contents: impl FnOnce(&mut Ui),
) -> Response {
    let radius = CornerRadius::same(9);
    let mut prepared = Frame::new()
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::new(if selected { 1.5 } else { 1.0 }, Color32::TRANSPARENT))
        .corner_radius(radius)
        .inner_margin(Margin {
            left: 15,
            right: 11,
            top: 9,
            bottom: 9,
        })
        .begin(ui);

    prepared
        .content_ui
        .set_min_width(prepared.content_ui.available_width());
    add_contents(&mut prepared.content_ui);

    let outer_rect = prepared.frame.outer_rect(prepared.content_ui.min_rect());
    let resp = ui.allocate_rect(outer_rect, Sense::click());
    let hovered = resp.enabled() && resp.hovered();
    let pressed = resp.enabled() && resp.is_pointer_button_down_on();

    let fill = if muted {
        if hovered {
            tokens.hover_surface()
        } else {
            color_with_alpha(tokens.bg_surface, 150)
        }
    } else if pressed {
        color_with_alpha(accent, 52)
    } else if selected {
        color_with_alpha(accent, if hovered { 44 } else { 34 })
    } else if hovered {
        tokens.hover_surface()
    } else {
        tokens.bg_surface_elevated
    };
    let border = if selected || pressed {
        Stroke::new(1.5, accent)
    } else if hovered {
        Stroke::new(1.2, accent)
    } else if muted {
        Stroke::new(1.0, tokens.border_subtle)
    } else {
        Stroke::new(1.0, color_with_alpha(accent, 75))
    };
    let strip_color = if muted { tokens.text_muted } else { accent };

    prepared.frame.fill = fill;
    prepared.frame.stroke = border;
    prepared.paint(ui);

    let rect = resp.rect;
    let strip_rect = Rect::from_min_max(
        Pos2::new(rect.left() + 1.0, rect.top() + 4.0),
        Pos2::new(rect.left() + 4.5, rect.bottom() - 4.0),
    );
    ui.painter()
        .rect_filled(strip_rect, CornerRadius::same(2), strip_color);

    finalize_interactive_response(ui, &resp, radius, tokens, false);

    resp
}

pub fn shortcut_label(key: &str) -> String {
    #[cfg(target_os = "macos")]
    {
        format!("Cmd+{key}")
    }
    #[cfg(not(target_os = "macos"))]
    {
        format!("Ctrl+{key}")
    }
}

pub fn pill_chip(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    label: &str,
    active: bool,
    accent: Color32,
) -> Response {
    let enabled = ui.is_enabled();
    let display = if active {
        label.strip_prefix("+ ").unwrap_or(label)
    } else {
        label
    };
    let font_id = FontId::proportional(12.0);
    let galley = ui
        .painter()
        .layout_no_wrap(display.to_string(), font_id, Color32::PLACEHOLDER);

    let pad = Vec2::new(10.0, 5.0);
    let dot_space = if active { 13.0 } else { 0.0 };
    let desired_size = Vec2::new(
        pad.x * 2.0 + dot_space + galley.size().x,
        (pad.y * 2.0 + galley.size().y).max(24.0),
    );

    let (rect, resp) = ui.allocate_exact_size(desired_size, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, active, label));

    let radius = CornerRadius::same(16);
    if ui.is_rect_visible(rect) {
        let hovered = enabled && resp.hovered();
        let pressed = enabled && resp.is_pointer_button_down_on();

        let mut fill = if pressed {
            color_with_alpha(accent, if active { 76 } else { 42 })
        } else if active {
            color_with_alpha(accent, if hovered { 58 } else { 42 })
        } else if hovered {
            color_with_alpha(accent, 22)
        } else {
            tokens.bg_surface_elevated
        };
        let mut stroke = if pressed {
            Stroke::new(1.5, accent)
        } else if active {
            Stroke::new(1.25, accent)
        } else if hovered {
            Stroke::new(1.1, accent)
        } else {
            Stroke::new(1.0, tokens.border_subtle)
        };
        let mut text_color = if active || hovered || pressed {
            tokens.text_primary
        } else {
            tokens.text_secondary
        };

        if !enabled {
            fill = fill.gamma_multiply(0.45);
            stroke.color = stroke.color.gamma_multiply(0.45);
            text_color = text_color.gamma_multiply(0.48);
        }

        let paint_rect = if pressed { rect.shrink(0.5) } else { rect };
        let press_y = if pressed { 1.0 } else { 0.0 };
        let painter = ui.painter();
        painter.rect_filled(paint_rect, radius, fill);
        painter.rect_stroke(paint_rect, radius, stroke, StrokeKind::Inside);

        if active {
            let dot_center = Pos2::new(rect.left() + pad.x + 3.5, rect.center().y + press_y);
            painter.circle_filled(dot_center, 3.2, accent);
        }

        let text_pos = Pos2::new(
            rect.left() + pad.x + dot_space,
            rect.center().y - galley.size().y * 0.5 + press_y,
        );
        painter.galley(text_pos, galley, text_color);
    }

    finalize_interactive_response(ui, &resp, radius, tokens, false);

    resp
}

pub fn status_color(tokens: &ThemeTokens, status: MissionStatus) -> Color32 {
    match status {
        MissionStatus::Queued => tokens.accent_sky,
        MissionStatus::Dispatched => tokens.accent_primary,
        MissionStatus::Reviewing => tokens.accent_amber,
        MissionStatus::Done => tokens.accent_mint,
    }
}

pub fn status_pill(ui: &mut Ui, tokens: &ThemeTokens, status: MissionStatus) {
    let color = status_color(tokens, status);
    Frame::new()
        .fill(color_with_alpha(color, 32))
        .stroke(Stroke::new(1.0, color_with_alpha(color, 110)))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let (dot_rect, _) = ui.allocate_exact_size(Vec2::new(7.0, 7.0), Sense::hover());
                ui.painter().circle_filled(dot_rect.center(), 3.2, color);
                ui.label(
                    RichText::new(status.badge_text())
                        .size(10.5)
                        .strong()
                        .color(color),
                );
            });
        });
}

pub fn stage_color(tokens: &ThemeTokens, stage: StageKind) -> Color32 {
    match stage {
        StageKind::Parallel => tokens.accent_sky,
        StageKind::Sequential => tokens.accent_amber,
        StageKind::VerifierLoop => tokens.accent_coral,
    }
}

pub fn stage_pill(ui: &mut Ui, tokens: &ThemeTokens, stage: StageKind) {
    let color = stage_color(tokens, stage);
    badge_pill(ui, stage.short_badge(), color);
}

pub fn badge_pill(ui: &mut Ui, text: &str, color: Color32) {
    Frame::new()
        .fill(color_with_alpha(color, 34))
        .stroke(Stroke::new(1.0, color_with_alpha(color, 120)))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(10.0).strong().color(color));
        });
}

pub fn keycap(ui: &mut Ui, tokens: &ThemeTokens, label: &str) {
    Frame::new()
        .fill(tokens.bg_input)
        .stroke(Stroke::new(1.0, tokens.border_subtle))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.label(
                RichText::new(label)
                    .size(10.5)
                    .monospace()
                    .color(tokens.text_secondary),
            );
        });
}

pub fn animated_progress_bar(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    progress: f32,
    color: Color32,
    width: f32,
    height: f32,
) {
    let clamped = progress.clamp(0.0, 1.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let radius = CornerRadius::same((height / 2.0).round() as u8);
    let painter = ui.painter();

    painter.rect_filled(rect, radius, tokens.bg_input);
    painter.rect_stroke(
        rect,
        radius,
        Stroke::new(0.8, tokens.border_subtle),
        StrokeKind::Inside,
    );

    if clamped > 0.01 {
        let fill_w = (rect.width() * clamped).max(height.min(rect.width()));
        let fill_rect = Rect::from_min_size(rect.min, Vec2::new(fill_w, rect.height()));
        painter.rect_filled(fill_rect, radius, color);
    }
}
