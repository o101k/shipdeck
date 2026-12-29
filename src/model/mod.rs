use std::fmt;

use serde::{Deserialize, Serialize};

pub mod mission;
pub mod playbook;
pub mod repo;

pub use mission::{
    AgentReport, AppSettings, CarriedCheck, CarriedDisposition, CarriedNote, FindingSeverity,
    FocusChip, Mission, MissionMode, OpenTarget, OpenTargetKind, PromptStats, ReportFinding,
    ReportVerdict, VerificationSuggestion, default_open_targets,
    default_selected_finding_indices, is_mission_group_done,
    is_mission_group_done_in, is_mission_group_snoozed_at, prompt_fingerprint, prompt_stats,
};
pub use playbook::Playbook;
pub use repo::{RepoCommands, RepoProfile, RepoVar};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[derive(schemars::JsonSchema)]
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
#[derive(schemars::JsonSchema)]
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
            Self::Reviewing => "Reported",
            Self::Done => "Done",
        }
    }

    pub fn badge_text(self) -> &'static str {
        match self {
            Self::Queued => "QUEUED",
            Self::Dispatched => "DISPATCHED",
            Self::Reviewing => "REPORTED",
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum OutputTab {
    #[default]
    OneLiner,
    FullPrompt,
    MissionMarkdown,
}

impl OutputTab {
    pub fn all() -> &'static [Self] {
        &[Self::OneLiner, Self::FullPrompt, Self::MissionMarkdown]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::OneLiner => "One-Liner",
            Self::FullPrompt => "Full Prompt",
            Self::MissionMarkdown => "Task .md",
        }
    }
}

impl fmt::Display for OutputTab {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}
