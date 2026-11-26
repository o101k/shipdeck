use egui::{CornerRadius, Frame, Margin, Panel, Pos2, Rect, RichText, Sense, Stroke, Ui};

use crate::model::{ActiveTab, ThemeMode};

use super::theme::{ThemeTokens, color_with_alpha};
use super::widgets::{animated_progress_bar, keycap, shortcut_label};

pub struct TopBarActions {
    pub open_command_palette: bool,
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
    active_tab: &mut ActiveTab,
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
        open_command_palette: false,
        toggle_theme: false,
        cycle_daily_goal: false,
        toggle_sprint: false,
        cycle_sprint_duration: false,
        reset_sprint: false,
    };

    Panel::top("squaddeck_top_bar")
        .exact_size(48.0)
        .frame(
            Frame::new()
                .fill(tokens.bg_rail)
                .stroke(Stroke::new(1.0, tokens.border_subtle))
                .inner_margin(Margin::symmetric(14, 6)),
        )
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                // Brand mark + Title
                let (mark_rect, _) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), Sense::hover());
                paint_brand_mark(ui.painter(), mark_rect, tokens);
                ui.label(
                    RichText::new("SquadDeck")
                        .size(15.5)
                        .strong()
                        .color(tokens.text_primary),
                );
                ui.add_space(10.0);

                // 4 pill navigation tabs
                for tab in ActiveTab::all() {
                    let is_active = *active_tab == *tab;
                    let fill = if is_active {
                        color_with_alpha(tokens.accent_primary, 42)
                    } else {
                        tokens.bg_rail
                    };
                    let stroke = if is_active {
                        Stroke::new(1.2, tokens.accent_primary)
                    } else {
                        Stroke::new(1.0, tokens.border_subtle)
                    };
                    let text_col = if is_active {
                        tokens.text_primary
                    } else {
                        tokens.text_secondary
                    };
                    let btn = egui::Button::new(RichText::new(tab.label()).size(12.5).color(text_col))
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(CornerRadius::same(16));
                    if ui.add(btn).clicked() {
                        *active_tab = *tab;
                    }
                }

                // Right cluster
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;

                    // Theme toggle button
                    let theme_label = match theme_mode {
                        ThemeMode::Dark => "Dark",
                        ThemeMode::Light => "Light",
                    };
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(theme_label)
                                    .size(12.0)
                                    .color(tokens.text_secondary),
                            )
                            .fill(tokens.bg_surface_elevated)
                            .stroke(Stroke::new(1.0, tokens.border_subtle))
                            .corner_radius(CornerRadius::same(16)),
                        )
                        .on_hover_text("Toggle Dark / Light theme")
                        .clicked()
                    {
                        actions.toggle_theme = true;
                    }

                    // Search / Jump button with Cmd+K / Ctrl+K keycap
                    // Note: parent layout is right_to_left, so inner `ui.horizontal` places items rightmost-first.
                    let search_resp = Frame::new()
                        .fill(tokens.bg_surface_elevated)
                        .stroke(Stroke::new(1.0, tokens.border_subtle))
                        .corner_radius(CornerRadius::same(16))
                        .inner_margin(Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                keycap(ui, tokens, &shortcut_label("K"));
                                ui.label(
                                    RichText::new("Search / Jump")
                                        .size(12.0)
                                        .color(tokens.text_secondary),
                                );
                            });
                        })
                        .response
                        .interact(Sense::click());
                    if search_resp.clicked() {
                        actions.open_command_palette = true;
                    }

                    // ADHD Focus Sprint Pill
                    let mins = sprint_remaining_secs / 60;
                    let secs = sprint_remaining_secs % 60;
                    let timer_text = format!("{mins:02}:{secs:02}");
                    let sprint_accent = if sprint_running {
                        tokens.accent_amber
                    } else {
                        tokens.accent_sky
                    };

                    Frame::new()
                        .fill(color_with_alpha(sprint_accent, if sprint_running { 34 } else { 20 }))
                        .stroke(Stroke::new(1.0, color_with_alpha(sprint_accent, 110)))
                        .corner_radius(CornerRadius::same(16))
                        .inner_margin(Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 5.0;
                                let total_secs = u64::from(sprint_minutes) * 60;
                                if (sprint_running || sprint_remaining_secs != total_secs)
                                    && ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("R")
                                                    .size(10.5)
                                                    .color(tokens.text_muted),
                                            )
                                            .fill(egui::Color32::TRANSPARENT)
                                            .stroke(Stroke::NONE),
                                        )
                                        .on_hover_text("Reset sprint timer")
                                        .clicked()
                                {
                                    actions.reset_sprint = true;
                                }

                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(format!("{sprint_minutes}m"))
                                                .size(10.5)
                                                .color(tokens.text_secondary),
                                        )
                                        .fill(tokens.bg_input)
                                        .stroke(Stroke::new(0.8, tokens.border_subtle))
                                        .corner_radius(CornerRadius::same(10)),
                                    )
                                    .on_hover_text("Cycle sprint length (5m / 15m / 25m)")
                                    .clicked()
                                {
                                    actions.cycle_sprint_duration = true;
                                }

                                let play_label = if sprint_running { "Pause" } else { "Focus" };
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(format!("{play_label} {timer_text}"))
                                                .size(11.5)
                                                .strong()
                                                .monospace()
                                                .color(sprint_accent),
                                        )
                                        .fill(egui::Color32::TRANSPARENT)
                                        .stroke(Stroke::NONE),
                                    )
                                    .on_hover_text("Start / pause ADHD Focus Sprint timer")
                                    .clicked()
                                {
                                    actions.toggle_sprint = true;
                                }
                            });
                        });

                    // Daily Momentum Pill
                    let goal_display = daily_goal.max(1);
                    let momentum_resp = Frame::new()
                        .fill(tokens.bg_surface_elevated)
                        .stroke(Stroke::new(1.0, tokens.border_subtle))
                        .corner_radius(CornerRadius::same(16))
                        .inner_margin(Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 7.0;
                                if streak_days > 0 {
                                    ui.label(
                                        RichText::new(format!("{streak_days}d streak"))
                                            .size(11.0)
                                            .color(tokens.accent_amber),
                                    );
                                }
                                ui.label(
                                    RichText::new(format!("{cleared_today}/{goal_display}"))
                                        .size(11.5)
                                        .strong()
                                        .color(tokens.text_primary),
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
                        })
                        .response
                        .interact(Sense::click())
                        .on_hover_text("Click to cycle daily goal (3 -> 5 -> 8 -> 10)");
                    if momentum_resp.clicked() {
                        actions.cycle_daily_goal = true;
                    }
                });
            });
        });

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
