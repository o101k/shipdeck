use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use egui::{
    Color32, CornerRadius, Frame, Margin, Modifiers, Order, Pos2, RichText, ScrollArea, Sense,
    Shadow, Shape, Stroke, StrokeKind, Ui,
};
use uuid::Uuid;

use crate::compiler::CompiledMission;
use crate::model::mission::{PendingEdit, TaskDraft};
use crate::model::{
    AgentReport, AppSettings, CarriedCheck, CarriedDisposition, CarriedNote, FindingSeverity,
    FocusChip, Mission, MissionStatus, OpenTarget, OpenTargetKind, OutputTab, Playbook,
    RepoProfile, ReportFinding, ReportVerdict, default_selected_finding_indices,
    is_mission_group_done_in, prompt_stats,
};
use crate::open_in::{
    LaunchOutcome, WorktreeLaunchContext, is_open_target_available, launch_open_target,
    parse_args_template, shell_cd_command,
};
use crate::repo_inspect::{GitWorkspaceInfo, inspect_git_workspace, paths_match};
use crate::report_cli::parse_finding_spec;
use crate::storage::AppData;
use crate::worktree::{
    WorktreeCheckoutOutcome, WorktreeHealth, create_new_branch_worktree,
    create_or_sync_origin_worktree, fetch_and_list_origin_branches, force_remove_worktree,
    inspect_worktree_health, sync_worktree_to_origin,
};

use super::confirm_modal::{DeleteRequest, DeleteTarget};
use super::find_in_page::{FindAxis, searchable_scroll_area};
use super::icon::UiIcon;
use super::motion::{
    DURATION_FAST, DURATION_MEDIUM, anim_bool, anim_color, anim_rect, animated_disclosure,
    paint_pulsing_status_dot, transition_progress, with_slide_fade,
};
use super::rich_editor::{RichEditorConfig, render_rich_markdown, rich_text_editor};
use super::sortable_list::apply_reorder;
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

pub use crate::model::WizardStep;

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
    if !draft_extra_check.trim().is_empty() {
        return Some("Click Add to save your requirement to continue");
    }
    if mission_has_step2_plan(mission, playbooks) {
        return None;
    }
    if mission.is_fast_mode() {
        Some("Add at least one requirement to continue")
    } else {
        Some("Add a requirement, focus area, or playbook to continue")
    }
}

struct FetchBranchesResult {
    main_root: PathBuf,
    show_error_toast: bool,
    result: Result<Vec<String>, String>,
}

enum WorktreeMutationKind {
    Create {
        branch_label: String,
    },
    CreateNewBranch {
        branch_label: String,
    },
    Sync {
        branch_label: String,
    },
    Remove {
        worktree_path: PathBuf,
        branch_label: String,
    },
}

type CreatedWorktreePayload = (WorktreeCheckoutOutcome, Result<GitWorkspaceInfo, String>);

enum WorktreeMutationOutcome {
    Created {
        mission_id: Uuid,
        main_root: PathBuf,
        outcome: Result<CreatedWorktreePayload, String>,
    },
    CreatedNewBranch {
        mission_id: Uuid,
        main_root: PathBuf,
        outcome: Result<CreatedWorktreePayload, String>,
    },
    Synced {
        mission_id: Uuid,
        main_root: PathBuf,
        branch: String,
        outcome: Result<Result<GitWorkspaceInfo, String>, String>,
    },
    Removed {
        mission_id: Uuid,
        main_root: PathBuf,
        worktree_path: PathBuf,
        branch: String,
        outcome: Result<Result<GitWorkspaceInfo, String>, String>,
    },
}

pub struct WizardState {
    pub add_repo_open: bool,
    pub new_repo_name: String,
    pub new_repo_guidance: String,
    pub checks: super::check_list::CheckList,
    pub new_repo_checks: super::verification::VerificationEditor,
    pub editing_carried_check_idx: Option<usize>,
    pub editing_carried_check_buf: String,
    pub add_report_open: bool,
    pub draft_report_agent: String,
    pub draft_report_verdict: ReportVerdict,
    pub draft_report_summary: String,
    pub draft_report_finding: String,
    pub draft_finding_severity: FindingSeverity,
    pub draft_finding_title: String,
    pub draft_finding_location: String,
    pub draft_finding_details: String,
    pub draft_report_findings: Vec<ReportFinding>,
    pub scroll_to_report: Option<(Uuid, Uuid)>,
    pub report_selected_findings: HashMap<Uuid, BTreeSet<usize>>,
    pub verification: super::verification::VerificationEditor,
    pub attached_repo_path_buf: String,
    attached_repo_buf_mission: Option<Uuid>,
    attached_git_cache_key: Option<(Uuid, PathBuf)>,
    attached_git_cache: Option<Result<GitWorkspaceInfo, String>>,
    wt_health_cache: HashMap<PathBuf, WorktreeHealth>,
    wt_health_rx: Option<Receiver<Vec<(PathBuf, WorktreeHealth)>>>,
    wt_health_in_flight: bool,
    wt_health_probe_key: Option<(Uuid, PathBuf, String)>,
    pub wt_create_open: bool,
    pub wt_branch_query: String,
    pub wt_origin_branches: Vec<String>,
    pub wt_origin_branches_repo: Option<PathBuf>,
    pub wt_origin_error: Option<String>,
    pub wt_new_branch_open: bool,
    pub wt_new_branch_name: String,
    pub wt_new_branch_error: Option<String>,
    wt_fetch_rx: Option<Receiver<FetchBranchesResult>>,
    wt_fetch_repo: Option<PathBuf>,
    wt_mutation_rx: Option<Receiver<WorktreeMutationOutcome>>,
    wt_mutation_kind: Option<WorktreeMutationKind>,
    pub open_wt_menu_path: Option<PathBuf>,
    open_wt_menu_anchor: Option<Pos2>,
    wt_menu_opened_this_frame: bool,
    pub open_in_menu_open: bool,
    open_in_menu_anchor: Option<Pos2>,
    open_in_menu_opened_this_frame: bool,
    open_in_manage_open: bool,
    open_in_draft_label: String,
    open_in_draft_program: String,
    open_in_draft_args: String,
    open_in_availability: Vec<(String, bool)>,
    open_in_rx: Option<Receiver<Result<LaunchOutcome, String>>>,
    open_in_busy_label: Option<String>,
    pub preview_expanded: bool,
    last_rendered_step: Option<WizardStep>,
    last_rendered_mission: Option<Uuid>,
    step_slide_dir: f32,
}

impl Default for WizardState {
    fn default() -> Self {
        Self {
            add_repo_open: false,
            new_repo_name: String::new(),
            new_repo_guidance: String::new(),
            checks: Default::default(),
            new_repo_checks: Default::default(),
            editing_carried_check_idx: None,
            editing_carried_check_buf: String::new(),
            add_report_open: false,
            draft_report_agent: String::new(),
            draft_report_verdict: ReportVerdict::default(),
            draft_report_summary: String::new(),
            draft_report_finding: String::new(),
            draft_finding_severity: FindingSeverity::Major,
            draft_finding_title: String::new(),
            draft_finding_location: String::new(),
            draft_finding_details: String::new(),
            draft_report_findings: Vec::new(),
            scroll_to_report: None,
            report_selected_findings: HashMap::new(),
            verification: Default::default(),
            attached_repo_path_buf: String::new(),
            attached_repo_buf_mission: None,
            attached_git_cache_key: None,
            attached_git_cache: None,
            wt_health_cache: HashMap::new(),
            wt_health_rx: None,
            wt_health_in_flight: false,
            wt_health_probe_key: None,
            wt_create_open: false,
            wt_branch_query: String::new(),
            wt_origin_branches: Vec::new(),
            wt_origin_branches_repo: None,
            wt_origin_error: None,
            wt_new_branch_open: false,
            wt_new_branch_name: String::new(),
            wt_new_branch_error: None,
            wt_fetch_rx: None,
            wt_fetch_repo: None,
            wt_mutation_rx: None,
            wt_mutation_kind: None,
            open_wt_menu_path: None,
            open_wt_menu_anchor: None,
            wt_menu_opened_this_frame: false,
            open_in_menu_open: false,
            open_in_menu_anchor: None,
            open_in_menu_opened_this_frame: false,
            open_in_manage_open: false,
            open_in_draft_label: String::new(),
            open_in_draft_program: String::new(),
            open_in_draft_args: String::new(),
            open_in_availability: Vec::new(),
            open_in_rx: None,
            open_in_busy_label: None,
            preview_expanded: false,
            last_rendered_step: None,
            last_rendered_mission: None,
            step_slide_dir: 0.0,
        }
    }
}

impl WizardState {
    /// Drops the cached git workspace inspection so the next Step 1 render re-scans from disk.
    pub fn invalidate_attached_git_cache(&mut self) {
        self.attached_git_cache_key = None;
        self.attached_git_cache = None;
        self.wt_health_probe_key = None;
        self.wt_health_cache.clear();
    }

    pub fn is_wt_fetching(&self) -> bool {
        self.wt_fetch_rx.is_some()
    }

    pub fn is_wt_mutating(&self) -> bool {
        self.wt_mutation_rx.is_some()
    }

    pub fn deleting_worktree(&self) -> Option<(&Path, &str)> {
        match &self.wt_mutation_kind {
            Some(WorktreeMutationKind::Remove { worktree_path, branch_label }) => {
                Some((worktree_path, branch_label))
            }
            _ => None,
        }
    }

    pub fn is_wt_menu_open(&self) -> bool {
        self.open_wt_menu_path.is_some()
    }

    pub fn close_wt_menu(&mut self) {
        self.open_wt_menu_path = None;
        self.open_wt_menu_anchor = None;
        self.wt_menu_opened_this_frame = false;
    }

    pub fn is_open_in_launching(&self) -> bool {
        self.open_in_rx.is_some()
    }

    pub fn is_open_in_menu_open(&self) -> bool {
        self.open_in_menu_open
    }

    pub fn close_open_in_menu(&mut self) {
        self.open_in_menu_open = false;
        self.open_in_menu_anchor = None;
        self.open_in_menu_opened_this_frame = false;
        self.open_in_manage_open = false;
    }

    fn refresh_open_in_availability(&mut self, targets: &[OpenTarget]) {
        self.open_in_availability = targets
            .iter()
            .map(|t| (t.id.clone(), is_open_target_available(t)))
            .collect();
    }

    fn ensure_open_in_availability(&mut self, targets: &[OpenTarget]) {
        if self.open_in_availability.is_empty() && !targets.is_empty() {
            self.refresh_open_in_availability(targets);
        }
    }

    fn is_target_cached_available(&self, target: &OpenTarget) -> bool {
        self.open_in_availability
            .iter()
            .find(|(id, _)| id == &target.id)
            .map(|(_, avail)| *avail)
            .unwrap_or(false)
    }

    /// Resolves the preferred enabled + available launcher from `settings.open_targets`,
    /// preferring `settings.last_open_target_id` first and falling back to the first available target.
    pub fn preferred_open_target(&mut self, settings: &AppSettings) -> Option<OpenTarget> {
        self.ensure_open_in_availability(&settings.open_targets);
        resolve_preferred_open_target(
            &settings.open_targets,
            settings.last_open_target_id.as_deref(),
            |target| self.is_target_cached_available(target),
        )
    }

    fn cached_worktree_health(&self, path: &Path) -> Option<&WorktreeHealth> {
        self.wt_health_cache.get(path).or_else(|| {
            self.wt_health_cache
                .iter()
                .find(|(cached, _)| paths_match(cached, path))
                .map(|(_, health)| health)
        })
    }

