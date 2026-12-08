use std::path::{Path, PathBuf};

use egui::{
    Color32, CornerRadius, Frame, Margin, Pos2, RichText, ScrollArea, Sense, Shape, Stroke,
    StrokeKind, Ui,
};
use uuid::Uuid;

use crate::compiler::CompiledMission;
use crate::model::{
    AgentReport, AutonomyLevel, CarriedDisposition, DispatchStyle, FindingSeverity, FocusChip,
    Mission, MissionStatus, OrchestrationTemplate, OutputTab, RepoProfile, ReportVerdict,
    SubagentStep, format_model_effort_summary,
};
use crate::repo_inspect::{GitWorkspaceInfo, inspect_git_workspace, paths_match};
use crate::report_cli::parse_finding_spec;
use crate::storage::AppData;

use super::confirm_modal::{DeleteRequest, DeleteTarget};
use super::icon::UiIcon;
use super::motion::{
    DURATION_FAST, DURATION_MEDIUM, anim_bool, anim_color, anim_rect, animated_disclosure,
    entrance_progress, paint_pulsing_status_dot, transition_progress, with_slide_fade,
};
use super::rich_editor::{
    RichEditorConfig, is_multiline_or_block_markdown, render_rich_markdown, rich_text_editor,
    starts_with_structured_block,
};
use super::squad_editor::{
    StepListConfig, StepListState, make_fast_step, render_add_agent_buttons,
    render_squad_steps_list, step_edit_btn_id,
};
use super::theme::{ThemeTokens, blend_color, color_with_alpha, parse_hex_color};
use super::widgets::{
    ButtonTone, InteractiveCardStyle, StyledButton, badge_pill, claim_focus_slot,
    claim_form_entry_focus, consume_escape_in_workspace, enhance_checkbox_focus,
    enhance_standard_focus, handle_horizontal_group_arrows, interactive_card,
    interactive_card_labelled_by, optional_field_label, optional_tag, pill_chip,
    request_focus_slot, restore_focus_id, right_aligned_horizontal, section_card, shortcut_label,
    stage_color,
};

const FOCUS_SLOT_ADD_REPO_TOGGLE: &str = "wizard_add_repo_toggle";
const FOCUS_SLOT_ADD_REPO_NAME: &str = "wizard_add_repo_name";
const FOCUS_SLOT_SUBAGENTS_TOGGLE: &str = "wizard_subagents_toggle";
const FOCUS_SLOT_SUBAGENTS_FIRST: &str = "wizard_subagents_first";
const PR_SQUAD_STEP_ID_PREFIX: &str = "wizard_pr_squad_step";
const FOCUS_SLOT_PR_SQUAD_TOGGLE: &str = "wizard_pr_squad_toggle";
const FOCUS_SLOT_PR_SQUAD_NAME: &str = "wizard_pr_squad_name";
const FOCUS_SLOT_PR_SQUAD_AGENT_NAME: &str = "wizard_pr_squad_agent_name";
const FOCUS_SLOT_PR_SQUAD_DELETE: &str = "wizard_pr_squad_delete";

fn step_note_btn_id(step_id: Uuid) -> egui::Id {
    egui::Id::unique(("wizard_step_note_btn", step_id))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum WizardStep {
    #[default]
    Step1Repo,
    Step2Checks,
    Step3Copy,
}

impl WizardStep {
    pub fn all() -> &'static [Self] {
        &[Self::Step1Repo, Self::Step2Checks, Self::Step3Copy]
    }

    pub fn number(self) -> usize {
        match self {
            Self::Step1Repo => 1,
            Self::Step2Checks => 2,
            Self::Step3Copy => 3,
        }
    }

    pub fn short_title(self) -> &'static str {
        match self {
            Self::Step1Repo => "1. Repo",
            Self::Step2Checks => "2. Plan",
            Self::Step3Copy => "3. Prompt",
        }
    }
}

/// Returns `true` when `mission` defines at least one thing to execute/verify on Step 2
/// (requirement/check, focus chip, or non-empty unmuted squad agent/directive).
pub fn mission_has_step2_plan(
    mission: &Mission,
    shared_templates: &[OrchestrationTemplate],
) -> bool {
    if mission.extra_checks.iter().any(|c| !c.trim().is_empty())
        || mission.has_active_carried_checks()
    {
        return true;
    }
    if !mission.is_fast_mode() && !mission.active_chip_ids.is_empty() {
        return true;
    }
    if let Some(tpl) = mission.resolve_template(shared_templates) {
        let has_active_step = tpl.steps.iter().any(|s| {
            !mission.disabled_step_ids.contains(&s.id)
                && step_has_plan_content(mission, tpl.id, s)
        });
        if has_active_step {
            return true;
        }
        let all_steps_muted = !tpl.steps.is_empty()
            && tpl
                .steps
                .iter()
                .all(|s| mission.disabled_step_ids.contains(&s.id));
        if !all_steps_muted
            && (!tpl.orchestrator_system_directive.trim().is_empty()
                || !tpl.final_output_contract.trim().is_empty())
        {
            return true;
        }
    }
    false
}

fn step_has_plan_content(mission: &Mission, template_id: Uuid, step: &SubagentStep) -> bool {
    !step.name.trim().is_empty()
        || !step.role.trim().is_empty()
        || !step.objective.trim().is_empty()
        || !step.output_contract.trim().is_empty()
        || !step.guardrails.trim().is_empty()
        || mission.step_custom_instructions(template_id, step.id).is_some()
}

/// Returns a short user-facing reason when Step 2 (`2. Plan`) does not yet have anything to verify,
/// locking `Next: Prompt ->`, the `3. Prompt` stepper pill, and `Cmd/Ctrl+3`.
pub fn step2_lock_reason(
    mission: &Mission,
    shared_templates: &[OrchestrationTemplate],
    draft_extra_check: &str,
) -> Option<&'static str> {
    if mission_has_step2_plan(mission, shared_templates) {
        return None;
    }
    if !draft_extra_check.trim().is_empty() {
        return Some("Click Add to save your requirement to continue");
    }
    if mission.is_fast_mode() {
        Some("Add at least one requirement or agent to continue")
    } else if mission.resolve_template(shared_templates).is_some() {
        Some("Add an active agent, focus, or requirement to continue")
    } else {
        Some("Pick a squad, focus, or add a requirement to continue")
    }
}

#[derive(Default)]
pub struct WizardState {
    pub add_repo_open: bool,
    pub new_repo_name: String,
    pub new_repo_guidance: String,
    pub new_extra_check: String,
    pub editing_extra_check_idx: Option<usize>,
    pub editing_extra_check_buf: String,
    pub editing_carried_check_idx: Option<usize>,
    pub editing_carried_check_buf: String,
    pub customize_subagents_open: bool,
    pub expanded_step_note: Option<(Uuid, Uuid)>,
    pub pr_squad_editor_open: bool,
    pub expanded_local_step_id: Option<Uuid>,
    pub local_step_advanced_open: bool,
    pub local_squad_directive_open: bool,
    pub scope_guardrails_open: bool,
    pub new_non_goal: String,
    pub new_reference_file: String,
    pub add_report_open: bool,
    pub draft_report_agent: String,
    pub draft_report_verdict: ReportVerdict,
    pub draft_report_summary: String,
    pub draft_report_finding: String,
    pub save_lesson_open: bool,
    pub lesson_draft: String,
    pub attached_repo_path_buf: String,
    attached_repo_buf_mission: Option<Uuid>,
    attached_git_cache_key: Option<(Uuid, PathBuf)>,
    attached_git_cache: Option<Result<GitWorkspaceInfo, String>>,
    last_rendered_step: Option<WizardStep>,
    last_rendered_mission: Option<Uuid>,
    step_slide_dir: f32,
    extra_check_add_gen: u64,
    last_added_check_idx: Option<usize>,
}

impl WizardState {
    pub fn reset_step2_editors(&mut self) {
        self.expanded_step_note = None;
        self.expanded_local_step_id = None;
        self.local_step_advanced_open = false;
        self.local_squad_directive_open = false;
        self.editing_extra_check_idx = None;
        self.editing_extra_check_buf.clear();
        self.editing_carried_check_idx = None;
        self.editing_carried_check_buf.clear();
    }

    pub fn on_extra_check_removed(&mut self, removed_idx: usize) {
        self.last_added_check_idx = None;
        if let Some(edit_idx) = self.editing_extra_check_idx {
            if edit_idx == removed_idx {
                self.editing_extra_check_idx = None;
                self.editing_extra_check_buf.clear();
            } else if edit_idx > removed_idx {
                self.editing_extra_check_idx = Some(edit_idx - 1);
            }
        }
    }

    pub fn on_carried_check_removed(&mut self, removed_idx: usize) {
        if let Some(edit_idx) = self.editing_carried_check_idx {
            if edit_idx == removed_idx {
                self.editing_carried_check_idx = None;
                self.editing_carried_check_buf.clear();
            } else if edit_idx > removed_idx {
                self.editing_carried_check_idx = Some(edit_idx - 1);
            }
        }
    }
}

pub struct WizardActions {
    pub dirty: bool,
    pub toast: Option<(String, Color32)>,
    pub next_step: Option<WizardStep>,
    pub copy_prompt_and_write: Option<Pos2>,
    pub copy_full_prompt: Option<Pos2>,
    pub copy_file_path: bool,
    pub toggle_done: Option<Pos2>,
    pub start_next_pass: Option<Uuid>,
    pub start_next_pr: bool,
    pub open_repos: bool,
    pub open_templates: bool,
    pub create_new_template: bool,
    pub edit_template: Option<Uuid>,
    pub save_local_as_template: Option<Uuid>,
    pub create_fix_mission_from_report: Option<(Uuid, Uuid)>,
    pub save_repo_lesson: Option<(Uuid, String)>,
    pub request_delete: Option<DeleteRequest>,
}

impl WizardActions {
    fn empty() -> Self {
        Self {
            dirty: false,
            toast: None,
            next_step: None,
            copy_prompt_and_write: None,
            copy_full_prompt: None,
            copy_file_path: false,
            toggle_done: None,
            start_next_pass: None,
            start_next_pr: false,
            open_repos: false,
            open_templates: false,
            create_new_template: false,
            edit_template: None,
            save_local_as_template: None,
            create_fix_mission_from_report: None,
            save_repo_lesson: None,
            request_delete: None,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_wizard(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    step: WizardStep,
    data: &mut AppData,
    selected_mission_id: Option<Uuid>,
    chips_catalog: &[FocusChip],
    output_tab: &mut OutputTab,
    compiled: Option<&CompiledMission>,
    state: &mut WizardState,
) -> WizardActions {
    let mut actions = WizardActions::empty();

    let Some(mission_id) = selected_mission_id else {
        let has_active_prs = data
            .missions
            .iter()
            .any(|m| m.status != MissionStatus::Done);
        let (heading, message) = if has_active_prs {
            (
                "No mission selected",
                "Select a mission from the sidebar or start a new one.",
            )
        } else if data.missions.is_empty() {
            (
                "No active missions",
                "Start a new mission directly in Fast Mode, or set up saved Repos and reusable Templates first.",
            )
        } else {
            (
                "No active missions",
                "All missions are done. Start a new one or view Done in the sidebar.",
            )
        };
        ui.add_space(48.0);
        section_card(ui, tokens, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(12.0);
                ui.label(
                    RichText::new(heading)
                        .size(17.0)
                        .family(super::theme::semibold_family())
                        .color(tokens.text_primary),
                );
                ui.add_space(6.0);
                ui.label(RichText::new(message).size(12.5).color(tokens.text_muted));
                ui.add_space(14.0);
                let start_resp = ui.add(
                    StyledButton::new(tokens, "Start a Mission", ButtonTone::Primary)
                        .font_size(13.5)
                        .strong()
                        .corner_radius(9)
                        .min_size(egui::vec2(150.0, 36.0)),
                );
                claim_form_entry_focus(ui, &start_resp);
                if start_resp.clicked() {
                    actions.start_next_pr = true;
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let avail = ui.available_width();
                    let est_w = 240.0;
                    if avail > est_w {
                        ui.add_space((avail - est_w) * 0.5);
                    }
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if ui
                        .add(
                            StyledButton::new(tokens, "Manage Repos", ButtonTone::Ghost)
                                .font_size(11.5)
                                .corner_radius(7),
                        )
                        .clicked()
                    {
                        actions.open_repos = true;
                    }
                    if ui
                        .add(
                            StyledButton::new(tokens, "Manage Templates", ButtonTone::Ghost)
                                .font_size(11.5)
                                .corner_radius(7),
                        )
                        .clicked()
                    {
                        actions.open_templates = true;
                    }
                });
                ui.add_space(12.0);
            });
        });
        return actions;
    };

    let Some(m_idx) = data.missions.iter().position(|m| m.id == mission_id) else {
        return actions;
    };

    let active_pr_title = data.missions[m_idx].display_label(&data.templates, "New Mission");
    let active_pr_is_fast = data.missions[m_idx].is_fast_mode();
    let active_pr_repo = data.missions[m_idx]
        .resolve_repo(&data.repos)
        .map(|r| r.name.trim())
        .filter(|s| !s.is_empty())
        .or_else(|| data.missions[m_idx].attached_repo_display_name())
        .map(str::to_string);
    let active_pr_attached_target = data.missions[m_idx]
        .attached_target_badge_and_label()
        .map(|(badge, label)| format!("{badge}: {label}"));
    let active_pr_status = data.missions[m_idx].status;
    let active_pr_pass = data.missions[m_idx].effective_pass_number();
    let step3_lock_reason = step2_lock_reason(
        &data.missions[m_idx],
        &data.templates,
        &state.new_extra_check,
    );

    // 3-step clickable stepper bar + active PR indicator on the right
    render_stepper_bar(
        ui,
        tokens,
        step,
        &active_pr_title,
        active_pr_repo.as_deref(),
        active_pr_attached_target.as_deref(),
        active_pr_is_fast,
        active_pr_status,
        active_pr_pass,
        step3_lock_reason,
        &mut actions,
    );
    ui.add_space(14.0);

    let prev_step = state.last_rendered_step;
    let prev_mission = state.last_rendered_mission;
    let step_changed = prev_step != Some(step);
    let mission_changed = prev_mission.is_some() && prev_mission != Some(mission_id);
    if mission_changed {
        state.step_slide_dir = 0.0;
        state.reset_step2_editors();
        state.pr_squad_editor_open = false;
    } else if let Some(prev) = prev_step
        && prev != step
    {
        state.step_slide_dir = if step.number() >= prev.number() {
            1.0
        } else {
            -1.0
        };
    }
    state.last_rendered_step = Some(step);
    state.last_rendered_mission = Some(mission_id);

    let step_key = (mission_id.as_u128() as u64)
        .rotate_left(7)
        ^ (step.number() as u64);
    let step_t = transition_progress(
        ui.ctx(),
        egui::Id::unique("wizard_step_content_transition"),
        step_key,
        DURATION_MEDIUM,
    );
    let slide_offset = if state.step_slide_dir.abs() < 0.01 {
        egui::vec2(0.0, 10.0)
    } else {
        egui::vec2(26.0 * state.step_slide_dir, 0.0)
    };

    let mut scroll = ScrollArea::vertical()
        .id_salt("wizard_center_scroll")
        .auto_shrink([false, false]);
    if step_changed {
        scroll = scroll.vertical_scroll_offset(0.0);
    }
    scroll.show(ui, |ui| {
        with_slide_fade(ui, step_t, slide_offset, |ui| match step {
            WizardStep::Step1Repo => {
                render_step1_repo(ui, tokens, data, m_idx, state, &mut actions);
            }
            WizardStep::Step2Checks => {
                render_step2_checks(ui, tokens, data, m_idx, chips_catalog, state, &mut actions);
            }
            WizardStep::Step3Copy => {
                render_step3_copy(
                    ui,
                    tokens,
                    data,
                    m_idx,
                    output_tab,
                    compiled,
                    state,
                    &mut actions,
                );
            }
        });
    });

    actions
}

#[allow(clippy::too_many_arguments)]
fn render_stepper_bar(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    current: WizardStep,
    pr_title: &str,
    repo_name: Option<&str>,
    attached_target: Option<&str>,
    is_fast_mode: bool,
    status: MissionStatus,
    pass_number: u16,
    step3_lock_reason: Option<&str>,
    actions: &mut WizardActions,
) {
    let steps = WizardStep::all();
    let current_num = current.number();
    let s_color = if status == MissionStatus::Done {
        tokens.accent_mint
    } else {
        tokens.accent_sky
    };

    Frame::new()
        .fill(tokens.bg_surface)
        .stroke(Stroke::new(1.0, tokens.border_subtle))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let mut stepper_items = Vec::with_capacity(steps.len());
                for (idx, s) in steps.iter().enumerate() {
                    let s_num = s.number();
                    let is_current = *s == current;
                    let is_completed = s_num < current_num;
                    let is_locked = *s == WizardStep::Step3Copy
                        && current != WizardStep::Step3Copy
                        && step3_lock_reason.is_some();
                    let step_enabled = !is_locked;

                    let (step_accent, idle_fill, idle_border, text_col, dot_col) = if is_current {
                        (
                            tokens.accent_primary,
                            color_with_alpha(tokens.accent_primary, 36),
                            tokens.accent_primary,
                            tokens.text_primary,
                            tokens.accent_primary,
                        )
                    } else if is_completed {
                        (
                            tokens.accent_mint,
                            color_with_alpha(tokens.accent_mint, 20),
                            color_with_alpha(tokens.accent_mint, 130),
                            tokens.text_primary,
                            tokens.accent_mint,
                        )
                    } else {
                        (
                            tokens.accent_primary,
                            tokens.bg_surface_elevated,
                            tokens.border_subtle,
                            tokens.text_muted,
                            tokens.text_muted,
                        )
                    };

                    let dot_col_anim = anim_color(
                        ui.ctx(),
                        egui::Id::unique(("stepper_dot_col", idx)),
                        dot_col,
                        DURATION_FAST,
                    );
                    let mut resp = ui
                        .add_enabled_ui(step_enabled, |ui| {
                            interactive_card_labelled_by(
                                ui,
                                tokens,
                                InteractiveCardStyle::new(step_accent)
                                    .selected(is_current)
                                    .corner_radius(16)
                                    .inner_margin(Margin::symmetric(11, 6))
                                    .fill_width(false)
                                    .idle_fill(idle_fill)
                                    .idle_border(idle_border)
                                    .selected_stroke_width(1.4),
                                |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let (dot_rect, _) = ui.allocate_exact_size(
                                            egui::vec2(7.0, 7.0),
                                            Sense::hover(),
                                        );
                                        paint_pulsing_status_dot(
                                            ui,
                                            dot_rect.center(),
                                            3.3,
                                            dot_col_anim,
                                            is_current,
                                        );
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(s.short_title())
                                                    .size(12.0)
                                                    .strong()
                                                    .color(text_col),
                                            )
                                            .selectable(false),
                                        )
                                        .id
                                    })
                                    .inner
                                },
                            )
                        })
                        .inner
                        .on_hover_text(format!(
                            "{} ({})",
                            s.short_title(),
                            shortcut_label(&s.number().to_string())
                        ));
                    if let Some(reason) = step3_lock_reason.filter(|_| is_locked) {
                        resp = resp.on_disabled_hover_text(reason);
                    }

                    stepper_items.push((resp.id, resp.enabled()));

                    if step_enabled && resp.clicked() {
                        actions.next_step = Some(*s);
                    }

                    if idx + 1 < steps.len() {
                        let fill_t = anim_bool(
                            ui.ctx(),
                            egui::Id::unique(("stepper_connector_fill", idx)),
                            is_completed,
                            DURATION_MEDIUM,
                        );
                        let avail = ((ui.available_width()
                            - (steps.len() - 1 - idx) as f32 * 135.0)
                            / (steps.len() - 1 - idx) as f32)
                            .clamp(10.0, 24.0);
                        let (line_rect, _) =
                            ui.allocate_exact_size(egui::vec2(avail, 16.0), Sense::hover());
                        let y = line_rect.center().y;
                        let painter = ui.painter();
                        painter.line_segment(
                            [Pos2::new(line_rect.left(), y), Pos2::new(line_rect.right(), y)],
                            Stroke::new(1.5, tokens.border_subtle),
                        );
                        if fill_t > 0.01 {
                            let fill_end_x = line_rect.left() + line_rect.width() * fill_t;
                            painter.line_segment(
                                [Pos2::new(line_rect.left(), y), Pos2::new(fill_end_x, y)],
                                Stroke::new(2.0, color_with_alpha(tokens.accent_mint, 175)),
                            );
                            if fill_t < 0.99 {
                                painter.circle_filled(
                                    Pos2::new(fill_end_x, y),
                                    2.5,
                                    tokens.accent_mint,
                                );
                            }
                        }
                    }
                }
                handle_horizontal_group_arrows(ui, &stepper_items);

                // Compact right-aligned active PR pill on the same row (adds zero vertical height)
                let rem_w = ui.available_width();
                if rem_w >= 88.0 {
                    let pill_accent = if is_fast_mode {
                        tokens.accent_mint
                    } else {
                        tokens.accent_primary
                    };
                    let mode_tag = if is_fast_mode { " (Fast)" } else { "" };
                    let pass_tag = if pass_number > 1 {
                        format!(" · Pass {pass_number}")
                    } else {
                        String::new()
                    };
                    let repo_fallback = if is_fast_mode { "Fast" } else { "No repo" };
                    let tooltip = match attached_target {
                        Some(target) => format!(
                            "{pr_title}{mode_tag}{pass_tag} · {} · {target}",
                            repo_name.unwrap_or(repo_fallback)
                        ),
                        None => format!(
                            "{pr_title}{mode_tag}{pass_tag} · {}",
                            repo_name.unwrap_or(repo_fallback)
                        ),
                    };
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let pill_resp = Frame::new()
                            .fill(blend_color(
                                tokens.bg_surface_elevated,
                                pill_accent,
                                if tokens.is_dark { 0.16 } else { 0.10 },
                            ))
                            .stroke(Stroke::new(
                                1.0,
                                color_with_alpha(
                                    pill_accent,
                                    if tokens.is_dark { 130 } else { 110 },
                                ),
                            ))
                            .corner_radius(CornerRadius::same(14))
                            .inner_margin(Margin::symmetric(9, 4))
                            .show(ui, |ui| {
                                let max_text_w = (rem_w - 38.0).clamp(48.0, 230.0);
                                ui.set_max_width(max_text_w + 18.0);
                                ui.with_layout(
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let (dot_rect, _) = ui.allocate_exact_size(
                                            egui::vec2(7.0, 12.0),
                                            Sense::hover(),
                                        );
                                        ui.painter().circle_filled(dot_rect.center(), 3.2, s_color);
                                        if pass_number > 1 {
                                            badge_pill(
                                                ui,
                                                &format!("P{pass_number}"),
                                                tokens.accent_primary,
                                            );
                                        }
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(pr_title)
                                                    .size(11.5)
                                                    .family(super::theme::semibold_family())
                                                    .color(tokens.text_primary),
                                            )
                                            .truncate(),
                                        );
                                    },
                                );
                            });
                        pill_resp.response.on_hover_text(tooltip);
                    });
                }
            });
        });
}

