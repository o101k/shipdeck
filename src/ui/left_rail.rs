use egui::{Color32, CornerRadius, Frame, Margin, Panel, RichText, ScrollArea, Sense, Stroke, Ui};
use uuid::Uuid;

use crate::mcp::daemon::ServerStatus;
use crate::model::{Mission, MissionStatus, OrchestrationTemplate, RepoProfile};

use super::theme::{ThemeTokens, color_with_alpha};
use super::widgets::status_color;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarFilter {
    #[default]
    Active,
    Done,
    All,
}

pub struct LeftRailActions {
    pub new_pr_review: bool,
    pub select_mission: Option<Uuid>,
    pub delete_mission: Option<Uuid>,
    pub open_repos: bool,
    pub open_templates: bool,
    pub open_mcp: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn render_left_rail(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    missions: &[Mission],
    repos: &[RepoProfile],
    templates: &[OrchestrationTemplate],
    selected_mission_id: Option<Uuid>,
    filter: &mut SidebarFilter,
    in_repos_view: bool,
    in_templates_view: bool,
    in_mcp_view: bool,
    mcp_status: Option<&ServerStatus>,
) -> LeftRailActions {
    let mut actions = LeftRailActions {
        new_pr_review: false,
        select_mission: None,
        delete_mission: None,
        open_repos: false,
        open_templates: false,
        open_mcp: false,
    };

    Panel::left("squaddeck_left_rail")
        .exact_size(250.0)
        .resizable(false)
        .frame(
            Frame::new()
                .fill(tokens.bg_rail)
                .stroke(Stroke::new(1.0, tokens.border_subtle))
                .inner_margin(Margin::same(12)),
        )
        .show(ui, |ui| {
            // 1. Primary CTA Button: + New PR Review
            let cta_btn = egui::Button::new(
                RichText::new("+ New PR Review")
                    .size(13.0)
                    .strong()
                    .color(Color32::WHITE),
            )
            .fill(tokens.accent_primary)
            .stroke(Stroke::new(1.0, tokens.accent_primary_hover))
            .corner_radius(CornerRadius::same(9))
            .min_size(egui::vec2(ui.available_width(), 36.0));

            if ui.add(cta_btn).clicked() {
                actions.new_pr_review = true;
            }

            ui.add_space(12.0);

            // 2. YOUR PRs header + compact filter chips (Active, Done, All)
            ui.label(
                RichText::new("YOUR PRs")
                    .size(11.0)
                    .strong()
                    .color(tokens.text_muted),
            );
            ui.add_space(6.0);

            let active_count = missions
                .iter()
                .filter(|m| m.status != MissionStatus::Done)
                .count();
            let done_count = missions
                .iter()
                .filter(|m| m.status == MissionStatus::Done)
                .count();
            let all_count = missions.len();

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                for (label, count, f) in [
                    ("Active", active_count, SidebarFilter::Active),
                    ("Done", done_count, SidebarFilter::Done),
                    ("All", all_count, SidebarFilter::All),
                ] {
                    let is_active = *filter == f;
                    let fill = if is_active {
                        color_with_alpha(tokens.accent_primary, 38)
                    } else {
                        tokens.bg_surface_elevated
                    };
                    let stroke = if is_active {
                        Stroke::new(1.1, tokens.accent_primary)
                    } else {
                        Stroke::new(1.0, tokens.border_subtle)
                    };
                    let txt_col = if is_active {
                        tokens.text_primary
                    } else {
                        tokens.text_secondary
                    };
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(format!("{label} {count}"))
                                    .size(11.0)
                                    .color(txt_col),
                            )
                            .fill(fill)
                            .stroke(stroke)
                            .corner_radius(CornerRadius::same(12)),
                        )
                        .clicked()
                    {
                        *filter = f;
                    }
                }
            });

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);

            // Reserve space at bottom for the 3 pinned navigation buttons
            let footer_reserve = 132.0;
            let list_height = (ui.available_height() - footer_reserve).max(120.0);

            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), list_height),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ScrollArea::vertical()
                        .id_salt("left_rail_prs_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let filtered: Vec<&Mission> = missions
                                .iter()
                                .filter(|m| match filter {
                                    SidebarFilter::Active => m.status != MissionStatus::Done,
                                    SidebarFilter::Done => m.status == MissionStatus::Done,
                                    SidebarFilter::All => true,
                                })
                                .collect();

                            if filtered.is_empty() {
                                ui.add_space(20.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(
                                        RichText::new("No PRs here yet.")
                                            .size(12.0)
                                            .color(tokens.text_muted),
                                    );
                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new("Click + New PR Review above to start.")
                                            .size(11.0)
                                            .color(tokens.text_muted),
                                    );
                                });
                                return;
                            }

                            for mission in filtered {
                                let is_selected = !in_repos_view
                                    && !in_templates_view
                                    && !in_mcp_view
                                    && selected_mission_id == Some(mission.id);
                                let s_color = status_color(tokens, mission.status);
                                let fill = if is_selected {
                                    color_with_alpha(tokens.accent_primary, 26)
                                } else {
                                    tokens.bg_surface
                                };
                                let stroke = if is_selected {
                                    Stroke::new(1.3, tokens.accent_primary)
                                } else {
                                    Stroke::new(1.0, tokens.border_subtle)
                                };

                                let mut delete_clicked = false;
                                let card = Frame::new()
                                    .fill(fill)
                                    .stroke(stroke)
                                    .corner_radius(CornerRadius::same(9))
                                    .inner_margin(Margin::symmetric(10, 8))
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        // Line 1: colored status dot + 1-line title (+ subtle delete x when selected)
                                        ui.horizontal(|ui| {
                                            let (dot_rect, _) = ui.allocate_exact_size(
                                                egui::vec2(8.0, 14.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().circle_filled(
                                                dot_rect.center(),
                                                3.6,
                                                s_color,
                                            );

                                            if is_selected {
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(egui::Align::Center),
                                                    |ui| {
                                                        if ui
                                                            .add(
                                                                egui::Button::new(
                                                                    RichText::new("×")
                                                                        .size(12.0)
                                                                        .color(tokens.text_muted),
                                                                )
                                                                .fill(Color32::TRANSPARENT)
                                                                .stroke(Stroke::NONE)
                                                                .min_size(egui::vec2(18.0, 18.0)),
                                                            )
                                                            .on_hover_text("Delete PR review")
                                                            .clicked()
                                                        {
                                                            delete_clicked = true;
                                                        }

                                                        ui.with_layout(
                                                            egui::Layout::left_to_right(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                let title_text =
                                                                    display_mission_title(
                                                                        mission, templates,
                                                                    );
                                                                ui.add(
                                                                    egui::Label::new(
                                                                        RichText::new(title_text)
                                                                            .size(12.5)
                                                                            .strong()
                                                                            .color(
                                                                                tokens.text_primary,
                                                                            ),
                                                                    )
                                                                    .truncate()
                                                                    .selectable(false),
                                                                );
                                                            },
                                                        );
                                                    },
                                                );
                                            } else {
                                                let title_text =
                                                    display_mission_title(mission, templates);
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(title_text)
                                                            .size(12.5)
                                                            .strong()
                                                            .color(tokens.text_primary),
                                                    )
                                                    .truncate()
                                                    .selectable(false),
                                                );
                                            }
                                        });

                                        ui.add_space(4.0);

                                        // Line 2: repo name pill + calm status label (To Do / Sent / Done)
                                        ui.horizontal(|ui| {
                                            let repo_name = mission
                                                .repo_id
                                                .and_then(|id| repos.iter().find(|r| r.id == id))
                                                .map(|r| r.name.as_str())
                                                .unwrap_or("Pick repo");

                                            Frame::new()
                                                .fill(tokens.bg_input)
                                                .corner_radius(CornerRadius::same(5))
                                                .inner_margin(Margin::symmetric(6, 2))
                                                .show(ui, |ui| {
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(repo_name)
                                                                .size(10.5)
                                                                .color(tokens.text_secondary),
                                                        )
                                                        .selectable(false),
                                                    );
                                                });

                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(calm_status_label(
                                                                mission.status,
                                                            ))
                                                            .size(10.5)
                                                            .strong()
                                                            .color(s_color),
                                                        )
                                                        .selectable(false),
                                                    );
                                                },
                                            );
                                        });
                                    });

                                if delete_clicked {
                                    actions.delete_mission = Some(mission.id);
                                } else if card.response.interact(Sense::click()).clicked() {
                                    actions.select_mission = Some(mission.id);
                                }
                                ui.add_space(6.0);
                            }
                        });
                },
            );

            // 3. Pinned bottom navigation buttons: My Repos, My Templates, MCP Server
            ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;

                let dot_color = match mcp_status {
                    Some(ServerStatus::Running(_)) => tokens.accent_mint,
                    Some(ServerStatus::PortBusy(_)) => tokens.accent_coral,
                    Some(ServerStatus::Stopped) | None => tokens.text_muted,
                };
                if nav_button_with_dot(ui, tokens, "MCP Server", in_mcp_view, dot_color).clicked() {
                    actions.open_mcp = true;
                }

                if nav_button(
                    ui,
                    tokens,
                    &format!("My Templates ({})", templates.len()),
                    in_templates_view,
                )
                .clicked()
                {
                    actions.open_templates = true;
                }

                if nav_button(
                    ui,
                    tokens,
                    &format!("My Repos ({})", repos.len()),
                    in_repos_view,
                )
                .clicked()
                {
                    actions.open_repos = true;
                }

                ui.separator();
            });
        });

    actions
}