    fn start_worktree_health_probe(
        &mut self,
        ctx: &egui::Context,
        paths: Vec<PathBuf>,
        base_branch: Option<String>,
    ) {
        if self.wt_health_in_flight || paths.is_empty() {
            return;
        }
        self.wt_health_in_flight = true;
        let (tx, rx) = mpsc::channel();
        self.wt_health_rx = Some(rx);
        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut results = Vec::with_capacity(paths.len());
            for path in paths {
                if let Ok(health) = inspect_worktree_health(&path, base_branch.as_deref()) {
                    results.push((path, health));
                }
            }
            let _ = tx.send(results);
            repaint_ctx.request_repaint();
        });
    }

    pub(crate) fn is_opening_worktree(&self) -> bool {
        self.open_in_rx.is_some()
    }

    /// Launches the given `OpenTarget` against `launch_ctx` on a background thread.
    pub fn start_open_worktree_in(
        &mut self,
        ctx: &egui::Context,
        target: OpenTarget,
        launch_ctx: WorktreeLaunchContext,
    ) -> bool {
        if self.open_in_rx.is_some() {
            return false;
        }
        let label = if target.label.trim().is_empty() {
            "app".to_string()
        } else {
            target.label.trim().to_string()
        };
        self.open_in_busy_label = Some(label);

        let (tx, rx) = mpsc::channel();
        self.open_in_rx = Some(rx);
        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let outcome = launch_open_target(&target, &launch_ctx);
            let _ = tx.send(outcome);
            repaint_ctx.request_repaint();
        });
        true
    }

    /// Starts a non-blocking `git fetch origin --prune` + branch list on a background thread.
    pub fn start_fetch_origin_branches(
        &mut self,
        ctx: &egui::Context,
        main_root: PathBuf,
        show_error_toast: bool,
    ) {
        if self.wt_fetch_rx.is_some()
            && self
                .wt_fetch_repo
                .as_deref()
                .is_some_and(|active| paths_match(active, &main_root))
        {
            return;
        }
        self.wt_fetch_repo = Some(main_root.clone());
        self.wt_origin_branches_repo = Some(main_root.clone());
        self.wt_origin_error = None;

        let (tx, rx) = mpsc::channel();
        self.wt_fetch_rx = Some(rx);
        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = fetch_and_list_origin_branches(&main_root);
            let _ = tx.send(FetchBranchesResult {
                main_root,
                show_error_toast,
                result,
            });
            repaint_ctx.request_repaint();
        });
    }

    /// Starts a non-blocking worktree create/reuse + hard-match to `origin/<branch>`.
    pub fn start_create_origin_worktree(
        &mut self,
        ctx: &egui::Context,
        mission_id: Uuid,
        main_root: PathBuf,
        query: String,
    ) -> bool {
        if self.wt_mutation_rx.is_some() {
            return false;
        }
        self.wt_origin_error = None;
        self.wt_mutation_kind = Some(WorktreeMutationKind::Create {
            branch_label: query.trim().to_string(),
        });

        let (tx, rx) = mpsc::channel();
        self.wt_mutation_rx = Some(rx);
        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let outcome = create_or_sync_origin_worktree(&main_root, &query).map(|checkout| {
                let inspection = inspect_git_workspace(&main_root);
                (checkout, inspection)
            });
            let _ = tx.send(WorktreeMutationOutcome::Created {
                mission_id,
                main_root,
                outcome,
            });
            repaint_ctx.request_repaint();
        });
        true
    }

    /// Starts a non-blocking creation of a new local branch worktree off `base_ref`.
    pub fn start_create_new_branch_worktree(
        &mut self,
        ctx: &egui::Context,
        mission_id: Uuid,
        main_root: PathBuf,
        branch_name: String,
        base_ref: Option<String>,
    ) -> bool {
        if self.wt_mutation_rx.is_some() {
            return false;
        }
        self.wt_new_branch_error = None;
        self.wt_mutation_kind = Some(WorktreeMutationKind::CreateNewBranch {
            branch_label: branch_name.trim().to_string(),
        });

        let (tx, rx) = mpsc::channel();
        self.wt_mutation_rx = Some(rx);
        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let outcome =
                create_new_branch_worktree(&main_root, &branch_name, base_ref.as_deref()).map(
                    |checkout| {
                        let inspection = inspect_git_workspace(&main_root);
                        (checkout, inspection)
                    },
                );
            let _ = tx.send(WorktreeMutationOutcome::CreatedNewBranch {
                mission_id,
                main_root,
                outcome,
            });
            repaint_ctx.request_repaint();
        });
        true
    }

    /// Starts a non-blocking hard sync of an existing linked worktree to `origin/<branch>`.
    pub fn start_sync_origin_worktree_confirmed(
        &mut self,
        ctx: &egui::Context,
        mission_id: Uuid,
        main_root: PathBuf,
        worktree_path: PathBuf,
        branch: String,
    ) -> bool {
        if self.wt_mutation_rx.is_some() {
            return false;
        }
        self.wt_mutation_kind = Some(WorktreeMutationKind::Sync {
            branch_label: branch.clone(),
        });

        let (tx, rx) = mpsc::channel();
        self.wt_mutation_rx = Some(rx);
        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let outcome = sync_worktree_to_origin(&main_root, &worktree_path, &branch)
                .map(|()| inspect_git_workspace(&main_root));
            let _ = tx.send(WorktreeMutationOutcome::Synced {
                mission_id,
                main_root,
                branch,
                outcome,
            });
            repaint_ctx.request_repaint();
        });
        true
    }

    /// Starts a non-blocking force-removal of a linked worktree.
    pub fn start_force_remove_worktree(
        &mut self,
        ctx: &egui::Context,
        mission_id: Uuid,
        main_root: PathBuf,
        worktree_path: PathBuf,
        branch: String,
    ) -> bool {
        if self.wt_mutation_rx.is_some() {
            return false;
        }
        self.close_wt_menu();
        let branch = if branch.trim().is_empty() {
            worktree_path
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_string)
                .unwrap_or_else(|| worktree_path.display().to_string())
        } else {
            branch
        };
        self.wt_mutation_kind = Some(WorktreeMutationKind::Remove {
            worktree_path: worktree_path.clone(),
            branch_label: branch.clone(),
        });

        let (tx, rx) = mpsc::channel();
        self.wt_mutation_rx = Some(rx);
        ctx.request_repaint();
        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let outcome = force_remove_worktree(&main_root, &worktree_path)
                .map(|()| inspect_git_workspace(&main_root));
            let _ = tx.send(WorktreeMutationOutcome::Removed {
                mission_id,
                main_root,
                worktree_path,
                branch,
                outcome,
            });
            repaint_ctx.request_repaint();
        });
        true
    }

    /// Polls any in-flight background worktree workers without blocking the UI thread.
    ///
    /// Returns `(dirty, toasts)` so the caller can mark persistence dirty and display toasts.
    pub fn poll_worktree_workers(
        &mut self,
        missions: &mut [Mission],
        selected_mission_id: Option<Uuid>,
        tokens: &ThemeTokens,
    ) -> (bool, Vec<(String, Color32)>) {
        let mut dirty = false;
        let mut toasts: Vec<(String, Color32)> = Vec::new();

        if let Some(rx) = self.wt_fetch_rx.as_ref() {
            match rx.try_recv() {
                Ok(res) => {
                    self.wt_fetch_rx = None;
                    self.wt_fetch_repo = None;
                    let still_same_repo = self
                        .wt_origin_branches_repo
                        .as_deref()
                        .is_some_and(|repo| paths_match(repo, &res.main_root));
                    match res.result {
                        Ok(branches) => {
                            if still_same_repo {
                                self.wt_origin_branches = branches;
                                self.wt_origin_error = None;
                            }
                        }
                        Err(err) => {
                            if still_same_repo {
                                self.wt_origin_branches.clear();
                                self.wt_origin_error = Some(err.clone());
                            }
                            if res.show_error_toast {
                                toasts.push((err, tokens.accent_coral));
                            }
                        }
                    }
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.wt_fetch_rx = None;
                    self.wt_fetch_repo = None;
                    let msg = "Origin branch fetch ended unexpectedly.".to_string();
                    self.wt_origin_error = Some(msg.clone());
                    toasts.push((msg, tokens.accent_coral));
                }
            }
        }

        if let Some(rx) = self.wt_health_rx.as_ref() {
            match rx.try_recv() {
                Ok(entries) => {
                    self.wt_health_rx = None;
                    self.wt_health_in_flight = false;
                    for (path, health) in entries {
                        self.wt_health_cache.insert(path, health);
                    }
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.wt_health_rx = None;
                    self.wt_health_in_flight = false;
                }
            }
        }

        if let Some(rx) = self.wt_mutation_rx.as_ref() {
            match rx.try_recv() {
                Ok(WorktreeMutationOutcome::Created {
                    mission_id,
                    main_root,
                    outcome,
                }) => {
                    self.wt_mutation_rx = None;
                    self.wt_mutation_kind = None;
                    match outcome {
                        Ok((checkout, inspection)) => {
                            self.apply_created_worktree_outcome(
                                missions,
                                selected_mission_id,
                                mission_id,
                                main_root,
                                &checkout,
                                inspection,
                                false,
                            );
                            self.wt_create_open = false;
                            self.wt_branch_query.clear();
                            self.wt_health_probe_key = None;
                            dirty = true;
                            let verb = if checkout.reused_existing {
                                "Synced"
                            } else {
                                "Checked out"
                            };
                            toasts.push((
                                format!("{verb} '{}' matching origin", checkout.branch),
                                tokens.accent_mint,
                            ));
                        }
                        Err(err) => {
                            self.wt_origin_error = Some(err.clone());
                            toasts.push((err, tokens.accent_coral));
                        }
                    }
                }
                Ok(WorktreeMutationOutcome::CreatedNewBranch {
                    mission_id,
                    main_root,
                    outcome,
                }) => {
                    self.wt_mutation_rx = None;
                    self.wt_mutation_kind = None;
                    match outcome {
                        Ok((checkout, inspection)) => {
                            self.apply_created_worktree_outcome(
                                missions,
                                selected_mission_id,
                                mission_id,
                                main_root,
                                &checkout,
                                inspection,
                                true,
                            );
                            self.wt_new_branch_open = false;
                            self.wt_new_branch_name.clear();
                            self.wt_new_branch_error = None;
                            self.wt_health_probe_key = None;
                            dirty = true;
                            toasts.push((
                                format!("Created worktree for '{}'", checkout.branch),
                                tokens.accent_mint,
                            ));
                        }
                        Err(err) => {
                            self.wt_new_branch_error = Some(err.clone());
                            toasts.push((err, tokens.accent_coral));
                        }
                    }
                }
                Ok(WorktreeMutationOutcome::Synced {
                    mission_id,
                    main_root,
                    branch,
                    outcome,
                }) => {
                    self.wt_mutation_rx = None;
                    self.wt_mutation_kind = None;
                    match outcome {
                        Ok(inspection) => {
                            let is_selected = selected_mission_id == Some(mission_id);
                            if let Some(mission) =
                                missions.iter_mut().find(|m| m.id == mission_id)
                            {
                                match inspection {
                                    Ok(info) => {
                                        let selected_idx = info.selected_checkout_index(mission);
                                        if let Some(wt) =
                                            selected_idx.and_then(|idx| info.worktrees.get(idx))
                                        {
                                            info.apply_checkout_to_mission(mission, wt);
                                        }
                                        if is_selected {
                                            let key_path = mission
                                                .attached_repo_path
                                                .clone()
                                                .unwrap_or_else(|| main_root.clone());
                                            self.attached_repo_path_buf =
                                                key_path.display().to_string();
                                            self.attached_git_cache_key =
                                                Some((mission.id, key_path));
                                            self.attached_git_cache = Some(Ok(info));
                                        }
                                    }
                                    Err(err) => {
                                        if is_selected {
                                            self.attached_git_cache_key =
                                                Some((mission.id, main_root));
                                            self.attached_git_cache = Some(Err(err));
                                        }
                                    }
                                }
                            } else {
                                self.invalidate_attached_git_cache();
                            }
                            self.wt_health_probe_key = None;
                            dirty = true;
                            toasts.push((
                                format!("Synced '{branch}' to origin"),
                                tokens.accent_mint,
                            ));
                        }
                        Err(err) => {
                            toasts.push((format!("Sync failed: {err}"), tokens.accent_coral));
                        }
                    }
                }
                Ok(WorktreeMutationOutcome::Removed {
                    mission_id,
                    main_root,
                    worktree_path,
                    branch,
                    outcome,
                }) => {
                    self.wt_mutation_rx = None;
                    self.wt_mutation_kind = None;
                    match outcome {
                        Ok(inspection) => {
                            self.wt_health_cache
                                .retain(|cached, _| !paths_match(cached, &worktree_path));
                            self.wt_health_probe_key = None;
                            for mission in missions.iter_mut() {
                                let matches_removed = mission.id == mission_id
                                    || mission
                                        .worktree_path
                                        .as_ref()
                                        .is_some_and(|p| paths_match(p, &worktree_path));
                                if matches_removed {
                                    mission.worktree_path = None;
                                }
                            }
                            if let Some(sel_id) = selected_mission_id
                                && let Some(sel_mission) =
                                    missions.iter().find(|m| m.id == sel_id)
                                && sel_mission
                                    .attached_repo_path
                                    .as_deref()
                                    .is_some_and(|p| paths_match(p, &main_root))
                            {
                                let key_path = sel_mission
                                    .attached_repo_path
                                    .clone()
                                    .unwrap_or(main_root);
                                self.attached_git_cache_key = Some((sel_id, key_path));
                                self.attached_git_cache = Some(inspection);
                            } else {
                                self.invalidate_attached_git_cache();
                            }
                            dirty = true;
                            toasts.push((format!("Removed worktree {branch}"), tokens.accent_mint));
                        }
                        Err(err) => {
                            toasts.push((
                                format!("Worktree cleanup failed: {err}"),
                                tokens.accent_coral,
                            ));
                        }
                    }
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.wt_mutation_rx = None;
                    self.wt_mutation_kind = None;
                    toasts.push((
                        "Worktree task ended unexpectedly.".to_string(),
                        tokens.accent_coral,
                    ));
                }
            }
        }

        if let Some(rx) = &self.open_in_rx {
            match rx.try_recv() {
                Ok(result) => {
                    self.open_in_rx = None;
                    self.open_in_busy_label = None;
                    match result {
                        Ok(outcome) => {
                            toasts.push((outcome.message, tokens.accent_mint));
                        }
                        Err(err) => {
                            toasts.push((err, tokens.accent_coral));
                        }
                    }
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.open_in_rx = None;
                    self.open_in_busy_label = None;
                    toasts.push((
                        "Launcher task ended unexpectedly.".to_string(),
                        tokens.accent_coral,
                    ));
                }
            }
        }

        (dirty, toasts)
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_created_worktree_outcome(
        &mut self,
        missions: &mut [Mission],
        selected_mission_id: Option<Uuid>,
        mission_id: Uuid,
        main_root: PathBuf,
        checkout: &WorktreeCheckoutOutcome,
        inspection: Result<GitWorkspaceInfo, String>,
        is_new_branch: bool,
    ) {
        let is_selected = selected_mission_id == Some(mission_id);
        if let Some(mission) = missions.iter_mut().find(|m| m.id == mission_id) {
            match inspection {
                Ok(info) => {
                    let matched_idx = info
                        .worktrees
                        .iter()
                        .position(|wt| paths_match(&wt.path, &checkout.worktree_path));
                    if let Some(wt) = matched_idx.and_then(|idx| info.worktrees.get(idx)) {
                        info.apply_checkout_to_mission(mission, wt);
                    } else {
                        mission.worktree_path = Some(checkout.worktree_path.clone());
                        mission.branch = checkout.branch.clone();
                    }
                    if is_selected {
                        let key_path = mission
                            .attached_repo_path
                            .clone()
                            .unwrap_or_else(|| main_root.clone());
                        self.attached_repo_path_buf = key_path.display().to_string();
                        self.attached_git_cache_key = Some((mission.id, key_path));
                        self.attached_git_cache = Some(Ok(info));
                        if is_new_branch {
                            self.wt_new_branch_error = None;
                        } else {
                            self.wt_origin_error = None;
                        }
                    }
                }
                Err(err) => {
                    mission.worktree_path = Some(checkout.worktree_path.clone());
                    mission.branch = checkout.branch.clone();
                    if is_selected {
                        self.invalidate_attached_git_cache();
                        if is_new_branch {
                            self.wt_new_branch_error = Some(err);
                        } else {
                            self.wt_origin_error = Some(err);
                        }
                    }
                }
            }
        } else {
            self.invalidate_attached_git_cache();
        }
    }

    pub(crate) fn task_draft(&self, mission: &Mission) -> TaskDraft {
        let edit = |index: usize, original: &str, text: &str| PendingEdit {
            index,
            original: original.to_owned(),
            text: text.to_owned(),
        };
        TaskDraft {
            requirement: self.checks.draft.clone(),
            edit: self
                .checks
                .editing
                .and_then(|i| Some(edit(i, mission.extra_checks.get(i)?, &self.checks.edit_buf))),
            carried_edit: self.editing_carried_check_idx.and_then(|i| {
                Some(edit(
                    i,
                    &mission.carried_checks.get(i)?.text,
                    &self.editing_carried_check_buf,
                ))
            }),
            report_agent: self.draft_report_agent.clone(),
            report_verdict: self.draft_report_verdict,
            report_summary: self.draft_report_summary.clone(),
            report_finding: self.draft_report_finding.clone(),
            finding_severity: self.draft_finding_severity,
            finding_title: self.draft_finding_title.clone(),
            finding_location: self.draft_finding_location.clone(),
            finding_details: self.draft_finding_details.clone(),
            report_findings: self.draft_report_findings.clone(),
        }
    }

    pub(crate) fn restore_task_draft(&mut self, mission: Option<&Mission>, draft: TaskDraft) {
        self.checks = Default::default();
        self.checks.draft = draft.requirement;
        self.editing_carried_check_idx = None;
        self.editing_carried_check_buf.clear();
        for (pending, carried) in [(draft.edit, false), (draft.carried_edit, true)] {
            let Some(edit) = pending else { continue };
            let original = mission.and_then(|m| {
                if carried {
                    m.carried_checks.get(edit.index).map(|check| &check.text)
                } else {
                    m.extra_checks.get(edit.index)
                }
            });
            if original != Some(&edit.original) {
                // Recover as unsaved text if another app changed the row.
                if !self.checks.draft.is_empty() {
                    self.checks.draft.push_str("\n\n");
                }
                self.checks.draft.push_str(&edit.text);
            } else if carried {
                self.editing_carried_check_idx = Some(edit.index);
                self.editing_carried_check_buf = edit.text;
            } else {
                self.checks.editing = Some(edit.index);
                self.checks.edit_buf = edit.text;
            }
        }
        self.add_report_open = !draft.report_summary.is_empty()
            || !draft.report_finding.is_empty()
            || !draft.finding_title.is_empty()
            || !draft.finding_details.is_empty()
            || !draft.finding_location.is_empty()
            || !draft.report_findings.is_empty();
        self.draft_report_agent = draft.report_agent;
        self.draft_report_verdict = draft.report_verdict;
        self.draft_report_summary = draft.report_summary;
        self.draft_report_finding = draft.report_finding;
        self.draft_finding_severity = draft.finding_severity;
        self.draft_finding_title = draft.finding_title;
        self.draft_finding_location = draft.finding_location;
        self.draft_finding_details = draft.finding_details;
        self.draft_report_findings = draft.report_findings;
    }

    pub(crate) fn has_plan_edit(&self) -> bool {
        self.checks.editing.is_some() || self.editing_carried_check_idx.is_some()
    }

    pub(crate) fn plan_lock_reason(
        &self,
        mission: &Mission,
        playbooks: &[Playbook],
    ) -> Option<&'static str> {
        if self.has_plan_edit() {
            Some("Save or cancel the requirement edit on Plan first")
        } else {
            step2_lock_reason(mission, playbooks, &self.checks.draft)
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

fn resolve_preferred_open_target<F>(
    targets: &[OpenTarget],
    last_open_target_id: Option<&str>,
    is_available: F,
) -> Option<OpenTarget>
where
    F: Fn(&OpenTarget) -> bool,
{
    if let Some(last_id) = last_open_target_id
        && let Some(target) = targets
            .iter()
            .find(|t| t.id == last_id && t.enabled && is_available(t))
    {
        return Some(target.clone());
    }
    targets
        .iter()
        .find(|t| t.enabled && is_available(t))
        .cloned()
}

pub struct WizardActions {
    pub dirty: bool,
    pub toast: Option<(String, Color32)>,
    pub next_step: Option<WizardStep>,
    pub copy_prompt_and_write: Option<Pos2>,
    pub copy_full_prompt: Option<Pos2>,
    pub copy_and_open_target: Option<(OpenTarget, WorktreeLaunchContext, Pos2)>,
    pub open_target_selected: Option<String>,
    pub copy_file_path: bool,
    pub copy_text: Option<String>,
    pub toggle_done: Option<Pos2>,
    pub start_next_pr: bool,
    pub open_repos: bool,
    pub open_playbooks: bool,
    pub create_new_playbook: bool,
    pub edit_playbook: Option<Uuid>,
    /// Legacy fallback emitted alongside `create_fix_pass_from_report_selection` for backward
    /// compatibility; callers handling `create_fix_pass_from_report_selection` should check it
    /// first (with `else if` for this field) to avoid creating two passes.
    pub create_fix_pass_from_report: Option<(Uuid, Uuid)>,
    pub create_fix_pass_from_report_selection: Option<(Uuid, Uuid, Vec<usize>)>,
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
            copy_and_open_target: None,
            open_target_selected: None,
            copy_file_path: false,
            copy_text: None,
            toggle_done: None,
            start_next_pr: false,
            open_repos: false,
            open_playbooks: false,
            create_new_playbook: false,
            edit_playbook: None,
            create_fix_pass_from_report: None,
            create_fix_pass_from_report_selection: None,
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
    split: bool,
) -> WizardActions {
    let mut actions = WizardActions::empty();

    let Some(mission_id) = selected_mission_id else {
        let has_active_prs = data
            .missions
            .iter()
            .any(|m| !is_mission_group_done_in(&data.missions, m.group_key()));
        let (heading, message) = if has_active_prs {
            (
                "No task selected",
                "Select a task from the sidebar or start a new one.",
            )
        } else if data.missions.is_empty() {
            (
                "No active tasks",
                "Start a new task directly in Fast Mode, or set up saved Repos and Playbooks first.",
            )
        } else {
            (
                "No active tasks",
                "All tasks are done. Start a new one or view Done in the sidebar.",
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
                    StyledButton::new(tokens, "Start a Task", ButtonTone::Primary)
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

    let active_pr_title = data.missions[m_idx].display_label(&data.playbooks, "New Task");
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
    let cached_git_info = data.missions[m_idx]
        .attached_repo_path
        .as_deref()
        .and_then(|attached_path| {
            let matches_cache = state
                .attached_git_cache_key
                .as_ref()
                .is_some_and(|(cached_id, cached_path)| {
                    *cached_id == mission_id && paths_match(cached_path, attached_path)
                });
            if matches_cache {
                state.attached_git_cache.as_ref().and_then(|res| res.as_ref().ok())
            } else {
                None
            }
        });
    let launch_ctx = WorktreeLaunchContext::from_mission_with_git(
        &data.missions[m_idx],
        &data.repos,
        &data.playbooks,
        cached_git_info,
    );
    let step3_lock_reason = state.plan_lock_reason(&data.missions[m_idx], &data.playbooks);

    state.open_in_menu_opened_this_frame = false;

    // 3-step clickable stepper bar + active PR indicator + Open In quick action on the right
    render_stepper_bar(
        ui,
        tokens,
        step,
        if split { "" } else { &active_pr_title },
        active_pr_repo.as_deref(),
        active_pr_attached_target.as_deref(),
        active_pr_is_fast,
        active_pr_status,
        active_pr_pass,
        step3_lock_reason,
        launch_ctx.as_ref(),
        state,
        &mut actions,
    );
    if state.open_in_menu_open {
        if let Some(ref ctx) = launch_ctx {
            if state.open_in_menu_opened_this_frame {
                state.refresh_open_in_availability(&data.settings.open_targets);
            }
            render_open_in_menu(
                ui.ctx(),
                tokens,
                &mut data.settings.open_targets,
                &mut data.settings.last_open_target_id,
                step3_lock_reason,
                ctx,
                state,
                &mut actions,
            );
        } else {
            state.close_open_in_menu();
        }
    }
    ui.add_space(14.0);

    let prev_step = state.last_rendered_step;
    let prev_mission = state.last_rendered_mission;
    let step_changed = prev_step != Some(step);
    let mission_changed = prev_mission.is_some() && prev_mission != Some(mission_id);
    if mission_changed {
        state.step_slide_dir = 0.0;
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
        ui.make_persistent_id("wizard_step_content_transition"),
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
    launch_ctx: Option<&WorktreeLaunchContext>,
    state: &mut WizardState,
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
                        ui.make_persistent_id(("stepper_dot_col", idx)),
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
                            ui.make_persistent_id(("stepper_connector_fill", idx)),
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

                // Right-aligned Open In quick action (when a worktree/repo is selected) + active PR pill
                let rem_w = ui.available_width();
                let show_open_in = launch_ctx.is_some() && rem_w >= 86.0;
                let pill_rem_w = if show_open_in { rem_w - 98.0 } else { rem_w };

                if show_open_in || pill_rem_w >= 88.0 {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;

                        if let Some(lctx) = launch_ctx.filter(|_| show_open_in) {
                            let is_launching = state.is_open_in_launching();
                            let btn_label = if is_launching {
                                "Opening…"
                            } else if state.open_in_menu_open {
                                "Open in ▴"
                            } else {
                                "Open in ▾"
                            };
                            let btn_tone = if state.open_in_menu_open {
                                ButtonTone::Primary
                            } else {
                                ButtonTone::Secondary
                            };
                            let hover_text = if let Some(busy) = state.open_in_busy_label.as_deref()
                            {
                                format!("Opening '{}' in {busy}…", lctx.worktree_label())
                            } else {
                                format!(
                                    "Open '{}' in an app, optionally copying the prompt first",
                                    lctx.worktree_label()
                                )
                            };
                            let open_resp = ui
                                .add_enabled(
                                    !is_launching,
                                    StyledButton::new(tokens, btn_label, btn_tone)
                                        .font_size(11.5)
                                        .strong()
                                        .corner_radius(14)
                                        .min_size(egui::vec2(84.0, 26.0))
                                        .accessible_label(format!(
                                            "Open {} in external app",
                                            lctx.worktree_label()
                                        )),
                                )
                                .on_hover_text(hover_text);
                            if open_resp.clicked() {
                                if state.open_in_menu_open {
                                    state.close_open_in_menu();
                                } else {
                                    state.close_wt_menu();
                                    state.open_in_menu_open = true;
                                    state.open_in_menu_anchor = Some(open_resp.rect.right_bottom());
                                    state.open_in_menu_opened_this_frame = true;
                                }
                            }
                        }

                        if !pr_title.is_empty() && pill_rem_w >= 88.0 {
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
                                    let max_text_w = (pill_rem_w - 38.0).clamp(48.0, 220.0);
                                    ui.set_max_width(max_text_w + 18.0);
                                    ui.with_layout(
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            let (dot_rect, _) = ui.allocate_exact_size(
                                                egui::vec2(7.0, 12.0),
                                                Sense::hover(),
                                            );
                                            ui.painter()
                                                .circle_filled(dot_rect.center(), 3.2, s_color);
                                            if pass_number > 1 {
                                                badge_pill(
                                                    ui,
                                                    &format!("P{pass_number}"),
                                                    tokens.accent_primary,
                                                );
                                            }
                                            let pill_text = launch_ctx
                                                .map(WorktreeLaunchContext::worktree_label)
                                                .filter(|s| !s.is_empty())
                                                .unwrap_or_else(|| pr_title.to_string());
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&pill_text)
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
                        }
                    });
                }
            });
        });
}