fn render_step1_repo(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    data: &mut AppData,
    m_idx: usize,
    state: &mut WizardState,
    actions: &mut WizardActions,
) {
    if data.missions[m_idx].is_fast_mode() {
        render_step1_fast_repo(ui, tokens, data, m_idx, state, actions);
        return;
    }

    section_card(ui, tokens, |ui| {
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(
                RichText::new("Select Repo")
                    .size(18.0)
                    .family(super::theme::semibold_family())
                    .color(tokens.text_primary),
            );
            optional_tag(ui, tokens);
            right_aligned_horizontal(ui, "wizard_step1_repo_hdr_actions", |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if data.missions[m_idx].repo_id.is_some()
                    && ui
                        .add(
                            StyledButton::new(tokens, "Clear Repo", ButtonTone::Ghost)
                                .font_size(11.5)
                                .corner_radius(7)
                                .padding(egui::vec2(8.0, 4.0)),
                        )
                        .on_hover_text("Continue without a saved repo")
                        .clicked()
                {
                    data.missions[m_idx].repo_id = None;
                    actions.dirty = true;
                }
                if ui
                    .add(
                        StyledButton::new(tokens, "Manage Repos", ButtonTone::Ghost)
                            .font_size(11.5)
                            .corner_radius(7)
                            .padding(egui::vec2(8.0, 4.0)),
                    )
                    .on_hover_text("Configure repo defaults, paths, and verification commands")
                    .clicked()
                {
                    actions.open_repos = true;
                }
            });
        });
        ui.add_space(12.0);

        let selected_repo_id = data.missions[m_idx].repo_id;
        let repos_snapshot = data.repos.clone();

        if repos_snapshot.is_empty() {
            ui.label(
                RichText::new(
                    "No saved repos yet. Add one below, use Manage Repos, or click Next to skip — selecting a repo is optional.",
                )
                .size(12.5)
                .color(tokens.text_secondary),
            );
            ui.add_space(10.0);
        }

        // 2-column grid of clickable Repo Cards
        for (pair_idx, pair) in repos_snapshot.chunks(2).enumerate() {
            ui.columns(2, |cols| {
                for (col_idx, repo) in pair.iter().enumerate() {
                    let ui = &mut cols[col_idx];
                    let is_selected = selected_repo_id == Some(repo.id);
                    let repo_display_name = if repo.name.trim().is_empty() {
                        "Untitled Repo"
                    } else {
                        repo.name.trim()
                    };
                    let card_resp = interactive_card(
                        ui,
                        tokens,
                        InteractiveCardStyle::new(tokens.accent_primary)
                            .selected(is_selected)
                            .corner_radius(10)
                            .inner_margin(Margin::same(12))
                            .selected_stroke_width(1.6),
                        &format!("Select Repo: {repo_display_name}"),
                        |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(repo_display_name)
                                        .size(14.0)
                                        .strong()
                                        .color(tokens.text_primary),
                                )
                                .selectable(false),
                            );
                            if !repo.tech_stack.is_empty() {
                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = egui::vec2(5.0, 4.0);
                                    for tag in repo.tech_stack.iter().take(4) {
                                        Frame::new()
                                            .fill(tokens.bg_input)
                                            .corner_radius(CornerRadius::same(5))
                                            .inner_margin(Margin::symmetric(6, 2))
                                            .show(ui, |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(tag)
                                                            .size(10.5)
                                                            .color(tokens.text_secondary),
                                                    )
                                                    .selectable(false),
                                                );
                                            });
                                    }
                                });
                            }
                            if let Some(summary) = repo_verification_summary(repo) {
                                ui.add_space(5.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(summary)
                                            .size(11.5)
                                            .color(tokens.text_muted),
                                    )
                                    .truncate()
                                    .selectable(false),
                                );
                            }
                        },
                    );
                    if pair_idx == 0 && col_idx == 0 {
                        claim_form_entry_focus(ui, &card_resp);
                    }
                    if card_resp.clicked() {
                        let mission = &mut data.missions[m_idx];
                        let repo_changed = mission.repo_id != Some(repo.id);
                        mission.repo_id = Some(repo.id);
                        let has_local_tpl = mission
                            .template_id
                            .is_some_and(|tid| mission.is_local_template(tid));
                        if (mission.template_id.is_none() && repo.default_template_id.is_some())
                            || (repo_changed && !has_local_tpl && repo.default_template_id.is_some())
                        {
                            mission.template_id = repo.default_template_id;
                            state.reset_step2_editors();
                            state.pr_squad_editor_open = false;
                        }
                        let mut stay_for_worktree_choice = false;
                        if let Some(saved_local) = &repo.local_path
                            && mission.attached_repo_path.is_none()
                            && saved_local.is_dir()
                            && let Some(wt_count) = attach_local_folder_to_mission(
                                mission,
                                saved_local,
                                state,
                                tokens,
                                actions,
                            )
                            && wt_count > 1
                        {
                            stay_for_worktree_choice = true;
                        }
                        actions.dirty = true;
                        if !stay_for_worktree_choice {
                            actions.next_step = Some(WizardStep::Step2Checks);
                        }
                    }
                }
            });
            ui.add_space(8.0);
        }

        ui.add_space(6.0);

        if state.add_repo_open && consume_escape_in_workspace(ui) {
            state.add_repo_open = false;
            request_focus_slot(ui.ctx(), FOCUS_SLOT_ADD_REPO_TOGGLE);
        }

        // + Add Repo inline expandable card
        let toggle_label = if state.add_repo_open {
            "- Close"
        } else {
            "+ Add Repo"
        };
        let add_repo_t = anim_bool(
            ui.ctx(),
            egui::Id::unique("wizard_add_repo_border"),
            state.add_repo_open,
            DURATION_MEDIUM,
        );
        Frame::new()
            .fill(tokens.bg_surface_elevated)
            .stroke(Stroke::new(
                1.0 + 0.35 * add_repo_t,
                blend_color(tokens.border_subtle, tokens.accent_mint, add_repo_t),
            ))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let toggle_resp = ui.add(
                    StyledButton::new(
                        tokens,
                        toggle_label,
                        ButtonTone::SoftAccent(tokens.accent_mint),
                    )
                    .font_size(12.5)
                    .strong()
                    .selected(state.add_repo_open)
                    .corner_radius(8),
                );
                if repos_snapshot.is_empty() {
                    claim_form_entry_focus(ui, &toggle_resp);
                }
                claim_focus_slot(ui, &toggle_resp, FOCUS_SLOT_ADD_REPO_TOGGLE);
                if toggle_resp.clicked() {
                    state.add_repo_open = !state.add_repo_open;
                    if state.add_repo_open {
                        request_focus_slot(ui.ctx(), FOCUS_SLOT_ADD_REPO_NAME);
                    }
                }

                animated_disclosure(ui, "wizard_add_repo_disclosure", state.add_repo_open, |ui| {
                    ui.add_space(10.0);
                    let name_lbl = ui.label(
                        RichText::new("Name")
                            .size(12.0)
                            .strong()
                            .color(tokens.text_secondary),
                    );
                    let name_resp = ui
                        .add(
                            egui::TextEdit::singleline(&mut state.new_repo_name)
                                .hint_text("e.g. my-api")
                                .desired_width(f32::INFINITY)
                                .margin(Margin::symmetric(10, 7)),
                        )
                        .labelled_by(name_lbl.id);
                    enhance_standard_focus(ui, &name_resp, 6, tokens);
                    claim_focus_slot(ui, &name_resp, FOCUS_SLOT_ADD_REPO_NAME);

                    ui.add_space(8.0);
                    optional_field_label(ui, tokens, "Verification & Notes", 12.0, true);
                    ui.add_space(4.0);
                    rich_text_editor(
                        ui,
                        tokens,
                        "wizard_new_repo_guidance",
                        &mut state.new_repo_guidance,
                        RichEditorConfig::new("Tests, lint, conventions...", 4)
                            .with_accessible_label("New Repo Verification Guidance"),
                    );

                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                        for label in [
                            "+ Run tests",
                            "+ Lint & types",
                            "+ Build check",
                            "+ Verify migrations",
                        ] {
                            let phrase = label.strip_prefix("+ ").unwrap_or(label);
                            let has_phrase = state
                                .new_repo_guidance
                                .to_lowercase()
                                .contains(&phrase.to_lowercase());
                            if pill_chip(ui, tokens, label, has_phrase, tokens.accent_mint).clicked()
                                && !has_phrase
                            {
                                let trimmed = state
                                    .new_repo_guidance
                                    .trim()
                                    .trim_end_matches(';')
                                    .trim_end();
                                if trimmed.is_empty() {
                                    state.new_repo_guidance = phrase.to_string();
                                } else if is_multiline_or_block_markdown(trimmed) {
                                    state.new_repo_guidance = format!("{trimmed}\n- {phrase}");
                                } else {
                                    state.new_repo_guidance = format!("{trimmed}; {phrase}");
                                }
                            }
                        }
                    });

                    ui.add_space(10.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let can_save = !state.new_repo_name.trim().is_empty();
                        if ui
                            .add_enabled(
                                can_save,
                                StyledButton::new(
                                    tokens,
                                    "Save & Next",
                                    ButtonTone::SolidAccent(tokens.accent_mint),
                                )
                                .trailing_icon(UiIcon::arrow_right())
                                .font_size(12.5)
                                .strong()
                                .corner_radius(8)
                                .min_size(egui::vec2(140.0, 34.0)),
                            )
                            .on_disabled_hover_text("Enter a repo name")
                            .clicked()
                        {
                            let id = Uuid::new_v4();
                            let name = state.new_repo_name.trim().to_string();
                            let slug = slugify_simple(&name);
                            data.repos.push(RepoProfile {
                                id,
                                name: name.clone(),
                                slug,
                                local_path: None,
                                default_base_branch: String::new(),
                                verification_notes: state.new_repo_guidance.trim().to_string(),
                                default_template_id: None,
                                ..Default::default()
                            });
                            let mission = &mut data.missions[m_idx];
                            mission.repo_id = Some(id);
                            state.new_repo_name.clear();
                            state.new_repo_guidance.clear();
                            state.add_repo_open = false;
                            actions.dirty = true;
                            actions.toast = Some((format!("Saved '{name}'"), tokens.accent_mint));
                            actions.next_step = Some(WizardStep::Step2Checks);
                        }
                        if !can_save {
                            ui.label(
                                RichText::new("Repo name required")
                                    .size(11.5)
                                    .color(tokens.accent_amber),
                            );
                        }
                    });
                });
            });

        ui.add_space(12.0);
        ui.separator();
        ui.add_space(10.0);

        // Optional local folder attachment + worktree / current branch selector
        let saved_repo_local_hint = data.missions[m_idx].repo_id.and_then(|rid| {
            repos_snapshot.iter().find(|r| r.id == rid).and_then(|r| {
                r.local_path
                    .clone()
                    .map(|p| (r.name.trim().to_string(), p))
            })
        });
        render_local_repo_attachment_section(
            ui,
            tokens,
            &mut data.missions[m_idx],
            saved_repo_local_hint.as_ref().map(|(n, p)| (n.as_str(), p.as_path())),
            state,
            actions,
        );

        ui.add_space(14.0);

        // Bottom navigation bar
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        StyledButton::new(tokens, "Next: Plan", ButtonTone::Primary)
                            .trailing_icon(UiIcon::arrow_right())
                            .font_size(13.0)
                            .strong()
                            .corner_radius(9)
                            .min_size(egui::vec2(150.0, 36.0)),
                    )
                    .clicked()
                {
                    actions.next_step = Some(WizardStep::Step2Checks);
                }
            });
        });
    });
}

fn render_step1_fast_repo(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    data: &mut AppData,
    m_idx: usize,
    state: &mut WizardState,
    actions: &mut WizardActions,
) {
    section_card(ui, tokens, |ui| {
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(
                RichText::new("Repo & Context")
                    .size(18.0)
                    .family(super::theme::semibold_family())
                    .color(tokens.text_primary),
            );
            badge_pill(ui, "FAST", tokens.accent_mint);
            optional_tag(ui, tokens);
        });
        ui.add_space(12.0);

        {
            let mission = &mut data.missions[m_idx];
            let Mission {
                id: mission_id,
                title,
                inline_repo,
                ..
            } = mission;
            let mission_id = *mission_id;
            let repo = inline_repo.get_or_insert_with(RepoProfile::default);

            ui.columns(2, |cols| {
                let repo_lbl = optional_field_label(&mut cols[0], tokens, "Repo", 12.0, true);
                cols[0].add_space(3.0);
                let repo_resp = cols[0]
                    .add(
                        egui::TextEdit::singleline(&mut repo.name)
                            .id_salt(("wizard_fast_repo_name", mission_id))
                            .hint_text("Auto-detect from workspace")
                            .desired_width(f32::INFINITY)
                            .margin(Margin::symmetric(10, 7)),
                    )
                    .labelled_by(repo_lbl.id);
                enhance_standard_focus(&cols[0], &repo_resp, 6, tokens);
                claim_form_entry_focus(&cols[0], &repo_resp);
                if repo_resp.changed() {
                    repo.slug = if repo.name.trim().is_empty() {
                        String::new()
                    } else {
                        slugify_simple(&repo.name)
                    };
                    actions.dirty = true;
                }

                let pr_lbl =
                    optional_field_label(&mut cols[1], tokens, "Mission Title", 12.0, true);
                cols[1].add_space(3.0);
                let pr_resp = cols[1]
                    .add(
                        egui::TextEdit::singleline(title)
                            .id_salt(("wizard_fast_pr_name", mission_id))
                            .hint_text("Auto-named if blank")
                            .desired_width(f32::INFINITY)
                            .margin(Margin::symmetric(10, 7)),
                    )
                    .labelled_by(pr_lbl.id);
                enhance_standard_focus(&cols[1], &pr_resp, 6, tokens);
                if pr_resp.changed() {
                    actions.dirty = true;
                }
            });

            ui.add_space(12.0);
            optional_field_label(ui, tokens, "Context & Verification", 12.0, true);
            ui.add_space(4.0);
            if rich_text_editor(
                ui,
                tokens,
                ("wizard_fast_repo_guidance", mission_id),
                &mut repo.verification_notes,
                RichEditorConfig::new("Tests, lint, key conventions...", 4)
                    .with_accessible_label("Fast Repo Verification Guidance"),
            )
            .changed
            {
                actions.dirty = true;
            }

            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                for label in [
                    "+ Run tests",
                    "+ Lint & types",
                    "+ Build check",
                    "+ Verify migrations",
                ] {
                    let phrase = label.strip_prefix("+ ").unwrap_or(label);
                    let has_phrase = repo
                        .verification_notes
                        .to_lowercase()
                        .contains(&phrase.to_lowercase());
                    if pill_chip(ui, tokens, label, has_phrase, tokens.accent_mint).clicked()
                        && !has_phrase
                    {
                        let trimmed = repo
                            .verification_notes
                            .trim()
                            .trim_end_matches(';')
                            .trim_end();
                        if trimmed.is_empty() {
                            repo.verification_notes = phrase.to_string();
                        } else if is_multiline_or_block_markdown(trimmed) {
                            repo.verification_notes = format!("{trimmed}\n- {phrase}");
                        } else {
                            repo.verification_notes = format!("{trimmed}; {phrase}");
                        }
                        actions.dirty = true;
                    }
                }
            });
        }

        ui.add_space(12.0);
        ui.separator();
        ui.add_space(10.0);

        // Optional local folder attachment + worktree / current branch selector
        render_local_repo_attachment_section(
            ui,
            tokens,
            &mut data.missions[m_idx],
            None,
            state,
            actions,
        );

        ui.add_space(14.0);

        // Bottom navigation bar
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        StyledButton::new(tokens, "Next: Plan", ButtonTone::Primary)
                            .trailing_icon(UiIcon::arrow_right())
                            .font_size(13.0)
                            .strong()
                            .corner_radius(9)
                            .min_size(egui::vec2(150.0, 36.0)),
                    )
                    .clicked()
                {
                    actions.next_step = Some(WizardStep::Step2Checks);
                }
            });
        });
    });
}

/// Attaches `folder` to `mission`, inspects git worktrees/branch read-only, updates cache,
/// and returns the number of detected checkouts on success.
fn attach_local_folder_to_mission(
    mission: &mut Mission,
    folder: &Path,
    state: &mut WizardState,
    tokens: &ThemeTokens,
    actions: &mut WizardActions,
) -> Option<usize> {
    match inspect_git_workspace(folder) {
        Ok(info) => {
            info.apply_to_mission(mission, folder, None);
            let stored_path = mission
                .attached_repo_path
                .clone()
                .unwrap_or_else(|| folder.to_path_buf());
            state.attached_repo_path_buf = stored_path.display().to_string();
            state.attached_repo_buf_mission = Some(mission.id);
            let wt_count = info.worktrees.len();
            let toast_msg = if info.is_git_repo && wt_count > 1 {
                format!(
                    "Attached '{}' — {} checkouts detected, choose target below",
                    info.repo_name, wt_count
                )
            } else if info.is_git_repo {
                if let Some(wt) = info.default_checkout() {
                    format!("Attached '{}' ({})", info.repo_name, wt.branch_label())
                } else {
                    format!("Attached '{}'", info.repo_name)
                }
            } else {
                format!("Attached local folder '{}'", info.repo_name)
            };
            state.attached_git_cache_key = Some((mission.id, stored_path));
            state.attached_git_cache = Some(Ok(info));
            actions.dirty = true;
            actions.toast = Some((toast_msg, tokens.accent_mint));
            Some(wt_count)
        }
        Err(err) => {
            actions.toast = Some((err, tokens.accent_coral));
            None
        }
    }
}

