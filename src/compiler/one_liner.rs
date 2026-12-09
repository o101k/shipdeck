use std::path::Path;

use crate::model::{
    AutonomyLevel, DispatchStyle, FocusChip, Mission, OrchestrationTemplate, RepoProfile,
};

use super::substitute_vars;

/// Generates a compact, copy-ready One-Liner prompt referencing the compiled mission `.md` file.
pub fn render_one_liner(
    mission: &Mission,
    repo: Option<&RepoProfile>,
    template: Option<&OrchestrationTemplate>,
    active_chips: &[&FocusChip],
    mission_file_path: &Path,
) -> String {
    let repo_label = repo
        .and_then(|r| {
            if !r.name.trim().is_empty() {
                Some(r.name.trim())
            } else if !r.slug.trim().is_empty() {
                Some(r.slug.trim())
            } else {
                None
            }
        })
        .or_else(|| mission.attached_repo_display_name())
        .unwrap_or("target repo");

    let pr_ref = mission.pr_ref.trim();
    let branch = mission.branch.trim();
    let base_branch = if !mission.base_branch.trim().is_empty() {
        Some(mission.base_branch.trim())
    } else {
        repo.map(|r| r.default_base_branch.trim())
            .filter(|s| !s.is_empty())
    };
    let title = mission.title.trim();
    let target_desc = if !pr_ref.is_empty() && !branch.is_empty() {
        format!("{pr_ref} ({branch})")
    } else if !pr_ref.is_empty() {
        pr_ref.to_string()
    } else if !branch.is_empty() {
        if mission.attached_is_detached {
            format!("detached HEAD {branch}")
        } else if let Some(base) = base_branch
            && base != branch
        {
            format!("branch {branch} -> {base}")
        } else {
            format!("branch {branch}")
        }
    } else if !title.is_empty() {
        title.to_string()
    } else {
        "this task".to_string()
    };

    let auto_detect_hint =
        if pr_ref.is_empty() && branch.is_empty() && !mission.has_attached_local_repo() {
            " Auto-detect the active branch, repository context, and any relevant changes from this workspace."
        } else {
            ""
        };

    let squad_name = template.map(|t| t.name.trim()).filter(|s| !s.is_empty());

    let pass_num = mission.effective_pass_number();
    let is_follow_up = mission.is_follow_up_pass();
    let active_carried_count = mission.active_carried_check_count();

    let mut extras = Vec::new();
    if is_follow_up {
        extras.push(format!("Pass {pass_num} (Follow-up)"));
    }
    if let Some(wt) = &mission.worktree_path {
        extras.push(format!("Worktree: {}", wt.display()));
    } else if let Some(local) = &mission.attached_repo_path {
        extras.push(format!("Repo: {}", local.display()));
    }
    if mission.plan_before_editing {
        extras.push("Plan first".to_string());
    }
    if !active_chips.is_empty() {
        let chip_names: Vec<&str> = active_chips.iter().map(|c| c.label.as_str()).collect();
        extras.push(format!("Focus: {}", chip_names.join(", ")));
    }
    if !mission.extra_checks.is_empty() {
        if is_follow_up || active_carried_count > 0 {
            extras.push(format!("New: {}", mission.extra_checks.len()));
        } else {
            extras.push(format!("Requirements: {}", mission.extra_checks.len()));
        }
    }
    if active_carried_count > 0 {
        extras.push(format!("From prior pass: {active_carried_count}"));
    }
    if !mission.non_goals.is_empty() {
        extras.push(format!("Non-goals: {}", mission.non_goals.len()));
    }
    if let Some(tpl) = template {
        let custom_steps = mission.customized_step_count(tpl);
        if custom_steps > 0 {
            extras.push(format!("Custom agents: {custom_steps}"));
        }
    }

    let extras_clause = if extras.is_empty() {
        String::new()
    } else {
        format!(" [{}]", extras.join(" | "))
    };

    let has_active_steps = template.is_some_and(|tpl| {
        tpl.steps
            .iter()
            .any(|s| !mission.disabled_step_ids.contains(&s.id))
    });
    let orchestrator_rule = if has_active_steps {
        " Act as the orchestrator using the model selected in this chat if delegating, following the brief's model policy."
    } else {
        ""
    };

    let style_cue = match mission.dispatch_style {
        DispatchStyle::Concise => "Keep the response concise and high-signal.",
        DispatchStyle::StrictVerifier => {
            "Cite relevant command outputs and file:line references for claims."
        }
        DispatchStyle::AutoFixAndVerify => {
            "Fix safe issues directly and run the relevant verification checks on the finished changes."
        }
    };

    let raw = match mission.autonomy {
        AutonomyLevel::Autonomous => {
            let pass_prefix = if is_follow_up {
                format!("Pass {pass_num} ")
            } else {
                String::new()
            };
            format!(
                "Read {} for {pass_prefix}goals and context on {} in {}.{auto_detect_hint}{extras_clause} Work directly or delegate only where isolated context helps, and verify the finished result.{orchestrator_rule} {style_cue}",
                mission_file_path.display(),
                target_desc,
                repo_label,
            )
        }
        AutonomyLevel::Guided => {
            let squad_clause = squad_name.map(|n| format!(" ({n})")).unwrap_or_default();
            let pass_prefix = if is_follow_up {
                format!("Pass {pass_num} of ")
            } else {
                String::new()
            };
            format!(
                "Read {} for {pass_prefix}{} in {}{squad_clause}.{auto_detect_hint} Follow the goals and repo context; work directly when simpler or delegate where isolated context helps.{extras_clause}{orchestrator_rule} {style_cue}",
                mission_file_path.display(),
                target_desc,
                repo_label,
            )
        }
        AutonomyLevel::Strict => {
            let plan_label = squad_name.unwrap_or("mission plan");
            let pass_prefix = if is_follow_up {
                format!("Pass {pass_num} of the ")
            } else {
                "the ".to_string()
            };
            format!(
                "Read {} and follow {pass_prefix}{} for {} in {}.{auto_detect_hint}{extras_clause}{orchestrator_rule} {style_cue}",
                mission_file_path.display(),
                plan_label,
                target_desc,
                repo_label,
            )
        }
    };

    substitute_vars(&raw, mission, repo)
}
