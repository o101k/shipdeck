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
            "OPERATING MODE: CONCISE — Deliver a tight, scannable summary of results and findings with zero filler."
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
        let squad_label = if tpl.name.trim().is_empty() {
            "your custom agent squad"
        } else {
            tpl.name.trim()
        };
        let lead_preamble = match mission.autonomy {
            AutonomyLevel::Autonomous => format!(
                "You have full autonomy on this mission (inspired by **{squad_label}**). Treat the brief below as context and goals — choose your own subagent strategy, investigation depth, and response format.\n\n"
            ),
            AutonomyLevel::Guided => format!(
                "You are the Lead Orchestrator using **{squad_label}** as a flexible playbook. Use the waves and roles below as a strong starting point, and adapt, skip, or deepen steps wherever your engineering judgment warrants.\n\n"
            ),
            AutonomyLevel::Strict => format!(
                "You are the Lead Orchestrator running **{squad_label}**. Coordinate all active subagent waves in order and enforce the Final Output Contract.\n\n"
            ),
        };
        out.push_str(&lead_preamble);
    }

    if !active_chips.is_empty() {
        let labels: Vec<&str> = active_chips.iter().map(|c| c.label.as_str()).collect();
        out.push_str(&format!("Active Focus Chips: {}\n\n", labels.join(" | ")));
    }

    out.push_str(
        "ORCHESTRATOR & MODEL POLICY: The model currently selected in this chat is the Lead Orchestrator. Honor each subagent's specified model and effort (falling back to the harness's default model if a requested model does not exist), and never assign any subagent a model higher than the model selected in this chat.\n\n",
    );

    out.push_str(&format!(
        "_Reference file (if local filesystem available): `{}`_\n\n---\n\n",
        mission_file_path.display()
    ));

    out.push_str(mission_md);

    substitute_vars(&out, mission, repo)
}