/// Renders the optional "Attach Local Repo" panel on Step 1 (shared by Normal & Fast Mode),
/// detecting git worktrees and the current branch so the user can choose which one the mission targets.
fn render_local_repo_attachment_section(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    mission: &mut Mission,
    saved_repo_local_hint: Option<(&str, &Path)>,
    state: &mut WizardState,
    actions: &mut WizardActions,
) {
    // Sync path draft buffer whenever switching missions
    if state.attached_repo_buf_mission != Some(mission.id) {
        state.attached_repo_buf_mission = Some(mission.id);
        state.attached_repo_path_buf = mission
            .attached_repo_path
            .as_ref()
            .or(mission.worktree_path.as_ref())
            .map(|p| p.display().to_string())
            .unwrap_or_default();
    }

    let is_attached = mission.has_attached_local_repo();

    // Header row: Local Repo Folder (Optional) + contextual actions
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(
            RichText::new("Local Repo Folder")
                .size(13.0)
                .strong()
                .color(tokens.text_primary),
        );
        optional_tag(ui, tokens);

        right_aligned_horizontal(ui, ("wizard_local_repo_hdr", mission.id), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if is_attached {
                if ui
                    .add(
                        StyledButton::new(tokens, "Refresh", ButtonTone::Ghost)
                            .font_size(11.5)
                            .corner_radius(7)
                            .padding(egui::vec2(8.0, 3.0))
                            .accessible_label("Refresh local repo worktrees and branch"),
                    )
                    .on_hover_text("Re-scan folder for worktrees and current branch")
                    .clicked()
                    && let Some(scan_path) = mission
                        .attached_repo_path
                        .clone()
                        .or_else(|| mission.worktree_path.clone())
                {
                    state.attached_git_cache_key = None;
                    match inspect_git_workspace(&scan_path) {
                        Ok(info) => {
                            let matched_idx = info.selected_checkout_index(mission);
                            if let Some(idx) = matched_idx
                                && let Some(wt) = info.worktrees.get(idx)
                            {
                                info.apply_checkout_to_mission(mission, wt);
                            } else {
                                info.apply_to_mission(mission, &scan_path, None);
                            }
                            let key_path = mission
                                .attached_repo_path
                                .clone()
                                .unwrap_or(scan_path);
                            state.attached_repo_path_buf = key_path.display().to_string();
                            state.attached_git_cache_key = Some((mission.id, key_path));
                            state.attached_git_cache = Some(Ok(info));
                            actions.dirty = true;
                            actions.toast =
                                Some(("Refreshed local repo".to_string(), tokens.accent_sky));
                        }
                        Err(err) => {
                            state.attached_git_cache_key = Some((mission.id, scan_path));
                            state.attached_git_cache = Some(Err(err.clone()));
                            actions.toast = Some((err, tokens.accent_coral));
                        }
                    }
                }
                if ui
                    .add(
                        StyledButton::new(tokens, "Detach", ButtonTone::Ghost)
                            .font_size(11.5)
                            .corner_radius(7)
                            .padding(egui::vec2(8.0, 3.0))
                            .accessible_label("Detach local repo folder"),
                    )
                    .on_hover_text("Remove attached local folder from this mission")
                    .clicked()
                {
                    mission.clear_attached_local_repo();
                    state.attached_repo_path_buf.clear();
                    state.attached_git_cache_key = None;
                    state.attached_git_cache = None;
                    actions.dirty = true;
                    actions.toast = Some(("Detached local repo".to_string(), tokens.accent_sky));
                }
            } else if let Some((repo_name, saved_path)) = saved_repo_local_hint {
                let short_name = if repo_name.is_empty() {
                    "saved repo"
                } else {
                    repo_name
                };
                if ui
                    .add(
                        StyledButton::new(
                            tokens,
                            format!("Use {short_name} folder"),
                            ButtonTone::SoftAccent(tokens.accent_sky),
                        )
                        .font_size(11.5)
                        .corner_radius(7)
                        .padding(egui::vec2(8.0, 3.0)),
                    )
                    .on_hover_text(saved_path.display().to_string())
                    .clicked()
                {
                    attach_local_folder_to_mission(mission, saved_path, state, tokens, actions);
                }
            }
        });
    });
    ui.add_space(3.0);
    ui.label(
        RichText::new(
            "Attach a local folder to detect its current branch or git worktrees and include its workspace context in the prompt.",
        )
        .size(11.5)
        .color(tokens.text_muted),
    );
    ui.add_space(6.0);

    // Folder path input + Attach + Browse...
    let mut trigger_attach_from_buf = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let path_resp = ui.add(
            egui::TextEdit::singleline(&mut state.attached_repo_path_buf)
                .id_salt(("wizard_attached_repo_path", mission.id))
                .hint_text("/path/to/local/repo")
                .desired_width((ui.available_width() - 166.0).max(160.0))
                .margin(Margin::symmetric(10, 6)),
        );
        path_resp.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::TextInput,
                ui.is_enabled(),
                "Local Repo Folder Path",
            )
        });
        enhance_standard_focus(ui, &path_resp, 6, tokens);
        if path_resp.lost_focus()
            && ui.input(|i| i.key_pressed(egui::Key::Enter))
            && !state.attached_repo_path_buf.trim().is_empty()
        {
            trigger_attach_from_buf = true;
        }

        let trimmed_buf = state.attached_repo_path_buf.trim();
        let path_differs = !trimmed_buf.is_empty()
            && mission
                .attached_repo_path
                .as_ref()
                .is_none_or(|existing| !paths_match(existing, Path::new(trimmed_buf)));
        if ui
            .add_enabled(
                path_differs,
                StyledButton::new(
                    tokens,
                    "Attach",
                    ButtonTone::SoftAccent(tokens.accent_primary),
                )
                .font_size(12.0)
                .strong()
                .corner_radius(7)
                .min_size(egui::vec2(68.0, 28.0))
                .accessible_label("Attach local repo folder"),
            )
            .on_disabled_hover_text("Enter a local folder path to attach")
            .clicked()
        {
            trigger_attach_from_buf = true;
        }

        if ui
            .add(
                StyledButton::new(tokens, "Browse...", ButtonTone::Secondary)
                    .font_size(12.0)
                    .corner_radius(7)
                    .min_size(egui::vec2(84.0, 28.0))
                    .accessible_label("Browse for local repo folder"),
            )
            .clicked()
            && let Some(picked) = rfd::FileDialog::new().pick_folder()
        {
            attach_local_folder_to_mission(mission, &picked, state, tokens, actions);
        }
    });

    if trigger_attach_from_buf {
        let candidate = PathBuf::from(state.attached_repo_path_buf.trim());
        attach_local_folder_to_mission(mission, &candidate, state, tokens, actions);
    }

    // Populate lazy cache once if mission already has an attached repo path (e.g. loaded from disk)
    let Some(attached_path) = mission
        .attached_repo_path
        .clone()
        .or_else(|| mission.worktree_path.clone())
    else {
        return;
    };

    let cache_key = (mission.id, attached_path.clone());
    if state.attached_git_cache_key.as_ref() != Some(&cache_key) {
        state.attached_git_cache = Some(inspect_git_workspace(&attached_path));
        state.attached_git_cache_key = Some(cache_key);
    }

    ui.add_space(8.0);
    let cached_snapshot = state.attached_git_cache.clone();

    Frame::new()
        .fill(tokens.bg_surface_elevated)
        .stroke(Stroke::new(
            1.0,
            color_with_alpha(tokens.accent_sky, if tokens.is_dark { 105 } else { 85 }),
        ))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(11))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());

            // Summary header: repo name + detected metadata pills
            let display_name = mission
                .attached_repo_display_name()
                .unwrap_or("Local Folder");
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                badge_pill(ui, "ATTACHED", tokens.accent_sky);
                ui.label(
                    RichText::new(display_name)
                        .size(12.5)
                        .strong()
                        .color(tokens.text_primary),
                );
                for tag in mission.attached_tech_stack.iter().take(3) {
                    Frame::new()
                        .fill(tokens.bg_input)
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(Margin::symmetric(6, 2))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(tag)
                                    .size(10.5)
                                    .color(tokens.text_secondary),
                            );
                        });
                }
                if !mission.attached_agents_files.is_empty() {
                    Frame::new()
                        .fill(color_with_alpha(
                            tokens.accent_mint,
                            if tokens.is_dark { 24 } else { 18 },
                        ))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(Margin::symmetric(6, 2))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(mission.attached_agents_files.join(", "))
                                    .size(10.0)
                                    .monospace()
                                    .color(tokens.accent_mint),
                            );
                        });
                }
                if !mission.attached_ci_workflows.is_empty() {
                    let count = mission.attached_ci_workflows.len();
                    let ci_lbl = if count == 1 {
                        "1 CI workflow".to_string()
                    } else {
                        format!("{count} CI workflows")
                    };
                    Frame::new()
                        .fill(tokens.bg_input)
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(Margin::symmetric(6, 2))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(ci_lbl)
                                    .size(10.0)
                                    .color(tokens.text_muted),
                            );
                        });
                }
            });

            match cached_snapshot {
                Some(Ok(info)) if info.is_git_repo && !info.worktrees.is_empty() => {
                    ui.add_space(8.0);
                    let heading = if info.worktrees.len() > 1 {
                        format!(
                            "Choose target for this mission ({} detected)",
                            info.worktrees.len()
                        )
                    } else {
                        "Detected current branch".to_string()
                    };
                    ui.label(
                        RichText::new(heading)
                            .size(11.5)
                            .strong()
                            .color(tokens.text_secondary),
                    );
                    ui.add_space(5.0);

                    let selected_idx = info.selected_checkout_index(mission);
                    for (idx, wt) in info.worktrees.iter().enumerate() {
                        let is_selected = selected_idx == Some(idx);
                        let badge_label = if wt.is_main { "MAIN" } else { "WORKTREE" };
                        let badge_col = if wt.is_main {
                            tokens.accent_primary
                        } else {
                            tokens.accent_mint
                        };
                        let branch_text = wt.branch_label();
                        let short_path = compact_path_display(&wt.path);
                        let acc_label = format!(
                            "Select target {badge_label}: {branch_text} ({})",
                            wt.path.display()
                        );

                        let card_resp = interactive_card(
                            ui,
                            tokens,
                            InteractiveCardStyle::new(badge_col)
                                .selected(is_selected)
                                .corner_radius(8)
                                .inner_margin(Margin::symmetric(10, 7))
                                .idle_fill(tokens.bg_surface)
                                .selected_stroke_width(1.5),
                            &acc_label,
                            |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 7.0;
                                    Frame::new()
                                        .fill(color_with_alpha(badge_col, 34))
                                        .stroke(Stroke::new(1.0, color_with_alpha(badge_col, 120)))
                                        .corner_radius(CornerRadius::same(5))
                                        .inner_margin(Margin::symmetric(6, 2))
                                        .show(ui, |ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(badge_label)
                                                        .size(10.0)
                                                        .strong()
                                                        .color(badge_col),
                                                )
                                                .selectable(false),
                                            );
                                        });
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&branch_text)
                                                .size(12.0)
                                                .strong()
                                                .monospace()
                                                .color(tokens.text_primary),
                                        )
                                        .selectable(false),
                                    );
                                    if is_selected {
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new("Active target")
                                                            .size(10.5)
                                                            .strong()
                                                            .color(badge_col),
                                                    )
                                                    .selectable(false),
                                                );
                                            },
                                        );
                                    }
                                });
                                ui.add_space(2.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&short_path)
                                            .size(10.5)
                                            .monospace()
                                            .color(tokens.text_muted),
                                    )
                                    .truncate()
                                    .selectable(false),
                                );
                            },
                        )
                        .on_hover_text(wt.path.display().to_string());

                        if card_resp.clicked() && !is_selected {
                            info.apply_checkout_to_mission(mission, wt);
                            actions.dirty = true;
                            let kind = if wt.is_main {
                                "main branch"
                            } else {
                                "worktree"
                            };
                            actions.toast = Some((
                                format!("Target set to {kind} '{branch_text}'"),
                                badge_col,
                            ));
                        }
                        if idx + 1 < info.worktrees.len() {
                            ui.add_space(5.0);
                        }
                    }

                    // Optional base branch override for diffs/reviews
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let base_lbl =
                            optional_field_label(ui, tokens, "Compare against base", 11.5, false);
                        let base_hint = info
                            .default_base_branch
                            .as_deref()
                            .unwrap_or("e.g. main");
                        let base_resp = ui
                            .add(
                                egui::TextEdit::singleline(&mut mission.base_branch)
                                    .id_salt(("wizard_attached_base_branch", mission.id))
                                    .hint_text(base_hint)
                                    .desired_width(150.0)
                                    .margin(Margin::symmetric(8, 4)),
                            )
                            .labelled_by(base_lbl.id);
                        enhance_standard_focus(ui, &base_resp, 5, tokens);
                        if base_resp.changed() {
                            actions.dirty = true;
                        }
                    });
                }
                Some(Ok(_non_git)) => {
                    ui.add_space(5.0);
                    ui.label(
                        RichText::new(format!(
                            "Folder path `{}` attached (no git repository detected). Its path will be included in the prompt.",
                            attached_path.display()
                        ))
                        .size(11.5)
                        .color(tokens.text_secondary),
                    );
                }
                Some(Err(err)) => {
                    ui.add_space(5.0);
                    ui.label(
                        RichText::new(format!(
                            "Could not scan folder ({err}). Check the path, Refresh, or Detach."
                        ))
                        .size(11.5)
                        .color(tokens.accent_amber),
                    );
                }
                None => {}
            }
        });
}

fn compact_path_display(path: &Path) -> String {
    let raw = path.display().to_string();
    const MAX_LEN: usize = 68;
    let char_count = raw.chars().count();
    if char_count <= MAX_LEN {
        return raw;
    }
    let tail: String = raw
        .chars()
        .skip(char_count.saturating_sub(MAX_LEN - 3))
        .collect();
    format!("...{tail}")
}

