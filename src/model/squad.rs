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
