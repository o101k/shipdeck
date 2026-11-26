use egui::{Color32, CornerRadius, Frame, Margin, Pos2, Rect, Response, RichText, Sense, Stroke, Ui};

use crate::model::{MissionStatus, StageKind};

use super::theme::{ThemeTokens, color_with_alpha};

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
    let fill = if muted {
        color_with_alpha(tokens.bg_surface, 150)
    } else if selected {
        color_with_alpha(accent, 34)
    } else {
        tokens.bg_surface_elevated
    };
    let border = if selected {
        Stroke::new(1.5, accent)
    } else if muted {
        Stroke::new(1.0, tokens.border_subtle)
    } else {
        Stroke::new(1.0, color_with_alpha(accent, 75))
    };
    let strip_color = if muted { tokens.text_muted } else { accent };

    let resp = Frame::new()
        .fill(fill)
        .stroke(border)
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin {
            left: 15,
            right: 11,
            top: 9,
            bottom: 9,
        })
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add_contents(ui);
        })
        .response
        .interact(Sense::click());

    let rect = resp.rect;
    let strip_rect = Rect::from_min_max(
        Pos2::new(rect.left() + 1.0, rect.top() + 4.0),
        Pos2::new(rect.left() + 4.5, rect.bottom() - 4.0),
    );
    ui.painter()
        .rect_filled(strip_rect, CornerRadius::same(2), strip_color);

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
    let display = if active {
        label.strip_prefix("+ ").unwrap_or(label)
    } else {
        label
    };
    let font_id = egui::FontId::proportional(12.0);
    let text_color = if active {
        tokens.text_primary
    } else {
        tokens.text_secondary
    };
    let galley = ui
        .painter()
        .layout_no_wrap(display.to_string(), font_id, text_color);

    let pad = egui::vec2(10.0, 5.0);
    let dot_space = if active { 13.0 } else { 0.0 };
    let desired_size = egui::vec2(
        pad.x * 2.0 + dot_space + galley.size().x,
        (pad.y * 2.0 + galley.size().y).max(24.0),
    );

    let (rect, resp) = ui.allocate_exact_size(desired_size, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));

    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered();
        let fill = if active {
            color_with_alpha(accent, if hovered { 58 } else { 42 })
        } else if hovered {
            color_with_alpha(accent, 18)
        } else {
            tokens.bg_surface_elevated
        };
        let stroke = if active {
            Stroke::new(1.2, accent)
        } else if hovered {
            Stroke::new(1.0, accent)
        } else {
            Stroke::new(1.0, tokens.border_subtle)
        };
        let radius = CornerRadius::same(16);
        let painter = ui.painter();
        painter.rect_filled(rect, radius, fill);
        painter.rect_stroke(rect, radius, stroke, egui::StrokeKind::Inside);

        if active {
            let dot_center = Pos2::new(rect.left() + pad.x + 3.5, rect.center().y);
            painter.circle_filled(dot_center, 3.2, accent);
        }

        let text_pos = Pos2::new(
            rect.left() + pad.x + dot_space,
            rect.center().y - galley.size().y * 0.5,
        );
        painter.galley(text_pos, galley, text_color);
    }

    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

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
                let (dot_rect, _) = ui.allocate_exact_size(egui::vec2(7.0, 7.0), Sense::hover());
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
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
    let radius = CornerRadius::same((height / 2.0).round() as u8);
    let painter = ui.painter();

    painter.rect_filled(rect, radius, tokens.bg_input);
    painter.rect_stroke(
        rect,
        radius,
        Stroke::new(0.8, tokens.border_subtle),
        egui::StrokeKind::Inside,
    );

    if clamped > 0.01 {
        let fill_w = (rect.width() * clamped).max(height.min(rect.width()));
        let fill_rect = Rect::from_min_size(rect.min, egui::vec2(fill_w, rect.height()));
        painter.rect_filled(fill_rect, radius, color);
    }
}
