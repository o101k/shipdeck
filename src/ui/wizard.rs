use std::path::{Path, PathBuf};

use egui::{
    Color32, CornerRadius, Frame, Margin, Pos2, RichText, ScrollArea, Sense, Shape, Stroke,
    StrokeKind, Ui,
};
use uuid::Uuid;

use crate::compiler::CompiledMission;
use crate::model::{
    AgentReport, CarriedDisposition, FindingSeverity, FocusChip, Mission, MissionStatus,
    OutputTab, Playbook, RepoProfile, ReportVerdict,
};
use crate::repo_inspect::{GitWorkspaceInfo, inspect_git_workspace, paths_match};
use crate::report_cli::parse_finding_spec;
use crate::storage::AppData;
use crate::worktree::{
    create_or_sync_origin_worktree, fetch_and_list_origin_branches, sync_worktree_to_origin,
};

use super::confirm_modal::{DeleteRequest, DeleteTarget};
use super::find_in_page::{FindAxis, searchable_scroll_area};
use super::icon::UiIcon;
use super::motion::{
    DURATION_FAST, DURATION_MEDIUM, anim_bool, anim_color, anim_rect, animated_disclosure,
    entrance_progress, paint_pulsing_status_dot, transition_progress, with_slide_fade,
};
use super::rich_editor::{
    RichEditorConfig, is_multiline_or_block_markdown, render_rich_markdown, rich_text_editor,
    starts_with_structured_block,
};
use super::theme::{ThemeTokens, blend_color, color_with_alpha};
use super::widgets::{
    ButtonTone, InteractiveCardStyle, StyledButton, badge_pill, claim_focus_slot,
    claim_form_entry_focus, consume_escape_in_workspace, enhance_checkbox_focus,
    enhance_standard_focus, handle_horizontal_group_arrows, interactive_card,
    interactive_card_labelled_by, optional_field_label, optional_tag, pill_chip,
    request_focus_slot, right_aligned_horizontal, section_card, shortcut_label,
};

const FOCUS_SLOT_ADD_REPO_TOGGLE: &str = "wizard_add_repo_toggle";
const FOCUS_SLOT_ADD_REPO_NAME: &str = "wizard_add_repo_name";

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

/// Returns `true` when the mission has at least one requirement, carried check,
/// focus area, or substantive playbook.
pub fn mission_has_step2_plan(
    mission: &Mission,
    playbooks: &[Playbook],
) -> bool {
    if mission.extra_checks.iter().any(|c| !c.trim().is_empty())
        || mission.has_active_carried_checks()
    {
        return true;
    }
    if !mission.is_fast_mode() && !mission.active_chip_ids.is_empty() {
        return true;
    }
    mission.resolve_playbook(playbooks).is_some_and(|playbook| {
        !playbook.instructions.trim().is_empty()
            || playbook.checklist.iter().any(|item| !item.trim().is_empty())
            || !playbook.output_notes.trim().is_empty()
    })
}

/// Returns a short user-facing reason when Step 2 (`2. Plan`) does not yet have anything to verify,
/// locking `Next: Prompt ->`, the `3. Prompt` stepper pill, and `Cmd/Ctrl+3`.
pub fn step2_lock_reason(
    mission: &Mission,
    playbooks: &[Playbook],
    draft_extra_check: &str,
) -> Option<&'static str> {
    if mission_has_step2_plan(mission, playbooks) {
        return None;
    }
    if !draft_extra_check.trim().is_empty() {
        return Some("Click Add to save your requirement to continue");
    }
    if mission.is_fast_mode() {
        Some("Add at least one requirement to continue")
    } else {
        Some("Add a requirement, focus area, or playbook to continue")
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
    pub wt_create_open: bool,
    pub wt_branch_query: String,
    pub wt_origin_branches: Vec<String>,
    pub wt_origin_branches_repo: Option<PathBuf>,
    pub wt_origin_error: Option<String>,
    last_rendered_step: Option<WizardStep>,
    last_rendered_mission: Option<Uuid>,
    step_slide_dir: f32,
    extra_check_add_gen: u64,
    last_added_check_idx: Option<usize>,
}

impl WizardState {
    /// Drops the cached git workspace inspection so the next Step 1 render re-scans from disk.
    pub fn invalidate_attached_git_cache(&mut self) {
        self.attached_git_cache_key = None;
        self.attached_git_cache = None;
    }