fn render_step2_checks(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    data: &mut AppData,
    m_idx: usize,
    chips_catalog: &[FocusChip],
    state: &mut WizardState,
    actions: &mut WizardActions,
) {
    if data.missions[m_idx].is_fast_mode() {
        render_step2_fast_checks(ui, tokens, data, m_idx, state, actions);
        return;
    }

    let templates_snapshot = data.templates.clone();
    let blueprints_snapshot = data.blueprints.clone();
    let mission = &mut data.missions[m_idx];

    section_card(ui, tokens, |ui| {
        ui.add_space(2.0);
        let header_lock_reason =
            step2_lock_reason(mission, &templates_snapshot, &state.new_extra_check);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(
                RichText::new("Squad & Plan")
                    .size(18.0)
                    .family(super::theme::semibold_family())
                    .color(tokens.text_primary),
            );
            if header_lock_reason.is_some() {
                badge_pill(ui, "1+ REQUIRED", tokens.accent_amber);
            }
        });
        ui.add_space(3.0);
        ui.label(
            RichText::new(
                "Pick at least one below (squad, focus, or requirement) to unlock Prompt — each individual section is optional.",
            )
            .size(12.0)
            .color(tokens.text_muted),
        );
        ui.add_space(10.0);

        // Pass control (manual Pass 1 / Pass N selector + follow-up handoff context)
        render_pass_control_section(ui, tokens, mission, actions);
        ui.add_space(10.0);

        // 1. Squad selector + clear distinction between Reusable Templates and Mission-Only Squads
        let has_any_squad = !templates_snapshot.is_empty() || !mission.local_templates.is_empty();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            ui.label(
                RichText::new("Squad")
                    .size(12.5)
                    .strong()
                    .color(tokens.text_secondary),
            );
            optional_tag(ui, tokens);
            right_aligned_horizontal(ui, "wizard_step2_tpl_header_actions", |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if ui
                    .add(
                        StyledButton::new(tokens, "Manage Templates", ButtonTone::Ghost)
                            .font_size(11.5)
                            .corner_radius(7)
                            .padding(egui::vec2(8.0, 4.0)),
                    )
                    .on_hover_text("Create or edit reusable templates shared across missions")
                    .clicked()
                {
                    actions.open_templates = true;
                }

                if has_any_squad
                    && ui
                        .add(
                            StyledButton::new(
                                tokens,
                                "+ New Mission Squad",
                                ButtonTone::SoftAccent(tokens.accent_mint),
                            )
                            .font_size(11.5)
                            .strong()
                            .corner_radius(7)
                            .padding(egui::vec2(9.0, 4.0)),
                        )
                        .on_hover_text("Create a one-off squad scoped to this mission only")
                        .clicked()
                {
                    mission.add_new_local_template(String::new(), String::new());
                    state.reset_step2_editors();
                    state.customize_subagents_open = false;
                    state.pr_squad_editor_open = true;
                    request_focus_slot(ui.ctx(), FOCUS_SLOT_PR_SQUAD_NAME);
                    actions.dirty = true;
                    actions.toast = Some(("Created mission squad".to_string(), tokens.accent_mint));
                }
            });
        });
        ui.add_space(6.0);

        if !has_any_squad {
            Frame::new()
                .fill(tokens.bg_input)
                .stroke(Stroke::new(1.0, tokens.border_subtle))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        RichText::new("No squad selected yet")
                            .size(13.5)
                            .strong()
                            .color(tokens.text_primary),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(
                            "Create a Reusable Template to share agents across future missions and repos, or add a Mission-Only Squad just for this mission.",
                        )
                        .size(12.0)
                        .color(tokens.text_secondary),
                    );
                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                        let new_tpl_resp = ui.add(
                            StyledButton::new(
                                tokens,
                                "+ New Reusable Template",
                                ButtonTone::Primary,
                            )
                            .font_size(12.0)
                            .strong()
                            .corner_radius(7)
                            .padding(egui::vec2(10.0, 5.0)),
                        );
                        claim_form_entry_focus(ui, &new_tpl_resp);
                        if new_tpl_resp.clicked() {
                            actions.create_new_template = true;
                        }

                        if ui
                            .add(
                                StyledButton::new(
                                    tokens,
                                    "+ Custom Squad for This Mission",
                                    ButtonTone::SoftAccent(tokens.accent_mint),
                                )
                                .font_size(12.0)
                                .strong()
                                .corner_radius(7)
                                .padding(egui::vec2(10.0, 5.0)),
                            )
                            .clicked()
                        {
                            mission.add_new_local_template(String::new(), String::new());
                            state.reset_step2_editors();
                            state.customize_subagents_open = false;
                            state.pr_squad_editor_open = true;
                            request_focus_slot(ui.ctx(), FOCUS_SLOT_PR_SQUAD_NAME);
                            actions.dirty = true;
                            actions.toast =
                                Some(("Created mission squad".to_string(), tokens.accent_mint));
                        }
                    });
                });
            ui.add_space(4.0);
        }

        if !templates_snapshot.is_empty() {
            ui.label(
                RichText::new("Reusable Templates (shared across missions)")
                    .size(11.5)
                    .strong()
                    .color(tokens.text_secondary),
            );
            ui.add_space(4.0);
        }

        for (pair_idx, pair) in templates_snapshot.chunks(2).enumerate() {
            ui.columns(2, |cols| {
                for (col_idx, tpl) in pair.iter().enumerate() {
                    let ui = &mut cols[col_idx];
                    let is_selected = mission.template_id == Some(tpl.id);
                    let has_custom = mission.has_template_customization_for(tpl);
                    let tpl_name = if tpl.name.trim().is_empty() {
                        "Untitled Template"
                    } else {
                        tpl.name.trim()
                    };
                    let card_resp = interactive_card(
                        ui,
                        tokens,
                        InteractiveCardStyle::new(tokens.accent_primary)
                            .selected(is_selected)
                            .corner_radius(10)
                            .inner_margin(Margin::symmetric(11, 8)),
                        &format!("Select Template: {tpl_name}"),
                        |ui| {
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(tpl_name)
                                            .size(13.0)
                                            .strong()
                                            .color(tokens.text_primary),
                                    )
                                    .truncate()
                                    .selectable(false),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let count_label = format!("{} agents", tpl.steps.len());
                                        badge_pill(
                                            ui,
                                            &count_label,
                                            if is_selected {
                                                tokens.accent_primary
                                            } else {
                                                tokens.accent_sky
                                            },
                                        );
                                        if has_custom {
                                            badge_pill(ui, "Custom", tokens.accent_mint);
                                        }
                                    },
                                );
                            });
                            if !tpl.description.trim().is_empty() {
                                ui.add_space(2.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&tpl.description)
                                            .size(11.0)
                                            .color(tokens.text_muted),
                                    )
                                    .truncate()
                                    .selectable(false),
                                );
                            }
                        },
                    );
                    if pair_idx == 0 && col_idx == 0 {
                        claim_form_entry_focus(ui, &card_resp);
                    }
                    if card_resp.clicked() && mission.template_id != Some(tpl.id) {
                        mission.template_id = Some(tpl.id);
                        state.reset_step2_editors();
                        state.pr_squad_editor_open = false;
                        actions.dirty = true;
                    }
                }
            });
            ui.add_space(4.0);
        }

        // Mission-only custom squads/templates created directly on this mission
        if !mission.local_templates.is_empty() {
            ui.add_space(4.0);
            ui.label(
                RichText::new("Mission Squads (This Mission Only)")
                    .size(11.5)
                    .strong()
                    .color(tokens.accent_mint),
            );
            ui.add_space(4.0);
            let local_cards: Vec<(Uuid, String, String, usize)> = mission
                .local_templates
                .iter()
                .map(|t| (t.id, t.name.clone(), t.description.clone(), t.steps.len()))
                .collect();
            for (pair_idx, pair) in local_cards.chunks(2).enumerate() {
                ui.columns(2, |cols| {
                    for (col_idx, (id, name, desc, step_count)) in pair.iter().enumerate() {
                        let ui = &mut cols[col_idx];
                        let is_selected = mission.template_id == Some(*id);
                        let display_name = if name.trim().is_empty() {
                            "Untitled Mission Squad"
                        } else {
                            name.as_str()
                        };
                        let card_resp = interactive_card(
                            ui,
                            tokens,
                            InteractiveCardStyle::new(tokens.accent_mint)
                                .selected(is_selected)
                                .corner_radius(10)
                                .inner_margin(Margin::symmetric(11, 8)),
                            &format!("Select Mission Squad: {display_name}"),
                            |ui| {
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(display_name)
                                                .size(13.0)
                                                .strong()
                                                .color(tokens.text_primary),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let count_label = format!("{step_count} agents");
                                            badge_pill(
                                                ui,
                                                &count_label,
                                                if is_selected {
                                                    tokens.accent_mint
                                                } else {
                                                    tokens.accent_sky
                                                },
                                            );
                                        },
                                    );
                                });
                                if !desc.trim().is_empty() {
                                    ui.add_space(2.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(desc.as_str())
                                                .size(11.0)
                                                .color(tokens.text_muted),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    );
                                }
                            },
                        );
                        if templates_snapshot.is_empty() && pair_idx == 0 && col_idx == 0 {
                            claim_form_entry_focus(ui, &card_resp);
                        }
                        if card_resp.clicked() && mission.template_id != Some(*id) {
                            mission.template_id = Some(*id);
                            state.reset_step2_editors();
                            state.customize_subagents_open = false;
                            state.pr_squad_editor_open = true;
                            actions.dirty = true;
                        }
                    }
                });
                ui.add_space(4.0);
            }
        }

        // Inline editor: full PR Squad Editor when a PR-local squad is selected,
        // or quick subagent customization + fork-to-edit when a shared template is selected.
        let selected_local_idx = mission
            .template_id
            .and_then(|tid| mission.local_templates.iter().position(|t| t.id == tid));

        if let Some(local_idx) = selected_local_idx {
            let local_id = mission.local_templates[local_idx].id;

            if state.pr_squad_editor_open && consume_escape_in_workspace(ui) {
                if let Some(exp_id) = state.expanded_local_step_id.take() {
                    restore_focus_id(ui.ctx(), step_edit_btn_id(PR_SQUAD_STEP_ID_PREFIX, exp_id));
                } else {
                    state.pr_squad_editor_open = false;
                    request_focus_slot(ui.ctx(), FOCUS_SLOT_PR_SQUAD_TOGGLE);
                }
            }

            let muted_count = mission.local_templates[local_idx]
                .steps
                .iter()
                .filter(|s| mission.disabled_step_ids.contains(&s.id))
                .count();
            let toggle_text = if muted_count == 0 {
                "Edit Mission Squad".to_string()
            } else {
                format!("Edit Mission Squad ({muted_count} off)")
            };

            let mut duplicate_local_now = false;

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let toggle_resp = ui.add(
                    StyledButton::new(
                        tokens,
                        toggle_text,
                        ButtonTone::SoftAccent(tokens.accent_mint),
                    )
                    .disclosure_chevron(state.pr_squad_editor_open)
                    .font_size(11.5)
                    .strong()
                    .selected(state.pr_squad_editor_open)
                    .corner_radius(6)
                    .padding(egui::vec2(8.0, 4.0)),
                );
                claim_focus_slot(ui, &toggle_resp, FOCUS_SLOT_PR_SQUAD_TOGGLE);
                if toggle_resp.clicked() {
                    state.pr_squad_editor_open = !state.pr_squad_editor_open;
                    if state.pr_squad_editor_open {
                        request_focus_slot(ui.ctx(), FOCUS_SLOT_PR_SQUAD_NAME);
                    } else {
                        state.reset_step2_editors();
                    }
                }

                right_aligned_horizontal(ui, ("wizard_pr_squad_bar_actions", local_id), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if ui
                        .add(
                            StyledButton::new(
                                tokens,
                                "Save as Template",
                                ButtonTone::SoftAccent(tokens.accent_primary),
                            )
                            .font_size(11.0)
                            .corner_radius(6)
                            .padding(egui::vec2(8.0, 4.0)),
                        )
                        .on_hover_text("Promote this mission squad into a reusable template")
                        .clicked()
                    {
                        actions.save_local_as_template = Some(local_id);
                    }
                    if ui
                        .add(
                            StyledButton::new(tokens, "Duplicate", ButtonTone::Secondary)
                                .font_size(11.0)
                                .corner_radius(6)
                                .padding(egui::vec2(8.0, 4.0)),
                        )
                        .on_hover_text("Duplicate mission squad")
                        .clicked()
                    {
                        duplicate_local_now = true;
                    }
                });
            });

            animated_disclosure(
                ui,
                ("wizard_pr_squad_editor_disclosure", mission.id, local_id),
                state.pr_squad_editor_open,
                |ui| {
                    ui.add_space(4.0);
                    Frame::new()
                        .fill(tokens.bg_input)
                        .stroke(Stroke::new(
                            1.0,
                            color_with_alpha(tokens.accent_mint, 115),
                        ))
                        .corner_radius(CornerRadius::same(9))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());

                            ui.horizontal(|ui| {
                                right_aligned_horizontal(
                                    ui,
                                    ("wizard_pr_squad_delete_actions", local_id),
                                    |ui| {
                                        let del_resp = ui.add(
                                            StyledButton::new(
                                                tokens,
                                                "Delete Mission Squad",
                                                ButtonTone::SoftAccent(tokens.accent_coral),
                                            )
                                            .font_size(11.0)
                                            .corner_radius(6)
                                            .padding(egui::vec2(7.0, 3.0)),
                                        );
                                        claim_focus_slot(
                                            ui,
                                            &del_resp,
                                            FOCUS_SLOT_PR_SQUAD_DELETE,
                                        );
                                        if del_resp.clicked() {
                                            let squad_name = if mission.local_templates[local_idx]
                                                .name
                                                .trim()
                                                .is_empty()
                                            {
                                                "Untitled Mission Squad".to_string()
                                            } else {
                                                mission.local_templates[local_idx]
                                                    .name
                                                    .trim()
                                                    .to_string()
                                            };
                                            actions.request_delete = Some(
                                                DeleteRequest::new(
                                                    DeleteTarget::LocalSquad {
                                                        mission_id: mission.id,
                                                        template_id: local_id,
                                                    },
                                                    "Delete mission squad?",
                                                    squad_name,
                                                    "Removes this squad from this mission.",
                                                )
                                                .with_restore_focus(del_resp.id)
                                                .with_restore_focus_slot(
                                                    FOCUS_SLOT_PR_SQUAD_DELETE,
                                                ),
                                            );
                                        }
                                    },
                                );
                            });

                            ui.add_space(8.0);

                            let Mission {
                                id: mission_id,
                                local_templates,
                                disabled_step_ids,
                                ..
                            } = mission;
                            let local_id_mission = *mission_id;
                            let local_tpl = &mut local_templates[local_idx];

                            ui.columns(2, |cols| {
                                let name_lbl =
                                    optional_field_label(&mut cols[0], tokens, "Name", 11.5, true);
                                cols[0].add_space(2.0);
                                let name_resp = cols[0]
                                    .add(
                                        egui::TextEdit::singleline(&mut local_tpl.name)
                                            .hint_text("e.g. Auth Migration Squad")
                                            .desired_width(f32::INFINITY)
                                            .margin(Margin::symmetric(8, 5)),
                                    )
                                    .labelled_by(name_lbl.id);
                                enhance_standard_focus(&cols[0], &name_resp, 6, tokens);
                                claim_focus_slot(&cols[0], &name_resp, FOCUS_SLOT_PR_SQUAD_NAME);
                                if name_resp.changed() {
                                    actions.dirty = true;
                                }

                                let desc_lbl = optional_field_label(
                                    &mut cols[1],
                                    tokens,
                                    "Description",
                                    11.5,
                                    true,
                                );
                                cols[1].add_space(2.0);
                                let desc_resp = cols[1]
                                    .add(
                                        egui::TextEdit::singleline(&mut local_tpl.description)
                                            .hint_text("Short summary")
                                            .desired_width(f32::INFINITY)
                                            .margin(Margin::symmetric(8, 5)),
                                    )
                                    .labelled_by(desc_lbl.id);
                                enhance_standard_focus(&cols[1], &desc_resp, 6, tokens);
                                if desc_resp.changed() {
                                    actions.dirty = true;
                                }
                            });

                            ui.add_space(10.0);
                            ui.label(
                                RichText::new("Agents")
                                    .size(12.5)
                                    .strong()
                                    .color(tokens.text_primary),
                            );
                            ui.add_space(6.0);

                            let step_outcome = render_squad_steps_list(
                                ui,
                                tokens,
                                &mut local_tpl.steps,
                                Some(disabled_step_ids),
                                StepListState {
                                    expanded_step_id: &mut state.expanded_local_step_id,
                                    advanced_step_open: &mut state.local_step_advanced_open,
                                },
                                &StepListConfig {
                                    id_prefix: PR_SQUAD_STEP_ID_PREFIX,
                                    focus_slot_agent_name: FOCUS_SLOT_PR_SQUAD_AGENT_NAME,
                                    empty_message:
                                        "No agents in this mission squad yet. Click + Add Agent below.",
                                },
                            );
                            if step_outcome.dirty {
                                actions.dirty = true;
                            }
                            if let Some(del) = step_outcome.request_delete_step {
                                actions.request_delete = Some(
                                    DeleteRequest::new(
                                        DeleteTarget::LocalSquadStep {
                                            mission_id: local_id_mission,
                                            template_id: local_id,
                                            step_id: del.step_id,
                                        },
                                        "Delete agent?",
                                        del.step_name,
                                        "Removes this agent from the mission squad.",
                                    )
                                    .with_restore_focus(del.trigger_id),
                                );
                            }
                            if let Some(toast) = step_outcome.toast {
                                actions.toast = Some(toast);
                            }

                            ui.add_space(4.0);
                            let next_wave =
                                local_tpl.steps.iter().map(|s| s.wave).max().unwrap_or(0) + 1;
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                                if let Some((new_step, toast_msg)) = render_add_agent_buttons(
                                    ui,
                                    tokens,
                                    &blueprints_snapshot,
                                    next_wave,
                                ) {
                                    state.expanded_local_step_id = Some(new_step.id);
                                    state.local_step_advanced_open = false;
                                    request_focus_slot(ui.ctx(), FOCUS_SLOT_PR_SQUAD_AGENT_NAME);
                                    local_tpl.steps.push(new_step);
                                    actions.dirty = true;
                                    if let Some(msg) = toast_msg {
                                        actions.toast = Some((msg, tokens.accent_sky));
                                    }
                                }
                            });

                            ui.add_space(6.0);
                            if ui
                                .add(
                                    StyledButton::new(
                                        tokens,
                                        "Directive & Output",
                                        ButtonTone::Ghost,
                                    )
                                    .disclosure_chevron(state.local_squad_directive_open)
                                    .font_size(11.0)
                                    .selected(state.local_squad_directive_open)
                                    .corner_radius(6)
                                    .padding(egui::vec2(7.0, 3.0)),
                                )
                                .clicked()
                            {
                                state.local_squad_directive_open =
                                    !state.local_squad_directive_open;
                            }

                            animated_disclosure(
                                ui,
                                ("wizard_pr_squad_directive_disclosure", local_id),
                                state.local_squad_directive_open,
                                |ui| {
                                    ui.add_space(6.0);
                                    optional_field_label(ui, tokens, "Directive", 11.5, true);
                                    ui.add_space(3.0);
                                    if rich_text_editor(
                                        ui,
                                        tokens,
                                        ("wizard_pr_squad_directive", local_id),
                                        &mut local_tpl.orchestrator_system_directive,
                                        RichEditorConfig::new("Guidance for orchestrator...", 2)
                                            .with_accessible_label("Mission Squad Orchestrator Directive"),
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
                                        ("wizard_pr_squad_final_contract", local_id),
                                        &mut local_tpl.final_output_contract,
                                        RichEditorConfig::new("Expected summary format...", 2)
                                            .with_accessible_label("Mission Squad Final Output Contract"),
                                    )
                                    .changed
                                    {
                                        actions.dirty = true;
                                    }
                                },
                            );
                        });
                },
            );

            if duplicate_local_now {
                let src = mission.local_templates[local_idx].clone();
                mission.fork_template_for_pr(&src);
                state.reset_step2_editors();
                state.pr_squad_editor_open = true;
                request_focus_slot(ui.ctx(), FOCUS_SLOT_PR_SQUAD_NAME);
                actions.dirty = true;
                actions.toast = Some(("Squad duplicated".to_string(), tokens.accent_sky));
            }
        } else if let Some(tpl) = mission
            .template_id
            .and_then(|tid| templates_snapshot.iter().find(|t| t.id == tid))
        {
            if state.customize_subagents_open && consume_escape_in_workspace(ui) {
                if let Some((_, exp_step_id)) = state.expanded_step_note.take() {
                    restore_focus_id(ui.ctx(), step_note_btn_id(exp_step_id));
                } else {
                    state.customize_subagents_open = false;
                    request_focus_slot(ui.ctx(), FOCUS_SLOT_SUBAGENTS_TOGGLE);
                }
            }

            let muted_count = tpl
                .steps
                .iter()
                .filter(|s| mission.disabled_step_ids.contains(&s.id))
                .count();
            let step_custom_count = mission.customized_step_count(tpl);
            let toggle_text = match (muted_count, step_custom_count) {
                (0, 0) => "Customize for This Mission".to_string(),
                (m, 0) => format!("Customize for This Mission ({m} off)"),
                (0, c) => format!("Customize for This Mission ({c} edited)"),
                (m, c) => format!("Customize for This Mission ({m} off, {c} edited)"),
            };

            let mut fork_squad_now = false;
            let mut fork_with_step: Option<(crate::model::SubagentStep, Option<String>)> = None;

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let sub_toggle_resp = ui.add(
                    StyledButton::new(tokens, toggle_text, ButtonTone::Ghost)
                        .disclosure_chevron(state.customize_subagents_open)
                        .font_size(11.5)
                        .selected(state.customize_subagents_open)
                        .corner_radius(6)
                        .padding(egui::vec2(8.0, 4.0)),
                );
                claim_focus_slot(ui, &sub_toggle_resp, FOCUS_SLOT_SUBAGENTS_TOGGLE);
                if sub_toggle_resp.clicked() {
                    state.customize_subagents_open = !state.customize_subagents_open;
                    if state.customize_subagents_open {
                        request_focus_slot(ui.ctx(), FOCUS_SLOT_SUBAGENTS_FIRST);
                    } else {
                        state.expanded_step_note = None;
                    }
                }

                right_aligned_horizontal(ui, ("wizard_generic_tpl_actions", tpl.id), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if ui
                        .add(
                            StyledButton::new(tokens, "Edit Template", ButtonTone::Secondary)
                                .font_size(11.0)
                                .corner_radius(6)
                                .padding(egui::vec2(8.0, 4.0)),
                        )
                        .on_hover_text("Edit this shared template in Templates")
                        .clicked()
                    {
                        actions.edit_template = Some(tpl.id);
                    }
                    if ui
                        .add(
                            StyledButton::new(
                                tokens,
                                "Fork for Mission",
                                ButtonTone::SoftAccent(tokens.accent_sky),
                            )
                            .font_size(11.0)
                            .corner_radius(6)
                            .padding(egui::vec2(8.0, 4.0)),
                        )
                        .on_hover_text("Clone squad for this mission only")
                        .clicked()
                    {
                        fork_squad_now = true;
                    }
                    if ui
                        .add(
                            StyledButton::new(tokens, "Clear Squad", ButtonTone::Ghost)
                                .font_size(11.0)
                                .corner_radius(6)
                                .padding(egui::vec2(7.0, 4.0)),
                        )
                        .on_hover_text("Detach template from this mission")
                        .clicked()
                    {
                        mission.template_id = None;
                        state.customize_subagents_open = false;
                        state.expanded_step_note = None;
                        actions.dirty = true;
                    }
                });
            });

            animated_disclosure(
                ui,
                "wizard_subagents_disclosure",
                state.customize_subagents_open,
                |ui| {
                    ui.add_space(4.0);
                    Frame::new()
                        .fill(tokens.bg_input)
                        .stroke(Stroke::new(1.0, tokens.border_subtle))
                        .corner_radius(CornerRadius::same(9))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            if tpl.steps.is_empty() {
                                ui.label(
                                    RichText::new(
                                        "This template has no agents yet. Use Edit Template to add reusable agents, or add an agent for this mission below.",
                                    )
                                    .size(12.0)
                                    .color(tokens.text_secondary),
                                );
                                ui.add_space(4.0);
                            }
                            for (step_idx, step) in tpl.steps.iter().enumerate() {
                                let is_muted = mission.disabled_step_ids.contains(&step.id);
                                let has_step_custom =
                                    mission.has_step_customization(tpl.id, step);
                                let is_note_open =
                                    state.expanded_step_note == Some((tpl.id, step.id));
                                let eff_summary = format_model_effort_summary(
                                    mission.effective_step_model_name(tpl.id, step),
                                    mission.effective_step_effort(tpl.id, step),
                                );
                                let muted_t = anim_bool(
                                    ui.ctx(),
                                    egui::Id::unique(("subagent_muted_t", step.id)),
                                    is_muted,
                                    DURATION_FAST,
                                );
                                let accent = parse_hex_color(&step.accent_hex)
                                    .unwrap_or_else(|| stage_color(tokens, step.stage_kind));
                                let badge_col = blend_color(accent, tokens.text_muted, muted_t);
                                let name_col =
                                    blend_color(tokens.text_primary, tokens.text_muted, muted_t);
                                ui.horizontal(|ui| {
                                    badge_pill(ui, &step.badge_code, badge_col);
                                    ui.label(
                                        RichText::new(&step.name)
                                            .size(12.5)
                                            .strong()
                                            .color(name_col),
                                    );
                                    ui.label(
                                        RichText::new(&step.role)
                                            .size(11.5)
                                            .color(tokens.text_muted),
                                    );
                                    if let Some(summary) = &eff_summary {
                                        ui.label(
                                            RichText::new(format!("· {summary}"))
                                                .size(11.0)
                                                .color(tokens.accent_sky),
                                        );
                                    }
                                    if has_step_custom {
                                        badge_pill(ui, "Custom", tokens.accent_mint);
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let label = if is_muted { "Off" } else { "On" };
                                            let col = blend_color(
                                                tokens.accent_mint,
                                                tokens.text_muted,
                                                muted_t,
                                            );
                                            let toggle_btn = ui
                                                .add(
                                                    StyledButton::new(
                                                        tokens,
                                                        label,
                                                        ButtonTone::SoftAccent(col),
                                                    )
                                                    .font_size(11.0)
                                                    .strong()
                                                    .selected(!is_muted)
                                                    .corner_radius(12)
                                                    .min_size(egui::vec2(48.0, 22.0))
                                                    .padding(egui::vec2(8.0, 3.0)),
                                                )
                                                .on_hover_text(format!(
                                                    "{} {}",
                                                    if is_muted { "Enable" } else { "Mute" },
                                                    step.name
                                                ));
                                            if step_idx == 0 {
                                                claim_focus_slot(
                                                    ui,
                                                    &toggle_btn,
                                                    FOCUS_SLOT_SUBAGENTS_FIRST,
                                                );
                                            }
                                            if toggle_btn.clicked() {
                                                if is_muted {
                                                    mission
                                                        .disabled_step_ids
                                                        .retain(|id| *id != step.id);
                                                } else {
                                                    mission.disabled_step_ids.push(step.id);
                                                }
                                                actions.dirty = true;
                                            }

                                            let note_btn_text = if is_note_open { "Done" } else { "Edit" };
                                            let note_tone = if has_step_custom || is_note_open {
                                                ButtonTone::SoftAccent(tokens.accent_mint)
                                            } else {
                                                ButtonTone::Ghost
                                            };
                                            if ui
                                                .add(
                                                    StyledButton::new(
                                                        tokens,
                                                        note_btn_text,
                                                        note_tone,
                                                    )
                                                    .id(step_note_btn_id(step.id))
                                                    .font_size(11.0)
                                                    .selected(is_note_open)
                                                    .corner_radius(10)
                                                    .padding(egui::vec2(8.0, 3.0))
                                                    .accessible_label(format!(
                                                        "Customize {} for this mission",
                                                        step.name
                                                    )),
                                                )
                                                .on_hover_text(format!("Override {}", step.name))
                                                .clicked()
                                            {
                                                if is_note_open {
                                                    state.expanded_step_note = None;
                                                } else {
                                                    state.expanded_step_note =
                                                        Some((tpl.id, step.id));
                                                }
                                            }
                                        },
                                    );
                                });

                                animated_disclosure(
                                    ui,
                                    (
                                        "wizard_step_note_disclosure",
                                        mission.id,
                                        tpl.id,
                                        step.id,
                                    ),
                                    is_note_open,
                                    |ui| {
                                        ui.add_space(4.0);
                                        Frame::new()
                                            .fill(tokens.bg_surface_elevated)
                                            .stroke(Stroke::new(1.0, tokens.border_subtle))
                                            .corner_radius(CornerRadius::same(7))
                                            .inner_margin(Margin::symmetric(9, 7))
                                            .show(ui, |ui| {
                                                ui.set_min_width(ui.available_width());
                                                if !step.objective.trim().is_empty() {
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(format!(
                                                                "Default: {}",
                                                                step.objective.trim()
                                                            ))
                                                            .size(11.0)
                                                            .color(tokens.text_muted),
                                                        )
                                                        .wrap(),
                                                    );
                                                    ui.add_space(4.0);
                                                }

                                                // Compact PR-specific Model & Effort copy for this subagent
                                                let mut model_buf = mission
                                                    .template_customizations
                                                    .get(&tpl.id)
                                                    .and_then(|c| {
                                                        c.step_model_names.get(&step.id).cloned()
                                                    })
                                                    .unwrap_or_else(|| step.model_name.clone());
                                                let mut effort_buf = mission
                                                    .template_customizations
                                                    .get(&tpl.id)
                                                    .and_then(|c| {
                                                        c.step_efforts.get(&step.id).cloned()
                                                    })
                                                    .unwrap_or_else(|| step.effort.clone());

                                                ui.columns(2, |cols| {
                                                    cols[0].horizontal(|ui| {
                                                        let model_lbl = ui.label(
                                                            RichText::new("Model:")
                                                                .size(11.0)
                                                                .strong()
                                                                .color(tokens.text_secondary),
                                                        );
                                                        let model_resp = ui
                                                            .add(
                                                                egui::TextEdit::singleline(
                                                                    &mut model_buf,
                                                                )
                                                                .hint_text("Optional (default)")
                                                                .desired_width(
                                                                    ui.available_width().max(80.0),
                                                                )
                                                                .margin(Margin::symmetric(6, 3)),
                                                            )
                                                            .labelled_by(model_lbl.id);
                                                        enhance_standard_focus(
                                                            ui,
                                                            &model_resp,
                                                            6,
                                                            tokens,
                                                        );
                                                        if model_resp.changed() {
                                                            mission.set_step_custom_model_name(
                                                                tpl.id, step, model_buf,
                                                            );
                                                            actions.dirty = true;
                                                        }
                                                    });

                                                    cols[1].horizontal(|ui| {
                                                        let effort_lbl = ui.label(
                                                            RichText::new("Effort:")
                                                                .size(11.0)
                                                                .strong()
                                                                .color(tokens.text_secondary),
                                                        );
                                                        let effort_resp = ui
                                                            .add(
                                                                egui::TextEdit::singleline(
                                                                    &mut effort_buf,
                                                                )
                                                                .hint_text(
                                                                    "Optional (high / medium / low)",
                                                                )
                                                                .desired_width(
                                                                    ui.available_width().max(80.0),
                                                                )
                                                                .margin(Margin::symmetric(6, 3)),
                                                            )
                                                            .labelled_by(effort_lbl.id);
                                                        enhance_standard_focus(
                                                            ui,
                                                            &effort_resp,
                                                            6,
                                                            tokens,
                                                        );
                                                        if effort_resp.changed() {
                                                            mission.set_step_custom_effort(
                                                                tpl.id, step, effort_buf,
                                                            );
                                                            actions.dirty = true;
                                                        }
                                                    });
                                                });
                                                ui.add_space(3.0);

                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 5.0;
                                                    ui.label(
                                                        RichText::new("Extra instructions")
                                                            .size(11.0)
                                                            .strong()
                                                            .color(tokens.text_secondary),
                                                    );
                                                    optional_tag(ui, tokens);
                                                    if has_step_custom {
                                                        ui.with_layout(
                                                            egui::Layout::right_to_left(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                if ui
                                                                    .add(
                                                                        StyledButton::new(
                                                                            tokens,
                                                                            "Reset",
                                                                            ButtonTone::Ghost,
                                                                        )
                                                                        .font_size(10.5)
                                                                        .text_color(
                                                                            tokens.text_muted,
                                                                        )
                                                                        .selected_accent(
                                                                            tokens.accent_coral,
                                                                        )
                                                                        .corner_radius(6)
                                                                        .padding(egui::vec2(
                                                                            6.0, 2.0,
                                                                        ))
                                                                        .accessible_label(format!(
                                                                            "Clear mission customization for {}",
                                                                            step.name
                                                                        )),
                                                                    )
                                                                    .clicked()
                                                                {
                                                                    mission
                                                                        .clear_step_customization(
                                                                            tpl.id, step.id,
                                                                        );
                                                                    actions.dirty = true;
                                                                }
                                                            },
                                                        );
                                                    }
                                                });
                                                ui.add_space(3.0);
                                                let mut step_buf = mission
                                                    .template_customizations
                                                    .get(&tpl.id)
                                                    .and_then(|c| {
                                                        c.step_instructions
                                                            .get(&step.id)
                                                            .cloned()
                                                    })
                                                    .unwrap_or_default();
                                                let step_hint =
                                                    format!("Instructions for {}...", step.name);
                                                let step_acc_label = format!(
                                                    "Mission-Specific Instructions for {}",
                                                    step.name
                                                );
                                                if rich_text_editor(
                                                    ui,
                                                    tokens,
                                                    (
                                                        "wizard_step_custom_note",
                                                        mission.id,
                                                        tpl.id,
                                                        step.id,
                                                    ),
                                                    &mut step_buf,
                                                    RichEditorConfig::new(&step_hint, 2)
                                                        .with_accessible_label(&step_acc_label),
                                                )
                                                .changed
                                                {
                                                    mission.set_step_custom_instructions(
                                                        tpl.id, step.id, step_buf,
                                                    );
                                                    actions.dirty = true;
                                                }
                                            });
                                    },
                                );
                                ui.add_space(3.0);
                            }

                            ui.add_space(4.0);
                            ui.separator();
                            ui.add_space(4.0);
                            let next_wave =
                                tpl.steps.iter().map(|s| s.wave).max().unwrap_or(0) + 1;
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                                if let Some(added) = render_add_agent_buttons(
                                    ui,
                                    tokens,
                                    &blueprints_snapshot,
                                    next_wave,
                                ) {
                                    fork_with_step = Some(added);
                                }
                                ui.label(
                                    RichText::new(
                                        "Adding an agent clones this template into a mission-only squad.",
                                    )
                                    .size(11.0)
                                    .color(tokens.text_muted),
                                );
                            });
                        });
                },
            );

            if let Some((new_step, toast_msg)) = fork_with_step {
                let new_step_id = new_step.id;
                let forked_id = mission.fork_template_for_pr(tpl);
                if let Some(local_tpl) = mission.local_template_mut(forked_id) {
                    local_tpl.steps.push(new_step);
                }
                state.customize_subagents_open = false;
                state.reset_step2_editors();
                state.pr_squad_editor_open = true;
                state.expanded_local_step_id = Some(new_step_id);
                request_focus_slot(ui.ctx(), FOCUS_SLOT_PR_SQUAD_AGENT_NAME);
                actions.dirty = true;
                let msg = match toast_msg {
                    Some(m) => format!("{m} (mission squad)"),
                    None => "Added agent (mission squad)".to_string(),
                };
                actions.toast = Some((msg, tokens.accent_mint));
            } else if fork_squad_now {
                mission.fork_template_for_pr(tpl);
                state.customize_subagents_open = false;
                state.reset_step2_editors();
                state.pr_squad_editor_open = true;
                request_focus_slot(ui.ctx(), FOCUS_SLOT_PR_SQUAD_NAME);
                actions.dirty = true;
                actions.toast = Some((
                    format!("Forked '{}' for mission", tpl.name),
                    tokens.accent_mint,
                ));
            }
        }

        ui.add_space(10.0);

        // 2. Focus
        optional_field_label(ui, tokens, "Focus", 12.5, true);
        ui.add_space(5.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(7.0, 6.0);
            for chip in chips_catalog {
                let active = mission.active_chip_ids.contains(&chip.id);
                let chip_resp = pill_chip(ui, tokens, &chip.label, active, tokens.accent_primary)
                    .on_hover_text(&chip.prompt_injection);
                if chip_resp.clicked() {
                    if active {
                        mission.active_chip_ids.retain(|id| id != &chip.id);
                    } else {
                        mission.active_chip_ids.push(chip.id.clone());
                    }
                    actions.dirty = true;
                }
            }
        });

        ui.add_space(10.0);

        // 3. Requirements & Checks (plus carried-over items from previous passes)
        let checks_heading = if mission.is_follow_up_pass() || !mission.carried_checks.is_empty() {
            format!("New for Pass {}", mission.effective_pass_number())
        } else {
            "Requirements & Checks".to_string()
        };
        let checks_hint = if mission.is_follow_up_pass() {
            "Add a new requirement, follow-up check, or fix to verify for this pass..."
        } else {
            "Add a requirement, task, or check..."
        };
        render_extra_checks_section(
            ui,
            tokens,
            mission,
            state,
            actions,
            &checks_heading,
            checks_hint,
            false,
            true,
        );
        render_carried_checks_section(ui, tokens, mission, state, actions);

        ui.add_space(10.0);
        render_scope_guardrails_section(ui, tokens, mission, state, actions);

        ui.add_space(12.0);

        // Bottom navigation bar
        let lock_reason =
            step2_lock_reason(mission, &templates_snapshot, &state.new_extra_check);
        let can_continue = lock_reason.is_none();
        ui.horizontal(|ui| {
            if ui
                .add(
                    StyledButton::new(tokens, "Back", ButtonTone::Secondary)
                        .leading_icon(UiIcon::arrow_left())
                        .font_size(12.5)
                        .corner_radius(9)
                        .min_size(egui::vec2(96.0, 36.0)),
                )
                .clicked()
            {
                actions.next_step = Some(WizardStep::Step1Repo);
            }

            right_aligned_horizontal(ui, "wizard_step2_bottom_nav_actions", |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if let Some(reason) = lock_reason {
                    ui.label(
                        RichText::new(reason)
                            .size(11.5)
                            .color(tokens.accent_amber),
                    );
                }
                let mut next_resp = ui.add_enabled(
                    can_continue,
                    StyledButton::new(tokens, "Next: Prompt", ButtonTone::Primary)
                        .trailing_icon(UiIcon::arrow_right())
                        .font_size(13.0)
                        .strong()
                        .corner_radius(9)
                        .min_size(egui::vec2(150.0, 36.0)),
                );
                if let Some(reason) = lock_reason {
                    next_resp = next_resp.on_disabled_hover_text(reason);
                }
                if can_continue && next_resp.clicked() {
                    actions.next_step = Some(WizardStep::Step3Copy);
                }
            });
        });
    });
}

