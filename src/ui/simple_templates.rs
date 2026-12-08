use egui::{Color32, Margin, RichText, ScrollArea, Ui};
use uuid::Uuid;

use crate::compiler::{render_claude_skill, render_claude_subagents};
use crate::model::{OrchestrationTemplate, SubagentBlueprint};
use crate::presets::starter_templates_catalog;
use crate::storage::AppData;

use super::confirm_modal::{DeleteRequest, DeleteTarget};
use super::icon::UiIcon;
use super::motion::{DURATION_FAST, animated_disclosure, transition_progress, with_slide_fade};
use super::rich_editor::{RichEditorConfig, rich_text_editor};
use super::squad_editor::{
    StepListConfig, StepListState, render_add_agent_buttons, render_squad_steps_list,
    step_edit_btn_id,
};
use super::theme::ThemeTokens;
use super::widgets::{
    ButtonTone, StyledButton, claim_focus_slot, claim_form_entry_focus,
    consume_escape_in_workspace, enhance_standard_focus, optional_field_label, request_focus_slot,
    restore_focus_id, right_aligned_horizontal, section_card,
};

const TPL_STEP_ID_PREFIX: &str = "tpl_step";
const FOCUS_SLOT_AGENT_NAME: &str = "templates_agent_name_input";
pub const FOCUS_SLOT_TPL_NAME: &str = "templates_name_input";
const FOCUS_SLOT_DELETE_TPL: &str = "templates_delete_btn";

/// Builds a blank starter `OrchestrationTemplate` with zero sample boilerplate.
pub fn make_blank_template() -> OrchestrationTemplate {
    let id = Uuid::new_v4();
    OrchestrationTemplate {
        id,
        name: String::new(),
        slug: format!("custom-tpl-{}", &id.to_string()[..5]),
        description: String::new(),
        category: "Custom".to_string(),
        orchestrator_system_directive: String::new(),
        steps: Vec::new(),
        final_output_contract: String::new(),
        is_sample: false,
    }
}

#[derive(Default)]
pub struct SimpleTemplatesState {
    pub selected_template_id: Option<Uuid>,
    pub expanded_step_id: Option<Uuid>,
    pub advanced_step_open: bool,
    pub directive_open: bool,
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
    pub copy_text: Option<String>,
    pub back_to_pr: bool,
    pub request_delete: Option<DeleteRequest>,
}

