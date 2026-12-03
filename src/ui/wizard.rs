use egui::{
    Color32, CornerRadius, Frame, Margin, Pos2, RichText, ScrollArea, Sense, Shape, Stroke,
    StrokeKind, Ui,
};
use uuid::Uuid;

use crate::compiler::CompiledMission;
use crate::model::{
    AutonomyLevel, FindingSeverity, FocusChip, Mission, MissionStatus, OutputTab, RepoProfile,
    ReportVerdict, collect_duplicable_repo_sources, format_model_effort_summary,
};
use crate::storage::AppData;

use super::confirm_modal::{DeleteRequest, DeleteTarget};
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
    ButtonTone, InteractiveCardStyle, StyledButton, badge_pill, calm_status_label,
    claim_focus_slot, claim_form_entry_focus, consume_escape_in_workspace, enhance_standard_focus,
    handle_horizontal_group_arrows, interactive_card, interactive_card_labelled_by, pill_chip,
    request_focus_slot, restore_focus_id, right_aligned_horizontal, section_card, shortcut_label,
    stage_color, status_color,
};

const FOCUS_SLOT_ADD_REPO_TOGGLE: &str = "wizard_add_repo_toggle";
const FOCUS_SLOT_ADD_REPO_NAME: &str = "wizard_add_repo_name";
const FOCUS_SLOT_DUP_REPO_TOGGLE: &str = "wizard_dup_repo_toggle";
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
            Self::Step2Checks => "2. What to Check",
            Self::Step3Copy => "3. Copy & Send",
        }
    }
}

#[derive(Default)]
pub struct WizardState {
    pub add_repo_open: bool,
    pub duplicate_repo_open: bool,
    pub new_repo_name: String,
    pub new_repo_guidance: String,
    pub new_extra_check: String,
    pub editing_extra_check_idx: Option<usize>,
    pub editing_extra_check_buf: String,
    pub customize_subagents_open: bool,
    pub expanded_step_note: Option<(Uuid, Uuid)>,
    pub pr_squad_editor_open: bool,
    pub expanded_local_step_id: Option<Uuid>,
    pub local_step_advanced_open: bool,
    pub local_squad_directive_open: bool,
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
}

