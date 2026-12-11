use std::path::Path;

use crate::model::{FocusChip, Mission, Playbook, RepoProfile};

use super::substitute_vars;

pub fn render_one_liner(
    mission: &Mission,
    repo: Option<&RepoProfile>,
    playbook: Option<&Playbook>,
    active_chips: &[&FocusChip],
    mission_file_path: &Path,
) -> String {
    let repo_label = repo
        .and_then(|profile| {
            nonempty(&profile.name).or_else(|| nonempty(&profile.slug))
        })
        .or_else(|| mission.attached_repo_display_name())
        .unwrap_or("target repo");

    let pr_ref = mission.pr_ref.trim();
    let branch = mission.branch.trim();
    let base = nonempty(&mission.base_branch)
        .or_else(|| repo.and_then(|profile| nonempty(&profile.default_base_branch)));
    let target_desc = if !pr_ref.is_empty() && !branch.is_empty() {
        format!("{pr_ref} ({branch})")
    } else if !pr_ref.is_empty() {
        pr_ref.to_string()
    } else if !branch.is_empty() && mission.attached_is_detached {
        format!("detached HEAD {branch}")
    } else if !branch.is_empty() {
        match base {
            Some(base) if base != branch => format!("branch {branch} -> {base}"),
            _ => format!("branch {branch}"),
        }
    } else {
        nonempty(&mission.title).unwrap_or("this task").to_string()
    };

    let mut tags = Vec::new();
    if mission.is_follow_up_pass() {
        tags.push("Follow-up".to_string());
    }
    if let Some(worktree) = &mission.worktree_path {
        tags.push(format!("Worktree: {}", worktree.display()));
    } else if let Some(path) = &mission.attached_repo_path {
        tags.push(format!("Repo: {}", path.display()));
    }
    if let Some(playbook) = playbook.filter(|playbook| !playbook.name.trim().is_empty()) {
        tags.push(format!("Playbook: {}", playbook.name.trim()));
    }
    if mission.plan_before_editing {
        tags.push("Plan first".to_string());
    }
    if mission.fresh_review {
        tags.push("Fresh review".to_string());
    }
    if !active_chips.is_empty() {
        tags.push(format!(
            "Focus: {}",
            active_chips
                .iter()
                .map(|chip| chip.label.trim_start_matches('+').trim())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let requirements = mission
        .extra_checks
        .iter()
        .filter(|check| !check.trim().is_empty())
        .count();
    if requirements > 0 {
        if mission.is_follow_up_pass() || mission.active_carried_check_count() > 0 {
            tags.push(format!("New: {requirements}"));
        } else {
            tags.push(format!("Requirements: {requirements}"));
        }
    }
    let carried = mission.active_carried_check_count();
    if carried > 0 {
        tags.push(format!("Carried: {carried}"));
    }
    let non_goals = mission
        .non_goals
        .iter()
        .filter(|goal| !goal.trim().is_empty())
        .count();
    if non_goals > 0 {
        tags.push(format!("Non-goals: {non_goals}"));
    }

    let tag_clause = if tags.is_empty() {
        String::new()
    } else {
        format!(" [{}]", tags.join(" | "))
    };
    let auto_detect_hint = if pr_ref.is_empty()
        && branch.is_empty()
        && repo.is_none()
        && !mission.has_attached_local_repo()
    {
        " Auto-detect the repository, branch, and relevant changes from this workspace."
    } else {
        ""
    };
    let raw = format!(
        "Read {} for {} in {}.{auto_detect_hint}{tag_clause}",
        mission_file_path.display(),
        target_desc,
        repo_label,
    );
    substitute_vars(&raw, mission, repo)
}

fn nonempty(value: &str) -> Option<&str> {
    let value = value.trim();
    (!value.is_empty()).then_some(value)
}