fn open_target_row(ui: &mut Ui, tokens: &ThemeTokens, target: &OpenTarget) -> egui::Response {
    let accent = match target.kind {
        OpenTargetKind::T3Code | OpenTargetKind::Orca => tokens.accent_primary,
        OpenTargetKind::Herdr => tokens.accent_mint,
        OpenTargetKind::ClaudeDesktop => tokens.accent_amber,
        OpenTargetKind::CustomCommand { .. } => tokens.accent_sky,
    };
    let subtitle = target.subtitle();
    interactive_card_labelled_by(
        ui,
        tokens,
        InteractiveCardStyle::new(accent)
            .corner_radius(7)
            .inner_margin(Margin::symmetric(8, 6))
            .idle_fill(Color32::TRANSPARENT)
            .idle_border(Color32::TRANSPARENT),
        |ui| {
            let lbl_id = ui
                .add(
                    egui::Label::new(
                        RichText::new(&target.label)
                            .size(12.5)
                            .family(super::theme::semibold_family())
                            .color(tokens.text_primary),
                    )
                    .truncate()
                    .selectable(false),
                )
                .id;
            ui.add(
                egui::Label::new(RichText::new(&subtitle).size(10.5).color(tokens.text_muted))
                    .truncate()
                    .selectable(false),
            );
            lbl_id
        },
    )
    .on_hover_text(&target.label)
}

