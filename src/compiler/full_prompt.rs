use std::path::Path;

use crate::model::{
    AutonomyLevel, DispatchStyle, FocusChip, Mission, OrchestrationTemplate, RepoProfile,
};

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
        let lead_preamble = match mission.autonomy {
            AutonomyLevel::Autonomous => format!(
                "You have full autonomy on this mission (inspired by **{}**). Treat the brief below as context and goals — choose your own subagent strategy, investigation depth, and response format.\n\n",
                tpl.name
            ),
            AutonomyLevel::Guided => format!(
                "You are the Lead Orchestrator using **{}** as a flexible playbook. Use the waves and roles below as a strong starting point, and adapt, skip, or deepen steps wherever your engineering judgment warrants.\n\n",
                tpl.name
            ),
            AutonomyLevel::Strict => format!(
                "You are the Lead Orchestrator running **{}**. Coordinate all active subagent waves in order and enforce the Final Output Contract.\n\n",
                tpl.name
            ),
        };
        out.push_str(&lead_preamble);
    }

    if !active_chips.is_empty() {
        let labels: Vec<&str> = active_chips.iter().map(|c| c.label.as_str()).collect();
        out.push_str(&format!("Active Focus Chips: {}\n\n", labels.join(" | ")));
    }

    let (model_name, effort) = super::resolved_template_model_and_effort(template, mission, repo);
    match (&model_name, &effort) {
        (Some(model), Some(eff)) => {
            out.push_str(&format!(
                "Preferred Model: `{model}` (fall back to the harness's default model if unavailable) | Effort: `{eff}`\n\n"
            ));
        }
        (Some(model), None) => {
            out.push_str(&format!(
                "Preferred Model: `{model}` (fall back to the harness's default model if unavailable)\n\n"
            ));
        }
        (None, Some(eff)) => {
            out.push_str(&format!(
                "Preferred Model: Harness default | Effort: `{eff}`\n\n"
            ));
        }
        (None, None) => {}
    }

    out.push_str(&format!(
        "_Reference file (if local filesystem available): `{}`_\n\n---\n\n",
        mission_file_path.display()
    ));

    out.push_str(mission_md);

    substitute_vars(&out, mission, repo)
}
