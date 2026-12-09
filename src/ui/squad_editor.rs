use egui::{Color32, CornerRadius, Frame, Margin, RichText, Sense, Shadow, Stroke, Ui};
use uuid::Uuid;

use crate::model::{
    ModelHint, StageKind, SubagentBlueprint, SubagentStep, parallel_write_conflict_waves,
};

use super::motion::{
    DURATION_FAST, DURATION_MEDIUM, DURATION_MICRO, anim_bool, anim_bool_eased,
    animated_disclosure, ease_out_back_subtle, paint_elevated_glow,
};
use super::rich_editor::{RichEditorConfig, rich_text_editor};
use super::theme::{
    ThemeTokens, blend_color, color_with_alpha, darken_color, lighten_color, parse_hex_color,
};
use super::widgets::{
    ButtonTone, InteractiveCardStyle, StyledButton, badge_pill, claim_focus_slot,
    enhance_checkbox_focus, enhance_standard_focus, finalize_interactive_response,
    handle_horizontal_group_arrows, interactive_card, optional_field_label, request_focus_slot,
    restore_focus_id, right_aligned_horizontal, stage_color,
};

const SWATCHES: &[(&str, &str)] = &[
    ("Violet", "#7C5CFF"),
    ("Sky", "#38BDF8"),
    ("Mint", "#22D399"),
    ("Amber", "#F59E0B"),
    ("Coral", "#FB7185"),
    ("Slate", "#9CA3B5"),
];

pub fn step_edit_btn_id(id_prefix: &str, step_id: Uuid) -> egui::Id {
    egui::Id::unique((id_prefix, "edit_btn", step_id))
}

pub struct StepListState<'a> {
    pub expanded_step_id: &'a mut Option<Uuid>,
    pub advanced_step_open: &'a mut bool,
}

pub struct StepListConfig<'a> {
    pub id_prefix: &'a str,
    pub focus_slot_agent_name: &'static str,
    pub empty_message: &'a str,
}

pub struct StepDeleteClick {
    pub step_id: Uuid,
    pub step_name: String,
    pub trigger_id: egui::Id,
}

pub struct StepListOutcome {
    pub dirty: bool,
    pub request_delete_step: Option<StepDeleteClick>,
    pub toast: Option<(String, Color32)>,
}

/// Builds a new `SubagentStep` from a preset `SubagentBlueprint`.
pub fn make_step_from_blueprint(bp: &SubagentBlueprint, wave: u8) -> SubagentStep {
    SubagentStep {
        id: Uuid::new_v4(),
        blueprint_id: Some(bp.id),
        name: bp.name.clone(),
        role: bp.role.clone(),
        badge_code: bp.badge_code.clone(),
        accent_hex: bp.accent_hex.clone(),
        wave: wave.clamp(1, 9),
        stage_kind: bp.default_stage_kind,
        model_hint: bp.default_model_hint,
        model_name: String::new(),
        effort: String::new(),
        objective: bp.objective.clone(),
        output_contract: bp.output_contract.clone(),
        guardrails: bp.guardrails.clone(),
        can_edit_files: bp.can_edit_files,
        owned_paths: String::new(),
        use_worktree: false,
        max_iterations: if bp.default_stage_kind == StageKind::VerifierLoop {
            2
        } else {
            1
        },
    }
}

/// Builds a blank starter `SubagentStep` for Fast Mode (zero pre-defined boilerplate).
pub fn make_fast_step(wave: u8) -> SubagentStep {
    SubagentStep {
        id: Uuid::new_v4(),
        blueprint_id: None,
        name: String::new(),
        role: String::new(),
        badge_code: "AGNT".to_string(),
        accent_hex: "#7C5CFF".to_string(),
        wave: wave.clamp(1, 9),
        stage_kind: StageKind::Parallel,
        model_hint: ModelHint::Balanced,
        model_name: String::new(),
        effort: String::new(),
        objective: String::new(),
        output_contract: String::new(),
        guardrails: String::new(),
        can_edit_files: false,
        owned_paths: String::new(),
        use_worktree: false,
        max_iterations: 1,
    }
}