#[allow(clippy::too_many_arguments)]
fn render_open_in_menu(
    ctx: &egui::Context,
    tokens: &ThemeTokens,
    open_targets: &mut Vec<OpenTarget>,
    last_open_target_id: &mut Option<String>,
    copy_lock_reason: Option<&str>,
    launch_ctx: &WorktreeLaunchContext,
    state: &mut WizardState,
    actions: &mut WizardActions,
) {
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, egui::Key::Escape)) {
        state.close_open_in_menu();
        return;
    }

    let menu_width = if state.open_in_manage_open { 324.0 } else { 316.0 };
    let screen = ctx.content_rect();
    let anchor = state
        .open_in_menu_anchor
        .unwrap_or_else(|| screen.center());
    let x = (anchor.x - menu_width).clamp(screen.left() + 8.0, screen.right() - menu_width - 8.0);
    let y = (anchor.y + 6.0).clamp(screen.top() + 8.0, screen.bottom() - 120.0);

    let shadow_alpha = if tokens.is_dark { 150 } else { 55 };
    let is_launching = state.is_open_in_launching();
    let mut chosen_target: Option<OpenTarget> = None;
    let mut copy_path_clicked = false;
    let mut copy_cd_clicked = false;

    let area_resp = egui::Area::new(egui::Id::unique("wizard_open_in_menu"))
        .kind(egui::UiKind::Menu)
        .order(Order::Foreground)
        .fixed_pos(Pos2::new(x, y))
        .show(ctx, |ui| {
            Frame::new()
                .fill(tokens.bg_surface_elevated)
                .stroke(Stroke::new(1.0, tokens.border_subtle))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(8))
                .shadow(Shadow {
                    offset: [0, 10],
                    blur: 24,
                    spread: 0,
                    color: color_with_alpha(Color32::BLACK, shadow_alpha),
                })
                .show(ui, |ui| {
                    let inner_w = menu_width - 16.0;
                    ui.set_width(inner_w);

                    // Header: reserve right side for Configure/Done first so long branch names
                    // truncate cleanly instead of overlapping the button.
                    ui.allocate_ui_with_layout(
                        egui::vec2(inner_w, 24.0),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let cfg_label = if state.open_in_manage_open {
                                "Done"
                            } else {
                                "Configure"
                            };
                            if ui
                                .add(
                                    StyledButton::new(tokens, cfg_label, ButtonTone::Ghost)
                                        .font_size(11.0)
                                        .corner_radius(6)
                                        .min_size(egui::vec2(58.0, 22.0)),
                                )
                                .clicked()
                            {
                                state.open_in_manage_open = !state.open_in_manage_open;
                            }

                            ui.with_layout(
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new("Open in")
                                                .size(11.5)
                                                .family(super::theme::semibold_family())
                                                .color(tokens.text_secondary),
                                        )
                                        .selectable(false),
                                    );
                                },
                            );
                        },
                    );

                    ui.add_space(6.0);
                    let (sep_rect, _) =
                        ui.allocate_exact_size(egui::vec2(inner_w, 1.0), Sense::hover());
                    ui.painter().line_segment(
                        [sep_rect.left_center(), sep_rect.right_center()],
                        Stroke::new(1.0, tokens.border_subtle),
                    );
                    ui.add_space(6.0);

                    if !state.open_in_manage_open {
                        let available_targets: Vec<OpenTarget> = open_targets
                            .iter()
                            .filter(|t| t.enabled && state.is_target_cached_available(t))
                            .cloned()
                            .collect();

                        if available_targets.is_empty() {
                            ui.label(
                                RichText::new(
                                    "No installed launchers detected. Click Configure to inspect or add one.",
                                )
                                .size(11.5)
                                .color(tokens.text_muted),
                            );
                        } else {
                            for (idx, target) in available_targets.iter().enumerate() {
                                ui.add_enabled_ui(!is_launching, |ui| {
                                    ui.horizontal(|ui| {
                                        let width = inner_w - 100.0 - ui.spacing().item_spacing.x;
                                        let row = ui.allocate_ui_with_layout(
                                            egui::vec2(width, 46.0),
                                            egui::Layout::top_down(egui::Align::Min),
                                            |ui| open_target_row(ui, tokens, target),
                                        );
                                        if row.inner.clicked() {
                                            chosen_target = Some(target.clone());
                                        }
                                        let copy = ui.add_enabled(
                                            copy_lock_reason.is_none(),
                                            StyledButton::new(tokens, "Copy & Open", ButtonTone::Secondary)
                                                .font_size(11.5)
                                                .corner_radius(7)
                                                .min_size(egui::vec2(100.0, 28.0))
                                                .accessible_label(format!("Copy prompt and open in {}", target.label)),
                                        );
                                        if copy.clicked() {
                                            actions.copy_and_open_target = Some((
                                                target.clone(), launch_ctx.clone(), copy.rect.center(),
                                            ));
                                        }
                                        if let Some(reason) = copy_lock_reason {
                                            copy.on_disabled_hover_text(reason);
                                        } else {
                                            copy.on_hover_text(format!("Copy prompt and open '{}' in {}", launch_ctx.worktree_label(), target.label));
                                        }
                                    });
                                });
                                if idx + 1 < available_targets.len() {
                                    ui.add_space(2.0);
                                }
                            }
                        }

                        ui.add_space(6.0);
                        let (sep2_rect, _) =
                            ui.allocate_exact_size(egui::vec2(inner_w, 1.0), Sense::hover());
                        ui.painter().line_segment(
                            [sep2_rect.left_center(), sep2_rect.right_center()],
                            Stroke::new(1.0, tokens.border_subtle),
                        );
                        ui.add_space(5.0);

                        if ui
                            .add(
                                StyledButton::new(tokens, "Copy worktree path", ButtonTone::Ghost)
                                    .font_size(11.5)
                                    .corner_radius(6)
                                    .min_size(egui::vec2(inner_w, 26.0)),
                            )
                            .clicked()
                        {
                            copy_path_clicked = true;
                        }
                        ui.add_space(2.0);
                        if ui
                            .add(
                                StyledButton::new(tokens, "Copy cd command", ButtonTone::Ghost)
                                    .font_size(11.5)
                                    .corner_radius(6)
                                    .min_size(egui::vec2(inner_w, 26.0)),
                            )
                            .clicked()
                        {
                            copy_cd_clicked = true;
                        }
                    } else {
                        // Inline launcher target configurator
                        let mut remove_idx: Option<usize> = None;
                        let target_count = open_targets.len();
                        for (idx, target) in open_targets.iter_mut().enumerate() {
                            let is_installed = state.is_target_cached_available(target);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let cb = ui.checkbox(&mut target.enabled, "");
                                enhance_checkbox_focus(ui, &cb, tokens);
                                if cb.changed() {
                                    actions.dirty = true;
                                }
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 5.0;
                                        ui.label(
                                            RichText::new(&target.label)
                                                .size(12.0)
                                                .family(super::theme::semibold_family())
                                                .color(tokens.text_primary),
                                        );
                                        if !is_installed {
                                            badge_pill(ui, "Not found", tokens.accent_amber);
                                        }
                                    });
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(target.subtitle())
                                                .size(10.0)
                                                .color(tokens.text_muted),
                                        )
                                        .truncate(),
                                    );
                                });
                                if !target.is_builtin() {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .add(
                                                    StyledButton::new(tokens, "×", ButtonTone::Ghost)
                                                        .font_size(12.0)
                                                        .text_color(tokens.accent_coral)
                                                        .corner_radius(5)
                                                        .min_size(egui::vec2(22.0, 22.0))
                                                        .accessible_label(format!(
                                                            "Remove launcher {}",
                                                            target.label
                                                        )),
                                                )
                                                .clicked()
                                            {
                                                remove_idx = Some(idx);
                                            }
                                        },
                                    );
                                }
                            });
                            if idx + 1 < target_count {
                                ui.add_space(4.0);
                            }
                        }
                        if let Some(idx) = remove_idx {
                            open_targets.remove(idx);
                            state.refresh_open_in_availability(open_targets);
                            actions.dirty = true;
                        }

                        ui.add_space(8.0);
                        let (sep3_rect, _) =
                            ui.allocate_exact_size(egui::vec2(inner_w, 1.0), Sense::hover());
                        ui.painter().line_segment(
                            [sep3_rect.left_center(), sep3_rect.right_center()],
                            Stroke::new(1.0, tokens.border_subtle),
                        );
                        ui.add_space(6.0);

                        ui.label(
                            RichText::new("Add custom launcher")
                                .size(11.5)
                                .family(super::theme::semibold_family())
                                .color(tokens.text_secondary),
                        );
                        ui.add_space(4.0);

                        let lbl_resp = ui.add(
                            egui::TextEdit::singleline(&mut state.open_in_draft_label)
                                .id_salt("open_in_draft_label")
                                .hint_text("Label (e.g. Cursor, VS Code, Ghostty)")
                                .desired_width(inner_w)
                                .margin(Margin::symmetric(8, 4)),
                        );
                        enhance_standard_focus(ui, &lbl_resp, 5, tokens);
                        ui.add_space(4.0);

                        let prog_resp = ui.add(
                            egui::TextEdit::singleline(&mut state.open_in_draft_program)
                                .id_salt("open_in_draft_program")
                                .hint_text("Command (e.g. cursor, code, zed)")
                                .desired_width(inner_w)
                                .margin(Margin::symmetric(8, 4)),
                        );
                        enhance_standard_focus(ui, &prog_resp, 5, tokens);
                        ui.add_space(4.0);

                        let args_resp = ui.add(
                            egui::TextEdit::singleline(&mut state.open_in_draft_args)
                                .id_salt("open_in_draft_args")
                                .hint_text("Args (optional, default: {{worktree_path}})")
                                .desired_width(inner_w)
                                .margin(Margin::symmetric(8, 4)),
                        );
                        enhance_standard_focus(ui, &args_resp, 5, tokens);
                        ui.add_space(4.0);

                        ui.label(
                            RichText::new(
                                "Placeholders: {{worktree_path}}, {{repo_root}}, {{branch}}",
                            )
                            .size(10.0)
                            .color(tokens.text_muted),
                        );
                        ui.add_space(6.0);

                        let can_add = !state.open_in_draft_label.trim().is_empty()
                            && !state.open_in_draft_program.trim().is_empty();
                        if ui
                            .add_enabled(
                                can_add,
                                StyledButton::new(tokens, "+ Add launcher", ButtonTone::Primary)
                                    .font_size(11.5)
                                    .strong()
                                    .corner_radius(7)
                                    .min_size(egui::vec2(inner_w, 28.0)),
                            )
                            .clicked()
                        {
                            let label = state.open_in_draft_label.trim().to_string();
                            let program = state.open_in_draft_program.trim().to_string();
                            let args = parse_args_template(&state.open_in_draft_args);
                            let id = format!("custom-{}", Uuid::new_v4().simple());
                            open_targets.push(OpenTarget {
                                id,
                                label,
                                kind: OpenTargetKind::CustomCommand { program, args },
                                enabled: true,
                            });
                            state.refresh_open_in_availability(open_targets);
                            state.open_in_draft_label.clear();
                            state.open_in_draft_program.clear();
                            state.open_in_draft_args.clear();
                            actions.dirty = true;
                        }
                    }
                });
        });

    if actions.copy_and_open_target.is_some() {
        state.close_open_in_menu();
        return;
    }

    if let Some(target) = chosen_target {
        state.close_open_in_menu();
        *last_open_target_id = Some(target.id.clone());
        actions.open_target_selected = Some(target.id.clone());
        actions.dirty = true;
        if !state.start_open_worktree_in(ctx, target, launch_ctx.clone()) {
            actions.toast = Some((
                "Another launcher is already running.".to_string(),
                tokens.accent_amber,
            ));
        }
        return;
    }

    if copy_path_clicked {
        state.close_open_in_menu();
        actions.copy_text = Some(launch_ctx.target_path.display().to_string());
        actions.toast = Some(("Copied worktree path".to_string(), tokens.accent_sky));
        return;
    }

    if copy_cd_clicked {
        state.close_open_in_menu();
        actions.copy_text = Some(shell_cd_command(&launch_ctx.target_path));
        actions.toast = Some(("Copied cd command".to_string(), tokens.accent_sky));
        return;
    }

    if !state.open_in_menu_opened_this_frame && area_resp.response.clicked_elsewhere() {
        state.close_open_in_menu();
    }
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
            ui.make_persistent_id("wizard_add_repo_border"),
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
                    state.new_repo_checks.list(
                        ui,
                        tokens,
                        ui.make_persistent_id("new_repo_checks"),
                        &mut state.new_repo_guidance,
                    );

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
                            state.new_repo_checks.commit_draft(&mut state.new_repo_guidance);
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
                            state.new_repo_checks = Default::default();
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
/// inspection). Stays on Step 1 so the user can pick or create a worktree before advancing.
/// Split out of the card loop so the loop can borrow `data.repos` in place.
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
    }

    if let Some(saved_local) = &repo.local_path
        && mission.attached_repo_path.is_none()
        && saved_local.is_dir()
    {
        attach_local_folder_to_mission(mission, saved_local, state, tokens, actions);
    }
    actions.dirty = true;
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
                    optional_field_label(&mut cols[1], tokens, "Task Title", 12.0, true);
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
            actions.dirty |= state.verification.show(
                ui, tokens, repo, &mut [], Some((mission_id, true)),
            );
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

/// Attaches `folder` to `mission`, inspects git worktrees/branch read-only, and updates cache.
fn attach_local_folder_to_mission(
    mission: &mut Mission,
    folder: &Path,
    state: &mut WizardState,
    tokens: &ThemeTokens,
    actions: &mut WizardActions,
) {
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
            state.wt_health_probe_key = None;
            actions.dirty = true;
            actions.toast = Some((toast_msg, tokens.accent_mint));
        }
        Err(err) => {
            actions.toast = Some((err, tokens.accent_coral));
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
        state.wt_new_branch_open = false;
        state.wt_new_branch_name.clear();
        state.wt_new_branch_error = None;
        state.close_wt_menu();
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
                    state.wt_health_probe_key = None;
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
                    .on_hover_text("Remove attached local folder from this task")
                    .clicked()
                {
                    mission.clear_attached_local_repo();
                    state.attached_repo_path_buf.clear();
                    state.attached_git_cache_key = None;
                    state.attached_git_cache = None;
                    state.wt_health_probe_key = None;
                    state.wt_health_cache.clear();
                    state.wt_create_open = false;
                    state.wt_branch_query.clear();
                    state.wt_origin_error = None;
                    state.wt_new_branch_open = false;
                    state.wt_new_branch_name.clear();
                    state.wt_new_branch_error = None;
                    state.close_wt_menu();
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
                    let effective_base = if !mission.base_branch.trim().is_empty() {
                        Some(mission.base_branch.trim().to_string())
                    } else {
                        info.default_base_branch.clone()
                    };
                    let probe_key = (
                        mission.id,
                        attached_path.clone(),
                        effective_base.clone().unwrap_or_default(),
                    );
                    if state.wt_health_probe_key.as_ref() != Some(&probe_key)
                        && !state.wt_health_in_flight
                    {
                        state.wt_health_probe_key = Some(probe_key);
                        let wt_paths: Vec<PathBuf> =
                            info.worktrees.iter().map(|wt| wt.path.clone()).collect();
                        state.start_worktree_health_probe(ui.ctx(), wt_paths, effective_base);
                    }

                    ui.add_space(8.0);
                    let heading = if info.worktrees.len() > 1 {
                        format!(
                            "Choose target for this task ({} detected)",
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
                    let is_mutating = state.is_wt_mutating();
                    let is_syncing =
                        matches!(state.wt_mutation_kind, Some(WorktreeMutationKind::Sync { .. }));
                    let active_status_text = state.wt_mutation_kind.as_ref().map(|kind| match kind {
                        WorktreeMutationKind::Create { branch_label }
                        | WorktreeMutationKind::CreateNewBranch { branch_label } => {
                            if branch_label.is_empty() {
                                "Creating worktree...".to_string()
                            } else {
                                format!("Creating '{branch_label}'...")
                            }
                        }
                        WorktreeMutationKind::Sync { branch_label } => {
                            format!("Syncing '{branch_label}'...")
                        }
                        WorktreeMutationKind::Remove { branch_label, .. } => {
                            if branch_label.is_empty() {
                                "Removing worktree...".to_string()
                            } else {
                                format!("Removing '{branch_label}'...")
                            }
                        }
                    });
                    let removing_wt_path = match &state.wt_mutation_kind {
                        Some(WorktreeMutationKind::Remove { worktree_path, .. }) => {
                            Some(worktree_path.clone())
                        }
                        _ => None,
                    };

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.label(
                            RichText::new(heading)
                                .size(11.5)
                                .strong()
                                .color(tokens.text_secondary),
                        );
                        if let Some(status_text) = &active_status_text {
                            ui.add(
                                egui::Spinner::new()
                                    .size(11.0)
                                    .color(tokens.accent_mint),
                            );
                            ui.label(
                                RichText::new(status_text)
                                    .size(10.5)
                                    .color(tokens.text_muted),
                            );
                        }
                        if main_root.is_some() {
                            right_aligned_horizontal(
                                ui,
                                ("wizard_origin_wt_hdr", mission.id),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    if let Some((wt_path, branch)) = selected_linked {
                                        let sync_label = if is_syncing {
                                            "Syncing..."
                                        } else {
                                            "Sync origin"
                                        };
                                        if ui
                                            .add_enabled(
                                                !is_mutating,
                                                StyledButton::new(
                                                    tokens,
                                                    sync_label,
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
                                            // A clean status can still hide unpushed commits.
                                            let description = format!(
                                                "Resetting {} to origin/{branch} will discard local commits, uncommitted changes and untracked files.",
                                                wt_path.display()
                                            );
                                            actions.request_delete = Some(
                                                DeleteRequest::new(
                                                    DeleteTarget::SyncWorktree {
                                                        mission_id: mission.id,
                                                        main_repo_root: main_root.to_path_buf(),
                                                        worktree_path: wt_path,
                                                        branch: branch.clone(),
                                                    },
                                                    "Reset worktree to origin?",
                                                    branch,
                                                    description,
                                                )
                                                .with_confirm_label("Reset to Origin"),
                                            );
                                        }
                                    }
                                    let new_branch_open = state.wt_new_branch_open;
                                    if ui
                                        .add(
                                            StyledButton::new(
                                                tokens,
                                                "+ New Branch",
                                                ButtonTone::SoftAccent(tokens.accent_sky),
                                            )
                                            .disclosure_chevron(new_branch_open)
                                            .font_size(11.0)
                                            .corner_radius(7)
                                            .padding(egui::vec2(8.0, 3.0))
                                            .accessible_label(
                                                "Create a new local branch worktree",
                                            ),
                                        )
                                        .on_hover_text(
                                            "Create a new local branch in a linked worktree",
                                        )
                                        .clicked()
                                    {
                                        state.wt_new_branch_open = !new_branch_open;
                                        if state.wt_new_branch_open {
                                            state.wt_create_open = false;
                                        }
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
                                        if state.wt_create_open {
                                            state.wt_new_branch_open = false;
                                        }
                                    }
                                },
                            );
                        }
                    });
                    ui.add_space(5.0);

                    if let Some(main_root) = main_root.as_deref()
                        && state.wt_new_branch_open
                    {
                        render_new_branch_worktree_panel(
                            ui,
                            tokens,
                            mission,
                            main_root,
                            info.default_base_branch.as_deref(),
                            state,
                        );
                        ui.add_space(5.0);
                    }

                    if let Some(main_root) = main_root.as_deref()
                        && state.wt_create_open
                    {
                        render_origin_worktree_panel(ui, tokens, mission, main_root, state);
                        ui.add_space(5.0);
                    }

                    state.wt_menu_opened_this_frame = false;
                    let mut open_menu_target: Option<(PathBuf, String, String, bool)> = None;

                    for (idx, wt) in info.worktrees.iter().enumerate() {
                        let is_selected = selected_idx == Some(idx);
                        let is_removing_this = removing_wt_path
                            .as_deref()
                            .is_some_and(|p| paths_match(p, &wt.path));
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
                        let can_delete_wt = !wt.is_main && main_root.is_some();
                        let wt_health = state.cached_worktree_health(&wt.path).cloned();

                        let mut card_clicked = false;
                        let row_w = ui.available_width();
                        let menu_btn_w = 28.0;
                        let card_w = (row_w - menu_btn_w - 6.0).max(140.0);
                        let menu_is_open = state
                            .open_wt_menu_path
                            .as_deref()
                            .is_some_and(|open_p| paths_match(open_p, &wt.path));

                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.allocate_ui_with_layout(
                                egui::vec2(card_w, 0.0),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    let card_resp = render_worktree_target_card(
                                        ui,
                                        tokens,
                                        badge_label,
                                        badge_col,
                                        &branch_text,
                                        &short_path,
                                        &acc_label,
                                        &wt.path,
                                        is_selected,
                                        is_removing_this,
                                        wt_health.as_ref(),
                                    );
                                    card_clicked = card_resp.clicked();
                                },
                            );

                            let menu_resp = ui
                                .add_enabled(
                                    !is_removing_this,
                                    StyledButton::new(tokens, "...", ButtonTone::Ghost)
                                        .font_size(12.0)
                                        .strong()
                                        .selected(menu_is_open)
                                        .corner_radius(7)
                                        .min_size(egui::vec2(menu_btn_w, 28.0))
                                        .accessible_label(format!(
                                            "Worktree actions for {branch_text}"
                                        )),
                                )
                                .on_hover_text("Worktree actions");
                            if menu_resp.clicked() {
                                if menu_is_open {
                                    state.close_wt_menu();
                                } else {
                                    state.close_open_in_menu();
                                    state.open_wt_menu_path = Some(wt.path.clone());
                                    state.open_wt_menu_anchor =
                                        Some(menu_resp.rect.right_bottom());
                                    state.wt_menu_opened_this_frame = true;
                                }
                            }
                        });

                        if state
                            .open_wt_menu_path
                            .as_deref()
                            .is_some_and(|open_p| paths_match(open_p, &wt.path))
                        {
                            open_menu_target = Some((
                                wt.path.clone(),
                                wt.branch.clone().unwrap_or_default(),
                                branch_text.clone(),
                                can_delete_wt,
                            ));
                        }

                        if card_clicked && !is_selected && !is_removing_this {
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

                    if let Some((wt_path, raw_branch, branch_label, can_delete)) = open_menu_target
                    {
                        render_worktree_actions_menu(
                            ui.ctx(),
                            tokens,
                            mission.id,
                            main_root.as_deref(),
                            &wt_path,
                            &raw_branch,
                            &branch_label,
                            can_delete,
                            state,
                            actions,
                        );
                    } else if state.is_wt_menu_open() {
                        state.close_wt_menu();
                    }

                    // Optional base branch override for diffs/reviews
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let base_lbl =
                            optional_field_label(ui, tokens, "Base branch", 11.5, false);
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

fn build_worktree_cleanup_delete_request(
    mission_id: Uuid,
    main_root: &Path,
    wt_path: &Path,
    raw_branch: &str,
) -> DeleteRequest {
    let item_label = if raw_branch.trim().is_empty() {
        wt_path
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_string)
            .unwrap_or_else(|| wt_path.display().to_string())
    } else {
        raw_branch.to_string()
    };
    let description = format!(
        "Confirming force-removes the worktree at {} and discards any uncommitted or untracked changes in it.",
        wt_path.display()
    );
    DeleteRequest::new(
        DeleteTarget::WorktreeCleanup {
            mission_id,
            main_repo_root: main_root.to_path_buf(),
            worktree_path: wt_path.to_path_buf(),
            branch: raw_branch.to_string(),
        },
        "Delete worktree?",
        item_label,
        description,
    )
    .with_cancel_label("Keep Worktree")
    .with_confirm_label("Force Remove")
}

