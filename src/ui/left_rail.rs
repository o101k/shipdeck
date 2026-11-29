use egui::{Color32, CornerRadius, Frame, Margin, Panel, RichText, ScrollArea, Sense, Stroke, Ui};
use uuid::Uuid;

use crate::mcp::daemon::ServerStatus;
use crate::model::{Mission, MissionStatus, OrchestrationTemplate, RepoProfile};

use super::theme::{ThemeTokens, color_with_alpha};
use super::widgets::{
    ButtonTone, StyledButton, claim_focus_slot, finalize_interactive_response,
    handle_horizontal_group_arrows, set_focus_region_bounds, shortcut_label, status_color,
};

pub const FOCUS_SLOT_NEW_PR_BTN: &str = "left_rail_new_pr_btn";
pub const FOCUS_SLOT_FIRST_PR_CARD: &str = "left_rail_first_pr_card";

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

    let panel_resp = Panel::left("squaddeck_left_rail")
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
            let new_pr_resp = ui
                .add(
                    StyledButton::new(tokens, "+ New PR Review", ButtonTone::Primary)
                        .font_size(13.0)
                        .strong()
                        .corner_radius(9)
                        .min_size(egui::vec2(ui.available_width(), 36.0)),
                )
                .on_hover_text(format!("Start a new PR review ({})", shortcut_label("N")));
            claim_focus_slot(ui, &new_pr_resp, FOCUS_SLOT_NEW_PR_BTN);
            if new_pr_resp.clicked() {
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
                let mut filter_items = Vec::with_capacity(3);
                for (label, count, f) in [
                    ("Active", active_count, SidebarFilter::Active),
                    ("Done", done_count, SidebarFilter::Done),
                    ("All", all_count, SidebarFilter::All),
                ] {
                    let is_active = *filter == f;
                    let f_resp = ui.add(
                        StyledButton::new(
                            tokens,
                            format!("{label} {count}"),
                            ButtonTone::Secondary,
                        )
                        .font_size(11.0)
                        .selected(is_active)
                        .corner_radius(12)
                        .padding(egui::vec2(9.0, 4.0)),
                    );
                    filter_items.push((f_resp.id, f_resp.enabled()));
                    if f_resp.clicked() {
                        *filter = f;
                    }
                }
                handle_horizontal_group_arrows(ui, &filter_items);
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

                            for (card_idx, mission) in filtered.into_iter().enumerate() {
                                let is_selected = !in_repos_view
                                    && !in_templates_view
                                    && !in_mcp_view
                                    && selected_mission_id == Some(mission.id);
                                let s_color = status_color(tokens, mission.status);
                                let title_text =
                                    mission.display_label(templates, "New PR Review");
                                let repo_name = mission
                                    .repo_id
                                    .and_then(|id| repos.iter().find(|r| r.id == id))
                                    .map(|r| r.name.as_str())
                                    .unwrap_or("Pick repo");
                                let status_text = calm_status_label(mission.status);

                                let radius = CornerRadius::same(9);
                                let mut prepared = Frame::new()
                                    .fill(Color32::TRANSPARENT)
                                    .stroke(Stroke::new(
                                        if is_selected { 1.3 } else { 1.0 },
                                        Color32::TRANSPARENT,
                                    ))
                                    .corner_radius(radius)
                                    .inner_margin(Margin::symmetric(10, 8))
                                    .begin(ui);

                                prepared
                                    .content_ui
                                    .set_min_width(prepared.content_ui.available_width());

                                let mut delete_slot_rect = None;

                                // Line 1: colored status dot + 1-line title (+ reserved slot for delete × when selected)
                                prepared.content_ui.horizontal(|ui| {
                                    let (dot_rect, _) = ui.allocate_exact_size(
                                        egui::vec2(8.0, 14.0),
                                        Sense::hover(),
                                    );
                                    ui.painter().circle_filled(dot_rect.center(), 3.6, s_color);

                                    if is_selected {
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                let (slot, _) = ui.allocate_exact_size(
                                                    egui::vec2(20.0, 20.0),
                                                    Sense::hover(),
                                                );
                                                delete_slot_rect = Some(slot);

                                                ui.with_layout(
                                                    egui::Layout::left_to_right(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(&title_text)
                                                                    .size(12.5)
                                                                    .strong()
                                                                    .color(tokens.text_primary),
                                                            )
                                                            .truncate()
                                                            .selectable(false),
                                                        );
                                                    },
                                                );
                                            },
                                        );
                                    } else {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&title_text)
                                                    .size(12.5)
                                                    .strong()
                                                    .color(tokens.text_primary),
                                            )
                                            .truncate()
                                            .selectable(false),
                                        );
                                    }
                                });

                                prepared.content_ui.add_space(4.0);

                                // Line 2: repo name pill + calm status label (To Do / Sent / Done)
                                prepared.content_ui.horizontal(|ui| {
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
                                                    RichText::new(status_text)
                                                        .size(10.5)
                                                        .strong()
                                                        .color(s_color),
                                                )
                                                .selectable(false),
                                            );
                                        },
                                    );
                                });

                                let outer_rect =
                                    prepared.frame.outer_rect(prepared.content_ui.min_rect());
                                let card_resp = ui.allocate_rect(outer_rect, Sense::click());
                                let hovered = card_resp.enabled() && card_resp.hovered();
                                let pressed =
                                    card_resp.enabled() && card_resp.is_pointer_button_down_on();

                                prepared.frame.fill = if pressed {
                                    color_with_alpha(
                                        tokens.accent_primary,
                                        if tokens.is_dark { 50 } else { 38 },
                                    )
                                } else if is_selected {
                                    color_with_alpha(
                                        tokens.accent_primary,
                                        if hovered { 38 } else { 26 },
                                    )
                                } else if hovered {
                                    tokens.hover_surface()
                                } else {
                                    tokens.bg_surface
                                };
                                prepared.frame.stroke = if pressed || is_selected {
                                    Stroke::new(1.35, tokens.accent_primary)
                                } else if hovered {
                                    Stroke::new(1.15, tokens.accent_primary)
                                } else {
                                    Stroke::new(1.0, tokens.border_subtle)
                                };
                                prepared.paint(ui);

                                let card_acc_label =
                                    format!("PR Review: {title_text} ({repo_name}, {status_text})");
                                card_resp.widget_info(|| {
                                    egui::WidgetInfo::selected(
                                        egui::Role::Button,
                                        ui.is_enabled(),
                                        is_selected,
                                        &card_acc_label,
                                    )
                                });
                                finalize_interactive_response(ui, &card_resp, radius, tokens, false);
                                if card_idx == 0 {
                                    claim_focus_slot(ui, &card_resp, FOCUS_SLOT_FIRST_PR_CARD);
                                }

                                // Render the delete button AFTER the card interaction via `new_child`
                                // so it sits on top in hit-testing, follows the card cleanly in Tab order,
                                // and does NOT rewind the parent Ui's vertical cursor (unlike `ui.put`).
                                let mut delete_clicked = false;
                                if let Some(slot) = delete_slot_rect {
                                    let mut del_ui = ui.new_child(
                                        egui::UiBuilder::new().max_rect(slot).layout(
                                            egui::Layout::centered_and_justified(
                                                egui::Direction::TopDown,
                                            ),
                                        ),
                                    );
                                    let del_resp = del_ui
                                        .add(
                                            StyledButton::new(tokens, "×", ButtonTone::Ghost)
                                                .font_size(12.0)
                                                .text_color(tokens.text_muted)
                                                .selected_accent(tokens.accent_coral)
                                                .corner_radius(6)
                                                .min_size(egui::vec2(20.0, 20.0))
                                                .padding(egui::vec2(4.0, 2.0))
                                                .accessible_label(format!(
                                                    "Delete PR review: {title_text}"
                                                )),
                                        )
                                        .on_hover_text("Delete PR review");
                                    if del_resp.clicked() {
                                        delete_clicked = true;
                                    }
                                }

                                if delete_clicked {
                                    actions.delete_mission = Some(mission.id);
                                } else if card_resp.clicked() {
                                    actions.select_mission = Some(mission.id);
                                }
                                ui.add_space(6.0);
                            }
                        });
                },
            );

            // 3. Pinned bottom navigation buttons in natural top-to-bottom visual & Tab order:
            // My Repos -> My Templates -> MCP Server
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.separator();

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

                let dot_color = match mcp_status {
                    Some(ServerStatus::Running(_)) => tokens.accent_mint,
                    Some(ServerStatus::PortBusy(_)) => tokens.accent_coral,
                    Some(ServerStatus::Stopped) | None => tokens.text_muted,
                };
                if nav_button_with_dot(ui, tokens, "MCP Server", in_mcp_view, dot_color).clicked() {
                    actions.open_mcp = true;
                }
            });
        });

    set_focus_region_bounds(ui.ctx(), None, Some(panel_resp.response.rect.right()));

    actions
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
    ui.add(
        StyledButton::new(tokens, label, ButtonTone::Secondary)
            .font_size(12.0)
            .strong()
            .selected(active)
            .corner_radius(8)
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
        let press_y = if resp.is_pointer_button_down_on() {
            1.0
        } else {
            0.0
        };
        let dot_center = egui::Pos2::new(resp.rect.left() + 16.0, resp.rect.center().y + press_y);
        ui.painter().circle_filled(dot_center, 3.8, dot_color);
    }
    resp
}
