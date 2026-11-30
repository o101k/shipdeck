use std::collections::BTreeMap;
use std::path::PathBuf;

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    AutonomyLevel, DispatchStyle, MissionStatus, OrchestrationTemplate, ResolvedHarnessModel,
    SubagentStep, ThemeMode, resolve_model_for_harness,
};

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
    pub repo_id: Option<Uuid>,
    pub template_id: Option<Uuid>,
    pub status: MissionStatus,
    pub active_chip_ids: Vec<String>,
    pub disabled_step_ids: Vec<Uuid>,
    pub extra_checks: Vec<String>,
    pub dispatch_style: DispatchStyle,
    #[serde(default)]
    pub autonomy: AutonomyLevel,
    pub notes: String,
    pub last_mission_file: Option<PathBuf>,
    pub created_at: DateTime<Utc>,
    pub dispatched_at: Option<DateTime<Utc>>,
    pub completed_at: Option<DateTime<Utc>>,
    /// Review reports pushed back by agents through the MCP server (oldest first).
    #[serde(default)]
    pub reports: Vec<AgentReport>,
    /// Per-PR customizations for individual templates (keyed by `OrchestrationTemplate.id`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub template_customizations: BTreeMap<Uuid, TemplateCustomization>,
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
            repo_id: None,
            template_id: None,
            status: MissionStatus::Queued,
            active_chip_ids: Vec::new(),
            disabled_step_ids: Vec::new(),
            extra_checks: Vec::new(),
            dispatch_style: DispatchStyle::Concise,
            autonomy: AutonomyLevel::Guided,
            notes: String::new(),
            last_mission_file: None,
            created_at: Utc::now(),
            dispatched_at: None,
            completed_at: None,
            reports: Vec::new(),
            template_customizations: BTreeMap::new(),
        }
    }
}

impl Mission {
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

    /// Human-readable label for sidebars, command palette, toasts, and MCP responses.
    pub fn display_label(&self, templates: &[OrchestrationTemplate], fallback: &str) -> String {
        if !self.title.trim().is_empty() {
            return self.title.trim().to_string();
        }
        if let Some(first_check) = self.extra_checks.iter().find(|c| !c.trim().is_empty()) {
            return first_check.trim().to_string();
        }
        if let Some(tpl) = self
            .template_id
            .and_then(|tid| templates.iter().find(|t| t.id == tid))
            && !tpl.name.trim().is_empty()
        {
            return tpl.name.trim().to_string();
        }
        if !self.pr_ref.trim().is_empty() {
            return format!("PR {}", self.pr_ref.trim());
        }
        if !self.branch.trim().is_empty() {
            return self.branch.trim().to_string();
        }
        fallback.to_string()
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

    /// Parses the snake_case wire value used by the MCP tools.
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
    pub created_at: DateTime<Utc>,
    pub agent: String,
    pub verdict: ReportVerdict,
    pub summary: String,
    pub findings: Vec<ReportFinding>,
}

impl Default for AgentReport {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            created_at: Utc::now(),
            agent: String::new(),
            verdict: ReportVerdict::Comment,
            summary: String::new(),
            findings: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DailyStats {
    pub cleared_today: u32,
    pub daily_goal: u32,
    pub streak_days: u32,
    pub total_cleared_all_time: u64,
    pub last_active_date: Option<NaiveDate>,
}

impl Default for DailyStats {
    fn default() -> Self {
        Self {
            cleared_today: 0,
            daily_goal: 5,
            streak_days: 0,
            total_cleared_all_time: 0,
            last_active_date: None,
        }
    }
}

impl DailyStats {
    /// Records a completed mission on `today`, updating daily counters and streak.
    pub fn record_completion(&mut self, today: NaiveDate) {
        match self.last_active_date {
            Some(prev) if prev == today => {
                self.cleared_today = self.cleared_today.saturating_add(1);
            }
            Some(prev) if prev.succ_opt() == Some(today) => {
                self.cleared_today = 1;
                self.streak_days = self.streak_days.saturating_add(1);
                self.last_active_date = Some(today);
            }
            Some(_) | None => {
                self.cleared_today = 1;
                self.streak_days = 1;
                self.last_active_date = Some(today);
            }
        }
        self.total_cleared_all_time = self.total_cleared_all_time.saturating_add(1);
    }

    /// Resets `cleared_today` when viewing on a newer calendar day without losing streak if still unbroken.
    pub fn refresh_for_date(&mut self, today: NaiveDate) {
        if let Some(prev) = self.last_active_date
            && prev != today
        {
            self.cleared_today = 0;
            if prev.succ_opt() != Some(today) && prev < today {
                self.streak_days = 0;
            }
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
    /// Launch the background MCP server (if not already running) whenever SquadDeck opens.
    #[serde(default = "default_true")]
    pub mcp_autostart: bool,
    /// Localhost port for the background MCP server's Streamable HTTP endpoint.
    #[serde(default = "default_mcp_port")]
    pub mcp_port: u16,
    /// Persisted ID of the currently selected PR review (mission) in the sidebar.
    #[serde(default)]
    pub selected_mission_id: Option<Uuid>,
}

fn default_true() -> bool {
    true
}

fn default_mcp_port() -> u16 {
    crate::mcp::DEFAULT_PORT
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
            mcp_autostart: true,
            mcp_port: crate::mcp::DEFAULT_PORT,
            selected_mission_id: None,
        }
    }
}