/// Builds a blank custom `SubagentStep` (zero pre-defined boilerplate).
pub fn make_custom_step(wave: u8) -> SubagentStep {
    SubagentStep {
        id: Uuid::new_v4(),
        blueprint_id: None,
        name: String::new(),
        role: String::new(),
        badge_code: "AGNT".to_string(),
        accent_hex: "#7C5CFF".to_string(),
        wave: wave.clamp(1, 9),
        stage_kind: StageKind::Parallel,
        model_hint: ModelHint::Balanced,
        model_name: String::new(),
        effort: String::new(),
        objective: String::new(),
        output_contract: String::new(),
        guardrails: String::new(),
        can_edit_files: false,
        owned_paths: String::new(),
        use_worktree: false,
        max_iterations: 1,
    }
}

/// Renders the editable list of subagent steps sorted by wave, shared between
/// `My Templates` and the inline Step 2 PR Squad editor.
pub fn render_squad_steps_list(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    steps: &mut Vec<SubagentStep>,
    mut disabled_step_ids: Option<&mut Vec<Uuid>>,
    state: StepListState<'_>,
    config: &StepListConfig<'_>,
) -> StepListOutcome {
    let mut outcome = StepListOutcome {
        dirty: false,
        request_delete_step: None,
        toast: None,
    };

    // Sort steps cleanly by wave for display, preserving indices
    let mut ordered_indices: Vec<usize> = (0..steps.len()).collect();
    ordered_indices.sort_by_key(|&i| steps[i].wave);

    let mut duplicate_step_idx: Option<usize> = None;

    let disabled_slice: &[Uuid] = disabled_step_ids
        .as_deref()
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let conflict_waves = parallel_write_conflict_waves(steps, disabled_slice);
    if !conflict_waves.is_empty() {
        let wave_labels: Vec<String> = conflict_waves
            .iter()
            .map(|w| format!("Wave {w}"))
            .collect();
        Frame::new()
            .fill(color_with_alpha(tokens.accent_amber, 24))
            .stroke(Stroke::new(1.0, color_with_alpha(tokens.accent_amber, 130)))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(10, 7))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.add(
                    egui::Label::new(
                        RichText::new(format!(
                            "Parallel edit warning ({}): 2+ parallel steps can edit files. Set Owned Scope or Worktree isolation under Advanced to avoid file collisions.",
                            wave_labels.join(", ")
                        ))
                        .size(11.5)
                        .color(tokens.accent_amber),
                    )
                    .wrap(),
                );
            });
        ui.add_space(6.0);
    }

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
                        RichText::new(config.empty_message)
                            .size(12.5)
                            .color(tokens.text_muted),
                    );
                });
            });
    }

    for idx in ordered_indices {
        let step_id = steps[idx].id;
        let is_expanded = *state.expanded_step_id == Some(step_id);
        let is_muted = disabled_step_ids
            .as_ref()
            .is_some_and(|ids| ids.contains(&step_id));
        let accent = parse_hex_color(&steps[idx].accent_hex)
            .unwrap_or_else(|| stage_color(tokens, steps[idx].stage_kind));

        let muted_t = anim_bool(
            ui.ctx(),
            egui::Id::unique((config.id_prefix, "muted_t", step_id)),
            is_muted,
            DURATION_FAST,
        );
        let expanded_t = anim_bool(
            ui.ctx(),
            egui::Id::unique((config.id_prefix, "expanded_t", step_id)),
            is_expanded,
            DURATION_MEDIUM,
        );
        let badge_col = blend_color(accent, tokens.text_muted, muted_t);
        let name_col = blend_color(tokens.text_primary, tokens.text_muted, muted_t);
        let card_fill = blend_color(
            tokens.bg_surface_elevated,
            color_with_alpha(accent, 22),
            expanded_t,
        );
        let card_stroke = Stroke::new(
            1.0 + 0.4 * expanded_t,
            blend_color(tokens.border_subtle, accent, expanded_t),
        );
        let card_shadow = if expanded_t > 0.05 {
            let a = ((if tokens.is_dark { 36.0 } else { 22.0 }) * expanded_t).round() as u8;
            Shadow {
                offset: [0, 3],
                blur: 12,
                spread: 0,
                color: color_with_alpha(accent, a),
            }
        } else {
            Shadow::NONE
        };

        Frame::new()
            .fill(card_fill)
            .stroke(card_stroke)
            .corner_radius(CornerRadius::same(9))
            .inner_margin(Margin::symmetric(12, 9))
            .shadow(card_shadow)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());

                // Header row: [BADGE] Name — Wave N · StageKind + actions
                let mut row_clicked = false;
                let step_display_name = if steps[idx].name.trim().is_empty() {
                    "Untitled Agent".to_string()
                } else {
                    steps[idx].name.trim().to_string()
                };
                ui.horizontal(|ui| {
                    let header_label = format!("Toggle agent details: {step_display_name}");
                    let header_resp = interactive_card(
                        ui,
                        tokens,
                        InteractiveCardStyle::new(accent)
                            .selected(is_expanded)
                            .corner_radius(7)
                            .inner_margin(Margin::symmetric(6, 3))
                            .fill_width(false)
                            .idle_fill(Color32::TRANSPARENT)
                            .idle_border(Color32::TRANSPARENT),
                        &header_label,
                        |ui| {
                            ui.horizontal(|ui| {
                                badge_pill(ui, &steps[idx].badge_code, badge_col);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&step_display_name)
                                            .size(13.0)
                                            .strong()
                                            .color(name_col),
                                    )
                                    .selectable(false),
                                );
                                let stage_summary = if steps[idx].stage_kind
                                    == StageKind::VerifierLoop
                                    || steps[idx].max_iterations > 1
                                {
                                    format!(
                                        "— Wave {} · {} · max {} pass(es)",
                                        steps[idx].wave,
                                        steps[idx].stage_kind.label(),
                                        steps[idx].max_iterations.max(1)
                                    )
                                } else {
                                    format!(
                                        "— Wave {} · {}",
                                        steps[idx].wave,
                                        steps[idx].stage_kind.label()
                                    )
                                };
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(stage_summary)
                                            .size(11.5)
                                            .color(tokens.text_muted),
                                    )
                                    .selectable(false),
                                );
                                if let Some(summary) = steps[idx].model_effort_summary() {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!("· {summary}"))
                                                .size(11.0)
                                                .color(tokens.accent_sky),
                                        )
                                        .selectable(false),
                                    );
                                }
                            });
                        },
                    );
                    if header_resp.clicked() {
                        row_clicked = true;
                    }

                    right_aligned_horizontal(ui, (config.id_prefix, "row_actions", step_id), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;

                        if ui
                            .add_enabled(
                                steps[idx].wave > 1,
                                StyledButton::new(tokens, "Wave -", ButtonTone::Secondary)
                                    .font_size(10.5)
                                    .fill_override(tokens.bg_input)
                                    .corner_radius(6)
                                    .padding(egui::vec2(7.0, 4.0)),
                            )
                            .on_hover_text("Move agent to an earlier wave")
                            .on_disabled_hover_text("Already at Wave 1")
                            .clicked()
                        {
                            steps[idx].wave = (steps[idx].wave - 1).max(1);
                            outcome.dirty = true;
                        }

                        if ui
                            .add_enabled(
                                steps[idx].wave < 9,
                                StyledButton::new(tokens, "Wave +", ButtonTone::Secondary)
                                    .font_size(10.5)
                                    .fill_override(tokens.bg_input)
                                    .corner_radius(6)
                                    .padding(egui::vec2(7.0, 4.0)),
                            )
                            .on_hover_text("Move agent to a later wave")
                            .on_disabled_hover_text("Already at maximum wave (9)")
                            .clicked()
                        {
                            steps[idx].wave = (steps[idx].wave + 1).min(9);
                            outcome.dirty = true;
                        }

                        let expand_txt = if is_expanded { "Done" } else { "Edit" };
                        if ui
                            .add(
                                StyledButton::new(tokens, expand_txt, ButtonTone::Secondary)
                                    .id(step_edit_btn_id(config.id_prefix, step_id))
                                    .font_size(11.0)
                                    .fill_override(tokens.bg_input)
                                    .corner_radius(6)
                                    .padding(egui::vec2(8.0, 4.0)),
                            )
                            .clicked()
                        {
                            row_clicked = true;
                        }

                        if let Some(disabled_ids) = disabled_step_ids.as_mut() {
                            let label = if is_muted { "Off" } else { "On" };
                            let col = blend_color(tokens.accent_mint, tokens.text_muted, muted_t);
                            if ui
                                .add(
                                    StyledButton::new(tokens, label, ButtonTone::SoftAccent(col))
                                        .font_size(11.0)
                                        .strong()
                                        .selected(!is_muted)
                                        .corner_radius(12)
                                        .min_size(egui::vec2(44.0, 22.0))
                                        .padding(egui::vec2(7.0, 3.0)),
                                )
                                .on_hover_text(format!(
                                    "{} {} for this mission",
                                    if is_muted { "Enable" } else { "Mute" },
                                    steps[idx].name
                                ))
                                .clicked()
                            {
                                if is_muted {
                                    disabled_ids.retain(|id| *id != step_id);
                                } else {
                                    disabled_ids.push(step_id);
                                }
                                outcome.dirty = true;
                            }
                        }
                    });
                });

                if row_clicked {
                    if is_expanded {
                        *state.expanded_step_id = None;
                        restore_focus_id(ui.ctx(), step_edit_btn_id(config.id_prefix, step_id));
                    } else {
                        *state.expanded_step_id = Some(step_id);
                        *state.advanced_step_open = false;
                        request_focus_slot(ui.ctx(), config.focus_slot_agent_name);
                    }
                }

                // Inline expanded editor
                animated_disclosure(
                    ui,
                    (config.id_prefix, "disclosure", step_id),
                    is_expanded,
                    |ui| {
                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(8.0);

                        let step = &mut steps[idx];
                        ui.columns(2, |cols| {
                            let agent_name_lbl = cols[0].label(
                                RichText::new("Agent")
                                    .size(11.5)
                                    .strong()
                                    .color(tokens.text_secondary),
                            );
                            let agent_name_resp = cols[0]
                                .add(
                                    egui::TextEdit::singleline(&mut step.name)
                                        .hint_text("e.g. Feature Implementer")
                                        .desired_width(f32::INFINITY),
                                )
                                .labelled_by(agent_name_lbl.id);
                            enhance_standard_focus(&cols[0], &agent_name_resp, 6, tokens);
                            claim_focus_slot(
                                &cols[0],
                                &agent_name_resp,
                                config.focus_slot_agent_name,
                            );
                            if agent_name_resp.changed() {
                                outcome.dirty = true;
                            }

                            let role_lbl =
                                optional_field_label(&mut cols[1], tokens, "Role", 11.5, true);
                            let role_resp = cols[1]
                                .add(
                                    egui::TextEdit::singleline(&mut step.role)
                                        .hint_text("e.g. Security Guard")
                                        .desired_width(f32::INFINITY),
                                )
                                .labelled_by(role_lbl.id);
                            enhance_standard_focus(&cols[1], &role_resp, 6, tokens);
                            if role_resp.changed() {
                                outcome.dirty = true;
                            }
                        });

                        ui.add_space(8.0);
                        ui.columns(2, |cols| {
                            let model_lbl =
                                optional_field_label(&mut cols[0], tokens, "Model", 11.5, true);
                            let model_resp = cols[0]
                                .add(
                                    egui::TextEdit::singleline(&mut step.model_name)
                                        .hint_text("e.g. Claude Sonnet 4.6")
                                        .desired_width(f32::INFINITY),
                                )
                                .labelled_by(model_lbl.id);
                            enhance_standard_focus(&cols[0], &model_resp, 6, tokens);
                            if model_resp.changed() {
                                outcome.dirty = true;
                            }

                            let effort_lbl =
                                optional_field_label(&mut cols[1], tokens, "Effort", 11.5, true);
                            let effort_resp = cols[1]
                                .add(
                                    egui::TextEdit::singleline(&mut step.effort)
                                        .hint_text("high / medium / low")
                                        .desired_width(f32::INFINITY),
                                )
                                .labelled_by(effort_lbl.id);
                            enhance_standard_focus(&cols[1], &effort_resp, 6, tokens);
                            if effort_resp.changed() {
                                outcome.dirty = true;
                            }
                        });

                        ui.add_space(8.0);
                        optional_field_label(ui, tokens, "Instructions", 11.5, true);
                        ui.add_space(4.0);
                        if rich_text_editor(
                            ui,
                            tokens,
                            (config.id_prefix, "objective", step.id),
                            &mut step.objective,
                            RichEditorConfig::new(
                                "Goal and context for this slice (what to achieve, not step-by-step micromanagement)...",
                                4,
                            )
                                .with_accessible_label("Agent Objective"),
                        )
                        .changed
                        {
                            outcome.dirty = true;
                        }

                        ui.add_space(8.0);

                        // Collapsible Advanced settings
                        if ui
                            .add(
                                StyledButton::new(tokens, "Advanced", ButtonTone::Ghost)
                                    .disclosure_chevron(*state.advanced_step_open)
                                    .font_size(11.5)
                                .selected(*state.advanced_step_open)
                                .corner_radius(6)
                                .padding(egui::vec2(8.0, 4.0)),
                            )
                            .clicked()
                        {
                            *state.advanced_step_open = !*state.advanced_step_open;
                        }

                        animated_disclosure(
                            ui,
                            (config.id_prefix, "adv_disclosure", step_id),
                            *state.advanced_step_open,
                            |ui| {
                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    let stage_lbl = ui.label(
                                        RichText::new("Stage:")
                                            .size(11.5)
                                            .color(tokens.text_secondary),
                                    );
                                    let stage_resp = egui::ComboBox::from_id_salt((
                                        config.id_prefix,
                                        "stage",
                                        step.id,
                                    ))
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
                                                if *kind == StageKind::VerifierLoop
                                                    && step.max_iterations <= 1
                                                {
                                                    step.max_iterations = 2;
                                                }
                                                outcome.dirty = true;
                                            }
                                        }
                                    })
                                    .response
                                    .labelled_by(stage_lbl.id);
                                    enhance_standard_focus(ui, &stage_resp, 6, tokens);

                                    if step.stage_kind == StageKind::VerifierLoop {
                                        let current_passes = step.max_iterations.clamp(1, 5);
                                        let retry_lbl = ui.label(
                                            RichText::new("Max retries:")
                                                .size(11.5)
                                                .color(tokens.text_secondary),
                                        );
                                        let retry_text = if current_passes == 1 {
                                            "1 pass".to_string()
                                        } else {
                                            format!("{current_passes} passes")
                                        };
                                        let retry_resp = egui::ComboBox::from_id_salt((
                                            config.id_prefix,
                                            "max_retries",
                                            step.id,
                                        ))
                                        .selected_text(retry_text)
                                        .width(96.0)
                                        .show_ui(ui, |ui| {
                                            for passes in 1_u8..=5 {
                                                let lbl = if passes == 1 {
                                                    "1 pass".to_string()
                                                } else {
                                                    format!("{passes} passes")
                                                };
                                                if ui
                                                    .selectable_value(
                                                        &mut step.max_iterations,
                                                        passes,
                                                        lbl,
                                                    )
                                                    .changed()
                                                {
                                                    outcome.dirty = true;
                                                }
                                            }
                                        })
                                        .response
                                        .labelled_by(retry_lbl.id)
                                        .on_hover_text(
                                            "Limit fix-and-recheck retries on verification failures before stopping and reporting blockers.",
                                        );
                                        enhance_standard_focus(ui, &retry_resp, 6, tokens);
                                    }

                                    let edit_cb =
                                        ui.checkbox(&mut step.can_edit_files, "Can edit files");
                                    enhance_checkbox_focus(ui, &edit_cb, tokens);
                                    if edit_cb.changed() {
                                        outcome.dirty = true;
                                    }

                                    if step.can_edit_files {
                                        let wt_cb = ui.checkbox(
                                            &mut step.use_worktree,
                                            "Worktree isolated",
                                        );
                                        enhance_checkbox_focus(ui, &wt_cb, tokens);
                                        if wt_cb.changed() {
                                            outcome.dirty = true;
                                        }
                                    }
                                });

                                if step.can_edit_files {
                                    ui.add_space(6.0);
                                    let scope_lbl = optional_field_label(
                                        ui,
                                        tokens,
                                        "Owned Scope",
                                        11.5,
                                        false,
                                    );
                                    ui.add_space(3.0);
                                    let scope_resp = ui
                                        .add(
                                            egui::TextEdit::singleline(&mut step.owned_paths)
                                                .hint_text(
                                                    "Disjoint paths for parallel safety (e.g. src/compiler/, tests/)",
                                                )
                                                .desired_width(f32::INFINITY)
                                                .margin(Margin::symmetric(8, 5)),
                                        )
                                        .labelled_by(scope_lbl.id);
                                    enhance_standard_focus(ui, &scope_resp, 6, tokens);
                                    if scope_resp.changed() {
                                        outcome.dirty = true;
                                    }
                                }

                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    let badge_lbl = ui.label(
                                        RichText::new("Badge:")
                                            .size(11.5)
                                            .color(tokens.text_secondary),
                                    );
                                    let badge_resp = ui
                                        .add(
                                            egui::TextEdit::singleline(&mut step.badge_code)
                                                .desired_width(56.0),
                                        )
                                        .labelled_by(badge_lbl.id);
                                    enhance_standard_focus(ui, &badge_resp, 6, tokens);
                                    if badge_resp.changed() {
                                        step.badge_code =
                                            step.badge_code.chars().take(4).collect();
                                        outcome.dirty = true;
                                    }

                                    ui.label(
                                        RichText::new("Color:")
                                            .size(11.5)
                                            .color(tokens.text_secondary),
                                    );
                                    let mut swatch_items = Vec::with_capacity(SWATCHES.len());
                                    for (label, hex) in SWATCHES {
                                        let col = parse_hex_color(hex)
                                            .unwrap_or(tokens.accent_primary);
                                        let selected = step.accent_hex.eq_ignore_ascii_case(hex);
                                        let swatch_resp =
                                            color_swatch_button(ui, tokens, label, col, selected);
                                        swatch_items
                                            .push((swatch_resp.id, swatch_resp.enabled()));
                                        if swatch_resp.clicked() {
                                            step.accent_hex = (*hex).to_string();
                                            outcome.dirty = true;
                                        }
                                    }
                                    handle_horizontal_group_arrows(ui, &swatch_items);
                                });

                                ui.add_space(6.0);
                                optional_field_label(ui, tokens, "Output Contract", 11.5, false);
                                ui.add_space(3.0);
                                if rich_text_editor(
                                    ui,
                                    tokens,
                                    (config.id_prefix, "output_contract", step.id),
                                    &mut step.output_contract,
                                    RichEditorConfig::new(
                                        "Completion criteria or deliverable format (optional)...",
                                        3,
                                    )
                                        .with_accessible_label("Output Contract"),
                                )
                                .changed
                                {
                                    outcome.dirty = true;
                                }

                                ui.add_space(6.0);
                                optional_field_label(ui, tokens, "Guardrails", 11.5, false);
                                ui.add_space(3.0);
                                if rich_text_editor(
                                    ui,
                                    tokens,
                                    (config.id_prefix, "guardrails", step.id),
                                    &mut step.guardrails,
                                    RichEditorConfig::new(
                                        "Boundaries that truly matter — say when each rule applies and why...",
                                        2,
                                    )
                                        .with_accessible_label("Guardrails"),
                                )
                                .changed
                                {
                                    outcome.dirty = true;
                                }

                                ui.add_space(8.0);
                                ui.horizontal(|ui| {
                                    if ui
                                        .add(
                                            StyledButton::new(
                                                tokens,
                                                "Duplicate",
                                                ButtonTone::Secondary,
                                            )
                                            .font_size(11.5)
                                            .fill_override(tokens.bg_surface)
                                            .corner_radius(6),
                                        )
                                        .clicked()
                                    {
                                        duplicate_step_idx = Some(idx);
                                    }

                                    let del_agent_resp = ui.add(
                                        StyledButton::new(
                                            tokens,
                                            "Delete Agent",
                                            ButtonTone::SoftAccent(tokens.accent_coral),
                                        )
                                        .font_size(11.5)
                                        .corner_radius(6),
                                    );
                                    if del_agent_resp.clicked() {
                                        let del_name = if step.name.trim().is_empty() {
                                            "Untitled Agent".to_string()
                                        } else {
                                            step.name.clone()
                                        };
                                        outcome.request_delete_step = Some(StepDeleteClick {
                                            step_id: step.id,
                                            step_name: del_name,
                                            trigger_id: del_agent_resp.id,
                                        });
                                    }
                                });
                            },
                        );
                    },
                );
            });
        ui.add_space(6.0);
    }

    if let Some(d_idx) = duplicate_step_idx {
        let mut dup = steps[d_idx].clone();
        dup.id = Uuid::new_v4();
        let base_name = if dup.name.trim().is_empty() {
            "Untitled Agent"
        } else {
            dup.name.trim()
        };
        dup.name = format!("{base_name} (Copy)");
        *state.expanded_step_id = Some(dup.id);
        *state.advanced_step_open = false;
        request_focus_slot(ui.ctx(), config.focus_slot_agent_name);
        steps.push(dup);
        outcome.dirty = true;
    }

    outcome
}

