use egui::{CornerRadius, Margin, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui};

use super::find_in_page::{FindAxis, searchable_scroll_area};
use super::icon::UiIcon;
use super::theme::{ThemeTokens, color_with_alpha, semibold_family};
use super::widgets::{
    ButtonTone, InteractiveCardStyle, StyledButton, claim_form_entry_focus,
    handle_horizontal_group_arrows, interactive_card, right_aligned_horizontal, shortcut_label,
};

pub struct HomeActions {
    pub open_missions: bool,
    pub open_ports_config: bool,
    pub new_task: bool,
    pub open_palette: bool,
    pub resume_task: bool,
}

impl HomeActions {
    fn empty() -> Self {
        Self {
            open_missions: false,
            open_ports_config: false,
            new_task: false,
            open_palette: false,
            resume_task: false,
        }
    }
}

pub struct HomeTask {
    pub title: String,
    pub repo: String,
    pub step: String,
}

pub fn render_home(ui: &mut Ui, tokens: &ThemeTokens, task: Option<HomeTask>) -> HomeActions {
    let mut actions = HomeActions::empty();

    searchable_scroll_area(
        ScrollArea::vertical()
            .id_salt("home_apps_scroll")
            .auto_shrink([false, false]),
        ui,
        "home_apps_scroll",
        FindAxis::Vertical,
        |ui| {
            ui.add_space(10.0);

            // Header
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Apps")
                        .size(20.0)
                        .family(semibold_family())
                        .color(tokens.text_primary),
                );
                right_aligned_horizontal(ui, "home_quick_actions", |ui| {
                    let new = ui.add(
                        StyledButton::new(
                            tokens,
                            format!("New Task    {}", shortcut_label("N")),
                            ButtonTone::Primary,
                        )
                        .accessible_label("New Task")
                        .font_size(13.0)
                        .strong()
                        .corner_radius(9)
                        .min_size(egui::vec2(170.0, 36.0)),
                    );
                    if new.clicked() {
                        actions.new_task = true;
                    }
                    let search = ui.add(
                        StyledButton::new(
                            tokens,
                            format!("Search tasks & commands    {}", shortcut_label("K")),
                            ButtonTone::Secondary,
                        )
                        .accessible_label("Search tasks & commands")
                        .font_size(13.0)
                        .strong()
                        .corner_radius(9)
                        .min_size(egui::vec2(280.0, 36.0)),
                    );
                    if search.clicked() {
                        actions.open_palette = true;
                    }
                });
            });
            ui.add_space(10.0);
            if let Some(task) = task {
                let title = truncate_label(&task.title, 54);
                let repo = truncate_label(&task.repo, 34);
                let resume = ui.add(
                    StyledButton::new(
                        tokens,
                        format!("Resume: {title}  ·  {repo}  ·  {}", task.step),
                        ButtonTone::SoftAccent(tokens.accent_primary),
                    )
                    .trailing_icon(UiIcon::arrow_right())
                    .font_size(13.0)
                    .corner_radius(9)
                    .min_size(egui::vec2(ui.available_width(), 36.0)),
                );
                if resume.clicked() {
                    actions.resume_task = true;
                }
                ui.add_space(12.0);
            }

            // 2-column grid of app tiles
            let mut tile_items: Vec<(egui::Id, bool)> = Vec::with_capacity(2);
            ui.columns(2, |cols| {
                // Tile 1: Missions
                {
                    let ui = &mut cols[0];
                    let resp = interactive_card(
                        ui,
                        tokens,
                        InteractiveCardStyle::new(tokens.accent_primary)
                            .corner_radius(12)
                            .inner_margin(Margin::same(16))
                            .idle_fill(tokens.bg_surface),
                        "Open Tasks",
                        |ui| {
                            let (icon_rect, _) =
                                ui.allocate_exact_size(egui::vec2(38.0, 38.0), Sense::hover());
                            paint_missions_tile_icon(ui, icon_rect, tokens);

                            ui.add_space(12.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new("Tasks")
                                        .size(16.0)
                                        .family(semibold_family())
                                        .color(tokens.text_primary),
                                )
                                .selectable(false),
                            );
                            ui.add_space(3.0);

                            ui.add(
                                egui::Label::new(
                                    RichText::new("Task briefs, playbooks & multi-pass tracking.")
                                        .size(12.5)
                                        .color(tokens.text_secondary),
                                )
                                .truncate()
                                .selectable(false),
                            );
                        },
                    );
                    claim_form_entry_focus(ui, &resp);
                    tile_items.push((resp.id, resp.enabled()));
                    if resp.clicked() {
                        actions.open_missions = true;
                    }
                }

                // Tile 2: PortsConfig
                {
                    let ui = &mut cols[1];
                    let resp = interactive_card(
                        ui,
                        tokens,
                        InteractiveCardStyle::new(tokens.accent_sky)
                            .corner_radius(12)
                            .inner_margin(Margin::same(16))
                            .idle_fill(tokens.bg_surface),
                        "Open PortsConfig",
                        |ui| {
                            let (icon_rect, _) =
                                ui.allocate_exact_size(egui::vec2(38.0, 38.0), Sense::hover());
                            paint_ports_tile_icon(ui, icon_rect, tokens);

                            ui.add_space(12.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new("PortsConfig")
                                        .size(16.0)
                                        .family(semibold_family())
                                        .color(tokens.text_primary),
                                )
                                .selectable(false),
                            );
                            ui.add_space(3.0);

                            ui.add(
                                egui::Label::new(
                                    RichText::new("Kill process by TCP port.")
                                        .size(12.5)
                                        .color(tokens.text_secondary),
                                )
                                .truncate()
                                .selectable(false),
                            );
                        },
                    );
                    tile_items.push((resp.id, resp.enabled()));
                    if resp.clicked() {
                        actions.open_ports_config = true;
                    }
                }
            });

            handle_horizontal_group_arrows(ui, &tile_items);
        },
    );

    actions
}

fn truncate_label(value: &str, max_chars: usize) -> String {
    let normalized = value.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = normalized.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

fn paint_missions_tile_icon(ui: &Ui, rect: Rect, tokens: &ThemeTokens) {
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