#[allow(clippy::too_many_arguments)]
fn render_worktree_target_card(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    badge_label: &str,
    badge_col: Color32,
    branch_text: &str,
    short_path: &str,
    acc_label: &str,
    full_path: &Path,
    is_selected: bool,
    is_removing: bool,
    health: Option<&WorktreeHealth>,
) -> egui::Response {
    interactive_card(
        ui,
        tokens,
        InteractiveCardStyle::new(badge_col)
            .selected(is_selected)
            .corner_radius(8)
            .inner_margin(Margin::symmetric(10, 7))
            .idle_fill(tokens.bg_surface)
            .selected_stroke_width(1.5),
        acc_label,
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
                        RichText::new(branch_text)
                            .size(12.0)
                            .strong()
                            .monospace()
                            .color(tokens.text_primary),
                    )
                    .selectable(false),
                );
                if is_removing {
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new("Removing...")
                                        .size(10.5)
                                        .strong()
                                        .color(tokens.accent_coral),
                                )
                                .selectable(false),
                            );
                            ui.add(
                                egui::Spinner::new()
                                    .size(11.0)
                                    .color(tokens.accent_coral),
                            );
                        },
                    );
                } else if is_selected {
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
                    RichText::new(short_path)
                        .size(10.5)
                        .monospace()
                        .color(tokens.text_muted),
                )
                .truncate()
                .selectable(false),
            );
            if let Some(h) = health {
                ui.add_space(3.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(5.0, 3.0);
                    if h.is_clean() {
                        badge_pill(ui, "clean", tokens.accent_mint);
                    } else {
                        badge_pill(ui, &format!("{} dirty", h.dirty_count), tokens.accent_amber);
                    }
                    if h.ahead > 0 {
                        badge_pill(ui, &format!("↑{}", h.ahead), tokens.accent_sky);
                    }
                    if h.behind > 0 {
                        badge_pill(ui, &format!("↓{}", h.behind), tokens.accent_amber);
                    }
                    if h.diff_added > 0 || h.diff_deleted > 0 {
                        badge_pill(
                            ui,
                            &format!("+{} -{}", h.diff_added, h.diff_deleted),
                            tokens.accent_mint,
                        );
                    }
                });
            }
        },
    )
    .on_hover_text(full_path.display().to_string())
}

#[allow(clippy::too_many_arguments)]
fn render_worktree_actions_menu(
    ctx: &egui::Context,
    tokens: &ThemeTokens,
    mission_id: Uuid,
    main_root: Option<&Path>,
    wt_path: &Path,
    raw_branch: &str,
    branch_label: &str,
    can_delete: bool,
    state: &mut WizardState,
    actions: &mut WizardActions,
) {
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, egui::Key::Escape)) {
        state.close_wt_menu();
        return;
    }

    let show_delete = can_delete && main_root.is_some();
    let menu_width = 172.0;
    let screen = ctx.content_rect();
    let anchor = state.open_wt_menu_anchor.unwrap_or_else(|| screen.center());
    let x = (anchor.x - menu_width).clamp(screen.left() + 8.0, screen.right() - menu_width - 8.0);
    let min_bottom_pad = if show_delete { 88.0 } else { 52.0 };
    let y = (anchor.y + 4.0).clamp(screen.top() + 8.0, screen.bottom() - min_bottom_pad);

    let is_mutating = state.is_wt_mutating();
    let mut copy_path_clicked = false;
    let mut delete_clicked = false;
    let shadow_alpha = if tokens.is_dark { 140 } else { 50 };
    let copy_label = if show_delete {
        "Copy worktree path"
    } else {
        "Copy path"
    };
    let copy_acc_label = if show_delete {
        format!("Copy worktree path for {branch_label}")
    } else {
        format!("Copy path for {branch_label}")
    };

    let area_resp = egui::Area::new(egui::Id::unique("wizard_worktree_actions_menu"))
        .kind(egui::UiKind::Menu)
        .order(Order::Foreground)
        .fixed_pos(Pos2::new(x, y))
        .show(ctx, |ui| {
            Frame::new()
                .fill(tokens.bg_surface_elevated)
                .stroke(Stroke::new(1.0, tokens.border_subtle))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::same(5))
                .shadow(Shadow {
                    offset: [0, 8],
                    blur: 20,
                    spread: 0,
                    color: color_with_alpha(Color32::BLACK, shadow_alpha),
                })
                .show(ui, |ui| {
                    let inner_w = menu_width - 10.0;
                    ui.set_width(inner_w);
                    let copy_resp = ui.add(
                        StyledButton::new(tokens, copy_label, ButtonTone::Ghost)
                            .font_size(12.0)
                            .corner_radius(6)
                            .min_size(egui::vec2(inner_w, 28.0))
                            .accessible_label(copy_acc_label),
                    );
                    if copy_resp.clicked() {
                        copy_path_clicked = true;
                    }

                    if show_delete {
                        ui.add_space(4.0);
                        let (sep_rect, _) =
                            ui.allocate_exact_size(egui::vec2(inner_w, 1.0), Sense::hover());
                        ui.painter().line_segment(
                            [sep_rect.left_center(), sep_rect.right_center()],
                            Stroke::new(1.0, tokens.border_subtle),
                        );
                        ui.add_space(4.0);

                        let resp = ui.add_enabled(
                            !is_mutating,
                            StyledButton::new(tokens, "Delete worktree", ButtonTone::Ghost)
                                .font_size(12.0)
                                .text_color(tokens.accent_coral)
                                .corner_radius(6)
                                .min_size(egui::vec2(inner_w, 28.0))
                                .accessible_label(format!("Delete worktree {branch_label}")),
                        );
                        if resp.clicked() {
                            delete_clicked = true;
                        }
                    }
                });
        });

    if copy_path_clicked {
        state.close_wt_menu();
        actions.copy_text = Some(wt_path.display().to_string());
        let toast_msg = if show_delete {
            "Copied worktree path"
        } else {
            "Copied path"
        };
        actions.toast = Some((toast_msg.to_string(), tokens.accent_sky));
        return;
    }

    if delete_clicked && let Some(main_root) = main_root {
        state.close_wt_menu();
        actions.request_delete = Some(build_worktree_cleanup_delete_request(
            mission_id, main_root, wt_path, raw_branch,
        ));
        return;
    }

    if !state.wt_menu_opened_this_frame && area_resp.response.clicked_elsewhere() {
        state.close_wt_menu();
    }
}

/// Renders the inline "+ New Branch" worktree creation panel under the detected worktrees heading.
fn render_new_branch_worktree_panel(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    mission: &Mission,
    main_root: &Path,
    default_base_branch: Option<&str>,
    state: &mut WizardState,
) {
    if !state.wt_new_branch_open {
        return;
    }

    let base_ref = if !mission.base_branch.trim().is_empty() {
        Some(mission.base_branch.trim().to_string())
    } else {
        default_base_branch
            .map(str::trim)
            .filter(|b| !b.is_empty())
            .map(str::to_string)
    };
    let is_mutating = state.is_wt_mutating();
    let is_creating = matches!(
        state.wt_mutation_kind,
        Some(WorktreeMutationKind::CreateNewBranch { .. })
    );
    let mut create_clicked = false;

    Frame::new()
        .fill(tokens.bg_surface)
        .stroke(Stroke::new(
            1.0,
            color_with_alpha(tokens.accent_sky, if tokens.is_dark { 110 } else { 90 }),
        ))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(9))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let subtitle = match &base_ref {
                Some(base) => {
                    format!("Create a new local branch worktree off '{base}' (never mutates main).")
                }
                None => "Create a new local branch worktree off HEAD (never mutates main)."
                    .to_string(),
            };
            ui.label(RichText::new(subtitle).size(11.0).color(tokens.text_muted));
            ui.add_space(5.0);

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let branch_resp = ui.add_enabled(
                    !is_mutating,
                    egui::TextEdit::singleline(&mut state.wt_new_branch_name)
                        .id_salt(("wizard_wt_new_branch_name", mission.id))
                        .hint_text("new branch (e.g. feat/my-feature)")
                        .desired_width((ui.available_width() - 134.0).max(140.0))
                        .margin(Margin::symmetric(9, 5)),
                );
                branch_resp.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::TextInput,
                        ui.is_enabled(),
                        "New branch name",
                    )
                });
                enhance_standard_focus(ui, &branch_resp, 6, tokens);
                if !is_mutating
                    && branch_resp.lost_focus()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                    && !state.wt_new_branch_name.trim().is_empty()
                {
                    create_clicked = true;
                }

                let btn_label = if is_creating {
                    "Creating..."
                } else {
                    "Create Worktree"
                };
                let can_create = !is_mutating && !state.wt_new_branch_name.trim().is_empty();
                if ui
                    .add_enabled(
                        can_create,
                        StyledButton::new(
                            tokens,
                            btn_label,
                            ButtonTone::SoftAccent(tokens.accent_sky),
                        )
                        .font_size(11.5)
                        .strong()
                        .corner_radius(7)
                        .padding(egui::vec2(9.0, 3.0))
                        .accessible_label("Create new branch worktree"),
                    )
                    .on_disabled_hover_text("Enter a local branch name to create")
                    .clicked()
                {
                    create_clicked = true;
                }
            });

            if let Some(err) = &state.wt_new_branch_error {
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(RichText::new(err).size(10.5).color(tokens.accent_coral))
                        .wrap(),
                );
            }
        });

    if create_clicked {
        let branch_name = state.wt_new_branch_name.clone();
        state.start_create_new_branch_worktree(
            ui.ctx(),
            mission.id,
            main_root.to_path_buf(),
            branch_name,
            base_ref,
        );
    }
}

