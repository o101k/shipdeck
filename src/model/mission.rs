use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    AutonomyLevel, DispatchStyle, MissionStatus, OrchestrationTemplate, RepoProfile,
    ResolvedHarnessModel, SubagentStep, ThemeMode, resolve_model_for_harness,
};

/// Creation mode for a PR review mission.
///
/// - `Normal`: links to saved repos (`repos.toml`) and shared squad templates (`templates.toml`).
/// - `Fast`: self-contained PR where repo context, requirements, and agents are typed directly
///   inside the mission without referencing any saved repos, templates, or presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum MissionMode {
    #[default]
    Normal,
    Fast,
}

impl MissionMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Fast => "Fast",
        }
    }

    pub fn is_fast(self) -> bool {
        matches!(self, Self::Fast)
    }
}

impl std::fmt::Display for MissionMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

/// PR-specific per-subagent customizations layered on top of a reusable `OrchestrationTemplate`.
///
/// Stored per `(Mission, template_id)` so each PR can tailor individual subagents
/// (instructions, plain-English model name, and effort) inside any squad without
/// mutating the shared template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct TemplateCustomization {
    /// Per-subagent PR-specific instructions (keyed by `SubagentStep.id`),
    /// appended right after that subagent's generic description/objective.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub step_instructions: BTreeMap<Uuid, String>,
    /// Per-subagent PR-specific plain-English model name overrides (keyed by `SubagentStep.id`).
    /// Absent key inherits the template step's `model_name`; empty string overrides to harness default.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub step_model_names: BTreeMap<Uuid, String>,
    /// Per-subagent PR-specific plain-English effort overrides (keyed by `SubagentStep.id`).
    /// Absent key inherits the template step's `effort`; empty string overrides to default effort.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub step_efforts: BTreeMap<Uuid, String>,
}

impl TemplateCustomization {
    pub fn is_empty(&self) -> bool {
        self.step_instructions.values().all(|v| v.trim().is_empty())
            && self.step_model_names.is_empty()
            && self.step_efforts.is_empty()
    }

    pub fn step_instructions_for(&self, step_id: Uuid) -> Option<&str> {
        self.step_instructions
            .get(&step_id)
            .map(String::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub fn step_model_override(&self, step_id: Uuid) -> Option<&str> {
        self.step_model_names.get(&step_id).map(String::as_str)
    }

    pub fn step_effort_override(&self, step_id: Uuid) -> Option<&str> {
        self.step_efforts.get(&step_id).map(String::as_str)
    }
}

fn default_pass_number() -> u16 {
    1
}

fn is_first_pass(pass: &u16) -> bool {
    *pass <= 1
}

/// Disposition of a requirement/check carried over from a previous pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum CarriedDisposition {
    /// Still applies in this pass; the agent should verify no regressions.
    #[default]
    StillStands,
    /// Previously flagged or modified; the agent should explicitly verify the fix.
    VerifyFix,
    /// Resolved or superseded in an earlier pass; instruct the agent not to re-litigate.
    Settled,
}

impl CarriedDisposition {
    pub fn label(self) -> &'static str {
        match self {
            Self::StillStands => "Still Standing",
            Self::VerifyFix => "Verify Fix",
            Self::Settled => "Settled",
        }
    }

    pub fn short_badge(self) -> &'static str {
        match self {
            Self::StillStands => "Stands",
            Self::VerifyFix => "Verify Fix",
            Self::Settled => "Settled",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::StillStands => {
                "Still applies in this pass — agent checks it remains satisfied with no regressions."
            }
            Self::VerifyFix => {
                "Previously flagged — agent specifically verifies the fix and edge cases."
            }
            Self::Settled => {
                "Resolved or superseded — agent skips it and will not re-litigate."
            }
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::StillStands => Self::VerifyFix,
            Self::VerifyFix => Self::Settled,
            Self::Settled => Self::StillStands,
        }
    }

    pub fn is_active(self) -> bool {
        !matches!(self, Self::Settled)
    }
}

impl std::fmt::Display for CarriedDisposition {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

/// A requirement or check carried forward from an earlier pass with its origin and disposition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CarriedCheck {
    pub text: String,
    #[serde(default = "default_pass_number")]
    pub from_pass: u16,
    #[serde(default)]
    pub disposition: CarriedDisposition,
}

impl Default for CarriedCheck {
    fn default() -> Self {
        Self {
            text: String::new(),
            from_pass: 1,
            disposition: CarriedDisposition::StillStands,
        }
    }
}

/// Context notes carried forward from an earlier pass.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CarriedNote {
    #[serde(default = "default_pass_number")]
    pub from_pass: u16,
    pub text: String,
}

