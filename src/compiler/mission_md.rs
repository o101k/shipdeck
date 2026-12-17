use std::path::Path;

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
    let title = nonempty(&mission.title).unwrap_or("Untitled Mission");
    let mut out = format!("# Mission: {title}\n\n");
    let mut context = String::new();

    if mission.is_follow_up_pass() {
        context.push_str(&format!(
            "Follow-up pass {} of this mission. Preserve completed work and focus on remaining requirements.\n\n",
            mission.effective_pass_number()
        ));
    }

    if mission.pr_ref.trim().is_empty()
        && mission.branch.trim().is_empty()
        && repo.is_none()
        && !mission.has_attached_local_repo()
    {
        context.push_str("Identify the current repository and relevant changes from the workspace before proceeding.\n\n");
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
        out.push_str("## Starting Files & Entrypoints\n\n");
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
        out.push_str("### From Previous Passes (Already Covered — Keep Intact)\n\n");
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
        || !mission.attached_tech_stack.is_empty()
        || !mission.attached_ci_workflows.is_empty()
    {
        out.push_str("## Repository Context\n\n");
        if let Some(name) = mission.attached_repo_display_name() {
            out.push_str(&format!("- **Repository:** {name}\n"));
        }
        append_instruction_files(&mut out, &mission.attached_agents_files);
        if !mission.attached_tech_stack.is_empty() {
            out.push_str(&format!(
                "- **Tech stack:** {}\n",
                mission.attached_tech_stack.join(", ")
            ));
        }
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
            out.push_str("- **Fresh-Context Review:** After edits and verification, perform one independent read-only review pass over the final diff in a fresh context (or isolated subagent) to catch regressions, missed edge cases, or unverified claims.\n");
        }
        if !budget.is_empty() {
            out.push_str(&format!(
                "- **Budget:** {}\n",
                substitute_vars(budget, mission, repo)
            ));
        }
        out.push('\n');
    }

    if mission.include_report_instructions {
        let short_id: String = mission.id.to_string().chars().take(8).collect();
        let report_path = report_inbox_dir.join(format!("report-{short_id}.toml"));
        out.push_str("## Reporting Back to ShipDeck\n\n");
        out.push_str(&format!(
            "When complete, write a TOML report file to:\n\n`{}`\n\nNo CLI tool is required — ShipDeck watches this folder and ingests the report automatically (create the directory if it does not exist).\n\n```toml\nmission_id = \"{}\"\nagent = \"Agent\"\nverdict = \"complete\" # complete | needs_follow_up | note | blocked (also accepts approve | request_changes | comment)\nsummary = \"Short summary of what was done, changed, or found.\"\n\n# Optional: repeat [[findings]] for each issue, risk, or follow-up item (omit if none)\n[[findings]]\nseverity = \"major\" # blocker | major | minor | nit | info\ntitle = \"Short title\"\nfile = \"path/to/file.rs\"\nline = 42\ndetails = \"Confirmed details, evidence, or next steps.\"\n```\n\nInclude file and line references where relevant; do not claim checks passed unless they were run. If you cannot write to that path, include this summary and findings in your final response instead.\n",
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
    let tech_stack = if repo.tech_stack.is_empty() {
        &mission.attached_tech_stack
    } else {
        &repo.tech_stack
    };
    if !tech_stack.is_empty() {
        out.push_str(&format!("- **Tech stack:** {}\n", tech_stack.join(", ")));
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
    if !repo.verification_notes.trim().is_empty() {
        out.push_str(&format!(
            "- **Verification notes:** {}\n",
            repo.verification_notes.trim()
        ));
    }
    if !commands.is_empty() {
        out.push_str(&format!("- **Verification commands:** {}\n", commands.join("; ")));
    }
    if repo.verification_notes.trim().is_empty() && commands.is_empty() {
        if mission.attached_ci_workflows.is_empty() {
            out.push_str("- **Verification:** Run the repository's relevant checks (tests, lint, typecheck, or build as applicable).\n");
        } else {
            out.push_str(&format!(
                "- **Verification:** Follow the attached CI workflows: {}.\n",
                mission
                    .attached_ci_workflows
                    .iter()
                    .map(|workflow| format!("`{workflow}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }
    if repo.has_agents_md {
        if !repo.conventions.trim().is_empty() || !repo.architecture_notes.trim().is_empty() {
            out.push_str("\nFollow repository conventions and architecture guidance in the agent instruction files listed above; avoid duplicating that guidance here.\n");
        }
    } else {
        if !repo.conventions.trim().is_empty() {
            out.push_str(&format!(
                "\n### Conventions\n\n{}\n",
                substitute_vars(repo.conventions.trim(), mission, Some(repo))
            ));
        }
        if !repo.architecture_notes.trim().is_empty() {
            out.push_str(&format!(
                "\n### Architecture Notes\n\n{}\n",
                substitute_vars(repo.architecture_notes.trim(), mission, Some(repo))
            ));
        }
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