fn render_step2_fast_checks(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    data: &mut AppData,
    m_idx: usize,
    state: &mut WizardState,
    actions: &mut WizardActions,
) {
    let AppData {
        missions,
        templates,
        ..
    } = data;
    let mission = &mut missions[m_idx];
    let local_idx = mission.ensure_fast_local_template_idx();
    let local_id = mission.local_templates[local_idx].id;

    section_card(ui, tokens, |ui| {
        ui.add_space(2.0);
        let header_lock_reason = step2_lock_reason(mission, templates, &state.new_extra_check);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(
                RichText::new("Plan & Agents")
                    .size(18.0)
                    .family(super::theme::semibold_family())
                    .color(tokens.text_primary),
            );
            badge_pill(ui, "FAST", tokens.accent_mint);
            if header_lock_reason.is_some() {
                badge_pill(ui, "1+ REQUIRED", tokens.accent_amber);
            }
        });
        ui.add_space(3.0);
        ui.label(
            RichText::new(
                "Add at least one requirement or agent to unlock Prompt — either section is optional on its own.",
            )
            .size(12.0)
            .color(tokens.text_muted),
        );
        ui.add_space(10.0);

        // Pass control (manual Pass 1 / Pass N selector + follow-up handoff context)
        render_pass_control_section(ui, tokens, mission, actions);
        ui.add_space(10.0);

        // 1. Requirements & Checks — immediately ready to type
        let fast_checks_heading =
            if mission.is_follow_up_pass() || !mission.carried_checks.is_empty() {
                format!("New for Pass {}", mission.effective_pass_number())
            } else {
                "Requirements & Checks".to_string()
            };
        let fast_checks_hint = if mission.is_follow_up_pass() {
            "Add a new requirement, follow-up check, or fix to verify for this pass..."
        } else {
            "Add a requirement, task, or check..."
        };
        render_extra_checks_section(
            ui,
            tokens,
            mission,
            state,
            actions,
            &fast_checks_heading,
            fast_checks_hint,
            true,
            true,
        );
        render_carried_checks_section(ui, tokens, mission, state, actions);

        ui.add_space(12.0);

        // 2. Define Agents directly inside this mission (always open — zero template links)
        if state.expanded_local_step_id.is_some()
            && state.editing_extra_check_idx.is_none()
            && state.editing_carried_check_idx.is_none()
            && consume_escape_in_workspace(ui)
            && let Some(exp_id) = state.expanded_local_step_id.take()
        {
            restore_focus_id(ui.ctx(), step_edit_btn_id(PR_SQUAD_STEP_ID_PREFIX, exp_id));
        }

        optional_field_label(ui, tokens, "Agents (This Mission Only)", 12.5, true);
        ui.add_space(6.0);

        Frame::new()
            .fill(tokens.bg_input)
            .stroke(Stroke::new(
                1.0,
                color_with_alpha(tokens.accent_mint, 105),
            ))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());

                let Mission {
                    id: mission_id,
                    local_templates,
                    disabled_step_ids,
                    ..
                } = mission;
                let local_id_mission = *mission_id;
                let local_tpl = &mut local_templates[local_idx];

                let step_outcome = render_squad_steps_list(
                    ui,
                    tokens,
                    &mut local_tpl.steps,
                    Some(disabled_step_ids),
                    StepListState {
                        expanded_step_id: &mut state.expanded_local_step_id,
                        advanced_step_open: &mut state.local_step_advanced_open,
                    },
                    &StepListConfig {
                        id_prefix: PR_SQUAD_STEP_ID_PREFIX,
                        focus_slot_agent_name: FOCUS_SLOT_PR_SQUAD_AGENT_NAME,
                        empty_message: "No agents yet. Click + Add Agent below to add an agent for this mission.",
                    },
                );
                if step_outcome.dirty {
                    actions.dirty = true;
                }
                if let Some(del) = step_outcome.request_delete_step {
                    actions.request_delete = Some(
                        DeleteRequest::new(
                            DeleteTarget::LocalSquadStep {
                                mission_id: local_id_mission,
                                template_id: local_id,
                                step_id: del.step_id,
                            },
                            "Delete agent?",
                            del.step_name,
                            "Removes this agent from this mission.",
                        )
                        .with_restore_focus(del.trigger_id),
                    );
                }
                if let Some(toast) = step_outcome.toast {
                    actions.toast = Some(toast);
                }

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            StyledButton::new(tokens, "+ Add Agent", ButtonTone::Secondary)
                                .font_size(11.5)
                                .corner_radius(6)
                                .padding(egui::vec2(8.0, 4.0)),
                        )
                        .on_hover_text("Add agent for this mission")
                        .clicked()
                    {
                        let next_wave =
                            local_tpl.steps.iter().map(|s| s.wave).max().unwrap_or(0) + 1;
                        let new_step = make_fast_step(next_wave);
                        state.expanded_local_step_id = Some(new_step.id);
                        state.local_step_advanced_open = false;
                        request_focus_slot(ui.ctx(), FOCUS_SLOT_PR_SQUAD_AGENT_NAME);
                        local_tpl.steps.push(new_step);
                        actions.dirty = true;
                    }
                    if ui
                        .add(
                            StyledButton::new(tokens, "Directive & Output", ButtonTone::Ghost)
                                .disclosure_chevron(state.local_squad_directive_open)
                                .font_size(11.0)
                            .selected(state.local_squad_directive_open)
                            .corner_radius(6)
                            .padding(egui::vec2(7.0, 3.0)),
                        )
                        .clicked()
                    {
                        state.local_squad_directive_open = !state.local_squad_directive_open;
                    }
                });

                animated_disclosure(
                    ui,
                    ("wizard_fast_squad_directive_disclosure", local_id),
                    state.local_squad_directive_open,
                    |ui| {
                        ui.add_space(6.0);
                        let squad_name_lbl = optional_field_label(ui, tokens, "Name", 11.5, true);
                        ui.add_space(2.0);
                        let squad_name_resp = ui
                            .add(
                                egui::TextEdit::singleline(&mut local_tpl.name)
                                    .id_salt(("wizard_fast_squad_name", local_id))
                                    .hint_text("e.g. Hotfix Crew")
                                    .desired_width(f32::INFINITY)
                                    .margin(Margin::symmetric(8, 5)),
                            )
                            .labelled_by(squad_name_lbl.id);
                        enhance_standard_focus(ui, &squad_name_resp, 6, tokens);
                        if squad_name_resp.changed() {
                            actions.dirty = true;
                        }

                        ui.add_space(6.0);
                        optional_field_label(ui, tokens, "Directive", 11.5, true);
                        ui.add_space(3.0);
                        if rich_text_editor(
                            ui,
                            tokens,
                            ("wizard_fast_squad_directive", local_id),
                            &mut local_tpl.orchestrator_system_directive,
                            RichEditorConfig::new("Guidance for orchestrator...", 2)
                                .with_accessible_label("Fast Squad Orchestrator Directive"),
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
                            ("wizard_fast_squad_final_contract", local_id),
                            &mut local_tpl.final_output_contract,
                            RichEditorConfig::new("Expected summary format...", 2)
                                .with_accessible_label("Fast Squad Final Output Contract"),
                        )
                        .changed
                        {
                            actions.dirty = true;
                        }
                    },
                );
            });

        ui.add_space(10.0);
        render_scope_guardrails_section(ui, tokens, mission, state, actions);

        ui.add_space(12.0);

        // Bottom navigation bar
        let lock_reason = step2_lock_reason(mission, templates, &state.new_extra_check);
        let can_continue = lock_reason.is_none();
        ui.horizontal(|ui| {
            if ui
                .add(
                    StyledButton::new(tokens, "Back", ButtonTone::Secondary)
                        .leading_icon(UiIcon::arrow_left())
                        .font_size(12.5)
                        .corner_radius(9)
                        .min_size(egui::vec2(96.0, 36.0)),
                )
                .clicked()
            {
                actions.next_step = Some(WizardStep::Step1Repo);
            }

            right_aligned_horizontal(ui, "wizard_step2_fast_bottom_nav_actions", |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if let Some(reason) = lock_reason {
                    ui.label(
                        RichText::new(reason)
                            .size(11.5)
                            .color(tokens.accent_amber),
                    );
                }
                let mut next_resp = ui.add_enabled(
                    can_continue,
                    StyledButton::new(tokens, "Next: Prompt", ButtonTone::Primary)
                        .trailing_icon(UiIcon::arrow_right())
                        .font_size(13.0)
                        .strong()
                        .corner_radius(9)
                        .min_size(egui::vec2(150.0, 36.0)),
                );
                if let Some(reason) = lock_reason {
                    next_resp = next_resp.on_disabled_hover_text(reason);
                }
                if can_continue && next_resp.clicked() {
                    actions.next_step = Some(WizardStep::Step3Copy);
                }
            });
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn render_extra_checks_section(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    mission: &mut Mission,
    state: &mut WizardState,
    actions: &mut WizardActions,
    heading: &str,
    hint_text: &str,
    claim_entry_focus: bool,
    is_optional: bool,
) {
    if is_optional {
        optional_field_label(ui, tokens, heading, 12.5, true);
    } else {
        ui.label(
            RichText::new(heading)
                .size(12.5)
                .strong()
                .color(tokens.text_secondary),
        );
    }
    ui.add_space(5.0);

    if state
        .editing_extra_check_idx
        .is_some_and(|i| i >= mission.extra_checks.len())
    {
        state.editing_extra_check_idx = None;
        state.editing_extra_check_buf.clear();
    }
    if state.editing_extra_check_idx.is_some() && consume_escape_in_workspace(ui) {
        state.editing_extra_check_idx = None;
        state.editing_extra_check_buf.clear();
    }

    let total_checks = mission.extra_checks.len();
    let mut move_up_idx: Option<usize> = None;
    let mut move_down_idx: Option<usize> = None;
    let mut start_edit_idx: Option<usize> = None;
    let mut save_edit: Option<(usize, String)> = None;
    let mut cancel_edit = false;

    for (idx, check) in mission.extra_checks.iter().enumerate() {
        let is_editing = state.editing_extra_check_idx == Some(idx);
        let enter_t = if state.last_added_check_idx == Some(idx) {
            entrance_progress(
                ui.ctx(),
                egui::Id::unique(("wizard_extra_check_enter", state.extra_check_add_gen)),
                DURATION_MEDIUM,
            )
        } else {
            1.0
        };
        with_slide_fade(ui, enter_t, egui::vec2(0.0, 8.0), |ui| {
            Frame::new()
                .fill(tokens.bg_surface_elevated)
                .stroke(Stroke::new(
                    if is_editing { 1.4 } else { 1.0 },
                    if is_editing {
                        tokens.accent_primary
                    } else {
                        tokens.border_subtle
                    },
                ))
                .corner_radius(CornerRadius::same(7))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    if is_editing {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("Edit #{}", idx + 1))
                                    .size(11.5)
                                    .strong()
                                    .color(tokens.accent_primary),
                            );
                            right_aligned_horizontal(
                                ui,
                                ("wizard_extra_check_edit_hdr_actions", mission.id, idx),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 3.0;
                                    if ui
                                        .add_enabled(
                                            idx > 0,
                                            StyledButton::icon(
                                                tokens,
                                                UiIcon::arrow_up(),
                                                ButtonTone::Ghost,
                                            )
                                            .icon_size(12.0)
                                            .text_color(tokens.text_muted)
                                            .corner_radius(6)
                                            .min_size(egui::vec2(22.0, 22.0))
                                            .padding(egui::vec2(4.0, 2.0))
                                            .accessible_label(format!(
                                                "Move item {} up",
                                                idx + 1
                                            )),
                                        )
                                        .on_hover_text("Move up")
                                        .on_disabled_hover_text("First")
                                        .clicked()
                                    {
                                        move_up_idx = Some(idx);
                                    }
                                    if ui
                                        .add_enabled(
                                            idx + 1 < total_checks,
                                            StyledButton::icon(
                                                tokens,
                                                UiIcon::arrow_down(),
                                                ButtonTone::Ghost,
                                            )
                                            .icon_size(12.0)
                                            .text_color(tokens.text_muted)
                                                .corner_radius(6)
                                                .min_size(egui::vec2(22.0, 22.0))
                                                .padding(egui::vec2(4.0, 2.0))
                                                .accessible_label(format!(
                                                    "Move item {} down",
                                                    idx + 1
                                                )),
                                        )
                                        .on_hover_text("Move down")
                                        .on_disabled_hover_text("Last")
                                        .clicked()
                                    {
                                        move_down_idx = Some(idx);
                                    }
                                    let del_resp = ui
                                        .add(
                                            StyledButton::new(tokens, "×", ButtonTone::Ghost)
                                                .font_size(12.0)
                                                .text_color(tokens.text_muted)
                                                .selected_accent(tokens.accent_coral)
                                                .corner_radius(6)
                                                .min_size(egui::vec2(22.0, 22.0))
                                                .padding(egui::vec2(4.0, 2.0))
                                                .accessible_label(format!(
                                                    "Remove item {}",
                                                    idx + 1
                                                )),
                                        )
                                        .on_hover_text("Delete");
                                    if del_resp.clicked() {
                                        actions.request_delete = Some(
                                            DeleteRequest::new(
                                                DeleteTarget::ExtraCheck {
                                                    mission_id: mission.id,
                                                    index: idx,
                                                },
                                                "Delete item?",
                                                check,
                                                "Permanently removes this item.",
                                            )
                                            .with_restore_focus(del_resp.id),
                                        );
                                    }
                                },
                            );
                        });
                        ui.add_space(5.0);
                        let edit_acc_label = format!("Edit Item {}", idx + 1);
                        let edit_resp = rich_text_editor(
                            ui,
                            tokens,
                            ("wizard_edit_extra_check", mission.id),
                            &mut state.editing_extra_check_buf,
                            RichEditorConfig::new("Edit item...", 3)
                                .with_accessible_label(&edit_acc_label)
                                .with_submit_on_singleline_enter(true),
                        );
                        ui.add_space(6.0);
                        let mut clicked_save = false;
                        ui.horizontal(|ui| {
                            right_aligned_horizontal(
                                ui,
                                ("wizard_edit_extra_check_footer", mission.id),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    if ui
                                        .add(
                                            StyledButton::new(
                                                tokens,
                                                "Cancel",
                                                ButtonTone::Secondary,
                                            )
                                            .font_size(11.5)
                                            .corner_radius(6)
                                            .padding(egui::vec2(10.0, 4.0))
                                            .accessible_label("Cancel item edit"),
                                        )
                                        .clicked()
                                    {
                                        cancel_edit = true;
                                    }
                                    let can_save =
                                        !state.editing_extra_check_buf.trim().is_empty();
                                    clicked_save = ui
                                        .add_enabled(
                                            can_save,
                                            StyledButton::new(
                                                tokens,
                                                "Save",
                                                ButtonTone::Primary,
                                            )
                                            .font_size(11.5)
                                            .strong()
                                            .corner_radius(6)
                                            .padding(egui::vec2(12.0, 4.0))
                                            .accessible_label("Save item edit"),
                                        )
                                        .on_disabled_hover_text("Item cannot be empty")
                                        .clicked();
                                },
                            );
                        });
                        if edit_resp.submitted || clicked_save {
                            let updated = state.editing_extra_check_buf.trim().to_string();
                            if !updated.is_empty() {
                                save_edit = Some((idx, updated));
                            }
                        }
                    } else {
                        ui.horizontal_top(|ui| {
                            if !starts_with_structured_block(check) {
                                ui.label(
                                    RichText::new("•")
                                        .size(13.0)
                                        .strong()
                                        .color(tokens.accent_amber),
                                );
                            }
                            let content_w = (ui.available_width() - 126.0).max(150.0);
                            ui.allocate_ui_with_layout(
                                egui::vec2(content_w, 0.0),
                                egui::Layout::top_down(egui::Align::LEFT),
                                |ui| {
                                    render_rich_markdown(ui, tokens, check);
                                },
                            );
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 3.0;
                                if ui
                                    .add_enabled(
                                        idx > 0,
                                        StyledButton::icon(
                                            tokens,
                                            UiIcon::arrow_up(),
                                            ButtonTone::Ghost,
                                        )
                                        .icon_size(12.0)
                                        .text_color(tokens.text_muted)
                                        .corner_radius(6)
                                        .min_size(egui::vec2(22.0, 22.0))
                                        .padding(egui::vec2(4.0, 2.0))
                                        .accessible_label(format!(
                                            "Move item {} up",
                                            idx + 1
                                        )),
                                    )
                                    .on_hover_text("Move up")
                                    .on_disabled_hover_text("First")
                                    .clicked()
                                {
                                    move_up_idx = Some(idx);
                                }
                                if ui
                                    .add_enabled(
                                        idx + 1 < total_checks,
                                        StyledButton::icon(
                                            tokens,
                                            UiIcon::arrow_down(),
                                            ButtonTone::Ghost,
                                        )
                                        .icon_size(12.0)
                                        .text_color(tokens.text_muted)
                                            .corner_radius(6)
                                            .min_size(egui::vec2(22.0, 22.0))
                                            .padding(egui::vec2(4.0, 2.0))
                                            .accessible_label(format!(
                                                "Move item {} down",
                                                idx + 1
                                            )),
                                    )
                                    .on_hover_text("Move down")
                                    .on_disabled_hover_text("Last")
                                    .clicked()
                                {
                                    move_down_idx = Some(idx);
                                }
                                if ui
                                    .add(
                                        StyledButton::new(tokens, "Edit", ButtonTone::Ghost)
                                            .font_size(11.0)
                                            .text_color(tokens.text_muted)
                                            .selected_accent(tokens.accent_primary)
                                            .corner_radius(6)
                                            .min_size(egui::vec2(38.0, 22.0))
                                            .padding(egui::vec2(6.0, 2.0))
                                            .accessible_label(format!(
                                                "Edit item {}",
                                                idx + 1
                                            )),
                                    )
                                    .on_hover_text("Edit")
                                    .clicked()
                                {
                                    start_edit_idx = Some(idx);
                                }
                                let del_resp = ui
                                    .add(
                                        StyledButton::new(tokens, "×", ButtonTone::Ghost)
                                            .font_size(12.0)
                                            .text_color(tokens.text_muted)
                                            .selected_accent(tokens.accent_coral)
                                            .corner_radius(6)
                                            .min_size(egui::vec2(22.0, 22.0))
                                            .padding(egui::vec2(4.0, 2.0))
                                            .accessible_label(format!(
                                                "Remove item {}",
                                                idx + 1
                                            )),
                                    )
                                    .on_hover_text("Delete");
                                if del_resp.clicked() {
                                    actions.request_delete = Some(
                                        DeleteRequest::new(
                                            DeleteTarget::ExtraCheck {
                                                mission_id: mission.id,
                                                index: idx,
                                            },
                                            "Delete item?",
                                            check,
                                            "Permanently removes this item.",
                                        )
                                        .with_restore_focus(del_resp.id),
                                    );
                                }
                            });
                        });
                    }
                });
        });
        ui.add_space(3.0);
    }

    if cancel_edit {
        state.editing_extra_check_idx = None;
        state.editing_extra_check_buf.clear();
    } else if let Some((idx, updated)) = save_edit
        && idx < mission.extra_checks.len()
    {
        mission.extra_checks[idx] = updated;
        state.editing_extra_check_idx = None;
        state.editing_extra_check_buf.clear();
        actions.dirty = true;
    }
    if let Some(idx) = start_edit_idx
        && idx < mission.extra_checks.len()
    {
        state.editing_extra_check_idx = Some(idx);
        state.editing_extra_check_buf = mission.extra_checks[idx].clone();
    }
    if let Some(idx) = move_up_idx
        && idx > 0
        && idx < mission.extra_checks.len()
    {
        mission.extra_checks.swap(idx, idx - 1);
        if let Some(edit_i) = state.editing_extra_check_idx {
            if edit_i == idx {
                state.editing_extra_check_idx = Some(idx - 1);
            } else if edit_i == idx - 1 {
                state.editing_extra_check_idx = Some(idx);
            }
        }
        state.last_added_check_idx = None;
        actions.dirty = true;
    } else if let Some(idx) = move_down_idx
        && idx + 1 < mission.extra_checks.len()
    {
        mission.extra_checks.swap(idx, idx + 1);
        if let Some(edit_i) = state.editing_extra_check_idx {
            if edit_i == idx {
                state.editing_extra_check_idx = Some(idx + 1);
            } else if edit_i == idx + 1 {
                state.editing_extra_check_idx = Some(idx);
            }
        }
        state.last_added_check_idx = None;
        actions.dirty = true;
    }

    let extra_resp = rich_text_editor(
        ui,
        tokens,
        ("wizard_extra_check", mission.id),
        &mut state.new_extra_check,
        RichEditorConfig::new(hint_text, 3)
            .with_accessible_label("Add Requirement or Check")
            .with_submit_on_singleline_enter(true)
            .with_claim_entry_focus(claim_entry_focus),
    );

    ui.add_space(5.0);
    let mut clicked_add = false;
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let can_add = !state.new_extra_check.trim().is_empty();
            clicked_add = ui
                .add_enabled(
                    can_add,
                    StyledButton::new(tokens, "Add", ButtonTone::Secondary)
                        .font_size(12.0)
                        .strong()
                        .corner_radius(7)
                        .min_size(egui::vec2(68.0, 28.0)),
                )
                .on_disabled_hover_text("Type a requirement or check first")
                .clicked();
        });
    });

    if extra_resp.submitted || clicked_add {
        let text = state.new_extra_check.trim().to_string();
        if !text.is_empty() {
            mission.extra_checks.push(text);
            state.extra_check_add_gen = state.extra_check_add_gen.wrapping_add(1);
            state.last_added_check_idx = Some(mission.extra_checks.len() - 1);
            state.new_extra_check.clear();
            actions.dirty = true;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_step3_copy(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    data: &mut AppData,
    m_idx: usize,
    output_tab: &mut OutputTab,
    compiled: Option<&CompiledMission>,
    state: &mut WizardState,
    actions: &mut WizardActions,
) {
    let is_fast = data.missions[m_idx].is_fast_mode();
    let resolved_repo_name = data.missions[m_idx]
        .resolve_repo(&data.repos)
        .map(|r| r.name.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let repo_name = resolved_repo_name
        .clone()
        .unwrap_or_else(|| "No repo".to_string());
    let tpl_opt = data.missions[m_idx].resolve_template(&data.templates);
    let is_local_tpl = tpl_opt
        .is_some_and(|tpl| data.missions[m_idx].is_local_template(tpl.id));
    let tpl_name_opt = tpl_opt
        .map(|t| t.name.trim().to_string())
        .filter(|s| !s.is_empty());
    let active_fast_agent_count = if is_fast {
        tpl_opt
            .map(|tpl| {
                tpl.steps
                    .iter()
                    .filter(|s| !data.missions[m_idx].disabled_step_ids.contains(&s.id))
                    .count()
            })
            .unwrap_or(0)
    } else {
        0
    };
    let tpl_custom_badge = if is_local_tpl {
        None
    } else {
        tpl_opt.and_then(|tpl| match data.missions[m_idx].customized_step_count(tpl) {
            0 => None,
            1 => Some("1 custom".to_string()),
            n => Some(format!("{n} custom")),
        })
    };

    let mission = &mut data.missions[m_idx];

    section_card(ui, tokens, |ui| {
        ui.add_space(2.0);
        ui.label(
            RichText::new("Prompt")
                .size(18.0)
                .family(super::theme::semibold_family())
                .color(tokens.text_primary),
        );
        ui.add_space(8.0);

        // Crisp summary strip of linked context pills
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            if is_fast {
                badge_pill(ui, "Fast", tokens.accent_mint);
                if let Some(name) = &resolved_repo_name {
                    badge_pill(ui, name, tokens.accent_primary);
                }
                if let Some(name) = &tpl_name_opt {
                    badge_pill(ui, name, tokens.accent_amber);
                }
                if active_fast_agent_count > 0 {
                    let label = if active_fast_agent_count == 1 {
                        "1 agent".to_string()
                    } else {
                        format!("{active_fast_agent_count} agents")
                    };
                    badge_pill(ui, &label, tokens.accent_sky);
                }
            } else {
                badge_pill(ui, &repo_name, tokens.accent_primary);
                if let Some(name) = &tpl_name_opt {
                    badge_pill(ui, name, tokens.accent_amber);
                }
                if is_local_tpl {
                    badge_pill(ui, "Mission-Only", tokens.accent_mint);
                } else if let Some(custom_lbl) = &tpl_custom_badge {
                    badge_pill(ui, custom_lbl, tokens.accent_mint);
                }
                if !mission.active_chip_ids.is_empty() {
                    badge_pill(
                        ui,
                        &format!("{} focus", mission.active_chip_ids.len()),
                        tokens.accent_sky,
                    );
                }
            }
            if !mission.extra_checks.is_empty() {
                let n = mission.extra_checks.len();
                let label = if n == 1 {
                    "1 requirement".to_string()
                } else {
                    format!("{n} requirements")
                };
                badge_pill(ui, &label, tokens.accent_mint);
            }
        });

        ui.add_space(14.0);

        // Autonomy (Clean 3-pill selector)
        ui.label(
            RichText::new("Autonomy")
                .size(12.5)
                .strong()
                .color(tokens.text_secondary),
        );
        ui.add_space(6.0);

        let mut autonomy_items = Vec::with_capacity(3);
        ui.columns(3, |cols| {
            let options = [
                (
                    AutonomyLevel::Autonomous,
                    "Autonomous",
                    "Agent decides",
                    tokens.accent_mint,
                ),
                (
                    AutonomyLevel::Guided,
                    "Guided",
                    "Adaptable playbook",
                    tokens.accent_sky,
                ),
                (
                    AutonomyLevel::Strict,
                    "Strict",
                    "Follow every step",
                    tokens.accent_amber,
                ),
            ];
            for (idx, (level, title, sub, accent)) in options.into_iter().enumerate() {
                let ui = &mut cols[idx];
                let active = mission.autonomy == level;
                let resp = interactive_card_labelled_by(
                    ui,
                    tokens,
                    InteractiveCardStyle::new(accent)
                        .selected(active)
                        .corner_radius(9)
                        .inner_margin(Margin::symmetric(10, 8)),
                    |ui| {
                        let title_id = ui
                            .add(
                                egui::Label::new(
                                    RichText::new(title).size(13.0).strong().color(if active {
                                        tokens.text_primary
                                    } else {
                                        tokens.text_secondary
                                    }),
                                )
                                .selectable(false),
                            )
                            .id;
                        ui.add(
                            egui::Label::new(
                                RichText::new(sub).size(11.0).color(tokens.text_muted),
                            )
                            .selectable(false),
                        );
                        title_id
                    },
                );
                if idx == 0 {
                    claim_form_entry_focus(ui, &resp);
                }
                autonomy_items.push((resp.id, resp.enabled()));
                if resp.clicked() && mission.autonomy != level {
                    mission.autonomy = level;
                    actions.dirty = true;
                }
            }
        });
        handle_horizontal_group_arrows(ui, &autonomy_items);

        ui.add_space(10.0);

        // Prompt Mode + Dispatch Style compact inline bar + report-back opt-in
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
            Frame::new()
                .fill(tokens.bg_input)
                .stroke(Stroke::new(1.0, tokens.border_subtle))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::same(3))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                        let pill_fill_slot = ui.painter().add(Shape::Noop);
                        let pill_stroke_slot = ui.painter().add(Shape::Noop);
                        let mut active_tab_rect = None;
                        let modes = [
                            (OutputTab::OneLiner, "Short"),
                            (OutputTab::FullPrompt, "Full"),
                            (OutputTab::MissionMarkdown, ".md File"),
                        ];
                        let mut mode_items = Vec::with_capacity(modes.len());
                        for (tab, label) in modes {
                            let active = *output_tab == tab;
                            let tab_resp = ui.add(
                                StyledButton::new(tokens, label, ButtonTone::Ghost)
                                    .font_size(11.5)
                                    .selected(active)
                                    .managed_selected_bg(true)
                                    .corner_radius(6)
                                    .padding(egui::vec2(10.0, 5.0)),
                            );
                            if active {
                                active_tab_rect = Some(tab_resp.rect);
                            }
                            mode_items.push((tab_resp.id, tab_resp.enabled()));
                            if tab_resp.clicked() {
                                *output_tab = tab;
                            }
                        }
                        if let Some(target_rect) = active_tab_rect {
                            let gliding = anim_rect(
                                ui.ctx(),
                                egui::Id::unique("wizard_output_tab_pill"),
                                target_rect,
                                DURATION_FAST,
                            );
                            let radius = CornerRadius::same(6);
                            ui.painter().set(
                                pill_fill_slot,
                                Shape::rect_filled(gliding, radius, tokens.bg_surface_elevated),
                            );
                            ui.painter().set(
                                pill_stroke_slot,
                                Shape::rect_stroke(
                                    gliding,
                                    radius,
                                    Stroke::new(1.0, color_with_alpha(tokens.accent_primary, 150)),
                                    StrokeKind::Inside,
                                ),
                            );
                        }
                        handle_horizontal_group_arrows(ui, &mode_items);
                    });
                });

            Frame::new()
                .fill(tokens.bg_input)
                .stroke(Stroke::new(1.0, tokens.border_subtle))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::same(3))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(3.0, 4.0);
                        let mut style_items = Vec::with_capacity(3);
                        for style in DispatchStyle::all() {
                            let active = mission.dispatch_style == *style;
                            let resp = ui
                                .add(
                                    StyledButton::new(tokens, style.label(), ButtonTone::Ghost)
                                        .font_size(11.0)
                                        .selected(active)
                                        .corner_radius(6)
                                        .padding(egui::vec2(8.0, 5.0)),
                                )
                                .on_hover_text(style.description());
                            style_items.push((resp.id, resp.enabled()));
                            if resp.clicked() && !active {
                                mission.dispatch_style = *style;
                                actions.dirty = true;
                            }
                        }
                        handle_horizontal_group_arrows(ui, &style_items);
                    });
                });
        });

        ui.add_space(10.0);

        // Clean Read-Only Monospace Preview Box (~210px tall) with subtle tab switch crossfade
        let tab_key = match output_tab {
            OutputTab::OneLiner => 0u64,
            OutputTab::FullPrompt => 1u64,
            OutputTab::MissionMarkdown => 2u64,
        };
        let preview_t = transition_progress(
            ui.ctx(),
            egui::Id::unique("wizard_preview_tab_fade"),
            tab_key,
            DURATION_FAST,
        );
        if let Some(c) = compiled {
            Frame::new()
                .fill(tokens.bg_input)
                .stroke(Stroke::new(1.0, tokens.border_subtle))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    with_slide_fade(ui, preview_t, egui::vec2(0.0, 5.0), |ui| {
                        ScrollArea::vertical()
                            .id_salt("wizard_step4_preview_scroll")
                            .max_height(185.0)
                            .min_scrolled_height(145.0)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let mut preview_str: &str = match output_tab {
                                    OutputTab::OneLiner => &c.one_liner,
                                    OutputTab::FullPrompt => &c.full_prompt,
                                    OutputTab::MissionMarkdown => &c.mission_md,
                                };
                                let preview_resp = ui.add(
                                    egui::TextEdit::multiline(&mut preview_str)
                                        .font(egui::TextStyle::Monospace)
                                        .desired_width(f32::INFINITY)
                                        .frame(Frame::NONE),
                                );
                                enhance_standard_focus(ui, &preview_resp, 6, tokens);
                            });
                    });
                });

            ui.add_space(12.0);

            // BIG Primary Electric Violet CTA Button (42px tall!)
            let cta_label = format!("Copy Prompt  ({})", shortcut_label("Enter"));
            let cta_resp = ui.add(
                StyledButton::new(tokens, cta_label, ButtonTone::Primary)
                    .font_size(14.0)
                    .strong()
                    .corner_radius(10)
                    .min_size(egui::vec2(ui.available_width(), 42.0)),
            );
            if cta_resp.clicked() {
                actions.copy_prompt_and_write = Some(cta_resp.rect.center());
            }

            ui.add_space(8.0);

            // Secondary subtle row right below
            let displayed_path = mission
                .last_mission_file
                .as_deref()
                .unwrap_or(&c.mission_file_path);

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                let full_resp = ui
                    .add(
                        StyledButton::new(tokens, "Copy Full", ButtonTone::Secondary)
                            .font_size(11.5)
                            .corner_radius(7),
                    )
                    .on_hover_text(format!("Copy full prompt (Shift+{})", shortcut_label("Enter")));
                if full_resp.clicked() {
                    actions.copy_full_prompt = Some(full_resp.rect.center());
                }

                if ui
                    .add(
                        StyledButton::new(tokens, "Copy Path", ButtonTone::Secondary)
                            .font_size(11.5)
                            .corner_radius(7),
                    )
                    .on_hover_text(displayed_path.display().to_string())
                    .clicked()
                {
                    actions.copy_file_path = true;
                }

                let report_cb = ui
                    .checkbox(
                        &mut mission.include_report_instructions,
                        "Include report-back CLI",
                    )
                    .on_hover_text(
                        "Adds a `shipdeck report` command at the end of the brief so the agent can send structured verdicts & findings back.",
                    );
                enhance_checkbox_focus(ui, &report_cb, tokens);
                if report_cb.changed() {
                    actions.dirty = true;
                }
            });
        }
    });

    // Agent Reports card (shown when a mission has attached reports)
    let mission_id = data.missions[m_idx].id;
    let has_repo_for_lesson = data.missions[m_idx].resolve_repo(&data.repos).is_some();
    if !data.missions[m_idx].reports.is_empty() {
        ui.add_space(10.0);
        let reports_t = transition_progress(
            ui.ctx(),
            egui::Id::unique(("wizard_agent_reports_enter", mission_id)),
            data.missions[m_idx].reports.len() as u64,
            DURATION_MEDIUM,
        );
        with_slide_fade(ui, reports_t, egui::vec2(0.0, 10.0), |ui| {
            render_agent_reports_card(
                ui,
                tokens,
                mission_id,
                &data.missions[m_idx].reports,
                actions,
            );
        });
    }

    ui.add_space(10.0);

    // Bottom Completion Card (with collapsible Log Report & Save Lesson tools so Mark Done stays above the fold)
    let is_done = data.missions[m_idx].status == MissionStatus::Done;
    section_card(ui, tokens, |ui| {
        ui.horizontal(|ui| {
            if ui
                .add(
                    StyledButton::new(tokens, "Back", ButtonTone::Secondary)
                        .leading_icon(UiIcon::arrow_left())
                        .font_size(12.5)
                        .corner_radius(9)
                        .min_size(egui::vec2(92.0, 36.0)),
                )
                .clicked()
            {
                actions.next_step = Some(WizardStep::Step2Checks);
            }

            if ui
                .add(
                    StyledButton::new(tokens, "+ Log Report", ButtonTone::Ghost)
                        .disclosure_chevron(state.add_report_open)
                        .font_size(11.5)
                        .selected(state.add_report_open)
                        .corner_radius(7)
                        .padding(egui::vec2(8.0, 6.0)),
                )
                .clicked()
            {
                state.add_report_open = !state.add_report_open;
            }

            if has_repo_for_lesson
                && ui
                    .add(
                        StyledButton::new(tokens, "+ Save Lesson", ButtonTone::Ghost)
                            .disclosure_chevron(state.save_lesson_open)
                            .font_size(11.5)
                            .selected(state.save_lesson_open)
                            .corner_radius(7)
                            .padding(egui::vec2(8.0, 6.0)),
                    )
                    .clicked()
            {
                state.save_lesson_open = !state.save_lesson_open;
            }

            right_aligned_horizontal(ui, "wizard_step3_completion_actions", |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;

                let next_pass_num = data.missions[m_idx]
                    .effective_pass_number()
                    .saturating_add(1);
                if ui
                    .add(
                        StyledButton::new(
                            tokens,
                            format!("+ Pass {next_pass_num}"),
                            ButtonTone::SoftAccent(tokens.accent_primary),
                        )
                        .font_size(12.5)
                        .strong()
                        .corner_radius(9)
                        .min_size(egui::vec2(96.0, 36.0))
                        .accessible_label(format!("Start Pass {next_pass_num}")),
                    )
                    .on_hover_text(
                        "Finish this pass and start the next pass grouped under this mission, carrying over all requirements",
                    )
                    .clicked()
                {
                    actions.start_next_pass = Some(mission_id);
                }

                let done_label = if is_done {
                    "Reopen".to_string()
                } else {
                    format!("Mark Done  ({})", shortcut_label("D"))
                };
                let done_btn = if is_done {
                    StyledButton::new(tokens, done_label, ButtonTone::Secondary)
                        .font_size(13.0)
                        .strong()
                        .text_color(tokens.text_primary)
                        .corner_radius(9)
                        .min_size(egui::vec2(140.0, 36.0))
                } else {
                    StyledButton::new(
                        tokens,
                        done_label,
                        ButtonTone::SoftAccent(tokens.accent_mint),
                    )
                    .font_size(13.0)
                    .strong()
                    .selected(true)
                    .corner_radius(9)
                    .min_size(egui::vec2(160.0, 36.0))
                };
                let done_resp = ui.add(done_btn);
                if done_resp.clicked() {
                    actions.toggle_done = Some(done_resp.rect.center());
                }

                if is_done
                    && ui
                        .add(
                            StyledButton::new(tokens, "+ Next Mission", ButtonTone::Primary)
                                .font_size(12.5)
                                .strong()
                                .corner_radius(9)
                                .min_size(egui::vec2(110.0, 36.0)),
                        )
                        .clicked()
                {
                    actions.start_next_pr = true;
                }
            });
        });

        if has_repo_for_lesson {
            animated_disclosure(
                ui,
                ("wizard_save_lesson_disclosure", mission_id),
                state.save_lesson_open,
                |ui| {
                    ui.add_space(10.0);
                    let lesson_lbl =
                        optional_field_label(ui, tokens, "Save Lesson to Repo", 11.5, false);
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let lesson_resp = ui
                            .add(
                                egui::TextEdit::singleline(&mut state.lesson_draft)
                                    .id_salt(("wizard_repo_lesson", mission_id))
                                    .hint_text("Turn an agent mistake into a permanent repo rule...")
                                    .desired_width((ui.available_width() - 96.0).max(180.0))
                                    .margin(Margin::symmetric(8, 5)),
                            )
                            .labelled_by(lesson_lbl.id);
                        enhance_standard_focus(ui, &lesson_resp, 6, tokens);
                        let enter_lesson = lesson_resp.lost_focus()
                            && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        let can_save = !state.lesson_draft.trim().is_empty();
                        let save_clicked = ui
                            .add_enabled(
                                can_save,
                                StyledButton::new(tokens, "Save Rule", ButtonTone::Secondary)
                                    .font_size(11.5)
                                    .corner_radius(7)
                                    .min_size(egui::vec2(86.0, 28.0)),
                            )
                            .clicked();
                        if (save_clicked || enter_lesson) && can_save {
                            actions.save_repo_lesson =
                                Some((mission_id, state.lesson_draft.trim().to_string()));
                            state.lesson_draft.clear();
                            state.save_lesson_open = false;
                        }
                    });
                },
            );
        }

        render_log_report_body(ui, tokens, &mut data.missions[m_idx], state, actions);
    });
}