fn display_mission_title(mission: &Mission, templates: &[OrchestrationTemplate]) -> String {
    let trimmed = mission.title.trim();
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    if let Some(first_check) = mission.extra_checks.iter().find(|c| !c.trim().is_empty()) {
        return first_check.trim().to_string();
    }
    if let Some(tpl) = mission
        .template_id
        .and_then(|tid| templates.iter().find(|t| t.id == tid))
        && !tpl.name.trim().is_empty()
    {
        return tpl.name.trim().to_string();
    }
    if !mission.pr_ref.trim().is_empty() {
        return format!("PR {}", mission.pr_ref.trim());
    }
    if !mission.branch.trim().is_empty() {
        return mission.branch.trim().to_string();
    }
    "New PR Review".to_string()
}

fn calm_status_label(status: MissionStatus) -> &'static str {
    match status {
        MissionStatus::Queued => "To Do",
        MissionStatus::Dispatched => "Sent",
        MissionStatus::Reviewing => "Reviewing",
        MissionStatus::Done => "Done",
    }
}

fn nav_button(ui: &mut Ui, tokens: &ThemeTokens, label: &str, active: bool) -> egui::Response {
    let fill = if active {
        color_with_alpha(tokens.accent_primary, 36)
    } else {
        tokens.bg_surface_elevated
    };
    let stroke = if active {
        Stroke::new(1.2, tokens.accent_primary)
    } else {
        Stroke::new(1.0, tokens.border_subtle)
    };
    let text_col = if active {
        tokens.text_primary
    } else {
        tokens.text_secondary
    };
    ui.add(
        egui::Button::new(RichText::new(label).size(12.0).strong().color(text_col))
            .fill(fill)
            .stroke(stroke)
            .corner_radius(CornerRadius::same(8))
            .min_size(egui::vec2(ui.available_width(), 32.0)),
    )
}

fn nav_button_with_dot(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    label: &str,
    active: bool,
    dot_color: Color32,
) -> egui::Response {
    let resp = nav_button(ui, tokens, label, active);
    if ui.is_rect_visible(resp.rect) {
        let dot_center = egui::Pos2::new(resp.rect.left() + 16.0, resp.rect.center().y);
        ui.painter().circle_filled(dot_center, 3.8, dot_color);
    }
    resp
}