    pub fn reset_step2_editors(&mut self) {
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
    pub copy_text: Option<String>,
    pub toggle_done: Option<Pos2>,
    pub start_next_pr: bool,
    pub open_repos: bool,
    pub open_playbooks: bool,
    pub create_new_playbook: bool,
    pub edit_playbook: Option<Uuid>,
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
            copy_text: None,
            toggle_done: None,
            start_next_pr: false,
            open_repos: false,
            open_playbooks: false,
            create_new_playbook: false,
            edit_playbook: None,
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
                "Start a new mission directly in Fast Mode, or set up saved Repos and Playbooks first.",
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
                            StyledButton::new(tokens, "Manage Playbooks", ButtonTone::Ghost)
                                .font_size(11.5)
                                .corner_radius(7),
                        )
                        .clicked()
                    {
                        actions.open_playbooks = true;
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

    let active_pr_title = data.missions[m_idx].display_label(&data.playbooks, "New Mission");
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
        &data.playbooks,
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
    searchable_scroll_area(
        scroll,
        ui,
        "wizard_center_scroll",
        FindAxis::Vertical,
        |ui| {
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
        },
    );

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
        let repos_empty = data.repos.is_empty();
        // The grid borrows `data.repos` in place (no per-frame `Vec<RepoProfile>` clone) and only
        // records the clicked repo; the mission mutation happens after the borrow ends.
        let mut clicked_repo_id: Option<Uuid> = None;

        if repos_empty {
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
        for (pair_idx, pair) in data.repos.chunks(2).enumerate() {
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
                        clicked_repo_id = Some(repo.id);
                    }
                }
            });
            ui.add_space(8.0);
        }

        if let Some(repo_id) = clicked_repo_id {
            apply_repo_card_selection(data, m_idx, repo_id, state, tokens, actions);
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
                if repos_empty {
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
                                default_playbook_id: None,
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
            data.repos.iter().find(|r| r.id == rid).and_then(|r| {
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

/// Applies a Step 1 repo card click to mission `m_idx`: selects the repo, carries over its
/// default playbook / fresh-review default, and attaches its saved local folder (read-only git
/// inspection). Split out of the card loop so the loop can borrow `data.repos` in place.
fn apply_repo_card_selection(
    data: &mut AppData,
    m_idx: usize,
    repo_id: Uuid,
    state: &mut WizardState,
    tokens: &ThemeTokens,
    actions: &mut WizardActions,
) {
    let Some(repo) = data.repos.iter().find(|r| r.id == repo_id) else {
        return;
    };
    let Some(mission) = data.missions.get_mut(m_idx) else {
        return;
    };

    let repo_changed = mission.repo_id != Some(repo.id);
    mission.repo_id = Some(repo.id);
    if mission.playbook_id.is_none() || repo_changed {
        mission.playbook_id = repo.default_playbook_id;
        if let Some(default_id) = repo.default_playbook_id
            && let Some(playbook) = data
                .playbooks
                .iter()
                .find(|playbook| playbook.id == default_id)
        {
            mission.fresh_review = playbook.fresh_review;
        } else if repo_changed && repo.default_playbook_id.is_none() {
            mission.fresh_review = false;
        }
        state.reset_step2_editors();
    }

    let mut stay_for_worktree_choice = false;
    if let Some(saved_local) = &repo.local_path
        && mission.attached_repo_path.is_none()
        && saved_local.is_dir()
        && let Some(wt_count) =
            attach_local_folder_to_mission(mission, saved_local, state, tokens, actions)
        && wt_count > 1
    {
        stay_for_worktree_choice = true;
    }
    actions.dirty = true;
    if !stay_for_worktree_choice {
        actions.next_step = Some(WizardStep::Step2Checks);
    }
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
        state.wt_create_open = false;
        state.wt_branch_query.clear();
        state.wt_origin_error = None;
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
                    state.wt_create_open = false;
                    state.wt_branch_query.clear();
                    state.wt_origin_error = None;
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
                    let selected_idx = info.selected_checkout_index(mission);
                    let main_root = info.main_repo_root.clone();
                    let selected_linked = selected_idx
                        .and_then(|idx| info.worktrees.get(idx))
                        .filter(|wt| !wt.is_main)
                        .and_then(|wt| wt.branch.clone().map(|branch| (wt.path.clone(), branch)));

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.label(
                            RichText::new(heading)
                                .size(11.5)
                                .strong()
                                .color(tokens.text_secondary),
                        );
                        if main_root.is_some() {
                            right_aligned_horizontal(
                                ui,
                                ("wizard_origin_wt_hdr", mission.id),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    if let Some((wt_path, branch)) = selected_linked
                                        && ui
                                            .add(
                                                StyledButton::new(
                                                    tokens,
                                                    "Sync origin",
                                                    ButtonTone::Ghost,
                                                )
                                                .font_size(11.0)
                                                .corner_radius(7)
                                                .padding(egui::vec2(8.0, 3.0))
                                                .accessible_label(
                                                    "Sync selected worktree to its origin branch",
                                                ),
                                            )
                                            .on_hover_text(format!(
                                                "Force-reset '{branch}' to origin/{branch}"
                                            ))
                                            .clicked()
                                        && let Some(main_root) = main_root.as_deref()
                                    {
                                        sync_origin_worktree_for_mission(
                                            mission,
                                            main_root,
                                            &wt_path,
                                            &branch,
                                            state,
                                            tokens,
                                            actions,
                                        );
                                    }
                                    let open = state.wt_create_open;
                                    if ui
                                        .add(
                                            StyledButton::new(
                                                tokens,
                                                "+ Origin Worktree",
                                                ButtonTone::SoftAccent(tokens.accent_mint),
                                            )
                                            .disclosure_chevron(open)
                                            .font_size(11.0)
                                            .corner_radius(7)
                                            .padding(egui::vec2(8.0, 3.0))
                                            .accessible_label(
                                                "Checkout an origin branch as a local worktree",
                                            ),
                                        )
                                        .on_hover_text(
                                            "Create or reuse a worktree that hard-matches origin",
                                        )
                                        .clicked()
                                    {
                                        state.wt_create_open = !open;
                                    }
                                },
                            );
                        }
                    });
                    ui.add_space(5.0);

                    if let Some(main_root) = main_root.as_deref()
                        && state.wt_create_open
                    {
                        render_origin_worktree_panel(
                            ui, tokens, mission, main_root, state, actions,
                        );
                        ui.add_space(5.0);
                    }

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

/// Renders the inline "Checkout origin worktree" panel under the detected worktrees heading.
fn render_origin_worktree_panel(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    mission: &mut Mission,
    main_root: &Path,
    state: &mut WizardState,
    actions: &mut WizardActions,
) {
    if !state.wt_create_open {
        return;
    }

    if state.wt_origin_branches_repo.as_deref() != Some(main_root) {
        state.wt_origin_branches_repo = Some(main_root.to_path_buf());
        match fetch_and_list_origin_branches(main_root) {
            Ok(branches) => {
                state.wt_origin_branches = branches;
                state.wt_origin_error = None;
            }
            Err(err) => {
                state.wt_origin_branches.clear();
                state.wt_origin_error = Some(err);
            }
        }
    }

    let mut fetch_clicked = false;
    let mut create_clicked = false;
    let mut selected_branch: Option<String> = None;

    Frame::new()
        .fill(tokens.bg_surface)
        .stroke(Stroke::new(
            1.0,
            color_with_alpha(tokens.accent_mint, if tokens.is_dark { 110 } else { 90 }),
        ))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(9))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                RichText::new(
                    "Checkout an origin branch into a local worktree that hard-matches the remote.",
                )
                .size(11.0)
                .color(tokens.text_muted),
            );
            ui.add_space(5.0);

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let branch_resp = ui.add(
                    egui::TextEdit::singleline(&mut state.wt_branch_query)
                        .id_salt(("wizard_wt_branch_query", mission.id))
                        .hint_text("origin branch (e.g. feat/my-pr)")
                        .desired_width((ui.available_width() - 180.0).max(150.0))
                        .margin(Margin::symmetric(9, 5)),
                );
                branch_resp.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::TextInput,
                        ui.is_enabled(),
                        "Origin branch to checkout",
                    )
                });
                enhance_standard_focus(ui, &branch_resp, 6, tokens);
                if branch_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    create_clicked = true;
                }

                if ui
                    .add(
                        StyledButton::new(tokens, "Fetch", ButtonTone::Ghost)
                            .font_size(11.0)
                            .corner_radius(7)
                            .padding(egui::vec2(8.0, 3.0))
                            .accessible_label("Fetch origin branches"),
                    )
                    .on_hover_text("git fetch origin --prune")
                    .clicked()
                {
                    fetch_clicked = true;
                }

                if ui
                    .add(
                        StyledButton::new(
                            tokens,
                            "Create & Match",
                            ButtonTone::SoftAccent(tokens.accent_mint),
                        )
                        .font_size(11.5)
                        .strong()
                        .corner_radius(7)
                        .padding(egui::vec2(9.0, 3.0))
                        .accessible_label("Create worktree and match origin"),
                    )
                    .on_hover_text("Create (or reuse) the worktree and hard-reset it to origin")
                    .clicked()
                {
                    create_clicked = true;
                }
            });

            let matches = origin_branch_matches(&state.wt_origin_branches, &state.wt_branch_query);
            if !matches.is_empty() {
                ui.add_space(5.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(5.0, 4.0);
                    for branch in matches {
                        if ui
                            .add(
                                StyledButton::new(
                                    tokens,
                                    format!("origin/{branch}"),
                                    ButtonTone::Ghost,
                                )
                                .font_size(10.5)
                                .corner_radius(6)
                                .padding(egui::vec2(7.0, 2.5))
                                .accessible_label(format!("Use origin branch {branch}")),
                            )
                            .clicked()
                        {
                            selected_branch = Some(branch);
                        }
                    }
                });
            }

            if let Some(err) = &state.wt_origin_error {
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(err)
                            .size(10.5)
                            .color(tokens.accent_coral),
                    )
                    .wrap(),
                );
            }
        });

    if let Some(branch) = selected_branch {
        state.wt_branch_query = branch;
    }

    if fetch_clicked {
        match fetch_and_list_origin_branches(main_root) {
            Ok(branches) => {
                state.wt_origin_branches = branches;
                state.wt_origin_error = None;
            }
            Err(err) => {
                state.wt_origin_branches.clear();
                state.wt_origin_error = Some(err.clone());
                actions.toast = Some((err, tokens.accent_coral));
            }
        }
    }

    if create_clicked {
        create_origin_worktree_for_mission(mission, main_root, state, tokens, actions);
    }
}

