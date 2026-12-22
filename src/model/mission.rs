use std::path::{Path, PathBuf};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{MissionStatus, Playbook, RepoProfile, ThemeMode, WizardStep};

pub(crate) const REFERENCE_IMAGE_PREFIX: &str = "![Reference image](<";

/// Keep local paths out of automatic task titles and exported filenames.
pub(crate) fn requirement_label(text: &str) -> &str {
    let text = text.trim();
    if text.starts_with(REFERENCE_IMAGE_PREFIX) {
        return "Reference image";
    }
    text.match_indices(REFERENCE_IMAGE_PREFIX)
        .find(|(index, _)| text[..*index].ends_with('\n'))
        .map_or(text, |(index, _)| text[..index].trim_end())
}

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

fn default_pass_number() -> u16 {
    1
}

fn is_first_pass(pass: &u16) -> bool {
    *pass <= 1
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum CarriedDisposition {
    #[default]
    StillStands,
    VerifyFix,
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
            Self::StillStands => "Still applies in this pass — check it remains satisfied.",
            Self::VerifyFix => "Previously flagged — explicitly verify the fix and edge cases.",
            Self::Settled => "Resolved or superseded — do not re-litigate.",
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct CarriedCheck {
    pub text: String,
    #[serde(default = "default_pass_number")]
    pub from_pass: u16,
    pub disposition: CarriedDisposition,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct CarriedNote {
    #[serde(default = "default_pass_number")]
    pub from_pass: u16,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct FocusChip {
    pub id: String,
    pub label: String,
    pub prompt_injection: String,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attached_repo_path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub attached_repo_name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attached_agents_files: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attached_tech_stack: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attached_ci_workflows: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub attached_is_detached: bool,
    pub repo_id: Option<Uuid>,
    pub playbook_id: Option<Uuid>,
    pub status: MissionStatus,
    /// Internal mission-level completion status shared across passes in a series.
    ///
    /// Kept separate from per-pass `status` so that completing or deleting passes
    /// does not automatically mark the mission itself Done. `None` preserves
    /// backward compatibility with legacy persisted stores (falling back to
    /// whether all passes in the group have `status == MissionStatus::Done`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mission_done: Option<bool>,
    pub active_chip_ids: Vec<String>,
    pub extra_checks: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub non_goals: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reference_files: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub resource_budget: String,
    #[serde(default)]
    pub plan_before_editing: bool,
    #[serde(default)]
    pub fresh_review: bool,
    #[serde(default)]
    pub include_report_instructions: bool,
    #[serde(default)]
    pub mode: MissionMode,
    pub notes: String,
    pub last_mission_file: Option<PathBuf>,
    pub created_at: Timestamp,
    pub dispatched_at: Option<Timestamp>,
    pub completed_at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snoozed_until: Option<Timestamp>,
    #[serde(default)]
    pub reports: Vec<AgentReport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inline_repo: Option<RepoProfile>,
    #[serde(default = "default_pass_number", skip_serializing_if = "is_first_pass")]
    pub pass_number: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pass_handoff_note: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub since_ref: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carried_checks: Vec<CarriedCheck>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carried_notes: Vec<CarriedNote>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_step: Option<WizardStep>,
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
            playbook_id: None,
            status: MissionStatus::Queued,
            mission_done: None,
            active_chip_ids: Vec::new(),
            extra_checks: Vec::new(),
            non_goals: Vec::new(),
            reference_files: Vec::new(),
            resource_budget: String::new(),
            plan_before_editing: false,
            fresh_review: false,
            include_report_instructions: false,
            mode: MissionMode::Normal,
            notes: String::new(),
            last_mission_file: None,
            created_at: Timestamp::now(),
            dispatched_at: None,
            completed_at: None,
            snoozed_until: None,
            reports: Vec::new(),
            inline_repo: None,
            pass_number: 1,
            series_id: None,
            pass_handoff_note: String::new(),
            since_ref: String::new(),
            carried_checks: Vec::new(),
            carried_notes: Vec::new(),
            last_step: None,
        }
    }
}

impl Mission {
    pub fn is_fast_mode(&self) -> bool {
        self.mode.is_fast()
    }

    pub fn effective_pass_number(&self) -> u16 {
        self.pass_number.max(1)
    }

    pub fn is_follow_up_pass(&self) -> bool {
        self.effective_pass_number() > 1
    }

    pub fn is_snoozed_at(&self, now: Timestamp) -> bool {
        !self
            .mission_done
            .unwrap_or(self.status == MissionStatus::Done)
            && self.snoozed_until.is_some_and(|until| until > now)
    }

    pub fn is_snoozed(&self) -> bool {
        self.is_snoozed_at(Timestamp::now())
    }

    pub fn group_key(&self) -> Uuid {
        self.series_id.unwrap_or(self.id)
    }

    pub fn latest_report(&self) -> Option<&AgentReport> {
        self.reports.iter().max_by_key(|r| r.created_at)
    }

    pub fn has_active_carried_checks(&self) -> bool {
        self.carried_checks
            .iter()
            .any(|check| check.disposition.is_active() && !check.text.trim().is_empty())
    }

    pub fn active_carried_check_count(&self) -> usize {
        self.carried_checks
            .iter()
            .filter(|check| check.disposition.is_active() && !check.text.trim().is_empty())
            .count()
    }

    pub fn settled_carried_check_count(&self) -> usize {
        self.carried_checks
            .iter()
            .filter(|check| !check.disposition.is_active() && !check.text.trim().is_empty())
            .count()
    }

    pub fn has_attached_local_repo(&self) -> bool {
        self.attached_repo_path.is_some() || self.worktree_path.is_some()
    }

    pub fn attached_repo_display_name(&self) -> Option<&str> {
        let trimmed = self.attached_repo_name.trim();
        if !trimmed.is_empty() {
            return Some(trimmed);
        }
        self.attached_repo_path
            .as_deref()
            .or(self.worktree_path.as_deref())
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            .map(str::trim)
            .filter(|name| !name.is_empty())
    }

    pub fn effective_working_dir<'a>(&'a self, repo: Option<&'a RepoProfile>) -> Option<&'a Path> {
        self.worktree_path
            .as_deref()
            .or(self.attached_repo_path.as_deref())
            .or_else(|| repo.and_then(|profile| profile.local_path.as_deref()))
    }

    pub fn attached_target_badge_and_label(&self) -> Option<(&'static str, String)> {
        if !self.has_attached_local_repo() {
            return None;
        }
        let branch = self.branch.trim();
        if let Some(worktree) = &self.worktree_path {
            let label = if !branch.is_empty() {
                if self.attached_is_detached {
                    format!("detached @ {branch}")
                } else {
                    branch.to_string()
                }
            } else {
                worktree
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .unwrap_or("worktree")
                    .to_string()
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
        Some((
            "DIR",
            self.attached_repo_display_name()
                .unwrap_or("Local folder")
                .to_string(),
        ))
    }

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

    pub fn has_inline_repo_content(&self) -> bool {
        self.inline_repo.as_ref().is_some_and(repo_profile_has_content)
    }

    pub fn resolve_repo<'a>(&'a self, shared_repos: &'a [RepoProfile]) -> Option<&'a RepoProfile> {
        if self.is_fast_mode() {
            return self
                .inline_repo
                .as_ref()
                .filter(|repo| repo_profile_has_content(repo));
        }
        let repo_id = self.repo_id?;
        shared_repos.iter().find(|repo| repo.id == repo_id)
    }

    pub fn resolve_playbook<'a>(&self, playbooks: &'a [Playbook]) -> Option<&'a Playbook> {
        let playbook_id = self.playbook_id?;
        playbooks.iter().find(|playbook| playbook.id == playbook_id)
    }

    /// Resolve any selected pass to its whole task. Keep the latest settings.
    pub fn duplicate_task(
        missions: &[Self],
        selected: Uuid,
        playbooks: &[Playbook],
    ) -> Option<Self> {
        let key = missions.iter().find(|m| m.id == selected)?.group_key();
        let mut passes: Vec<_> = missions.iter().filter(|m| m.group_key() == key).collect();
        passes.sort_by_key(|m| (m.effective_pass_number(), m.created_at));
        let latest = passes.last()?;
        let mut copy = latest.duplicated(playbooks);
        if passes.len() == 1 && latest.series_id.is_none() && !latest.is_follow_up_pass() {
            return Some(copy);
        }

        fn add(items: &mut Vec<String>, value: &str) {
            let value = value.trim();
            if !value.is_empty() && !items.iter().any(|item| item == value) {
                items.push(value.to_owned());
            }
        }

        copy.extra_checks.clear();
        copy.active_chip_ids.clear();
        copy.non_goals.clear();
        copy.reference_files.clear();
        copy.carried_checks.clear();
        copy.carried_notes.clear();
        copy.pass_handoff_note.clear();
        copy.since_ref.clear();
        let mut notes = Vec::new();
        for pass in passes {
            for check in &pass.carried_checks {
                add(&mut copy.extra_checks, &check.text);
            }
            for check in &pass.extra_checks {
                add(&mut copy.extra_checks, check);
            }
            for chip in &pass.active_chip_ids {
                add(&mut copy.active_chip_ids, chip);
            }
            for goal in &pass.non_goals {
                add(&mut copy.non_goals, goal);
            }
            for file in &pass.reference_files {
                add(&mut copy.reference_files, file);
            }
            for note in &pass.carried_notes {
                add(&mut notes, &note.text);
            }
            add(&mut notes, &pass.combined_note());
        }
        copy.notes = notes.join("\n\n");
        Some(copy)
    }

    fn combined_note(&self) -> String {
        [self.pass_handoff_note.trim(), self.notes.trim()]
            .into_iter()
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn duplicated(&self, playbooks: &[Playbook]) -> Self {
        let mut duplicate = self.clone();
        duplicate.id = Uuid::new_v4();
        duplicate.title = format!("{} (Copy)", self.display_label(playbooks, "New Task"));
        duplicate.status = MissionStatus::Queued;
        duplicate.mission_done = Some(false);
        duplicate.last_mission_file = None;
        duplicate.created_at = Timestamp::now();
        duplicate.dispatched_at = None;
        duplicate.completed_at = None;
        duplicate.snoozed_until = None;
        duplicate.reports.clear();
        duplicate.series_id = None;
        duplicate.pass_number = 1;
        duplicate.last_step = None;
        duplicate.inline_repo = self.inline_repo.as_ref().map(|repo| {
            let mut repo = repo.clone();
            repo.id = Uuid::new_v4();
            repo
        });
        duplicate
    }

    pub fn create_next_pass(&self, next_pass_number: u16, series_id: Uuid) -> Self {
        let previous_pass = self.effective_pass_number();
        let mut carried_checks: Vec<CarriedCheck> = self
            .carried_checks
            .iter()
            .filter(|check| !check.text.trim().is_empty())
            .cloned()
            .collect();
        carried_checks.extend(
            self.extra_checks
                .iter()
                .map(|check| check.trim())
                .filter(|check| !check.is_empty())
                .map(|text| CarriedCheck {
                    text: text.to_string(),
                    from_pass: previous_pass,
                    disposition: CarriedDisposition::StillStands,
                }),
        );

        let mut carried_notes: Vec<CarriedNote> = self
            .carried_notes
            .iter()
            .filter(|note| !note.text.trim().is_empty())
            .cloned()
            .collect();
        let text = self.combined_note();
        if !text.is_empty() {
            carried_notes.push(CarriedNote {
                from_pass: previous_pass,
                text,
            });
        }

        let mut next = self.clone();
        next.id = Uuid::new_v4();
        next.status = MissionStatus::Queued;
        next.mission_done = Some(false);
        next.extra_checks.clear();
        next.notes.clear();
        next.last_mission_file = None;
        next.created_at = Timestamp::now();
        next.dispatched_at = None;
        next.completed_at = None;
        next.snoozed_until = None;
        next.reports.clear();
        next.pass_number = next_pass_number.max(2);
        next.series_id = Some(series_id);
        next.pass_handoff_note.clear();
        next.since_ref.clear();
        next.carried_checks = carried_checks;
        next.carried_notes = carried_notes;
        next.last_step = Some(WizardStep::Step2Checks);
        next.inline_repo = self.inline_repo.as_ref().map(|repo| {
            let mut repo = repo.clone();
            repo.id = Uuid::new_v4();
            repo
        });
        next
    }

    pub fn next_pass_from_report(
        &self,
        report: &AgentReport,
        next_pass_number: u16,
        series_id: Uuid,
    ) -> Self {
        let mut follow_up = self.create_next_pass(next_pass_number, series_id);
        let (checks, references, summary) = extract_report_follow_up_items(report);
        follow_up.extra_checks = checks;
        for reference in references {
            if !follow_up.reference_files.iter().any(|existing| existing == &reference) {
                follow_up.reference_files.push(reference);
            }
        }
        follow_up.pass_handoff_note = summary;
        follow_up
    }

    pub fn from_report_findings(&self, report: &AgentReport, playbooks: &[Playbook]) -> Self {
        let mut follow_up = self.duplicated(playbooks);
        follow_up.title = format!("Follow-up: {}", self.display_label(playbooks, "Task"));
        let (checks, references, summary) = extract_report_follow_up_items(report);
        follow_up.extra_checks = checks;
        for reference in references {
            if !follow_up.reference_files.iter().any(|existing| existing == &reference) {
                follow_up.reference_files.push(reference);
            }
        }
        follow_up.notes = summary;
        follow_up
    }

    pub fn display_label(&self, playbooks: &[Playbook], fallback: &str) -> String {
        if !self.title.trim().is_empty() {
            return self.title.trim().to_string();
        }
        if let Some(check) = self.extra_checks.iter().find(|check| !check.trim().is_empty()) {
            return requirement_label(check).to_string();
        }
        if let Some(check) = self
            .carried_checks
            .iter()
            .find(|check| !check.text.trim().is_empty())
        {
            return requirement_label(&check.text).to_string();
        }
        if let Some(playbook) = self.resolve_playbook(playbooks)
            && !playbook.name.trim().is_empty()
        {
            return playbook.name.trim().to_string();
        }
        if self.is_fast_mode()
            && let Some(repo) = self.inline_repo.as_ref()
            && !repo.name.trim().is_empty()
        {
            return format!("{} Task", repo.name.trim());
        }
        if !self.pr_ref.trim().is_empty() {
            let trimmed = self.pr_ref.trim();
            if trimmed.starts_with('#') || trimmed.chars().all(|c| c.is_ascii_digit()) {
                return format!("PR {trimmed}");
            }
            return trimmed.to_string();
        }
        if !self.branch.trim().is_empty() {
            return self.branch.trim().to_string();
        }
        if let Some(name) = self.attached_repo_display_name() {
            return format!("{name} Task");
        }
        fallback.to_string()
    }
}

/// Returns whether a mission group (all passes sharing a `group_key`) is marked Done.
///
/// Uses the explicit `mission_done` flag when set on any pass in the group (an explicit
/// `Some(false)` keeps the mission Active even when every pass has `MissionStatus::Done`).
/// Falls back to checking whether all passes have `MissionStatus::Done` for legacy stores
/// that predate `mission_done`.
pub fn is_mission_group_done<'a>(passes: impl IntoIterator<Item = &'a Mission>) -> bool {
    let mut any = false;
    let mut explicit_done: Option<bool> = None;
    let mut all_passes_done = true;

    for pass in passes {
        any = true;
        if pass.status != MissionStatus::Done {
            all_passes_done = false;
        }
        match pass.mission_done {
            Some(false) => explicit_done = Some(false),
            Some(true) if explicit_done.is_none() => explicit_done = Some(true),
            _ => {}
        }
    }

    if !any {
        return false;
    }
    explicit_done.unwrap_or(all_passes_done)
}

/// Convenience wrapper for `is_mission_group_done` over a full missions slice.
pub fn is_mission_group_done_in(missions: &[Mission], group_key: Uuid) -> bool {
    is_mission_group_done(missions.iter().filter(|m| m.group_key() == group_key))
}

/// Returns whether an active mission group is currently snoozed at `now`.
pub fn is_mission_group_snoozed_at(missions: &[Mission], group_key: Uuid, now: Timestamp) -> bool {
    if is_mission_group_done_in(missions, group_key) {
        return false;
    }
    let mut any_open_pass = false;
    let mut all_open_snoozed = true;
    let mut any_pass_snoozed = false;

    for pass in missions.iter().filter(|m| m.group_key() == group_key) {
        let snoozed = pass.snoozed_until.is_some_and(|until| until > now);
        if snoozed {
            any_pass_snoozed = true;
        }
        if pass.status != MissionStatus::Done {
            any_open_pass = true;
            if !snoozed {
                all_open_snoozed = false;
            }
        }
    }

    if any_open_pass {
        all_open_snoozed
    } else {
        any_pass_snoozed
    }
}

fn extract_report_follow_up_items(report: &AgentReport) -> (Vec<String>, Vec<String>, String) {
    let mut checks = Vec::new();
    let mut references = Vec::new();
    for finding in &report.findings {
        let location = match (&finding.file, finding.line) {
            (Some(file), Some(line)) if !file.trim().is_empty() => {
                let file = file.trim();
                if !references.iter().any(|existing| existing == file) {
                    references.push(file.to_string());
                }
                format!(" ({file}:{line})")
            }
            (Some(file), None) if !file.trim().is_empty() => {
                let file = file.trim();
                if !references.iter().any(|existing| existing == file) {
                    references.push(file.to_string());
                }
                format!(" ({file})")
            }
            _ => String::new(),
        };
        let title = finding.title.trim();
        let details = finding.details.trim();
        let text = match (title.is_empty(), details.is_empty()) {
            (false, false) => format!("[{}] {title}{location}: {details}", finding.severity.label()),
            (false, true) => format!("[{}] {title}{location}", finding.severity.label()),
            (true, false) => format!("[{}]{location} {details}", finding.severity.label()),
            (true, true) => continue,
        };
        checks.push(text);
    }
    if checks.is_empty() && !report.summary.trim().is_empty() {
        checks.push(format!("Address report feedback: {}", report.summary.trim()));
    }
    let agent = if report.agent.trim().is_empty() {
        "Agent"
    } else {
        report.agent.trim()
    };
    let summary = if report.summary.trim().is_empty() {
        format!("Follow-up pass from {agent} report ({}).", report.verdict.label())
    } else {
        format!(
            "Follow-up pass from {agent} report ({}): {}",
            report.verdict.label(),
            report.summary.trim()
        )
    };
    (checks, references, summary)
}

fn repo_profile_has_content(repo: &RepoProfile) -> bool {
    !repo.name.trim().is_empty()
        || !repo.verification_notes.trim().is_empty()
        || !repo.environment_constraints.trim().is_empty()
        || repo.has_agents_md
        || !repo.architecture_notes.trim().is_empty()
        || !repo.tech_stack.is_empty()
        || !repo.sensitive_paths.is_empty()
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
            Self::Approve => "Complete",
            Self::RequestChanges => "Needs Follow-up",
            Self::Comment => "Note",
            Self::Blocked => "Blocked",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Approve => "Complete",
            Self::RequestChanges => "Follow-up",
            Self::Comment => "Note",
            Self::Blocked => "Blocked",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().replace(['-', ' '], "_").as_str() {
            "complete" | "completed" | "done" | "ready" | "pass" | "passed" | "approve"
            | "approved" | "lgtm" => Some(Self::Approve),
            "needs_follow_up" | "needs_followup" | "follow_up" | "followup" | "needs_changes"
            | "needs_work" | "request_changes" | "changes_requested" | "changes" => {
                Some(Self::RequestChanges)
            }
            "note" | "info" | "update" | "comment" | "commented" | "neutral" => {
                Some(Self::Comment)
            }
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
pub struct VerificationSuggestion {
    pub check: String,
    pub replaces: Option<String>,
}

// Earlier reports stored a single inline table.
pub(crate) fn read_suggestions<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<VerificationSuggestion>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Suggestions {
        One(VerificationSuggestion),
        Many(Vec<VerificationSuggestion>),
    }
    Ok(match Suggestions::deserialize(deserializer)? {
        Suggestions::One(check) => vec![check],
        Suggestions::Many(checks) => checks,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentReport {
    pub id: Uuid,
    pub created_at: Timestamp,
    pub agent: String,
    pub verdict: ReportVerdict,
    pub summary: String,
    #[serde(
        default,
        alias = "suggested_verification",
        deserialize_with = "crate::model::mission::read_suggestions"
    )]
    pub suggested_verifications: Vec<VerificationSuggestion>,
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
            suggested_verifications: Vec::new(),
            findings: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OpenTargetKind {
    /// Opens the target checkout as a new empty thread in the running T3 Code desktop app (`t3 app <path>`).
    T3Code,
    /// Opens the target checkout inside its parent repository space in the Herdr desktop app
    /// (creating the parent space first if it is not open yet).
    Herdr,
    /// Opens the target checkout as a new Claude Code chat in the Claude Desktop app
    /// (`claude://code/new?folder=<path>`).
    ClaudeDesktop,
    /// Runs a user-configured command template with `{{worktree_path}}`, `{{repo_root}}`,
    /// `{{branch}}`, `{{title}}`, and `{{repo_name}}` placeholders.
    CustomCommand {
        program: String,
        #[serde(default)]
        args: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OpenTarget {
    pub id: String,
    pub label: String,
    pub kind: OpenTargetKind,
    pub enabled: bool,
}

impl Default for OpenTarget {
    fn default() -> Self {
        Self {
            id: String::new(),
            label: String::new(),
            kind: OpenTargetKind::CustomCommand {
                program: String::new(),
                args: Vec::new(),
            },
            enabled: true,
        }
    }
}

impl OpenTarget {
    pub fn subtitle(&self) -> String {
        match &self.kind {
            OpenTargetKind::T3Code => "New thread in T3 Code app".to_string(),
            OpenTargetKind::Herdr => "Worktree in Herdr repo space".to_string(),
            OpenTargetKind::ClaudeDesktop => "New chat in Claude Desktop".to_string(),
            OpenTargetKind::CustomCommand { program, args } => {
                let prog = program.trim();
                if args.is_empty() {
                    if prog.is_empty() {
                        "Custom command".to_string()
                    } else {
                        format!("{prog} {{{{worktree_path}}}}")
                    }
                } else {
                    format!("{prog} {}", args.join(" "))
                }
            }
        }
    }

    pub fn is_builtin(&self) -> bool {
        matches!(
            self.kind,
            OpenTargetKind::T3Code | OpenTargetKind::Herdr | OpenTargetKind::ClaudeDesktop
        )
    }
}

pub fn default_open_targets() -> Vec<OpenTarget> {
    vec![
        OpenTarget {
            id: "t3code".to_string(),
            label: "T3 Code".to_string(),
            kind: OpenTargetKind::T3Code,
            enabled: true,
        },
        OpenTarget {
            id: "herdr".to_string(),
            label: "Herdr".to_string(),
            kind: OpenTargetKind::Herdr,
            enabled: true,
        },
        OpenTarget {
            id: "claude-desktop".to_string(),
            label: "Claude Desktop".to_string(),
            kind: OpenTargetKind::ClaudeDesktop,
            enabled: true,
        },
    ]
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub theme: ThemeMode,
    pub auto_copy_on_dispatch: bool,
    pub auto_mark_dispatched_on_copy: bool,
    pub default_sprint_minutes: u16,
    pub hide_done_in_queue: bool,
    pub missions_dir_override: Option<PathBuf>,
    pub selected_mission_id: Option<Uuid>,
    #[serde(default = "default_open_targets")]
    pub open_targets: Vec<OpenTarget>,
}

impl AppSettings {
    /// Appends any newly introduced built-in `OpenTarget` entries that are missing from a
    /// persisted `settings.toml`, preserving existing entries and their enabled/disabled state.
    pub fn ensure_builtin_open_targets(&mut self) {
        for builtin in default_open_targets() {
            if !self.open_targets.iter().any(|t| t.kind == builtin.kind) {
                self.open_targets.push(builtin);
            }
        }
    }
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Dark,
            auto_copy_on_dispatch: true,
            auto_mark_dispatched_on_copy: true,
            default_sprint_minutes: 15,
            hide_done_in_queue: false,
            missions_dir_override: None,
            selected_mission_id: None,
            open_targets: default_open_targets(),
        }
    }
}