/// Renders `+ Add Agent` (and legacy `+ Saved Agent` when `blueprints` is non-empty).
/// Returns `Some((new_step, optional_toast))` when the user adds an agent.
pub fn render_add_agent_buttons(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    blueprints: &[SubagentBlueprint],
    next_wave: u8,
) -> Option<(SubagentStep, Option<String>)> {
    let mut added: Option<(SubagentStep, Option<String>)> = None;

    if ui
        .add(
            StyledButton::new(tokens, "+ Add Agent", ButtonTone::Secondary)
                .font_size(12.0)
                .corner_radius(7),
        )
        .clicked()
    {
        added = Some((make_custom_step(next_wave), None));
    }

    if !blueprints.is_empty() {
        let btn_id = ui.make_persistent_id("add_saved_agent_menu_btn");
        let popup_id = btn_id.with("popup");
        let is_open = egui::Popup::is_id_open(ui.ctx(), popup_id);
        let menu_resp = ui.add(
            StyledButton::new(
                tokens,
                "+ Saved Agent",
                ButtonTone::SoftAccent(tokens.accent_primary),
            )
            .id(btn_id)
            .font_size(12.0)
            .strong()
            .selected(is_open)
            .disclosure_chevron(is_open)
            .corner_radius(7),
        );
        egui::Popup::menu(&menu_resp).id(popup_id).show(|ui| {
            for bp in blueprints {
                let label = format!("[{}] {} — {}", bp.badge_code, bp.name, bp.role);
                if ui.button(label).clicked() {
                    let new_step = make_step_from_blueprint(bp, next_wave);
                    added = Some((new_step, Some(format!("Added {}", bp.name))));
                    ui.close();
                }
            }
        });
    }

    added
}

