use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct RepoCommands {
    pub test: String,
    pub lint: String,
    pub build: String,
    pub typecheck: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct RepoVar {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RepoProfile {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub local_path: Option<PathBuf>,
    pub remote_url: String,
    pub default_base_branch: String,
    pub tech_stack: Vec<String>,
    pub knowledge: Vec<String>,
    pub conventions: String,
    pub architecture_notes: String,
    pub sensitive_paths: Vec<String>,
    #[serde(default)]
    pub verification_notes: String,
    #[serde(default)]
    pub environment_constraints: String,
    #[serde(default)]
    pub has_agents_md: bool,
    #[serde(default)]
    pub commands: RepoCommands,
    pub custom_vars: Vec<RepoVar>,
    pub default_playbook_id: Option<Uuid>,
    pub is_sample: bool,
}

impl Default for RepoProfile {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            name: String::new(),
            slug: String::new(),
            local_path: None,
            remote_url: String::new(),
            default_base_branch: String::new(),
            tech_stack: Vec::new(),
            knowledge: Vec::new(),
            conventions: String::new(),
            architecture_notes: String::new(),
            sensitive_paths: Vec::new(),
            verification_notes: String::new(),
            environment_constraints: String::new(),
            has_agents_md: false,
            commands: RepoCommands::default(),
            custom_vars: Vec::new(),
            default_playbook_id: None,
            is_sample: false,
        }
    }
}