/// Renders the inline "Checkout origin worktree" panel under the detected worktrees heading.
fn render_origin_worktree_panel(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    mission: &mut Mission,
    main_root: &Path,
    state: &mut WizardState,
) {
    if !state.wt_create_open {
        return;
    }

    if state.wt_origin_branches_repo.as_deref() != Some(main_root) {
        state.wt_origin_branches.clear();
        state.start_fetch_origin_branches(ui.ctx(), main_root.to_path_buf(), false);
    }

    let is_fetching = state.is_wt_fetching();
    let is_mutating = state.is_wt_mutating();
    let is_creating = matches!(
        state.wt_mutation_kind,
        Some(WorktreeMutationKind::Create { .. })
    );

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
                    "Check out an origin branch or fast-forward a clean worktree.",
                )
                .size(11.0)
                .color(tokens.text_muted),
            );
            ui.add_space(5.0);

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let branch_resp = ui.add_enabled(
                    !is_mutating,
                    egui::TextEdit::singleline(&mut state.wt_branch_query)
                        .id_salt(("wizard_wt_branch_query", mission.id))
                        .hint_text("origin branch (e.g. feat/my-branch)")
                        .desired_width((ui.available_width() - 196.0).max(140.0))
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
                if !is_mutating
                    && branch_resp.lost_focus()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                {
                    create_clicked = true;
                }

                let fetch_label = if is_fetching { "Fetching..." } else { "Fetch" };
                if ui
                    .add_enabled(
                        !is_fetching,
                        StyledButton::new(tokens, fetch_label, ButtonTone::Ghost)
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

                let create_label = if is_creating {
                    "Creating..."
                } else {
                    "Create & Match"
                };
                if ui
                    .add_enabled(
                        !is_mutating,
                        StyledButton::new(
                            tokens,
                            create_label,
                            ButtonTone::SoftAccent(tokens.accent_mint),
                        )
                        .font_size(11.5)
                        .strong()
                        .corner_radius(7)
                        .padding(egui::vec2(9.0, 3.0))
                        .accessible_label("Create worktree and match origin"),
                    )
                    .on_hover_text("Create or fast-forward a clean worktree to origin")
                    .clicked()
                {
                    create_clicked = true;
                }
            });

            if is_fetching {
                ui.add_space(5.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.add(egui::Spinner::new().size(12.0).color(tokens.accent_sky));
                    ui.label(
                        RichText::new("Fetching origin branches in background...")
                            .size(10.5)
                            .color(tokens.text_muted),
                    );
                });
            }

            let matches = origin_branch_matches(&state.wt_origin_branches, &state.wt_branch_query);
            if !matches.is_empty() {
                ui.add_space(5.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(5.0, 4.0);
                    for branch in matches {
                        if ui
                            .add_enabled(
                                !is_mutating,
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
        state.start_fetch_origin_branches(ui.ctx(), main_root.to_path_buf(), true);
    }

    if create_clicked {
        let query = state.wt_branch_query.clone();
        state.start_create_origin_worktree(ui.ctx(), mission.id, main_root.to_path_buf(), query);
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

fn plan_hint(mission: &Mission, playbooks: &[Playbook], state: &WizardState) -> &'static str {
    if state.has_plan_edit() {
        "Save or cancel the edit before opening Prompt."
    } else if mission_has_step2_plan(mission, playbooks) {
        "Review your requirements before sharing the brief."
    } else if mission.is_fast_mode() {
        "Add at least one requirement to unlock Prompt."
    } else {
        "Add at least one requirement, focus area, or playbook to unlock Prompt."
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
            RichText::new(plan_hint(mission, playbooks, state))
                .size(12.0)
                .color(tokens.text_muted),
        );
        ui.add_space(12.0);

        render_extra_checks_section(ui, tokens, mission, state, actions);
        render_carried_checks_section(ui, tokens, mission, state, actions);
        render_carried_notes_section(ui, tokens, mission, actions);
        render_starting_files_section(ui, tokens, mission, actions);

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
        let lock_reason = state.plan_lock_reason(mission, playbooks);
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
            RichText::new(plan_hint(mission, playbooks, state))
                .size(12.0)
                .color(tokens.text_muted),
        );
        ui.add_space(12.0);
        render_extra_checks_section(ui, tokens, mission, state, actions);
        render_carried_checks_section(ui, tokens, mission, state, actions);
        render_carried_notes_section(ui, tokens, mission, actions);
        render_starting_files_section(ui, tokens, mission, actions);
        ui.add_space(12.0);
        let lock_reason = state.plan_lock_reason(mission, playbooks);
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

fn render_starting_files_section(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    mission: &mut Mission,
    actions: &mut WizardActions,
) {
    if mission.reference_files.is_empty() {
        return;
    }

    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(
            RichText::new("Starting Files")
                .size(12.5)
                .strong()
                .color(tokens.text_secondary),
        );
        badge_pill(
            ui,
            &mission.reference_files.len().to_string(),
            tokens.accent_sky,
        );
        if mission.reference_files.len() > 1 {
            right_aligned_horizontal(ui, ("wizard_starting_files_clear", mission.id), |ui| {
                if ui
                    .add(
                        StyledButton::new(tokens, "Clear", ButtonTone::Ghost)
                            .font_size(10.5)
                            .text_color(tokens.text_muted)
                            .corner_radius(6)
                            .padding(egui::vec2(6.0, 2.0))
                            .accessible_label("Clear all starting files"),
                    )
                    .on_hover_text("Remove all starting files from this task")
                    .clicked()
                {
                    mission.reference_files.clear();
                    actions.dirty = true;
                }
            });
        }
    });
    ui.add_space(5.0);

    let mut remove_idx: Option<usize> = None;
    let row_width = ui.available_width();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 5.0);
        for (idx, path) in mission.reference_files.iter().enumerate() {
            // Reserve the frame, gap and remove button before wrapping the whole chip.
            let chrome = 16.0 + 5.0 + 18.0;
            let limit = (row_width - chrome).max(1.0);
            let layout = |text: &str| {
                egui::WidgetText::from(RichText::new(text).color(tokens.text_primary))
                    .into_galley(
                        ui,
                        Some(egui::TextWrapMode::Truncate),
                        limit,
                        egui::FontId::monospace(11.0),
                    )
            };
            let mut galley = layout(path);
            if galley.elided && let Some((_, name)) = path.rsplit_once(['/', '\\']) {
                galley = layout(&format!("…/{name}"));
            }
            let label_width = galley.size().x.ceil();
            ui.allocate_ui_with_layout(
                egui::vec2(label_width + chrome, 26.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    Frame::new()
                        .fill(tokens.bg_surface_elevated)
                        .stroke(Stroke::new(1.0, tokens.border_subtle))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::symmetric(7, 3))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 5.0;
                                ui.label(galley).on_hover_text(path);
                                if ui
                                    .add(
                                        StyledButton::new(tokens, "×", ButtonTone::Ghost)
                                            .font_size(11.5)
                                            .text_color(tokens.accent_coral)
                                            .corner_radius(5)
                                            .min_size(egui::vec2(18.0, 18.0))
                                            .padding(egui::vec2(3.0, 1.0))
                                            .accessible_label(format!(
                                                "Remove starting file {path}"
                                            )),
                                    )
                                    .on_hover_text(format!("Remove {path}"))
                                    .clicked()
                                {
                                    remove_idx = Some(idx);
                                }
                            });
                        });
                },
            );
        }
    });

    if let Some(idx) = remove_idx
        && idx < mission.reference_files.len()
    {
        mission.reference_files.remove(idx);
        actions.dirty = true;
    }
}

fn render_extra_checks_section(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    mission: &mut Mission,
    state: &mut WizardState,
    actions: &mut WizardActions,
) {
    use super::check_list::Change;
    let result = state.checks.show(
        ui,
        tokens,
        egui::Id::unique(("task_checks", mission.id)),
        &mission.extra_checks,
        super::check_list::Kind::Task,
    );
    if let Some(text) = result.copy {
        actions.copy_text = Some(text);
        actions.toast = Some(("Copied".into(), tokens.accent_sky));
    }
    let Some(change) = result.change else { return };
    match change {
        Change::Remove(index, focus) => {
            actions.request_delete = Some(
                DeleteRequest::new(
                    DeleteTarget::ExtraCheck {
                        mission_id: mission.id,
                        index,
                    },
                    "Delete item?",
                    &mission.extra_checks[index],
                    "Permanently removes this item.",
                )
                .with_restore_focus(focus),
            );
            return;
        }
        Change::Edit(index, text) => mission.extra_checks[index] = text,
        Change::Add(text) => mission.extra_checks.push(text),
        Change::Reorder(event) => {
            apply_reorder(&mut mission.extra_checks, event);
        }
    }
    actions.dirty = true;
}

fn format_prompt_stats_label(stats: crate::model::PromptStats) -> String {
    let line_unit = if stats.lines == 1 { "line" } else { "lines" };
    if stats.image_count > 0 {
        format!("{} {line_unit} · {} img", stats.lines, stats.image_count)
    } else {
        format!("{} {line_unit}", stats.lines)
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
            let requirements = mission
                .extra_checks
                .iter()
                .filter(|check| !check.trim().is_empty())
                .count();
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
            if let Some(c) = compiled
                && mission.is_edited_since_last_copy(&c.mission_md)
            {
                ui.scope(|ui| {
                    badge_pill(ui, "Edited since copy", tokens.accent_amber);
                })
                .response
                .on_hover_text("This task changed since you last copied its prompt.");
            }
        });

        ui.add_space(12.0);

        // Short / Full / .md preview selector + live stats & Expand/Compact toggle.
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
                                ui.make_persistent_id("wizard_output_tab_pill"),
                                rect,
                                DURATION_FAST,
                            );
                            let radius = CornerRadius::same(6);
                            ui.painter().set(
                                fill_slot,
                                Shape::rect_filled(gliding, radius, tokens.bg_surface_elevated),
                            );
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

            if let Some(c) = compiled {
                let active_preview_str: &str = match output_tab {
                    OutputTab::OneLiner => &c.one_liner,
                    OutputTab::FullPrompt => &c.full_prompt,
                    OutputTab::MissionMarkdown => &c.mission_md,
                };
                let stats_label = format_prompt_stats_label(prompt_stats(active_preview_str));
                right_aligned_horizontal(ui, ("wizard_step3_preview_meta", mission.id), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(
                        RichText::new(&stats_label)
                            .size(11.0)
                            .monospace()
                            .color(tokens.text_muted),
                    );
                    let toggle_label = if state.preview_expanded {
                        "Compact"
                    } else {
                        "Expand"
                    };
                    let toggle_hover = if state.preview_expanded {
                        "Shrink prompt preview"
                    } else {
                        "Expand prompt preview"
                    };
                    if ui
                        .add(
                            StyledButton::new(tokens, toggle_label, ButtonTone::Ghost)
                                .font_size(11.0)
                                .corner_radius(6)
                                .padding(egui::vec2(8.0, 3.0)),
                        )
                        .on_hover_text(toggle_hover)
                        .clicked()
                    {
                        state.preview_expanded = !state.preview_expanded;
                    }
                });
            }
        });

        ui.add_space(10.0);

        // Clean Read-Only Monospace Preview Box with dynamic height and subtle tab switch crossfade
        let tab_key = match output_tab {
            OutputTab::OneLiner => 0u64,
            OutputTab::FullPrompt => 1u64,
            OutputTab::MissionMarkdown => 2u64,
        };
        let preview_t = transition_progress(
            ui.ctx(),
            ui.make_persistent_id("wizard_preview_tab_fade"),
            tab_key,
            DURATION_FAST,
        );
        let viewport_h = ui.ctx().content_rect().height();
        let preview_max_h = if state.preview_expanded {
            (viewport_h * 0.56).clamp(320.0, 620.0)
        } else {
            (viewport_h * 0.30).clamp(185.0, 340.0)
        };
        let preview_min_h = if state.preview_expanded { 280.0 } else { 145.0 };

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
                                .max_height(preview_max_h)
                                .min_scrolled_height(preview_min_h)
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
                        StyledButton::new(tokens, "Save & Copy Path", ButtonTone::Secondary)
                            .font_size(11.5)
                            .corner_radius(7),
                    )
                    .on_hover_text(format!("Save the current brief to {}", c.mission_file_path.display()))
                    .clicked()
                {
                    actions.copy_file_path = true;
                }

                let report_cb = ui
                    .checkbox(
                        &mut mission.include_report_instructions,
                        "Include report-back",
                    )
                    .on_hover_text(
                        "Adds instructions for the agent to drop a TOML report into ShipDeck's report inbox (no CLI required) with a summary, findings and optional suggestions for reusable verification checks.",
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
                state,
                actions,
            );
        });
    }

    ui.add_space(10.0);

    // Bottom Completion Card (with actions first so Mark Done stays above the fold)
    let group_key = data.missions[m_idx].group_key();
    let is_done = is_mission_group_done_in(&data.missions, group_key);
    let done_cleanup_candidate = if is_done {
        let m = &data.missions[m_idx];
        match (&m.worktree_path, &m.attached_repo_path) {
            (Some(wt_path), Some(main_root))
                if !paths_match(wt_path, main_root) && wt_path.exists() =>
            {
                let referenced_by_other_active = data.missions.iter().any(|other| {
                    other.id != mission_id
                        && !is_mission_group_done_in(&data.missions, other.group_key())
                        && other
                            .worktree_path
                            .as_deref()
                            .is_some_and(|p| paths_match(p, wt_path))
                });
                if referenced_by_other_active {
                    None
                } else {
                    Some((main_root.clone(), wt_path.clone(), m.branch.clone()))
                }
            }
            _ => None,
        }
    } else {
        None
    };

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
                            StyledButton::new(tokens, "+ Next Task", ButtonTone::Primary)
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

        if let Some((main_root, wt_path, branch)) = done_cleanup_candidate {
            ui.add_space(8.0);
            Frame::new()
                .fill(tokens.bg_surface_elevated)
                .stroke(Stroke::new(
                    1.0,
                    color_with_alpha(tokens.accent_coral, if tokens.is_dark { 85 } else { 70 }),
                ))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.label(
                            RichText::new("Linked worktree is still on disk")
                                .size(11.5)
                                .color(tokens.text_secondary),
                        )
                        .on_hover_text(wt_path.display().to_string());
                        right_aligned_horizontal(
                            ui,
                            ("wizard_step3_done_wt_cleanup", mission_id),
                            |ui| {
                                if ui
                                    .add_enabled(
                                        !state.is_wt_mutating(),
                                        StyledButton::new(
                                            tokens,
                                            "Clean up worktree",
                                            ButtonTone::SoftAccent(tokens.accent_coral),
                                        )
                                        .font_size(11.5)
                                        .corner_radius(7)
                                        .padding(egui::vec2(10.0, 4.0)),
                                    )
                                    .on_hover_text(format!(
                                        "Force-remove linked worktree at {}",
                                        wt_path.display()
                                    ))
                                    .clicked()
                                {
                                    actions.request_delete = Some(
                                        build_worktree_cleanup_delete_request(
                                            mission_id, &main_root, &wt_path, &branch,
                                        ),
                                    );
                                }
                            },
                        );
                    });
                });
        }

        let (before, rest) = data.missions.split_at_mut(m_idx);
        let (mission, after) = rest.split_first_mut().expect("selected task");
        if let Some(id) = mission.resolve_repo(&data.repos).map(|repo| repo.id) {
            let inline = mission.is_fast_mode();
            let pass = mission.effective_pass_number();
            let group = mission.group_key();
            let mut passes = vec![(pass, mission.reports.as_mut_slice())];
            for earlier in before.iter_mut().chain(after) {
                if earlier.group_key() == group
                    && earlier.effective_pass_number() < pass
                    && earlier.is_fast_mode() == inline
                    && (inline || earlier.repo_id == Some(id))
                {
                    passes.push((earlier.effective_pass_number(), earlier.reports.as_mut_slice()));
                }
            }
            passes.sort_by_key(|(number, _)| std::cmp::Reverse(*number));
            let repo = if inline {
                mission.inline_repo.as_mut()
            } else {
                data.repos.iter_mut().find(|repo| repo.id == id)
            };
            if let Some(repo) = repo {
                ui.separator();
                actions.dirty |= state.verification.show(
                    ui, tokens, repo, &mut passes, Some((mission_id, inline)),
                );
            }
        }

        render_log_report_body(ui, tokens, &mut data.missions[m_idx], state, actions);
    });
}