pub struct WizardActions {
    pub dirty: bool,
    pub toast: Option<(String, Color32)>,
    pub next_step: Option<WizardStep>,
    pub copy_prompt_and_write: Option<Pos2>,
    pub copy_full_prompt: Option<Pos2>,
    pub copy_file_path: bool,
    pub toggle_done: Option<Pos2>,
    pub start_next_pr: bool,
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
            start_next_pr: false,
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
        ui.add_space(48.0);
        section_card(ui, tokens, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(12.0);
                ui.label(
                    RichText::new("Ready to review a Pull Request?")
                        .size(18.0)
                        .family(super::theme::semibold_family())
                        .color(tokens.text_primary),
                );
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "Start a new PR review in 3 quick steps and copy a tailored prompt for your AI coding agent.",
                    )
                    .size(13.0)
                    .color(tokens.text_secondary),
                );
                ui.add_space(16.0);
                let start_resp = ui.add(
                    StyledButton::new(tokens, "+ New PR Review", ButtonTone::Primary)
                        .font_size(13.5)
                        .strong()
                        .corner_radius(9)
                        .min_size(egui::vec2(190.0, 38.0)),
                );
                claim_form_entry_focus(ui, &start_resp);
                if start_resp.clicked() {
                    actions.start_next_pr = true;
                }
                ui.add_space(12.0);
            });
        });
        return actions;
    };

    let Some(m_idx) = data.missions.iter().position(|m| m.id == mission_id) else {
        return actions;
    };

    let active_pr_title = data.missions[m_idx].display_label(&data.templates, "New PR Review");
    let active_pr_is_fast = data.missions[m_idx].is_fast_mode();
    let active_pr_repo = data.missions[m_idx]
        .resolve_repo(&data.repos)
        .map(|r| r.name.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let active_pr_status = data.missions[m_idx].status;

    // 3-step clickable stepper bar + active PR indicator on the right
    render_stepper_bar(
        ui,
        tokens,
        step,
        &active_pr_title,
        active_pr_repo.as_deref(),
        active_pr_is_fast,
        active_pr_status,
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
    is_fast_mode: bool,
    status: MissionStatus,
    actions: &mut WizardActions,
) {
    let steps = WizardStep::all();
    let current_num = current.number();
    let s_color = status_color(tokens, status);
    let is_live = matches!(status, MissionStatus::Dispatched | MissionStatus::Reviewing);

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
                    let resp = interactive_card_labelled_by(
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
                    .on_hover_text(format!(
                        "Step {}: {} ({})",
                        s.number(),
                        s.short_title(),
                        shortcut_label(&s.number().to_string())
                    ));

                    stepper_items.push((resp.id, resp.enabled()));

                    if resp.clicked() {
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
                    let mode_tag = if is_fast_mode { " (Fast Mode)" } else { "" };
                    let repo_fallback = if is_fast_mode { "Fast mode" } else { "No repo" };
                    let tooltip = format!(
                        "Active PR{mode_tag}: {pr_title} · {} · {}",
                        repo_name.unwrap_or(repo_fallback),
                        calm_status_label(status)
                    );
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
                                        paint_pulsing_status_dot(
                                            ui,
                                            dot_rect.center(),
                                            3.2,
                                            s_color,
                                            is_live,
                                        );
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
        ui.add_space(4.0);
        ui.label(
            RichText::new("Which repo is this PR in?")
                .size(19.0)
                .family(super::theme::semibold_family())
                .color(tokens.text_primary),
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Click a repo to jump straight to checks, or add a new one in seconds.",
            )
            .size(13.0)
            .color(tokens.text_secondary),
        );
        ui.add_space(16.0);

        let selected_repo_id = data.missions[m_idx].repo_id;
        let repos_snapshot = data.repos.clone();

        // 2-column grid of clickable Repo Cards
        for (pair_idx, pair) in repos_snapshot.chunks(2).enumerate() {
            ui.columns(2, |cols| {
                for (col_idx, repo) in pair.iter().enumerate() {
                    let ui = &mut cols[col_idx];
                    let is_selected = selected_repo_id == Some(repo.id);
                    let card_resp = interactive_card(
                        ui,
                        tokens,
                        InteractiveCardStyle::new(tokens.accent_primary)
                            .selected(is_selected)
                            .corner_radius(10)
                            .inner_margin(Margin::same(12))
                            .selected_stroke_width(1.6),
                        &format!("Select Repo: {}", repo.name),
                        |ui| {
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&repo.name)
                                            .size(14.0)
                                            .strong()
                                            .color(tokens.text_primary),
                                    )
                                    .selectable(false),
                                );
                                if is_selected {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            badge_pill(
                                                ui,
                                                "SELECTED",
                                                tokens.accent_primary,
                                            );
                                        },
                                    );
                                }
                            });
                            ui.add_space(6.0);
                            if !repo.tech_stack.is_empty() {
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
                                ui.add_space(5.0);
                            }
                            let summary = repo_verification_summary(repo);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(summary)
                                        .size(11.5)
                                        .color(tokens.text_muted),
                                )
                                .truncate()
                                .selectable(false),
                            );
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
                        if mission.template_id.is_none()
                            || (repo_changed && !has_local_tpl && repo.default_template_id.is_some())
                        {
                            mission.template_id = repo
                                .default_template_id
                                .or_else(|| data.templates.first().map(|t| t.id));
                            state.reset_step2_editors();
                            state.pr_squad_editor_open = false;
                        }
                        actions.dirty = true;
                        actions.next_step = Some(WizardStep::Step2Checks);
                    }
                }
            });
            ui.add_space(8.0);
        }

        ui.add_space(6.0);

        let duplicable_sources =
            collect_duplicable_repo_sources(&data.repos, &data.missions, None);
        if duplicable_sources.is_empty() {
            state.duplicate_repo_open = false;
        }

        if state.add_repo_open && consume_escape_in_workspace(ui) {
            state.add_repo_open = false;
            request_focus_slot(ui.ctx(), FOCUS_SLOT_ADD_REPO_TOGGLE);
        } else if state.duplicate_repo_open && consume_escape_in_workspace(ui) {
            state.duplicate_repo_open = false;
            request_focus_slot(ui.ctx(), FOCUS_SLOT_DUP_REPO_TOGGLE);
        }

        // + Add a New Repo & Duplicate Existing Repo inline expandable card
        let toggle_label = if state.add_repo_open {
            "- Hide Add Repo Form"
        } else {
            "+ Add a New Repo"
        };
        let dup_toggle_label = if state.duplicate_repo_open {
            "- Hide Duplicate Repo"
        } else {
            "Duplicate Existing Repo"
        };
        let drawer_open = state.add_repo_open || state.duplicate_repo_open;
        let drawer_accent = if state.duplicate_repo_open {
            tokens.accent_sky
        } else {
            tokens.accent_mint
        };
        let add_repo_t = anim_bool(
            ui.ctx(),
            egui::Id::unique("wizard_add_repo_border"),
            drawer_open,
            DURATION_MEDIUM,
        );
        Frame::new()
            .fill(tokens.bg_surface_elevated)
            .stroke(Stroke::new(
                1.0 + 0.35 * add_repo_t,
                blend_color(tokens.border_subtle, drawer_accent, add_repo_t),
            ))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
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
                            state.duplicate_repo_open = false;
                            request_focus_slot(ui.ctx(), FOCUS_SLOT_ADD_REPO_NAME);
                        }
                    }

                    if !duplicable_sources.is_empty() {
                        let dup_resp = ui.add(
                            StyledButton::new(
                                tokens,
                                dup_toggle_label,
                                ButtonTone::SoftAccent(tokens.accent_sky),
                            )
                            .font_size(12.5)
                            .strong()
                            .selected(state.duplicate_repo_open)
                            .corner_radius(8),
                        );
                        claim_focus_slot(ui, &dup_resp, FOCUS_SLOT_DUP_REPO_TOGGLE);
                        if dup_resp.clicked() {
                            state.duplicate_repo_open = !state.duplicate_repo_open;
                            if state.duplicate_repo_open {
                                state.add_repo_open = false;
                            }
                        }
                    }
                });

                animated_disclosure(ui, "wizard_add_repo_disclosure", state.add_repo_open, |ui| {
                    ui.add_space(10.0);
                    let name_lbl = ui.label(
                        RichText::new("1. Repo Name")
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
                    ui.label(
                        RichText::new(
                            "2. What should the agent know or verify? (optional, plain English)",
                        )
                        .size(12.0)
                        .strong()
                        .color(tokens.text_secondary),
                    );
                    ui.add_space(4.0);
                    rich_text_editor(
                        ui,
                        tokens,
                        "wizard_new_repo_guidance",
                        &mut state.new_repo_guidance,
                        RichEditorConfig::new(
                            "e.g. Run tests, check types, watch auth/ migrations...",
                            4,
                        )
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
                        let can_save = !state.new_repo_name.trim().is_empty();
                        if ui
                            .add_enabled(
                                can_save,
                                StyledButton::new(
                                    tokens,
                                    "Save Repo & Continue ->",
                                    ButtonTone::SolidAccent(tokens.accent_mint),
                                )
                                .font_size(12.5)
                                .strong()
                                .corner_radius(8)
                                .min_size(egui::vec2(190.0, 34.0)),
                            )
                            .on_disabled_hover_text("Enter a repo name to save and continue")
                            .clicked()
                        {
                            let id = Uuid::new_v4();
                            let name = state.new_repo_name.trim().to_string();
                            let slug = slugify_simple(&name);
                            let default_tpl = data.templates.first().map(|t| t.id);
                            data.repos.push(RepoProfile {
                                id,
                                name: name.clone(),
                                slug,
                                local_path: None,
                                default_base_branch: String::new(),
                                verification_notes: state.new_repo_guidance.trim().to_string(),
                                default_template_id: default_tpl,
                                ..Default::default()
                            });
                            let mission = &mut data.missions[m_idx];
                            mission.repo_id = Some(id);
                            if mission.template_id.is_none() {
                                mission.template_id = default_tpl;
                            }
                            state.new_repo_name.clear();
                            state.new_repo_guidance.clear();
                            state.add_repo_open = false;
                            actions.dirty = true;
                            actions.toast =
                                Some((format!("Saved repo '{name}'"), tokens.accent_mint));
                            actions.next_step = Some(WizardStep::Step2Checks);
                        }
                    });
                });

                animated_disclosure(
                    ui,
                    "wizard_duplicate_repo_disclosure",
                    state.duplicate_repo_open,
                    |ui| {
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new(
                                "Pick any saved or Fast Mode repo to duplicate into My Repos and select for this PR.",
                            )
                            .size(12.0)
                            .color(tokens.text_secondary),
                        );
                        ui.add_space(8.0);
                        let mut chosen_idx: Option<usize> = None;
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(7.0, 7.0);
                            for (idx, src) in duplicable_sources.iter().enumerate() {
                                let (btn_text, tone, a11y_label) = if src.is_fast {
                                    (
                                        format!("{} (Fast)", src.display_name),
                                        ButtonTone::SoftAccent(tokens.accent_mint),
                                        format!("Duplicate Fast Repo: {}", src.display_name),
                                    )
                                } else {
                                    (
                                        src.display_name.clone(),
                                        ButtonTone::Secondary,
                                        format!("Duplicate Repo: {}", src.display_name),
                                    )
                                };
                                if ui
                                    .add(
                                        StyledButton::new(tokens, btn_text, tone)
                                            .font_size(12.0)
                                            .strong()
                                            .corner_radius(16)
                                            .accessible_label(a11y_label),
                                    )
                                    .clicked()
                                {
                                    chosen_idx = Some(idx);
                                }
                            }
                        });
                        if let Some(idx) = chosen_idx {
                            let src = &duplicable_sources[idx];
                            let default_tpl = data.templates.first().map(|t| t.id);
                            let dup = src
                                .profile
                                .duplicated_as_saved(Some(&src.display_name), default_tpl);
                            let dup_id = dup.id;
                            let dup_name = dup.name.clone();
                            let dup_default_tpl = dup.default_template_id;
                            data.repos.push(dup);
                            let mission = &mut data.missions[m_idx];
                            mission.repo_id = Some(dup_id);
                            let has_local_tpl = mission
                                .template_id
                                .is_some_and(|tid| mission.is_local_template(tid));
                            if mission.template_id.is_none()
                                || (!has_local_tpl && dup_default_tpl.is_some())
                            {
                                mission.template_id = dup_default_tpl.or(default_tpl);
                                state.reset_step2_editors();
                                state.pr_squad_editor_open = false;
                            }
                            state.duplicate_repo_open = false;
                            actions.dirty = true;
                            actions.toast = Some((
                                format!("Duplicated '{}' as '{}'", src.display_name, dup_name),
                                tokens.accent_sky,
                            ));
                        }
                    },
                );
            });

        ui.add_space(16.0);

        // Bottom navigation bar
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        StyledButton::new(tokens, "Next: What to Check ->", ButtonTone::Primary)
                            .font_size(13.0)
                            .strong()
                            .corner_radius(9)
                            .min_size(egui::vec2(200.0, 38.0)),
                    )
                    .clicked()
                {
                    let mission = &mut data.missions[m_idx];
                    if mission.template_id.is_none() {
                        mission.template_id = data.templates.first().map(|t| t.id);
                        actions.dirty = true;
                    }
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
    let mission_id = data.missions[m_idx].id;
    let duplicable_sources =
        collect_duplicable_repo_sources(&data.repos, &data.missions, Some(mission_id));
    if duplicable_sources.is_empty() {
        state.duplicate_repo_open = false;
    }

    let mut save_copy_to_my_repos: Option<(RepoProfile, String)> = None;

    {
        let mission = &mut data.missions[m_idx];
        let Mission {
            title, inline_repo, ..
        } = mission;
        let repo = inline_repo.get_or_insert_with(RepoProfile::default);

        section_card(ui, tokens, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(
                    RichText::new("Repo & Context")
                        .size(19.0)
                        .family(super::theme::semibold_family())
                        .color(tokens.text_primary),
                );
                badge_pill(ui, "FAST MODE", tokens.accent_mint);
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "Type your repo context directly for this PR — nothing is saved to or linked with My Repos. All fields are optional.",
                )
                .size(13.0)
                .color(tokens.text_secondary),
            );
            ui.add_space(14.0);

            ui.columns(2, |cols| {
                let repo_lbl = cols[0].label(
                    RichText::new("1. Repo Name (optional)")
                        .size(12.0)
                        .strong()
                        .color(tokens.text_secondary),
                );
                cols[0].add_space(3.0);
                let repo_resp = cols[0]
                    .add(
                        egui::TextEdit::singleline(&mut repo.name)
                            .id_salt(("wizard_fast_repo_name", mission_id))
                            .hint_text("e.g. my-api (blank = auto-detect)")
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

                let pr_lbl = cols[1].label(
                    RichText::new("PR Name (optional)")
                        .size(12.0)
                        .strong()
                        .color(tokens.text_secondary),
                );
                cols[1].add_space(3.0);
                let pr_resp = cols[1]
                    .add(
                        egui::TextEdit::singleline(title)
                            .id_salt(("wizard_fast_pr_name", mission_id))
                            .hint_text("e.g. Auth token refresh race")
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
            ui.label(
                RichText::new(
                    "2. What should the agent know or verify? (optional, plain English)",
                )
                .size(12.0)
                .strong()
                .color(tokens.text_secondary),
            );
            ui.add_space(4.0);
            if rich_text_editor(
                ui,
                tokens,
                ("wizard_fast_repo_guidance", mission_id),
                &mut repo.verification_notes,
                RichEditorConfig::new(
                    "e.g. Run tests, check types, watch auth/ migrations, key repo conventions...",
                    4,
                )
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

            if !duplicable_sources.is_empty() {
                ui.add_space(12.0);

                if state.duplicate_repo_open && consume_escape_in_workspace(ui) {
                    state.duplicate_repo_open = false;
                    request_focus_slot(ui.ctx(), FOCUS_SLOT_DUP_REPO_TOGGLE);
                }

                let dup_toggle_label = if state.duplicate_repo_open {
                    "- Hide Duplicate Repo Picker"
                } else {
                    "Duplicate from Existing Repo"
                };
                let dup_t = anim_bool(
                    ui.ctx(),
                    egui::Id::unique(("wizard_fast_dup_repo_border", mission_id)),
                    state.duplicate_repo_open,
                    DURATION_MEDIUM,
                );
                Frame::new()
                    .fill(tokens.bg_surface_elevated)
                    .stroke(Stroke::new(
                        1.0 + 0.35 * dup_t,
                        blend_color(tokens.border_subtle, tokens.accent_sky, dup_t),
                    ))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        let dup_resp = ui.add(
                            StyledButton::new(
                                tokens,
                                dup_toggle_label,
                                ButtonTone::SoftAccent(tokens.accent_sky),
                            )
                            .font_size(12.5)
                            .strong()
                            .selected(state.duplicate_repo_open)
                            .corner_radius(8),
                        );
                        claim_focus_slot(ui, &dup_resp, FOCUS_SLOT_DUP_REPO_TOGGLE);
                        if dup_resp.clicked() {
                            state.duplicate_repo_open = !state.duplicate_repo_open;
                        }

                        animated_disclosure(
                            ui,
                            ("wizard_fast_duplicate_repo_disclosure", mission_id),
                            state.duplicate_repo_open,
                            |ui| {
                                ui.add_space(10.0);
                                ui.label(
                                    RichText::new(
                                        "Copy an existing saved or Fast Mode repo into this PR (stays detached from My Repos).",
                                    )
                                    .size(12.0)
                                    .color(tokens.text_secondary),
                                );
                                ui.add_space(8.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = egui::vec2(7.0, 7.0);
                                    for src in &duplicable_sources {
                                        let (btn_text, tone, a11y_label) = if src.is_fast {
                                            (
                                                format!("{} (Fast)", src.display_name),
                                                ButtonTone::SoftAccent(tokens.accent_mint),
                                                format!("Duplicate Fast Repo: {}", src.display_name),
                                            )
                                        } else {
                                            (
                                                src.display_name.clone(),
                                                ButtonTone::Secondary,
                                                format!("Duplicate Repo: {}", src.display_name),
                                            )
                                        };
                                        if ui
                                            .add(
                                                StyledButton::new(tokens, btn_text, tone)
                                                    .font_size(12.0)
                                                    .strong()
                                                    .corner_radius(16)
                                                    .accessible_label(a11y_label),
                                            )
                                            .clicked()
                                        {
                                            *repo = src
                                                .profile
                                                .duplicated_for_fast_mode(Some(&src.display_name));
                                            state.duplicate_repo_open = false;
                                            actions.dirty = true;
                                            actions.toast = Some((
                                                format!(
                                                    "Duplicated '{}' into this Fast Mode PR",
                                                    src.display_name
                                                ),
                                                tokens.accent_sky,
                                            ));
                                        }
                                    }
                                });
                            },
                        );
                    });
            }

            ui.add_space(16.0);

            // Bottom navigation bar
            ui.horizontal(|ui| {
                if repo.has_content()
                    && ui
                        .add(
                            StyledButton::new(tokens, "Save Copy to My Repos", ButtonTone::Secondary)
                                .font_size(12.0)
                                .corner_radius(8)
                                .min_size(egui::vec2(160.0, 34.0)),
                        )
                        .on_hover_text(
                            "Duplicate this Fast Mode repo into My Repos (this PR stays in Fast Mode)",
                        )
                        .clicked()
                {
                    save_copy_to_my_repos = Some((repo.clone(), title.clone()));
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            StyledButton::new(tokens, "Next: What to Check ->", ButtonTone::Primary)
                                .font_size(13.0)
                                .strong()
                                .corner_radius(9)
                                .min_size(egui::vec2(200.0, 38.0)),
                        )
                        .clicked()
                    {
                        actions.next_step = Some(WizardStep::Step2Checks);
                    }
                });
            });
        });
    }

    if let Some((inline_snapshot, pr_title)) = save_copy_to_my_repos {
        let default_tpl = data.templates.first().map(|t| t.id);
        let fallback = if pr_title.trim().is_empty() {
            None
        } else {
            Some(pr_title.as_str())
        };
        let dup = inline_snapshot.duplicated_as_saved(fallback, default_tpl);
        let dup_name = dup.name.clone();
        data.repos.push(dup);
        actions.dirty = true;
        actions.toast = Some((
            format!("Saved copy '{dup_name}' to My Repos"),
            tokens.accent_sky,
        ));
    }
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
        ui.label(
            RichText::new("What should your agent check?")
                .size(18.5)
                .family(super::theme::semibold_family())
                .color(tokens.text_primary),
        );
        ui.add_space(2.0);
        ui.label(
            RichText::new(
                "Pick or customize a review squad for this PR, tap extra focus areas, and add specific checks. Your agent auto-detects the branch, diff, and PR from your workspace.",
            )
            .size(12.5)
            .color(tokens.text_secondary),
        );
        ui.add_space(10.0);

        // 1. Choose a Template (Review Squad) + direct "+ New PR Squad" action
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("1. Choose a Template (Review Squad)")
                    .size(12.5)
                    .strong()
                    .color(tokens.text_secondary),
            );
            right_aligned_horizontal(ui, "wizard_step2_tpl_header_actions", |ui| {
                if ui
                    .add(
                        StyledButton::new(
                            tokens,
                            "+ New PR Squad",
                            ButtonTone::SoftAccent(tokens.accent_mint),
                        )
                        .font_size(11.5)
                        .strong()
                        .corner_radius(7)
                        .padding(egui::vec2(9.0, 4.0)),
                    )
                    .on_hover_text(
                        "Create a new review squad/template for this PR only — does not modify My Templates",
                    )
                    .clicked()
                {
                    mission.add_new_local_template(String::new(), String::new());
                    state.reset_step2_editors();
                    state.customize_subagents_open = false;
                    state.pr_squad_editor_open = true;
                    request_focus_slot(ui.ctx(), FOCUS_SLOT_PR_SQUAD_NAME);
                    actions.dirty = true;
                    actions.toast = Some((
                        "Created PR-only squad — customize it right here".to_string(),
                        tokens.accent_mint,
                    ));
                }
            });
        });
        ui.add_space(6.0);

        for (pair_idx, pair) in templates_snapshot.chunks(2).enumerate() {
            ui.columns(2, |cols| {
                for (col_idx, tpl) in pair.iter().enumerate() {
                    let ui = &mut cols[col_idx];
                    let is_selected = mission.template_id == Some(tpl.id);
                    let has_custom = mission.has_template_customization_for(tpl);
                    let card_resp = interactive_card(
                        ui,
                        tokens,
                        InteractiveCardStyle::new(tokens.accent_primary)
                            .selected(is_selected)
                            .corner_radius(10)
                            .inner_margin(Margin::symmetric(11, 8)),
                        &format!("Select Template: {}", tpl.name),
                        |ui| {
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&tpl.name)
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

        // PR-only custom squads/templates created directly on this PR
        if !mission.local_templates.is_empty() {
            ui.add_space(4.0);
            ui.label(
                RichText::new("This PR's Custom Squads (PR-only)")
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
            for pair in local_cards.chunks(2) {
                ui.columns(2, |cols| {
                    for (col_idx, (id, name, desc, step_count)) in pair.iter().enumerate() {
                        let ui = &mut cols[col_idx];
                        let is_selected = mission.template_id == Some(*id);
                        let display_name = if name.trim().is_empty() {
                            "Untitled PR Squad"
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
                            &format!("Select PR Squad: {display_name}"),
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
                                            badge_pill(ui, "PR Only", tokens.accent_mint);
                                        },
                                    );
                                });
                                ui.add_space(2.0);
                                let display_desc = if desc.trim().is_empty() {
                                    "Custom squad scoped to this PR only."
                                } else {
                                    desc.as_str()
                                };
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(display_desc)
                                            .size(11.0)
                                            .color(tokens.text_muted),
                                    )
                                    .truncate()
                                    .selectable(false),
                                );
                            },
                        );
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

            let arrow = if state.pr_squad_editor_open { "^" } else { "v" };
            let muted_count = mission.local_templates[local_idx]
                .steps
                .iter()
                .filter(|s| mission.disabled_step_ids.contains(&s.id))
                .count();
            let toggle_text = if muted_count == 0 {
                format!("Edit PR Squad {arrow}")
            } else {
                format!("Edit PR Squad ({muted_count} muted) {arrow}")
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
                    if ui
                        .add(
                            StyledButton::new(tokens, "Duplicate PR Squad", ButtonTone::Secondary)
                                .font_size(11.0)
                                .corner_radius(6)
                                .padding(egui::vec2(8.0, 4.0)),
                        )
                        .on_hover_text("Create another PR-only copy of this squad")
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
                                ui.label(
                                    RichText::new(
                                        "PR-only squad — edits stay on this PR and never modify My Templates.",
                                    )
                                    .size(11.0)
                                    .color(tokens.text_muted),
                                );
                                right_aligned_horizontal(
                                    ui,
                                    ("wizard_pr_squad_delete_actions", local_id),
                                    |ui| {
                                        let del_resp = ui.add(
                                            StyledButton::new(
                                                tokens,
                                                "Delete PR Squad",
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
                                                "Untitled PR Squad".to_string()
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
                                                    "Delete PR squad?",
                                                    squad_name,
                                                    "This PR-only squad will be permanently removed from this PR. Shared templates stay untouched.",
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
                                let name_lbl = cols[0].label(
                                    RichText::new("PR Squad Name")
                                        .size(11.5)
                                        .strong()
                                        .color(tokens.text_secondary),
                                );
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

                                let desc_lbl = cols[1].label(
                                    RichText::new("1-line Description")
                                        .size(11.5)
                                        .strong()
                                        .color(tokens.text_secondary),
                                );
                                cols[1].add_space(2.0);
                                let desc_resp = cols[1]
                                    .add(
                                        egui::TextEdit::singleline(&mut local_tpl.description)
                                            .hint_text("Short summary of what this PR squad checks")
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
                                RichText::new("Agents in this PR Squad")
                                    .size(12.5)
                                    .strong()
                                    .color(tokens.text_primary),
                            );
                            ui.add_space(2.0);
                            ui.label(
                                RichText::new(
                                    "Click any agent to edit what it checks, adjust its wave, or toggle it On/Off.",
                                )
                                .size(11.0)
                                .color(tokens.text_muted),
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
                                        "No agents in this PR squad yet — add a preset or custom agent below.",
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
                                        "This agent will be removed from this PR-only squad.",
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
                            let dir_arrow = if state.local_squad_directive_open {
                                "^"
                            } else {
                                "v"
                            };
                            if ui
                                .add(
                                    StyledButton::new(
                                        tokens,
                                        format!("Squad directive & output contract {dir_arrow}"),
                                        ButtonTone::Ghost,
                                    )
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
                                    ui.label(
                                        RichText::new("Orchestrator Directive")
                                            .size(11.5)
                                            .strong()
                                            .color(tokens.text_secondary),
                                    );
                                    ui.add_space(3.0);
                                    if rich_text_editor(
                                        ui,
                                        tokens,
                                        ("wizard_pr_squad_directive", local_id),
                                        &mut local_tpl.orchestrator_system_directive,
                                        RichEditorConfig::new(
                                            "High-level guidance for the Lead Orchestrator...",
                                            2,
                                        )
                                        .with_accessible_label("PR Squad Orchestrator Directive"),
                                    )
                                    .changed
                                    {
                                        actions.dirty = true;
                                    }

                                    ui.add_space(6.0);
                                    ui.label(
                                        RichText::new("Final Output Contract")
                                            .size(11.5)
                                            .strong()
                                            .color(tokens.text_secondary),
                                    );
                                    ui.add_space(3.0);
                                    if rich_text_editor(
                                        ui,
                                        tokens,
                                        ("wizard_pr_squad_final_contract", local_id),
                                        &mut local_tpl.final_output_contract,
                                        RichEditorConfig::new(
                                            "Expected final summary format, blockers, and proof...",
                                            2,
                                        )
                                        .with_accessible_label("PR Squad Final Output Contract"),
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
                actions.toast = Some(("Duplicated PR-only squad".to_string(), tokens.accent_sky));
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

            let arrow = if state.customize_subagents_open {
                "^"
            } else {
                "v"
            };
            let muted_count = tpl
                .steps
                .iter()
                .filter(|s| mission.disabled_step_ids.contains(&s.id))
                .count();
            let step_custom_count = mission.customized_step_count(tpl);
            let toggle_text = match (muted_count, step_custom_count) {
                (0, 0) => format!("Customize subagents for this PR {arrow}"),
                (m, 0) => format!("Customize subagents for this PR ({m} muted) {arrow}"),
                (0, c) => format!("Customize subagents for this PR ({c} customized) {arrow}"),
                (m, c) => {
                    format!("Customize subagents for this PR ({m} muted, {c} customized) {arrow}")
                }
            };

            let mut fork_squad_now = false;
            let mut fork_with_step: Option<(crate::model::SubagentStep, Option<String>)> = None;

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let sub_toggle_resp = ui.add(
                    StyledButton::new(tokens, toggle_text, ButtonTone::Ghost)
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
                    if ui
                        .add(
                            StyledButton::new(
                                tokens,
                                "Edit Squad for This PR",
                                ButtonTone::SoftAccent(tokens.accent_sky),
                            )
                            .font_size(11.0)
                            .corner_radius(6)
                            .padding(egui::vec2(8.0, 4.0)),
                        )
                        .on_hover_text(
                            "Clone this squad for this PR so you can add, remove, or edit agents without modifying the generic template",
                        )
                        .clicked()
                    {
                        fork_squad_now = true;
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
                            ui.label(
                                RichText::new(
                                    "Customize individual agents for this PR only — shared squad templates stay untouched.",
                                )
                                .size(11.0)
                                .color(tokens.text_muted),
                            );
                            ui.add_space(6.0);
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
                                                    "{} {} for this PR",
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

                                            let note_btn_text = if is_note_open {
                                                "Done"
                                            } else if has_step_custom {
                                                "Edit"
                                            } else {
                                                "Customize"
                                            };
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
                                                        "Customize {} for this PR",
                                                        step.name
                                                    )),
                                                )
                                                .on_hover_text(format!(
                                                    "Customize {}'s model, effort, and PR-specific instructions for this PR only",
                                                    step.name
                                                ))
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
                                                                "Generic description: {}",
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
                                                                .hint_text(
                                                                    "Plain English (blank = default)",
                                                                )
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
                                                                    "e.g. high, medium, low",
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
                                                    ui.label(
                                                        RichText::new(
                                                            "PR-specific instructions (added right after the generic description):",
                                                        )
                                                        .size(11.0)
                                                        .strong()
                                                        .color(tokens.text_secondary),
                                                    );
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
                                                                            "Reset to generic",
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
                                                                            "Clear PR customization for {}",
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
                                                let step_hint = format!(
                                                    "Add PR-specific instructions for {}...",
                                                    step.name
                                                );
                                                let step_acc_label = format!(
                                                    "PR-Specific Instructions for {}",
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
                                ui.label(
                                    RichText::new("Add agents for this PR:")
                                        .size(11.0)
                                        .color(tokens.text_muted),
                                );
                                if let Some(added) = render_add_agent_buttons(
                                    ui,
                                    tokens,
                                    &blueprints_snapshot,
                                    next_wave,
                                ) {
                                    fork_with_step = Some(added);
                                }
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
                    Some(m) => format!("{m} to PR-only squad (generic template untouched)"),
                    None => "Added agent to PR-only squad (generic template untouched)".to_string(),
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
                    format!(
                        "Created PR-only editable copy of '{}' (generic template untouched)",
                        tpl.name
                    ),
                    tokens.accent_mint,
                ));
            }
        }

        ui.add_space(10.0);

        // 2. Extra Focus Areas (Optional — Tap to Toggle)
        ui.label(
            RichText::new("2. Extra Focus Areas (Optional — Tap to Toggle)")
                .size(12.5)
                .strong()
                .color(tokens.text_secondary),
        );
        ui.add_space(5.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(7.0, 6.0);
            for (chip_idx, chip) in chips_catalog.iter().enumerate() {
                let active = mission.active_chip_ids.contains(&chip.id);
                let chip_resp = pill_chip(ui, tokens, &chip.label, active, tokens.accent_primary)
                    .on_hover_text(&chip.prompt_injection);
                if templates_snapshot.is_empty() && chip_idx == 0 {
                    claim_form_entry_focus(ui, &chip_resp);
                }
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

        // 3. Anything specific for THIS PR? (Optional — Plain English)
        render_extra_checks_section(
            ui,
            tokens,
            mission,
            state,
            actions,
            "3. Anything specific for THIS PR? (Optional — Plain English)",
            "+ Type a specific check or rich notes for this PR (Enter to add, Shift+Enter for new line)...",
            false,
        );

        ui.add_space(12.0);

        // Bottom navigation bar
        ui.horizontal(|ui| {
            if ui
                .add(
                    StyledButton::new(tokens, "<- Back", ButtonTone::Secondary)
                        .font_size(12.5)
                        .corner_radius(9)
                        .min_size(egui::vec2(100.0, 36.0)),
                )
                .clicked()
            {
                actions.next_step = Some(WizardStep::Step1Repo);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        StyledButton::new(tokens, "Next: Generate Prompt ->", ButtonTone::Primary)
                            .font_size(13.0)
                            .strong()
                            .corner_radius(9)
                            .min_size(egui::vec2(210.0, 38.0)),
                    )
                    .clicked()
                {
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
    let mission = &mut data.missions[m_idx];
    let local_idx = mission.ensure_fast_local_template_idx();
    let local_id = mission.local_templates[local_idx].id;

    section_card(ui, tokens, |ui| {
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(
                RichText::new("What should your agent check?")
                    .size(18.5)
                    .family(super::theme::semibold_family())
                    .color(tokens.text_primary),
            );
            badge_pill(ui, "FAST MODE", tokens.accent_mint);
        });
        ui.add_space(2.0);
        ui.label(
            RichText::new(
                "Write your requirements and define agents directly inside this PR — no saved templates or presets referenced.",
            )
            .size(12.5)
            .color(tokens.text_secondary),
        );
        ui.add_space(10.0);

        // 1. Requirements & Checks (Plain English) — immediately ready to type
        render_extra_checks_section(
            ui,
            tokens,
            mission,
            state,
            actions,
            "1. Requirements & Checks (Plain English)",
            "+ Write a requirement, acceptance criterion, or check (Enter to add, Shift+Enter for new line)...",
            true,
        );

        ui.add_space(12.0);

        // 2. Define Agents directly inside this PR (always open — zero preset links)
        if state.expanded_local_step_id.is_some()
            && state.editing_extra_check_idx.is_none()
            && consume_escape_in_workspace(ui)
            && let Some(exp_id) = state.expanded_local_step_id.take()
        {
            restore_focus_id(ui.ctx(), step_edit_btn_id(PR_SQUAD_STEP_ID_PREFIX, exp_id));
        }

        let mut add_fast_agent_now = false;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("2. Agents for this PR (Optional)")
                    .size(12.5)
                    .strong()
                    .color(tokens.text_secondary),
            );
            right_aligned_horizontal(ui, ("wizard_fast_agents_hdr_actions", local_id), |ui| {
                if ui
                    .add(
                        StyledButton::new(
                            tokens,
                            "+ Add Agent",
                            ButtonTone::SoftAccent(tokens.accent_mint),
                        )
                        .font_size(11.5)
                        .strong()
                        .corner_radius(7)
                        .padding(egui::vec2(9.0, 4.0)),
                    )
                    .on_hover_text(
                        "Add a new custom agent directly to this PR (zero preset templates linked)",
                    )
                    .clicked()
                {
                    add_fast_agent_now = true;
                }
            });
        });
        ui.add_space(2.0);
        ui.label(
            RichText::new(
                "Define the agents you want right here — click any agent to set its role, model, effort, and instructions.",
            )
            .size(11.0)
            .color(tokens.text_muted),
        );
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
                        empty_message:
                            "No agents defined yet — click + Add Agent to add one, or skip to run with your requirements directly.",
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
                            "This agent will be removed from this PR.",
                        )
                        .with_restore_focus(del.trigger_id),
                    );
                }
                if let Some(toast) = step_outcome.toast {
                    actions.toast = Some(toast);
                }

                if add_fast_agent_now {
                    let next_wave =
                        local_tpl.steps.iter().map(|s| s.wave).max().unwrap_or(0) + 1;
                    let new_step = make_fast_step(next_wave);
                    state.expanded_local_step_id = Some(new_step.id);
                    state.local_step_advanced_open = false;
                    request_focus_slot(ui.ctx(), FOCUS_SLOT_PR_SQUAD_AGENT_NAME);
                    local_tpl.steps.push(new_step);
                    actions.dirty = true;
                }

                ui.add_space(6.0);
                let dir_arrow = if state.local_squad_directive_open {
                    "^"
                } else {
                    "v"
                };
                ui.horizontal(|ui| {
                    if !local_tpl.steps.is_empty()
                        && ui
                            .add(
                                StyledButton::new(tokens, "+ Add Another Agent", ButtonTone::Secondary)
                                    .font_size(11.5)
                                    .corner_radius(6)
                                    .padding(egui::vec2(8.0, 4.0)),
                            )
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
                            StyledButton::new(
                                tokens,
                                format!("Squad details & directive {dir_arrow}"),
                                ButtonTone::Ghost,
                            )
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
                        let squad_name_lbl = ui.label(
                            RichText::new("Squad Name (optional)")
                                .size(11.5)
                                .strong()
                                .color(tokens.text_secondary),
                        );
                        ui.add_space(2.0);
                        let squad_name_resp = ui
                            .add(
                                egui::TextEdit::singleline(&mut local_tpl.name)
                                    .id_salt(("wizard_fast_squad_name", local_id))
                                    .hint_text("e.g. Fast Auth Squad")
                                    .desired_width(f32::INFINITY)
                                    .margin(Margin::symmetric(8, 5)),
                            )
                            .labelled_by(squad_name_lbl.id);
                        enhance_standard_focus(ui, &squad_name_resp, 6, tokens);
                        if squad_name_resp.changed() {
                            actions.dirty = true;
                        }

                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("Orchestrator Directive (optional)")
                                .size(11.5)
                                .strong()
                                .color(tokens.text_secondary),
                        );
                        ui.add_space(3.0);
                        if rich_text_editor(
                            ui,
                            tokens,
                            ("wizard_fast_squad_directive", local_id),
                            &mut local_tpl.orchestrator_system_directive,
                            RichEditorConfig::new(
                                "High-level guidance for the Lead Orchestrator...",
                                2,
                            )
                            .with_accessible_label("Fast Squad Orchestrator Directive"),
                        )
                        .changed
                        {
                            actions.dirty = true;
                        }

                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("Final Output Contract (optional)")
                                .size(11.5)
                                .strong()
                                .color(tokens.text_secondary),
                        );
                        ui.add_space(3.0);
                        if rich_text_editor(
                            ui,
                            tokens,
                            ("wizard_fast_squad_final_contract", local_id),
                            &mut local_tpl.final_output_contract,
                            RichEditorConfig::new(
                                "Expected final summary format, blockers, and proof...",
                                2,
                            )
                            .with_accessible_label("Fast Squad Final Output Contract"),
                        )
                        .changed
                        {
                            actions.dirty = true;
                        }
                    },
                );
            });

        ui.add_space(12.0);

        // Bottom navigation bar
        ui.horizontal(|ui| {
            if ui
                .add(
                    StyledButton::new(tokens, "<- Back", ButtonTone::Secondary)
                        .font_size(12.5)
                        .corner_radius(9)
                        .min_size(egui::vec2(100.0, 36.0)),
                )
                .clicked()
            {
                actions.next_step = Some(WizardStep::Step1Repo);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        StyledButton::new(tokens, "Next: Generate Prompt ->", ButtonTone::Primary)
                            .font_size(13.0)
                            .strong()
                            .corner_radius(9)
                            .min_size(egui::vec2(210.0, 38.0)),
                    )
                    .clicked()
                {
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
) {
    ui.label(
        RichText::new(heading)
            .size(12.5)
            .strong()
            .color(tokens.text_secondary),
    );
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
                                RichText::new(format!("Editing check {}", idx + 1))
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
                                            StyledButton::new(tokens, "↑", ButtonTone::Ghost)
                                                .font_size(11.5)
                                                .text_color(tokens.text_muted)
                                                .corner_radius(6)
                                                .min_size(egui::vec2(22.0, 22.0))
                                                .padding(egui::vec2(4.0, 2.0))
                                                .accessible_label(format!(
                                                    "Move check {} up",
                                                    idx + 1
                                                )),
                                        )
                                        .on_hover_text("Move check up")
                                        .on_disabled_hover_text("Already first")
                                        .clicked()
                                    {
                                        move_up_idx = Some(idx);
                                    }
                                    if ui
                                        .add_enabled(
                                            idx + 1 < total_checks,
                                            StyledButton::new(tokens, "↓", ButtonTone::Ghost)
                                                .font_size(11.5)
                                                .text_color(tokens.text_muted)
                                                .corner_radius(6)
                                                .min_size(egui::vec2(22.0, 22.0))
                                                .padding(egui::vec2(4.0, 2.0))
                                                .accessible_label(format!(
                                                    "Move check {} down",
                                                    idx + 1
                                                )),
                                        )
                                        .on_hover_text("Move check down")
                                        .on_disabled_hover_text("Already last")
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
                                                    "Remove check {}",
                                                    idx + 1
                                                )),
                                        )
                                        .on_hover_text("Delete check");
                                    if del_resp.clicked() {
                                        actions.request_delete = Some(
                                            DeleteRequest::new(
                                                DeleteTarget::ExtraCheck {
                                                    mission_id: mission.id,
                                                    index: idx,
                                                },
                                                "Delete PR check?",
                                                check,
                                                "This PR-specific check will be permanently removed.",
                                            )
                                            .with_restore_focus(del_resp.id),
                                        );
                                    }
                                },
                            );
                        });
                        ui.add_space(5.0);
                        let edit_acc_label = format!("Edit Check {}", idx + 1);
                        let edit_resp = rich_text_editor(
                            ui,
                            tokens,
                            ("wizard_edit_extra_check", mission.id),
                            &mut state.editing_extra_check_buf,
                            RichEditorConfig::new("Edit PR check...", 3)
                                .with_accessible_label(&edit_acc_label)
                                .with_submit_on_singleline_enter(true),
                        );
                        ui.add_space(6.0);
                        let mut clicked_save = false;
                        ui.horizontal(|ui| {
                            let hint_msg = if is_multiline_or_block_markdown(
                                &state.editing_extra_check_buf,
                            ) {
                                "Multi-line rich note · Click Save · Esc to cancel"
                            } else {
                                "Enter to save · Shift+Enter for new line · Esc to cancel"
                            };
                            ui.label(
                                RichText::new(hint_msg)
                                    .size(10.5)
                                    .color(tokens.text_muted),
                            );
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
                                            .accessible_label("Cancel check edit"),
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
                                            .accessible_label("Save check edit"),
                                        )
                                        .on_disabled_hover_text("Check cannot be empty")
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
                                        StyledButton::new(tokens, "↑", ButtonTone::Ghost)
                                            .font_size(11.5)
                                            .text_color(tokens.text_muted)
                                            .corner_radius(6)
                                            .min_size(egui::vec2(22.0, 22.0))
                                            .padding(egui::vec2(4.0, 2.0))
                                            .accessible_label(format!(
                                                "Move check {} up",
                                                idx + 1
                                            )),
                                    )
                                    .on_hover_text("Move check up")
                                    .on_disabled_hover_text("Already first")
                                    .clicked()
                                {
                                    move_up_idx = Some(idx);
                                }
                                if ui
                                    .add_enabled(
                                        idx + 1 < total_checks,
                                        StyledButton::new(tokens, "↓", ButtonTone::Ghost)
                                            .font_size(11.5)
                                            .text_color(tokens.text_muted)
                                            .corner_radius(6)
                                            .min_size(egui::vec2(22.0, 22.0))
                                            .padding(egui::vec2(4.0, 2.0))
                                            .accessible_label(format!(
                                                "Move check {} down",
                                                idx + 1
                                            )),
                                    )
                                    .on_hover_text("Move check down")
                                    .on_disabled_hover_text("Already last")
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
                                                "Edit check {}",
                                                idx + 1
                                            )),
                                    )
                                    .on_hover_text("Edit check")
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
                                                "Remove check {}",
                                                idx + 1
                                            )),
                                    )
                                    .on_hover_text("Delete check");
                                if del_resp.clicked() {
                                    actions.request_delete = Some(
                                        DeleteRequest::new(
                                            DeleteTarget::ExtraCheck {
                                                mission_id: mission.id,
                                                index: idx,
                                            },
                                            "Delete PR check?",
                                            check,
                                            "This PR-specific check will be permanently removed.",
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
            .with_accessible_label("Add Extra Check")
            .with_submit_on_singleline_enter(true)
            .with_claim_entry_focus(claim_entry_focus),
    );

    ui.add_space(5.0);
    let mut clicked_add = false;
    ui.horizontal(|ui| {
        let hint_msg = if is_multiline_or_block_markdown(&state.new_extra_check) {
            "Multi-line rich note · Click Add when ready"
        } else {
            "Enter to add · Shift+Enter for new line"
        };
        ui.label(RichText::new(hint_msg).size(11.0).color(tokens.text_muted));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let can_add = !state.new_extra_check.trim().is_empty();
            clicked_add = ui
                .add_enabled(
                    can_add,
                    StyledButton::new(tokens, "Add", ButtonTone::Secondary)
                        .font_size(12.0)
                        .strong()
                        .corner_radius(7)
                        .min_size(egui::vec2(72.0, 28.0)),
                )
                .on_disabled_hover_text("Type a check above before adding")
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

fn render_step3_copy(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    data: &mut AppData,
    m_idx: usize,
    output_tab: &mut OutputTab,
    compiled: Option<&CompiledMission>,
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
    let tpl_name = tpl_name_opt
        .clone()
        .unwrap_or_else(|| "No template".to_string());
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
            1 => Some("1 custom agent".to_string()),
            n => Some(format!("{n} custom agents")),
        })
    };

    let mission = &mut data.missions[m_idx];

    section_card(ui, tokens, |ui| {
        ui.add_space(4.0);
        ui.label(
            RichText::new("Ready! Copy & Paste to Your Agent")
                .size(19.0)
                .family(super::theme::semibold_family())
                .color(tokens.text_primary),
        );
        ui.add_space(8.0);

        // Crisp summary strip of linked context pills
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            if is_fast {
                badge_pill(ui, "Fast Mode", tokens.accent_mint);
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
                badge_pill(ui, &tpl_name, tokens.accent_amber);
                if is_local_tpl {
                    badge_pill(ui, "PR-Only Squad", tokens.accent_mint);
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
                    "1 check".to_string()
                } else {
                    format!("{n} checks")
                };
                badge_pill(ui, &label, tokens.accent_mint);
            }
        });

        ui.add_space(16.0);

        // How much freedom should the agent have? (Clean 3-pill selector)
        ui.label(
            RichText::new("How much freedom should the agent have?")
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
                    "Least rules — agent decides",
                    tokens.accent_mint,
                ),
                (
                    AutonomyLevel::Guided,
                    "Guided",
                    "Recommended — adaptable playbook",
                    tokens.accent_sky,
                ),
                (
                    AutonomyLevel::Strict,
                    "Strict",
                    "Follow every step closely",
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

        ui.add_space(14.0);

        // Prompt Mode toggle (gliding segmented switch)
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
                            (OutputTab::OneLiner, "Short Copy-Paste (Recommended)"),
                            (OutputTab::Mcp, "Via MCP"),
                            (OutputTab::FullPrompt, "Full Prompt"),
                            (OutputTab::MissionMarkdown, "Full .md File"),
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

            if let Some(c) = compiled {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} words · ~{} tok full",
                            c.approx_words_one_liner, c.approx_tokens_full
                        ))
                        .size(11.0)
                        .color(tokens.text_muted),
                    );
                });
            }
        });

        ui.add_space(10.0);

        // Clean Read-Only Monospace Preview Box (~210px tall) with subtle tab switch crossfade
        let tab_key = match output_tab {
            OutputTab::OneLiner => 0u64,
            OutputTab::Mcp => 1u64,
            OutputTab::FullPrompt => 2u64,
            OutputTab::MissionMarkdown => 3u64,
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
                            .max_height(205.0)
                            .min_scrolled_height(155.0)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let mut preview_str: &str = match output_tab {
                                    OutputTab::OneLiner => &c.one_liner,
                                    OutputTab::Mcp => &c.mcp_prompt,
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

            ui.add_space(14.0);

            // BIG Primary Electric Violet CTA Button (42px tall!)
            let cta_label = format!("Copy Prompt for My Agent  ({})", shortcut_label("Enter"));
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
            let file_name = displayed_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("mission.md");

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                let full_resp = ui
                    .add(
                        StyledButton::new(
                            tokens,
                            "Copy Full Self-Contained Prompt",
                            ButtonTone::Secondary,
                        )
                        .font_size(11.5)
                        .corner_radius(7),
                    )
                    .on_hover_text(format!(
                        "Copy the full prompt directly to clipboard (Shift+{})",
                        shortcut_label("Enter")
                    ));
                if full_resp.clicked() {
                    actions.copy_full_prompt = Some(full_resp.rect.center());
                }

                if ui
                    .add(
                        StyledButton::new(tokens, "Copy .md File Path", ButtonTone::Secondary)
                            .font_size(11.5)
                            .corner_radius(7),
                    )
                    .clicked()
                {
                    actions.copy_file_path = true;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(file_name)
                                .size(11.0)
                                .monospace()
                                .color(tokens.text_muted),
                        )
                        .truncate(),
                    )
                    .on_hover_text(displayed_path.display().to_string());
                });
            });
        }
    });

    // Agent Reports card (shown when an agent has submitted reports via MCP)
    if !data.missions[m_idx].reports.is_empty() {
        ui.add_space(12.0);
        let reports_t = transition_progress(
            ui.ctx(),
            egui::Id::unique(("wizard_agent_reports_enter", data.missions[m_idx].id)),
            data.missions[m_idx].reports.len() as u64,
            DURATION_MEDIUM,
        );
        with_slide_fade(ui, reports_t, egui::vec2(0.0, 10.0), |ui| {
            render_agent_reports_card(ui, tokens, &data.missions[m_idx].reports);
        });
    }

    ui.add_space(12.0);

    // Bottom Completion Card
    let is_done = data.missions[m_idx].status == MissionStatus::Done;
    section_card(ui, tokens, |ui| {
        ui.horizontal(|ui| {
            if ui
                .add(
                    StyledButton::new(tokens, "<- Back to Edit", ButtonTone::Secondary)
                        .font_size(12.5)
                        .corner_radius(9)
                        .min_size(egui::vec2(130.0, 36.0)),
                )
                .clicked()
            {
                actions.next_step = Some(WizardStep::Step2Checks);
            }

            right_aligned_horizontal(ui, "wizard_step3_completion_actions", |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;

                let done_label = if is_done {
                    "Reopen PR".to_string()
                } else {
                    format!("Mark PR Done  ({})", shortcut_label("D"))
                };
                let done_btn = if is_done {
                    StyledButton::new(tokens, done_label, ButtonTone::Secondary)
                        .font_size(13.0)
                        .strong()
                        .text_color(tokens.text_primary)
                        .corner_radius(9)
                        .min_size(egui::vec2(180.0, 36.0))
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
                    .min_size(egui::vec2(180.0, 36.0))
                };
                let done_resp = ui.add(done_btn);
                if done_resp.clicked() {
                    actions.toggle_done = Some(done_resp.rect.center());
                }

                if is_done
                    && ui
                        .add(
                            StyledButton::new(tokens, "+ Start Next PR", ButtonTone::Primary)
                                .font_size(12.5)
                                .strong()
                                .corner_radius(9)
                                .min_size(egui::vec2(140.0, 36.0)),
                        )
                        .clicked()
                {
                    actions.start_next_pr = true;
                }
            });
        });
    });
}

fn render_agent_reports_card(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    reports: &[crate::model::AgentReport],
) {
    section_card(ui, tokens, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Agent Reports")
                    .size(15.0)
                    .strong()
                    .color(tokens.text_primary),
            );
            badge_pill(
                ui,
                &format!("{} REPORT(S)", reports.len()),
                tokens.accent_sky,
            );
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
                .with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M")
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
                });
        }
    });
}

fn repo_verification_summary(repo: &RepoProfile) -> String {
    let notes = repo.verification_notes.trim();
    if !notes.is_empty() {
        return notes.to_string();
    }
    let mut legacy = Vec::new();
    if !repo.commands.test.trim().is_empty() {
        legacy.push(repo.commands.test.trim());
    }
    if !repo.commands.lint.trim().is_empty() {
        legacy.push(repo.commands.lint.trim());
    }
    if !legacy.is_empty() {
        return legacy.join(" · ");
    }
    "Agent auto-detects tests & checks from repo".to_string()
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
