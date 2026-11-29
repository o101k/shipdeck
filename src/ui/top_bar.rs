use egui::{CornerRadius, Frame, Margin, Panel, Pos2, Rect, RichText, Sense, Stroke, Ui};

use crate::model::ThemeMode;

use super::theme::{ThemeTokens, color_with_alpha, semibold_family};
use super::widgets::{
    ButtonTone, InteractiveCardStyle, StyledButton, animated_progress_bar, interactive_card,
    right_aligned_horizontal, set_focus_region_bounds,
};

pub struct TopBarActions {
    pub toggle_theme: bool,
    pub cycle_daily_goal: bool,
    pub toggle_sprint: bool,
    pub cycle_sprint_duration: bool,
    pub reset_sprint: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn render_top_bar(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    theme_mode: ThemeMode,
    cleared_today: u32,
    daily_goal: u32,
    streak_days: u32,
    displayed_daily_progress: f32,
    sprint_remaining_secs: u64,
    sprint_running: bool,
    sprint_minutes: u16,
) -> TopBarActions {
    let mut actions = TopBarActions {
        toggle_theme: false,
        cycle_daily_goal: false,
        toggle_sprint: false,
        cycle_sprint_duration: false,
        reset_sprint: false,
    };

    let panel_resp = Panel::top("squaddeck_top_bar")
        .exact_size(48.0)
        .frame(
            Frame::new()
                .fill(tokens.bg_rail)
                .stroke(Stroke::new(1.0, tokens.border_subtle))
                .inner_margin(Margin::symmetric(16, 6)),
        )
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                // Brand mark + Title + subtle subtitle
                let (mark_rect, _) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), Sense::hover());
                paint_brand_mark(ui.painter(), mark_rect, tokens);
                ui.add_space(2.0);
                ui.label(
                    RichText::new("SquadDeck")
                        .size(15.5)
                        .family(semibold_family())
                        .color(tokens.text_primary),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new("PR Review Assistant")
                        .size(12.0)
                        .color(tokens.text_muted),
                );

                // Right cluster in natural left-to-right visual & Tab order:
                // 1. Daily Momentum Pill  ->  2. Focus Sprint Timer  ->  3. Theme Toggle
                right_aligned_horizontal(ui, "top_bar_right_cluster", |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;

                    // 1. Daily Momentum Pill
                    let goal_display = daily_goal.max(1);
                    let momentum_label =
                        format!("Daily PR review goal: {cleared_today} of {goal_display}");
                    let momentum_resp = interactive_card(
                        ui,
                        tokens,
                        InteractiveCardStyle::new(tokens.accent_mint)
                            .corner_radius(16)
                            .inner_margin(Margin::symmetric(10, 4))
                            .fill_width(false),
                        &momentum_label,
                        |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 7.0;
                                if streak_days > 0 {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!("{streak_days}d streak"))
                                                .size(11.0)
                                                .color(tokens.accent_amber),
                                        )
                                        .selectable(false),
                                    );
                                }
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("{cleared_today}/{goal_display}"))
                                            .size(11.5)
                                            .strong()
                                            .color(tokens.text_primary),
                                    )
                                    .selectable(false),
                                );
                                animated_progress_bar(
                                    ui,
                                    tokens,
                                    displayed_daily_progress,
                                    tokens.accent_mint,
                                    52.0,
                                    7.0,
                                );
                            });
                        },
                    )
                    .on_hover_text("Daily PR review goal — click to adjust (3 / 5 / 8 / 10)");
                    if momentum_resp.clicked() {
                        actions.cycle_daily_goal = true;
                    }

                    // 2. Focus Sprint Timer Pill (Focus/Pause -> Duration -> Reset)
                    let mins = sprint_remaining_secs / 60;
                    let secs = sprint_remaining_secs % 60;
                    let timer_text = format!("{mins:02}:{secs:02}");
                    let sprint_accent = if sprint_running {
                        tokens.accent_amber
                    } else {
                        tokens.accent_sky
                    };

                    Frame::new()
                        .fill(color_with_alpha(
                            sprint_accent,
                            if sprint_running { 34 } else { 18 },
                        ))
                        .stroke(Stroke::new(1.0, color_with_alpha(sprint_accent, 100)))
                        .corner_radius(CornerRadius::same(16))
                        .inner_margin(Margin::symmetric(9, 3))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 5.0;

                                let play_label = if sprint_running { "Pause" } else { "Focus" };
                                if ui
                                    .add(
                                        StyledButton::new(
                                            tokens,
                                            format!("{play_label} {timer_text}"),
                                            ButtonTone::Ghost,
                                        )
                                        .font_size(11.5)
                                        .monospace()
                                        .text_color(sprint_accent)
                                        .selected_accent(sprint_accent)
                                        .corner_radius(10)
                                        .padding(egui::vec2(6.0, 3.0)),
                                    )
                                    .on_hover_text("Start / pause focus sprint timer")
                                    .clicked()
                                {
                                    actions.toggle_sprint = true;
                                }

                                if ui
                                    .add(
                                        StyledButton::new(
                                            tokens,
                                            format!("{sprint_minutes}m"),
                                            ButtonTone::Secondary,
                                        )
                                        .font_size(10.5)
                                        .fill_override(tokens.bg_input)
                                        .selected_accent(sprint_accent)
                                        .corner_radius(10)
                                        .padding(egui::vec2(7.0, 3.0)),
                                    )
                                    .on_hover_text("Cycle sprint length (5m / 15m / 25m)")
                                    .clicked()
                                {
                                    actions.cycle_sprint_duration = true;
                                }

                                let total_secs = u64::from(sprint_minutes) * 60;
                                if (sprint_running || sprint_remaining_secs != total_secs)
                                    && ui
                                        .add(
                                            StyledButton::new(tokens, "Reset", ButtonTone::Ghost)
                                                .font_size(10.5)
                                                .text_color(tokens.text_muted)
                                                .selected_accent(sprint_accent)
                                                .corner_radius(10)
                                                .padding(egui::vec2(6.0, 3.0)),
                                        )
                                        .on_hover_text("Reset sprint timer")
                                        .clicked()
                                {
                                    actions.reset_sprint = true;
                                }
                            });
                        });

                    // 3. Theme Toggle pill
                    let theme_label = match theme_mode {
                        ThemeMode::Dark => "Dark",
                        ThemeMode::Light => "Light",
                    };
                    if ui
                        .add(
                            StyledButton::new(tokens, theme_label, ButtonTone::Secondary)
                                .font_size(12.0)
                                .corner_radius(16)
                                .padding(egui::vec2(12.0, 5.0)),
                        )
                        .on_hover_text("Switch between Dark and Light theme")
                        .clicked()
                    {
                        actions.toggle_theme = true;
                    }
                });
            });
        });

    set_focus_region_bounds(ui.ctx(), Some(panel_resp.response.rect.bottom()), None);

    actions
}

fn paint_brand_mark(painter: &egui::Painter, rect: Rect, tokens: &ThemeTokens) {
    painter.rect_filled(rect, CornerRadius::same(6), tokens.accent_primary);
    let inner = rect.shrink(5.0);
    let bar = Rect::from_min_max(inner.min, Pos2::new(inner.right(), inner.top() + 3.0));
    painter.rect_filled(bar, CornerRadius::same(1), tokens.accent_sky);

    let cx = rect.center().x;
    let cy = rect.center().y + 1.5;
    let upper_tri = vec![
        Pos2::new(cx + 2.6, inner.top() + 4.5),
        Pos2::new(cx - 4.0, cy + 0.6),
        Pos2::new(cx + 1.2, cy + 0.6),
    ];
    let lower_tri = vec![
        Pos2::new(cx - 1.2, cy - 0.8),
        Pos2::new(cx + 4.0, cy - 0.8),
        Pos2::new(cx - 2.6, inner.bottom()),
    ];
    painter.add(egui::Shape::convex_polygon(
        upper_tri,
        egui::Color32::WHITE,
        Stroke::NONE,
    ));
    painter.add(egui::Shape::convex_polygon(
        lower_tri,
        egui::Color32::WHITE,
        Stroke::NONE,
    ));
}