impl Default for CarriedNote {
    fn default() -> Self {
        Self {
            from_pass: 1,
            text: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct FocusChip {
    pub id: String,
    pub label: String,
    pub prompt_injection: String,
    pub target_role_hint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mission {
    pub id: Uuid,
    pub title: String,
    pub pr_ref: String,
    pub branch: String,
    pub base_branch: String,
    #[serde(default)]
    pub worktree_path: Option<PathBuf>,
    /// Optional local repository folder explicitly attached to this mission.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attached_repo_path: Option<PathBuf>,
    /// Human-friendly repository/folder name for `attached_repo_path`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub attached_repo_name: String,
    /// Detected agent instruction files in the attached workspace (e.g. `AGENTS.md`, `CLAUDE.md`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attached_agents_files: Vec<String>,
    /// Detected tech stack tags from the attached workspace.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attached_tech_stack: Vec<String>,
    /// Detected CI workflow paths in the attached workspace (e.g. `.github/workflows/ci.yml`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attached_ci_workflows: Vec<String>,
    /// True when the selected checkout for this mission is a detached HEAD commit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub attached_is_detached: bool,
    pub repo_id: Option<Uuid>,
    pub template_id: Option<Uuid>,
    pub status: MissionStatus,
    pub active_chip_ids: Vec<String>,
    pub disabled_step_ids: Vec<Uuid>,
    pub extra_checks: Vec<String>,
    /// Explicit out-of-scope boundaries / non-goals to prevent scope creep.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub non_goals: Vec<String>,
    /// Optional starting files, directories, or symbols so agents skip blind exploration.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reference_files: Vec<String>,
    /// Optional real time/resource budget or pacing guidance (e.g. "~15 min — finish quickly" or "thorough pass").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub resource_budget: String,
    /// When true, instructs the agent to present a concise plan and wait for confirmation before editing.
    #[serde(default)]
    pub plan_before_editing: bool,
    /// When true, includes CLI/inbox instructions for writing a structured `AgentReport` back to ShipDeck.
    #[serde(default)]
    pub include_report_instructions: bool,
    pub dispatch_style: DispatchStyle,
    #[serde(default)]
    pub autonomy: AutonomyLevel,
    #[serde(default)]
    pub mode: MissionMode,
    pub notes: String,
    pub last_mission_file: Option<PathBuf>,
    pub created_at: Timestamp,
    pub dispatched_at: Option<Timestamp>,
    pub completed_at: Option<Timestamp>,
    /// When set and still in the future, this mission is hidden from the active
    /// sidebar list until it wakes (or is explicitly woken).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snoozed_until: Option<Timestamp>,
    /// Review reports attached to this mission (oldest first).
    #[serde(default)]
    pub reports: Vec<AgentReport>,
    /// Per-PR customizations for individual templates (keyed by `OrchestrationTemplate.id`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub template_customizations: BTreeMap<Uuid, TemplateCustomization>,
    /// PR-specific squads/templates created or edited directly for this PR only
    /// (persisted inside `missions.toml` without modifying generic `templates.toml`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub local_templates: Vec<OrchestrationTemplate>,
    /// Inline repo/project context for Fast Mode PRs (persisted inside `missions.toml`
    /// without referencing or modifying `repos.toml`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inline_repo: Option<RepoProfile>,
    /// Pass number for iterative missions (`1` = first pass, `2+` = follow-up pass).
    /// Editable manually so the agent knows whether this brief is fresh or a follow-up.
    #[serde(default = "default_pass_number", skip_serializing_if = "is_first_pass")]
    pub pass_number: u16,
    /// Shared grouping ID linking multiple passes of the same mission in the sidebar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series_id: Option<Uuid>,
    /// Optional short summary of what changed or was addressed since the previous pass.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pass_handoff_note: String,
    /// Optional git commit/ref baseline (e.g. `a1b2c3d` or `HEAD~2`) for incremental diff checks.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub since_ref: String,
    /// Requirements/checks copied from previous passes, tagged with origin pass & disposition.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carried_checks: Vec<CarriedCheck>,
    /// Context notes copied from previous passes, tagged with origin pass.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carried_notes: Vec<CarriedNote>,
}

impl Default for Mission {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            title: String::new(),
            pr_ref: String::new(),
            branch: String::new(),
            base_branch: String::new(),
            worktree_path: None,
            attached_repo_path: None,
            attached_repo_name: String::new(),
            attached_agents_files: Vec::new(),
            attached_tech_stack: Vec::new(),
            attached_ci_workflows: Vec::new(),
            attached_is_detached: false,
            repo_id: None,
            template_id: None,
            status: MissionStatus::Queued,
            active_chip_ids: Vec::new(),
            disabled_step_ids: Vec::new(),
            extra_checks: Vec::new(),
            non_goals: Vec::new(),
            reference_files: Vec::new(),
            resource_budget: String::new(),
            plan_before_editing: false,
            include_report_instructions: false,
            dispatch_style: DispatchStyle::Concise,
            autonomy: AutonomyLevel::Guided,
            mode: MissionMode::Normal,
            notes: String::new(),
            last_mission_file: None,
            created_at: Timestamp::now(),
            dispatched_at: None,
            completed_at: None,
            snoozed_until: None,
            reports: Vec::new(),
            template_customizations: BTreeMap::new(),
            local_templates: Vec::new(),
            inline_repo: None,
            pass_number: 1,
            series_id: None,
            pass_handoff_note: String::new(),
            since_ref: String::new(),
            carried_checks: Vec::new(),
            carried_notes: Vec::new(),
        }
    }
}

impl Mission {
    /// Returns true when this PR uses self-contained Fast Mode (no saved repo or template links).
    pub fn is_fast_mode(&self) -> bool {
        self.mode.is_fast()
    }

    /// Returns the effective 1-based pass number (always `>= 1`).
    pub fn effective_pass_number(&self) -> u16 {
        self.pass_number.max(1)
    }

    /// Returns true when this mission is a follow-up pass (`Pass 2+`).
    pub fn is_follow_up_pass(&self) -> bool {
        self.effective_pass_number() > 1
    }

    /// Returns true when this mission is currently snoozed at `now`.
    ///
    /// Done missions are never considered snoozed, even if a stale
    /// `snoozed_until` value is still persisted.
    pub fn is_snoozed_at(&self, now: Timestamp) -> bool {
        self.status != MissionStatus::Done
            && self.snoozed_until.is_some_and(|until| until > now)
    }

    /// Returns true when this mission is currently snoozed.
    pub fn is_snoozed(&self) -> bool {
        self.is_snoozed_at(Timestamp::now())
    }

    /// Returns the grouping key linking passes of the same mission together.
    pub fn group_key(&self) -> Uuid {
        self.series_id.unwrap_or(self.id)
    }

    /// Returns true if at least one carried-over check is active (`StillStands` or `VerifyFix`).
    pub fn has_active_carried_checks(&self) -> bool {
        self.carried_checks
            .iter()
            .any(|c| c.disposition.is_active() && !c.text.trim().is_empty())
    }

    /// Counts active (`StillStands` or `VerifyFix`) carried-over checks.
    pub fn active_carried_check_count(&self) -> usize {
        self.carried_checks
            .iter()
            .filter(|c| c.disposition.is_active() && !c.text.trim().is_empty())
            .count()
    }

    /// Counts settled/superseded carried-over checks.
    pub fn settled_carried_check_count(&self) -> usize {
        self.carried_checks
            .iter()
            .filter(|c| !c.disposition.is_active() && !c.text.trim().is_empty())
            .count()
    }

    /// Returns true when a local repository folder (or worktree) is attached to this mission.
    pub fn has_attached_local_repo(&self) -> bool {
        self.attached_repo_path.is_some() || self.worktree_path.is_some()
    }

    /// Returns the human-friendly name of the attached local repository or folder, if any.
    pub fn attached_repo_display_name(&self) -> Option<&str> {
        let trimmed = self.attached_repo_name.trim();
        if !trimmed.is_empty() {
            return Some(trimmed);
        }
        self.attached_repo_path
            .as_deref()
            .or(self.worktree_path.as_deref())
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    /// Returns the effective working directory path on disk for this mission, preferring
    /// `worktree_path`, then `attached_repo_path`, then `repo.local_path`.
    pub fn effective_working_dir<'a>(&'a self, repo: Option<&'a RepoProfile>) -> Option<&'a Path> {
        self.worktree_path
            .as_deref()
            .or(self.attached_repo_path.as_deref())
            .or_else(|| repo.and_then(|r| r.local_path.as_deref()))
    }

    /// Returns a compact `(badge, label)` summary for sidebar display when a local repo is attached:
    /// - `("WT", "<branch or folder>")` when targeting a linked git worktree
    /// - `("GIT", "<branch>")` when targeting the main checkout's current branch
    /// - `("DIR", "<folder>")` when targeting a non-git folder or unpinned directory
    pub fn attached_target_badge_and_label(&self) -> Option<(&'static str, String)> {
        if !self.has_attached_local_repo() {
            return None;
        }
        let branch = self.branch.trim();
        if let Some(wt) = &self.worktree_path {
            let label = if !branch.is_empty() {
                if self.attached_is_detached {
                    format!("detached @ {branch}")
                } else {
                    branch.to_string()
                }
            } else {
                wt.file_name()
                    .and_then(|n| n.to_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| "worktree".to_string())
            };
            return Some(("WT", label));
        }
        if !branch.is_empty() {
            let label = if self.attached_is_detached {
                format!("detached @ {branch}")
            } else {
                branch.to_string()
            };
            return Some(("GIT", label));
        }
        let folder = self
            .attached_repo_display_name()
            .unwrap_or("Local folder")
            .to_string();
        Some(("DIR", folder))
    }

    /// Detaches any local repo folder and clears its detected branch/worktree metadata.
    pub fn clear_attached_local_repo(&mut self) {
        self.attached_repo_path = None;
        self.attached_repo_name.clear();
        self.worktree_path = None;
        self.branch.clear();
        self.base_branch.clear();
        self.attached_agents_files.clear();
        self.attached_tech_stack.clear();
        self.attached_ci_workflows.clear();
        self.attached_is_detached = false;
    }

    /// Returns true if this mission has inline Fast Mode repo/project context filled in.
    pub fn has_inline_repo_content(&self) -> bool {
        self.inline_repo
            .as_ref()
            .is_some_and(repo_profile_has_content)
    }

    /// Returns true if any PR-local squad defines at least one agent step.
    pub fn has_local_steps(&self) -> bool {
        self.local_templates.iter().any(|t| !t.steps.is_empty())
    }

    /// Ensures this mission has an editable inline `RepoProfile` (used by Fast Mode Step 1)
    /// and returns a mutable reference to it.
    pub fn ensure_inline_repo_mut(&mut self) -> &mut RepoProfile {
        self.inline_repo.get_or_insert_with(RepoProfile::default)
    }

    /// Ensures this Fast Mode mission has a self-contained PR-local squad (with no pre-defined
    /// boilerplate) selected as `template_id`, and returns its index in `self.local_templates`.
    pub fn ensure_fast_local_template_idx(&mut self) -> usize {
        if let Some(tid) = self.template_id
            && let Some(pos) = self.local_templates.iter().position(|t| t.id == tid)
        {
            return pos;
        }
        if !self.local_templates.is_empty() {
            self.template_id = Some(self.local_templates[0].id);
            return 0;
        }
        let id = Uuid::new_v4();
        let short_id = &id.to_string()[..5];
        self.local_templates.push(OrchestrationTemplate {
            id,
            name: String::new(),
            slug: format!("fast-mission-{short_id}"),
            description: String::new(),
            category: "Fast Mode".to_string(),
            orchestrator_system_directive: String::new(),
            steps: Vec::new(),
            final_output_contract: String::new(),
            is_sample: false,
        });
        self.template_id = Some(id);
        self.local_templates.len() - 1
    }

    /// Resolves this mission's active repository context.
    ///
    /// - In Fast Mode: returns the inline repo context only if non-empty, never referencing `shared_repos`.
    /// - In Normal Mode: resolves `repo_id` from `shared_repos`.
    pub fn resolve_repo<'a>(
        &'a self,
        shared_repos: &'a [RepoProfile],
    ) -> Option<&'a RepoProfile> {
        if self.is_fast_mode() {
            return self
                .inline_repo
                .as_ref()
                .filter(|r| repo_profile_has_content(r));
        }
        let rid = self.repo_id?;
        shared_repos.iter().find(|r| r.id == rid)
    }

    /// Resolves this mission's active template, checking PR-local templates first
    /// and falling back to the shared `templates` library (in Normal Mode only).
    ///
    /// In Fast Mode, shared templates are never referenced and an empty local squad
    /// with no agents, directive, or final contract resolves to `None`.
    pub fn resolve_template<'a>(
        &'a self,
        shared_templates: &'a [OrchestrationTemplate],
    ) -> Option<&'a OrchestrationTemplate> {
        if self.is_fast_mode() {
            let tpl = self
                .template_id
                .and_then(|tid| self.local_templates.iter().find(|t| t.id == tid))
                .or_else(|| self.local_templates.first())?;
            let has_content = !tpl.steps.is_empty()
                || !tpl.orchestrator_system_directive.trim().is_empty()
                || !tpl.final_output_contract.trim().is_empty();
            return has_content.then_some(tpl);
        }
        let tid = self.template_id?;
        self.local_templates
            .iter()
            .find(|t| t.id == tid)
            .or_else(|| shared_templates.iter().find(|t| t.id == tid))
    }

    /// Returns true if `template_id` belongs to this mission's PR-only local templates.
    pub fn is_local_template(&self, template_id: Uuid) -> bool {
        self.local_templates.iter().any(|t| t.id == template_id)
    }

    /// Returns a mutable reference to a PR-local template by ID, if present.
    pub fn local_template_mut(&mut self, template_id: Uuid) -> Option<&mut OrchestrationTemplate> {
        self.local_templates.iter_mut().find(|t| t.id == template_id)
    }

    /// Clones local templates (with remapped UUIDs), disabled step IDs, template customizations,
    /// and inline repo for a derived mission (duplicate or next pass).
    #[allow(clippy::type_complexity)]
    fn clone_derived_templates_and_repo(
        &self,
    ) -> (
        Option<Uuid>,
        Vec<Uuid>,
        BTreeMap<Uuid, TemplateCustomization>,
        Vec<OrchestrationTemplate>,
        Option<RepoProfile>,
    ) {
        let mut tpl_id_map: BTreeMap<Uuid, Uuid> = BTreeMap::new();
        let mut step_id_map: BTreeMap<Uuid, Uuid> = BTreeMap::new();

        let mut local_templates = Vec::with_capacity(self.local_templates.len());
        for orig_tpl in &self.local_templates {
            let new_tpl_id = Uuid::new_v4();
            tpl_id_map.insert(orig_tpl.id, new_tpl_id);
            let mut cloned_tpl = orig_tpl.clone();
            cloned_tpl.id = new_tpl_id;
            for step in &mut cloned_tpl.steps {
                let new_step_id = Uuid::new_v4();
                step_id_map.insert(step.id, new_step_id);
                step.id = new_step_id;
            }
            local_templates.push(cloned_tpl);
        }

        let template_id = self
            .template_id
            .map(|tid| tpl_id_map.get(&tid).copied().unwrap_or(tid));

        let disabled_step_ids = self
            .disabled_step_ids
            .iter()
            .map(|sid| step_id_map.get(sid).copied().unwrap_or(*sid))
            .collect();

        let mut template_customizations = BTreeMap::new();
        for (tid, custom) in &self.template_customizations {
            let new_tid = tpl_id_map.get(tid).copied().unwrap_or(*tid);
            let new_custom = TemplateCustomization {
                step_instructions: custom
                    .step_instructions
                    .iter()
                    .map(|(sid, v)| (step_id_map.get(sid).copied().unwrap_or(*sid), v.clone()))
                    .collect(),
                step_model_names: custom
                    .step_model_names
                    .iter()
                    .map(|(sid, v)| (step_id_map.get(sid).copied().unwrap_or(*sid), v.clone()))
                    .collect(),
                step_efforts: custom
                    .step_efforts
                    .iter()
                    .map(|(sid, v)| (step_id_map.get(sid).copied().unwrap_or(*sid), v.clone()))
                    .collect(),
            };
            template_customizations.insert(new_tid, new_custom);
        }

        let inline_repo = self.inline_repo.as_ref().map(|r| {
            let mut copy = r.clone();
            copy.id = Uuid::new_v4();
            copy
        });

        (
            template_id,
            disabled_step_ids,
            template_customizations,
            local_templates,
            inline_repo,
        )
    }

    /// Creates an independent duplicate of this PR review mission (Normal or Fast Mode).
    ///
    /// Copies mode, repo link / inline repo context, focus chips, extra checks, notes,
    /// dispatch style, autonomy, shared template references & customizations, and deep-clones
    /// any PR-local templates with freshly remapped UUIDs.
    ///
    /// Does **not** copy lifecycle status or execution artifacts: resets `status` to
    /// `MissionStatus::Queued`, clears `dispatched_at`, `completed_at`, `last_mission_file`,
    /// and `reports`, detaches from any mission pass series (`series_id = None`),
    /// and assigns a fresh `id` and `created_at`.
    pub fn duplicated(&self, shared_templates: &[OrchestrationTemplate]) -> Self {
        let (template_id, disabled_step_ids, template_customizations, local_templates, inline_repo) =
            self.clone_derived_templates_and_repo();

        let base_label = self.display_label(shared_templates, "New Mission");
        let title = format!("{base_label} (Copy)");

        Self {
            id: Uuid::new_v4(),
            title,
            pr_ref: self.pr_ref.clone(),
            branch: self.branch.clone(),
            base_branch: self.base_branch.clone(),
            worktree_path: self.worktree_path.clone(),
            attached_repo_path: self.attached_repo_path.clone(),
            attached_repo_name: self.attached_repo_name.clone(),
            attached_agents_files: self.attached_agents_files.clone(),
            attached_tech_stack: self.attached_tech_stack.clone(),
            attached_ci_workflows: self.attached_ci_workflows.clone(),
            attached_is_detached: self.attached_is_detached,
            repo_id: self.repo_id,
            template_id,
            status: MissionStatus::Queued,
            active_chip_ids: self.active_chip_ids.clone(),
            disabled_step_ids,
            extra_checks: self.extra_checks.clone(),
            non_goals: self.non_goals.clone(),
            reference_files: self.reference_files.clone(),
            resource_budget: self.resource_budget.clone(),
            plan_before_editing: self.plan_before_editing,
            include_report_instructions: self.include_report_instructions,
            dispatch_style: self.dispatch_style,
            autonomy: self.autonomy,
            mode: self.mode,
            notes: self.notes.clone(),
            last_mission_file: None,
            created_at: Timestamp::now(),
            dispatched_at: None,
            completed_at: None,
            snoozed_until: None,
            reports: Vec::new(),
            template_customizations,
            local_templates,
            inline_repo,
            pass_number: self.effective_pass_number(),
            series_id: None,
            pass_handoff_note: self.pass_handoff_note.clone(),
            since_ref: self.since_ref.clone(),
            carried_checks: self.carried_checks.clone(),
            carried_notes: self.carried_notes.clone(),
        }
    }

    /// Creates the next pass (`next_pass_number`, grouped under `series_id`) from this pass.
    ///
    /// Copies repo, branch/worktree, PR ref, squad/templates, focus chips, non-goals,
    /// starting files, autonomy, and dispatch style, while moving this pass's `extra_checks`
    /// into `carried_checks` tagged with `from_pass = self.effective_pass_number()` and moving
    /// this pass's `notes` / `pass_handoff_note` into `carried_notes`.
    pub fn next_pass(&self, next_pass_number: u16, series_id: Uuid) -> Self {
        let (template_id, disabled_step_ids, template_customizations, local_templates, inline_repo) =
            self.clone_derived_templates_and_repo();

        let prev_pass = self.effective_pass_number();
        let mut carried_checks: Vec<CarriedCheck> = self
            .carried_checks
            .iter()
            .filter(|c| !c.text.trim().is_empty())
            .cloned()
            .collect();
        for check in &self.extra_checks {
            let trimmed = check.trim();
            if !trimmed.is_empty() {
                carried_checks.push(CarriedCheck {
                    text: trimmed.to_string(),
                    from_pass: prev_pass,
                    disposition: CarriedDisposition::StillStands,
                });
            }
        }

        let mut carried_notes: Vec<CarriedNote> = self
            .carried_notes
            .iter()
            .filter(|n| !n.text.trim().is_empty())
            .cloned()
            .collect();
        let prev_handoff = self.pass_handoff_note.trim();
        let prev_note = self.notes.trim();
        let combined_prev_note = match (prev_handoff.is_empty(), prev_note.is_empty()) {
            (false, false) => Some(format!("{prev_handoff}\n{prev_note}")),
            (false, true) => Some(prev_handoff.to_string()),
            (true, false) => Some(prev_note.to_string()),
            (true, true) => None,
        };
        if let Some(text) = combined_prev_note {
            carried_notes.push(CarriedNote {
                from_pass: prev_pass,
                text,
            });
        }

        Self {
            id: Uuid::new_v4(),
            title: self.title.clone(),
            pr_ref: self.pr_ref.clone(),
            branch: self.branch.clone(),
            base_branch: self.base_branch.clone(),
            worktree_path: self.worktree_path.clone(),
            attached_repo_path: self.attached_repo_path.clone(),
            attached_repo_name: self.attached_repo_name.clone(),
            attached_agents_files: self.attached_agents_files.clone(),
            attached_tech_stack: self.attached_tech_stack.clone(),
            attached_ci_workflows: self.attached_ci_workflows.clone(),
            attached_is_detached: self.attached_is_detached,
            repo_id: self.repo_id,
            template_id,
            status: MissionStatus::Queued,
            active_chip_ids: self.active_chip_ids.clone(),
            disabled_step_ids,
            extra_checks: Vec::new(),
            non_goals: self.non_goals.clone(),
            reference_files: self.reference_files.clone(),
            resource_budget: self.resource_budget.clone(),
            plan_before_editing: self.plan_before_editing,
            include_report_instructions: self.include_report_instructions,
            dispatch_style: self.dispatch_style,
            autonomy: self.autonomy,
            mode: self.mode,
            notes: String::new(),
            last_mission_file: None,
            created_at: Timestamp::now(),
            dispatched_at: None,
            completed_at: None,
            snoozed_until: None,
            reports: Vec::new(),
            template_customizations,
            local_templates,
            inline_repo,
            pass_number: next_pass_number.max(2),
            series_id: Some(series_id),
            pass_handoff_note: String::new(),
            since_ref: String::new(),
            carried_checks,
            carried_notes,
        }
    }

    /// Creates a follow-up pass preloaded with findings from an `AgentReport`, grouped under
    /// `series_id`, with previous requirements preserved as carried-over standing checks.
    pub fn next_pass_from_report(
        &self,
        report: &AgentReport,
        next_pass_number: u16,
        series_id: Uuid,
    ) -> Self {
        let mut follow_up = self.next_pass(next_pass_number, series_id);
        follow_up.dispatch_style = DispatchStyle::AutoFixAndVerify;

        let (checks, refs, summary_note) = extract_report_follow_up_items(report);
        follow_up.extra_checks = checks;
        for r in refs {
            if !follow_up.reference_files.iter().any(|existing| existing == &r) {
                follow_up.reference_files.push(r);
            }
        }
        follow_up.pass_handoff_note = summary_note;
        follow_up
    }

    /// Creates a brand-new PR-only squad/template directly on this mission,
    /// selects it as the active template, and returns its ID.
    pub fn add_new_local_template(&mut self, name: String, description: String) -> Uuid {
        let id = Uuid::new_v4();
        let resolved_name = name.trim().to_string();
        let resolved_desc = description.trim().to_string();
        let short_id = &id.to_string()[..5];
        let slug_base = slugify_template_name(if resolved_name.is_empty() {
            "mission-squad"
        } else {
            &resolved_name
        });
        let tpl = OrchestrationTemplate {
            id,
            name: resolved_name,
            slug: format!("{slug_base}-{short_id}"),
            description: resolved_desc,
            category: "Mission-Only".to_string(),
            orchestrator_system_directive: String::new(),
            steps: Vec::new(),
            final_output_contract: String::new(),
            is_sample: false,
        };
        self.local_templates.push(tpl);
        self.template_id = Some(id);
        id
    }

    /// Clones `source` into an editable PR-only squad/template on this mission
    /// without mutating `source`. Preserves any existing per-PR step customizations
    /// (model, effort, instructions) and muted step states on the cloned steps,
    /// selects the new PR-only squad, and returns its ID.
    pub fn fork_template_for_pr(&mut self, source: &OrchestrationTemplate) -> Uuid {
        let new_id = Uuid::new_v4();
        let is_already_local = self.is_local_template(source.id);
        let mut forked = source.clone();
        forked.id = new_id;
        forked.name = if is_already_local {
            format!("{} (Copy)", source.name.trim())
        } else {
            format!("{} (Mission Copy)", source.name.trim())
        };
        let short_id = &new_id.to_string()[..4];
        let base_slug = if source.slug.trim().is_empty() {
            slugify_template_name(&source.name)
        } else {
            source.slug.trim().to_string()
        };
        forked.slug = format!("{base_slug}-local-{short_id}");
        forked.category = "Mission-Only".to_string();
        forked.is_sample = false;

        let existing_custom = self.template_customizations.get(&source.id).cloned();
        let mut newly_disabled = Vec::new();
        for step in &mut forked.steps {
            let old_step_id = step.id;
            let new_step_id = Uuid::new_v4();
            step.id = new_step_id;

            if self.disabled_step_ids.contains(&old_step_id) {
                newly_disabled.push(new_step_id);
            }

            if let Some(custom) = &existing_custom {
                if let Some(model_override) = custom.step_model_override(old_step_id) {
                    step.model_name = model_override.to_string();
                }
                if let Some(effort_override) = custom.step_effort_override(old_step_id) {
                    step.effort = effort_override.to_string();
                }
                if let Some(extra_instr) = custom.step_instructions_for(old_step_id) {
                    if step.objective.trim().is_empty() {
                        step.objective = extra_instr.to_string();
                    } else {
                        step.objective = format!("{}\n\n{extra_instr}", step.objective.trim_end());
                    }
                }
            }
        }
        self.disabled_step_ids.extend(newly_disabled);
        self.local_templates.push(forked);
        self.template_id = Some(new_id);
        new_id
    }

    /// Deletes a PR-local template from this mission, cleans up its step references,
    /// and selects a sensible fallback template if it was active.
    pub fn remove_local_template(
        &mut self,
        template_id: Uuid,
        fallback_shared: &[OrchestrationTemplate],
    ) -> bool {
        let Some(pos) = self.local_templates.iter().position(|t| t.id == template_id) else {
            return false;
        };
        let removed = self.local_templates.remove(pos);
        let removed_step_ids: Vec<Uuid> = removed.steps.iter().map(|s| s.id).collect();
        self.disabled_step_ids
            .retain(|id| !removed_step_ids.contains(id));
        self.template_customizations.remove(&template_id);
        if self.template_id == Some(template_id) {
            self.template_id = self
                .local_templates
                .first()
                .map(|t| t.id)
                .or_else(|| fallback_shared.first().map(|t| t.id));
        }
        true
    }
    /// Returns the PR-specific instructions for `step_id` inside `template_id`, if non-empty.
    pub fn step_custom_instructions(&self, template_id: Uuid, step_id: Uuid) -> Option<&str> {
        self.template_customizations
            .get(&template_id)
            .and_then(|c| c.step_instructions_for(step_id))
    }

    /// Returns the effective plain-English model name for `step` on this PR
    /// (applying any per-PR override over the template step's `model_name`).
    pub fn effective_step_model_name<'a>(
        &'a self,
        template_id: Uuid,
        step: &'a SubagentStep,
    ) -> Option<&'a str> {
        let raw = self
            .template_customizations
            .get(&template_id)
            .and_then(|c| c.step_model_override(step.id))
            .unwrap_or(step.model_name.as_str());
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        }
    }

    /// Returns the effective plain-English effort for `step` on this PR
    /// (applying any per-PR override over the template step's `effort`).
    pub fn effective_step_effort<'a>(
        &'a self,
        template_id: Uuid,
        step: &'a SubagentStep,
    ) -> Option<&'a str> {
        let raw = self
            .template_customizations
            .get(&template_id)
            .and_then(|c| c.step_effort_override(step.id))
            .unwrap_or(step.effort.as_str());
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        }
    }

    /// Resolves the effective model for `step` on this PR against a harness's available models,
    /// falling back to `default_model` if unset or unavailable.
    pub fn resolve_step_model_for_harness<'a>(
        &self,
        template_id: Uuid,
        step: &SubagentStep,
        available_models: &[&'a str],
        default_model: &'a str,
    ) -> ResolvedHarnessModel<'a> {
        resolve_model_for_harness(
            self.effective_step_model_name(template_id, step),
            available_models,
            default_model,
        )
    }

    /// Returns true if `step` has any PR-specific customization (instructions, model, or effort).
    pub fn has_step_customization(&self, template_id: Uuid, step: &SubagentStep) -> bool {
        let Some(c) = self.template_customizations.get(&template_id) else {
            return false;
        };
        c.step_instructions_for(step.id).is_some()
            || c.step_model_override(step.id)
                .is_some_and(|v| v.trim() != step.model_name.trim())
            || c.step_effort_override(step.id)
                .is_some_and(|v| v.trim() != step.effort.trim())
    }

    /// Counts how many steps in `template` have PR-specific customizations.
    pub fn customized_step_count(&self, template: &OrchestrationTemplate) -> usize {
        template
            .steps
            .iter()
            .filter(|s| self.has_step_customization(template.id, s))
            .count()
    }

    /// Returns true if any subagent in `template` has PR-specific customizations.
    pub fn has_template_customization_for(&self, template: &OrchestrationTemplate) -> bool {
        self.customized_step_count(template) > 0
    }

    /// Sets the PR-specific instructions for `step_id` within `template_id`.
    pub fn set_step_custom_instructions(
        &mut self,
        template_id: Uuid,
        step_id: Uuid,
        value: String,
    ) {
        if value.is_empty() {
            if let Some(entry) = self.template_customizations.get_mut(&template_id) {
                entry.step_instructions.remove(&step_id);
                if entry.is_empty() {
                    self.template_customizations.remove(&template_id);
                }
            }
        } else {
            self.template_customizations
                .entry(template_id)
                .or_default()
                .step_instructions
                .insert(step_id, value);
        }
    }

    /// Sets the PR-specific plain-English model override for `step` within `template_id`.
    /// Passing a value equal to `step.model_name` removes the override so the step inherits the template.
    pub fn set_step_custom_model_name(
        &mut self,
        template_id: Uuid,
        step: &SubagentStep,
        value: String,
    ) {
        if value == step.model_name {
            if let Some(entry) = self.template_customizations.get_mut(&template_id) {
                entry.step_model_names.remove(&step.id);
                if entry.is_empty() {
                    self.template_customizations.remove(&template_id);
                }
            }
        } else {
            self.template_customizations
                .entry(template_id)
                .or_default()
                .step_model_names
                .insert(step.id, value);
        }
    }

    /// Sets the PR-specific plain-English effort override for `step` within `template_id`.
    /// Passing a value equal to `step.effort` removes the override so the step inherits the template.
    pub fn set_step_custom_effort(
        &mut self,
        template_id: Uuid,
        step: &SubagentStep,
        value: String,
    ) {
        if value == step.effort {
            if let Some(entry) = self.template_customizations.get_mut(&template_id) {
                entry.step_efforts.remove(&step.id);
                if entry.is_empty() {
                    self.template_customizations.remove(&template_id);
                }
            }
        } else {
            self.template_customizations
                .entry(template_id)
                .or_default()
                .step_efforts
                .insert(step.id, value);
        }
    }

    /// Clears a single subagent's PR-specific instructions inside `template_id`.
    pub fn clear_step_custom_instructions(&mut self, template_id: Uuid, step_id: Uuid) {
        self.set_step_custom_instructions(template_id, step_id, String::new());
    }

    /// Clears all PR-specific customizations (instructions, model, and effort) for `step_id`
    /// inside `template_id`, reverting it to the shared template definition.
    pub fn clear_step_customization(&mut self, template_id: Uuid, step_id: Uuid) {
        if let Some(entry) = self.template_customizations.get_mut(&template_id) {
            entry.step_instructions.remove(&step_id);
            entry.step_model_names.remove(&step_id);
            entry.step_efforts.remove(&step_id);
            if entry.is_empty() {
                self.template_customizations.remove(&template_id);
            }
        }
    }

    /// Spins up a targeted follow-up fix mission preloaded with findings from an `AgentReport`.
    pub fn from_report_findings(
        &self,
        report: &AgentReport,
        shared_templates: &[OrchestrationTemplate],
    ) -> Self {
        let mut follow_up = self.duplicated(shared_templates);
        let base_label = self.display_label(shared_templates, "Mission");
        follow_up.title = format!("Fix: {base_label}");
        follow_up.dispatch_style = DispatchStyle::AutoFixAndVerify;

        let (checks, refs, summary_note) = extract_report_follow_up_items(report);
        follow_up.extra_checks = checks;
        for r in refs {
            if !follow_up.reference_files.iter().any(|existing| existing == &r) {
                follow_up.reference_files.push(r);
            }
        }
        follow_up.notes = summary_note;
        follow_up
    }

    /// Human-readable label for sidebars, command palette, and toasts.
    pub fn display_label(&self, templates: &[OrchestrationTemplate], fallback: &str) -> String {
        if !self.title.trim().is_empty() {
            return self.title.trim().to_string();
        }
        if let Some(first_check) = self.extra_checks.iter().find(|c| !c.trim().is_empty()) {
            return first_check.trim().to_string();
        }
        if let Some(first_carried) = self
            .carried_checks
            .iter()
            .find(|c| !c.text.trim().is_empty())
        {
            return first_carried.text.trim().to_string();
        }
        if let Some(tpl) = self.resolve_template(templates)
            && !tpl.name.trim().is_empty()
        {
            return tpl.name.trim().to_string();
        }
        if self.is_fast_mode()
            && let Some(r) = self.inline_repo.as_ref()
            && !r.name.trim().is_empty()
        {
            return format!("{} Mission", r.name.trim());
        }
        if !self.pr_ref.trim().is_empty() {
            return format!("PR {}", self.pr_ref.trim());
        }
        if !self.branch.trim().is_empty() {
            return self.branch.trim().to_string();
        }
        if let Some(attached_name) = self.attached_repo_display_name() {
            return format!("{attached_name} Mission");
        }
        fallback.to_string()
    }
}

