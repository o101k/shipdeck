use egui::{Color32, CornerRadius, Frame, Margin, RichText, ScrollArea, Sense, Stroke, Ui};
use uuid::Uuid;

use crate::model::{ModelHint, OrchestrationTemplate, StageKind, SubagentBlueprint, SubagentStep};
use crate::storage::AppData;

use super::rich_editor::{RichEditorConfig, rich_text_editor};
use super::theme::{ThemeTokens, color_with_alpha, parse_hex_color};
use super::widgets::{badge_pill, section_card, stage_color};

const SWATCHES: &[(&str, &str)] = &[
    ("Violet", "#7C5CFF"),
    ("Sky", "#38BDF8"),
    ("Mint", "#22D399"),
    ("Amber", "#F59E0B"),
    ("Coral", "#FB7185"),
    ("Slate", "#9CA3B5"),
];

#[derive(Default)]
pub struct SimpleTemplatesState {
    pub selected_template_id: Option<Uuid>,
    pub expanded_step_id: Option<Uuid>,
    pub advanced_step_open: bool,
    pub confirm_delete_template: bool,
}

pub struct SimpleTemplatesActions {
    pub dirty: bool,
    pub toast: Option<(String, Color32)>,
    pub back_to_pr: bool,
}

impl SimpleTemplatesActions {
    fn empty() -> Self {
        Self {
            dirty: false,
            toast: None,
            back_to_pr: false,
        }
    }
}

