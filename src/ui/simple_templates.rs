use egui::{Color32, Margin, RichText, ScrollArea, Ui};
use uuid::Uuid;

use crate::model::{OrchestrationTemplate, SubagentBlueprint};
use crate::storage::AppData;

use super::motion::{DURATION_FAST, entrance_progress, transition_progress, with_slide_fade};
use super::squad_editor::{
    StepListConfig, StepListState, render_add_agent_buttons, render_squad_steps_list,
    step_edit_btn_id,
};
use super::theme::ThemeTokens;
use super::widgets::{
    ButtonTone, StyledButton, claim_focus_slot, claim_form_entry_focus,
    consume_escape_in_workspace, enhance_standard_focus, request_focus_slot,
    request_form_entry_focus, restore_focus_id, right_aligned_horizontal, section_card,
};

const TPL_STEP_ID_PREFIX: &str = "tpl_step";
const FOCUS_SLOT_AGENT_NAME: &str = "templates_agent_name_input";
const FOCUS_SLOT_DELETE_TPL: &str = "templates_delete_btn";
const FOCUS_SLOT_DELETE_TPL_CANCEL: &str = "templates_delete_cancel_btn";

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
        restore_focus_id(ui.ctx(), step_edit_btn_id(TPL_STEP_ID_PREFIX, exp_id));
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
                        RichText::new(
                            "Click any agent to edit what it checks, or adjust its wave.",
                        )
                        .size(11.5)
                        .color(tokens.text_muted),
                    );
                    ui.add_space(10.0);

                    let step_outcome = render_squad_steps_list(
                        ui,
                        tokens,
                        &mut tpl.steps,
                        None,
                        StepListState {
                            expanded_step_id: &mut state.expanded_step_id,
                            advanced_step_open: &mut state.advanced_step_open,
                        },
                        &StepListConfig {
                            id_prefix: TPL_STEP_ID_PREFIX,
                            focus_slot_agent_name: FOCUS_SLOT_AGENT_NAME,
                            empty_message: "No agents in this template yet.",
                        },
                    );
                    if step_outcome.dirty {
                        actions.dirty = true;
                    }
                    if let Some(removed) = step_outcome.removed_step_id {
                        removed_step_id = Some(removed);
                    }
                    if let Some(toast) = step_outcome.toast {
                        actions.toast = Some(toast);
                    }

                    ui.add_space(8.0);

                    // Clean Add Bar: + Add Preset Agent v + + Add Custom Agent
                    let next_wave = tpl.steps.iter().map(|s| s.wave).max().unwrap_or(0) + 1;
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);

                        if let Some((new_step, toast_msg)) =
                            render_add_agent_buttons(ui, tokens, &blueprints_snapshot, next_wave)
                        {
                            state.expanded_step_id = Some(new_step.id);
                            state.advanced_step_open = false;
                            request_focus_slot(ui.ctx(), FOCUS_SLOT_AGENT_NAME);
                            tpl.steps.push(new_step);
                            actions.dirty = true;
                            if let Some(msg) = toast_msg {
                                actions.toast = Some((msg, tokens.accent_sky));
                            }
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
                                            StyledButton::new(
                                                tokens,
                                                "Cancel",
                                                ButtonTone::Secondary,
                                            )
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