fn extract_report_follow_up_items(report: &AgentReport) -> (Vec<String>, Vec<String>, String) {
    let mut checks = Vec::new();
    let mut refs = Vec::new();
    for finding in &report.findings {
        let loc = match (&finding.file, finding.line) {
            (Some(f), Some(l)) if !f.trim().is_empty() => {
                let trimmed = f.trim();
                if !refs.iter().any(|r: &String| r == trimmed) {
                    refs.push(trimmed.to_string());
                }
                format!(" ({trimmed}:{l})")
            }
            (Some(f), None) if !f.trim().is_empty() => {
                let trimmed = f.trim();
                if !refs.iter().any(|r: &String| r == trimmed) {
                    refs.push(trimmed.to_string());
                }
                format!(" ({trimmed})")
            }
            _ => String::new(),
        };
        let title = finding.title.trim();
        let details = finding.details.trim();
        let item = match (title.is_empty(), details.is_empty()) {
            (false, false) => format!("[{}] {title}{loc}: {details}", finding.severity.label()),
            (false, true) => format!("[{}] {title}{loc}", finding.severity.label()),
            (true, false) => format!("[{}]{loc} {details}", finding.severity.label()),
            (true, true) => continue,
        };
        checks.push(item);
    }

    if checks.is_empty() && !report.summary.trim().is_empty() {
        checks.push(format!("Address report feedback: {}", report.summary.trim()));
    }

    let agent_label = if report.agent.trim().is_empty() {
        "Agent"
    } else {
        report.agent.trim()
    };
    let summary_note = if report.summary.trim().is_empty() {
        format!(
            "Follow-up fix pass generated from {agent_label} report ({}).",
            report.verdict.label()
        )
    } else {
        format!(
            "Follow-up fix pass from {agent_label} report ({}): {}",
            report.verdict.label(),
            report.summary.trim()
        )
    };
    (checks, refs, summary_note)
}

