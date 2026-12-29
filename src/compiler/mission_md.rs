use std::path::Path;

use crate::model::mission::REFERENCE_IMAGE_PREFIX;
use crate::model::{
    CarriedDisposition, FocusChip, Mission, Playbook, RepoProfile,
};

use super::substitute_vars;

pub fn render_mission_markdown(
    mission: &Mission,
    repo: Option<&RepoProfile>,
    playbook: Option<&Playbook>,
    active_chips: &[&FocusChip],
    report_inbox_dir: &Path,
) -> String {
    let title = nonempty(&mission.title).unwrap_or("Untitled Task");
    let mut out = format!("# Task: {title}\n\n");
    let mut context = String::new();

    if mission.is_follow_up_pass() {
        context.push_str(&format!(
            "Follow-up pass {} of this task. Apply the current changes, preserve unaffected behavior, and validate earlier findings against the current state. Flag conflicts between current and carried requirements.\n\n",
            mission.effective_pass_number()
        ));
    }

    if !mission.pr_ref.trim().is_empty() {
        context.push_str(&format!("- **Reference:** {}\n", mission.pr_ref.trim()));
    }
    if let Some(path) = mission.worktree_path.as_deref() {
        context.push_str(&format!("- **Worktree:** `{}`\n", path.display()));
        if let Some(repo_path) = mission.attached_repo_path.as_deref() {
            context.push_str(&format!("- **Main repository:** `{}`\n", repo_path.display()));
        } else if let Some(repo_path) = repo.and_then(|profile| profile.local_path.as_deref()) {
            context.push_str(&format!("- **Main repository:** `{}`\n", repo_path.display()));
        }
    } else if let Some(path) = mission.effective_working_dir(repo) {
        context.push_str(&format!("- **Working directory:** `{}`\n", path.display()));
    }
    if !mission.branch.trim().is_empty() {
        if mission.attached_is_detached {
            context.push_str(&format!(
                "- **Detached HEAD:** `{}` (base: `{}`)\n",
                mission.branch.trim(),
                branch_base(mission, repo)
            ));
        } else {
            context.push_str(&format!(
                "- **Branch:** `{}` → base `{}`\n",
                mission.branch.trim(),
                branch_base(mission, repo)
            ));
        }
    } else if !mission.base_branch.trim().is_empty() {
        context.push_str(&format!("- **Base branch:** `{}`\n", mission.base_branch.trim()));
    }
    if !mission.pass_handoff_note.trim().is_empty() {
        context.push_str(&format!(
            "\n**Pass handoff:** {}\n",
            substitute_vars(mission.pass_handoff_note.trim(), mission, repo)
        ));
    }
    if !mission.since_ref.trim().is_empty() {
        context.push_str(&format!(
            "\nFocus on changes since `{}`.\n",
            mission.since_ref.trim()
        ));
    }
    for note in mission.carried_notes.iter().filter(|note| !note.text.trim().is_empty()) {
        context.push_str(&format!(
            "\n**Carried context (pass {}):** {}\n",
            note.from_pass,
            substitute_vars(note.text.trim(), mission, repo)
        ));
    }
    if !mission.notes.trim().is_empty() {
        context.push_str(&format!(
            "\n{}\n",
            substitute_vars(mission.notes.trim(), mission, repo)
        ));
    }
    if !context.trim().is_empty() {
        out.push_str("## Context\n\n");
        out.push_str(context.trim());
        out.push_str("\n\n");
    }

    let starting_files: Vec<_> = mission
        .reference_files
        .iter()
        .map(|file| substitute_vars(file.trim(), mission, repo))
        .map(|file| file.trim().to_string())
        .filter(|file| !file.is_empty())
        .collect();
    if !starting_files.is_empty() {
        out.push_str("## Starting Files & Entrypoints\n\nInspect accessible references directly; compare them with the result and flag discrepancies or missing inputs that affect the task.\n\n");
        for file in starting_files {
            out.push_str(&format!("- `{file}`\n"));
        }
        out.push('\n');
    }

    let extra_checks: Vec<_> = mission
        .extra_checks
        .iter()
        .filter(|check| !check.trim().is_empty())
        .collect();
    let active_carried: Vec<_> = mission
        .carried_checks
        .iter()
        .filter(|check| check.disposition.is_active() && !check.text.trim().is_empty())
        .collect();
    if !extra_checks.is_empty() || !active_carried.is_empty() {
        out.push_str("## Goals & Requirements\n\n");
        if extra_checks
            .iter()
            .any(|check| check.contains(REFERENCE_IMAGE_PREFIX))
            || active_carried
                .iter()
                .any(|check| check.text.contains(REFERENCE_IMAGE_PREFIX))
        {
            out.push_str("The requirements may include local reference images. Inspect accessible image files and compare them with the result. If the files are unavailable in your environment, ask for the images to be attached separately; do not claim to have inspected them.\n\n");
        }

        for (index, check) in extra_checks.iter().enumerate() {
            out.push_str(&format!(
                "{}. [ ] {}\n",
                index + 1,
                substitute_vars(check.trim(), mission, repo)
            ));
        }
    }
    if !active_carried.is_empty() {
        if !extra_checks.is_empty() {
            out.push('\n');
        }
        out.push_str("### From Previous Passes (Still Applies)\n\nPreserve standing requirements and explicitly retest items marked Verify Fix.\n\n");
        for check in &active_carried {
            let verify_prefix = if check.disposition == CarriedDisposition::VerifyFix {
                "[Verify Fix] "
            } else {
                ""
            };
            out.push_str(&format!(
                "- [ ] {verify_prefix}{} (from pass {})\n",
                substitute_vars(check.text.trim(), mission, repo),
                check.from_pass
            ));
        }
    }
    if !extra_checks.is_empty() || !active_carried.is_empty() {
        out.push('\n');
    }

    append_list_section(&mut out, "Out of Scope", &mission.non_goals, mission, repo);

    if !active_chips.is_empty() {
        out.push_str("## Focus Areas\n\n");
        for chip in active_chips {
            out.push_str(&format!(
                "- **{}**: {}\n",
                chip.label.trim_start_matches('+').trim(),
                substitute_vars(chip.prompt_injection.trim(), mission, repo)
            ));
        }
        out.push('\n');
    }

    if let Some(playbook) = playbook
        && (!playbook.instructions.trim().is_empty()
            || playbook.checklist.iter().any(|item| !item.trim().is_empty())
            || !playbook.output_notes.trim().is_empty())
    {
        let heading = if playbook.name.trim().is_empty() {
            "## Playbook".to_string()
        } else {
            format!("## Playbook: {}", playbook.name.trim())
        };
        out.push_str(&format!("{heading}\n\n"));
        if !playbook.instructions.trim().is_empty() {
            out.push_str(&format!(
                "{}\n\n",
                substitute_vars(playbook.instructions.trim(), mission, repo)
            ));
        }
        let checklist: Vec<_> = playbook
            .checklist
            .iter()
            .filter(|item| !item.trim().is_empty())
            .collect();
        for (index, item) in checklist.iter().enumerate() {
            out.push_str(&format!(
                "{}. [ ] {}\n",
                index + 1,
                substitute_vars(item.trim(), mission, repo)
            ));
        }
        if !checklist.is_empty() {
            out.push('\n');
        }
        if !playbook.output_notes.trim().is_empty() {
            out.push_str("### Expected Summary\n\n");
            out.push_str(&format!(
                "{}\n\n",
                substitute_vars(playbook.output_notes.trim(), mission, repo)
            ));
        }
    }

    if let Some(repo) = repo {
        append_repo_context(&mut out, repo, mission);
    } else if !mission.attached_agents_files.is_empty()
        || !mission.attached_ci_workflows.is_empty()
    {
        out.push_str("## Repository Context\n\n");
        if let Some(name) = mission.attached_repo_display_name() {
            out.push_str(&format!("- **Repository:** {name}\n"));
        }
        append_instruction_files(&mut out, &mission.attached_agents_files);
        if !mission.attached_ci_workflows.is_empty() {
            out.push_str(&format!(
                "- **CI workflows:** {}\n",
                mission.attached_ci_workflows.join(", ")
            ));
        }
        out.push('\n');
    }

    let budget = mission.resource_budget.trim();
    if mission.plan_before_editing || mission.fresh_review || !budget.is_empty() {
        out.push_str("## Execution Notes\n\n");
        if mission.plan_before_editing {
            out.push_str("- **Plan First:** Present a concise plan and wait for confirmation before editing files.\n");
        }
        if mission.fresh_review {
            out.push_str("- **Fresh-Context Review:** ");
            out.push_str(super::FRESH_REVIEW_GUIDANCE);
            out.push('\n');
        }
        if !budget.is_empty() {
            out.push_str(&format!(
                "- **Budget:** {}\n",
                substitute_vars(budget, mission, repo)
            ));
        }
        out.push('\n');
    }

    out.push_str("## Autonomy and delegation\n\nUse subagents at your discretion when doing so would materially improve the quality, completeness, or efficiency of the result. Favor parallelizing independent work, exploration, and critical verification. Validate their findings independently; avoid unnecessary delegation and coordination. Retain responsibility for overall coherence, integration, and final verification.\n\n");

    out.push_str("## Verification\n\nCheck the requested outcome with a pass/fail test, the actual user flow, or equivalent evidence. Match the depth of verification to the risk and repository requirements; avoid repeating successful checks unless the relevant state changes or there is a concrete reason. Stop when the requested outcome and applicable checks are satisfied. Report expected and observed results and any gaps.\n\n");

    if let Some(notes) = repo.map(|r| r.verification_notes.trim()).filter(|s| !s.is_empty()) {
        out.push_str(super::VERIFICATION_GUIDANCE);
        out.push_str(&format!("\n\n{notes}\n\n"));
    }

    if mission.include_report_instructions {
        let verification_hint = if repo.is_some() {
            r#"
# Optional: repeat this table for each useful repository check, especially one
# that caught a regression or would have caught a follow-up issue. Say when it applies.
# Omit duplicates and one-offs. For an update, copy the exact old check into replaces.
# For a new check, omit replaces. Skip this field if nothing useful came up.
# [[suggested_verifications]]
# check = "..."
# replaces = "...""#
        } else {
            ""
        };
        let short_id: String = mission.id.to_string().chars().take(8).collect();
        let report_path = report_inbox_dir.join(format!("report-{short_id}.toml"));
        out.push_str("## Reporting Back to ShipDeck\n\n");
        out.push_str(&format!(
            "Prefer the registered ShipDeck MCP server. Use `task_get` with task_id `{}` to verify pass {}. Call `report_submit` with that task_id, pass_number {}, a new UUID report_id, agent, verdict, summary and any findings or suggested_verifications. Reuse the same ID and payload on retry. After success, stop. Never submit twice, search for ShipDeck files or change client permissions. If denied or the outcome is uncertain, return your report in chat.\n\n",
            mission.id, mission.effective_pass_number(), mission.effective_pass_number()
        ));
        if report_inbox_dir.as_os_str().is_empty() {
            return out;
        }
        out.push_str(&format!(
            "Only if MCP is unavailable and you have local write permission, use this fallback. Write a TOML report to:\n\n`{}`\n\nCreate the directory if needed.\n\n```toml\ntask_id = \"{}\"\nagent = \"Agent\"\nverdict = \"complete\" # complete | needs_follow_up | note | blocked (also accepts approve | request_changes | comment)\nsummary = \"Outcome, verification results, and gaps.\"{verification_hint}\n\n# Optional: repeat [[findings]] for each issue, risk, or follow-up item (omit if none)\n[[findings]]\nseverity = \"major\" # blocker | major | minor | nit | info\ntitle = \"Short title\"\nfile = \"path/to/file.rs\"\nline = 42\ndetails = \"Confirmed details, evidence, or next steps.\"\n```\n\nIf the path is unavailable, return the summary and findings in your response.\n",
            report_path.display(),
            mission.id,
        ));
    }

    out
}

