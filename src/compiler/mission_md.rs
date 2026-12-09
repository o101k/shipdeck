use std::collections::BTreeMap;

use crate::model::{
    AutonomyLevel, CarriedCheck, FocusChip, Mission, OrchestrationTemplate, RepoProfile, StageKind,
    SubagentStep,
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
        let effective_repo_name = repo
            .map(|r| r.name.trim())
            .filter(|s| !s.is_empty())
            .or_else(|| mission.attached_repo_display_name());
        match (
            template.map(|t| t.name.trim()).filter(|s| !s.is_empty()),
            effective_repo_name,
        ) {
            (Some(t), Some(r)) => format!("{t} — {r}"),
            (Some(t), None) => t.to_string(),
            (None, Some(r)) => format!("{r} Mission"),
            (None, None) => "Agent Mission".to_string(),
        }
    };

    let pass_num = mission.effective_pass_number();
    let is_follow_up = mission.is_follow_up_pass();
    let active_carried: Vec<&CarriedCheck> = mission
        .carried_checks
        .iter()
        .filter(|c| c.disposition.is_active() && !c.text.trim().is_empty())
        .collect();

    if is_follow_up {
        out.push_str(&format!("# SquadDeck Mission: {title} (Pass {pass_num})\n\n"));
    } else {
        out.push_str(&format!("# SquadDeck Mission: {title}\n\n"));
    }

    // Workspace Mission Brief (goal, scope, and completion criteria first)
    out.push_str("## Mission Brief\n\n");
    if is_follow_up {
        out.push_str(&format!("- **Pass:** Pass {pass_num} (follow-up)\n"));
        if !active_carried.is_empty() {
            out.push_str(&format!(
                "- **Pass Context:** Pass {pass_num} (follow-up pass — not Pass 1). Earlier pass(es) have already been worked on for this mission: inspect the current workspace/branch state first, keep context on what was already covered under _From Previous Passes_, and focus on Pass {pass_num}.\n"
            ));
        } else {
            out.push_str(&format!(
                "- **Pass Context:** Pass {pass_num} (follow-up pass — not Pass 1). Earlier pass(es) have already been worked on for this mission: inspect the current workspace/branch state first and focus on Pass {pass_num}.\n"
            ));
        }
    }
    let pr_ref = mission.pr_ref.trim();
    let branch = mission.branch.trim();
    if pr_ref.is_empty() && branch.is_empty() && !mission.has_attached_local_repo() {
        out.push_str("- **Workspace:** Auto-detect the current branch, repository state, and any relevant changes or PR context directly from the active workspace.\n");
    }
    if !pr_ref.is_empty() {
        out.push_str(&format!("- **PR Reference:** `{pr_ref}`\n"));
    }
    if let Some(wt) = &mission.worktree_path {
        out.push_str(&format!(
            "- **Working Directory (Worktree):** `{}` _(git worktree — inspect files, make edits, and run commands here; do not `git checkout` this branch in the main repo)_\n",
            wt.display()
        ));
        let main_path = mission
            .attached_repo_path
            .as_deref()
            .or_else(|| repo.and_then(|r| r.local_path.as_deref()));
        if let Some(main) = main_path
            && main != wt.as_path()
        {
            out.push_str(&format!("- **Main Repo Path:** `{}`\n", main.display()));
        }
    } else if let Some(local) = &mission.attached_repo_path {
        out.push_str(&format!(
            "- **Working Directory:** `{}` _(local repo checkout — inspect files and run commands directly in this directory)_\n",
            local.display()
        ));
    }
    if !branch.is_empty() {
        let base = if !mission.base_branch.trim().is_empty() {
            Some(mission.base_branch.trim())
        } else {
            repo.map(|r| r.default_base_branch.trim())
                .filter(|s| !s.is_empty())
        };
        if mission.attached_is_detached {
            if let Some(base) = base {
                out.push_str(&format!(
                    "- **HEAD:** `{branch}` _(detached HEAD; base: `{base}`)_\n"
                ));
            } else {
                out.push_str(&format!("- **HEAD:** `{branch}` _(detached HEAD)_\n"));
            }
        } else if let Some(base) = base
            && base != branch
        {
            out.push_str(&format!(
                "- **Branch:** `{branch}` -> `{base}` _(compare against `{base}`, e.g. `git diff {base}...HEAD`)_\n"
            ));
        } else {
            out.push_str(&format!("- **Branch:** `{branch}` _(current branch)_\n"));
        }
    } else if mission.attached_repo_path.is_some() && pr_ref.is_empty() {
        out.push_str("- **Workspace Scope:** Inspect the attached local directory directly (check `git status` / active changes if it is a git repository).\n");
    }
    if !mission.pass_handoff_note.trim().is_empty() {
        let resolved_handoff = substitute_vars(mission.pass_handoff_note.trim(), mission, repo);
        out.push_str(&format!(
            "- **Since Previous Pass:**{}\n",
            format_labeled_value(resolved_handoff.trim(), "  ")
        ));
    }
    if !mission.since_ref.trim().is_empty() {
        let resolved_ref = substitute_vars(mission.since_ref.trim(), mission, repo);
        out.push_str(&format!(
            "- **Incremental Diff Ref:** `{resolved_ref}` _(start with `git diff {resolved_ref}..HEAD` to inspect recent changes first, then check regression impact)_\n"
        ));
    }
    for carried_note in &mission.carried_notes {
        let trimmed = carried_note.text.trim();
        if !trimmed.is_empty() {
            let resolved = substitute_vars(trimmed, mission, repo);
            out.push_str(&format!(
                "- **Previous Pass Context (Pass {}):**{}\n",
                carried_note.from_pass.max(1),
                format_labeled_value(resolved.trim(), "  ")
            ));
        }
    }
    if !mission.notes.trim().is_empty() {
        let notes_label = if is_follow_up && !mission.carried_notes.is_empty() {
            format!("Context Notes (Pass {pass_num})")
        } else {
            "Context Notes".to_string()
        };
        out.push_str(&format!(
            "- **{notes_label}:** {}\n",
            substitute_vars(mission.notes.trim(), mission, repo)
        ));
    }
    out.push('\n');

    // Starting Files / Entrypoints
    let ref_files: Vec<&str> = mission
        .reference_files
        .iter()
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if !ref_files.is_empty() {
        out.push_str("### Starting Files & Entrypoints\n\n");
        for path in ref_files {
            let resolved = substitute_vars(path, mission, repo);
            out.push_str(&format!("- `{resolved}`\n"));
        }
        out.push('\n');
    }

    // Extra Checks (completion criteria emitted once here; no booster labels or verifier duplication)
    let has_pass_context_checks = is_follow_up || !active_carried.is_empty();
    if !mission.extra_checks.is_empty() {
        let checks_heading = if has_pass_context_checks {
            match mission.autonomy {
                AutonomyLevel::Autonomous => {
                    format!("### Mission Goals & Checks (Pass {pass_num})")
                }
                AutonomyLevel::Guided | AutonomyLevel::Strict => {
                    format!("### Requirements & Checks (Pass {pass_num})")
                }
            }
        } else {
            match mission.autonomy {
                AutonomyLevel::Autonomous => "### Mission Goals & Checks".to_string(),
                AutonomyLevel::Guided | AutonomyLevel::Strict => {
                    "### Requirements & Checks".to_string()
                }
            }
        };
        out.push_str(&checks_heading);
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

    if !active_carried.is_empty() {
        out.push_str("### From Previous Passes (Context — Already Covered & Still Applies)\n\n");
        for (idx, item) in active_carried.iter().enumerate() {
            let resolved = substitute_vars(item.text.trim(), mission, repo);
            let body = format!(
                "_(Pass {})_ {}",
                item.from_pass.max(1),
                format_checklist_item_body(&resolved, "   ")
            );
            out.push_str(&format!("{}. [ ] {body}\n", idx + 1));
        }
        out.push('\n');
    }

    // Out of Scope / Non-Goals
    let non_goals: Vec<&str> = mission
        .non_goals
        .iter()
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if !non_goals.is_empty() {
        out.push_str("### Out of Scope / Non-Goals\n\n");
        for ng in non_goals {
            let resolved = substitute_vars(ng, mission, repo);
            out.push_str(&format!("- {resolved}\n"));
        }
        out.push('\n');
    }

    // Active Focus Chips (only emit Route hint when a matching active step exists in the squad)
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
                .filter(|hint| template_has_matching_active_role(template, &mission.disabled_step_ids, hint))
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
        } else if let Some(attached_name) = mission.attached_repo_display_name() {
            out.push_str(&format!("## Repository Context: `{attached_name}`\n\n"));
        } else {
            out.push_str("## Repository Context\n\n");
        }
        if !mission.has_attached_local_repo()
            && let Some(local) = &r.local_path
        {
            out.push_str(&format!("- **Local Path:** `{}`\n", local.display()));
        }
        if !r.remote_url.is_empty() {
            out.push_str(&format!("- **Remote:** {}\n", r.remote_url));
        }
        if !r.tech_stack.is_empty() {
            out.push_str(&format!("- **Tech Stack:** {}\n", r.tech_stack.join(", ")));
        } else if !mission.attached_tech_stack.is_empty() {
            out.push_str(&format!(
                "- **Tech Stack (Detected):** {}\n",
                mission.attached_tech_stack.join(", ")
            ));
        }
        if r.has_agents_md {
            if mission.attached_agents_files.is_empty() {
                out.push_str(
                    "- **Repo Instructions:** Read the repository's `AGENTS.md` / `CLAUDE.md` for full conventions and architecture notes (omitted here to avoid duplication).\n",
                );
            } else {
                out.push_str(&format!(
                    "- **Repo Instructions:** Read {} in the workspace for full conventions and architecture notes (omitted here to avoid duplication).\n",
                    format_inline_code_list(&mission.attached_agents_files)
                ));
            }
        } else {
            if !mission.attached_agents_files.is_empty() {
                out.push_str(&format!(
                    "- **Repo Instructions:** Read {} in the workspace for project rules and conventions.\n",
                    format_inline_code_list(&mission.attached_agents_files)
                ));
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
        }
        if !r.sensitive_paths.is_empty() {
            out.push_str(&format!(
                "- **Sensitive Paths:** {}\n",
                format_inline_code_list(&r.sensitive_paths)
            ));
        }

        if !r.environment_constraints.trim().is_empty() {
            out.push_str("\n### Environment Constraints\n\n");
            let env_notes = r.environment_constraints.trim();
            if is_rich_block(env_notes) {
                out.push_str(&format!("{env_notes}\n"));
            } else {
                out.push_str(&format!("- {env_notes}\n"));
            }
        }

        out.push_str("\n### Verification Guidance\n\n");
        let has_notes = !r.verification_notes.trim().is_empty();
        let has_cmds = !r.commands.test.trim().is_empty()
            || !r.commands.lint.trim().is_empty()
            || !r.commands.typecheck.trim().is_empty()
            || !r.commands.build.trim().is_empty();

        if has_notes {
            let notes = r.verification_notes.trim();
            if is_rich_block(notes) {
                out.push_str(&format!("{notes}\n"));
            } else {
                out.push_str(&format!("- {notes}\n"));
            }
        }
        if has_cmds {
            if has_notes {
                out.push('\n');
            }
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
        }
        if has_notes && !has_cmds {
            out.push_str(
                "- _Figure out the exact commands from the repository's config, scripts, or CI setup._\n",
            );
        } else if !has_notes && !has_cmds {
            if !mission.attached_ci_workflows.is_empty() {
                out.push_str(&format!(
                    "- Run the repository's relevant checks on finished changes (see CI config in {}).\n",
                    format_inline_code_list(&mission.attached_ci_workflows)
                ));
            } else {
                out.push_str("- Run the repository's relevant checks on finished changes (tests, lint, typecheck, or build as applicable).\n");
            }
        }
        out.push('\n');
    } else if mission.has_attached_local_repo()
        && (!mission.attached_tech_stack.is_empty()
            || !mission.attached_agents_files.is_empty()
            || !mission.attached_ci_workflows.is_empty())
    {
        if let Some(attached_name) = mission.attached_repo_display_name() {
            out.push_str(&format!("## Repository Context: `{attached_name}`\n\n"));
        } else {
            out.push_str("## Repository Context\n\n");
        }
        if !mission.attached_tech_stack.is_empty() {
            out.push_str(&format!(
                "- **Tech Stack (Detected):** {}\n",
                mission.attached_tech_stack.join(", ")
            ));
        }
        if !mission.attached_agents_files.is_empty() {
            out.push_str(&format!(
                "- **Repo Instructions:** Read {} in the workspace first for conventions, rules, and architecture notes.\n",
                format_inline_code_list(&mission.attached_agents_files)
            ));
        }
        if !mission.attached_ci_workflows.is_empty() {
            out.push_str(&format!(
                "- **CI Workflows:** {} _(match CI checks when verifying changes)_\n",
                format_inline_code_list(&mission.attached_ci_workflows)
            ));
        }
        out.push('\n');
    }

    // Execution Approach (placed after goals & repo context; only emits rules that apply, with rationale)
    let active_step_count = template
        .map(|tpl| {
            tpl.steps
                .iter()
                .filter(|s| !mission.disabled_step_ids.contains(&s.id))
                .count()
        })
        .unwrap_or(0);

    out.push_str("## Execution Approach\n\n");
    let autonomy_guidance = match mission.autonomy {
        AutonomyLevel::Autonomous => {
            "High Autonomy — Work directly toward the goals and completion criteria above; only delegate to subagents when isolating independent context or parallel edits is clearly worthwhile."
        }
        AutonomyLevel::Guided => {
            "Guided — Work directly in the main loop when simpler; delegate to subagents only when isolating heavy context, parallel edits, or independent final verification adds value. Adapt or skip suggested roles freely."
        }
        AutonomyLevel::Strict => {
            "Strict — Ordered stages and edit boundaries apply for this mission; follow the wave order, edit permissions, guardrails, and output contract below."
        }
    };
    out.push_str(&format!("- **Autonomy:** {autonomy_guidance}\n"));
    out.push_str(&format!(
        "- **Style:** `{}` — {}\n",
        mission.dispatch_style.label(),
        mission.dispatch_style.description()
    ));

    let persistence_rule = if mission.plan_before_editing {
        "Present a concise plan and wait for confirmation before editing files. Otherwise avoid pausing on routine decisions; stop and ask only on real blockers (destructive actions, missing files/credentials, broken tooling, conflicting requirements, or breaking schema/API changes)."
    } else {
        match mission.autonomy {
            AutonomyLevel::Autonomous => {
                "Make reasonable assumptions on routine decisions and work through to final verification; stop and ask only on destructive actions, missing files/credentials, broken tooling, or breaking schema/API changes."
            }
            AutonomyLevel::Guided | AutonomyLevel::Strict => {
                "Avoid pausing on routine choices and work through to final verification; stop and ask only if blocked by missing files/credentials, broken tooling, conflicting requirements, or a needed breaking change."
            }
        }
    };
    out.push_str(&format!("- **Approvals & Persistence:** {persistence_rule}\n"));

    if !mission.resource_budget.trim().is_empty() {
        out.push_str(&format!(
            "- **Time & Resource Budget:** {}\n",
            substitute_vars(mission.resource_budget.trim(), mission, repo)
        ));
    }

    if active_step_count > 0 {
        out.push_str(
            "- **Orchestrator & Model Policy:** The model currently selected in this chat is the Lead Orchestrator. If you delegate to a subagent, use its listed model and effort where specified (fall back to the harness's default model if a requested model does not exist or is unavailable), and never assign any subagent a model higher than the model selected in this chat.\n",
        );
    }
    if active_step_count >= 2 {
        out.push_str(
            "- **Subagent Handoffs:** If you delegate across multiple subagents, keep each slice context-focused and pass concise `file:line`-anchored summaries between them so exploration is not duplicated.\n",
        );
    }
    if let Some(tpl) = template {
        let directive = substitute_vars(&tpl.orchestrator_system_directive, mission, repo);
        if !directive.trim().is_empty() {
            out.push_str(&format!("- **Squad Directive:** {directive}\n"));
        }
        if !tpl.name.trim().is_empty() {
            out.push_str(&format!(
                "- **Squad Template:** {} ({})\n",
                tpl.name, tpl.category
            ));
        }
    }
    out.push('\n');

    // Squad / Execution Waves (tailored by AutonomyLevel, always filtering disabled_step_ids)
    if let Some(tpl) = template {
        let mut waves: BTreeMap<u8, Vec<&SubagentStep>> = BTreeMap::new();
        for step in &tpl.steps {
            waves.entry(step.wave).or_default().push(step);
        }

        if mission.autonomy == AutonomyLevel::Autonomous {
            if active_step_count > 0 {
                out.push_str("## Optional Focus Areas (Delegate Only If Helpful)\n\n");
                out.push_str(
                    "_Handling the work directly in one loop is often faster; only delegate a slice below if isolated context or parallel execution is worthwhile._\n\n",
                );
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
                                    "  - **Model & Effort:** `{model}` · `{eff}`\n"
                                ));
                            }
                            (Some(model), None) => {
                                out.push_str(&format!("  - **Model:** `{model}`\n"));
                            }
                            (None, Some(eff)) => {
                                out.push_str(&format!("  - **Effort:** `{eff}`\n"));
                            }
                            (None, None) => {}
                        }
                        if !step.owned_paths.trim().is_empty() {
                            out.push_str(&format!(
                                "  - **Owned Scope:** `{}`\n",
                                substitute_vars(step.owned_paths.trim(), mission, repo)
                            ));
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
                match mission.autonomy {
                    AutonomyLevel::Guided => {
                        out.push_str("## Suggested Squad (Adapt or Fold Into Main Loop)\n\n");
                        if active_step_count > 0 {
                            out.push_str(
                                "_Delegate only where isolated context, parallel edits, or independent final verification adds value; fold straightforward steps into the main loop rather than spawning a subagent for every role._\n\n",
                            );
                        }
                    }
                    AutonomyLevel::Strict => {
                        out.push_str("## Execution Waves\n\n");
                    }
                    AutonomyLevel::Autonomous => {}
                }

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
                        "### Wave {wave_num} — {}{muted_note}\n\n",
                        wave_kind.label()
                    ));

                    let parallel_writers = active_steps
                        .iter()
                        .filter(|s| s.can_edit_files)
                        .count();
                    if wave_kind == StageKind::Parallel && parallel_writers >= 2 {
                        out.push_str(
                            "> **Parallel Edit Isolation:** Multiple steps here can edit files. If run in parallel, assign disjoint file sets or separate git worktrees so edits never collide.\n\n",
                        );
                    }

                    for step in active_steps {
                        // Preserve strict separation: read-only steps stay read-only regardless of dispatch style.
                        let edit_perm = if step.can_edit_files {
                            if step.use_worktree {
                                "Edit Allowed · Worktree Isolated"
                            } else {
                                "Edit Allowed"
                            }
                        } else {
                            "Read-Only"
                        };
                        let step_name = if step.name.trim().is_empty() {
                            "Agent"
                        } else {
                            step.name.trim()
                        };
                        let max_passes = step.max_iterations.max(1);
                        let show_pass_limit =
                            step.stage_kind == StageKind::VerifierLoop || step.max_iterations > 1;
                        let mut meta_parts: Vec<String> = Vec::with_capacity(3);
                        if !step.role.trim().is_empty() {
                            meta_parts.push(format!("`{}`", step.role.trim()));
                        }
                        meta_parts.push(edit_perm.to_string());
                        if show_pass_limit {
                            meta_parts.push(format!("max {max_passes} pass(es)"));
                        }
                        out.push_str(&format!(
                            "#### {step_name} ({})\n\n",
                            meta_parts.join(" | ")
                        ));

                        let (step_model, step_effort) =
                            super::resolved_step_model_and_effort(mission, tpl.id, step, repo);
                        if let Some(model) = &step_model {
                            out.push_str(&format!("- **Model:** `{model}`\n"));
                        }
                        if let Some(eff) = &step_effort {
                            out.push_str(&format!("- **Effort:** `{eff}`\n"));
                        }
                        if !step.owned_paths.trim().is_empty() {
                            out.push_str(&format!(
                                "- **Owned Scope:** `{}`\n",
                                substitute_vars(step.owned_paths.trim(), mission, repo)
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

                        if step.stage_kind == StageKind::VerifierLoop {
                            out.push_str(&format!(
                                "- **Completion Check:** Run the relevant checks once on the finished work against the criteria above (skip intermediate review loops) and cite the command output. Keep tests and lints intact rather than weakening them to force green. Limit fix-and-recheck retries to {max_passes} pass(es); if still failing, stop and report the root cause and remaining blockers.\n"
                            ));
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

    if mission.include_report_instructions {
        out.push_str("\n## Reporting Back to ShipDeck\n\n");
        out.push_str(
            "When finished — or if blocked by a task or environment issue (such as a missing file, broken tool, or failing credential) — record your structured verdict and findings back into ShipDeck:\n\n",
        );
        out.push_str(&format!(
            "```bash\nshipdeck report --mission {} --agent \"Lead Orchestrator\" --verdict approve \\\n  --summary \"Concise summary of results\" \\\n  --finding \"major|Short title|path/to/file.rs:42|Details\"\n```\n",
            mission.id
        ));
        out.push_str(
            "\n_(Verdicts: `approve`, `request_changes`, `comment`, `blocked`. Severities: `blocker`, `major`, `minor`, `nit`, `info`. Repeat `--finding` as needed.)_\n",
        );
    }

    out
}

fn format_inline_code_list(items: &[String]) -> String {
    items
        .iter()
        .map(|item| format!("`{item}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn template_has_matching_active_role(
    template: Option<&OrchestrationTemplate>,
    disabled_step_ids: &[uuid::Uuid],
    hint: &str,
) -> bool {
    let Some(tpl) = template else {
        return false;
    };
    let needle = hint.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return false;
    }
    tpl.steps
        .iter()
        .filter(|s| !disabled_step_ids.contains(&s.id))
        .any(|s| {
            s.name.trim().eq_ignore_ascii_case(&needle)
                || s.role.trim().eq_ignore_ascii_case(&needle)
        })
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
