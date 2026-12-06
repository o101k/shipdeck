use std::collections::BTreeMap;

use crate::model::{
    AutonomyLevel, DispatchStyle, FocusChip, Mission, OrchestrationTemplate, RepoProfile,
    StageKind, SubagentStep,
};

use super::substitute_vars;

/// Renders the self-contained Mission Markdown brief written to `<missions_dir>/<slug>.md`.
pub fn render_mission_markdown(
    mission: &Mission,
    repo: Option<&RepoProfile>,
    template: Option<&OrchestrationTemplate>,
    active_chips: &[&FocusChip],
) -> String {
    let mut out = String::with_capacity(4096);

    let title = if !mission.title.trim().is_empty() {
        mission.title.trim().to_string()
    } else {
        match (
            template.map(|t| t.name.trim()).filter(|s| !s.is_empty()),
            repo.map(|r| r.name.trim()).filter(|s| !s.is_empty()),
        ) {
            (Some(t), Some(r)) => format!("{t} — {r}"),
            (Some(t), None) => t.to_string(),
            (None, Some(r)) => format!("{r} Mission"),
            (None, None) => "Agent Mission".to_string(),
        }
    };

    out.push_str(&format!("# SquadDeck Mission: {title}\n\n"));

    // Top orchestration, autonomy, and dispatch style directive
    out.push_str("## Orchestrator Directive\n\n");
    let autonomy_guidance = match mission.autonomy {
        AutonomyLevel::Autonomous => {
            "High Autonomy — Treat this brief as goals and helpful repo context, not rigid rules. Choose your own subagent strategy (or work directly if simpler), explore beyond listed paths if something looks off, and structure your response however is clearest."
        }
        AutonomyLevel::Guided => {
            "Guided Playbook (Default) — Use this squad and repo context as a strong starting point, not a straitjacket. Feel free to adapt subagent waves, skip redundant steps, or spawn extra investigation when the task warrants it."
        }
        AutonomyLevel::Strict => {
            "Strict Enforcement — Execute waves in order, respect edit permissions and guardrails, and satisfy the Final Output Contract."
        }
    };
    out.push_str(&format!("- **Autonomy Guidance:** {autonomy_guidance}\n"));
    out.push_str(&format!(
        "- **Dispatch Style:** `{}` — {}\n",
        mission.dispatch_style.label(),
        mission.dispatch_style.description()
    ));

    out.push_str(
        "- **Orchestrator & Model Policy:** The model currently selected in this chat is the Lead Orchestrator. For each subagent, use its specified model and effort where listed (falling back to the harness's default model if a requested model does not exist or is unavailable), and never assign any subagent a model higher than the model selected in this chat.\n",
    );

    if let Some(tpl) = template {
        let directive = substitute_vars(&tpl.orchestrator_system_directive, mission, repo);
        if !directive.trim().is_empty() {
            out.push_str(&format!("- **Squad Directive:** {directive}\n"));
        }
        if !tpl.name.trim().is_empty() {
            out.push_str(&format!("- **Squad Template:** {} ({})\n", tpl.name, tpl.category));
        }
    }
    out.push('\n');

    // Workspace Mission Brief
    out.push_str("## Mission Brief\n\n");
    let pr_ref = mission.pr_ref.trim();
    let branch = mission.branch.trim();
    if pr_ref.is_empty() && branch.is_empty() {
        out.push_str("- **Workspace:** Auto-detect the current branch, repository state, and any relevant changes or PR context directly from the active workspace.\n");
    }
    if !pr_ref.is_empty() {
        out.push_str(&format!("- **PR Reference:** `{pr_ref}`\n"));
    }
    if !branch.is_empty() {
        let base = if !mission.base_branch.trim().is_empty() {
            Some(mission.base_branch.trim())
        } else {
            repo.map(|r| r.default_base_branch.trim())
                .filter(|s| !s.is_empty())
        };
        if let Some(base) = base {
            out.push_str(&format!("- **Branch:** `{branch}` -> `{base}`\n"));
        } else {
            out.push_str(&format!("- **Branch:** `{branch}`\n"));
        }
    }
    if let Some(wt) = &mission.worktree_path {
        out.push_str(&format!(
            "- **Worktree Path:** `{}` _(git worktree — inspect files and run commands here; do not `git checkout` this branch in the main repo)_\n",
            wt.display()
        ));
    }
    if !mission.notes.trim().is_empty() {
        out.push_str(&format!(
            "- **Context Notes:** {}\n",
            substitute_vars(mission.notes.trim(), mission, repo)
        ));
    }
    out.push('\n');

    // Extra Checks (heading & framing tailored to autonomy)
    if !mission.extra_checks.is_empty() {
        let checks_heading = match mission.autonomy {
            AutonomyLevel::Autonomous => "### Mission Goals & Checks",
            AutonomyLevel::Guided => "### Requirements & Checks",
            AutonomyLevel::Strict => "### Requirements & Checks (Mandatory)",
        };
        out.push_str(checks_heading);
        out.push_str("\n\n");
        for (idx, check) in mission.extra_checks.iter().enumerate() {
            let resolved = substitute_vars(check.trim(), mission, repo);
            out.push_str(&format!(
                "{}. [ ] {}\n",
                idx + 1,
                format_checklist_item_body(&resolved, "   ")
            ));
        }
        out.push('\n');
    }

    // Active Focus Chips
    if !active_chips.is_empty() {
        let chips_heading = match mission.autonomy {
            AutonomyLevel::Autonomous => "### Suggested Focus Angles",
            AutonomyLevel::Guided | AutonomyLevel::Strict => "### Active Focus Chips",
        };
        out.push_str(chips_heading);
        out.push_str("\n\n");
        for chip in active_chips {
            let role_note = chip
                .target_role_hint
                .as_deref()
                .map(|r| format!(" _(Route to: {r})_"))
                .unwrap_or_default();
            out.push_str(&format!(
                "- **{}**{}: {}\n",
                chip.label,
                role_note,
                substitute_vars(&chip.prompt_injection, mission, repo)
            ));
        }
        out.push('\n');
    }

    // Repository Context
    if let Some(r) = repo {
        if !r.name.trim().is_empty() {
            out.push_str(&format!("## Repository Context: `{}`\n\n", r.name.trim()));
        } else {
            out.push_str("## Repository Context\n\n");
        }
        if let Some(wt) = &mission.worktree_path {
            out.push_str(&format!(
                "- **Working Directory (Worktree):** `{}`\n",
                wt.display()
            ));
            if let Some(local) = &r.local_path
                && local != wt
            {
                out.push_str(&format!("- **Main Repo Path:** `{}`\n", local.display()));
            }
        } else if let Some(local) = &r.local_path {
            out.push_str(&format!("- **Local Path:** `{}`\n", local.display()));
        }
        if !r.remote_url.is_empty() {
            out.push_str(&format!("- **Remote:** {}\n", r.remote_url));
        }
        if !r.tech_stack.is_empty() {
            out.push_str(&format!("- **Tech Stack:** {}\n", r.tech_stack.join(", ")));
        }
        if !r.conventions.trim().is_empty() {
            out.push_str(&format!(
                "- **Conventions:**{}\n",
                format_labeled_value(r.conventions.trim(), "  ")
            ));
        }
        if !r.architecture_notes.trim().is_empty() {
            out.push_str(&format!(
                "- **Architecture:**{}\n",
                format_labeled_value(r.architecture_notes.trim(), "  ")
            ));
        }
        if !r.sensitive_paths.is_empty() {
            out.push_str(&format!(
                "- **Sensitive Paths:** {}\n",
                r.sensitive_paths
                    .iter()
                    .map(|p| format!("`{p}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        out.push_str("\n### Verification Guidance\n\n");
        if !r.verification_notes.trim().is_empty() {
            let notes = r.verification_notes.trim();
            if is_rich_block(notes) {
                out.push_str(&format!(
                    "{notes}\n\n- _Figure out the exact commands from the repository's config, scripts, or CI setup._\n"
                ));
            } else {
                out.push_str(&format!(
                    "- {notes}\n- _Figure out the exact commands from the repository's config, scripts, or CI setup._\n"
                ));
            }
        } else if !r.commands.test.trim().is_empty()
            || !r.commands.lint.trim().is_empty()
            || !r.commands.typecheck.trim().is_empty()
            || !r.commands.build.trim().is_empty()
        {
            if !r.commands.test.trim().is_empty() {
                out.push_str(&format!("- **Test:** `{}`\n", r.commands.test.trim()));
            }
            if !r.commands.lint.trim().is_empty() {
                out.push_str(&format!("- **Lint:** `{}`\n", r.commands.lint.trim()));
            }
            if !r.commands.typecheck.trim().is_empty() {
                out.push_str(&format!("- **Typecheck:** `{}`\n", r.commands.typecheck.trim()));
            }
            if !r.commands.build.trim().is_empty() {
                out.push_str(&format!("- **Build:** `{}`\n", r.commands.build.trim()));
            }
        } else {
            out.push_str("- Auto-detect and run the repository's standard verification checks (tests, lint, typecheck, build as applicable).\n");
        }
        out.push('\n');
    }

    // Squad / Execution Waves (tailored by AutonomyLevel, always filtering disabled_step_ids)
    if let Some(tpl) = template {
        let mut waves: BTreeMap<u8, Vec<&SubagentStep>> = BTreeMap::new();
        for step in &tpl.steps {
            waves.entry(step.wave).or_default().push(step);
        }

        if mission.autonomy == AutonomyLevel::Autonomous {
            if !waves.is_empty() {
                out.push_str("## Suggested Specialist Angles (Adapt Freely)\n\n");
                for all_steps in waves.values() {
                    for step in all_steps
                        .iter()
                        .filter(|s| !mission.disabled_step_ids.contains(&s.id))
                    {
                        let step_name = if step.name.trim().is_empty() {
                            "Agent"
                        } else {
                            step.name.trim()
                        };
                        let role_part = if step.role.trim().is_empty() {
                            String::new()
                        } else {
                            format!(" (`{}`)", step.role.trim())
                        };
                        let resolved_obj = substitute_vars(&step.objective, mission, repo);
                        let obj_trimmed = resolved_obj.trim();
                        if obj_trimmed.is_empty() {
                            out.push_str(&format!("- **{step_name}**{role_part}\n"));
                        } else {
                            out.push_str(&format!("- **{step_name}**{role_part}: {obj_trimmed}\n"));
                        }
                        let (step_model, step_effort) =
                            super::resolved_step_model_and_effort(mission, tpl.id, step, repo);
                        match (&step_model, &step_effort) {
                            (Some(model), Some(eff)) => {
                                out.push_str(&format!(
                                    "  - **Model & Effort:** `{model}` (effort: `{eff}`) _(fall back to the harness's default model if unavailable; never higher than the model selected in this chat)_\n"
                                ));
                            }
                            (Some(model), None) => {
                                out.push_str(&format!(
                                    "  - **Model:** `{model}` _(fall back to the harness's default model if unavailable; never higher than the model selected in this chat)_\n"
                                ));
                            }
                            (None, Some(eff)) => {
                                out.push_str(&format!(
                                    "  - **Effort:** `{eff}` _(use the harness's default model; never higher than the model selected in this chat)_\n"
                                ));
                            }
                            (None, None) => {}
                        }
                        if let Some(step_custom) =
                            mission.step_custom_instructions(tpl.id, step.id)
                        {
                            let resolved = substitute_vars(step_custom, mission, repo);
                            out.push_str(&format!(
                                "  - **Mission-Specific Focus:**{}\n",
                                format_labeled_value(resolved.trim(), "    ")
                            ));
                        }
                    }
                }
                out.push('\n');
            }
        } else {
            if !waves.is_empty() {
                out.push_str("## Execution Waves\n\n");

                let last_wave_num = waves.keys().copied().max();
                let has_verifier_step = tpl
                    .steps
                    .iter()
                    .filter(|s| !mission.disabled_step_ids.contains(&s.id))
                    .any(|s| s.stage_kind == StageKind::VerifierLoop);

                for (wave_num, all_steps) in &waves {
                    let active_steps: Vec<&&SubagentStep> = all_steps
                        .iter()
                        .filter(|s| !mission.disabled_step_ids.contains(&s.id))
                        .collect();
                    let muted_count = all_steps.len().saturating_sub(active_steps.len());

                    if active_steps.is_empty() {
                        out.push_str(&format!(
                            "### Wave {wave_num} — _(Skipped: all {muted_count} step(s) muted for this mission)_\n\n"
                        ));
                        continue;
                    }

                    let wave_kind = active_steps[0].stage_kind;
                    let muted_note = if muted_count > 0 {
                        format!(" ({muted_count} muted)")
                    } else {
                        String::new()
                    };
                    out.push_str(&format!(
                        "### Wave {wave_num} — [{}]{muted_note}\n\n",
                        wave_kind.short_badge()
                    ));

                    for step in active_steps {
                        let edit_perm = match (step.can_edit_files, mission.dispatch_style) {
                            (true, _) => "Edit Allowed",
                            (false, DispatchStyle::AutoFixAndVerify) => {
                                "Read-Only Scout (or Auto-Fix if safe & scoped)"
                            }
                            (false, _) => "Read-Only",
                        };
                        let step_name = if step.name.trim().is_empty() {
                            "Agent"
                        } else {
                            step.name.trim()
                        };
                        let max_passes = step.max_iterations.max(1);
                        if step.role.trim().is_empty() {
                            out.push_str(&format!(
                                "#### {step_name} ({edit_perm} | max {max_passes} pass(es))\n\n"
                            ));
                        } else {
                            out.push_str(&format!(
                                "#### {step_name} (`{}` | {edit_perm} | max {max_passes} pass(es))\n\n",
                                step.role.trim()
                            ));
                        }
                        let (step_model, step_effort) =
                            super::resolved_step_model_and_effort(mission, tpl.id, step, repo);
                        if let Some(model) = &step_model {
                            out.push_str(&format!(
                                "- **Model:** `{model}` _(if it does not exist or is unavailable in your harness, fall back to the harness's default model; never higher than the model selected in this chat)_\n"
                            ));
                        } else {
                            out.push_str(&format!(
                                "- **Model Hint:** `{}` _(use the harness's default model; never higher than the model selected in this chat)_\n",
                                step.model_hint.directive_hint()
                            ));
                        }
                        if let Some(eff) = &step_effort {
                            out.push_str(&format!(
                                "- **Effort:** `{eff}` _(apply this effort/reasoning level, or the closest equivalent supported by your harness)_\n"
                            ));
                        }
                        let resolved_objective = substitute_vars(&step.objective, mission, repo);
                        if !resolved_objective.trim().is_empty() {
                            out.push_str(&format!(
                                "- **Objective:**{}\n",
                                format_labeled_value(resolved_objective.trim(), "  ")
                            ));
                        }
                        if let Some(step_custom) =
                            mission.step_custom_instructions(tpl.id, step.id)
                        {
                            let resolved = substitute_vars(step_custom, mission, repo);
                            out.push_str(&format!(
                                "- **Mission-Specific Instructions:**{}\n",
                                format_labeled_value(resolved.trim(), "  ")
                            ));
                        }
                        let resolved_contract =
                            substitute_vars(&step.output_contract, mission, repo);
                        if !resolved_contract.trim().is_empty() {
                            out.push_str(&format!(
                                "- **Output Contract:**{}\n",
                                format_labeled_value(resolved_contract.trim(), "  ")
                            ));
                        }
                        if !step.guardrails.trim().is_empty() {
                            out.push_str(&format!(
                                "- **Guardrails:**{}\n",
                                format_labeled_value(
                                    substitute_vars(&step.guardrails, mission, repo).trim(),
                                    "  "
                                )
                            ));
                        }

                        // Inject extra_checks into VerifierLoop steps (or the final wave if no explicit VerifierLoop exists)
                        let is_final_verifier_target = step.stage_kind == StageKind::VerifierLoop
                            || (!has_verifier_step && Some(*wave_num) == last_wave_num);
                        if is_final_verifier_target && !mission.extra_checks.is_empty() {
                            let verifier_checks_label = match mission.autonomy {
                                AutonomyLevel::Guided | AutonomyLevel::Autonomous => {
                                    "Requirements & Checks to Verify"
                                }
                                AutonomyLevel::Strict => {
                                    "Mandatory Requirements & Checks to Verify"
                                }
                            };
                            out.push_str(&format!("- **{verifier_checks_label}:**\n"));
                            for check in &mission.extra_checks {
                                let resolved = substitute_vars(check.trim(), mission, repo);
                                out.push_str(&format!(
                                    "  - [ ] {}\n",
                                    format_checklist_item_body(&resolved, "    ")
                                ));
                            }
                        }
                        out.push('\n');
                    }
                }
            }

            if !tpl.final_output_contract.trim().is_empty() {
                out.push_str("## Final Output Contract\n\n");
                out.push_str(&substitute_vars(
                    tpl.final_output_contract.trim(),
                    mission,
                    repo,
                ));
                out.push('\n');
            }
        }
    }

    out
}

fn is_rich_block(trimmed: &str) -> bool {
    if trimmed.contains('\n') {
        return true;
    }
    trimmed.starts_with("- ")
        || trimmed.starts_with("* ")
        || trimmed.starts_with('#')
        || trimmed.starts_with("> ")
        || trimmed.starts_with("```")
        || starts_with_numbered_item(trimmed)
}

fn starts_with_numbered_item(s: &str) -> bool {
    let digits = s.bytes().take_while(u8::is_ascii_digit).count();
    digits > 0 && s.as_bytes().get(digits) == Some(&b'.') && s.as_bytes().get(digits + 1) == Some(&b' ')
}

fn format_labeled_value(trimmed: &str, indent: &str) -> String {
    if is_rich_block(trimmed) {
        let mut out = String::from("\n");
        for (idx, line) in trimmed.lines().enumerate() {
            if idx > 0 {
                out.push('\n');
            }
            if !line.is_empty() {
                out.push_str(indent);
                out.push_str(line);
            }
        }
        out
    } else {
        format!(" {trimmed}")
    }
}

fn format_checklist_item_body(trimmed: &str, continuation_indent: &str) -> String {
    if !trimmed.contains('\n') {
        return trimmed.to_string();
    }
    let mut lines = trimmed.lines();
    let first = lines.next().unwrap_or_default();
    let mut out = first.to_string();
    for line in lines {
        out.push('\n');
        if !line.is_empty() {
            out.push_str(continuation_indent);
            out.push_str(line);
        }
    }
    out
}
