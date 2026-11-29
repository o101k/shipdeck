use std::collections::BTreeMap;
use std::path::PathBuf;

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{AutonomyLevel, DispatchStyle, MissionStatus, OrchestrationTemplate, ThemeMode};

/// PR-specific customization layered on top of a reusable `OrchestrationTemplate`.
///
/// Stored per `(Mission, template_id)` so each PR can tailor any template — and
/// individual subagent steps inside it — without mutating the shared template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct TemplateCustomization {
    /// PR-specific instructions appended right after the template's generic description.
    pub custom_instructions: String,
    /// Per-subagent PR-specific instructions (keyed by `SubagentStep.id`),
    /// appended right after that subagent's generic objective.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub step_instructions: BTreeMap<Uuid, String>,
}

impl TemplateCustomization {
    pub fn is_empty(&self) -> bool {
        self.custom_instructions.trim().is_empty()
            && self.step_instructions.values().all(|v| v.trim().is_empty())
    }

    pub fn custom_instructions_trimmed(&self) -> Option<&str> {
        let s = self.custom_instructions.trim();
        if s.is_empty() { None } else { Some(s) }
    }

    pub fn step_instructions_for(&self, step_id: Uuid) -> Option<&str> {
        self.step_instructions
            .get(&step_id)
            .map(String::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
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
    /// Returns the PR-specific instructions for `template_id`, if non-empty.
    pub fn template_custom_instructions(&self, template_id: Uuid) -> Option<&str> {
        self.template_customizations
            .get(&template_id)
            .and_then(TemplateCustomization::custom_instructions_trimmed)
    }

    /// Returns the PR-specific instructions for `step_id` inside `template_id`, if non-empty.
    pub fn step_custom_instructions(&self, template_id: Uuid, step_id: Uuid) -> Option<&str> {
        self.template_customizations
            .get(&template_id)
            .and_then(|c| c.step_instructions_for(step_id))
    }

    /// Counts how many active steps in `template` have non-empty PR-specific instructions.
    pub fn customized_step_count(&self, template: &OrchestrationTemplate) -> usize {
        let Some(c) = self.template_customizations.get(&template.id) else {
            return 0;
        };
        template
            .steps
            .iter()
            .filter(|s| c.step_instructions_for(s.id).is_some())
            .count()
    }

    /// Returns true if `template` has any non-empty PR-specific instructions
    /// (either template-level or on any of its steps).
    pub fn has_template_customization_for(&self, template: &OrchestrationTemplate) -> bool {
        self.template_custom_instructions(template.id).is_some()
            || self.customized_step_count(template) > 0
    }

    /// Sets the PR-specific instructions for `template_id` (preserves live editing text;
    /// prunes the map entry when cleared to empty and no step notes remain).
    pub fn set_template_custom_instructions(&mut self, template_id: Uuid, value: String) {
        if value.is_empty() {
            if let Some(entry) = self.template_customizations.get_mut(&template_id) {
                entry.custom_instructions.clear();
                if entry.is_empty() {
                    self.template_customizations.remove(&template_id);
                }
            }
        } else {
            self.template_customizations
                .entry(template_id)
                .or_default()
                .custom_instructions = value;
        }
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

    /// Clears only the template-level PR-specific instructions for `template_id`,
    /// preserving any per-subagent notes (or removing the entry if none remain).
    pub fn clear_template_custom_instructions(&mut self, template_id: Uuid) {
        self.set_template_custom_instructions(template_id, String::new());
    }

    /// Clears a single subagent's PR-specific instructions inside `template_id`.
    pub fn clear_step_custom_instructions(&mut self, template_id: Uuid, step_id: Uuid) {
        self.set_step_custom_instructions(template_id, step_id, String::new());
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
