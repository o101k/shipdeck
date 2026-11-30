use egui::{Color32, CornerRadius, Frame, Margin, RichText, ScrollArea, Sense, Shadow, Stroke, Ui};
use uuid::Uuid;

use crate::model::{ModelHint, OrchestrationTemplate, StageKind, SubagentBlueprint, SubagentStep};
use crate::storage::AppData;

use super::motion::{
    DURATION_FAST, DURATION_MEDIUM, DURATION_MICRO, anim_bool, anim_bool_eased,
    animated_disclosure, ease_out_back_subtle, entrance_progress, paint_elevated_glow,
    transition_progress, with_slide_fade,
};
use super::rich_editor::{RichEditorConfig, rich_text_editor};
use super::theme::{
    ThemeTokens, blend_color, color_with_alpha, darken_color, lighten_color, parse_hex_color,
};
use super::widgets::{
    ButtonTone, InteractiveCardStyle, StyledButton, badge_pill, claim_focus_slot,
    claim_form_entry_focus, consume_escape_in_workspace, enhance_checkbox_focus,
    enhance_standard_focus, finalize_interactive_response, handle_horizontal_group_arrows,
    interactive_card, request_focus_slot, request_form_entry_focus, restore_focus_id,
    right_aligned_horizontal, section_card, stage_color,
};

const FOCUS_SLOT_AGENT_NAME: &str = "templates_agent_name_input";
const FOCUS_SLOT_DELETE_TPL: &str = "templates_delete_btn";
const FOCUS_SLOT_DELETE_TPL_CANCEL: &str = "templates_delete_cancel_btn";

fn agent_edit_btn_id(step_id: Uuid) -> egui::Id {
    egui::Id::unique(("tpl_step_edit_btn", step_id))
}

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
    confirm_delete_gen: u64,
}

impl SimpleTemplatesState {
    pub fn with_selected(selected_template_id: Option<Uuid>) -> Self {
        Self {
            selected_template_id,
            ..Default::default()
        }
    }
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

    if state.confirm_delete_template && consume_escape_in_workspace(ui) {
        state.confirm_delete_template = false;
        request_focus_slot(ui.ctx(), FOCUS_SLOT_DELETE_TPL);
    } else if let Some(exp_id) = state.expanded_step_id
        && consume_escape_in_workspace(ui)
    {
        state.expanded_step_id = None;
        restore_focus_id(ui.ctx(), agent_edit_btn_id(exp_id));
    }