fn render_pass_control_section(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    mission: &mut Mission,
    actions: &mut WizardActions,
) {
    let pass_num = mission.effective_pass_number();
    let is_follow_up = mission.is_follow_up_pass();
    let show_follow_up_box = is_follow_up
        || !mission.pass_handoff_note.trim().is_empty()
        || !mission.since_ref.trim().is_empty()
        || !mission.carried_notes.is_empty();

    Frame::new()
        .fill(if is_follow_up {
            blend_color(
                tokens.bg_surface_elevated,
                tokens.accent_primary,
                if tokens.is_dark { 0.12 } else { 0.06 },
            )
        } else {
            tokens.bg_surface_elevated
        })
        .stroke(Stroke::new(
            1.0,
            if is_follow_up {
                color_with_alpha(
                    tokens.accent_primary,
                    if tokens.is_dark { 130 } else { 110 },
                )
            } else {
                tokens.border_subtle
            },
        ))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                ui.label(
                    RichText::new("Pass")
                        .size(12.0)
                        .strong()
                        .color(tokens.text_secondary),
                );
                if ui
                    .add_enabled(
                        pass_num > 1,
                        StyledButton::new(tokens, "−", ButtonTone::Secondary)
                            .font_size(12.0)
                            .strong()
                            .corner_radius(6)
                            .min_size(egui::vec2(24.0, 22.0))
                            .padding(egui::vec2(4.0, 1.0))
                            .accessible_label("Decrease pass number"),
                    )
                    .on_hover_text("Decrease pass number")
                    .on_disabled_hover_text("Already on Pass 1")
                    .clicked()
                {
                    mission.pass_number = pass_num.saturating_sub(1).max(1);
                    actions.dirty = true;
                }

                let pill_col = if is_follow_up {
                    tokens.accent_primary
                } else {
                    tokens.text_secondary
                };
                Frame::new()
                    .fill(if is_follow_up {
                        color_with_alpha(
                            tokens.accent_primary,
                            if tokens.is_dark { 40 } else { 26 },
                        )
                    } else {
                        tokens.bg_input
                    })
                    .stroke(Stroke::new(
                        1.0,
                        if is_follow_up {
                            color_with_alpha(tokens.accent_primary, 150)
                        } else {
                            tokens.border_subtle
                        },
                    ))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(8, 2))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("Pass {pass_num}"))
                                .size(11.5)
                                .strong()
                                .color(if is_follow_up {
                                    pill_col
                                } else {
                                    tokens.text_primary
                                }),
                        );
                    });

                if ui
                    .add(
                        StyledButton::new(tokens, "+", ButtonTone::Secondary)
                            .font_size(12.0)
                            .strong()
                            .corner_radius(6)
                            .min_size(egui::vec2(24.0, 22.0))
                            .padding(egui::vec2(4.0, 1.0))
                            .accessible_label("Increase pass number"),
                    )
                    .on_hover_text("Mark as a follow-up pass (Pass 2, Pass 3, ...)")
                    .clicked()
                {
                    mission.pass_number = pass_num.saturating_add(1);
                    actions.dirty = true;
                }

                if is_follow_up {
                    badge_pill(ui, "FOLLOW-UP", tokens.accent_primary);
                    ui.label(
                        RichText::new(
                            "Agent knows this is an iterative pass, not a fresh Pass 1.",
                        )
                        .size(11.0)
                        .color(tokens.text_muted),
                    );
                } else {
                    ui.label(
                        RichText::new(
                            "First pass — bump to Pass 2+ manually if continuing prior work.",
                        )
                        .size(11.0)
                        .color(tokens.text_muted),
                    );
                }
            });

            if show_follow_up_box {
                ui.add_space(8.0);
                ui.columns(2, |cols| {
                    let handoff_lbl = optional_field_label(
                        &mut cols[0],
                        tokens,
                        "What changed since previous pass",
                        11.0,
                        false,
                    );
                    cols[0].add_space(2.0);
                    let handoff_resp = cols[0]
                        .add(
                            egui::TextEdit::singleline(&mut mission.pass_handoff_note)
                                .id_salt(("wizard_pass_handoff", mission.id))
                                .hint_text("e.g. Author addressed retry lock & updated tests")
                                .desired_width(f32::INFINITY)
                                .margin(Margin::symmetric(8, 5)),
                        )
                        .labelled_by(handoff_lbl.id);
                    enhance_standard_focus(&cols[0], &handoff_resp, 6, tokens);
                    if handoff_resp.changed() {
                        actions.dirty = true;
                    }

                    let since_lbl = optional_field_label(
                        &mut cols[1],
                        tokens,
                        "Incremental diff ref (git)",
                        11.0,
                        false,
                    );
                    cols[1].add_space(2.0);
                    let since_resp = cols[1]
                        .add(
                            egui::TextEdit::singleline(&mut mission.since_ref)
                                .id_salt(("wizard_pass_since_ref", mission.id))
                                .hint_text("e.g. a1b2c3d or HEAD~2")
                                .desired_width(f32::INFINITY)
                                .margin(Margin::symmetric(8, 5)),
                        )
                        .labelled_by(since_lbl.id);
                    enhance_standard_focus(&cols[1], &since_resp, 6, tokens);
                    if since_resp.changed() {
                        actions.dirty = true;
                    }
                });

                if !mission.carried_notes.is_empty() {
                    ui.add_space(7.0);
                    ui.label(
                        RichText::new("Notes from Previous Pass(es)")
                            .size(11.0)
                            .strong()
                            .color(tokens.text_secondary),
                    );
                    ui.add_space(3.0);
                    let mut remove_note_idx = None;
                    for (idx, note) in mission.carried_notes.iter().enumerate() {
                        Frame::new()
                            .fill(tokens.bg_input)
                            .stroke(Stroke::new(0.8, tokens.border_subtle))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(Margin::symmetric(8, 4))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal_top(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    badge_pill(
                                        ui,
                                        &format!("Pass {}", note.from_pass.max(1)),
                                        tokens.accent_sky,
                                    );
                                    let text_w = (ui.available_width() - 32.0).max(120.0);
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(text_w, 0.0),
                                        egui::Layout::top_down(egui::Align::LEFT),
                                        |ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(note.text.trim())
                                                        .size(11.5)
                                                        .color(tokens.text_secondary),
                                                )
                                                .wrap(),
                                            );
                                        },
                                    );
                                    if ui
                                        .add(
                                            StyledButton::new(tokens, "×", ButtonTone::Ghost)
                                                .font_size(11.5)
                                                .text_color(tokens.text_muted)
                                                .selected_accent(tokens.accent_coral)
                                                .corner_radius(5)
                                                .min_size(egui::vec2(20.0, 20.0))
                                                .padding(egui::vec2(3.0, 1.0))
                                                .accessible_label(format!(
                                                    "Remove previous pass note {}",
                                                    idx + 1
                                                )),
                                        )
                                        .on_hover_text("Remove carried note")
                                        .clicked()
                                    {
                                        remove_note_idx = Some(idx);
                                    }
                                });
                            });
                        ui.add_space(3.0);
                    }
                    if let Some(idx) = remove_note_idx {
                        mission.carried_notes.remove(idx);
                        actions.dirty = true;
                    }
                }
            }
        });
}