fn carried_row_frame(tokens: &ThemeTokens, is_included: bool, is_editing: bool) -> Frame {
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
}

enum CarriedRow<'a> {
    Check(&'a CarriedCheck),
    Note(&'a CarriedNote),
}

enum CarriedAction {
    Toggle(bool),
    Edit,
    Remove(egui::Id),
}

fn render_carried_row(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    mission_id: Uuid,
    idx: usize,
    row: CarriedRow<'_>,
    actions: &mut WizardActions,
) -> Option<CarriedAction> {
    let is_check = matches!(row, CarriedRow::Check(_));
    let (kind, from_pass, text, is_included) = match row {
        CarriedRow::Check(item) => (
            "item",
            item.from_pass,
            &item.text,
            item.disposition.is_active(),
        ),
        CarriedRow::Note(note) => ("note", note.from_pass, &note.text, true),
    };
    let from_pass = from_pass.max(1);
    let mut result = None;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;

        let pass_label = RichText::new(format!("Pass {from_pass}"))
            .size(10.5)
            .strong()
            .color(if is_included {
                tokens.accent_primary
            } else {
                tokens.text_muted
            });
        if is_check {
            let mut checked = is_included;
            let cb_resp = ui
                .checkbox(&mut checked, pass_label)
                .on_hover_text(if is_included {
                    "Included from previous pass (uncheck to skip in this pass)"
                } else {
                    "Skipped in this pass (check to include)"
                });
            let cb_label = format!(
                "Include previous pass {kind} {} (Pass {from_pass})",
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
                result = Some(CarriedAction::Toggle(checked));
            }
        } else {
            // Keep the pass label aligned with the checkbox caption above.
            ui.add_space(ui.spacing().icon_width + ui.spacing().icon_spacing);
            ui.horizontal(|ui| ui.label(pass_label));
        }
        const ROW_LINE_H: f32 = 22.0;
        // Reserve the button widths and gaps before wrapping the text.
        const BUTTON_W: f32 = 38.0;
        const REMOVE_W: f32 = 22.0;
        const GAP: f32 = 3.0;
        // Allow for labels wider than the button minimum at the current font scale.
        let actions_w = ui.spacing().item_spacing.x
            + REMOVE_W
            + (BUTTON_W + GAP) * if is_check { 2.0 } else { 1.0 };
        let content_w = (ui.available_width() - actions_w - ui.spacing().item_spacing.x).max(40.0);
        ui.allocate_ui_with_layout(
            egui::vec2(content_w, 0.0),
            egui::Layout::top_down(egui::Align::LEFT),
            |ui| {
                ui.set_min_width(content_w);
                let text_line_h = ui.text_style_height(&egui::TextStyle::Body);
                let top_pad = ((ROW_LINE_H - text_line_h) * 0.5).max(0.0);
                if top_pad > 0.0 {
                    ui.add_space(top_pad);
                }
                if !is_included {
                    ui.add(
                        egui::Label::new(
                            RichText::new(text.trim())
                                .size(12.0)
                                .strikethrough()
                                .color(tokens.text_muted),
                        )
                        .wrap(),
                    );
                } else {
                    render_rich_markdown(ui, tokens, text);
                }
            },
        );

        right_aligned_horizontal(
            ui,
            ("wizard_carried_row_actions", mission_id, kind, idx),
            |ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                let button = |label: &str, action: &str, accent| {
                    StyledButton::new(tokens, label, ButtonTone::Ghost)
                        .font_size(11.0)
                        .text_color(tokens.text_muted)
                        .selected_accent(accent)
                        .corner_radius(6)
                        .min_size(egui::vec2(BUTTON_W, ROW_LINE_H))
                        .padding(egui::vec2(6.0, 2.0))
                        .accessible_label(format!("{action} previous pass {kind} {}", idx + 1))
                };
                if ui
                    .add(button("Copy", "Copy", tokens.accent_sky))
                    .on_hover_text("Copy")
                    .clicked()
                {
                    actions.copy_text = Some(text.to_owned());
                    actions.toast = Some(("Copied".to_string(), tokens.accent_sky));
                }
                if is_check
                    && ui
                        .add(button("Edit", "Edit", tokens.accent_primary))
                        .on_hover_text("Edit")
                        .clicked()
                {
                    result = Some(CarriedAction::Edit);
                }
                let del_resp = ui
                    .add(
                        button("×", "Remove", tokens.accent_coral)
                            .font_size(12.0)
                            .min_size(egui::vec2(REMOVE_W, ROW_LINE_H))
                            .padding(egui::vec2(4.0, 2.0)),
                    )
                    .on_hover_text("Remove from this pass");
                if del_resp.clicked() {
                    result = Some(CarriedAction::Remove(del_resp.id));
                }
            },
        );
    });

    result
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

        carried_row_frame(tokens, is_included, is_editing).show(ui, |ui| {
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
                        .with_reference_images(true)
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
                            let can_save = !state.editing_carried_check_buf.trim().is_empty();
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
                match render_carried_row(
                    ui,
                    tokens,
                    mission.id,
                    idx,
                    CarriedRow::Check(item),
                    actions,
                ) {
                    Some(CarriedAction::Toggle(checked)) => toggle_idx = Some((idx, checked)),
                    Some(CarriedAction::Edit) if state.editing_carried_check_idx.is_some() => {
                        actions.toast = Some((
                            "Save or cancel the current edit first".to_string(),
                            tokens.accent_amber,
                        ));
                    }
                    Some(CarriedAction::Edit) => start_edit_idx = Some(idx),
                    Some(CarriedAction::Remove(id)) => {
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
                            .with_restore_focus(id),
                        );
                    }
                    None => {}
                }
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

    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Notes from Previous Passes")
                .size(12.5)
                .strong()
                .color(tokens.text_secondary),
        );
        right_aligned_horizontal(ui, ("wizard_carried_notes_clear", mission.id), |ui| {
            if ui
                .add(
                    StyledButton::new(tokens, "Clear", ButtonTone::Ghost)
                        .font_size(10.5)
                        .text_color(tokens.text_muted)
                        .corner_radius(6)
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
    ui.add_space(5.0);

    let mut remove_note_idx = None;
    for (idx, note) in mission.carried_notes.iter().enumerate() {
        carried_row_frame(tokens, true, false).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            if let Some(CarriedAction::Remove(_)) =
                render_carried_row(ui, tokens, mission.id, idx, CarriedRow::Note(note), actions)
            {
                remove_note_idx = Some(idx);
            }
        });
        ui.add_space(3.0);
    }
    if let Some(idx) = remove_note_idx {
        mission.carried_notes.remove(idx);
        actions.dirty = true;
    }
}

fn parse_finding_location(raw: &str) -> (Option<String>, Option<u32>) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return (None, None);
    }
    if let Some((file_part, line_part)) = trimmed.rsplit_once(':')
        && !file_part.trim().is_empty()
        && let Ok(line) = line_part.trim().parse::<u32>()
    {
        return (Some(file_part.trim().to_string()), Some(line));
    }
    (Some(trimmed.to_string()), None)
}

fn severity_option_label(severity: FindingSeverity) -> &'static str {
    match severity {
        FindingSeverity::Blocker => "Blocker",
        FindingSeverity::Major => "Major",
        FindingSeverity::Minor => "Minor",
        FindingSeverity::Nit => "Nit",
        FindingSeverity::Info => "Info",
    }
}

fn severity_color(tokens: &ThemeTokens, severity: FindingSeverity) -> Color32 {
    match severity {
        FindingSeverity::Blocker => tokens.accent_coral,
        FindingSeverity::Major => tokens.accent_amber,
        FindingSeverity::Minor => tokens.accent_sky,
        FindingSeverity::Nit | FindingSeverity::Info => tokens.text_muted,
    }
}

