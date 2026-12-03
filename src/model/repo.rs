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
    pub conventions: String,
    pub architecture_notes: String,
    pub sensitive_paths: Vec<String>,
    #[serde(default)]
    pub verification_notes: String,
    #[serde(default)]
    pub commands: RepoCommands,
    pub custom_vars: Vec<RepoVar>,
    pub default_template_id: Option<Uuid>,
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
            conventions: String::new(),
            architecture_notes: String::new(),
            sensitive_paths: Vec::new(),
            verification_notes: String::new(),
            commands: RepoCommands::default(),
            custom_vars: Vec::new(),
            default_template_id: None,
            is_sample: false,
        }
    }
}

impl RepoProfile {
    /// Returns true if the repo profile has any user-authored context.
    pub fn has_content(&self) -> bool {
        !self.name.trim().is_empty()
            || !self.verification_notes.trim().is_empty()
            || !self.conventions.trim().is_empty()
            || !self.architecture_notes.trim().is_empty()
            || !self.tech_stack.is_empty()
            || !self.sensitive_paths.is_empty()
            || !self.remote_url.trim().is_empty()
            || self.local_path.is_some()
            || !self.default_base_branch.trim().is_empty()
            || !self.custom_vars.is_empty()
            || !self.commands.test.trim().is_empty()
            || !self.commands.lint.trim().is_empty()
            || !self.commands.build.trim().is_empty()
            || !self.commands.typecheck.trim().is_empty()
    }

    /// Creates a deep duplicate suitable for saving into `My Repos`.
    /// Assigns a fresh UUID, appends ` (Copy)` to the name, derives a unique slug,
    /// clears `is_sample`, and preserves all repository context and settings.
    pub fn duplicated_as_saved(
        &self,
        fallback_name: Option<&str>,
        default_template_id: Option<Uuid>,
    ) -> Self {
        let new_id = Uuid::new_v4();
        let base_name = self
            .name
            .trim()
            .is_empty()
            .then(|| fallback_name.map(str::trim).filter(|s| !s.is_empty()))
            .flatten()
            .unwrap_or_else(|| {
                let trimmed = self.name.trim();
                if trimmed.is_empty() {
                    "Untitled Repo"
                } else {
                    trimmed
                }
            });
        let base_slug = if !self.slug.trim().is_empty() {
            self.slug.trim().to_string()
        } else {
            slugify_repo_name(base_name)
        };
        let mut dup = self.clone();
        dup.id = new_id;
        dup.name = format!("{base_name} (Copy)");
        dup.slug = format!("{base_slug}-copy-{}", &new_id.to_string()[..4]);
        dup.is_sample = false;
        if dup.default_template_id.is_none() {
            dup.default_template_id = default_template_id;
        }
        dup
    }

    /// Creates an independent inline copy suitable for a Fast Mode PR.
    /// Assigns a fresh UUID, clears `is_sample`, preserves all repository context,
    /// and keeps the clean repo name (without ` (Copy)`) for prompt compilation.
    pub fn duplicated_for_fast_mode(&self, fallback_name: Option<&str>) -> Self {
        let new_id = Uuid::new_v4();
        let clean_name = if !self.name.trim().is_empty() {
            self.name.trim().to_string()
        } else {
            fallback_name
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("")
                .to_string()
        };
        let slug = if !self.slug.trim().is_empty() {
            self.slug.trim().to_string()
        } else if clean_name.is_empty() {
            String::new()
        } else {
            slugify_repo_name(&clean_name)
        };
        let mut dup = self.clone();
        dup.id = new_id;
        dup.name = clean_name;
        dup.slug = slug;
        dup.is_sample = false;
        dup
    }
}

pub fn slugify_repo_name(input: &str) -> String {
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
        "repo".to_string()
    } else {
        out
    }
}

