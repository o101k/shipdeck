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
        .map(|name| format!(" in {name}"))
        .unwrap_or_default();

    let pr_ref = mission.pr_ref.trim();
    let branch = mission.branch.trim();
    let base = nonempty(&mission.base_branch)
        .or_else(|| repo.and_then(|profile| nonempty(&profile.default_base_branch)));
    let target = if !pr_ref.is_empty() && !branch.is_empty() {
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
        String::new()
    };

    let mut tags = Vec::new();
    if !target.is_empty() {
        tags.push(target);
    }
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
    let tag_clause = if tags.is_empty() {
        String::new()
    } else {
        format!(" [{}]", tags.join(" | "))
    };
    let raw = format!(
        "Read `{}` for “{}”{repo_label}. Follow the brief and report what you verified.{tag_clause}",
        mission_file_path.display(),
        nonempty(&mission.title).unwrap_or("Untitled Task"),
    );
    substitute_vars(&raw, mission, repo)
}

fn nonempty(value: &str) -> Option<&str> {
    let value = value.trim();
    (!value.is_empty()).then_some(value)
}
