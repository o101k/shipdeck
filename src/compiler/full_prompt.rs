use std::path::Path;

use crate::model::{DispatchStyle, FocusChip, Mission, OrchestrationTemplate, RepoProfile};

use super::substitute_vars;

/// Renders the standalone copy-pasteable Full Prompt (for web/desktop agents without filesystem access).
pub fn render_full_prompt(
    mission: &Mission,
    repo: Option<&RepoProfile>,
    template: Option<&OrchestrationTemplate>,
    active_chips: &[&FocusChip],
    mission_md: &str,
    mission_file_path: &Path,
) -> String {
    let mut out = String::with_capacity(mission_md.len() + 512);

    let style_preamble = match mission.dispatch_style {
        DispatchStyle::Concise => {
            "OPERATING MODE: CONCISE — Deliver a tight, scannable verdict with zero filler."
        }
        DispatchStyle::StrictVerifier => {
            "OPERATING MODE: STRICT VERIFIER — Never claim a check passed without executing it and citing exact output + file:line anchors."
        }
        DispatchStyle::AutoFixAndVerify => {
            "OPERATING MODE: AUTO-FIX & VERIFY — Fix low-risk defects directly, add regression coverage, and re-run verifier gates until green."
        }
    };

    out.push_str("# SQUADDECK ORCHESTRATION DISPATCH\n\n");
    out.push_str(style_preamble);
    out.push_str("\n\n");

    if let Some(tpl) = template {
        out.push_str(&format!(
            "You are the Lead Orchestrator running **{}**. Coordinate all active subagent waves in order and enforce the Final Output Contract.\n\n",
            tpl.name
        ));
    }

    if !active_chips.is_empty() {
        let labels: Vec<&str> = active_chips.iter().map(|c| c.label.as_str()).collect();
        out.push_str(&format!("Active Focus Chips: {}\n\n", labels.join(" | ")));
    }

    out.push_str(&format!(
        "_Reference file (if local filesystem available): `{}`_\n\n---\n\n",
        mission_file_path.display()
    ));

    out.push_str(mission_md);

    substitute_vars(&out, mission, repo)
}