fn render_carried_checks_section(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    mission: &mut Mission,
    state: &mut WizardState,
    actions: &mut WizardActions,
) {
    if mission.carried_checks.is_empty() {
        return;
    }

    if state
        .editing_carried_check_idx
        .is_some_and(|i| i >= mission.carried_checks.len())
    {
        state.editing_carried_check_idx = None;
        state.editing_carried_check_buf.clear();
    }
    if state.editing_carried_check_idx.is_some() && consume_escape_in_workspace(ui) {
        state.editing_carried_check_idx = None;
        state.editing_carried_check_buf.clear();
    }

    ui.add_space(10.0);
    let active_count = mission.active_carried_check_count();
    let settled_count = mission.settled_carried_check_count();

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
        ui.label(
            RichText::new("Carried Over from Previous Pass(es)")
                .size(12.5)
                .strong()
                .color(tokens.text_secondary),
        );
        if active_count > 0 {
            badge_pill(
                ui,
                &format!("{active_count} standing"),
                tokens.accent_sky,
            );
        }
        if settled_count > 0 {
            badge_pill(
                ui,
                &format!("{settled_count} settled"),
                tokens.accent_mint,
            );
        }
    });
    ui.add_space(2.0);
    ui.label(
        RichText::new(
            "Click a status badge to cycle Stands → Verify Fix → Settled, or remove items that no longer apply.",
        )
        .size(11.0)
        .color(tokens.text_muted),
    );
    ui.add_space(5.0);

    let mut cycle_idx: Option<usize> = None;
    let mut start_edit_idx: Option<usize> = None;
    let mut save_edit: Option<(usize, String)> = None;
    let mut cancel_edit = false;

    for (idx, item) in mission.carried_checks.iter().enumerate() {
        let is_editing = state.editing_carried_check_idx == Some(idx);
        let disp_accent = match item.disposition {
            CarriedDisposition::StillStands => tokens.accent_sky,
            CarriedDisposition::VerifyFix => tokens.accent_amber,
            CarriedDisposition::Settled => tokens.accent_mint,
        };
        let is_settled = !item.disposition.is_active();

        Frame::new()
            .fill(if is_settled && !is_editing {
                tokens.bg_input
            } else {
                tokens.bg_surface_elevated
            })
            .stroke(Stroke::new(
                if is_editing { 1.4 } else { 1.0 },
                if is_editing {
                    tokens.accent_primary
                } else if is_settled {
                    color_with_alpha(tokens.border_subtle, 170)
                } else {
                    tokens.border_subtle
                },
            ))
            .corner_radius(CornerRadius::same(7))
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                if is_editing {
                    ui.horizontal(|ui| {
                        badge_pill(
                            ui,
                            &format!("Pass {}", item.from_pass.max(1)),
                            tokens.accent_primary,
                        );
                        ui.label(
                            RichText::new(format!("Edit carried #{}", idx + 1))
                                .size(11.5)
                                .strong()
                                .color(tokens.accent_primary),
                        );
                    });
                    ui.add_space(5.0);
                    let edit_acc_label = format!("Edit Carried Item {}", idx + 1);
                    let edit_resp = rich_text_editor(
                        ui,
                        tokens,
                        ("wizard_edit_carried_check", mission.id),
                        &mut state.editing_carried_check_buf,
                        RichEditorConfig::new("Edit carried requirement...", 3)
                            .with_accessible_label(&edit_acc_label)
                            .with_submit_on_singleline_enter(true),
                    );
                    ui.add_space(6.0);
                    let mut clicked_save = false;
                    ui.horizontal(|ui| {
                        right_aligned_horizontal(
                            ui,
                            ("wizard_edit_carried_footer", mission.id, idx),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                if ui
                                    .add(
                                        StyledButton::new(tokens, "Cancel", ButtonTone::Secondary)
                                            .font_size(11.5)
                                            .corner_radius(6)
                                            .padding(egui::vec2(10.0, 4.0))
                                            .accessible_label("Cancel carried item edit"),
                                    )
                                    .clicked()
                                {
                                    cancel_edit = true;
                                }
                                let can_save =
                                    !state.editing_carried_check_buf.trim().is_empty();
                                clicked_save = ui
                                    .add_enabled(
                                        can_save,
                                        StyledButton::new(tokens, "Save", ButtonTone::Primary)
                                            .font_size(11.5)
                                            .strong()
                                            .corner_radius(6)
                                            .padding(egui::vec2(12.0, 4.0))
                                            .accessible_label("Save carried item edit"),
                                    )
                                    .on_disabled_hover_text("Item cannot be empty")
                                    .clicked();
                            },
                        );
                    });
                    if edit_resp.submitted || clicked_save {
                        let updated = state.editing_carried_check_buf.trim().to_string();
                        if !updated.is_empty() {
                            save_edit = Some((idx, updated));
                        }
                    }
                } else {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        badge_pill(
                            ui,
                            &format!("Pass {}", item.from_pass.max(1)),
                            tokens.accent_primary,
                        );
                        if ui
                            .add(
                                StyledButton::new(
                                    tokens,
                                    item.disposition.short_badge(),
                                    ButtonTone::SoftAccent(disp_accent),
                                )
                                .font_size(10.5)
                                .strong()
                                .selected(!is_settled)
                                .corner_radius(6)
                                .padding(egui::vec2(7.0, 2.0))
                                .accessible_label(format!(
                                    "Cycle status for carried item {}: {}",
                                    idx + 1,
                                    item.disposition.label()
                                )),
                            )
                            .on_hover_text(format!(
                                "{} (click to switch)",
                                item.disposition.description()
                            ))
                            .clicked()
                        {
                            cycle_idx = Some(idx);
                        }

                        let content_w = (ui.available_width() - 72.0).max(120.0);
                        ui.allocate_ui_with_layout(
                            egui::vec2(content_w, 0.0),
                            egui::Layout::top_down(egui::Align::LEFT),
                            |ui| {
                                if is_settled {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(item.text.trim())
                                                .size(12.0)
                                                .strikethrough()
                                                .color(tokens.text_muted),
                                        )
                                        .wrap(),
                                    );
                                } else {
                                    render_rich_markdown(ui, tokens, &item.text);
                                }
                            },
                        );

                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 3.0;
                            if ui
                                .add(
                                    StyledButton::new(tokens, "Edit", ButtonTone::Ghost)
                                        .font_size(11.0)
                                        .text_color(tokens.text_muted)
                                        .selected_accent(tokens.accent_primary)
                                        .corner_radius(6)
                                        .min_size(egui::vec2(38.0, 22.0))
                                        .padding(egui::vec2(6.0, 2.0))
                                        .accessible_label(format!(
                                            "Edit carried item {}",
                                            idx + 1
                                        )),
                                )
                                .on_hover_text("Edit")
                                .clicked()
                            {
                                start_edit_idx = Some(idx);
                            }
                            let del_resp = ui
                                .add(
                                    StyledButton::new(tokens, "×", ButtonTone::Ghost)
                                        .font_size(12.0)
                                        .text_color(tokens.text_muted)
                                        .selected_accent(tokens.accent_coral)
                                        .corner_radius(6)
                                        .min_size(egui::vec2(22.0, 22.0))
                                        .padding(egui::vec2(4.0, 2.0))
                                        .accessible_label(format!(
                                            "Remove carried item {}",
                                            idx + 1
                                        )),
                                )
                                .on_hover_text("Remove from this pass");
                            if del_resp.clicked() {
                                actions.request_delete = Some(
                                    DeleteRequest::new(
                                        DeleteTarget::CarriedCheck {
                                            mission_id: mission.id,
                                            index: idx,
                                        },
                                        "Remove carried item?",
                                        &item.text,
                                        "Removes this carried-over requirement from this pass (earlier passes remain intact).",
                                    )
                                    .with_restore_focus(del_resp.id),
                                );
                            }
                        });
                    });
                }
            });
        ui.add_space(3.0);
    }

    if let Some(idx) = cycle_idx
        && idx < mission.carried_checks.len()
    {
        let next = mission.carried_checks[idx].disposition.next();
        mission.carried_checks[idx].disposition = next;
        actions.dirty = true;
    }
    if cancel_edit {
        state.editing_carried_check_idx = None;
        state.editing_carried_check_buf.clear();
    } else if let Some((idx, updated)) = save_edit
        && idx < mission.carried_checks.len()
    {
        mission.carried_checks[idx].text = updated;
        state.editing_carried_check_idx = None;
        state.editing_carried_check_buf.clear();
        actions.dirty = true;
    }
    if let Some(idx) = start_edit_idx
        && idx < mission.carried_checks.len()
    {
        state.editing_carried_check_idx = Some(idx);
        state.editing_carried_check_buf = mission.carried_checks[idx].text.clone();
    }
}