fn append_list_section(
    out: &mut String,
    heading: &str,
    values: &[String],
    mission: &Mission,
    repo: Option<&RepoProfile>,
) {
    let values: Vec<_> = values
        .iter()
        .map(|value| substitute_vars(value.trim(), mission, repo))
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .collect();
    if values.is_empty() {
        return;
    }
    out.push_str(&format!("## {heading}\n\n"));
    for value in &values {
        out.push_str(&format!("- {value}\n"));
    }
    out.push('\n');
}

fn append_instruction_files(out: &mut String, files: &[String]) {
    let files: Vec<_> = files.iter().map(|file| file.trim()).filter(|file| !file.is_empty()).collect();
    if !files.is_empty() {
        out.push_str(&format!(
            "- **Agent instructions:** Follow repository guidance in {}\n",
            files
                .iter()
                .map(|file| format!("`{file}`"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
}

fn append_repo_context(out: &mut String, repo: &RepoProfile, mission: &Mission) {
    out.push_str("## Repository Context\n\n");
    if !repo.name.trim().is_empty() {
        out.push_str(&format!("- **Repository:** {}\n", repo.name.trim()));
    }
    let main_repo_already_shown = mission.worktree_path.is_some()
        && (mission.attached_repo_path.is_some() || repo.local_path.is_some());
    let already_shown = main_repo_already_shown
        || mission
        .effective_working_dir(Some(repo))
        .is_some_and(|path| repo.local_path.as_deref() == Some(path));
    if !already_shown
        && let Some(path) = &repo.local_path
    {
        out.push_str(&format!("- **Local path:** `{}`\n", path.display()));
    }
    if !repo.remote_url.trim().is_empty() {
        out.push_str(&format!("- **Remote:** {}\n", repo.remote_url.trim()));
    }
    if !repo.tech_stack.is_empty() {
        out.push_str(&format!("- **Tech stack:** {}\n", repo.tech_stack.join(", ")));
    }
    let mut instruction_files = mission.attached_agents_files.clone();
    if instruction_files.is_empty() && repo.has_agents_md {
        instruction_files.push("AGENTS.md".into());
    }
    append_instruction_files(out, &instruction_files);
    if !mission.attached_ci_workflows.is_empty() {
        out.push_str(&format!(
            "- **CI workflows:** {}\n",
            mission
                .attached_ci_workflows
                .iter()
                .map(|workflow| format!("`{workflow}`"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if !repo.sensitive_paths.is_empty() {
        out.push_str(&format!(
            "- **Sensitive paths:** {}\n",
            repo.sensitive_paths
                .iter()
                .map(|path| format!("`{path}`"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if !repo.environment_constraints.trim().is_empty() {
        out.push_str(&format!(
            "- **Environment constraints:** {}\n",
            repo.environment_constraints.trim()
        ));
    }
    let commands = [
        ("test", repo.commands.test.trim()),
        ("lint", repo.commands.lint.trim()),
        ("typecheck", repo.commands.typecheck.trim()),
        ("build", repo.commands.build.trim()),
    ]
    .into_iter()
    .filter(|(_, command)| !command.is_empty())
    .map(|(name, command)| format!("{name}: `{command}`"))
    .collect::<Vec<_>>();
    if !commands.is_empty() {
        out.push_str(&format!("- **Verification commands:** {}\n", commands.join("; ")));
    }
    if !repo.has_agents_md && !repo.architecture_notes.trim().is_empty() {
        out.push_str(&format!(
            "\n### Architecture Notes\n\n{}\n",
            substitute_vars(repo.architecture_notes.trim(), mission, Some(repo))
        ));
    }
    out.push('\n');
}

fn branch_base<'a>(mission: &'a Mission, repo: Option<&'a RepoProfile>) -> &'a str {
    nonempty(&mission.base_branch)
        .or_else(|| repo.and_then(|profile| nonempty(&profile.default_base_branch)))
        .unwrap_or("default base")
}

fn nonempty(value: &str) -> Option<&str> {
    let value = value.trim();
    (!value.is_empty()).then_some(value)
}
