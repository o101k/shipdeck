use std::collections::BTreeMap;

use egui::{Color32, CornerRadius, RichText, ScrollArea, Stroke, Ui};
use uuid::Uuid;

use crate::model::{ModelHint, OrchestrationTemplate, StageKind, SubagentBlueprint, SubagentStep};

use super::theme::{ThemeTokens, color_with_alpha, parse_hex_color};
use super::widgets::{badge_pill, section_card, selectable_accent_card, stage_color, stage_pill};

const SWATCHES: &[(&str, &str)] = &[
    ("Violet", "#7C5CFF"),
    ("Sky", "#38BDF8"),
    ("Mint", "#22D399"),
    ("Amber", "#F59E0B"),
    ("Coral", "#FB7185"),
    ("Slate", "#9CA3B5"),
];

#[derive(Default)]
pub struct SquadEditorState {
    pub selected_step_id: Option<Uuid>,
    pub metadata_open: bool,
}

pub struct SquadEditorActions {
    pub dirty: bool,
    pub toast: Option<(String, Color32)>,
}

pub fn render_squad_editor(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    templates: &mut Vec<OrchestrationTemplate>,
    selected_template_id: &mut Option<Uuid>,
    blueprints: &[SubagentBlueprint],
    state: &mut SquadEditorState,
) -> SquadEditorActions {
    let mut actions = SquadEditorActions {
        dirty: false,
        toast: None,
    };

    if selected_template_id
        .and_then(|id| templates.iter().find(|t| t.id == id))
        .is_none()
    {
        *selected_template_id = templates.first().map(|t| t.id);
    }

    // Template switcher bar
    section_card(ui, tokens, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            for tpl in templates.iter() {
                let active = Some(tpl.id) == *selected_template_id;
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
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(format!("{} ({})", tpl.name, tpl.steps.len()))
                                .size(12.0)
                                .color(if active {
                                    tokens.text_primary
                                } else {
                                    tokens.text_secondary
                                }),
                        )
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(CornerRadius::same(14)),
                    )
                    .clicked()
                {
                    *selected_template_id = Some(tpl.id);
                    state.selected_step_id = tpl.steps.first().map(|s| s.id);
                }
            }

            ui.separator();

            if ui
                .add(
                    egui::Button::new(
                        RichText::new("+ New Squad")
                            .size(12.0)
                            .strong()
                            .color(tokens.accent_mint),
                    )
                    .fill(color_with_alpha(tokens.accent_mint, 28))
                    .stroke(Stroke::new(1.0, color_with_alpha(tokens.accent_mint, 110)))
                    .corner_radius(CornerRadius::same(14)),
                )
                .clicked()
            {
                let id = Uuid::new_v4();
                templates.push(OrchestrationTemplate {
                    id,
                    name: "Custom Review Squad".to_string(),
                    slug: format!("custom-squad-{}", &id.to_string()[..6]),
                    description: "Custom multi-wave orchestration squad.".to_string(),
                    category: "Custom".to_string(),
                    orchestrator_system_directive:
                        "Coordinate waves carefully for {{PR_REF}} in {{REPO_NAME}}.".to_string(),
                    steps: Vec::new(),
                    final_output_contract:
                        "Deliver a crisp TL;DR, ranked blockers, and verification table.".to_string(),
                    is_sample: false,
                });
                *selected_template_id = Some(id);
                state.selected_step_id = None;
                state.metadata_open = true;
                actions.dirty = true;
                actions.toast = Some(("Created new squad template".to_string(), tokens.accent_mint));
            }

            if let Some(sel_id) = *selected_template_id {
                if ui
                    .button(RichText::new("Duplicate").size(12.0))
                    .clicked()
                    && let Some(orig) = templates.iter().find(|t| t.id == sel_id).cloned()
                {
                    let new_id = Uuid::new_v4();
                    let mut dup = orig;
                    dup.id = new_id;
                    dup.name = format!("{} (Copy)", dup.name);
                    dup.slug = format!("{}-copy-{}", dup.slug, &new_id.to_string()[..4]);
                    dup.is_sample = false;
                    for step in &mut dup.steps {
                        step.id = Uuid::new_v4();
                    }
                    templates.push(dup);
                    *selected_template_id = Some(new_id);
                    state.selected_step_id = None;
                    actions.dirty = true;
                    actions.toast = Some(("Duplicated squad template".to_string(), tokens.accent_sky));
                }

                let can_delete = templates.len() > 1;
                if ui
                    .add_enabled(
                        can_delete,
                        egui::Button::new(
                            RichText::new("Delete").size(12.0).color(tokens.accent_coral),
                        ),
                    )
                    .on_disabled_hover_text("At least one squad template is required.")
                    .clicked()
                {
                    templates.retain(|t| t.id != sel_id);
                    *selected_template_id = templates.first().map(|t| t.id);
                    state.selected_step_id = None;
                    actions.dirty = true;
                    actions.toast = Some(("Deleted squad template".to_string(), tokens.accent_coral));
                }
            }
        });
    });

    ui.add_space(8.0);

    let Some(sel_id) = *selected_template_id else {
        return actions;
    };
    let Some(tpl) = templates.iter_mut().find(|t| t.id == sel_id) else {
        return actions;
    };

    if state
        .selected_step_id
        .and_then(|sid| tpl.steps.iter().find(|s| s.id == sid))
        .is_none()
    {
        state.selected_step_id = tpl.steps.first().map(|s| s.id);
    }

    ScrollArea::vertical()
        .id_salt("squad_editor_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // Collapsible Metadata card
            section_card(ui, tokens, |ui| {
                ui.horizontal(|ui| {
                    let arrow = if state.metadata_open { "v" } else { ">" };
                    if ui
                        .button(
                            RichText::new(format!("{arrow} Squad Metadata & Contracts"))
                                .size(13.0)
                                .strong(),
                        )
                        .clicked()
                    {
                        state.metadata_open = !state.metadata_open;
                    }
                    ui.label(
                        RichText::new(format!("{} | {}", tpl.category, tpl.description))
                            .size(11.5)
                            .color(tokens.text_muted),
                    );
                });

                if state.metadata_open {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Name:").size(12.0).color(tokens.text_secondary));
                        if ui.text_edit_singleline(&mut tpl.name).changed() {
                            actions.dirty = true;
                        }
                        ui.label(
                            RichText::new("Category:")
                                .size(12.0)
                                .color(tokens.text_secondary),
                        );
                        if ui
                            .add(egui::TextEdit::singleline(&mut tpl.category).desired_width(130.0))
                            .changed()
                        {
                            actions.dirty = true;
                        }
                    });
                    ui.label(
                        RichText::new("Description")
                            .size(11.5)
                            .color(tokens.text_secondary),
                    );
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut tpl.description)
                                .desired_width(f32::INFINITY),
                        )
                        .changed()
                    {
                        actions.dirty = true;
                    }
                    ui.label(
                        RichText::new("Orchestrator System Directive")
                            .size(11.5)
                            .color(tokens.text_secondary),
                    );
                    if ui
                        .add(
                            egui::TextEdit::multiline(&mut tpl.orchestrator_system_directive)
                                .desired_rows(2)
                                .desired_width(f32::INFINITY),
                        )
                        .changed()
                    {
                        actions.dirty = true;
                    }
                    ui.label(
                        RichText::new("Final Output Contract")
                            .size(11.5)
                            .color(tokens.text_secondary),
                    );
                    if ui
                        .add(
                            egui::TextEdit::multiline(&mut tpl.final_output_contract)
                                .desired_rows(2)
                                .desired_width(f32::INFINITY),
                        )
                        .changed()
                    {
                        actions.dirty = true;
                    }
                }
            });

            ui.add_space(8.0);

            // Quick Add Bar (+ Add Blueprint menu + Blank Subagent)
            section_card(ui, tokens, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("WAVE PIPELINE")
                            .size(11.0)
                            .strong()
                            .color(tokens.text_muted),
                    );
                    ui.add_space(8.0);

                    let next_wave = tpl.steps.iter().map(|s| s.wave).max().unwrap_or(0) + 1;
                    ui.menu_button(
                        RichText::new("+ Add Blueprint v")
                            .size(12.0)
                            .strong()
                            .color(tokens.accent_primary),
                        |ui| {
                            for bp in blueprints {
                                let label = format!("[{}] {} ({})", bp.badge_code, bp.name, bp.role);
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
                                    state.selected_step_id = Some(new_step.id);
                                    tpl.steps.push(new_step);
                                    actions.dirty = true;
                                    actions.toast = Some((
                                        format!("Added {} to Wave {}", bp.name, next_wave.clamp(1, 9)),
                                        tokens.accent_sky,
                                    ));
                                    ui.close();
                                }
                            }
                        },
                    );

                    if ui
                        .add(
                            egui::Button::new(RichText::new("+ Blank Subagent").size(12.0))
                                .fill(tokens.bg_surface_elevated)
                                .stroke(Stroke::new(1.0, tokens.border_subtle))
                                .corner_radius(CornerRadius::same(6)),
                        )
                        .clicked()
                    {
                        let new_step = SubagentStep {
                            id: Uuid::new_v4(),
                            blueprint_id: None,
                            name: "Custom Subagent".to_string(),
                            role: "Specialist Reviewer".to_string(),
                            badge_code: "STEP".to_string(),
                            accent_hex: "#7C5CFF".to_string(),
                            wave: next_wave.clamp(1, 9),
                            stage_kind: StageKind::Parallel,
                            model_hint: ModelHint::Balanced,
                            objective: "Inspect {{BRANCH}} in {{REPO_NAME}}.".to_string(),
                            output_contract: "Structured findings with file:line.".to_string(),
                            guardrails: "Cite only verified code.".to_string(),
                            can_edit_files: false,
                            max_iterations: 1,
                        };
                        state.selected_step_id = Some(new_step.id);
                        tpl.steps.push(new_step);
                        actions.dirty = true;
                    }
                });

                ui.add_space(8.0);

                // Visual Wave Pipeline
                let mut waves: BTreeMap<u8, Vec<SubagentStep>> = BTreeMap::new();
                for s in &tpl.steps {
                    waves.entry(s.wave).or_default().push(s.clone());
                }

                if waves.is_empty() {
                    ui.label(
                        RichText::new("No subagents yet. Use '+ Add Blueprint' or '+ Blank Subagent' above.")
                            .size(12.0)
                            .color(tokens.text_muted),
                    );
                } else {
                    let wave_keys: Vec<u8> = waves.keys().copied().collect();
                    for (w_idx, wave_num) in wave_keys.iter().enumerate() {
                        let steps = &waves[wave_num];
                        let stage = steps[0].stage_kind;
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("Wave {wave_num}"))
                                    .size(12.0)
                                    .strong()
                                    .color(tokens.text_primary),
                            );
                            stage_pill(ui, tokens, stage);
                            if stage == StageKind::VerifierLoop {
                                let max_loops =
                                    steps.iter().map(|s| s.max_iterations.max(1)).max().unwrap_or(2);
                                badge_pill(
                                    ui,
                                    &format!("LOOP x{max_loops}"),
                                    tokens.accent_coral,
                                );
                            }
                        });
                        ui.add_space(4.0);

                        match stage {
                            StageKind::Parallel => {
                                let col_count = steps.len().clamp(1, 3);
                                for row in steps.chunks(col_count) {
                                    ui.columns(col_count, |cols| {
                                        for (idx, step) in row.iter().enumerate() {
                                            render_pipeline_step_card(
                                                &mut cols[idx],
                                                tokens,
                                                step,
                                                state.selected_step_id == Some(step.id),
                                                &mut state.selected_step_id,
                                            );
                                        }
                                    });
                                    ui.add_space(6.0);
                                }
                            }
                            StageKind::Sequential | StageKind::VerifierLoop => {
                                for (s_idx, step) in steps.iter().enumerate() {
                                    render_pipeline_step_card(
                                        ui,
                                        tokens,
                                        step,
                                        state.selected_step_id == Some(step.id),
                                        &mut state.selected_step_id,
                                    );
                                    if stage == StageKind::Sequential && s_idx + 1 < steps.len() {
                                        ui.label(
                                            RichText::new("   |  v")
                                                .size(11.0)
                                                .monospace()
                                                .color(tokens.accent_amber),
                                        );
                                    }
                                }
                            }
                        }

                        if w_idx + 1 < wave_keys.len() {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("   |  next wave  v")
                                    .size(11.0)
                                    .monospace()
                                    .color(tokens.text_muted),
                            );
                            ui.add_space(4.0);
                        }
                    }
                }
            });

            ui.add_space(8.0);

            // Inline Step Inspector Card
            if let Some(step_id) = state.selected_step_id
                && let Some(pos) = tpl.steps.iter().position(|s| s.id == step_id)
            {
                let mut delete_step = false;
                let mut duplicate_step = false;
                section_card(ui, tokens, |ui| {
                    let step = &mut tpl.steps[pos];
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("SUBAGENT STEP INSPECTOR")
                                .size(11.0)
                                .strong()
                                .color(tokens.text_muted),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Delete Step")
                                            .size(11.5)
                                            .color(tokens.accent_coral),
                                    )
                                    .fill(color_with_alpha(tokens.accent_coral, 24))
                                    .stroke(Stroke::new(
                                        1.0,
                                        color_with_alpha(tokens.accent_coral, 110),
                                    )),
                                )
                                .clicked()
                            {
                                delete_step = true;
                            }
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Duplicate Step")
                                            .size(11.5)
                                            .color(tokens.accent_sky),
                                    )
                                    .fill(color_with_alpha(tokens.accent_sky, 24))
                                    .stroke(Stroke::new(
                                        1.0,
                                        color_with_alpha(tokens.accent_sky, 110),
                                    )),
                                )
                                .clicked()
                            {
                                duplicate_step = true;
                            }
                        });
                    });

                    ui.add_space(6.0);

                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Name:").size(12.0).color(tokens.text_secondary));
                        if ui
                            .add(egui::TextEdit::singleline(&mut step.name).desired_width(210.0))
                            .changed()
                        {
                            actions.dirty = true;
                        }
                        ui.label(RichText::new("Badge:").size(12.0).color(tokens.text_secondary));
                        if ui
                            .add(egui::TextEdit::singleline(&mut step.badge_code).desired_width(60.0))
                            .changed()
                        {
                            step.badge_code = step.badge_code.chars().take(4).collect();
                            actions.dirty = true;
                        }
                        ui.label(RichText::new("Role:").size(12.0).color(tokens.text_secondary));
                        if ui
                            .add(egui::TextEdit::singleline(&mut step.role).desired_width(180.0))
                            .changed()
                        {
                            actions.dirty = true;
                        }
                    });

                    ui.add_space(4.0);

                    // Wave, StageKind, ModelHint, Iterations, CanEdit, Accent Swatches
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Wave:").size(12.0).color(tokens.text_secondary));
                        if ui.button("-").clicked() && step.wave > 1 {
                            step.wave -= 1;
                            actions.dirty = true;
                        }
                        ui.label(RichText::new(format!("{}", step.wave)).strong());
                        if ui.button("+").clicked() && step.wave < 9 {
                            step.wave += 1;
                            actions.dirty = true;
                        }

                        ui.separator();

                        egui::ComboBox::from_id_salt("step_stage_combo")
                            .selected_text(step.stage_kind.label())
                            .width(120.0)
                            .show_ui(ui, |ui| {
                                for kind in StageKind::all() {
                                    if ui
                                        .selectable_value(&mut step.stage_kind, *kind, kind.label())
                                        .changed()
                                    {
                                        actions.dirty = true;
                                    }
                                }
                            });

                        egui::ComboBox::from_id_salt("step_model_combo")
                            .selected_text(step.model_hint.label())
                            .width(115.0)
                            .show_ui(ui, |ui| {
                                for hint in ModelHint::all() {
                                    if ui
                                        .selectable_value(&mut step.model_hint, *hint, hint.label())
                                        .changed()
                                    {
                                        actions.dirty = true;
                                    }
                                }
                            });

                        if ui.checkbox(&mut step.can_edit_files, "Can Edit Files").changed() {
                            actions.dirty = true;
                        }

                        ui.label(RichText::new("Max Iter:").size(12.0).color(tokens.text_secondary));
                        let mut iter_u8 = step.max_iterations.max(1);
                        if ui
                            .add(egui::DragValue::new(&mut iter_u8).range(1..=6))
                            .changed()
                        {
                            step.max_iterations = iter_u8;
                            actions.dirty = true;
                        }
                    });

                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Accent:")
                                .size(12.0)
                                .color(tokens.text_secondary),
                        );
                        for (label, hex) in SWATCHES {
                            let col = parse_hex_color(hex).unwrap_or(tokens.accent_primary);
                            let selected = step.accent_hex.eq_ignore_ascii_case(hex);
                            let btn = egui::Button::new(RichText::new(" ").size(11.0))
                                .fill(col)
                                .stroke(if selected {
                                    Stroke::new(2.0, tokens.text_primary)
                                } else {
                                    Stroke::new(1.0, tokens.border_subtle)
                                })
                                .corner_radius(CornerRadius::same(10))
                                .min_size(egui::vec2(20.0, 20.0));
                            if ui.add(btn).on_hover_text(*label).clicked() {
                                step.accent_hex = (*hex).to_string();
                                actions.dirty = true;
                            }
                        }
                    });

                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Objective")
                            .size(11.5)
                            .color(tokens.text_secondary),
                    );
                    if ui
                        .add(
                            egui::TextEdit::multiline(&mut step.objective)
                                .desired_rows(2)
                                .desired_width(f32::INFINITY),
                        )
                        .changed()
                    {
                        actions.dirty = true;
                    }

                    ui.label(
                        RichText::new("Output Contract")
                            .size(11.5)
                            .color(tokens.text_secondary),
                    );
                    if ui
                        .add(
                            egui::TextEdit::multiline(&mut step.output_contract)
                                .desired_rows(2)
                                .desired_width(f32::INFINITY),
                        )
                        .changed()
                    {
                        actions.dirty = true;
                    }

                    ui.label(
                        RichText::new("Guardrails")
                            .size(11.5)
                            .color(tokens.text_secondary),
                    );
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut step.guardrails)
                                .desired_width(f32::INFINITY),
                        )
                        .changed()
                    {
                        actions.dirty = true;
                    }
                });

                if delete_step {
                    tpl.steps.remove(pos);
                    state.selected_step_id = tpl.steps.first().map(|s| s.id);
                    actions.dirty = true;
                    actions.toast = Some(("Removed subagent step".to_string(), tokens.accent_coral));
                } else if duplicate_step {
                    let mut dup = tpl.steps[pos].clone();
                    dup.id = Uuid::new_v4();
                    dup.name = format!("{} (Copy)", dup.name);
                    let new_id = dup.id;
                    tpl.steps.insert(pos + 1, dup);
                    state.selected_step_id = Some(new_id);
                    actions.dirty = true;
                    actions.toast = Some(("Duplicated subagent step".to_string(), tokens.accent_sky));
                }
            }
        });

    actions
}

fn render_pipeline_step_card(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    step: &SubagentStep,
    selected: bool,
    selected_step_id: &mut Option<Uuid>,
) {
    let accent = parse_hex_color(&step.accent_hex)
        .unwrap_or_else(|| stage_color(tokens, step.stage_kind));
    let badge = if step.badge_code.trim().is_empty() {
        "STEP"
    } else {
        step.badge_code.trim()
    };

    let card_resp = selectable_accent_card(ui, tokens, accent, selected, false, |ui| {
        ui.horizontal(|ui| {
            badge_pill(ui, badge, accent);
            ui.add(
                egui::Label::new(
                    RichText::new(&step.name)
                        .size(12.5)
                        .strong()
                        .color(tokens.text_primary),
                )
                .truncate(),
            );
        });
        ui.label(
            RichText::new(format!(
                "{} | {} | {}",
                step.role,
                step.model_hint.label(),
                if step.can_edit_files { "Edit" } else { "Read-Only" }
            ))
            .size(11.0)
            .color(tokens.text_secondary),
        );
    });

    if card_resp.clicked() {
        *selected_step_id = Some(step.id);
    }
}
