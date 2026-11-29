use egui::{CornerRadius, Margin, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui};

use super::theme::{ThemeTokens, color_with_alpha, semibold_family};
use super::widgets::{
    InteractiveCardStyle, badge_pill, claim_form_entry_focus, handle_horizontal_group_arrows,
    interactive_card, shortcut_label,
};

pub struct HomeSummary {
    pub active_prs: usize,
    pub repo_count: usize,
    pub template_count: usize,
    pub cleared_today: u32,
    pub daily_goal: u32,
    pub last_killed_port: Option<u16>,
}

pub struct HomeActions {
    pub open_squaddeck: bool,
    pub open_ports_config: bool,
}

impl HomeActions {
    fn empty() -> Self {
        Self {
            open_squaddeck: false,
            open_ports_config: false,
        }
    }
}

pub fn render_home(ui: &mut Ui, tokens: &ThemeTokens, summary: &HomeSummary) -> HomeActions {
    let mut actions = HomeActions::empty();

    ScrollArea::vertical()
        .id_salt("home_apps_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_space(10.0);

            // Header
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.label(
                    RichText::new("Your Apps")
                        .size(22.0)
                        .family(semibold_family())
                        .color(tokens.text_primary),
                );
                badge_pill(ui, "2 APPS", tokens.accent_primary);
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "Pick a tool to open. Switch anytime from the top bar or {}.",
                    shortcut_label("K")
                ))
                .size(13.0)
                .color(tokens.text_secondary),
            );

            ui.add_space(20.0);

            // 2-column grid of app tiles
            let mut tile_items: Vec<(egui::Id, bool)> = Vec::with_capacity(2);
            ui.columns(2, |cols| {
                // Tile 1: SquadDeck
                {
                    let ui = &mut cols[0];
                    let pr_word = if summary.active_prs == 1 { "PR" } else { "PRs" };
                    let footer_meta = if summary.cleared_today > 0 {
                        format!(
                            "{} active {pr_word}  ·  {} repos  ·  {}/{} today",
                            summary.active_prs,
                            summary.repo_count,
                            summary.cleared_today,
                            summary.daily_goal.max(1)
                        )
                    } else {
                        format!(
                            "{} active {pr_word}  ·  {} repos  ·  {} templates",
                            summary.active_prs, summary.repo_count, summary.template_count
                        )
                    };

                    let resp = interactive_card(
                        ui,
                        tokens,
                        InteractiveCardStyle::new(tokens.accent_primary)
                            .corner_radius(12)
                            .inner_margin(Margin::same(18))
                            .idle_fill(tokens.bg_surface),
                        "Open SquadDeck",
                        |ui| {
                            ui.horizontal(|ui| {
                                let (icon_rect, _) = ui.allocate_exact_size(
                                    egui::vec2(40.0, 40.0),
                                    Sense::hover(),
                                );
                                paint_squaddeck_tile_icon(ui, icon_rect, tokens);
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        badge_pill(ui, "PR REVIEWS", tokens.accent_primary);
                                    },
                                );
                            });

                            ui.add_space(14.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new("SquadDeck")
                                        .size(16.5)
                                        .family(semibold_family())
                                        .color(tokens.text_primary),
                                )
                                .selectable(false),
                            );
                            ui.add_space(5.0);

                            ui.allocate_ui_with_layout(
                                egui::vec2(ui.available_width(), 40.0),
                                egui::Layout::top_down(egui::Align::LEFT),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(
                                                "Multi-repo PR review assistant, checklists, and AI agent squad orchestrator.",
                                            )
                                            .size(12.5)
                                            .color(tokens.text_secondary),
                                        )
                                        .wrap()
                                        .selectable(false),
                                    );
                                },
                            );

                            ui.add_space(10.0);
                            ui.separator();
                            ui.add_space(6.0);

                            ui.horizontal(|ui| {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new("Open ->")
                                                    .size(12.0)
                                                    .family(semibold_family())
                                                    .color(tokens.accent_primary),
                                            )
                                            .selectable(false),
                                        );
                                        ui.with_layout(
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&footer_meta)
                                                            .size(11.5)
                                                            .color(tokens.text_muted),
                                                    )
                                                    .truncate()
                                                    .selectable(false),
                                                );
                                            },
                                        );
                                    },
                                );
                            });
                        },
                    );
                    claim_form_entry_focus(ui, &resp);
                    tile_items.push((resp.id, resp.enabled()));
                    if resp.clicked() {
                        actions.open_squaddeck = true;
                    }
                }

                // Tile 2: PortsConfig
                {
                    let ui = &mut cols[1];
                    let footer_meta = match summary.last_killed_port {
                        Some(port) => format!("Last killed :{port}  ·  Local TCP"),
                        None => "Kill process by port  ·  Local TCP".to_string(),
                    };

                    let resp = interactive_card(
                        ui,
                        tokens,
                        InteractiveCardStyle::new(tokens.accent_sky)
                            .corner_radius(12)
                            .inner_margin(Margin::same(18))
                            .idle_fill(tokens.bg_surface),
                        "Open PortsConfig",
                        |ui| {
                            ui.horizontal(|ui| {
                                let (icon_rect, _) = ui.allocate_exact_size(
                                    egui::vec2(40.0, 40.0),
                                    Sense::hover(),
                                );
                                paint_ports_tile_icon(ui, icon_rect, tokens);
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        badge_pill(ui, "DEV TOOLS", tokens.accent_sky);
                                    },
                                );
                            });

                            ui.add_space(14.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new("PortsConfig")
                                        .size(16.5)
                                        .family(semibold_family())
                                        .color(tokens.text_primary),
                                )
                                .selectable(false),
                            );
                            ui.add_space(5.0);

                            ui.allocate_ui_with_layout(
                                egui::vec2(ui.available_width(), 40.0),
                                egui::Layout::top_down(egui::Align::LEFT),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(
                                                "Free up local TCP ports quickly by terminating the process listening on a port.",
                                            )
                                            .size(12.5)
                                            .color(tokens.text_secondary),
                                        )
                                        .wrap()
                                        .selectable(false),
                                    );
                                },
                            );

                            ui.add_space(10.0);
                            ui.separator();
                            ui.add_space(6.0);

                            ui.horizontal(|ui| {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new("Open ->")
                                                    .size(12.0)
                                                    .family(semibold_family())
                                                    .color(tokens.accent_sky),
                                            )
                                            .selectable(false),
                                        );
                                        ui.with_layout(
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&footer_meta)
                                                            .size(11.5)
                                                            .color(tokens.text_muted),
                                                    )
                                                    .truncate()
                                                    .selectable(false),
                                                );
                                            },
                                        );
                                    },
                                );
                            });
                        },
                    );
                    tile_items.push((resp.id, resp.enabled()));
                    if resp.clicked() {
                        actions.open_ports_config = true;
                    }
                }
            });

            handle_horizontal_group_arrows(ui, &tile_items);
        });

    actions
}