impl SimpleTemplatesActions {
    fn empty() -> Self {
        Self {
            dirty: false,
            toast: None,
            copy_text: None,
            back_to_pr: false,
            request_delete: None,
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
    }

    if let Some(exp_id) = state.expanded_step_id
        && consume_escape_in_workspace(ui)
    {
        state.expanded_step_id = None;
        restore_focus_id(ui.ctx(), step_edit_btn_id(TPL_STEP_ID_PREFIX, exp_id));
    }

    // Header: Templates + (+ New Template + Duplicate when non-empty) + <- Back
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Templates")
                .size(20.0)
                .family(super::theme::semibold_family())
                .color(tokens.text_primary),
        );
        right_aligned_horizontal(ui, "templates_header_actions", |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;

            if !data.templates.is_empty()
                && ui
                    .add(
                        StyledButton::new(tokens, "+ New Template", ButtonTone::Primary)
                            .font_size(12.0)
                            .strong()
                            .corner_radius(8)
                            .min_size(egui::vec2(118.0, 32.0)),
                    )
                    .clicked()
            {
                let tpl = make_blank_template();
                let id = tpl.id;
                data.templates.push(tpl);
                state.selected_template_id = Some(id);
                state.expanded_step_id = None;
                state.directive_open = false;
                request_focus_slot(ui.ctx(), FOCUS_SLOT_TPL_NAME);
                actions.dirty = true;
                actions.toast = Some(("Template created".to_string(), tokens.accent_mint));
            }

            if !data.templates.is_empty()
                && let Some(starter) =
                    render_starter_squad_menu(ui, tokens, "templates_header_starter_menu")
            {
                let id = starter.id;
                let name = starter.name.clone();
                data.templates.push(starter);
                state.selected_template_id = Some(id);
                state.expanded_step_id = None;
                state.directive_open = false;
                actions.dirty = true;
                actions.toast = Some((format!("Imported '{name}'"), tokens.accent_mint));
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
                let base_name = if dup.name.trim().is_empty() {
                    "Untitled Template"
                } else {
                    dup.name.trim()
                };
                dup.name = format!("{base_name} (Copy)");
                dup.slug = format!("{}-copy-{}", dup.slug, &new_id.to_string()[..4]);
                dup.is_sample = false;
                for s in &mut dup.steps {
                    s.id = Uuid::new_v4();
                }
                data.templates.push(dup);
                state.selected_template_id = Some(new_id);
                state.expanded_step_id = None;
                state.directive_open = false;
                request_focus_slot(ui.ctx(), FOCUS_SLOT_TPL_NAME);
                actions.dirty = true;
                actions.toast = Some(("Template duplicated".to_string(), tokens.accent_sky));
            }

            if ui
                .add(
                    StyledButton::new(tokens, "Back", ButtonTone::Secondary)
                        .leading_icon(UiIcon::arrow_left())
                        .font_size(12.0)
                        .corner_radius(8)
                        .min_size(egui::vec2(84.0, 32.0)),
                )
                .clicked()
            {
                actions.back_to_pr = true;
            }
        });
    });

    ui.add_space(10.0);

    if data.templates.is_empty() {
        section_card(ui, tokens, |ui| {
            ui.add_space(18.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new("No reusable templates yet")
                        .size(16.0)
                        .strong()
                        .color(tokens.text_primary),
                );
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "Templates are reusable agent squads you can pick across repos and missions.\nYou can also build a one-off custom squad directly inside any mission.",
                    )
                    .size(12.5)
                    .color(tokens.text_secondary),
                );
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let new_resp = ui.add(
                        StyledButton::new(tokens, "+ New Template", ButtonTone::Primary)
                            .font_size(13.0)
                            .strong()
                            .corner_radius(9)
                            .min_size(egui::vec2(148.0, 36.0)),
                    );
                    claim_form_entry_focus(ui, &new_resp);
                    if new_resp.clicked() {
                        let tpl = make_blank_template();
                        let id = tpl.id;
                        data.templates.push(tpl);
                        state.selected_template_id = Some(id);
                        state.expanded_step_id = None;
                        state.directive_open = false;
                        request_focus_slot(ui.ctx(), FOCUS_SLOT_TPL_NAME);
                        actions.dirty = true;
                        actions.toast = Some(("Template created".to_string(), tokens.accent_mint));
                    }

                    if let Some(starter) =
                        render_starter_squad_menu(ui, tokens, "templates_empty_starter_menu")
                    {
                        let id = starter.id;
                        let name = starter.name.clone();
                        data.templates.push(starter);
                        state.selected_template_id = Some(id);
                        state.expanded_step_id = None;
                        state.directive_open = false;
                        actions.dirty = true;
                        actions.toast = Some((format!("Imported '{name}'"), tokens.accent_mint));
                    }
                });
            });
            ui.add_space(18.0);
        });
        return actions;
    }

    // Clean pill strip of your templates
    section_card(ui, tokens, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(7.0, 7.0);
            for tpl in &data.templates {
                let active = state.selected_template_id == Some(tpl.id);
                let pill_name = if tpl.name.trim().is_empty() {
                    "Untitled Template"
                } else {
                    tpl.name.trim()
                };
                if ui
                    .add(
                        StyledButton::new(
                            tokens,
                            format!("{pill_name} ({})", tpl.steps.len()),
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
                    state.directive_open = false;
                }
            }
        });
    });

    ui.add_space(10.0);

    let Some(sel_id) = state.selected_template_id else {
        return actions;
    };
    let blueprints_snapshot: Vec<SubagentBlueprint> = data.blueprints.clone();
    let Some(tpl_idx) = data.templates.iter().position(|t| t.id == sel_id) else {
        return actions;
    };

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

                // Template Name & Description
                section_card(ui, tokens, |ui| {
                    ui.columns(2, |cols| {
                        let name_lbl = cols[0].label(
                            RichText::new("Name")
                                .size(12.0)
                                .strong()
                                .color(tokens.text_secondary),
                        );
                        cols[0].add_space(3.0);
                        let name_resp = cols[0]
                            .add(
                                egui::TextEdit::singleline(&mut tpl.name)
                                    .hint_text("e.g. Feature Build Squad")
                                    .desired_width(f32::INFINITY)
                                    .margin(Margin::symmetric(10, 7)),
                            )
                            .labelled_by(name_lbl.id);
                        enhance_standard_focus(&cols[0], &name_resp, 6, tokens);
                        claim_focus_slot(&cols[0], &name_resp, FOCUS_SLOT_TPL_NAME);
                        claim_form_entry_focus(&cols[0], &name_resp);
                        if name_resp.changed() {
                            actions.dirty = true;
                        }

                        let desc_lbl =
                            optional_field_label(&mut cols[1], tokens, "Description", 12.0, true);
                        cols[1].add_space(3.0);
                        let desc_resp = cols[1]
                            .add(
                                egui::TextEdit::singleline(&mut tpl.description)
                                    .hint_text("When to use this template")
                                    .desired_width(f32::INFINITY)
                                    .margin(Margin::symmetric(10, 7)),
                            )
                            .labelled_by(desc_lbl.id);
                        enhance_standard_focus(&cols[1], &desc_resp, 6, tokens);
                        if desc_resp.changed() {
                            actions.dirty = true;
                        }
                    });

                    ui.add_space(8.0);
                    if ui
                        .add(
                            StyledButton::new(tokens, "Directive & Output", ButtonTone::Ghost)
                                .disclosure_chevron(state.directive_open)
                                .font_size(11.0)
                            .selected(state.directive_open)
                            .corner_radius(6)
                            .padding(egui::vec2(7.0, 3.0)),
                        )
                        .clicked()
                    {
                        state.directive_open = !state.directive_open;
                    }

                    animated_disclosure(
                        ui,
                        ("tpl_directive_disclosure", sel_id),
                        state.directive_open,
                        |ui| {
                            ui.add_space(6.0);
                            optional_field_label(ui, tokens, "Directive", 11.5, true);
                            ui.add_space(3.0);
                            if rich_text_editor(
                                ui,
                                tokens,
                                ("tpl_directive", sel_id),
                                &mut tpl.orchestrator_system_directive,
                                RichEditorConfig::new(
                                    "High-level guidance for the orchestrator...",
                                    2,
                                )
                                .with_accessible_label("Template Orchestrator Directive"),
                            )
                            .changed
                            {
                                actions.dirty = true;
                            }

                            ui.add_space(6.0);
                            optional_field_label(ui, tokens, "Output", 11.5, true);
                            ui.add_space(3.0);
                            if rich_text_editor(
                                ui,
                                tokens,
                                ("tpl_final_contract", sel_id),
                                &mut tpl.final_output_contract,
                                RichEditorConfig::new(
                                    "Expected final summary or deliverables...",
                                    2,
                                )
                                .with_accessible_label("Template Final Output Contract"),
                            )
                            .changed
                            {
                                actions.dirty = true;
                            }
                        },
                    );

                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Agents")
                                .size(13.5)
                                .strong()
                                .color(tokens.text_primary),
                        );
                        ui.label(
                            RichText::new("(Reusable across missions)")
                                .size(11.5)
                                .color(tokens.text_muted),
                        );
                    });
                    ui.add_space(8.0);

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
                            empty_message:
                                "No agents yet. Click + Add Agent below to define what each agent does.",
                        },
                    );
                    if step_outcome.dirty {
                        actions.dirty = true;
                    }
                    if let Some(del) = step_outcome.request_delete_step {
                        actions.request_delete = Some(
                            DeleteRequest::new(
                                DeleteTarget::TemplateStep {
                                    template_id: sel_id,
                                    step_id: del.step_id,
                                },
                                "Delete agent?",
                                del.step_name,
                                "Removes this agent from the template.",
                            )
                            .with_restore_focus(del.trigger_id),
                        );
                    }
                    if let Some(toast) = step_outcome.toast {
                        actions.toast = Some(toast);
                    }

                    ui.add_space(8.0);

                    // Clean Add Bar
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

                        // Harness export menu (Claude Skill / Claude Subagents)
                        let export_btn_id = ui.make_persistent_id(("tpl_harness_export", sel_id));
                        let export_popup_id = export_btn_id.with("popup");
                        let export_open = egui::Popup::is_id_open(ui.ctx(), export_popup_id);
                        let export_resp = ui.add(
                            StyledButton::new(tokens, "Export Harness", ButtonTone::Secondary)
                                .id(export_btn_id)
                                .font_size(11.5)
                                .selected(export_open)
                                .disclosure_chevron(export_open)
                                .corner_radius(7),
                        );
                        egui::Popup::menu(&export_resp)
                            .id(export_popup_id)
                            .show(|ui| {
                                if ui.button("Copy Claude Skill (SKILL.md)").clicked() {
                                    let (rel, content) = render_claude_skill(tpl, None);
                                    actions.copy_text = Some(content);
                                    actions.toast = Some((
                                        format!("Copied {rel}"),
                                        tokens.accent_mint,
                                    ));
                                    ui.close();
                                }
                                if ui.button("Save Claude Skill to Folder...").clicked()
                                    && let Some(dir) = rfd::FileDialog::new().pick_folder()
                                {
                                    let (rel, content) = render_claude_skill(tpl, None);
                                    let full = dir.join(&rel);
                                    let res = full
                                        .parent()
                                        .map(std::fs::create_dir_all)
                                        .transpose()
                                        .and_then(|_| std::fs::write(&full, content.as_bytes()));
                                    match res {
                                        Ok(()) => {
                                            actions.toast = Some((
                                                format!("Saved {}", full.display()),
                                                tokens.accent_mint,
                                            ));
                                        }
                                        Err(err) => {
                                            actions.toast = Some((
                                                format!("Export failed: {err}"),
                                                tokens.accent_coral,
                                            ));
                                        }
                                    }
                                    ui.close();
                                }
                                if !tpl.steps.is_empty()
                                    && ui
                                        .button("Save Claude Subagents (.claude/agents/)...")
                                        .clicked()
                                    && let Some(dir) = rfd::FileDialog::new().pick_folder()
                                {
                                    let files = render_claude_subagents(tpl, None);
                                    let mut err_msg = None;
                                    for (rel, content) in &files {
                                        let full = dir.join(rel);
                                        if let Some(parent) = full.parent()
                                            && let Err(e) = std::fs::create_dir_all(parent)
                                        {
                                            err_msg = Some(e.to_string());
                                            break;
                                        }
                                        if let Err(e) = std::fs::write(&full, content.as_bytes()) {
                                            err_msg = Some(e.to_string());
                                            break;
                                        }
                                    }
                                    match err_msg {
                                        None => {
                                            actions.toast = Some((
                                                format!(
                                                    "Saved {} subagent file(s) under .claude/agents/",
                                                    files.len()
                                                ),
                                                tokens.accent_mint,
                                            ));
                                        }
                                        Some(err) => {
                                            actions.toast = Some((
                                                format!("Export failed: {err}"),
                                                tokens.accent_coral,
                                            ));
                                        }
                                    }
                                    ui.close();
                                }
                            });

                        // Delete Template button on the right (allowed down to 0)
                        right_aligned_horizontal(ui, "templates_delete_actions", |ui| {
                            let del_resp = ui.add(
                                StyledButton::new(
                                    tokens,
                                    "Delete Template",
                                    ButtonTone::SoftAccent(tokens.accent_coral),
                                )
                                .font_size(11.5)
                                .corner_radius(7),
                            );
                            claim_focus_slot(ui, &del_resp, FOCUS_SLOT_DELETE_TPL);
                            if del_resp.clicked() {
                                let target_label = if tpl.name.trim().is_empty() {
                                    "Untitled Template"
                                } else {
                                    tpl.name.trim()
                                };
                                actions.request_delete = Some(
                                    DeleteRequest::new(
                                        DeleteTarget::Template {
                                            template_id: sel_id,
                                        },
                                        "Delete template?",
                                        target_label,
                                        "Removes this reusable template (missions keep any custom squads they forked).",
                                    )
                                    .with_restore_focus(del_resp.id)
                                    .with_restore_focus_slot(FOCUS_SLOT_DELETE_TPL),
                                );
                            }
                        });
                    });
                });
            });
        });

    actions
}

fn render_starter_squad_menu(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    id_salt: &str,
) -> Option<OrchestrationTemplate> {
    let mut chosen = None;
    let btn_id = ui.make_persistent_id(id_salt);
    let popup_id = btn_id.with("popup");
    let is_open = egui::Popup::is_id_open(ui.ctx(), popup_id);
    let resp = ui.add(
        StyledButton::new(
            tokens,
            "+ Starter Squad",
            ButtonTone::SoftAccent(tokens.accent_sky),
        )
        .id(btn_id)
        .font_size(12.0)
        .strong()
        .selected(is_open)
        .disclosure_chevron(is_open)
        .corner_radius(8)
        .min_size(egui::vec2(128.0, 32.0)),
    );
    egui::Popup::menu(&resp).id(popup_id).show(|ui| {
        for starter in starter_templates_catalog() {
            let label = format!("{} ({} agents)", starter.name, starter.steps.len());
            if ui
                .button(label)
                .on_hover_text(&starter.description)
                .clicked()
            {
                chosen = Some(starter);
                ui.close();
            }
        }
    });
    chosen
}