/// Returns up to 8 `origin/*` branches matching `query` (case-insensitive substring).
fn origin_branch_matches(branches: &[String], query: &str) -> Vec<String> {
    let needle = query.trim().to_ascii_lowercase();
    branches
        .iter()
        .filter(|branch| {
            needle.is_empty()
                || branch.to_ascii_lowercase().contains(needle.as_str())
                || format!("origin/{}", branch.to_ascii_lowercase()).contains(needle.as_str())
        })
        .take(8)
        .cloned()
        .collect()
}

/// Creates or reuses an `origin`-tracking worktree and points the mission at it.
fn create_origin_worktree_for_mission(
    mission: &mut Mission,
    main_root: &Path,
    state: &mut WizardState,
    tokens: &ThemeTokens,
    actions: &mut WizardActions,
) {
    let query = state.wt_branch_query.clone();
    match create_or_sync_origin_worktree(main_root, &query) {
        Ok(outcome) => {
            match inspect_git_workspace(main_root) {
                Ok(info) => {
                    let matched_idx = info
                        .worktrees
                        .iter()
                        .position(|wt| paths_match(&wt.path, &outcome.worktree_path));
                    if let Some(wt) = matched_idx.and_then(|idx| info.worktrees.get(idx)) {
                        info.apply_checkout_to_mission(mission, wt);
                    } else {
                        mission.worktree_path = Some(outcome.worktree_path.clone());
                        mission.branch = outcome.branch.clone();
                    }
                    let key_path = mission
                        .attached_repo_path
                        .clone()
                        .unwrap_or_else(|| main_root.to_path_buf());
                    state.attached_repo_path_buf = key_path.display().to_string();
                    state.attached_git_cache_key = Some((mission.id, key_path));
                    state.attached_git_cache = Some(Ok(info));
                    state.wt_origin_error = None;
                }
                Err(err) => {
                    state.attached_git_cache_key = None;
                    state.attached_git_cache = None;
                    state.wt_origin_error = Some(err);
                }
            }
            state.wt_create_open = false;
            state.wt_branch_query.clear();
            actions.dirty = true;
            let verb = if outcome.reused_existing {
                "Synced"
            } else {
                "Checked out"
            };
            let branch_label = outcome.branch;
            actions.toast = Some((
                format!("{verb} '{branch_label}' matching origin"),
                tokens.accent_mint,
            ));
        }
        Err(err) => {
            state.wt_origin_error = Some(err.clone());
            actions.toast = Some((err, tokens.accent_coral));
        }
    }
}