pub fn render_simple_templates(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    data: &mut AppData,
    state: &mut SimpleTemplatesState,
) -> SimpleTemplatesActions {
    let mut actions = SimpleTemplatesActions::empty();

    if state
        .selected_template_id
        .and_then(|id| data.templates.iter().find(|t| t.id == id))
        .is_none()
    {
        state.selected_template_id = data.templates.first().map(|t| t.id);
        state.expanded_step_id = None;
        state.confirm_delete_template = false;
    }

    // Header: My Templates + + New Template + Duplicate + <- Back to PR
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("My Templates")
                .size(20.0)
                .family(super::theme::semibold_family())
                .color(tokens.text_primary),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;

            if ui
                .add(
                    egui::Button::new(
                        RichText::new("<- Back to PR")
                            .size(12.0)
                            .color(tokens.text_secondary),
                    )
                    .fill(tokens.bg_surface_elevated)
                    .stroke(Stroke::new(1.0, tokens.border_subtle))
                    .corner_radius(CornerRadius::same(8))
                    .min_size(egui::vec2(110.0, 32.0)),
                )
                .clicked()
            {
                actions.back_to_pr = true;
            }

            if let Some(sel_id) = state.selected_template_id
                && ui
                    .add(
                        egui::Button::new(
                            RichText::new("Duplicate")
                                .size(12.0)
                                .color(tokens.text_secondary),
                        )
                        .fill(tokens.bg_surface_elevated)
                        .stroke(Stroke::new(1.0, tokens.border_subtle))
                        .corner_radius(CornerRadius::same(8))
                        .min_size(egui::vec2(88.0, 32.0)),
                    )
                    .clicked()
                && let Some(orig) = data.templates.iter().find(|t| t.id == sel_id).cloned()
            {
                let new_id = Uuid::new_v4();
                let mut dup = orig;
                dup.id = new_id;
                dup.name = format!("{} (Copy)", dup.name);
                dup.slug = format!("{}-copy-{}", dup.slug, &new_id.to_string()[..4]);
                dup.is_sample = false;
                for s in &mut dup.steps {
                    s.id = Uuid::new_v4();
                }
                data.templates.push(dup);
                state.selected_template_id = Some(new_id);
                state.expanded_step_id = None;
                state.confirm_delete_template = false;
                actions.dirty = true;
                actions.toast = Some(("Duplicated template".to_string(), tokens.accent_sky));
            }

            if ui
                .add(
                    egui::Button::new(
                        RichText::new("+ New Template")
                            .size(12.0)
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(tokens.accent_primary)
                    .corner_radius(CornerRadius::same(8))
                    .min_size(egui::vec2(124.0, 32.0)),
                )
                .clicked()
            {
                let id = Uuid::new_v4();
                data.templates.push(OrchestrationTemplate {
                    id,
                    name: "Custom Review Template".to_string(),
                    slug: format!("custom-tpl-{}", &id.to_string()[..5]),
                    description: "Tailored PR review checklist & agents.".to_string(),
                    category: "Custom".to_string(),
                    orchestrator_system_directive:
                        "Review the current changes in {{REPO_NAME}} carefully.".to_string(),
                    steps: Vec::new(),
                    final_output_contract:
                        "Deliver a concise summary, blockers, and verification results."
                            .to_string(),
                    is_sample: false,
                });
                state.selected_template_id = Some(id);
                state.expanded_step_id = None;
                state.confirm_delete_template = false;
                actions.dirty = true;
                actions.toast = Some(("Created new template".to_string(), tokens.accent_mint));
            }
        });
    });

    ui.add_space(10.0);

    // Clean pill strip of your templates
    section_card(ui, tokens, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(7.0, 7.0);
            for tpl in &data.templates {
                let active = state.selected_template_id == Some(tpl.id);
                let fill = if active {
                    color_with_alpha(tokens.accent_primary, 38)
                } else {
                    tokens.bg_surface_elevated
                };
                let stroke = if active {
                    Stroke::new(1.3, tokens.accent_primary)
                } else {
                    Stroke::new(1.0, tokens.border_subtle)
                };
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(format!("{} ({})", tpl.name, tpl.steps.len()))
                                .size(12.0)
                                .strong()
                                .color(if active {
                                    tokens.text_primary
                                } else {
                                    tokens.text_secondary
                                }),
                        )
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(CornerRadius::same(16)),
                    )
                    .clicked()
                {
                    state.selected_template_id = Some(tpl.id);
                    state.expanded_step_id = None;
                    state.confirm_delete_template = false;
                }
            }
        });
    });

    ui.add_space(10.0);

    let Some(sel_id) = state.selected_template_id else {
        return actions;
    };
    let can_delete_tpl = data.templates.len() > 1;
    let blueprints_snapshot: Vec<SubagentBlueprint> = data.blueprints.clone();
    let Some(tpl_idx) = data.templates.iter().position(|t| t.id == sel_id) else {
        return actions;
    };

    let mut delete_tpl_now = false;

    ScrollArea::vertical()
        .id_salt("simple_templates_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let tpl = &mut data.templates[tpl_idx];

            // Template Name & 1-line Description
            section_card(ui, tokens, |ui| {
                ui.columns(2, |cols| {
                    cols[0].label(
                        RichText::new("Template Name")
                            .size(12.0)
                            .strong()
                            .color(tokens.text_secondary),
                    );
                    cols[0].add_space(3.0);
                    if cols[0]
                        .add(
                            egui::TextEdit::singleline(&mut tpl.name)
                                .desired_width(f32::INFINITY)
                                .margin(Margin::symmetric(10, 7)),
                        )
                        .changed()
                    {
                        actions.dirty = true;
                    }

                    cols[1].label(
                        RichText::new("1-line Description")
                            .size(12.0)
                            .strong()
                            .color(tokens.text_secondary),
                    );
                    cols[1].add_space(3.0);
                    if cols[1]
                        .add(
                            egui::TextEdit::singleline(&mut tpl.description)
                                .desired_width(f32::INFINITY)
                                .margin(Margin::symmetric(10, 7)),
                        )
                        .changed()
                    {
                        actions.dirty = true;
                    }
                });

                ui.add_space(14.0);
                ui.label(
                    RichText::new("Agents in this Template")
                        .size(13.5)
                        .strong()
                        .color(tokens.text_primary),
                );
                ui.add_space(2.0);
                ui.label(
                    RichText::new("Click any agent to edit what it checks, or adjust its wave.")
                        .size(11.5)
                        .color(tokens.text_muted),
                );
                ui.add_space(10.0);

                // Sort steps cleanly by wave for display, preserving indices
                let mut ordered_indices: Vec<usize> = (0..tpl.steps.len()).collect();
                ordered_indices.sort_by_key(|&i| tpl.steps[i].wave);

                let mut duplicate_step_idx: Option<usize> = None;
                let mut delete_step_idx: Option<usize> = None;

                if ordered_indices.is_empty() {
                    Frame::new()
                        .fill(tokens.bg_input)
                        .stroke(Stroke::new(1.0, tokens.border_subtle))
                        .corner_radius(CornerRadius::same(9))
                        .inner_margin(Margin::same(16))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new("No agents in this template yet.")
                                        .size(12.5)
                                        .color(tokens.text_muted),
                                );
                            });
                        });
                }

                for idx in ordered_indices {
                    let step_id = tpl.steps[idx].id;
                    let is_expanded = state.expanded_step_id == Some(step_id);
                    let accent = parse_hex_color(&tpl.steps[idx].accent_hex)
                        .unwrap_or_else(|| stage_color(tokens, tpl.steps[idx].stage_kind));

                    let card_fill = if is_expanded {
                        color_with_alpha(accent, 22)
                    } else {
                        tokens.bg_surface_elevated
                    };
                    let card_stroke = if is_expanded {
                        Stroke::new(1.4, accent)
                    } else {
                        Stroke::new(1.0, tokens.border_subtle)
                    };

                    Frame::new()
                        .fill(card_fill)
                        .stroke(card_stroke)
                        .corner_radius(CornerRadius::same(9))
                        .inner_margin(Margin::symmetric(12, 9))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());

                            // Header row: [BADGE] Name — Wave N · StageKind + Wave -/+ buttons
                            let mut row_clicked = false;
                            ui.horizontal(|ui| {
                                let header_resp = ui
                                    .horizontal(|ui| {
                                        badge_pill(ui, &tpl.steps[idx].badge_code, accent);
                                        ui.label(
                                            RichText::new(&tpl.steps[idx].name)
                                                .size(13.0)
                                                .strong()
                                                .color(tokens.text_primary),
                                        );
                                        ui.label(
                                            RichText::new(format!(
                                                "— Wave {} · {}",
                                                tpl.steps[idx].wave,
                                                tpl.steps[idx].stage_kind.label()
                                            ))
                                            .size(11.5)
                                            .color(tokens.text_muted),
                                        );
                                    })
                                    .response
                                    .interact(Sense::click());
                                if header_resp.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                if header_resp.clicked() {
                                    row_clicked = true;
                                }

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        let expand_txt = if is_expanded { "Done" } else { "Edit" };
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(expand_txt)
                                                        .size(11.0)
                                                        .color(tokens.text_secondary),
                                                )
                                                .fill(tokens.bg_input)
                                                .stroke(Stroke::new(0.8, tokens.border_subtle))
                                                .corner_radius(CornerRadius::same(6)),
                                            )
                                            .clicked()
                                        {
                                            row_clicked = true;
                                        }

                                        if ui
                                            .add_enabled(
                                                tpl.steps[idx].wave < 9,
                                                egui::Button::new(
                                                    RichText::new("Wave +").size(10.5),
                                                )
                                                .fill(tokens.bg_input)
                                                .stroke(Stroke::new(0.8, tokens.border_subtle))
                                                .corner_radius(CornerRadius::same(6)),
                                            )
                                            .clicked()
                                        {
                                            tpl.steps[idx].wave = (tpl.steps[idx].wave + 1).min(9);
                                            actions.dirty = true;
                                        }

                                        if ui
                                            .add_enabled(
                                                tpl.steps[idx].wave > 1,
                                                egui::Button::new(
                                                    RichText::new("Wave -").size(10.5),
                                                )
                                                .fill(tokens.bg_input)
                                                .stroke(Stroke::new(0.8, tokens.border_subtle))
                                                .corner_radius(CornerRadius::same(6)),
                                            )
                                            .clicked()
                                        {
                                            tpl.steps[idx].wave = (tpl.steps[idx].wave - 1).max(1);
                                            actions.dirty = true;
                                        }
                                    },
                                );
                            });

                            if row_clicked {
                                if is_expanded {
                                    state.expanded_step_id = None;
                                } else {
                                    state.expanded_step_id = Some(step_id);
                                    state.advanced_step_open = false;
                                }
                            }

                            // Inline expanded editor
                            if is_expanded {
                                ui.add_space(10.0);
                                ui.separator();
                                ui.add_space(8.0);

                                let step = &mut tpl.steps[idx];
                                ui.columns(2, |cols| {
                                    cols[0].label(
                                        RichText::new("Agent Name")
                                            .size(11.5)
                                            .strong()
                                            .color(tokens.text_secondary),
                                    );
                                    if cols[0]
                                        .add(
                                            egui::TextEdit::singleline(&mut step.name)
                                                .desired_width(f32::INFINITY),
                                        )
                                        .changed()
                                    {
                                        actions.dirty = true;
                                    }

                                    cols[1].label(
                                        RichText::new("Role")
                                            .size(11.5)
                                            .strong()
                                            .color(tokens.text_secondary),
                                    );
                                    if cols[1]
                                        .add(
                                            egui::TextEdit::singleline(&mut step.role)
                                                .desired_width(f32::INFINITY),
                                        )
                                        .changed()
                                    {
                                        actions.dirty = true;
                                    }
                                });

                                ui.add_space(8.0);
                                ui.label(
                                    RichText::new("What should this agent do? (Plain English)")
                                        .size(11.5)
                                        .strong()
                                        .color(tokens.text_secondary),
                                );
                                ui.add_space(4.0);
                                if rich_text_editor(
                                    ui,
                                    tokens,
                                    ("tpl_step_objective", step.id),
                                    &mut step.objective,
                                    RichEditorConfig::new(
                                        "Describe what this agent should inspect, verify, or report...",
                                        4,
                                    )
                                    .with_accessible_label("Agent Objective"),
                                )
                                .changed
                                {
                                    actions.dirty = true;
                                }

                                ui.add_space(8.0);

                                // Collapsible Advanced step settings
                                let adv_arrow = if state.advanced_step_open { "^" } else { "v" };
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(format!(
                                                "Advanced step settings {adv_arrow}"
                                            ))
                                            .size(11.5)
                                            .color(tokens.text_secondary),
                                        )
                                        .fill(Color32::TRANSPARENT)
                                        .stroke(Stroke::NONE),
                                    )
                                    .clicked()
                                {
                                    state.advanced_step_open = !state.advanced_step_open;
                                }

                                if state.advanced_step_open {
                                    ui.add_space(6.0);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            RichText::new("Stage:")
                                                .size(11.5)
                                                .color(tokens.text_secondary),
                                        );
                                        egui::ComboBox::from_id_salt(("tpl_step_stage", step.id))
                                            .selected_text(step.stage_kind.label())
                                            .width(120.0)
                                            .show_ui(ui, |ui| {
                                                for kind in StageKind::all() {
                                                    if ui
                                                        .selectable_value(
                                                            &mut step.stage_kind,
                                                            *kind,
                                                            kind.label(),
                                                        )
                                                        .changed()
                                                    {
                                                        actions.dirty = true;
                                                    }
                                                }
                                            });

                                        ui.label(
                                            RichText::new("Model:")
                                                .size(11.5)
                                                .color(tokens.text_secondary),
                                        );
                                        egui::ComboBox::from_id_salt(("tpl_step_model", step.id))
                                            .selected_text(step.model_hint.label())
                                            .width(115.0)
                                            .show_ui(ui, |ui| {
                                                for hint in ModelHint::all() {
                                                    if ui
                                                        .selectable_value(
                                                            &mut step.model_hint,
                                                            *hint,
                                                            hint.label(),
                                                        )
                                                        .changed()
                                                    {
                                                        actions.dirty = true;
                                                    }
                                                }
                                            });

                                        if ui
                                            .checkbox(&mut step.can_edit_files, "Can edit files")
                                            .changed()
                                        {
                                            actions.dirty = true;
                                        }
                                    });

                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("Badge:")
                                                .size(11.5)
                                                .color(tokens.text_secondary),
                                        );
                                        if ui
                                            .add(
                                                egui::TextEdit::singleline(&mut step.badge_code)
                                                    .desired_width(56.0),
                                            )
                                            .changed()
                                        {
                                            step.badge_code =
                                                step.badge_code.chars().take(4).collect();
                                            actions.dirty = true;
                                        }

                                        ui.label(
                                            RichText::new("Color:")
                                                .size(11.5)
                                                .color(tokens.text_secondary),
                                        );
                                        for (label, hex) in SWATCHES {
                                            let col = parse_hex_color(hex)
                                                .unwrap_or(tokens.accent_primary);
                                            let selected =
                                                step.accent_hex.eq_ignore_ascii_case(hex);
                                            if ui
                                                .add(
                                                    egui::Button::new(RichText::new(" ").size(10.0))
                                                        .fill(col)
                                                        .stroke(if selected {
                                                            Stroke::new(2.0, tokens.text_primary)
                                                        } else {
                                                            Stroke::new(1.0, tokens.border_subtle)
                                                        })
                                                        .corner_radius(CornerRadius::same(9))
                                                        .min_size(egui::vec2(18.0, 18.0)),
                                                )
                                                .on_hover_text(*label)
                                                .clicked()
                                            {
                                                step.accent_hex = (*hex).to_string();
                                                actions.dirty = true;
                                            }
                                        }
                                    });

                                    ui.add_space(6.0);
                                    ui.label(
                                        RichText::new("Output Contract")
                                            .size(11.5)
                                            .color(tokens.text_secondary),
                                    );
                                    ui.add_space(3.0);
                                    if rich_text_editor(
                                        ui,
                                        tokens,
                                        ("tpl_step_output_contract", step.id),
                                        &mut step.output_contract,
                                        RichEditorConfig::new(
                                            "Expected report sections, table columns, or proof format...",
                                            3,
                                        )
                                        .with_accessible_label("Output Contract"),
                                    )
                                    .changed
                                    {
                                        actions.dirty = true;
                                    }

                                    ui.add_space(6.0);
                                    ui.label(
                                        RichText::new("Guardrails")
                                            .size(11.5)
                                            .color(tokens.text_secondary),
                                    );
                                    ui.add_space(3.0);
                                    if rich_text_editor(
                                        ui,
                                        tokens,
                                        ("tpl_step_guardrails", step.id),
                                        &mut step.guardrails,
                                        RichEditorConfig::new(
                                            "Constraints, boundaries, or things this agent must avoid...",
                                            2,
                                        )
                                        .with_accessible_label("Guardrails"),
                                    )
                                    .changed
                                    {
                                        actions.dirty = true;
                                    }

                                    ui.add_space(8.0);
                                    ui.horizontal(|ui| {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new("Duplicate Agent").size(11.5),
                                                )
                                                .fill(tokens.bg_surface)
                                                .stroke(Stroke::new(1.0, tokens.border_subtle))
                                                .corner_radius(CornerRadius::same(6)),
                                            )
                                            .clicked()
                                        {
                                            duplicate_step_idx = Some(idx);
                                        }

                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new("Delete Agent")
                                                        .size(11.5)
                                                        .color(tokens.accent_coral),
                                                )
                                                .fill(color_with_alpha(tokens.accent_coral, 20))
                                                .stroke(Stroke::new(
                                                    1.0,
                                                    color_with_alpha(tokens.accent_coral, 95),
                                                ))
                                                .corner_radius(CornerRadius::same(6)),
                                            )
                                            .clicked()
                                        {
                                            delete_step_idx = Some(idx);
                                        }
                                    });
                                }
                            }
                        });
                    ui.add_space(6.0);
                }

                if let Some(d_idx) = duplicate_step_idx {
                    let mut dup = tpl.steps[d_idx].clone();
                    dup.id = Uuid::new_v4();
                    dup.name = format!("{} (Copy)", dup.name);
                    state.expanded_step_id = Some(dup.id);
                    tpl.steps.push(dup);
                    actions.dirty = true;
                }
                if let Some(r_idx) = delete_step_idx {
                    let removed = tpl.steps.remove(r_idx);
                    if state.expanded_step_id == Some(removed.id) {
                        state.expanded_step_id = None;
                    }
                    actions.dirty = true;
                    actions.toast =
                        Some((format!("Removed {}", removed.name), tokens.accent_coral));
                }

                ui.add_space(8.0);

                // Clean Add Bar: + Add Preset Agent v + + Add Custom Agent
                let next_wave = tpl.steps.iter().map(|s| s.wave).max().unwrap_or(0) + 1;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);

                    ui.menu_button(
                        RichText::new("+ Add Preset Agent v")
                            .size(12.0)
                            .strong()
                            .color(tokens.accent_primary),
                        |ui| {
                            for bp in &blueprints_snapshot {
                                let label =
                                    format!("[{}] {} — {}", bp.badge_code, bp.name, bp.role);
                                if ui.button(label).clicked() {
                                    let new_step = SubagentStep {
                                        id: Uuid::new_v4(),
                                        blueprint_id: Some(bp.id),
                                        name: bp.name.clone(),
                                        role: bp.role.clone(),
                                        badge_code: bp.badge_code.clone(),
                                        accent_hex: bp.accent_hex.clone(),
                                        wave: next_wave.clamp(1, 9),
                                        stage_kind: bp.default_stage_kind,
                                        model_hint: bp.default_model_hint,
                                        objective: bp.objective.clone(),
                                        output_contract: bp.output_contract.clone(),
                                        guardrails: bp.guardrails.clone(),
                                        can_edit_files: bp.can_edit_files,
                                        max_iterations: if bp.default_stage_kind
                                            == StageKind::VerifierLoop
                                        {
                                            2
                                        } else {
                                            1
                                        },
                                    };
                                    state.expanded_step_id = Some(new_step.id);
                                    tpl.steps.push(new_step);
                                    actions.dirty = true;
                                    actions.toast = Some((
                                        format!("Added {}", bp.name),
                                        tokens.accent_sky,
                                    ));
                                    ui.close();
                                }
                            }
                        },
                    );

                    if ui
                        .add(
                            egui::Button::new(RichText::new("+ Add Custom Agent").size(12.0))
                                .fill(tokens.bg_surface_elevated)
                                .stroke(Stroke::new(1.0, tokens.border_subtle))
                                .corner_radius(CornerRadius::same(7)),
                        )
                        .clicked()
                    {
                        let new_step = SubagentStep {
                            id: Uuid::new_v4(),
                            blueprint_id: None,
                            name: "Custom Agent".to_string(),
                            role: "Specialist Reviewer".to_string(),
                            badge_code: "AGNT".to_string(),
                            accent_hex: "#7C5CFF".to_string(),
                            wave: next_wave.clamp(1, 9),
                            stage_kind: StageKind::Parallel,
                            model_hint: ModelHint::Balanced,
                            objective: "Review the current changes in {{REPO_NAME}} for regressions."
                                .to_string(),
                            output_contract: "Concise checklist with file:line proof.".to_string(),
                            guardrails: "Verify directly in source.".to_string(),
                            can_edit_files: false,
                            max_iterations: 1,
                        };
                        state.expanded_step_id = Some(new_step.id);
                        state.advanced_step_open = false;
                        tpl.steps.push(new_step);
                        actions.dirty = true;
                    }

                    // Guarded Delete Template button on the right
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if state.confirm_delete_template {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Confirm Delete")
                                            .size(11.5)
                                            .strong()
                                            .color(Color32::WHITE),
                                    )
                                    .fill(tokens.accent_coral)
                                    .corner_radius(CornerRadius::same(7)),
                                )
                                .clicked()
                            {
                                delete_tpl_now = true;
                            }
                            if ui.small_button("Cancel").clicked() {
                                state.confirm_delete_template = false;
                            }
                        } else if ui
                            .add_enabled(
                                can_delete_tpl,
                                egui::Button::new(
                                    RichText::new("Delete Template")
                                        .size(11.5)
                                        .color(tokens.accent_coral),
                                )
                                .fill(color_with_alpha(tokens.accent_coral, 20))
                                .stroke(Stroke::new(
                                    1.0,
                                    color_with_alpha(tokens.accent_coral, 95),
                                ))
                                .corner_radius(CornerRadius::same(7)),
                            )
                            .on_disabled_hover_text("At least one template is required.")
                            .clicked()
                        {
                            state.confirm_delete_template = true;
                        }
                    });
                });
            });
        });

    if delete_tpl_now && data.templates.len() > 1 {
        data.templates.retain(|t| t.id != sel_id);
        for m in &mut data.missions {
            if m.template_id == Some(sel_id) {
                m.template_id = data.templates.first().map(|t| t.id);
                m.disabled_step_ids.clear();
            }
        }
        state.selected_template_id = data.templates.first().map(|t| t.id);
        state.expanded_step_id = None;
        state.confirm_delete_template = false;
        actions.dirty = true;
        actions.toast = Some(("Deleted template".to_string(), tokens.accent_coral));
    }

    actions
}
