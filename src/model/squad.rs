use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{ModelHint, StageKind};

/// Result of resolving a plain-English model preference against a harness's available models.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvedHarnessModel<'a> {
    /// Matched a model available in the harness.
    Matched(&'a str),
    /// No model was specified, or the requested model does not exist; fell back to the harness default.
    FallbackDefault(&'a str),
}

impl<'a> ResolvedHarnessModel<'a> {
    pub fn model_id(self) -> &'a str {
        match self {
            Self::Matched(m) | Self::FallbackDefault(m) => m,
        }
    }

    pub fn is_fallback(self) -> bool {
        matches!(self, Self::FallbackDefault(_))
    }
}

/// Formats a compact human-readable summary of an agent's model and effort,
/// or `None` when neither is configured.
pub fn format_model_effort_summary(
    model_name: Option<&str>,
    effort: Option<&str>,
) -> Option<String> {
    let model = model_name.map(str::trim).filter(|s| !s.is_empty());
    let effort = effort.map(str::trim).filter(|s| !s.is_empty());
    match (model, effort) {
        (Some(m), Some(e)) => Some(format!("Model: {m} · Effort: {e}")),
        (Some(m), None) => Some(format!("Model: {m}")),
        (None, Some(e)) => Some(format!("Model: Harness default · Effort: {e}")),
        (None, None) => None,
    }
}

/// Resolves an optional plain-English (or raw ID) model name against `available_models`,
/// falling back to `default_model` if unset or not present in the harness.
pub fn resolve_model_for_harness<'a>(
    requested_model: Option<&str>,
    available_models: &[&'a str],
    default_model: &'a str,
) -> ResolvedHarnessModel<'a> {
    let Some(requested) = requested_model.map(str::trim).filter(|s| !s.is_empty()) else {
        return ResolvedHarnessModel::FallbackDefault(default_model);
    };

    if let Some(&exact) = available_models
        .iter()
        .find(|m| m.trim().eq_ignore_ascii_case(requested))
    {
        return ResolvedHarnessModel::Matched(exact);
    }

    let requested_tokens = normalize_model_tokens(requested);
    if !requested_tokens.is_empty()
        && let Some(&matched) = available_models
            .iter()
            .find(|m| normalize_model_tokens(m) == requested_tokens)
    {
        return ResolvedHarnessModel::Matched(matched);
    }

    ResolvedHarnessModel::FallbackDefault(default_model)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SubagentStep {
    pub id: Uuid,
    pub blueprint_id: Option<Uuid>,
    pub name: String,
    pub role: String,
    pub badge_code: String,
    pub accent_hex: String,
    pub wave: u8,
    pub stage_kind: StageKind,
    pub model_hint: ModelHint,
    /// Optional plain-English model name for this subagent (e.g. `"Claude Sonnet 4.6"`, `"gpt-5.4"`).
    /// Blank or unknown models fall back to the harness's default model; never higher than the chat's selected model.
    pub model_name: String,
    /// Optional plain-English effort/reasoning level for this subagent (e.g. `"high"`, `"medium"`, `"low"`).
    pub effort: String,
    pub objective: String,
    pub output_contract: String,
    pub guardrails: String,
    pub can_edit_files: bool,
    /// Optional path/scope ownership hint (e.g. `"src/compiler/, tests/"`) for parallel edit isolation.
    #[serde(default)]
    pub owned_paths: String,
    /// Hint that this step should run in an isolated git worktree when editing in parallel.
    #[serde(default)]
    pub use_worktree: bool,
    pub max_iterations: u8,
}

impl Default for SubagentStep {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            blueprint_id: None,
            name: String::new(),
            role: String::new(),
            badge_code: "STEP".to_string(),
            accent_hex: String::new(),
            wave: 1,
            stage_kind: StageKind::Parallel,
            model_hint: ModelHint::Balanced,
            model_name: String::new(),
            effort: String::new(),
            objective: String::new(),
            output_contract: String::new(),
            guardrails: String::new(),
            can_edit_files: false,
            owned_paths: String::new(),
            use_worktree: false,
            max_iterations: 1,
        }
    }
}

