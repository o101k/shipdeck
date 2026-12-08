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

    let mut extras = Vec::new();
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
        extras.push(format!("Requirements: {}", mission.extra_checks.len()));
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

    let orchestrator_rule = " Act as the orchestrator using the model selected in this chat and follow the mission brief's model/escalation policy.";

    let raw = match mission.autonomy {
        AutonomyLevel::Autonomous => {
            let light_style_cue = match mission.dispatch_style {
                DispatchStyle::Concise => "Keep the write-up crisp and high-signal.",
                DispatchStyle::StrictVerifier => {
                    "Cite exact command outputs and file:line anchors for claims."
                }
                DispatchStyle::AutoFixAndVerify => {
                    "Fix safe issues directly and verify your changes."
                }
            };
            format!(
                "Use {} as context & goals for {} in {}.{auto_detect_hint}{extras_clause} Decide your own subagent split, depth, and approach — focus on high-impact execution and verification.{orchestrator_rule} {}",
                mission_file_path.display(),
                target_desc,
                repo_label,
                light_style_cue
            )
        }
        AutonomyLevel::Guided => {
            let style_directive = match mission.dispatch_style {
                DispatchStyle::Concise => {
                    "Keep output crisp and high-signal (TL;DR + key results/findings + verification summary)."
                }
                DispatchStyle::StrictVerifier => {
                    "Strict Verifier mode: zero unverified claims; cite exact command outputs and file:line proof."
                }
                DispatchStyle::AutoFixAndVerify => {
                    "Auto-Fix & Verify mode: patch safe issues directly and re-run verifier gates until green."
                }
            };
            let squad_clause = squad_name.map(|n| format!(" ({n})")).unwrap_or_default();
            format!(
                "Read {} as a playbook for {} in {}{squad_clause}.{auto_detect_hint} Follow repo context & requirements, and adapt the subagent plan wherever your judgment sees a better path.{extras_clause}{orchestrator_rule} {}",
                mission_file_path.display(),
                target_desc,
                repo_label,
                style_directive
            )
        }
        AutonomyLevel::Strict => {
            let style_directive = match mission.dispatch_style {
                DispatchStyle::Concise => {
                    "Keep output crisp and high-signal (TL;DR + key results/findings + verification summary)."
                }
                DispatchStyle::StrictVerifier => {
                    "Strict Verifier mode: zero unverified claims; cite exact command outputs and file:line proof."
                }
                DispatchStyle::AutoFixAndVerify => {
                    "Auto-Fix & Verify mode: patch safe issues directly and re-run verifier gates until green."
                }
            };
            let plan_label = squad_name.unwrap_or("mission plan");
            format!(
                "Read {} and execute the {} for {} in {}.{auto_detect_hint}{extras_clause}{orchestrator_rule} {}",
                mission_file_path.display(),
                plan_label,
                target_desc,
                repo_label,
                style_directive
            )
        }
    };

    substitute_vars(&raw, mission, repo)
}