/// Force-syncs the selected linked worktree to its `origin` branch and refreshes the caches.
fn sync_origin_worktree_for_mission(
    mission: &mut Mission,
    main_root: &Path,
    worktree_path: &Path,
    branch: &str,
    state: &mut WizardState,
    tokens: &ThemeTokens,
    actions: &mut WizardActions,
) {
    match sync_worktree_to_origin(main_root, worktree_path, branch) {
        Ok(()) => {
            refresh_attached_git_inspection(mission, main_root, state);
            actions.dirty = true;
            actions.toast = Some((format!("Synced '{branch}' to origin"), tokens.accent_mint));
        }
        Err(err) => {
            actions.toast = Some((format!("Sync failed: {err}"), tokens.accent_coral));
        }
    }
}

/// Re-inspects `root`, keeping the mission's currently selected checkout when possible.
fn refresh_attached_git_inspection(mission: &mut Mission, root: &Path, state: &mut WizardState) {
    match inspect_git_workspace(root) {
        Ok(info) => {
            let selected_idx = info.selected_checkout_index(mission);
            if let Some(wt) = selected_idx.and_then(|idx| info.worktrees.get(idx)) {
                info.apply_checkout_to_mission(mission, wt);
            }
            let key_path = mission
                .attached_repo_path
                .clone()
                .unwrap_or_else(|| root.to_path_buf());
            state.attached_repo_path_buf = key_path.display().to_string();
            state.attached_git_cache_key = Some((mission.id, key_path));
            state.attached_git_cache = Some(Ok(info));
        }
        Err(err) => {
            state.attached_git_cache_key = Some((mission.id, root.to_path_buf()));
            state.attached_git_cache = Some(Err(err));
        }
    }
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

    // Borrow the playbooks in place; only the mission is mutated below.
    let playbooks: &[Playbook] = &data.playbooks;
    let mission = &mut data.missions[m_idx];
    section_card(ui, tokens, |ui| {
        ui.label(
            RichText::new("Plan")
                .size(18.0)
                .family(super::theme::semibold_family())
                .color(tokens.text_primary),
        );
        ui.add_space(3.0);
        ui.label(
            RichText::new("Add at least one requirement, focus area, or playbook to unlock Prompt.")
                .size(12.0)
                .color(tokens.text_muted),
        );
        ui.add_space(12.0);

        render_extra_checks_section(
            ui,
            tokens,
            mission,
            state,
            actions,
            "Requirements & Checks",
            "Add a concrete outcome or verification criterion.",
            true,
            false,
        );
        render_carried_checks_section(ui, tokens, mission, state, actions);
        render_carried_notes_section(ui, tokens, mission, actions);

        ui.add_space(10.0);
        ui.label(
            RichText::new("Focus Areas")
                .size(12.5)
                .strong()
                .color(tokens.text_secondary),
        );
        ui.add_space(5.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 5.0);
            for chip in chips_catalog {
                let selected = mission.active_chip_ids.iter().any(|id| id == &chip.id);
                if pill_chip(ui, tokens, &chip.label, selected, tokens.accent_primary).clicked() {
                    if selected {
                        mission.active_chip_ids.retain(|id| id != &chip.id);
                    } else {
                        mission.active_chip_ids.push(chip.id.clone());
                    }
                    actions.dirty = true;
                }
            }
        });

        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Playbook")
                    .size(12.5)
                    .strong()
                    .color(tokens.text_secondary),
            );
            optional_tag(ui, tokens);
            right_aligned_horizontal(ui, ("wizard_playbook_actions", mission.id), |ui| {
                if ui
                    .add(StyledButton::new(tokens, "Manage Playbooks", ButtonTone::Ghost).font_size(11.0))
                    .clicked()
                {
                    actions.open_playbooks = true;
                }
                if ui
                    .add(StyledButton::new(tokens, "+ New Playbook", ButtonTone::Secondary).font_size(11.0))
                    .clicked()
                {
                    actions.create_new_playbook = true;
                }
            });
        });
        ui.add_space(5.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 5.0);
            for playbook in playbooks {
                let selected = mission.playbook_id == Some(playbook.id);
                let playbook_name = if playbook.name.trim().is_empty() {
                    "Untitled Playbook"
                } else {
                    playbook.name.trim()
                };
                if pill_chip(
                    ui,
                    tokens,
                    playbook_name,
                    selected,
                    tokens.accent_amber,
                )
                .clicked()
                {
                    if selected {
                        mission.playbook_id = None;
                    } else {
                        mission.playbook_id = Some(playbook.id);
                        mission.fresh_review = playbook.fresh_review;
                    }
                    actions.dirty = true;
                }
            }
        });
        if let Some(playbook) = mission.resolve_playbook(playbooks) {
            ui.add_space(5.0);
            ui.horizontal(|ui| {
                let checklist_count = playbook
                    .checklist
                    .iter()
                    .filter(|item| !item.trim().is_empty())
                    .count();
                ui.label(
                    RichText::new(format!(
                        "{} checklist item{}",
                        checklist_count,
                        if checklist_count == 1 { "" } else { "s" }
                    ))
                    .size(11.5)
                    .color(tokens.text_muted),
                );
                if playbook.fresh_review {
                    badge_pill(ui, "Fresh review", tokens.accent_mint);
                }
                right_aligned_horizontal(ui, ("wizard_edit_playbook", playbook.id), |ui| {
                    if ui
                        .add(StyledButton::new(tokens, "Edit", ButtonTone::Ghost).font_size(10.5))
                        .clicked()
                    {
                        actions.edit_playbook = Some(playbook.id);
                    }
                });
            });
        }

        ui.add_space(12.0);
        let lock_reason = step2_lock_reason(mission, playbooks, &state.new_extra_check);
        let can_continue = lock_reason.is_none();
        ui.horizontal(|ui| {
            if ui
                .add(
                    StyledButton::new(tokens, "Back", ButtonTone::Secondary)
                        .leading_icon(UiIcon::arrow_left())
                        .font_size(12.5)
                        .corner_radius(9)
                        .min_size(egui::vec2(96.0, 36.0))
                        .accessible_label("Back"),
                )
                .clicked()
            {
                actions.next_step = Some(WizardStep::Step1Repo);
            }

            right_aligned_horizontal(ui, "wizard_step2_bottom_nav_actions", |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if let Some(reason) = lock_reason {
                    ui.label(RichText::new(reason).size(11.5).color(tokens.accent_amber));
                }
                let mut next_resp = ui.add_enabled(
                    can_continue,
                    StyledButton::new(tokens, "Next: Prompt", ButtonTone::Primary)
                        .trailing_icon(UiIcon::arrow_right())
                        .font_size(13.0)
                        .strong()
                        .corner_radius(9)
                        .min_size(egui::vec2(150.0, 36.0))
                        .accessible_label("Next: Prompt"),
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
    let playbooks: &[Playbook] = &data.playbooks;
    let mission = &mut data.missions[m_idx];
    section_card(ui, tokens, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Plan")
                    .size(18.0)
                    .family(super::theme::semibold_family())
                    .color(tokens.text_primary),
            );
            badge_pill(ui, "FAST", tokens.accent_mint);
        });
        ui.add_space(3.0);
        ui.label(
            RichText::new("Add at least one requirement to unlock Prompt.")
                .size(12.0)
                .color(tokens.text_muted),
        );
        ui.add_space(12.0);
        render_extra_checks_section(
            ui,
            tokens,
            mission,
            state,
            actions,
            "Requirements & Checks",
            "Add a concrete outcome or verification criterion.",
            true,
            false,
        );
        render_carried_checks_section(ui, tokens, mission, state, actions);
        render_carried_notes_section(ui, tokens, mission, actions);
        ui.add_space(12.0);
        let lock_reason = step2_lock_reason(mission, playbooks, &state.new_extra_check);
        let can_continue = lock_reason.is_none();
        ui.horizontal(|ui| {
            if ui
                .add(
                    StyledButton::new(tokens, "Back", ButtonTone::Secondary)
                        .leading_icon(UiIcon::arrow_left())
                        .font_size(12.5)
                        .corner_radius(9)
                        .min_size(egui::vec2(96.0, 36.0))
                        .accessible_label("Back"),
                )
                .clicked()
            {
                actions.next_step = Some(WizardStep::Step1Repo);
            }

            right_aligned_horizontal(ui, "wizard_step2_fast_bottom_nav_actions", |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if let Some(reason) = lock_reason {
                    ui.label(RichText::new(reason).size(11.5).color(tokens.accent_amber));
                }
                let mut next_resp = ui.add_enabled(
                    can_continue,
                    StyledButton::new(tokens, "Next: Prompt", ButtonTone::Primary)
                        .trailing_icon(UiIcon::arrow_right())
                        .font_size(13.0)
                        .strong()
                        .corner_radius(9)
                        .min_size(egui::vec2(150.0, 36.0))
                        .accessible_label("Next: Prompt"),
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
    ui.horizontal(|ui| {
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
        if !mission.extra_checks.is_empty() {
            right_aligned_horizontal(ui, ("wizard_extra_checks_hdr_copy", mission.id), |ui| {
                if ui
                    .add(
                        StyledButton::new(tokens, "Copy all", ButtonTone::Ghost)
                            .font_size(10.5)
                            .text_color(tokens.text_muted)
                            .selected_accent(tokens.accent_primary)
                            .corner_radius(6)
                            .padding(egui::vec2(6.0, 2.0))
                            .accessible_label("Copy all requirements"),
                    )
                    .on_hover_text("Copy all requirements from this pass")
                    .clicked()
                {
                    let joined = mission
                        .extra_checks
                        .iter()
                        .map(|c| format!("- {}", c.trim()))
                        .collect::<Vec<_>>()
                        .join("\n");
                    actions.copy_text = Some(joined);
                    actions.toast = Some(("Copied requirements".to_string(), tokens.accent_sky));
                }
            });
        }
    });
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
                            let content_w = (ui.available_width() - 170.0).max(130.0);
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
                                    .add(
                                        StyledButton::new(tokens, "Copy", ButtonTone::Ghost)
                                            .font_size(11.0)
                                            .text_color(tokens.text_muted)
                                            .selected_accent(tokens.accent_sky)
                                            .corner_radius(6)
                                            .min_size(egui::vec2(38.0, 22.0))
                                            .padding(egui::vec2(6.0, 2.0))
                                            .accessible_label(format!(
                                                "Copy item {}",
                                                idx + 1
                                            )),
                                    )
                                    .on_hover_text("Copy")
                                    .clicked()
                                {
                                    actions.copy_text = Some(check.clone());
                                    actions.toast =
                                        Some(("Copied".to_string(), tokens.accent_sky));
                                }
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
    let mission_playbook = data.missions[m_idx].resolve_playbook(&data.playbooks);
    let is_fast = data.missions[m_idx].is_fast_mode();
    let resolved_repo_name = data.missions[m_idx]
        .resolve_repo(&data.repos)
        .map(|repo| repo.name.trim())
        .filter(|name| !name.is_empty())
        .map(str::to_string);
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

        // Compact summary of the mission context and active planning metadata.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            if is_fast {
                badge_pill(ui, "Fast", tokens.accent_mint);
            }
            if let Some(name) = &resolved_repo_name {
                badge_pill(ui, name, tokens.accent_primary);
            }
            if let Some(playbook) = mission_playbook {
                let name = if playbook.name.trim().is_empty() {
                    "Untitled Playbook"
                } else {
                    playbook.name.trim()
                };
                badge_pill(ui, name, tokens.accent_amber);
            }
            if !mission.active_chip_ids.is_empty() {
                badge_pill(
                    ui,
                    &format!("{} focus", mission.active_chip_ids.len()),
                    tokens.accent_sky,
                );
            }
            let requirements = mission.extra_checks.iter().filter(|check| !check.trim().is_empty()).count();
            if requirements > 0 {
                let label = if requirements == 1 {
                    "1 requirement".to_string()
                } else {
                    format!("{requirements} requirements")
                };
                badge_pill(ui, &label, tokens.accent_mint);
            }
            if mission.plan_before_editing {
                badge_pill(ui, "Plan first", tokens.accent_primary);
            }
            if mission.fresh_review {
                badge_pill(ui, "Fresh review", tokens.accent_mint);
            }
        });

        ui.add_space(12.0);

        // Short / Full / .md preview selector.
        ui.horizontal_wrapped(|ui| {
            Frame::new()
                .fill(tokens.bg_input)
                .stroke(Stroke::new(1.0, tokens.border_subtle))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::same(3))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                        let fill_slot = ui.painter().add(Shape::Noop);
                        let stroke_slot = ui.painter().add(Shape::Noop);
                        let mut active_rect = None;
                        let modes = [
                            (OutputTab::OneLiner, "Short"),
                            (OutputTab::FullPrompt, "Full"),
                            (OutputTab::MissionMarkdown, ".md File"),
                        ];
                        let mut mode_items = Vec::with_capacity(modes.len());
                        for (tab, label) in modes {
                            let active = *output_tab == tab;
                            let response = ui.add(
                                StyledButton::new(tokens, label, ButtonTone::Ghost)
                                    .font_size(11.5)
                                    .selected(active)
                                    .managed_selected_bg(true)
                                    .corner_radius(6)
                                    .padding(egui::vec2(10.0, 5.0)),
                            );
                            if tab == OutputTab::OneLiner {
                                claim_form_entry_focus(ui, &response);
                            }
                            if active {
                                active_rect = Some(response.rect);
                            }
                            mode_items.push((response.id, response.enabled()));
                            if response.clicked() {
                                *output_tab = tab;
                            }
                        }
                        if let Some(rect) = active_rect {
                            let gliding = anim_rect(
                                ui.ctx(),
                                egui::Id::unique("wizard_output_tab_pill"),
                                rect,
                                DURATION_FAST,
                            );
                            let radius = CornerRadius::same(6);
                            ui.painter().set(fill_slot, Shape::rect_filled(gliding, radius, tokens.bg_surface_elevated));
                            ui.painter().set(
                                stroke_slot,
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
                        searchable_scroll_area(
                            ScrollArea::vertical()
                                .id_salt("wizard_step4_preview_scroll")
                                .max_height(185.0)
                                .min_scrolled_height(145.0)
                                .auto_shrink([false, false]),
                            ui,
                            "wizard_step4_preview_scroll",
                            FindAxis::Vertical,
                            |ui| {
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
                            },
                        );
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
                        StyledButton::new(tokens, "Copy Full Prompt", ButtonTone::Secondary)
                            .font_size(11.5)
                            .corner_radius(7),
                    )
                    .on_hover_text(format!("Copy Full Prompt (Shift+{})", shortcut_label("Enter")));
                if full_resp.clicked() {
                    actions.copy_full_prompt = Some(full_resp.rect.center());
                }

                if ui
                    .add(
                        StyledButton::new(tokens, "Copy File Path", ButtonTone::Secondary)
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
                        "Adds a `shipdeck report` command so the agent can send structured verdicts, findings, or task/environment blockers back to ShipDeck.",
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
                    StyledButton::new(tokens, "+ Save Repo Lesson", ButtonTone::Ghost)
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
    let total_count = mission.carried_checks.len();
    let active_count = mission.active_carried_check_count();

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(
            RichText::new("From Previous Passes")
                .size(12.5)
                .strong()
                .color(tokens.text_secondary),
        );
        let count_text = if active_count < total_count {
            format!("{active_count}/{total_count}")
        } else {
            format!("{total_count}")
        };
        badge_pill(ui, &count_text, tokens.accent_primary);

        right_aligned_horizontal(ui, ("wizard_carried_checks_hdr_copy", mission.id), |ui| {
            if ui
                .add(
                    StyledButton::new(tokens, "Copy all", ButtonTone::Ghost)
                        .font_size(10.5)
                        .text_color(tokens.text_muted)
                        .selected_accent(tokens.accent_primary)
                        .corner_radius(6)
                        .padding(egui::vec2(6.0, 2.0))
                        .accessible_label("Copy all previous pass items"),
                )
                .on_hover_text("Copy all items from previous passes")
                .clicked()
            {
                let joined = mission
                    .carried_checks
                    .iter()
                    .map(|c| format!("- {}", c.text.trim()))
                    .collect::<Vec<_>>()
                    .join("\n");
                actions.copy_text = Some(joined);
                actions.toast = Some(("Copied previous pass items".to_string(), tokens.accent_sky));
            }
        });
    });
    ui.add_space(5.0);

    let mut toggle_idx: Option<(usize, bool)> = None;
    let mut start_edit_idx: Option<usize> = None;
    let mut save_edit: Option<(usize, String)> = None;
    let mut cancel_edit = false;

    for (idx, item) in mission.carried_checks.iter().enumerate() {
        let is_editing = state.editing_carried_check_idx == Some(idx);
        let is_included = item.disposition.is_active();
        let from_pass = item.from_pass.max(1);

        Frame::new()
            .fill(if !is_included && !is_editing {
                tokens.bg_input
            } else {
                tokens.bg_surface_elevated
            })
            .stroke(Stroke::new(
                if is_editing { 1.4 } else { 1.0 },
                if is_editing {
                    tokens.accent_primary
                } else if !is_included {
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
                        badge_pill(ui, &format!("Pass {from_pass}"), tokens.accent_primary);
                        ui.label(
                            RichText::new(format!("Edit item #{}", idx + 1))
                                .size(11.5)
                                .strong()
                                .color(tokens.accent_primary),
                        );
                    });
                    ui.add_space(5.0);
                    let edit_acc_label = format!("Edit Previous Pass Item {}", idx + 1);
                    let edit_resp = rich_text_editor(
                        ui,
                        tokens,
                        ("wizard_edit_carried_check", mission.id),
                        &mut state.editing_carried_check_buf,
                        RichEditorConfig::new("Edit item...", 3)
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
                                            .accessible_label("Cancel previous pass item edit"),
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
                                            .accessible_label("Save previous pass item edit"),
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
                        let mut checked = is_included;
                        let cb_resp = ui
                            .checkbox(
                                &mut checked,
                                RichText::new(format!("Pass {from_pass}"))
                                    .size(10.5)
                                    .strong()
                                    .color(if is_included {
                                        tokens.accent_primary
                                    } else {
                                        tokens.text_muted
                                    }),
                            )
                            .on_hover_text(if is_included {
                                "Included from previous pass (uncheck to skip in this pass)"
                            } else {
                                "Skipped in this pass (check to include)"
                            });
                        let cb_label = format!(
                            "Include previous pass item {} (Pass {from_pass})",
                            idx + 1
                        );
                        cb_resp.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::Role::CheckBox,
                                ui.is_enabled(),
                                checked,
                                &cb_label,
                            )
                        });
                        enhance_checkbox_focus(ui, &cb_resp, tokens);
                        if cb_resp.changed() {
                            toggle_idx = Some((idx, checked));
                        }

                        let content_w = (ui.available_width() - 114.0).max(120.0);
                        ui.allocate_ui_with_layout(
                            egui::vec2(content_w, 0.0),
                            egui::Layout::top_down(egui::Align::LEFT),
                            |ui| {
                                if !is_included {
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
                                    StyledButton::new(tokens, "Copy", ButtonTone::Ghost)
                                        .font_size(11.0)
                                        .text_color(tokens.text_muted)
                                        .selected_accent(tokens.accent_sky)
                                        .corner_radius(6)
                                        .min_size(egui::vec2(38.0, 22.0))
                                        .padding(egui::vec2(6.0, 2.0))
                                        .accessible_label(format!(
                                            "Copy previous pass item {}",
                                            idx + 1
                                        )),
                                )
                                .on_hover_text("Copy")
                                .clicked()
                            {
                                actions.copy_text = Some(item.text.clone());
                                actions.toast =
                                    Some(("Copied".to_string(), tokens.accent_sky));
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
                                            "Edit previous pass item {}",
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
                                            "Remove previous pass item {}",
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
                                        "Remove item?",
                                        &item.text,
                                        "Removes this item from this pass (earlier passes stay unchanged).",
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

    if let Some((idx, included)) = toggle_idx
        && idx < mission.carried_checks.len()
    {
        mission.carried_checks[idx].disposition = if included {
            CarriedDisposition::StillStands
        } else {
            CarriedDisposition::Settled
        };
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

fn render_carried_notes_section(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    mission: &mut Mission,
    actions: &mut WizardActions,
) {
    if mission.carried_notes.is_empty() {
        return;
    }

    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Notes from Previous Passes")
                .size(12.0)
                .strong()
                .color(tokens.text_secondary),
        );
        right_aligned_horizontal(ui, ("wizard_carried_notes_clear", mission.id), |ui| {
            if ui
                .add(
                    StyledButton::new(tokens, "Clear", ButtonTone::Ghost)
                        .font_size(10.5)
                        .text_color(tokens.text_muted)
                        .corner_radius(5)
                        .padding(egui::vec2(6.0, 2.0)),
                )
                .on_hover_text("Remove all notes carried from earlier passes")
                .clicked()
            {
                mission.carried_notes.clear();
                actions.dirty = true;
            }
        });
    });
    ui.add_space(4.0);

    let mut remove_note_idx = None;
    for (idx, note) in mission.carried_notes.iter().enumerate() {
        Frame::new()
            .fill(tokens.bg_surface_elevated)
            .stroke(Stroke::new(0.9, tokens.border_subtle))
            .corner_radius(CornerRadius::same(7))
            .inner_margin(Margin::symmetric(9, 5))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    badge_pill(
                        ui,
                        &format!("Pass {}", note.from_pass.max(1)),
                        tokens.accent_primary,
                    );
                    let text_w = (ui.available_width() - 72.0).max(120.0);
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
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        if ui
                            .add(
                                StyledButton::new(tokens, "Copy", ButtonTone::Ghost)
                                    .font_size(10.5)
                                    .text_color(tokens.text_muted)
                                    .selected_accent(tokens.accent_sky)
                                    .corner_radius(5)
                                    .min_size(egui::vec2(36.0, 20.0))
                                    .padding(egui::vec2(5.0, 1.0))
                                    .accessible_label(format!(
                                        "Copy previous pass note {}",
                                        idx + 1
                                    )),
                            )
                            .on_hover_text("Copy")
                            .clicked()
                        {
                            actions.copy_text = Some(note.text.clone());
                            actions.toast = Some(("Copied".to_string(), tokens.accent_sky));
                        }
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
                            .on_hover_text("Remove from this pass")
                            .clicked()
                        {
                            remove_note_idx = Some(idx);
                        }
                    });
                });
            });
        ui.add_space(3.0);
    }
    if let Some(idx) = remove_note_idx {
        mission.carried_notes.remove(idx);
        actions.dirty = true;
    }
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
                                .hint_text("Agent")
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
                                        "Create Fix Pass",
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