/// Returns wave numbers where a `Parallel` wave has 2+ active editing steps that are not all
/// isolated via `use_worktree` or explicit `owned_paths`.
pub fn parallel_write_conflict_waves(
    steps: &[SubagentStep],
    disabled_step_ids: &[Uuid],
) -> Vec<u8> {
    use std::collections::BTreeMap;

    let mut waves: BTreeMap<u8, Vec<&SubagentStep>> = BTreeMap::new();
    for step in steps {
        if !disabled_step_ids.contains(&step.id) {
            waves.entry(step.wave).or_default().push(step);
        }
    }

    let mut conflicts = Vec::new();
    for (wave_num, active_steps) in waves {
        let is_parallel = active_steps
            .first()
            .is_some_and(|s| s.stage_kind == StageKind::Parallel);
        if !is_parallel {
            continue;
        }
        let writers: Vec<&&SubagentStep> = active_steps
            .iter()
            .filter(|s| s.can_edit_files)
            .collect();
        if writers.len() >= 2 {
            let all_isolated = writers
                .iter()
                .all(|s| s.use_worktree || !s.owned_paths.trim().is_empty());
            if !all_isolated {
                conflicts.push(wave_num);
            }
        }
    }
    conflicts
}

impl SubagentStep {
    /// Returns the trimmed plain-English model name, if non-empty.
    pub fn model_name_trimmed(&self) -> Option<&str> {
        let trimmed = self.model_name.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        }
    }

    /// Returns the trimmed plain-English effort preference, if non-empty.
    pub fn effort_trimmed(&self) -> Option<&str> {
        let trimmed = self.effort.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        }
    }

    /// Formats a compact human-readable summary of this subagent's model and effort,
    /// or `None` when neither is configured.
    pub fn model_effort_summary(&self) -> Option<String> {
        format_model_effort_summary(self.model_name_trimmed(), self.effort_trimmed())
    }

    /// Resolves `self.model_name` (plain English or raw ID) against `available_models`,
    /// falling back to `default_model` if unset or not present in the harness.
    pub fn resolve_model_for_harness<'a>(
        &self,
        available_models: &[&'a str],
        default_model: &'a str,
    ) -> ResolvedHarnessModel<'a> {
        resolve_model_for_harness(self.model_name_trimmed(), available_models, default_model)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OrchestrationTemplate {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub description: String,
    pub category: String,
    pub orchestrator_system_directive: String,
    pub steps: Vec<SubagentStep>,
    pub final_output_contract: String,
    pub is_sample: bool,
}

impl Default for OrchestrationTemplate {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            name: String::new(),
            slug: String::new(),
            description: String::new(),
            category: "General".to_string(),
            orchestrator_system_directive: String::new(),
            steps: Vec::new(),
            final_output_contract: String::new(),
            is_sample: false,
        }
    }
}

fn normalize_model_tokens(raw: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut prev_is_digit: Option<bool> = None;

    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            let is_digit = ch.is_ascii_digit();
            if let Some(prev) = prev_is_digit
                && prev != is_digit
                && !current.is_empty()
            {
                tokens.push(std::mem::take(&mut current));
            }
            current.push(ch.to_ascii_lowercase());
            prev_is_digit = Some(is_digit);
        } else {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            prev_is_digit = None;
        }
    }

    if !current.is_empty() {
        tokens.push(current);
    }

    tokens
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SubagentBlueprint {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub role: String,
    pub badge_code: String,
    pub accent_hex: String,
    pub default_stage_kind: StageKind,
    pub default_model_hint: ModelHint,
    pub objective: String,
    pub output_contract: String,
    pub guardrails: String,
    pub can_edit_files: bool,
    pub tags: Vec<String>,
    pub is_sample: bool,
}

impl Default for SubagentBlueprint {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            name: String::new(),
            slug: String::new(),
            role: String::new(),
            badge_code: "AGNT".to_string(),
            accent_hex: String::new(),
            default_stage_kind: StageKind::Parallel,
            default_model_hint: ModelHint::Balanced,
            objective: String::new(),
            output_contract: String::new(),
            guardrails: String::new(),
            can_edit_files: false,
            tags: Vec::new(),
            is_sample: false,
        }
    }
}