fn paint_squaddeck_tile_icon(ui: &Ui, rect: Rect, tokens: &ThemeTokens) {
    let painter = ui.painter();
    let radius = CornerRadius::same(10);
    let fill = color_with_alpha(tokens.accent_primary, if tokens.is_dark { 36 } else { 24 });
    let stroke = Stroke::new(1.0, color_with_alpha(tokens.accent_primary, 110));
    painter.rect_filled(rect, radius, fill);
    painter.rect_stroke(rect, radius, stroke, StrokeKind::Inside);

    let inner = rect.shrink(9.0);
    let bar = Rect::from_min_max(inner.min, Pos2::new(inner.right(), inner.top() + 3.5));
    painter.rect_filled(bar, CornerRadius::same(2), tokens.accent_sky);

    let cx = rect.center().x;
    let cy = rect.center().y + 2.5;
    let upper_tri = vec![
        Pos2::new(cx + 3.6, inner.top() + 5.5),
        Pos2::new(cx - 5.2, cy + 0.8),
        Pos2::new(cx + 1.5, cy + 0.8),
    ];
    let lower_tri = vec![
        Pos2::new(cx - 1.5, cy - 1.0),
        Pos2::new(cx + 5.2, cy - 1.0),
        Pos2::new(cx - 3.6, inner.bottom()),
    ];
    painter.add(egui::Shape::convex_polygon(
        upper_tri,
        tokens.accent_primary,
        Stroke::NONE,
    ));
    painter.add(egui::Shape::convex_polygon(
        lower_tri,
        tokens.accent_primary,
        Stroke::NONE,
    ));
}

fn paint_ports_tile_icon(ui: &Ui, rect: Rect, tokens: &ThemeTokens) {
    let painter = ui.painter();
    let radius = CornerRadius::same(10);
    let accent = tokens.accent_sky;
    let fill = color_with_alpha(accent, if tokens.is_dark { 34 } else { 22 });
    let stroke = Stroke::new(1.0, color_with_alpha(accent, 110));
    painter.rect_filled(rect, radius, fill);
    painter.rect_stroke(rect, radius, stroke, StrokeKind::Inside);

    // Clean geometric socket / port plug mark
    let c = rect.center();
    let ring_r = 9.0;
    painter.circle_stroke(c, ring_r, Stroke::new(2.0, accent));
    // Two prongs / terminals inside the port socket
    let pin_stroke = Stroke::new(2.0, accent);
    painter.line_segment(
        [Pos2::new(c.x - 3.2, c.y - 3.2), Pos2::new(c.x - 3.2, c.y + 1.2)],
        pin_stroke,
    );
    painter.line_segment(
        [Pos2::new(c.x + 3.2, c.y - 3.2), Pos2::new(c.x + 3.2, c.y + 1.2)],
        pin_stroke,
    );
    painter.circle_filled(Pos2::new(c.x, c.y + 4.4), 1.6, tokens.accent_coral);
}