fn repo_profile_has_content(repo: &RepoProfile) -> bool {
    !repo.name.trim().is_empty()
        || !repo.verification_notes.trim().is_empty()
        || !repo.environment_constraints.trim().is_empty()
        || repo.has_agents_md
        || !repo.conventions.trim().is_empty()
        || !repo.architecture_notes.trim().is_empty()
        || !repo.tech_stack.is_empty()
        || !repo.sensitive_paths.is_empty()
}

fn slugify_template_name(input: &str) -> String {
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
        "custom-squad".to_string()
    } else {
        out
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum ReportVerdict {
    Approve,
    RequestChanges,
    #[default]
    Comment,
    Blocked,
}

impl ReportVerdict {
    pub fn label(self) -> &'static str {
        match self {
            Self::Approve => "Approve",
            Self::RequestChanges => "Request Changes",
            Self::Comment => "Comment",
            Self::Blocked => "Blocked",
        }
    }

    /// Parses a snake_case verdict string.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().replace(['-', ' '], "_").as_str() {
            "approve" | "approved" | "lgtm" => Some(Self::Approve),
            "request_changes" | "changes_requested" | "changes" => Some(Self::RequestChanges),
            "comment" | "commented" | "neutral" => Some(Self::Comment),
            "blocked" | "block" => Some(Self::Blocked),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum FindingSeverity {
    Blocker,
    Major,
    Minor,
    Nit,
    #[default]
    Info,
}

impl FindingSeverity {
    pub fn label(self) -> &'static str {
        match self {
            Self::Blocker => "BLOCKER",
            Self::Major => "MAJOR",
            Self::Minor => "MINOR",
            Self::Nit => "NIT",
            Self::Info => "INFO",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "blocker" | "critical" => Some(Self::Blocker),
            "major" | "high" => Some(Self::Major),
            "minor" | "medium" => Some(Self::Minor),
            "nit" | "low" => Some(Self::Nit),
            "info" | "note" => Some(Self::Info),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ReportFinding {
    pub severity: FindingSeverity,
    pub title: String,
    pub file: Option<String>,
    pub line: Option<u32>,
    pub details: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentReport {
    pub id: Uuid,
    pub created_at: Timestamp,
    pub agent: String,
    pub verdict: ReportVerdict,
    pub summary: String,
    pub findings: Vec<ReportFinding>,
}

impl Default for AgentReport {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            created_at: Timestamp::now(),
            agent: String::new(),
            verdict: ReportVerdict::Comment,
            summary: String::new(),
            findings: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub theme: ThemeMode,
    pub default_dispatch_style: DispatchStyle,
    #[serde(default)]
    pub default_autonomy: AutonomyLevel,
    pub auto_copy_on_dispatch: bool,
    pub auto_mark_dispatched_on_copy: bool,
    pub default_sprint_minutes: u16,
    pub hide_done_in_queue: bool,
    pub missions_dir_override: Option<PathBuf>,
    /// Persisted ID of the currently selected PR review (mission) in the sidebar.
    #[serde(default)]
    pub selected_mission_id: Option<Uuid>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Dark,
            default_dispatch_style: DispatchStyle::Concise,
            default_autonomy: AutonomyLevel::Guided,
            auto_copy_on_dispatch: true,
            auto_mark_dispatched_on_copy: true,
            default_sprint_minutes: 15,
            hide_done_in_queue: false,
            missions_dir_override: None,
            selected_mission_id: None,
        }
    }
}
