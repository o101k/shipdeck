use std::fmt;

use serde::{Deserialize, Serialize};

pub mod mission;
pub mod repo;
pub mod squad;

pub use mission::{
    AgentReport, AppSettings, DailyStats, DuplicableRepoSource, FindingSeverity, FocusChip,
    Mission, MissionMode, ReportFinding, ReportVerdict, TemplateCustomization,
    collect_duplicable_repo_sources,
};
pub use repo::{RepoCommands, RepoProfile, RepoVar, slugify_repo_name};
pub use squad::{
    OrchestrationTemplate, ResolvedHarnessModel, SubagentBlueprint, SubagentStep,
    format_model_effort_summary, resolve_model_for_harness,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

impl ThemeMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }
}

impl fmt::Display for ThemeMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum MissionStatus {
    #[default]
    Queued,
    Dispatched,
    Reviewing,
    Done,
}

impl MissionStatus {
    pub fn all() -> &'static [Self] {
        &[Self::Queued, Self::Dispatched, Self::Reviewing, Self::Done]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::Dispatched => "Dispatched",
            Self::Reviewing => "Reviewing",
            Self::Done => "Done",
        }
    }

    pub fn badge_text(self) -> &'static str {
        match self {
            Self::Queued => "QUEUED",
            Self::Dispatched => "DISPATCHED",
            Self::Reviewing => "REVIEWING",
            Self::Done => "DONE",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Queued => Self::Dispatched,
            Self::Dispatched => Self::Reviewing,
            Self::Reviewing => Self::Done,
            Self::Done => Self::Queued,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Queued => Self::Done,
            Self::Dispatched => Self::Queued,
            Self::Reviewing => Self::Dispatched,
            Self::Done => Self::Reviewing,
        }
    }
}

impl fmt::Display for MissionStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum StageKind {
    #[default]
    Parallel,
    Sequential,
    VerifierLoop,
}

impl StageKind {
    pub fn all() -> &'static [Self] {
        &[Self::Parallel, Self::Sequential, Self::VerifierLoop]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Parallel => "Parallel",
            Self::Sequential => "Sequential",
            Self::VerifierLoop => "Verifier Loop",
        }
    }

    pub fn short_badge(self) -> &'static str {
        match self {
            Self::Parallel => "PARALLEL",
            Self::Sequential => "SEQUENTIAL",
            Self::VerifierLoop => "VERIFIER LOOP",
        }
    }
}

impl fmt::Display for StageKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum ModelHint {
    #[default]
    Balanced,
    DeepReason,
    FastScout,
}

impl ModelHint {
    pub fn all() -> &'static [Self] {
        &[Self::Balanced, Self::DeepReason, Self::FastScout]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Balanced => "Balanced",
            Self::DeepReason => "Deep Reason",
            Self::FastScout => "Fast Scout",
        }
    }

    pub fn directive_hint(self) -> &'static str {
        match self {
            Self::Balanced => "balanced-reasoning",
            Self::DeepReason => "deep-reasoning",
            Self::FastScout => "fast-scout",
        }
    }
}

impl fmt::Display for ModelHint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum DispatchStyle {
    #[default]
    Concise,
    StrictVerifier,
    AutoFixAndVerify,
}

impl DispatchStyle {
    pub fn all() -> &'static [Self] {
        &[Self::Concise, Self::StrictVerifier, Self::AutoFixAndVerify]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Concise => "Concise",
            Self::StrictVerifier => "Strict Verifier",
            Self::AutoFixAndVerify => "Auto-Fix & Verify",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Concise => "Low-noise summary, fastest signal-to-noise ratio.",
            Self::StrictVerifier => "Zero unverified claims; require exact command output & file:line proof.",
            Self::AutoFixAndVerify => "Patch safe issues directly, then re-run full verifier gates until green.",
        }
    }
}

impl fmt::Display for DispatchStyle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum AutonomyLevel {
    Autonomous,
    #[default]
    Guided,
    Strict,
}

impl AutonomyLevel {
    pub fn all() -> &'static [Self] {
        &[Self::Autonomous, Self::Guided, Self::Strict]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Autonomous => "Autonomous",
            Self::Guided => "Guided",
            Self::Strict => "Strict",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Autonomous => "Autonomous",
            Self::Guided => "Guided",
            Self::Strict => "Strict",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Autonomous => {
                "Minimal constraints, goal-oriented brief; agent decides its own subagent strategy, depth, and format."
            }
            Self::Guided => {
                "Best-practice default: structured playbook & repo hints, with freedom to adapt subagents, skip redundant work, or dig deeper."
            }
            Self::Strict => {
                "Exact wave ordering, edit permissions, guardrails, and output contract enforcement for high-stakes PRs."
            }
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Autonomous => Self::Guided,
            Self::Guided => Self::Strict,
            Self::Strict => Self::Autonomous,
        }
    }
}

impl fmt::Display for AutonomyLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum ActiveTab {
    #[default]
    Missions,
    Repos,
    Squads,
    Blueprints,
}

impl ActiveTab {
    pub fn all() -> &'static [Self] {
        &[Self::Missions, Self::Repos, Self::Squads, Self::Blueprints]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Missions => "Missions",
            Self::Repos => "Repos",
            Self::Squads => "Squads",
            Self::Blueprints => "Blueprints",
        }
    }
}

impl fmt::Display for ActiveTab {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum OutputTab {
    #[default]
    OneLiner,
    Mcp,
    FullPrompt,
    MissionMarkdown,
}

impl OutputTab {
    pub fn all() -> &'static [Self] {
        &[Self::OneLiner, Self::Mcp, Self::FullPrompt, Self::MissionMarkdown]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::OneLiner => "One-Liner",
            Self::Mcp => "Via MCP",
            Self::FullPrompt => "Full Prompt",
            Self::MissionMarkdown => "Mission .md",
        }
    }
}

impl fmt::Display for OutputTab {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}
