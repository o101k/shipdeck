use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{ModelHint, StageKind};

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
    pub objective: String,
    pub output_contract: String,
    pub guardrails: String,
    pub can_edit_files: bool,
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
            objective: String::new(),
            output_contract: String::new(),
            guardrails: String::new(),
            can_edit_files: false,
            max_iterations: 1,
        }
    }
}

/// Result of resolving a template's plain-English model preference against a harness's
/// available models.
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OrchestrationTemplate {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub description: String,
    pub category: String,
    /// Optional plain-English model name (e.g. `"Claude Opus 4.6"`, `"gpt-5.4"`).
    /// Blank or unknown models fall back to the harness's default model.
    pub model_name: String,
    /// Optional plain-English reasoning/effort preference (e.g. `"high"`, `"medium"`, `"max"`).
    pub effort: String,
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
            model_name: String::new(),
            effort: String::new(),
            orchestrator_system_directive: String::new(),
            steps: Vec::new(),
            final_output_contract: String::new(),
            is_sample: false,
        }
    }
}

impl OrchestrationTemplate {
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

    /// Formats a compact human-readable summary of the template's model and effort,
    /// or `None` when neither is configured.
    pub fn model_effort_summary(&self) -> Option<String> {
        match (self.model_name_trimmed(), self.effort_trimmed()) {
            (Some(model), Some(effort)) => Some(format!("Model: {model} · Effort: {effort}")),
            (Some(model), None) => Some(format!("Model: {model}")),
            (None, Some(effort)) => Some(format!("Model: Harness default · Effort: {effort}")),
            (None, None) => None,
        }
    }

    /// Resolves `self.model_name` (plain English or raw ID) against `available_models`,
    /// falling back to `default_model` if unset or not present in the harness.
    pub fn resolve_model_for_harness<'a>(
        &self,
        available_models: &[&'a str],
        default_model: &'a str,
    ) -> ResolvedHarnessModel<'a> {
        let Some(requested) = self.model_name_trimmed() else {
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
