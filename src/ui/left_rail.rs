use egui::{CornerRadius, Frame, Margin, Panel, RichText, ScrollArea, Sense, Stroke, Ui};
use uuid::Uuid;

use crate::model::{Mission, MissionStatus, RepoProfile};

use super::theme::{ThemeTokens, color_with_alpha};
use super::widgets::status_color;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QueueFilter {
    #[default]
    All,
    Status(MissionStatus),
}

pub struct LeftRailActions {
    pub quick_add_submitted: Option<String>,
    pub select_mission: Option<Uuid>,
    pub cycle_status: Option<Uuid>,
    pub delete_mission: Option<Uuid>,
}

#[allow(clippy::too_many_arguments)]
pub fn render_left_rail(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    missions: &[Mission],
    repos: &[RepoProfile],
    selected_mission_id: Option<Uuid>,
    quick_add_input: &mut String,
    focus_quick_add: &mut bool,
    filter: &mut QueueFilter,
) -> LeftRailActions {
    let mut actions = LeftRailActions {
        quick_add_submitted: None,
        select_mission: None,
        cycle_status: None,
        delete_mission: None,
    };

    Panel::left("squaddeck_left_rail")
        .exact_size(265.0)
        .resizable(false)
        .frame(
            Frame::new()
                .fill(tokens.bg_rail)
                .stroke(Stroke::new(1.0, tokens.border_subtle))
                .inner_margin(Margin::same(12)),
        )
        .show(ui, |ui| {
            let active_count = missions
                .iter()
                .filter(|m| m.status != MissionStatus::Done)
                .count();

            // Header
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("TODAY'S QUEUE")
                        .size(11.0)
                        .strong()
                        .color(tokens.text_muted),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    Frame::new()
                        .fill(color_with_alpha(tokens.accent_primary, 32))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(7, 1))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("{active_count} active"))
                                    .size(10.5)
                                    .strong()
                                    .color(tokens.accent_primary),
                            );
                        });
                });
            });

            ui.add_space(6.0);

            // Quick Capture Input
            let quick_edit = egui::TextEdit::singleline(quick_add_input)
                .hint_text("+ Quick PR/Branch... (Enter)")
                .desired_width(f32::INFINITY)
                .margin(Margin::symmetric(9, 7));
            let resp = ui.add(quick_edit);
            resp.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::Role::TextInput,
                    ui.is_enabled(),
                    "Quick Add PR",
                )
            });
            if *focus_quick_add {
                resp.request_focus();
                *focus_quick_add = false;
            }
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                let text = quick_add_input.trim().to_string();
                if !text.is_empty() {
                    actions.quick_add_submitted = Some(text);
                }
            }

            ui.add_space(6.0);

            // Compact Status Filter Strip
            let count_all = missions.len();
            let count_q = missions
                .iter()
                .filter(|m| m.status == MissionStatus::Queued)
                .count();
            let count_d = missions
                .iter()
                .filter(|m| m.status == MissionStatus::Dispatched)
                .count();
            let count_r = missions
                .iter()
                .filter(|m| m.status == MissionStatus::Reviewing)
                .count();
            let count_done = missions
                .iter()
                .filter(|m| m.status == MissionStatus::Done)
                .count();

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let chips = [
                    ("All", count_all, QueueFilter::All),
                    ("Q", count_q, QueueFilter::Status(MissionStatus::Queued)),
                    ("D", count_d, QueueFilter::Status(MissionStatus::Dispatched)),
                    ("R", count_r, QueueFilter::Status(MissionStatus::Reviewing)),
                    ("Done", count_done, QueueFilter::Status(MissionStatus::Done)),
                ];
                for (label, cnt, f) in chips {
                    let active = *filter == f;
                    let fill = if active {
                        color_with_alpha(tokens.accent_primary, 40)
                    } else {
                        tokens.bg_surface_elevated
                    };
                    let stroke = if active {
                        Stroke::new(1.0, tokens.accent_primary)
                    } else {
                        Stroke::new(1.0, tokens.border_subtle)
                    };
                    let txt = if label == "All" || label == "Done" {
                        format!("{label} {cnt}")
                    } else {
                        format!("{label}:{cnt}")
                    };
                    if ui
                        .add(
                            egui::Button::new(RichText::new(txt).size(10.5).color(if active {
                                tokens.text_primary
                            } else {
                                tokens.text_secondary
                            }))
                            .fill(fill)
                            .stroke(stroke)
                            .corner_radius(CornerRadius::same(10)),
                        )
                        .clicked()
                    {
                        *filter = f;
                    }
                }
            });

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(4.0);

            // Scrollable mission list
            ScrollArea::vertical()
                .id_salt("left_rail_missions_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let filtered: Vec<&Mission> = missions
                        .iter()
                        .filter(|m| match filter {
                            QueueFilter::All => true,
                            QueueFilter::Status(s) => m.status == *s,
                        })
                        .collect();

                    if filtered.is_empty() {
                        ui.add_space(16.0);
                        ui.vertical_centered(|ui| {
                            ui.label(
                                RichText::new("No missions in this view.")
                                    .size(12.0)
                                    .color(tokens.text_muted),
                            );
                        });
                        return;
                    }

                    for mission in filtered {
                        let is_selected = selected_mission_id == Some(mission.id);
                        let s_color = status_color(tokens, mission.status);
                        let fill = if is_selected {
                            color_with_alpha(tokens.accent_primary, 28)
                        } else {
                            tokens.bg_surface
                        };
                        let stroke = if is_selected {
                            Stroke::new(1.3, tokens.accent_primary)
                        } else {
                            Stroke::new(1.0, tokens.border_subtle)
                        };

                        let card = Frame::new()
                            .fill(fill)
                            .stroke(stroke)
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(9, 8))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let (dot_rect, _) =
                                        ui.allocate_exact_size(egui::vec2(8.0, 14.0), Sense::hover());
                                    ui.painter().circle_filled(dot_rect.center(), 3.6, s_color);

                                    let title_text = if mission.title.trim().is_empty() {
                                        "Untitled Mission"
                                    } else {
                                        mission.title.trim()
                                    };
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(title_text)
                                                .size(12.5)
                                                .strong()
                                                .color(tokens.text_primary),
                                        )
                                        .truncate(),
                                    );
                                });

                                ui.add_space(3.0);

                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    let repo_slug = mission
                                        .repo_id
                                        .and_then(|id| repos.iter().find(|r| r.id == id))
                                        .map(|r| {
                                            if !r.slug.is_empty() {
                                                r.slug.as_str()
                                            } else {
                                                r.name.as_str()
                                            }
                                        })
                                        .unwrap_or("no-repo");

                                    Frame::new()
                                        .fill(tokens.bg_input)
                                        .corner_radius(CornerRadius::same(4))
                                        .inner_margin(Margin::symmetric(5, 1))
                                        .show(ui, |ui| {
                                            ui.label(
                                                RichText::new(repo_slug)
                                                    .size(10.0)
                                                    .color(tokens.text_secondary),
                                            );
                                        });

                                    let sub = if !mission.pr_ref.is_empty() {
                                        mission.pr_ref.as_str()
                                    } else if !mission.branch.is_empty() {
                                        mission.branch.as_str()
                                    } else {
                                        mission.status.label()
                                    };
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(sub)
                                                .size(10.5)
                                                .monospace()
                                                .color(tokens.text_muted),
                                        )
                                        .truncate(),
                                    );

                                    let chips_n = mission.active_chip_ids.len();
                                    let checks_n = mission.extra_checks.len();
                                    if chips_n > 0 || checks_n > 0 {
                                        let mut parts = Vec::new();
                                        if chips_n > 0 {
                                            parts.push(format!("{chips_n} chip{}", if chips_n == 1 { "" } else { "s" }));
                                        }
                                        if checks_n > 0 {
                                            parts.push(format!("{checks_n} chk"));
                                        }
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.label(
                                                    RichText::new(parts.join(" · "))
                                                        .size(10.0)
                                                        .color(tokens.text_muted),
                                                );
                                            },
                                        );
                                    }
                                });

                                if is_selected {
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            RichText::new("x")
                                                                .size(10.5)
                                                                .color(tokens.accent_coral),
                                                        )
                                                        .fill(tokens.bg_input)
                                                        .stroke(Stroke::new(
                                                            0.8,
                                                            tokens.border_subtle,
                                                        ))
                                                        .corner_radius(CornerRadius::same(5)),
                                                    )
                                                    .on_hover_text("Delete mission")
                                                    .clicked()
                                                {
                                                    actions.delete_mission = Some(mission.id);
                                                }
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            RichText::new("Next ->")
                                                                .size(10.5)
                                                                .color(s_color),
                                                        )
                                                        .fill(tokens.bg_input)
                                                        .stroke(Stroke::new(
                                                            0.8,
                                                            tokens.border_subtle,
                                                        ))
                                                        .corner_radius(CornerRadius::same(5)),
                                                    )
                                                    .on_hover_text("Cycle mission status")
                                                    .clicked()
                                                {
                                                    actions.cycle_status = Some(mission.id);
                                                }
                                            },
                                        );
                                    });
                                }
                            });

                        if card.response.interact(Sense::click()).clicked() {
                            actions.select_mission = Some(mission.id);
                        }
                        ui.add_space(5.0);
                    }
                });
        });

    actions
}
