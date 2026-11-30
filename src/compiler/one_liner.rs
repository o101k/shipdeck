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
        .map(|r| {
            if !r.name.is_empty() {
                r.name.as_str()
            } else {
                r.slug.as_str()
            }
        })
        .unwrap_or("target repo");

    let pr_ref = mission.pr_ref.trim();
    let branch = mission.branch.trim();
    let title = mission.title.trim();
    let target_desc = if !pr_ref.is_empty() && !branch.is_empty() {
        format!("{pr_ref} ({branch})")
    } else if !pr_ref.is_empty() {
        pr_ref.to_string()
    } else if !branch.is_empty() {
        format!("branch {branch}")
    } else if !title.is_empty() {
        title.to_string()
    } else {
        "the current branch/PR changes".to_string()
    };

    let auto_detect_hint = if pr_ref.is_empty() && branch.is_empty() {
        " Auto-detect the active branch, diff, and PR from this workspace."
    } else {
        ""
    };

    let squad_name = template
        .map(|t| t.name.as_str())
        .unwrap_or("Default Review Squad");

    let (model_name, effort) = super::resolved_template_model_and_effort(template, mission, repo);

    let mut extras = Vec::new();
    if let Some(wt) = &mission.worktree_path {
        extras.push(format!("Worktree: {}", wt.display()));
    }
    match (&model_name, &effort) {
        (Some(model), Some(eff)) => extras.push(format!(
            "Model: {model} (fallback to harness default if unavailable), Effort: {eff}"
        )),
        (Some(model), None) => extras.push(format!(
            "Model: {model} (fallback to harness default if unavailable)"
        )),
        (None, Some(eff)) => extras.push(format!("Effort: {eff} (harness default model)")),
        (None, None) => {}
    }
    if !active_chips.is_empty() {
        let chip_names: Vec<&str> = active_chips.iter().map(|c| c.label.as_str()).collect();
        extras.push(format!("Focus: {}", chip_names.join(", ")));
    }
    if !mission.extra_checks.is_empty() {
        extras.push(format!("Extra checks: {}", mission.extra_checks.len()));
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
                "Use {} as context & goals for {} in {}.{auto_detect_hint}{extras_clause} Decide your own subagent split, depth, and approach — focus on real issues and verification. {}",
                mission_file_path.display(),
                target_desc,
                repo_label,
                light_style_cue
            )
        }
        AutonomyLevel::Guided => {
            let style_directive = match mission.dispatch_style {
                DispatchStyle::Concise => {
                    "Keep output crisp and high-signal (TL;DR + ranked blockers + gate table)."
                }
                DispatchStyle::StrictVerifier => {
                    "Strict Verifier mode: zero unverified claims; cite exact command outputs and file:line proof."
                }
                DispatchStyle::AutoFixAndVerify => {
                    "Auto-Fix & Verify mode: patch safe issues directly and re-run verifier gates until green."
                }
            };
            format!(
                "Read {} as a playbook for {} in {} ({}).{auto_detect_hint} Follow repo context & checks, and adapt the subagent plan wherever your judgment sees a better path.{extras_clause} {}",
                mission_file_path.display(),
                target_desc,
                repo_label,
                squad_name,
                style_directive
            )
        }
        AutonomyLevel::Strict => {
            let style_directive = match mission.dispatch_style {
                DispatchStyle::Concise => {
                    "Keep output crisp and high-signal (TL;DR + ranked blockers + gate table)."
                }
                DispatchStyle::StrictVerifier => {
                    "Strict Verifier mode: zero unverified claims; cite exact command outputs and file:line proof."
                }
                DispatchStyle::AutoFixAndVerify => {
                    "Auto-Fix & Verify mode: patch safe issues directly and re-run verifier gates until green."
                }
            };
            format!(
                "Read {} and execute the {} for {} in {}.{auto_detect_hint}{extras_clause} {}",
                mission_file_path.display(),
                squad_name,
                target_desc,
                repo_label,
                style_directive
            )
        }
    };

    substitute_vars(&raw, mission, repo)
}

/// Generates a compact prompt that tells the agent to pull the playbook from the SquadDeck
/// MCP server (`get_mission`) and push its results back (`submit_report`).
pub fn render_mcp_prompt(
    mission: &Mission,
    repo: Option<&RepoProfile>,
    template: Option<&OrchestrationTemplate>,
    active_chips: &[&FocusChip],
) -> String {
    let repo_label = repo
        .map(|r| if !r.name.is_empty() { r.name.as_str() } else { r.slug.as_str() })
        .unwrap_or("target repo");
    let pr_ref = mission.pr_ref.trim();
    let branch = mission.branch.trim();
    let title = mission.title.trim();
    let target_desc = if !pr_ref.is_empty() {
        pr_ref.to_string()
    } else if !branch.is_empty() {
        format!("branch {branch}")
    } else if !title.is_empty() {
        title.to_string()
    } else {
        "the current branch/PR changes".to_string()
    };
    let auto_detect_hint = if pr_ref.is_empty() && branch.is_empty() {
        " Auto-detect the active branch, diff, and PR from this workspace."
    } else {
        ""
    };
    let squad_name = template
        .map(|t| t.name.as_str())
        .unwrap_or("Default Review Squad");
    let worktree_clause = mission
        .worktree_path
        .as_ref()
        .map(|wt| format!(" Worktree: {}.", wt.display()))
        .unwrap_or_default();
    let focus = if active_chips.is_empty() {
        String::new()
    } else {
        let names: Vec<&str> = active_chips.iter().map(|c| c.label.as_str()).collect();
        format!(" Focus: {}.", names.join(", "))
    };
    let (model_name, effort) = super::resolved_template_model_and_effort(template, mission, repo);
    let model_clause = match (&model_name, &effort) {
        (Some(model), Some(eff)) => format!(
            " Model: {model} (fall back to the harness's default model if unavailable); Effort: {eff}."
        ),
        (Some(model), None) => format!(
            " Model: {model} (fall back to the harness's default model if unavailable)."
        ),
        (None, Some(eff)) => format!(" Effort: {eff} (use the harness's default model)."),
        (None, None) => String::new(),
    };
    let how = match mission.autonomy {
        AutonomyLevel::Autonomous => {
            "Treat it as context & goals and decide your own subagent split and depth."
        }
        AutonomyLevel::Guided => {
            "Follow it as a playbook, adapting the subagent plan where your judgment sees a better path."
        }
        AutonomyLevel::Strict => "Execute every wave exactly as written.",
    };

    let raw = format!(
        "Use the `squaddeck` MCP server: call `get_mission` with mission_id \"{}\" to load the {} playbook for {} in {}. {how}{auto_detect_hint}{worktree_clause}{focus}{model_clause} When finished, call `submit_report` with your verdict, summary and findings (mark_done=true once the review is complete).",
        mission.id, squad_name, target_desc, repo_label
    );
    substitute_vars(&raw, mission, repo)
}
