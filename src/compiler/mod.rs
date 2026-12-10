use std::path::{Path, PathBuf};

use jiff::Timestamp;
use uuid::Uuid;

use crate::model::{FocusChip, Mission, OrchestrationTemplate, RepoProfile, SubagentStep};
use crate::presets::focus_chips_catalog;
use crate::storage::mission_writer::{mission_filename, sanitize_slug_segment};

pub mod agents_md;
pub mod full_prompt;
pub mod harness_export;
pub mod mission_md;
pub mod one_liner;

pub use agents_md::{AgentsMdOptions, render_agents_md, render_agents_md_with_options};
pub use harness_export::{render_claude_skill, render_claude_subagents, render_cursor_rule};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledMission {
    pub one_liner: String,
    pub mission_md: String,
    pub full_prompt: String,
    pub mission_file_path: PathBuf,
}

/// Compiles a `Mission` against its optional `RepoProfile`, `OrchestrationTemplate`,
/// Focus Chip catalog, and target `missions_dir`.
pub fn compile_mission(
    mission: &Mission,
    repo: Option<&RepoProfile>,
    template: Option<&OrchestrationTemplate>,
    chips_catalog: &[FocusChip],
    missions_dir: &Path,
    now: Timestamp,
) -> CompiledMission {
    let fallback_catalog;
    let catalog = if chips_catalog.is_empty() {
        fallback_catalog = focus_chips_catalog();
        fallback_catalog.as_slice()
    } else {
        chips_catalog
    };

    let active_chips: Vec<&FocusChip> = mission
        .active_chip_ids
        .iter()
        .filter_map(|id| catalog.iter().find(|chip| &chip.id == id))
        .collect();

    let filename = mission_filename(mission, repo, now);
    let mission_file_path = missions_dir.join(filename);

    let mission_md = mission_md::render_mission_markdown(mission, repo, template, &active_chips);
    let one_liner =
        one_liner::render_one_liner(mission, repo, template, &active_chips, &mission_file_path);
    let full_prompt = full_prompt::render_full_prompt(
        mission,
        repo,
        &mission_md,
        &mission_file_path,
    );

    CompiledMission {
        one_liner,
        mission_md,
        full_prompt,
        mission_file_path,
    }
}

/// Resolves a subagent step's effective plain-English `model_name` and `effort`
/// (layering any per-mission override from `mission` over the template step),
/// with variable substitution applied.
pub(crate) fn resolved_step_model_and_effort(
    mission: &Mission,
    template_id: Uuid,
    step: &SubagentStep,
    repo: Option<&RepoProfile>,
) -> (Option<String>, Option<String>) {
    let model = mission
        .effective_step_model_name(template_id, step)
        .map(|m| substitute_vars(m, mission, repo))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let effort = mission
        .effective_step_effort(template_id, step)
        .map(|e| substitute_vars(e, mission, repo))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    (model, effort)
}

/// Resolves a template step's default plain-English `model_name` and `effort`
/// (without per-mission overrides, e.g. for `AGENTS.md` or harness exports).
pub(crate) fn resolved_step_defaults(
    step: &SubagentStep,
    mission: &Mission,
    repo: Option<&RepoProfile>,
) -> (Option<String>, Option<String>) {
    let model = step
        .model_name_trimmed()
        .map(|m| substitute_vars(m, mission, repo))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let effort = step
        .effort_trimmed()
        .map(|e| substitute_vars(e, mission, repo))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    (model, effort)
}

/// Substitutes built-in placeholders (`{{REPO_NAME}}`, `{{REPO_SLUG}}`, `{{BRANCH}}`,
/// `{{BASE_BRANCH}}`, `{{PR_REF}}`, `{{VERIFICATION_GUIDANCE}}`, plus legacy
/// `{{TEST_CMD}}`, `{{LINT_CMD}}`, `{{BUILD_CMD}}`, `{{TYPECHECK_CMD}}`) and all
/// `RepoProfile.custom_vars`.
pub fn substitute_vars(input: &str, mission: &Mission, repo: Option<&RepoProfile>) -> String {
    let repo_name = repo
        .map(|r| r.name.as_str())
        .filter(|s| !s.is_empty())
        .or_else(|| mission.attached_repo_display_name())
        .unwrap_or("target-repo");
    let attached_slug;
    let repo_slug = match repo.map(|r| r.slug.as_str()).filter(|s| !s.is_empty()) {
        Some(slug) => slug,
        None => {
            if let Some(attached_name) = mission.attached_repo_display_name() {
                attached_slug = sanitize_slug_segment(attached_name);
                if attached_slug.is_empty() {
                    "target-repo"
                } else {
                    attached_slug.as_str()
                }
            } else {
                "target-repo"
            }
        }
    };
    let branch = if mission.branch.trim().is_empty() {
        "the current branch"
    } else {
        mission.branch.trim()
    };
    let base_branch = if !mission.base_branch.trim().is_empty() {
        mission.base_branch.trim()
    } else {
        repo.map(|r| r.default_base_branch.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("the repo's default base branch")
    };
    let pr_ref = if mission.pr_ref.trim().is_empty() {
        "the current PR / changes"
    } else {
        mission.pr_ref.trim()
    };
    let worktree_path = mission
        .effective_working_dir(repo)
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "the current working directory".to_string());

    let verification_guidance = repo
        .map(|r| r.verification_notes.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("auto-detect and run the repository's standard verification checks");

    let test_cmd = repo
        .map(|r| r.commands.test.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("the repo's test suite");
    let lint_cmd = repo
        .map(|r| r.commands.lint.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("the repo's linter");
    let build_cmd = repo
        .map(|r| r.commands.build.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("the repo's build check");
    let typecheck_cmd = repo
        .map(|r| r.commands.typecheck.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("the repo's typecheck");
    let pass_number = mission.effective_pass_number().to_string();

    let mut result = input
        .replace("{{REPO_NAME}}", repo_name)
        .replace("{{REPO_SLUG}}", repo_slug)
        .replace("{{BRANCH}}", branch)
        .replace("{{BASE_BRANCH}}", base_branch)
        .replace("{{PR_REF}}", pr_ref)
        .replace("{{WORKTREE_PATH}}", &worktree_path)
        .replace("{{VERIFICATION_GUIDANCE}}", verification_guidance)
        .replace("{{TEST_CMD}}", test_cmd)
        .replace("{{LINT_CMD}}", lint_cmd)
        .replace("{{BUILD_CMD}}", build_cmd)
        .replace("{{TYPECHECK_CMD}}", typecheck_cmd)
        .replace("{{PASS_NUMBER}}", &pass_number);

    if let Some(r) = repo {
        for var in &r.custom_vars {
            let key = var.key.trim();
            if !key.is_empty() {
                let placeholder = format!("{{{{{key}}}}}");
                result = result.replace(&placeholder, &var.value);
            }
        }
    }

    result
}
