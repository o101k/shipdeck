use egui::{CornerRadius, Frame, Margin, Panel, Pos2, RichText, ScrollArea, Stroke, Ui};
use uuid::Uuid;

use crate::compiler::CompiledMission;
use crate::model::{AutonomyLevel, DispatchStyle, MissionStatus, OutputTab};

use super::theme::{ThemeTokens, color_with_alpha};
use super::widgets::{keycap, shortcut_label, status_pill};

pub struct DispatchDockActions {
    pub copy_one_liner_and_write: Option<Pos2>,
    pub copy_full_prompt: Option<Pos2>,
    pub copy_file_path: bool,
    pub toggle_done: Option<Pos2>,
    pub jump_next_queued: Option<Uuid>,
}

#[allow(clippy::too_many_arguments)]
pub fn render_dispatch_dock(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    autonomy: &mut AutonomyLevel,
    dispatch_style: &mut DispatchStyle,
    output_tab: &mut OutputTab,
    mission_status: Option<MissionStatus>,
    last_mission_file: Option<&std::path::Path>,
    compiled: Option<&CompiledMission>,
    next_queued_id: Option<Uuid>,
) -> DispatchDockActions {
    let mut actions = DispatchDockActions {
        copy_one_liner_and_write: None,
        copy_full_prompt: None,
        copy_file_path: false,
        toggle_done: None,
        jump_next_queued: None,
    };

    Panel::right("squaddeck_dispatch_dock")
        .exact_size(370.0)
        .resizable(false)
        .frame(
            Frame::new()
                .fill(tokens.bg_rail)
                .stroke(Stroke::new(1.0, tokens.border_subtle))
                .inner_margin(Margin::same(12)),
        )
        .show(ui, |ui| {
            // Header
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("LIVE DISPATCH")
                        .size(11.0)
                        .strong()
                        .color(tokens.text_muted),
                );
                if let Some(c) = compiled {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        Frame::new()
                            .fill(tokens.bg_surface_elevated)
                            .stroke(Stroke::new(1.0, tokens.border_subtle))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(7, 1))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{}w | ~{} tok",
                                        c.approx_words_one_liner, c.approx_tokens_full
                                    ))
                                    .size(10.5)
                                    .monospace()
                                    .color(tokens.text_secondary),
                                );
                            });
                    });
                }
            });

            ui.add_space(6.0);

            // Agent Autonomy 3-pill selector
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                ui.label(
                    RichText::new("Autonomy")
                        .size(11.0)
                        .strong()
                        .color(tokens.text_muted),
                );
                for level in AutonomyLevel::all() {
                    let active = *autonomy == *level;
                    let accent = match level {
                        AutonomyLevel::Autonomous => tokens.accent_mint,
                        AutonomyLevel::Guided => tokens.accent_sky,
                        AutonomyLevel::Strict => tokens.accent_amber,
                    };
                    let fill = if active {
                        color_with_alpha(accent, 42)
                    } else {
                        tokens.bg_surface_elevated
                    };
                    let stroke = if active {
                        Stroke::new(1.2, accent)
                    } else {
                        Stroke::new(1.0, tokens.border_subtle)
                    };
                    let text_color = if active {
                        tokens.text_primary
                    } else {
                        tokens.text_secondary
                    };
                    if ui
                        .add(
                            egui::Button::new(RichText::new(level.short_label()).size(11.5).color(text_color))
                                .fill(fill)
                                .stroke(stroke)
                                .corner_radius(CornerRadius::same(14)),
                        )
                        .on_hover_text(level.description())
                        .clicked()
                    {
                        *autonomy = *level;
                    }
                }
            });

            ui.add_space(5.0);

            // Dispatch Style Pills
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                for style in DispatchStyle::all() {
                    let active = *dispatch_style == *style;
                    let fill = if active {
                        color_with_alpha(tokens.accent_primary, 42)
                    } else {
                        tokens.bg_surface_elevated
                    };
                    let stroke = if active {
                        Stroke::new(1.2, tokens.accent_primary)
                    } else {
                        Stroke::new(1.0, tokens.border_subtle)
                    };
                    let short = match style {
                        DispatchStyle::Concise => "Concise",
                        DispatchStyle::StrictVerifier => "Strict Verifier",
                        DispatchStyle::AutoFixAndVerify => "Auto-Fix",
                    };
                    if ui
                        .add(
                            egui::Button::new(RichText::new(short).size(11.5).color(if active {
                                tokens.text_primary
                            } else {
                                tokens.text_secondary
                            }))
                            .fill(fill)
                            .stroke(stroke)
                            .corner_radius(CornerRadius::same(14)),
                        )
                        .on_hover_text(style.description())
                        .clicked()
                    {
                        *dispatch_style = *style;
                    }
                }
            });

            ui.add_space(6.0);

            // Output Mode Segmented Tabs
            Frame::new()
                .fill(tokens.bg_input)
                .stroke(Stroke::new(1.0, tokens.border_subtle))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(3))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        for tab in OutputTab::all() {
                            let active = *output_tab == *tab;
                            let fill = if active {
                                tokens.bg_surface_elevated
                            } else {
                                egui::Color32::TRANSPARENT
                            };
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(tab.label()).size(11.5).color(if active {
                                            tokens.text_primary
                                        } else {
                                            tokens.text_muted
                                        }),
                                    )
                                    .fill(fill)
                                    .stroke(Stroke::NONE)
                                    .corner_radius(CornerRadius::same(6)),
                                )
                                .clicked()
                            {
                                *output_tab = *tab;
                            }
                        }
                    });
                });

            ui.add_space(8.0);

            // Bottom footer pinned cleanly via BottomUp or fixed remaining height
            let Some(c) = compiled else {
                ui.add_space(40.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new("Select or add a PR mission to compile its dispatch prompt.")
                            .size(12.5)
                            .color(tokens.text_muted),
                    );
                });
                return;
            };

            let footer_reserve = 225.0;
            let preview_h = (ui.available_height() - footer_reserve).max(140.0);

            Frame::new()
                .fill(tokens.bg_input)
                .stroke(Stroke::new(1.0, tokens.border_subtle))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ScrollArea::vertical()
                        .id_salt("dispatch_preview_scroll")
                        .max_height(preview_h)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let mut preview_str: &str = match output_tab {
                                OutputTab::OneLiner => &c.one_liner,
                                OutputTab::FullPrompt => &c.full_prompt,
                                OutputTab::MissionMarkdown => &c.mission_md,
                            };
                            ui.add(
                                egui::TextEdit::multiline(&mut preview_str)
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width(f32::INFINITY)
                                    .frame(Frame::NONE),
                            );
                        });
                });

            ui.add_space(8.0);

            // Primary Electric Violet CTA
            let primary_btn = egui::Button::new(
                RichText::new(format!(
                    "Copy One-Liner & Write .md  ({})",
                    shortcut_label("Enter")
                ))
                .size(12.5)
                .strong()
                .color(egui::Color32::WHITE),
            )
            .fill(tokens.accent_primary)
            .stroke(Stroke::new(1.0, tokens.accent_primary_hover))
            .corner_radius(CornerRadius::same(8))
            .min_size(egui::vec2(ui.available_width(), 34.0));

            let primary_resp = ui.add(primary_btn);
            if primary_resp.clicked() {
                actions.copy_one_liner_and_write = Some(primary_resp.rect.center());
            }

            ui.add_space(4.0);

            // Outlined Full Prompt CTA
            let secondary_btn = egui::Button::new(
                RichText::new(format!(
                    "Copy Full Prompt  (Shift+{})",
                    shortcut_label("Enter")
                ))
                .size(12.0)
                .color(tokens.text_primary),
            )
            .fill(tokens.bg_surface_elevated)
            .stroke(Stroke::new(1.0, tokens.border_subtle))
            .corner_radius(CornerRadius::same(8))
            .min_size(egui::vec2(ui.available_width(), 30.0));

            let secondary_resp = ui.add(secondary_btn);
            if secondary_resp.clicked() {
                actions.copy_full_prompt = Some(secondary_resp.rect.center());
            }

            ui.add_space(4.0);

            // File path row + Copy Path button
            let displayed_path = last_mission_file.unwrap_or(&c.mission_file_path);
            let path_label = displayed_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("mission.md");

            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Copy Path")
                                    .size(10.5)
                                    .color(tokens.text_secondary),
                            )
                            .fill(tokens.bg_surface_elevated)
                            .stroke(Stroke::new(0.8, tokens.border_subtle))
                            .corner_radius(CornerRadius::same(5)),
                        )
                        .clicked()
                    {
                        actions.copy_file_path = true;
                    }

                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(path_label)
                                    .size(10.5)
                                    .monospace()
                                    .color(tokens.text_muted),
                            )
                            .truncate(),
                        )
                        .on_hover_text(displayed_path.display().to_string());
                    });
                });
            });

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);

            // Bottom Momentum Footer
            if let Some(status) = mission_status {
                let is_done = status == MissionStatus::Done;
                ui.horizontal(|ui| {
                    status_pill(ui, tokens, status);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        keycap(ui, tokens, &shortcut_label("D"));
                        let done_btn_text = if is_done {
                            "Reopen PR"
                        } else {
                            "Mark PR Done"
                        };
                        let done_fill = if is_done {
                            tokens.bg_surface_elevated
                        } else {
                            color_with_alpha(tokens.accent_mint, 45)
                        };
                        let done_stroke = if is_done {
                            Stroke::new(1.0, tokens.border_subtle)
                        } else {
                            Stroke::new(1.2, tokens.accent_mint)
                        };
                        let done_resp = ui.add(
                            egui::Button::new(
                                RichText::new(done_btn_text)
                                    .size(12.0)
                                    .strong()
                                    .color(if is_done {
                                        tokens.text_primary
                                    } else {
                                        tokens.accent_mint
                                    }),
                            )
                            .fill(done_fill)
                            .stroke(done_stroke)
                            .corner_radius(CornerRadius::same(8)),
                        );
                        if done_resp.clicked() {
                            actions.toggle_done = Some(done_resp.rect.center());
                        }
                    });
                });

                if is_done && let Some(next_id) = next_queued_id {
                    ui.add_space(4.0);
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Next Queued PR ->")
                                    .size(11.5)
                                    .strong()
                                    .color(tokens.accent_sky),
                            )
                            .fill(color_with_alpha(tokens.accent_sky, 24))
                            .stroke(Stroke::new(1.0, color_with_alpha(tokens.accent_sky, 110)))
                            .corner_radius(CornerRadius::same(8))
                            .min_size(egui::vec2(ui.available_width(), 26.0)),
                        )
                        .clicked()
                    {
                        actions.jump_next_queued = Some(next_id);
                    }
                }
            }
        });

    actions
}