fn color_swatch_button(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    label: &str,
    color: Color32,
    selected: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), Sense::click());
    let enabled = ui.is_enabled();
    let acc_label = format!("Color: {label}");
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, enabled, selected, &acc_label)
    });

    let radius = CornerRadius::same(10);
    let hovered = enabled && resp.hovered();
    let pressed = enabled && resp.is_pointer_button_down_on();
    let hover_t = anim_bool(ui.ctx(), resp.id.with("swatch_hover"), hovered, DURATION_MICRO);
    let press_t = anim_bool(ui.ctx(), resp.id.with("swatch_press"), pressed, 0.075);
    let sel_pop = anim_bool_eased(
        ui.ctx(),
        resp.id.with("swatch_sel"),
        selected,
        DURATION_MEDIUM,
        ease_out_back_subtle,
    );

    if ui.is_rect_visible(rect) {
        let fill = blend_color(
            blend_color(color, lighten_color(color, 0.14), hover_t),
            darken_color(color, 0.18),
            press_t,
        );
        let delta = 1.2 * hover_t + 0.5 * sel_pop.min(1.0) - 1.8 * press_t;
        let paint_rect = rect.expand(delta);
        let stroke_w =
            1.0 + 1.0 * sel_pop.clamp(0.0, 1.0) + 0.5 * hover_t * (1.0 - sel_pop.clamp(0.0, 1.0));
        let stroke_col = blend_color(
            tokens.border_subtle,
            tokens.text_primary,
            sel_pop.clamp(0.0, 1.0).max(hover_t).max(press_t),
        );
        let painter = ui.painter();
        if hover_t > 0.05 || sel_pop > 0.05 {
            paint_elevated_glow(
                painter,
                paint_rect,
                radius,
                color,
                (hover_t * 0.65 + sel_pop.clamp(0.0, 1.0) * 0.55).min(1.0),
                tokens.is_dark,
            );
        }
        painter.rect_filled(paint_rect, radius, fill);
        painter.rect_stroke(
            paint_rect,
            radius,
            Stroke::new(stroke_w, stroke_col),
            egui::StrokeKind::Inside,
        );
        if sel_pop > 0.05 {
            let dot_alpha = (235.0 * sel_pop.clamp(0.0, 1.0)).round() as u8;
            painter.circle_filled(
                paint_rect.center(),
                2.6 * sel_pop.max(0.0),
                color_with_alpha(Color32::WHITE, dot_alpha),
            );
        }
    }

    finalize_interactive_response(ui, &resp, radius, tokens, true);
    resp.on_hover_text(label)
}
