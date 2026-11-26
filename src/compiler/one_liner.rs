use std::path::Path;

use crate::model::{DispatchStyle, FocusChip, Mission, OrchestrationTemplate, RepoProfile};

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

    let target_desc = if !mission.pr_ref.is_empty() && !mission.branch.is_empty() {
        format!("{} ({})", mission.pr_ref, mission.branch)
    } else if !mission.pr_ref.is_empty() {
        mission.pr_ref.clone()
    } else if !mission.branch.is_empty() {
        format!("branch {}", mission.branch)
    } else if !mission.title.is_empty() {
        mission.title.clone()
    } else {
        "current changes".to_string()
    };

    let squad_name = template
        .map(|t| t.name.as_str())
        .unwrap_or("Default Review Squad");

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

    let mut extras = Vec::new();
    if !active_chips.is_empty() {
        let chip_names: Vec<&str> = active_chips.iter().map(|c| c.label.as_str()).collect();
        extras.push(format!("Focus: {}", chip_names.join(", ")));
    }
    if !mission.extra_checks.is_empty() {
        extras.push(format!("Extra checks: {}", mission.extra_checks.len()));
    }

    let extras_clause = if extras.is_empty() {
        String::new()
    } else {
        format!(" [{}]", extras.join(" | "))
    };

    let raw = format!(
        "Read {} and execute the {} for {} in {}.{extras_clause} {}",
        mission_file_path.display(),
        squad_name,
        target_desc,
        repo_label,
        style_directive
    );

    substitute_vars(&raw, mission, repo)
}