    // Header: My Templates + + New Template + Duplicate + <- Back to PR
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("My Templates")
                .size(20.0)
                .family(super::theme::semibold_family())
                .color(tokens.text_primary),
        );
        right_aligned_horizontal(ui, "templates_header_actions", |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;

            if ui
                .add(
                    StyledButton::new(tokens, "+ New Template", ButtonTone::Primary)
                        .font_size(12.0)
                        .strong()
                        .corner_radius(8)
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

            if let Some(sel_id) = state.selected_template_id
                && ui
                    .add(
                        StyledButton::new(tokens, "Duplicate", ButtonTone::Secondary)
                            .font_size(12.0)
                            .corner_radius(8)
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
                    StyledButton::new(tokens, "<- Back to PR", ButtonTone::Secondary)
                        .font_size(12.0)
                        .corner_radius(8)
                        .min_size(egui::vec2(110.0, 32.0)),
                )
                .clicked()
            {
                actions.back_to_pr = true;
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
                if ui
                    .add(
                        StyledButton::new(
                            tokens,
                            format!("{} ({})", tpl.name, tpl.steps.len()),
                            ButtonTone::Secondary,
                        )
                        .font_size(12.0)
                        .strong()
                        .selected(active)
                        .corner_radius(16),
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
    let mut removed_step_id: Option<Uuid> = None;

    let tpl_switch_t = transition_progress(
        ui.ctx(),
        egui::Id::unique("simple_templates_selection_switch"),
        sel_id.as_u128() as u64,
        DURATION_FAST,
    );

    ScrollArea::vertical()
        .id_salt("simple_templates_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            with_slide_fade(ui, tpl_switch_t, egui::vec2(0.0, 8.0), |ui| {
            let tpl = &mut data.templates[tpl_idx];

            // Template Name & 1-line Description
            section_card(ui, tokens, |ui| {
                ui.columns(2, |cols| {
                    let name_lbl = cols[0].label(
                        RichText::new("Template Name")
                            .size(12.0)
                            .strong()
                            .color(tokens.text_secondary),
                    );
                    cols[0].add_space(3.0);
                    let name_resp = cols[0]
                        .add(
                            egui::TextEdit::singleline(&mut tpl.name)
                                .desired_width(f32::INFINITY)
                                .margin(Margin::symmetric(10, 7)),
                        )
                        .labelled_by(name_lbl.id);
                    enhance_standard_focus(&cols[0], &name_resp, 6, tokens);
                    claim_form_entry_focus(&cols[0], &name_resp);
                    if name_resp.changed() {
                        actions.dirty = true;
                    }

                    let desc_lbl = cols[1].label(
                        RichText::new("1-line Description")
                            .size(12.0)
                            .strong()
                            .color(tokens.text_secondary),
                    );
                    cols[1].add_space(3.0);
                    let desc_resp = cols[1]
                        .add(
                            egui::TextEdit::singleline(&mut tpl.description)
                                .desired_width(f32::INFINITY)
                                .margin(Margin::symmetric(10, 7)),
                        )
                        .labelled_by(desc_lbl.id);
                    enhance_standard_focus(&cols[1], &desc_resp, 6, tokens);
                    if desc_resp.changed() {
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

                    let expanded_t = anim_bool(
                        ui.ctx(),
                        egui::Id::unique(("tpl_step_expanded_t", step_id)),
                        is_expanded,
                        DURATION_MEDIUM,
                    );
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
                        let a = ((if tokens.is_dark { 36.0 } else { 22.0 }) * expanded_t).round()
                            as u8;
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

                            // Header row: [BADGE] Name — Wave N · StageKind + Wave -/+ buttons
                            let mut row_clicked = false;
                            ui.horizontal(|ui| {
                                let header_label =
                                    format!("Toggle agent details: {}", tpl.steps[idx].name);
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
                                            badge_pill(ui, &tpl.steps[idx].badge_code, accent);
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&tpl.steps[idx].name)
                                                        .size(13.0)
                                                        .strong()
                                                        .color(tokens.text_primary),
                                                )
                                                .selectable(false),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(format!(
                                                        "— Wave {} · {}",
                                                        tpl.steps[idx].wave,
                                                        tpl.steps[idx].stage_kind.label()
                                                    ))
                                                    .size(11.5)
                                                    .color(tokens.text_muted),
                                                )
                                                .selectable(false),
                                            );
                                            if let Some(summary) =
                                                tpl.steps[idx].model_effort_summary()
                                            {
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

                                right_aligned_horizontal(
                                    ui,
                                    ("tpl_agent_row_actions", step_id),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;

                                        if ui
                                            .add_enabled(
                                                tpl.steps[idx].wave > 1,
                                                StyledButton::new(
                                                    tokens,
                                                    "Wave -",
                                                    ButtonTone::Secondary,
                                                )
                                                .font_size(10.5)
                                                .fill_override(tokens.bg_input)
                                                .corner_radius(6)
                                                .padding(egui::vec2(7.0, 4.0)),
                                            )
                                            .on_hover_text("Move agent to an earlier wave")
                                            .on_disabled_hover_text("Already at Wave 1")
                                            .clicked()
                                        {
                                            tpl.steps[idx].wave = (tpl.steps[idx].wave - 1).max(1);
                                            actions.dirty = true;
                                        }

                                        if ui
                                            .add_enabled(
                                                tpl.steps[idx].wave < 9,
                                                StyledButton::new(
                                                    tokens,
                                                    "Wave +",
                                                    ButtonTone::Secondary,
                                                )
                                                .font_size(10.5)
                                                .fill_override(tokens.bg_input)
                                                .corner_radius(6)
                                                .padding(egui::vec2(7.0, 4.0)),
                                            )
                                            .on_hover_text("Move agent to a later wave")
                                            .on_disabled_hover_text("Already at maximum wave (9)")
                                            .clicked()
                                        {
                                            tpl.steps[idx].wave = (tpl.steps[idx].wave + 1).min(9);
                                            actions.dirty = true;
                                        }

                                        let expand_txt = if is_expanded { "Done" } else { "Edit" };
                                        if ui
                                            .add(
                                                StyledButton::new(
                                                    tokens,
                                                    expand_txt,
                                                    ButtonTone::Secondary,
                                                )
                                                .id(agent_edit_btn_id(step_id))
                                                .font_size(11.0)
                                                .fill_override(tokens.bg_input)
                                                .corner_radius(6)
                                                .padding(egui::vec2(8.0, 4.0)),
                                            )
                                            .clicked()
                                        {
                                            row_clicked = true;
                                        }
                                    },
                                );
                            });

                            if row_clicked {
                                if is_expanded {
                                    state.expanded_step_id = None;
                                    restore_focus_id(ui.ctx(), agent_edit_btn_id(step_id));
                                } else {
                                    state.expanded_step_id = Some(step_id);
                                    state.advanced_step_open = false;
                                    request_focus_slot(ui.ctx(), FOCUS_SLOT_AGENT_NAME);
                                }
                            }

                            // Inline expanded editor
                            animated_disclosure(
                                ui,
                                ("tpl_step_disclosure", step_id),
                                is_expanded,
                                |ui| {
                                ui.add_space(10.0);
                                ui.separator();
                                ui.add_space(8.0);

                                let step = &mut tpl.steps[idx];
                                ui.columns(2, |cols| {
                                    let agent_name_lbl = cols[0].label(
                                        RichText::new("Agent Name")
                                            .size(11.5)
                                            .strong()
                                            .color(tokens.text_secondary),
                                    );
                                    let agent_name_resp = cols[0]
                                        .add(
                                            egui::TextEdit::singleline(&mut step.name)
                                                .desired_width(f32::INFINITY),
                                        )
                                        .labelled_by(agent_name_lbl.id);
                                    enhance_standard_focus(&cols[0], &agent_name_resp, 6, tokens);
                                    claim_focus_slot(
                                        &cols[0],
                                        &agent_name_resp,
                                        FOCUS_SLOT_AGENT_NAME,
                                    );
                                    if agent_name_resp.changed() {
                                        actions.dirty = true;
                                    }

                                    let role_lbl = cols[1].label(
                                        RichText::new("Role")
                                            .size(11.5)
                                            .strong()
                                            .color(tokens.text_secondary),
                                    );
                                    let role_resp = cols[1]
                                        .add(
                                            egui::TextEdit::singleline(&mut step.role)
                                                .desired_width(f32::INFINITY),
                                        )
                                        .labelled_by(role_lbl.id);
                                    enhance_standard_focus(&cols[1], &role_resp, 6, tokens);
                                    if role_resp.changed() {
                                        actions.dirty = true;
                                    }
                                });

                                ui.add_space(8.0);
                                ui.columns(2, |cols| {
                                    let model_lbl = cols[0].label(
                                        RichText::new("Model Name (Plain English)")
                                            .size(11.5)
                                            .strong()
                                            .color(tokens.text_secondary),
                                    );
                                    let model_resp = cols[0]
                                        .add(
                                            egui::TextEdit::singleline(&mut step.model_name)
                                                .hint_text(
                                                    "e.g. Claude Sonnet 4.6, GPT-5.4 (blank = default)",
                                                )
                                                .desired_width(f32::INFINITY),
                                        )
                                        .labelled_by(model_lbl.id);
                                    enhance_standard_focus(&cols[0], &model_resp, 6, tokens);
                                    if model_resp.changed() {
                                        actions.dirty = true;
                                    }

                                    let effort_lbl = cols[1].label(
                                        RichText::new("Effort (Plain English)")
                                            .size(11.5)
                                            .strong()
                                            .color(tokens.text_secondary),
                                    );
                                    let effort_resp = cols[1]
                                        .add(
                                            egui::TextEdit::singleline(&mut step.effort)
                                                .hint_text(
                                                    "e.g. high, medium, low (blank = default)",
                                                )
                                                .desired_width(f32::INFINITY),
                                        )
                                        .labelled_by(effort_lbl.id);
                                    enhance_standard_focus(&cols[1], &effort_resp, 6, tokens);
                                    if effort_resp.changed() {
                                        actions.dirty = true;
                                    }
                                });
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new(
                                        "Optional: falls back to the harness's default model if unavailable, and never exceeds the model selected in your chat.",
                                    )
                                    .size(10.5)
                                    .color(tokens.text_muted),
                                );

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
                                        StyledButton::new(
                                            tokens,
                                            format!("Advanced step settings {adv_arrow}"),
                                            ButtonTone::Ghost,
                                        )
                                        .font_size(11.5)
                                        .selected(state.advanced_step_open)
                                        .corner_radius(6)
                                        .padding(egui::vec2(8.0, 4.0)),
                                    )
                                    .clicked()
                                {
                                    state.advanced_step_open = !state.advanced_step_open;
                                }

                                animated_disclosure(
                                    ui,
                                    ("tpl_step_adv_disclosure", step_id),
                                    state.advanced_step_open,
                                    |ui| {
                                    ui.add_space(6.0);
                                    ui.horizontal_wrapped(|ui| {
                                        let stage_lbl = ui.label(
                                            RichText::new("Stage:")
                                                .size(11.5)
                                                .color(tokens.text_secondary),
                                        );
                                        let stage_resp = egui::ComboBox::from_id_salt((
                                            "tpl_step_stage",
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
                                                    actions.dirty = true;
                                                }
                                            }
                                        })
                                        .response
                                        .labelled_by(stage_lbl.id);
                                        enhance_standard_focus(ui, &stage_resp, 6, tokens);

                                        let model_lbl = ui.label(
                                            RichText::new("Model:")
                                                .size(11.5)
                                                .color(tokens.text_secondary),
                                        );
                                        let model_resp = egui::ComboBox::from_id_salt((
                                            "tpl_step_model",
                                            step.id,
                                        ))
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
                                        })
                                        .response
                                        .labelled_by(model_lbl.id);
                                        enhance_standard_focus(ui, &model_resp, 6, tokens);

                                        let edit_cb = ui
                                            .checkbox(&mut step.can_edit_files, "Can edit files");
                                        enhance_checkbox_focus(ui, &edit_cb, tokens);
                                        if edit_cb.changed() {
                                            actions.dirty = true;
                                        }
                                    });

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
                                            actions.dirty = true;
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
                                            let selected =
                                                step.accent_hex.eq_ignore_ascii_case(hex);
                                            let swatch_resp = color_swatch_button(
                                                ui, tokens, label, col, selected,
                                            );
                                            swatch_items
                                                .push((swatch_resp.id, swatch_resp.enabled()));
                                            if swatch_resp.clicked() {
                                                step.accent_hex = (*hex).to_string();
                                                actions.dirty = true;
                                            }
                                        }
                                        handle_horizontal_group_arrows(ui, &swatch_items);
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
                                                StyledButton::new(
                                                    tokens,
                                                    "Duplicate Agent",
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

                                        if ui
                                            .add(
                                                StyledButton::new(
                                                    tokens,
                                                    "Delete Agent",
                                                    ButtonTone::SoftAccent(tokens.accent_coral),
                                                )
                                                .font_size(11.5)
                                                .corner_radius(6),
                                            )
                                            .clicked()
                                        {
                                            delete_step_idx = Some(idx);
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
                    let mut dup = tpl.steps[d_idx].clone();
                    dup.id = Uuid::new_v4();
                    dup.name = format!("{} (Copy)", dup.name);
                    state.expanded_step_id = Some(dup.id);
                    request_focus_slot(ui.ctx(), FOCUS_SLOT_AGENT_NAME);
                    tpl.steps.push(dup);
                    actions.dirty = true;
                }
                if let Some(r_idx) = delete_step_idx {
                    let removed = tpl.steps.remove(r_idx);
                    if state.expanded_step_id == Some(removed.id) {
                        state.expanded_step_id = None;
                    }
                    removed_step_id = Some(removed.id);
                    actions.dirty = true;
                    actions.toast =
                        Some((format!("Removed {}", removed.name), tokens.accent_coral));
                }

                ui.add_space(8.0);

                // Clean Add Bar: + Add Preset Agent v + + Add Custom Agent
                let next_wave = tpl.steps.iter().map(|s| s.wave).max().unwrap_or(0) + 1;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);

                    let menu_resp = ui
                        .menu_button(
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
                                            model_name: String::new(),
                                            effort: String::new(),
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
                                        request_focus_slot(ui.ctx(), FOCUS_SLOT_AGENT_NAME);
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
                        )
                        .response;
                    enhance_standard_focus(ui, &menu_resp, 6, tokens);

                    if ui
                        .add(
                            StyledButton::new(tokens, "+ Add Custom Agent", ButtonTone::Secondary)
                                .font_size(12.0)
                                .corner_radius(7),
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
                            model_name: String::new(),
                            effort: String::new(),
                            objective: "Review the current changes in {{REPO_NAME}} for regressions."
                                .to_string(),
                            output_contract: "Concise checklist with file:line proof.".to_string(),
                            guardrails: "Verify directly in source.".to_string(),
                            can_edit_files: false,
                            max_iterations: 1,
                        };
                        state.expanded_step_id = Some(new_step.id);
                        state.advanced_step_open = false;
                        request_focus_slot(ui.ctx(), FOCUS_SLOT_AGENT_NAME);
                        tpl.steps.push(new_step);
                        actions.dirty = true;
                    }

                    // Guarded Delete Template button on the right
                    right_aligned_horizontal(ui, "templates_delete_actions", |ui| {
                        if state.confirm_delete_template {
                            let confirm_t = entrance_progress(
                                ui.ctx(),
                                egui::Id::unique((
                                    "templates_confirm_delete_enter",
                                    state.confirm_delete_gen,
                                )),
                                DURATION_FAST,
                            );
                            with_slide_fade(ui, confirm_t, egui::vec2(10.0, 0.0), |ui| {
                                ui.horizontal(|ui| {
                                    let cancel_resp = ui.add(
                                        StyledButton::new(tokens, "Cancel", ButtonTone::Secondary)
                                            .font_size(11.5)
                                            .corner_radius(7),
                                    );
                                    claim_focus_slot(
                                        ui,
                                        &cancel_resp,
                                        FOCUS_SLOT_DELETE_TPL_CANCEL,
                                    );
                                    if cancel_resp.clicked() {
                                        state.confirm_delete_template = false;
                                        request_focus_slot(ui.ctx(), FOCUS_SLOT_DELETE_TPL);
                                    }
                                    if ui
                                        .add(
                                            StyledButton::new(
                                                tokens,
                                                "Confirm Delete",
                                                ButtonTone::SolidAccent(tokens.accent_coral),
                                            )
                                            .font_size(11.5)
                                            .strong()
                                            .corner_radius(7),
                                        )
                                        .clicked()
                                    {
                                        delete_tpl_now = true;
                                    }
                                });
                            });
                        } else {
                            let del_resp = ui
                                .add_enabled(
                                    can_delete_tpl,
                                    StyledButton::new(
                                        tokens,
                                        "Delete Template",
                                        ButtonTone::SoftAccent(tokens.accent_coral),
                                    )
                                    .font_size(11.5)
                                    .corner_radius(7),
                                )
                                .on_disabled_hover_text("At least one template is required.");
                            claim_focus_slot(ui, &del_resp, FOCUS_SLOT_DELETE_TPL);
                            if del_resp.clicked() {
                                state.confirm_delete_template = true;
                                state.confirm_delete_gen =
                                    state.confirm_delete_gen.wrapping_add(1);
                                request_focus_slot(ui.ctx(), FOCUS_SLOT_DELETE_TPL_CANCEL);
                            }
                        }
                    });
                });
            });
            });
        });

    if let Some(step_id) = removed_step_id {
        for m in &mut data.missions {
            m.disabled_step_ids.retain(|id| *id != step_id);
            m.clear_step_customization(sel_id, step_id);
        }
    }

    if delete_tpl_now && data.templates.len() > 1 {
        let deleted_step_ids: Vec<Uuid> = data
            .templates
            .iter()
            .find(|t| t.id == sel_id)
            .map(|t| t.steps.iter().map(|s| s.id).collect())
            .unwrap_or_default();
        data.templates.retain(|t| t.id != sel_id);
        for m in &mut data.missions {
            m.template_customizations.remove(&sel_id);
            m.disabled_step_ids
                .retain(|id| !deleted_step_ids.contains(id));
            if m.template_id == Some(sel_id) {
                m.template_id = data.templates.first().map(|t| t.id);
            }
        }
        state.selected_template_id = data.templates.first().map(|t| t.id);
        state.expanded_step_id = None;
        state.confirm_delete_template = false;
        request_form_entry_focus(ui.ctx());
        actions.dirty = true;
        actions.toast = Some(("Deleted template".to_string(), tokens.accent_coral));
    }

    actions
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
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, selected, &acc_label));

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
        let stroke_w = 1.0 + 1.0 * sel_pop.clamp(0.0, 1.0) + 0.5 * hover_t * (1.0 - sel_pop.clamp(0.0, 1.0));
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