fn build_draft_finding(
    severity: FindingSeverity,
    title: &str,
    location: &str,
    details: &str,
) -> Option<ReportFinding> {
    let trimmed_title = title.trim();
    if trimmed_title.is_empty() {
        return None;
    }
    let (file, line) = parse_finding_location(location);
    Some(ReportFinding {
        severity,
        title: trimmed_title.to_string(),
        file,
        line,
        details: details.trim().to_string(),
    })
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
                            RichText::new("Outcome:")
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
                                .hint_text("Paste what was done, changed, verified, or found...")
                                .desired_rows(2)
                                .desired_width(f32::INFINITY)
                                .margin(Margin::symmetric(8, 5)),
                        )
                        .labelled_by(summary_lbl.id);
                    enhance_standard_focus(ui, &summary_resp, 6, tokens);

                    ui.add_space(8.0);
                    optional_field_label(ui, tokens, "Findings", 11.5, false);
                    ui.add_space(4.0);

                    if !state.draft_report_findings.is_empty() {
                        let mut remove_idx: Option<usize> = None;
                        for (idx, queued) in state.draft_report_findings.iter().enumerate() {
                            let sev_col = severity_color(tokens, queued.severity);
                            Frame::new()
                                .fill(tokens.bg_input)
                                .stroke(Stroke::new(1.0, tokens.border_subtle))
                                .corner_radius(CornerRadius::same(7))
                                .inner_margin(Margin::symmetric(8, 5))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        badge_pill(ui, queued.severity.label(), sev_col);
                                        ui.label(
                                            RichText::new(&queued.title)
                                                .size(11.5)
                                                .strong()
                                                .color(tokens.text_primary),
                                        );
                                        if let Some(file) = &queued.file
                                            && !file.trim().is_empty()
                                        {
                                            let loc = match queued.line {
                                                Some(line) => format!("{}:{line}", file.trim()),
                                                None => file.trim().to_string(),
                                            };
                                            ui.label(
                                                RichText::new(loc)
                                                    .size(10.5)
                                                    .monospace()
                                                    .color(tokens.text_muted),
                                            );
                                        }
                                        right_aligned_horizontal(
                                            ui,
                                            ("wizard_queued_finding_rm", mission.id, idx),
                                            |ui| {
                                                if ui
                                                    .add(
                                                        StyledButton::new(
                                                            tokens,
                                                            "×",
                                                            ButtonTone::Ghost,
                                                        )
                                                        .font_size(12.0)
                                                        .text_color(tokens.accent_coral)
                                                        .corner_radius(5)
                                                        .min_size(egui::vec2(20.0, 20.0))
                                                        .padding(egui::vec2(4.0, 1.0))
                                                        .accessible_label(format!(
                                                            "Remove queued finding {}",
                                                            idx + 1
                                                        )),
                                                    )
                                                    .on_hover_text("Remove finding")
                                                    .clicked()
                                                {
                                                    remove_idx = Some(idx);
                                                }
                                            },
                                        );
                                    });
                                    if !queued.details.trim().is_empty() {
                                        ui.add_space(2.0);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(queued.details.trim())
                                                    .size(11.0)
                                                    .color(tokens.text_secondary),
                                            )
                                            .wrap(),
                                        );
                                    }
                                });
                            ui.add_space(4.0);
                        }
                        if let Some(idx) = remove_idx
                            && idx < state.draft_report_findings.len()
                        {
                            state.draft_report_findings.remove(idx);
                        }
                    }

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let sev_resp =
                            egui::ComboBox::from_id_salt(("wizard_finding_severity", mission.id))
                                .selected_text(severity_option_label(state.draft_finding_severity))
                                .width(92.0)
                                .show_ui(ui, |ui| {
                                    for sev in [
                                        FindingSeverity::Blocker,
                                        FindingSeverity::Major,
                                        FindingSeverity::Minor,
                                        FindingSeverity::Nit,
                                        FindingSeverity::Info,
                                    ] {
                                        ui.selectable_value(
                                            &mut state.draft_finding_severity,
                                            sev,
                                            severity_option_label(sev),
                                        );
                                    }
                                })
                                .response;
                        sev_resp.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::Role::ComboBox,
                                ui.is_enabled(),
                                "Finding severity",
                            )
                        });
                        enhance_standard_focus(ui, &sev_resp, 6, tokens);

                        let title_resp = ui.add(
                            egui::TextEdit::singleline(&mut state.draft_finding_title)
                                .id_salt(("wizard_finding_title", mission.id))
                                .hint_text("Finding title (e.g. Missing signature check)")
                                .desired_width(ui.available_width().max(140.0))
                                .margin(Margin::symmetric(8, 5)),
                        );
                        title_resp.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::Role::TextInput,
                                ui.is_enabled(),
                                "Finding title",
                            )
                        });
                        enhance_standard_focus(ui, &title_resp, 6, tokens);
                    });

                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let loc_w = (ui.available_width() * 0.38).clamp(120.0, 220.0);
                        let loc_resp = ui.add(
                            egui::TextEdit::singleline(&mut state.draft_finding_location)
                                .id_salt(("wizard_finding_location", mission.id))
                                .hint_text("file:line (e.g. src/auth.rs:42)")
                                .desired_width(loc_w)
                                .margin(Margin::symmetric(8, 5)),
                        );
                        loc_resp.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::Role::TextInput,
                                ui.is_enabled(),
                                "Finding location",
                            )
                        });
                        enhance_standard_focus(ui, &loc_resp, 6, tokens);

                        let details_w = (ui.available_width() - 106.0).max(110.0);
                        let details_resp = ui.add(
                            egui::TextEdit::singleline(&mut state.draft_finding_details)
                                .id_salt(("wizard_finding_details", mission.id))
                                .hint_text("Details (optional)")
                                .desired_width(details_w)
                                .margin(Margin::symmetric(8, 5)),
                        );
                        details_resp.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::Role::TextInput,
                                ui.is_enabled(),
                                "Finding details",
                            )
                        });
                        enhance_standard_focus(ui, &details_resp, 6, tokens);

                        let can_add_finding = !state.draft_finding_title.trim().is_empty();
                        if ui
                            .add_enabled(
                                can_add_finding,
                                StyledButton::new(tokens, "+ Add Finding", ButtonTone::Secondary)
                                    .font_size(11.0)
                                    .corner_radius(7)
                                    .padding(egui::vec2(8.0, 4.0)),
                            )
                            .on_disabled_hover_text("Enter a finding title first")
                            .clicked()
                            && let Some(finding) = build_draft_finding(
                                state.draft_finding_severity,
                                &state.draft_finding_title,
                                &state.draft_finding_location,
                                &state.draft_finding_details,
                            )
                        {
                            state.draft_report_findings.push(finding);
                            state.draft_finding_title.clear();
                            state.draft_finding_location.clear();
                            state.draft_finding_details.clear();
                        }
                    });

                    ui.add_space(8.0);
                    let incomplete = state.draft_finding_title.trim().is_empty()
                        && (!state.draft_finding_location.trim().is_empty()
                            || !state.draft_finding_details.trim().is_empty());
                    if incomplete {
                        ui.colored_label(
                            tokens.accent_amber,
                            "Add a finding title or clear its location and details.",
                        );
                    }
                    let can_attach = !incomplete
                        && (!state.draft_report_summary.trim().is_empty()
                            || !state.draft_report_findings.is_empty()
                            || !state.draft_finding_title.trim().is_empty()
                            || !state.draft_report_finding.trim().is_empty());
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
                        let mut findings = state.draft_report_findings.clone();
                        if let Some(pending) = build_draft_finding(
                            state.draft_finding_severity,
                            &state.draft_finding_title,
                            &state.draft_finding_location,
                            &state.draft_finding_details,
                        ) {
                            findings.push(pending);
                        }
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
                            mission.mark_report_received();
                            state.draft_report_agent.clear();
                            state.draft_report_verdict = ReportVerdict::default();
                            state.draft_report_summary.clear();
                            state.draft_report_finding.clear();
                            state.draft_finding_severity = FindingSeverity::Major;
                            state.draft_finding_title.clear();
                            state.draft_finding_location.clear();
                            state.draft_finding_details.clear();
                            state.draft_report_findings.clear();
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
    state: &mut WizardState,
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

        // A short outline disambiguates reports when scrolling is clamped at the bottom.
        let highlight = ui.make_persistent_id(("opened_report", mission_id));
        let now = ui.input(|i| i.time);
        for (idx, report) in reports.iter().rev().enumerate() {
            if idx > 0 {
                ui.add_space(8.0);
            }
            if state.scroll_to_report == Some((mission_id, report.id)) {
                ui.scroll_to_cursor(Some(egui::Align::Min));
                state.scroll_to_report = None;
                ui.data_mut(|data| data.insert_temp(highlight, (report.id, now + 3.0)));
                ui.ctx().request_repaint_after(std::time::Duration::from_secs(3));
            }
            let highlighted = ui.data(|data| {
                data.get_temp::<(Uuid, f64)>(highlight)
                    .is_some_and(|(id, until)| id == report.id && now < until)
            });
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

            let selected_set = state
                .report_selected_findings
                .entry(report.id)
                .or_insert_with(|| {
                    default_selected_finding_indices(report)
                        .into_iter()
                        .collect()
                });
            selected_set.retain(|&i| i < report.findings.len());

            Frame::new()
                .fill(tokens.bg_surface_elevated)
                .stroke(if highlighted {
                    Stroke::new(2.0, tokens.accent_sky)
                } else {
                    Stroke::new(1.0, tokens.border_subtle)
                })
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
                        for (finding_idx, finding) in report.findings.iter().enumerate() {
                            let sev_color = severity_color(tokens, finding.severity);
                            Frame::new()
                                .fill(tokens.bg_input)
                                .stroke(Stroke::new(1.0, tokens.border_subtle))
                                .corner_radius(CornerRadius::same(7))
                                .inner_margin(Margin::symmetric(9, 6))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal_wrapped(|ui| {
                                        let mut is_selected = selected_set.contains(&finding_idx);
                                        let cb_resp = ui.checkbox(&mut is_selected, "");
                                        let cb_label = format!(
                                            "Select finding {}: {}",
                                            finding_idx + 1,
                                            finding.title
                                        );
                                        cb_resp.widget_info(|| {
                                            egui::WidgetInfo::selected(
                                                egui::Role::CheckBox,
                                                ui.is_enabled(),
                                                is_selected,
                                                &cb_label,
                                            )
                                        });
                                        enhance_checkbox_focus(ui, &cb_resp, tokens);
                                        if cb_resp.changed() {
                                            if is_selected {
                                                selected_set.insert(finding_idx);
                                            } else {
                                                selected_set.remove(&finding_idx);
                                            }
                                        }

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
                                            let loc_resp = ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new(&loc)
                                                            .size(11.0)
                                                            .monospace()
                                                            .color(tokens.accent_sky),
                                                    )
                                                    .fill(color_with_alpha(
                                                        tokens.accent_sky,
                                                        if tokens.is_dark { 22 } else { 16 },
                                                    ))
                                                    .stroke(Stroke::new(
                                                        1.0,
                                                        color_with_alpha(tokens.accent_sky, 75),
                                                    ))
                                                    .corner_radius(CornerRadius::same(5)),
                                                )
                                                .on_hover_text("Click to copy location");
                                            enhance_standard_focus(ui, &loc_resp, 5, tokens);
                                            if loc_resp.clicked() {
                                                actions.copy_text = Some(loc.clone());
                                                actions.toast = Some((
                                                    format!("Copied {loc}"),
                                                    tokens.accent_sky,
                                                ));
                                            }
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

                    let verdict_actionable = matches!(
                        report.verdict,
                        ReportVerdict::RequestChanges | ReportVerdict::Blocked
                    );
                    let actionable = !report.findings.is_empty() || verdict_actionable;
                    if actionable {
                        let selected_indices: Vec<usize> = selected_set.iter().copied().collect();
                        let selected_count = selected_indices.len();
                        let (btn_label, btn_enabled) = if !report.findings.is_empty() {
                            (
                                format!("Create Follow-up Pass ({selected_count} selected)"),
                                selected_count > 0 || verdict_actionable,
                            )
                        } else {
                            ("Create Follow-up Pass".to_string(), true)
                        };
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            let mut btn = StyledButton::new(
                                tokens,
                                btn_label,
                                ButtonTone::SoftAccent(tokens.accent_amber),
                            )
                            .font_size(11.5)
                            .corner_radius(7);
                            if !report.findings.is_empty() {
                                btn = btn.accessible_label("Create Follow-up Pass");
                            }
                            let resp = ui
                                .add_enabled(btn_enabled, btn)
                                .on_disabled_hover_text(
                                    "Select at least one finding to create a follow-up pass",
                                );
                            if btn_enabled && resp.clicked() {
                                actions.create_fix_pass_from_report_selection =
                                    Some((mission_id, report.id, selected_indices));
                                actions.create_fix_pass_from_report = Some((mission_id, report.id));
                            }
                        });
                    }
                });
        }
    });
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{PromptStats, ThemeMode};

    fn sample_target(id: &str, label: &str, enabled: bool) -> OpenTarget {
        OpenTarget {
            id: id.to_string(),
            label: label.to_string(),
            kind: OpenTargetKind::CustomCommand {
                program: id.to_string(),
                args: vec!["{{worktree_path}}".to_string()],
            },
            enabled,
        }
    }

    #[test]
    fn preferred_open_target_uses_last_used_then_falls_back_to_first_available() {
        let targets = vec![
            sample_target("t3", "T3 Code", true),
            sample_target("herdr", "Herdr", true),
            sample_target("disabled", "Disabled", false),
        ];

        let preferred = resolve_preferred_open_target(&targets, Some("herdr"), |_| true);
        assert_eq!(preferred.as_ref().map(|t| t.id.as_str()), Some("herdr"));

        // Falls back when last_open_target_id is unavailable or disabled.
        let fallback_unavail =
            resolve_preferred_open_target(&targets, Some("herdr"), |t| t.id == "t3");
        assert_eq!(
            fallback_unavail.as_ref().map(|t| t.id.as_str()),
            Some("t3")
        );

        let fallback_disabled = resolve_preferred_open_target(&targets, Some("disabled"), |_| true);
        assert_eq!(
            fallback_disabled.as_ref().map(|t| t.id.as_str()),
            Some("t3")
        );

        let none_avail = resolve_preferred_open_target(&targets, Some("herdr"), |_| false);
        assert!(none_avail.is_none());
    }

    #[test]
    fn parse_finding_location_handles_posix_windows_and_plain_paths() {
        assert_eq!(parse_finding_location(""), (None, None));
        assert_eq!(parse_finding_location("   "), (None, None));
        assert_eq!(
            parse_finding_location("src/auth.rs:42"),
            (Some("src/auth.rs".to_string()), Some(42))
        );
        assert_eq!(
            parse_finding_location("src/auth.rs"),
            (Some("src/auth.rs".to_string()), None)
        );
        assert_eq!(
            parse_finding_location(r"C:\repo\src\auth.rs:19"),
            (Some(r"C:\repo\src\auth.rs".to_string()), Some(19))
        );
        assert_eq!(
            parse_finding_location(r"C:\repo\src\auth.rs"),
            (Some(r"C:\repo\src\auth.rs".to_string()), None)
        );
        assert_eq!(
            parse_finding_location("src/auth.rs:notanumber"),
            (Some("src/auth.rs:notanumber".to_string()), None)
        );
    }

    #[test]
    fn build_draft_finding_defaults_and_trims() {
        let state = WizardState::default();
        assert_eq!(state.draft_finding_severity, FindingSeverity::Major);
        assert!(!state.preview_expanded);

        assert!(build_draft_finding(FindingSeverity::Major, "   ", "a.rs:1", "d").is_none());
        let finding = build_draft_finding(
            FindingSeverity::Blocker,
            " Missing check ",
            " src/lib.rs:88 ",
            " Verify signature ",
        )
        .expect("finding built");
        assert_eq!(finding.severity, FindingSeverity::Blocker);
        assert_eq!(finding.title, "Missing check");
        assert_eq!(finding.file.as_deref(), Some("src/lib.rs"));
        assert_eq!(finding.line, Some(88));
        assert_eq!(finding.details, "Verify signature");
    }

    #[test]
    fn format_prompt_stats_label_formats_lines_and_images() {
        assert_eq!(
            format_prompt_stats_label(PromptStats {
                lines: 1,
                image_count: 0,
            }),
            "1 line"
        );
        assert_eq!(
            format_prompt_stats_label(PromptStats {
                lines: 28,
                image_count: 2,
            }),
            "28 lines · 2 img"
        );
    }

    #[test]
    fn deletion_status_tracks_pending_worker_until_completion() {
        let tokens = ThemeTokens::dark();
        for outcome in [
            Some(Ok(Err("inspection unavailable".into()))),
            Some(Err("failed".into())),
            None,
        ] {
            let mut state = WizardState::default();
            let (tx, rx) = mpsc::channel();
            let path = PathBuf::from("repo-worktrees/feature");
            state.wt_mutation_rx = Some(rx);
            state.wt_mutation_kind = Some(WorktreeMutationKind::Remove {
                worktree_path: path.clone(),
                branch_label: "feat/example".into(),
            });
            state.poll_worktree_workers(&mut [], None, &tokens);
            assert_eq!(state.deleting_worktree(), Some((path.as_path(), "feat/example")));
            if let Some(outcome) = outcome {
                tx.send(WorktreeMutationOutcome::Removed {
                    mission_id: Uuid::new_v4(),
                    main_root: PathBuf::from("repo"),
                    worktree_path: path,
                    branch: "feat/example".into(),
                    outcome,
                })
                .unwrap();
            }
            drop(tx);
            let (_, toasts) = state.poll_worktree_workers(&mut [], None, &tokens);
            assert_eq!(state.deleting_worktree(), None);
            assert_eq!(toasts.len(), 1);
        }
    }

    #[test]
    fn poll_worktree_workers_ingests_health_and_new_branch_outcomes() {
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let mut state = WizardState::default();
        let wt_path = PathBuf::from("/tmp/repo-worktrees/feat-health");
        let main_root = PathBuf::from("/tmp/repo");

        let (health_tx, health_rx) = mpsc::channel();
        state.wt_health_rx = Some(health_rx);
        state.wt_health_in_flight = true;
        health_tx
            .send(vec![(
                wt_path.clone(),
                WorktreeHealth {
                    dirty_count: 3,
                    ahead: 2,
                    behind: 1,
                    diff_added: 40,
                    diff_deleted: 12,
                },
            )])
            .expect("send health");

        let mission = Mission::default();
        let mission_id = mission.id;
        let mut missions = vec![mission];
        let (dirty, toasts) = state.poll_worktree_workers(&mut missions, Some(mission_id), &tokens);
        assert!(!dirty);
        assert!(toasts.is_empty());
        assert!(!state.wt_health_in_flight);
        let cached = state.cached_worktree_health(&wt_path).expect("cached health");
        assert_eq!(cached.dirty_count, 3);
        assert_eq!(cached.ahead, 2);
        assert_eq!(cached.behind, 1);

        // Now test CreatedNewBranch outcome updates mission and clears panel drafts.
        state.wt_new_branch_open = true;
        state.wt_new_branch_name = "feat/health".to_string();
        let (mut_tx, mut_rx) = mpsc::channel();
        state.wt_mutation_rx = Some(mut_rx);
        state.wt_mutation_kind = Some(WorktreeMutationKind::CreateNewBranch {
            branch_label: "feat/health".to_string(),
        });
        mut_tx
            .send(WorktreeMutationOutcome::CreatedNewBranch {
                mission_id,
                main_root: main_root.clone(),
                outcome: Ok((
                    WorktreeCheckoutOutcome {
                        main_repo_root: main_root,
                        worktree_path: wt_path.clone(),
                        branch: "feat/health".to_string(),
                        reused_existing: false,
                    },
                    Err("skip disk inspect".to_string()),
                )),
            })
            .expect("send created new branch");

        let (dirty, toasts) = state.poll_worktree_workers(&mut missions, Some(mission_id), &tokens);
        assert!(dirty);
        assert!(!state.wt_new_branch_open);
        assert!(state.wt_new_branch_name.is_empty());
        assert_eq!(missions[0].worktree_path.as_ref(), Some(&wt_path));
        assert_eq!(missions[0].branch, "feat/health");
        assert!(toasts.iter().any(|(msg, _)| msg.contains("feat/health")));
    }

    #[test]
    fn build_worktree_cleanup_delete_request_sets_expected_target() {
        let mission_id = Uuid::new_v4();
        let main_root = PathBuf::from("/tmp/demo");
        let wt_path = PathBuf::from("/tmp/demo-worktrees/feat-clean");
        let req = build_worktree_cleanup_delete_request(
            mission_id,
            &main_root,
            &wt_path,
            "feat/clean",
        );
        assert_eq!(req.item_label, "feat/clean");
        assert_eq!(req.confirm_label.as_deref(), Some("Force Remove"));
        assert_eq!(req.cancel_label.as_deref(), Some("Keep Worktree"));
        assert_eq!(
            req.target,
            DeleteTarget::WorktreeCleanup {
                mission_id,
                main_repo_root: main_root,
                worktree_path: wt_path,
                branch: "feat/clean".to_string(),
            }
        );
    }
}