fn render_scope_guardrails_section(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    mission: &mut Mission,
    state: &mut WizardState,
    actions: &mut WizardActions,
) {
    let badge_count = mission.non_goals.len()
        + mission.reference_files.len()
        + usize::from(mission.plan_before_editing);
    let label = if badge_count > 0 {
        format!("Scope, Files & Plan Guardrails ({badge_count})")
    } else {
        "Scope, Files & Plan Guardrails".to_string()
    };

    ui.horizontal(|ui| {
        if ui
            .add(
                StyledButton::new(tokens, label, ButtonTone::Ghost)
                    .disclosure_chevron(state.scope_guardrails_open)
                    .font_size(11.5)
                    .selected(state.scope_guardrails_open)
                    .corner_radius(6)
                    .padding(egui::vec2(7.0, 3.0)),
            )
            .clicked()
        {
            state.scope_guardrails_open = !state.scope_guardrails_open;
        }
        optional_tag(ui, tokens);
    });

    animated_disclosure(
        ui,
        ("wizard_scope_guardrails", mission.id),
        state.scope_guardrails_open,
        |ui| {
            ui.add_space(6.0);
            Frame::new()
                .fill(tokens.bg_surface_elevated)
                .stroke(Stroke::new(1.0, tokens.border_subtle))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());

                    let plan_cb = ui
                        .checkbox(
                            &mut mission.plan_before_editing,
                            "Confirm plan before editing files",
                        )
                        .on_hover_text(
                            "Instructs the agent to present a concise plan and wait for confirmation before making edits.",
                        );
                    enhance_checkbox_focus(ui, &plan_cb, tokens);
                    if plan_cb.changed() {
                        actions.dirty = true;
                    }

                    ui.add_space(8.0);
                    let files_lbl =
                        optional_field_label(ui, tokens, "Starting Files / Entrypoints", 11.5, false);
                    ui.add_space(3.0);
                    if !mission.reference_files.is_empty() {
                        let mut remove_ref = None;
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(5.0, 4.0);
                            for (idx, path) in mission.reference_files.iter().enumerate() {
                                Frame::new()
                                    .fill(tokens.bg_input)
                                    .stroke(Stroke::new(1.0, tokens.border_subtle))
                                    .corner_radius(CornerRadius::same(10))
                                    .inner_margin(Margin::symmetric(7, 2))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            ui.label(
                                                RichText::new(path)
                                                    .size(11.0)
                                                    .monospace()
                                                    .color(tokens.text_primary),
                                            );
                                            if ui
                                                .add(
                                                    StyledButton::new(tokens, "×", ButtonTone::Ghost)
                                                        .font_size(11.0)
                                                        .padding(egui::vec2(3.0, 0.0))
                                                        .accessible_label(format!(
                                                            "Remove starting file {path}"
                                                        )),
                                                )
                                                .clicked()
                                            {
                                                remove_ref = Some(idx);
                                            }
                                        });
                                    });
                            }
                        });
                        if let Some(idx) = remove_ref {
                            mission.reference_files.remove(idx);
                            actions.dirty = true;
                        }
                        ui.add_space(4.0);
                    }
                    ui.horizontal(|ui| {
                        let ref_resp = ui
                            .add(
                                egui::TextEdit::singleline(&mut state.new_reference_file)
                                    .id_salt(("wizard_new_ref_file", mission.id))
                                    .hint_text("e.g. src/compiler/mission_md.rs")
                                    .desired_width((ui.available_width() - 78.0).max(150.0))
                                    .margin(Margin::symmetric(8, 5)),
                            )
                            .labelled_by(files_lbl.id);
                        enhance_standard_focus(ui, &ref_resp, 6, tokens);
                        let enter_ref =
                            ref_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        let can_add_ref = !state.new_reference_file.trim().is_empty();
                        if (ui
                            .add_enabled(
                                can_add_ref,
                                StyledButton::new(tokens, "+ Add", ButtonTone::Secondary)
                                    .font_size(11.5)
                                    .corner_radius(6)
                                    .min_size(egui::vec2(66.0, 26.0))
                                    .accessible_label("Add starting file"),
                            )
                            .clicked()
                            || enter_ref)
                            && can_add_ref
                        {
                            mission
                                .reference_files
                                .push(state.new_reference_file.trim().to_string());
                            state.new_reference_file.clear();
                            actions.dirty = true;
                        }
                    });

                    ui.add_space(8.0);
                    let ng_lbl =
                        optional_field_label(ui, tokens, "Out of Scope / Non-Goals", 11.5, false);
                    ui.add_space(3.0);
                    if !mission.non_goals.is_empty() {
                        let mut remove_ng = None;
                        for (idx, ng) in mission.non_goals.iter().enumerate() {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("• {ng}"))
                                        .size(11.5)
                                        .color(tokens.text_secondary),
                                );
                                right_aligned_horizontal(
                                    ui,
                                    ("wizard_ng_rm", mission.id, idx),
                                    |ui| {
                                        if ui
                                            .add(
                                                StyledButton::new(tokens, "×", ButtonTone::Ghost)
                                                    .font_size(11.0)
                                                    .padding(egui::vec2(4.0, 1.0))
                                                    .accessible_label(format!(
                                                        "Remove non-goal {}",
                                                        idx + 1
                                                    )),
                                            )
                                            .clicked()
                                        {
                                            remove_ng = Some(idx);
                                        }
                                    },
                                );
                            });
                        }
                        if let Some(idx) = remove_ng {
                            mission.non_goals.remove(idx);
                            actions.dirty = true;
                        }
                        ui.add_space(4.0);
                    }
                    ui.horizontal(|ui| {
                        let ng_resp = ui
                            .add(
                                egui::TextEdit::singleline(&mut state.new_non_goal)
                                    .id_salt(("wizard_new_non_goal", mission.id))
                                    .hint_text("e.g. Do not refactor unrelated modules or alter TOML schema")
                                    .desired_width((ui.available_width() - 78.0).max(150.0))
                                    .margin(Margin::symmetric(8, 5)),
                            )
                            .labelled_by(ng_lbl.id);
                        enhance_standard_focus(ui, &ng_resp, 6, tokens);
                        let enter_ng =
                            ng_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        let can_add_ng = !state.new_non_goal.trim().is_empty();
                        if (ui
                            .add_enabled(
                                can_add_ng,
                                StyledButton::new(tokens, "+ Add", ButtonTone::Secondary)
                                    .font_size(11.5)
                                    .corner_radius(6)
                                    .min_size(egui::vec2(66.0, 26.0))
                                    .accessible_label("Add non-goal"),
                            )
                            .clicked()
                            || enter_ng)
                            && can_add_ng
                        {
                            mission.non_goals.push(state.new_non_goal.trim().to_string());
                            state.new_non_goal.clear();
                            actions.dirty = true;
                        }
                    });
                });
        },
    );
}

fn render_log_report_body(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    mission: &mut Mission,
    state: &mut WizardState,
    actions: &mut WizardActions,
) {
    animated_disclosure(
        ui,
        ("wizard_log_report_disclosure", mission.id),
        state.add_report_open,
        |ui| {
            ui.add_space(10.0);
            Frame::new()
                .fill(tokens.bg_surface_elevated)
                .stroke(Stroke::new(1.0, tokens.border_subtle))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    let agent_lbl = ui.label(
                        RichText::new("Agent:")
                            .size(11.5)
                            .color(tokens.text_secondary),
                    );
                    let agent_resp = ui
                        .add(
                            egui::TextEdit::singleline(&mut state.draft_report_agent)
                                .id_salt(("wizard_report_agent", mission.id))
                                .hint_text("Lead Orchestrator")
                                .desired_width(150.0)
                                .margin(Margin::symmetric(8, 5)),
                        )
                        .labelled_by(agent_lbl.id);
                    enhance_standard_focus(ui, &agent_resp, 6, tokens);

                    let verdict_lbl = ui.label(
                        RichText::new("Verdict:")
                            .size(11.5)
                            .color(tokens.text_secondary),
                    );
                    let verdict_resp = egui::ComboBox::from_id_salt(("wizard_report_verdict", mission.id))
                        .selected_text(state.draft_report_verdict.label())
                        .width(145.0)
                        .show_ui(ui, |ui| {
                            for v in [
                                ReportVerdict::Approve,
                                ReportVerdict::RequestChanges,
                                ReportVerdict::Comment,
                                ReportVerdict::Blocked,
                            ] {
                                ui.selectable_value(&mut state.draft_report_verdict, v, v.label());
                            }
                        })
                        .response
                        .labelled_by(verdict_lbl.id);
                    enhance_standard_focus(ui, &verdict_resp, 6, tokens);
                });

                ui.add_space(6.0);
                let summary_lbl = ui.label(
                    RichText::new("Summary")
                        .size(11.5)
                        .color(tokens.text_secondary),
                );
                ui.add_space(2.0);
                let summary_resp = ui
                    .add(
                        egui::TextEdit::multiline(&mut state.draft_report_summary)
                            .id_salt(("wizard_report_summary", mission.id))
                            .hint_text("Paste agent verdict summary or verification result...")
                            .desired_rows(2)
                            .desired_width(f32::INFINITY)
                            .margin(Margin::symmetric(8, 5)),
                    )
                    .labelled_by(summary_lbl.id);
                enhance_standard_focus(ui, &summary_resp, 6, tokens);

                ui.add_space(6.0);
                let finding_lbl =
                    optional_field_label(ui, tokens, "Finding (severity|title|file:line|details)", 11.5, false);
                ui.add_space(2.0);
                let finding_resp = ui
                    .add(
                        egui::TextEdit::singleline(&mut state.draft_report_finding)
                            .id_salt(("wizard_report_finding", mission.id))
                            .hint_text("e.g. major|Missing signature check|src/auth.rs:42|Verify HMAC before decode")
                            .desired_width(f32::INFINITY)
                            .margin(Margin::symmetric(8, 5)),
                    )
                    .labelled_by(finding_lbl.id);
                enhance_standard_focus(ui, &finding_resp, 6, tokens);

                ui.add_space(8.0);
                let can_attach = !state.draft_report_summary.trim().is_empty()
                    || !state.draft_report_finding.trim().is_empty();
                if ui
                    .add_enabled(
                        can_attach,
                        StyledButton::new(tokens, "Attach Report", ButtonTone::Primary)
                            .font_size(12.0)
                            .strong()
                            .corner_radius(7),
                    )
                    .clicked()
                {
                    let mut findings = Vec::new();
                    let raw_finding = state.draft_report_finding.trim();
                    let mut parse_err = None;
                    if !raw_finding.is_empty() {
                        match parse_finding_spec(raw_finding) {
                            Ok(f) => findings.push(f),
                            Err(err) => parse_err = Some(err),
                        }
                    }
                    if let Some(err) = parse_err {
                        actions.toast = Some((err, tokens.accent_coral));
                    } else {
                        let agent = if state.draft_report_agent.trim().is_empty() {
                            "Agent".to_string()
                        } else {
                            state.draft_report_agent.trim().to_string()
                        };
                        mission.reports.push(AgentReport {
                            agent,
                            verdict: state.draft_report_verdict,
                            summary: state.draft_report_summary.trim().to_string(),
                            findings,
                            ..Default::default()
                        });
                        if matches!(
                            mission.status,
                            MissionStatus::Queued | MissionStatus::Dispatched
                        ) {
                            mission.status = MissionStatus::Reviewing;
                        }
                        state.draft_report_summary.clear();
                        state.draft_report_finding.clear();
                        state.add_report_open = false;
                        actions.dirty = true;
                        actions.toast = Some(("Report attached".to_string(), tokens.accent_sky));
                    }
                }
            });
        },
    );
}

fn render_agent_reports_card(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    mission_id: Uuid,
    reports: &[crate::model::AgentReport],
    actions: &mut WizardActions,
) {
    section_card(ui, tokens, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Reports")
                    .size(15.0)
                    .strong()
                    .color(tokens.text_primary),
            );
            badge_pill(ui, &format!("{}", reports.len()), tokens.accent_sky);
        });
        ui.add_space(10.0);

        for (idx, report) in reports.iter().rev().enumerate() {
            if idx > 0 {
                ui.add_space(8.0);
            }
            let verdict_color = match report.verdict {
                ReportVerdict::Approve => tokens.accent_mint,
                ReportVerdict::RequestChanges => tokens.accent_amber,
                ReportVerdict::Blocked => tokens.accent_coral,
                ReportVerdict::Comment => tokens.accent_sky,
            };
            let agent_name = if report.agent.trim().is_empty() {
                "Agent"
            } else {
                report.agent.trim()
            };
            let ts = report
                .created_at
                .to_zoned_datetime(jiff::tz::TimeZone::system())
                .strftime("%Y-%m-%d %H:%M")
                .to_string();

            Frame::new()
                .fill(tokens.bg_surface_elevated)
                .stroke(Stroke::new(1.0, tokens.border_subtle))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        badge_pill(ui, report.verdict.label(), verdict_color);
                        ui.label(
                            RichText::new(agent_name)
                                .size(12.5)
                                .strong()
                                .color(tokens.text_primary),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(&ts)
                                    .size(11.0)
                                    .monospace()
                                    .color(tokens.text_muted),
                            );
                        });
                    });

                    if !report.summary.trim().is_empty() {
                        ui.add_space(6.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(report.summary.trim())
                                    .size(12.5)
                                    .color(tokens.text_primary),
                            )
                            .wrap(),
                        );
                    }

                    if !report.findings.is_empty() {
                        ui.add_space(8.0);
                        for finding in &report.findings {
                            let sev_color = match finding.severity {
                                FindingSeverity::Blocker => tokens.accent_coral,
                                FindingSeverity::Major => tokens.accent_amber,
                                FindingSeverity::Minor => tokens.accent_sky,
                                FindingSeverity::Nit | FindingSeverity::Info => tokens.text_muted,
                            };
                            Frame::new()
                                .fill(tokens.bg_input)
                                .stroke(Stroke::new(1.0, tokens.border_subtle))
                                .corner_radius(CornerRadius::same(7))
                                .inner_margin(Margin::symmetric(9, 6))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal_wrapped(|ui| {
                                        badge_pill(ui, finding.severity.label(), sev_color);
                                        ui.label(
                                            RichText::new(&finding.title)
                                                .size(12.0)
                                                .strong()
                                                .color(tokens.text_primary),
                                        );
                                        if let Some(file) = &finding.file
                                            && !file.trim().is_empty()
                                        {
                                            let loc = match finding.line {
                                                Some(line) => format!("{}:{line}", file.trim()),
                                                None => file.trim().to_string(),
                                            };
                                            ui.label(
                                                RichText::new(loc)
                                                    .size(11.0)
                                                    .monospace()
                                                    .color(tokens.text_muted),
                                            );
                                        }
                                    });
                                    if !finding.details.trim().is_empty() {
                                        ui.add_space(3.0);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(finding.details.trim())
                                                    .size(11.5)
                                                    .color(tokens.text_secondary),
                                            )
                                            .wrap(),
                                        );
                                    }
                                });
                            ui.add_space(4.0);
                        }
                    }

                    let actionable = !report.findings.is_empty()
                        || matches!(
                            report.verdict,
                            ReportVerdict::RequestChanges | ReportVerdict::Blocked
                        );
                    if actionable {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    StyledButton::new(
                                        tokens,
                                        "Create Fix Mission from Findings",
                                        ButtonTone::SoftAccent(tokens.accent_amber),
                                    )
                                    .font_size(11.5)
                                    .corner_radius(7),
                                )
                                .clicked()
                            {
                                actions.create_fix_mission_from_report =
                                    Some((mission_id, report.id));
                            }
                        });
                    }
                });
        }
    });
}

fn repo_verification_summary(repo: &RepoProfile) -> Option<String> {
    let notes = repo.verification_notes.trim();
    if !notes.is_empty() {
        return Some(notes.to_string());
    }
    let mut legacy = Vec::new();
    if !repo.commands.test.trim().is_empty() {
        legacy.push(repo.commands.test.trim());
    }
    if !repo.commands.lint.trim().is_empty() {
        legacy.push(repo.commands.lint.trim());
    }
    if !legacy.is_empty() {
        return Some(legacy.join(" · "));
    }
    None
}

fn slugify_simple(input: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in input.trim().to_ascii_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "repo".to_string()
    } else {
        out
    }
}
