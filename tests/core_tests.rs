use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use jiff::{Timestamp, ZonedDateTime, civil::Date, tz::TimeZone};
use uuid::Uuid;

use shipdeck::compiler::{
    compile_mission, render_agents_md, render_claude_skill, render_cursor_rule,
};
use shipdeck::model::{
    AgentReport, CarriedCheck, CarriedDisposition, CarriedNote, FindingSeverity, Mission,
    MissionMode, MissionStatus, Playbook, RepoCommands, RepoProfile, ReportFinding,
    ReportVerdict, ThemeMode,
};
use shipdeck::presets::{focus_chips_catalog, seed_initial_data, starter_playbooks_catalog};
use shipdeck::repo_inspect::{inspect_git_workspace, inspect_local_repo};
use shipdeck::report_cli::run_report_command;
use shipdeck::snooze::{
    DurationUnit, format_snoozed_until_phrase, format_wake_summary, indefinite_snooze_until,
    is_indefinite_snooze, resolve_custom_date_time, resolve_custom_duration,
    resolve_snooze_presets, snooze_wake_label,
};
use shipdeck::storage::toml_store::{
    CURRENT_SCHEMA_VERSION, load_toml_safe, write_toml_atomic,
};
use shipdeck::storage::{
    AppData, DirtyStores, StorageManager, default_app_name_for_mode, legacy_app_name_for_mode,
    migrate_legacy_data_dir_if_needed,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!("shipdeck_{label}_{}", Uuid::new_v4()));
        fs::create_dir_all(&path).expect("create isolated temp directory");
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn sample_playbook() -> Playbook {
    Playbook {
        id: Uuid::new_v4(),
        name: "Feature Build".into(),
        slug: "feature-build".into(),
        description: "Build a focused change.".into(),
        category: "Build".into(),
        instructions: "Inspect conventions, implement minimally, and verify.".into(),
        checklist: vec!["Add a regression test.".into(), "Run relevant checks.".into()],
        fresh_review: true,
        output_notes: "Summarize changes and verification.".into(),
    }
}

fn sample_repo() -> RepoProfile {
    RepoProfile {
        id: Uuid::new_v4(),
        name: "ShipDeck".into(),
        slug: "shipdeck".into(),
        remote_url: "https://example.test/shipdeck".into(),
        default_base_branch: "main".into(),
        tech_stack: vec!["Rust".into(), "egui".into()],
        conventions: "Keep changes focused and preserve storage safety.".into(),
        architecture_notes: "Pure Rust desktop application.".into(),
        sensitive_paths: vec!["src/storage/".into()],
        verification_notes: "Run the CI checks.".into(),
        environment_constraints: "Do not run memory-heavy local builds.".into(),
        has_agents_md: true,
        commands: RepoCommands {
            test: "cargo test --locked".into(),
            lint: "cargo clippy --all-targets --locked -- -D warnings".into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn utc_zoned(year: i16, month: i8, day: i8, hour: i8, minute: i8) -> ZonedDateTime {
    Date::new(year, month, day)
        .expect("valid date")
        .at(hour, minute, 0, 0)
        .to_zoned_datetime(TimeZone::UTC)
        .expect("valid UTC date-time")
}

#[test]
fn clean_seed_and_four_store_persistence_are_consistent() {
    let temp = TempDir::new("four_stores");
    let storage = StorageManager::with_root(&temp.0);
    let mut data = seed_initial_data();
    assert!(data.repos.is_empty());
    assert!(data.playbooks.is_empty());
    assert!(data.missions.is_empty());

    data.repos.push(sample_repo());
    data.playbooks.push(sample_playbook());
    let mission = Mission {
        title: "Persist a playbook mission".into(),
        repo_id: Some(data.repos[0].id),
        playbook_id: Some(data.playbooks[0].id),
        fresh_review: true,
        ..Default::default()
    };
    data.missions.push(mission);
    storage.save_all(&data).expect("write all current stores");

    for filename in ["settings.toml", "repos.toml", "playbooks.toml", "missions.toml"] {
        assert!(temp.0.join(filename).is_file(), "{filename} must exist");
    }
    assert!(!temp.0.join("templates.toml").exists());
    assert!(!temp.0.join("blueprints.toml").exists());
    let (loaded, warnings) = storage.load_or_seed().expect("load current stores");
    assert!(warnings.is_empty());
    assert_eq!(loaded, data);

    let previous = loaded.clone();
    data.playbooks[0].description = "Updated description".into();
    let dirty = DirtyStores::diff(&data, &previous);
    assert!(dirty.playbooks);
    assert!(!dirty.settings && !dirty.repos && !dirty.missions);
    storage.save_dirty(&data, dirty).expect("save only changed store");
    let (reloaded, warnings) = storage.load_or_seed().expect("reload updated stores");
    assert!(warnings.is_empty());
    assert_eq!(reloaded.playbooks[0].description, "Updated description");
}

#[test]
fn daily_rolling_backups_snapshot_once_per_day_and_prune_oldest() {
    let temp = TempDir::new("storage_safety");
    let storage = StorageManager::with_root(&temp.0);
    storage.save_all(&AppData::default()).expect("seed four stores");
    let day = Date::new(2026, 12, 11).expect("valid date");
    let backup = storage
        .create_daily_backup_with_limit(day, 3)
        .expect("daily backup")
        .expect("backup is created");
    for filename in ["settings.toml", "repos.toml", "playbooks.toml", "missions.toml"] {
        assert!(backup.join(filename).is_file());
    }
    assert!(
        storage
            .create_daily_backup_with_limit(day, 3)
            .expect("same-day backup check")
            .is_none()
    );
    fs::create_dir_all(storage.backups_dir().join("2026-01-01")).expect("old dated backup");
    fs::create_dir_all(storage.backups_dir().join("keep-this-folder"))
        .expect("non-date backup folder");
    let next_day = Date::new(2026, 12, 12).expect("valid next date");
    storage
        .create_daily_backup_with_limit(next_day, 2)
        .expect("create backup and prune old dated folders");
    assert!(!storage.backups_dir().join("2026-01-01").exists());
    assert!(storage.backups_dir().join("2026-12-11").exists());
    assert!(storage.backups_dir().join("2026-12-12").exists());
    assert!(storage.backups_dir().join("keep-this-folder").exists());

    storage
        .with_missions_lock(|| Ok(()))
        .expect("acquire and release mission lock");
    assert!(!storage.missions_lock_path().exists());
}

#[test]
fn storage_clear_all_data_removes_shipdeck_and_legacy_state_only() {
    let temp = TempDir::new("clear_all");
    let storage = StorageManager::with_root(&temp.0);
    storage.save_all(&AppData::default()).expect("write active stores");
    for legacy in ["stats.toml", "blueprints.toml", "templates.toml"] {
        fs::write(temp.0.join(legacy), "legacy").expect("write legacy marker");
    }
    fs::create_dir_all(temp.0.join("missions")).expect("create mission briefs");
    fs::write(temp.0.join("missions/mission.md"), "brief").expect("write mission brief");
    fs::create_dir_all(storage.report_inbox_dir()).expect("create report inbox");
    fs::write(storage.report_inbox_dir().join("report.toml"), "report").expect("write report");
    fs::create_dir_all(storage.backups_dir().join("manual")).expect("create backup folder");
    fs::write(storage.missions_lock_path(), "lock").expect("create mission lock");
    fs::write(temp.0.join("unrelated.txt"), "preserve me").expect("write unrelated file");
    storage.clear_all_data().expect("clear all current and legacy data");
    for filename in [
        "settings.toml",
        "repos.toml",
        "playbooks.toml",
        "missions.toml",
        "stats.toml",
        "blueprints.toml",
        "templates.toml",
        ".missions.lock",
    ] {
        assert!(!temp.0.join(filename).exists(), "{filename} was not removed");
    }
    assert!(!storage.backups_dir().exists());
    assert!(!temp.0.join("missions").exists());
    assert!(!storage.report_inbox_dir().exists());
    assert_eq!(
        fs::read_to_string(temp.0.join("unrelated.txt")).expect("unrelated file preserved"),
        "preserve me"
    );
}

#[test]
fn toml_round_trip_and_corrupt_backup_recovery() {
    assert_eq!(CURRENT_SCHEMA_VERSION, 2);
    let temp = TempDir::new("toml_roundtrip");
    let path = temp.0.join("sample.toml");
    write_toml_atomic(&path, &vec!["safe", "atomic"]).expect("write atomic envelope");
    let (loaded, warning) = load_toml_safe::<Vec<String>>(&path).expect("read atomic envelope");
    assert_eq!(loaded, Some(vec!["safe".into(), "atomic".into()]));
    assert!(warning.is_none());

    fs::write(&path, "not = [ valid toml").expect("replace with corrupt data");
    let (loaded, warning) = load_toml_safe::<Vec<String>>(&path).expect("safe corrupt read");
    assert!(loaded.is_none());
    assert!(warning.is_some_and(|warning| warning.contains("Corrupt TOML")));
    assert!(
        fs::read_dir(&temp.0)
            .expect("scan backups")
            .filter_map(Result::ok)
            .any(|entry| entry.file_name().to_string_lossy().contains(".bak."))
    );
}

#[test]
fn legacy_squaddeck_data_dir_migrates_non_destructively_to_shipdeck() {
    let temp = TempDir::new("legacy_directory");
    let legacy = temp.0.join("SquadDeck");
    let target = temp.0.join("ShipDeck");
    let source = StorageManager::with_root(&legacy);
    let data = AppData {
        repos: vec![sample_repo()],
        playbooks: vec![sample_playbook()],
        ..Default::default()
    };
    source.save_all(&data).expect("write source stores");
    fs::create_dir_all(legacy.join("missions")).expect("create legacy missions folder");
    fs::write(legacy.join("missions/legacy.md"), "# Legacy mission\n")
        .expect("write legacy mission brief");
    fs::create_dir_all(source.backups_dir().join("2026-12-10"))
        .expect("create legacy backup folder");
    fs::write(
        source.backups_dir().join("2026-12-10/settings.toml"),
        "snapshot",
    )
    .expect("write legacy backup");

    assert!(
        migrate_legacy_data_dir_if_needed(&legacy, &target).expect("migrate current store files")
    );
    assert!(legacy.join("repos.toml").exists());
    assert!(target.join("repos.toml").exists());
    assert_eq!(
        fs::read_to_string(target.join("missions/legacy.md")).expect("migrated mission brief"),
        "# Legacy mission\n"
    );
    assert!(target.join("backups/2026-12-10/settings.toml").exists());
    let (loaded, warnings) = StorageManager::with_root(&target)
        .load_or_seed()
        .expect("load migrated stores");
    assert!(warnings.is_empty());
    assert_eq!(loaded.repos, data.repos);
    assert_eq!(loaded.playbooks, data.playbooks);
}

#[test]
fn starter_playbooks_and_focus_chips_are_role_free_and_opt_in() {
    assert!(seed_initial_data().playbooks.is_empty());
    let playbooks = starter_playbooks_catalog();
    assert_eq!(playbooks.len(), 4);
    assert_eq!(playbooks[0].name, "Feature Build");
    assert!(playbooks[0].fresh_review);
    assert_eq!(playbooks[1].name, "Root-Cause Bugfix");
    assert_eq!(playbooks[2].name, "Adversarial PR Review");
    assert!(!playbooks[2].fresh_review);
    assert_eq!(playbooks[3].name, "Safe Refactor");
    assert!(
        playbooks
            .iter()
            .all(|playbook| !playbook.instructions.to_ascii_lowercase().contains("orchestrator"))
    );

    let chips = focus_chips_catalog();
    assert_eq!(chips.len(), 8);
    assert_eq!(
        chips.iter().map(|chip| chip.id.as_str()).collect::<Vec<_>>(),
        vec![
            "write-tests",
            "security-scan",
            "edge-cases",
            "migration-safety",
            "ui-ux-check",
            "perf-check",
            "docs-sync",
            "rollback-plan",
        ]
    );
}

#[test]
fn mission_compiler_emits_high_signal_requirements_context_and_execution_notes() {
    let repo = sample_repo();
    let playbook = sample_playbook();
    let mut mission = Mission {
        title: "Improve review output".into(),
        pr_ref: "#42".into(),
        branch: "feature/review".into(),
        base_branch: "main".into(),
        repo_id: Some(repo.id),
        playbook_id: Some(playbook.id),
        active_chip_ids: vec!["security-scan".into()],
        extra_checks: vec!["Do not expose secret tokens.".into()],
        non_goals: vec!["Do not redesign unrelated screens.".into()],
        reference_files: vec!["src/compiler/mission_md.rs".into()],
        plan_before_editing: true,
        fresh_review: true,
        resource_budget: "Use the available CI checks.".into(),
        include_report_instructions: true,
        ..Default::default()
    };
    mission.carried_checks.push(CarriedCheck {
        text: "Verify token redaction.".into(),
        from_pass: 1,
        disposition: CarriedDisposition::VerifyFix,
    });
    mission.carried_notes.push(CarriedNote {
        from_pass: 1,
        text: "The previous pass added redaction.".into(),
    });
    let chips = focus_chips_catalog();
    let inbox_dir = std::env::temp_dir().join("shipdeck-test-report-inbox");
    let compiled = compile_mission(
        &mission,
        Some(&repo),
        Some(&playbook),
        &chips,
        &std::env::temp_dir(),
        &inbox_dir,
        Timestamp::now(),
    );

    assert!(compiled.mission_md.starts_with("# Task: Improve review output"));
    assert!(compiled.mission_md.contains("## Goals & Requirements"));
    assert!(compiled.mission_md.contains("[Verify Fix] Verify token redaction."));
    assert!(compiled.mission_md.contains("## Starting Files & Entrypoints"));
    assert!(compiled.mission_md.contains("## Out of Scope"));
    assert!(compiled.mission_md.contains("## Focus Areas"));
    assert!(compiled.mission_md.contains("## Playbook: Feature Build"));
    assert!(compiled.mission_md.contains("## Repository Context"));
    assert!(compiled.mission_md.contains("## Execution Notes"));
    assert!(compiled.mission_md.contains("Plan First"));
    assert!(compiled.mission_md.contains("Fresh-Context Review"));
    let short_id: String = mission.id.to_string().chars().take(8).collect();
    let expected_report_path = inbox_dir.join(format!("report-{short_id}.toml"));
    assert!(compiled.mission_md.contains(&expected_report_path.display().to_string()));
    assert!(compiled.mission_md.contains("Outcome, verification results, and gaps."));
    assert!(!compiled.mission_md.contains("shipdeck report --task"));
    assert!(!compiled.mission_md.contains("shipdeck report --mission"));
    assert!(compiled.mission_md.contains(&format!("task_id = \"{}\"", mission.id)));
    assert!(compiled.mission_md.contains("complete | needs_follow_up | note | blocked"));
    assert!(compiled.mission_md.contains("blocker | major | minor | nit | info"));
    assert!(compiled.mission_md.contains("[[findings]]"));
    for removed in [
        ["Squad", "Deck"].concat(),
        ["Orchestrator & Model", " Policy"].concat(),
        ["Subagent", " Handoffs"].concat(),
        ["Execution", " Waves"].concat(),
        ["Suggested", " Squad"].concat(),
        ["Autonomy", ":"].concat(),
        ["Route", " to:"].concat(),
    ] {
        assert!(
            !compiled.mission_md.contains(removed.as_str()),
            "unexpected {removed}"
        );
    }
    assert!(compiled.one_liner.starts_with("Read "));
    assert!(!compiled.one_liner.contains("[Follow-up"));
    assert!(compiled.one_liner.contains("Improve review output"));
    assert!(compiled.one_liner.contains("#42 (feature/review)"));
    assert!(compiled.one_liner.contains("Playbook: Feature Build"));
    assert!(compiled.one_liner.contains("Fresh review"));
    assert!(!compiled.one_liner.contains("orchestrator"));
    let dispatch_style = ["Dispatch", "Style"].concat();
    assert!(!compiled.one_liner.contains(dispatch_style.as_str()));
}

#[test]
fn prompts_keep_verification_bounded_and_follow_up_context_actionable() {
    let first = Mission {
        title: "Improve editor".into(),
        extra_checks: vec!["Keep keyboard navigation working.".into()],
        reference_files: vec!["design/expected.png".into(), "design/notes.md".into()],
        ..Default::default()
    };
    let mut next = first.create_next_pass(2, first.id);
    next.extra_checks.push("Use compact headers.".into());
    next.carried_checks.push(CarriedCheck {
        text: "Reproduce the focus bug.".into(),
        from_pass: 1,
        disposition: CarriedDisposition::VerifyFix,
    });
    next.carried_checks.push(CarriedCheck {
        text: "Old header design.".into(),
        from_pass: 1,
        disposition: CarriedDisposition::Settled,
    });
    next.fresh_review = true;
    next.active_chip_ids = vec!["ui-ux-check".into(), "perf-check".into()];
    let compiled = compile_mission(
        &next, None, None, &[], &std::env::temp_dir(), &std::env::temp_dir(), Timestamp::now(),
    );
    for prompt in [&compiled.mission_md, &compiled.full_prompt] {
        for expected in [
            "preserve unaffected behavior",
            "validate earlier findings against the current state",
            "Flag conflicts between current and carried requirements",
            "Use compact headers.",
            "Keep keyboard navigation working.",
            "[Verify Fix] Reproduce the focus bug.",
            "explicitly retest items marked Verify Fix",
            "design/expected.png",
            "design/notes.md",
            "flag discrepancies or missing inputs",
            "one independent read-only review",
            "when edits are authorized",
            "compare against supplied visual references",
            "compare before/after under equivalent conditions",
            "Match the depth of verification to the risk and repository requirements",
            "avoid repeating successful checks unless the relevant state changes",
            "Stop when the requested outcome and applicable checks are satisfied.",
        ] {
            assert!(prompt.contains(expected), "missing {expected}");
        }
        assert!(!prompt.contains("Old header design."));
    }
    assert!(compiled.one_liner.contains("report what you verified"));
}

#[test]
fn mission_compiler_omits_execution_notes_when_no_knob_is_active() {
    let mission = Mission {
        title: "Small task".into(),
        mode: MissionMode::Fast,
        extra_checks: vec!["Keep the change focused.".into()],
        ..Default::default()
    };
    let compiled = compile_mission(
        &mission,
        None,
        None,
        &[],
        &std::env::temp_dir(),
        &std::env::temp_dir(),
        Timestamp::now(),
    );
    assert!(!compiled.mission_md.contains("## Execution Notes"));
    assert!(!compiled.mission_md.contains("## Context"));
    assert!(compiled.mission_md.contains("Keep the change focused."));
    assert!(compiled.one_liner.contains(&compiled.mission_file_path.display().to_string()));
    assert!(compiled.one_liner.contains("report what you verified"));
    assert!(!compiled.one_liner.contains("Requirements:"));
    for prompt in [&compiled.mission_md, &compiled.full_prompt] {
        assert_eq!(prompt.matches("## Autonomy and delegation").count(), 1);
        assert!(prompt.contains("Use subagents at your discretion"));
        assert!(prompt.contains("Retain responsibility for overall coherence, integration, and final verification"));
        assert_eq!(prompt.matches("## Verification").count(), 1);
        assert!(prompt.contains("pass/fail test"));
        assert!(prompt.contains("actual user flow"));
        assert!(prompt.contains("expected and observed results and any gaps"));
    }
}

#[test]
fn repo_and_playbook_harness_exports_are_lean() {
    let repo = sample_repo();
    let playbook = sample_playbook();

    let agents = render_agents_md(&repo);
    assert!(agents.starts_with("# AGENTS.md — ShipDeck"));
    assert!(agents.contains("Generated by ShipDeck"));
    assert!(agents.contains("Sensitive Paths"));
    assert!(agents.contains("Environment Constraints"));
    assert!(agents.contains("Verification Guidance"));
    assert!(!agents.contains(&repo.conventions));
    assert!(!agents.contains("Subagent"));
    assert!(!agents.contains("Model Policy"));

    let mut playbook = playbook;
    playbook.instructions = "Use {{REPO_NAME}} and {{VERIFICATION_GUIDANCE}}.".into();
    playbook.description = "Reusable guidance\r\nfor this repository.".into();
    playbook.checklist[0] = "Check {{REPO_NAME}}.".into();
    playbook.output_notes = "Report {{REPO_NAME}}.".into();
    let (skill_path, skill) = render_claude_skill(&playbook, Some(&repo));
    assert_eq!(skill_path, ".claude/skills/feature-build/SKILL.md");
    assert!(skill.contains("name: feature-build"));
    assert!(skill.contains("description: \"Reusable guidance  for this repository.\""));
    assert!(skill.contains("Use ShipDeck and Run the CI checks."));
    assert!(skill.contains("- [ ] Check ShipDeck."));
    assert!(skill.contains("Report ShipDeck."));
    assert!(skill.contains("## Checklist"));
    assert!(skill.contains("Fresh-Context Review"));
    assert!(skill.contains("Expected Summary"));
    assert!(!skill.contains("## Repository Context"));
    assert!(!skill.contains("# AGENTS.md"));

    let (rule_path, rule) = render_cursor_rule(&repo);
    assert_eq!(rule_path, ".cursor/rules/shipdeck.mdc");
    assert!(rule.contains("alwaysApply: true"));
    assert!(rule.contains("Generated by ShipDeck"));
    assert!(!rule.contains("Subagent"));

    let mut blank_name_repo = RepoProfile {
        name: "  ".into(),
        ..Default::default()
    };
    blank_name_repo.slug = "empty-repo".into();
    let (_, blank_rule) = render_cursor_rule(&blank_name_repo);
    assert!(blank_rule.contains("Repository guidance for this repository"));
}

#[test]
fn mission_duplicate_and_follow_up_carry_the_useful_plan_context() {
    let playbook = sample_playbook();
    let mission = Mission {
        title: "Original".into(),
        repo_id: Some(Uuid::new_v4()),
        playbook_id: Some(playbook.id),
        fresh_review: true,
        plan_before_editing: true,
        non_goals: vec!["No unrelated cleanup.".into()],
        reference_files: vec!["src/lib.rs".into()],
        resource_budget: "Keep it short.".into(),
        extra_checks: vec!["Verify the result.".into()],
        ..Default::default()
    };
    let duplicate = Mission::duplicate_task(
        std::slice::from_ref(&mission),
        mission.id,
        std::slice::from_ref(&playbook),
    )
    .unwrap();
    assert_ne!(duplicate.id, mission.id);
    assert_eq!(duplicate.playbook_id, mission.playbook_id);
    assert!(duplicate.fresh_review && duplicate.plan_before_editing);
    assert_eq!(duplicate.non_goals, mission.non_goals);
    assert_eq!(duplicate.reference_files, mission.reference_files);
    assert_eq!(duplicate.resource_budget, mission.resource_budget);

    let series = Uuid::new_v4();
    let next = mission.create_next_pass(2, series);
    assert_eq!(next.playbook_id, mission.playbook_id);
    assert!(next.fresh_review && next.plan_before_editing);
    assert_eq!(next.non_goals, mission.non_goals);
    assert_eq!(next.reference_files, mission.reference_files);
    assert_eq!(next.carried_checks[0].text, "Verify the result.");
    assert_eq!(next.series_id, Some(series));
}

#[test]
fn duplicating_any_selection_merges_the_entire_task_in_pass_order() {
    let first = Mission {
        extra_checks: vec!["Build".into()],
        notes: "First".into(),
        non_goals: vec!["No redesign".into()],
        ..Default::default()
    };
    let mut second = first.create_next_pass(2, first.id);
    second.extra_checks = vec!["Test".into()];
    second.pass_handoff_note = "Handoff".into();
    second.notes = "Second".into();
    second.non_goals.clear();
    second.active_chip_ids.push("docs".into());
    let mut third = second.create_next_pass(3, first.id);
    third.carried_checks.clear();
    third.extra_checks = vec![" Test ".into(), "Ship".into()];
    third.notes = "Third".into();
    third.since_ref = "HEAD~1".into();
    third.reference_files.push("README.md".into());
    third.repo_id = Some(Uuid::new_v4());
    third.playbook_id = Some(Uuid::new_v4());
    let unrelated = Mission {
        extra_checks: vec!["Unrelated".into()],
        ..Default::default()
    };
    let passes = [third, unrelated, first, second];
    for selected in [&passes[0], &passes[2], &passes[3]] {
        let copy = Mission::duplicate_task(&passes, selected.id, &[]).unwrap();
        assert_eq!(copy.pass_number, 1);
        assert_eq!(copy.series_id, None);
        assert_eq!(copy.repo_id, passes[0].repo_id);
        assert_eq!(copy.playbook_id, passes[0].playbook_id);
        assert_eq!(copy.extra_checks, ["Build", "Test", "Ship"]);
        assert_eq!(copy.notes, "First\n\nHandoff\nSecond\n\nThird");
        assert_eq!(copy.non_goals, ["No redesign"]);
        assert_eq!(copy.active_chip_ids, ["docs"]);
        assert_eq!(copy.reference_files, ["README.md"]);
        assert!(copy.carried_checks.is_empty() && copy.carried_notes.is_empty());
        assert!(copy.since_ref.is_empty() && copy.pass_handoff_note.is_empty());
    }
}

#[test]
fn report_inbox_ingestion_and_follow_up_fix_pass_keep_report_details() {
    let temp = TempDir::new("report_inbox");
    let storage = StorageManager::with_root(&temp.0);
    let mission = Mission {
        title: "Review mission".into(),
        status: MissionStatus::Reviewing,
        ..Default::default()
    };
    let mut missions = vec![mission.clone()];
    fs::create_dir_all(storage.report_inbox_dir()).expect("create inbox");
    let inbox = storage.report_inbox_dir().join("review.toml");
    fs::write(
        &inbox,
        format!(
            "mission_id = \"{}\"\nagent = \"Agent\"\nverdict = \"request_changes\"\nsummary = \"One confirmed defect\"\nsuggested_verification = {{ check = \"Run integration tests with Redis.\", replaces = \"Run tests\" }}\n\n[[findings]]\nseverity = \"major\"\ntitle = \"Inline line number\"\nfile = \"src/input.rs:42\"\ndetails = \"Parsed from file:line.\"\n",
            mission.id
        ),
    )
    .expect("write report inbox item");
    assert_eq!(storage.ingest_report_inbox(&mut missions), 1);
    assert!(!inbox.exists());
    let suggestion = &missions[0].reports[0].suggested_verifications[0];
    assert_eq!(suggestion.check, "Run integration tests with Redis.");
    assert_eq!(suggestion.replaces.as_deref(), Some("Run tests"));
    assert_eq!(missions[0].reports.len(), 1);
    assert_eq!(
        missions[0].reports[0].findings[0].file.as_deref(),
        Some("src/input.rs")
    );
    assert_eq!(missions[0].reports[0].findings[0].line, Some(42));

    // Verify that the compiled report-back TOML template is directly ingestible.
    let template_mission = Mission {
        title: "Template ingestion".into(),
        include_report_instructions: true,
        ..Default::default()
    };
    let compiled = compile_mission(
        &template_mission,
        None,
        None,
        &[],
        &temp.0.join("missions"),
        &storage.report_inbox_dir(),
        Timestamp::now(),
    );
    let toml_start = compiled
        .mission_md
        .find("```toml\n")
        .expect("toml fence start")
        + "```toml\n".len();
    let toml_end = compiled.mission_md[toml_start..]
        .find("\n```")
        .expect("toml fence end");
    let template_toml = &compiled.mission_md[toml_start..toml_start + toml_end];
    let short_id: String = template_mission.id.to_string().chars().take(8).collect();
    let template_path = storage
        .report_inbox_dir()
        .join(format!("report-{short_id}.toml"));
    fs::write(&template_path, template_toml).expect("write compiled template toml");
    let mut template_missions = vec![template_mission];
    assert_eq!(storage.ingest_report_inbox(&mut template_missions), 1);
    assert!(!template_path.exists());
    assert_eq!(template_missions[0].reports.len(), 1);
    assert_eq!(template_missions[0].reports[0].verdict, ReportVerdict::Approve);
    assert_eq!(template_missions[0].reports[0].findings.len(), 1);
    assert_eq!(template_missions[0].reports[0].findings[0].line, Some(42));

    let report = AgentReport {
        agent: "Agent".into(),
        verdict: ReportVerdict::RequestChanges,
        summary: "Fix the verified issue.".into(),
        findings: vec![ReportFinding {
            title: "Missing validation".into(),
            file: Some("src/input.rs".into()),
            line: Some(12),
            details: "Reject an empty token.".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let playbook = sample_playbook();
    let follow_up = mission.from_report_findings(&report, &[playbook]);
    assert!(follow_up.title.starts_with("Follow-up:"));
    assert!(follow_up.extra_checks[0].contains("Missing validation"));
    assert!(follow_up.reference_files.iter().any(|file| file == "src/input.rs"));

    let series_id = mission.group_key();
    let fix_pass = mission.next_pass_from_report(&report, 2, series_id);
    assert_eq!(fix_pass.series_id, Some(series_id));
    assert_eq!(fix_pass.group_key(), series_id);
    assert_eq!(fix_pass.effective_pass_number(), 2);
    assert_eq!(fix_pass.title, mission.title);
    assert!(fix_pass.extra_checks[0].contains("Missing validation"));
    assert!(fix_pass.reference_files.iter().any(|file| file == "src/input.rs"));
    assert!(fix_pass.pass_handoff_note.contains("Fix the verified issue."));
}

#[test]
fn external_reports_merge_under_the_mission_store_contract() {
    let temp = TempDir::new("external_report_merge");
    let storage = StorageManager::with_root(&temp.0);
    let mission = Mission::default();
    storage
        .save_missions(std::slice::from_ref(&mission))
        .expect("write initial mission index");
    let mut disk_mission = mission.clone();
    disk_mission.reports.push(AgentReport {
        agent: "Agent".into(),
        summary: "External report".into(),
        ..Default::default()
    });
    storage
        .save_missions(&[disk_mission])
        .expect("write report from external process");

    let mut in_memory = vec![mission];
    assert_eq!(storage.merge_external_mission_reports(&mut in_memory), 1);
    assert_eq!(in_memory[0].reports.len(), 1);
    assert_eq!(in_memory[0].reports[0].summary, "External report");
    assert_eq!(storage.merge_external_mission_reports(&mut in_memory), 0);
}

#[test]
fn compile_mission_preserves_repo_guidance_and_omits_empty_sections() {
    let mut repo = sample_repo();
    repo.has_agents_md = false;
    repo.conventions = "Follow {{REPO_NAME}} conventions.\n\nKeep changes minimal.".into();
    repo.architecture_notes = "Architecture for {{REPO_NAME}}:\n- Keep UI in src/ui.".into();
    repo.verification_notes = "Run the documented checks.".into();
    repo.commands.build = "cargo build --locked".into();
    let playbook = Playbook {
        name: "   ".into(),
        instructions: "Work in {{REPO_NAME}}.".into(),
        ..Default::default()
    };
    let mission = Mission {
        title: "Context regression".into(),
        repo_id: Some(repo.id),
        playbook_id: Some(playbook.id),
        reference_files: vec!["{{REPO_NAME}}/src/lib.rs".into()],
        non_goals: vec!["Do not refactor {{REPO_NAME}}.".into()],
        ..Default::default()
    };
    let compiled = compile_mission(
        &mission,
        Some(&repo),
        Some(&playbook),
        &[],
        &std::env::temp_dir(),
        &std::env::temp_dir(),
        Timestamp::now(),
    );

    assert!(!compiled.mission_md.contains("Follow ShipDeck conventions."));
    assert!(!compiled.mission_md.contains("Keep changes minimal."));
    assert!(compiled.mission_md.contains("Architecture for ShipDeck:"));
    assert!(compiled.mission_md.contains("cargo build --locked"));
    assert!(compiled.mission_md.contains("Run the documented checks."));
    assert!(compiled.mission_md.contains("`ShipDeck/src/lib.rs`"));
    assert!(compiled.mission_md.contains("Do not refactor ShipDeck."));
    assert!(compiled.mission_md.contains("## Playbook\n"));
    assert!(!compiled.mission_md.contains("## Playbook: \n"));
    assert!(!compiled.mission_md.contains("## Goals & Requirements"));

    let mut repo_with_agents = repo.clone();
    repo_with_agents.has_agents_md = true;
    let with_agents = compile_mission(
        &mission,
        Some(&repo_with_agents),
        Some(&playbook),
        &[],
        &std::env::temp_dir(),
        &std::env::temp_dir(),
        Timestamp::now(),
    );
    assert!(with_agents.mission_md.contains("AGENTS.md"));
    assert!(!with_agents.mission_md.contains("Follow ShipDeck conventions."));
    assert!(!with_agents.mission_md.contains("Architecture for ShipDeck:"));

    let mut no_context = Mission {
        title: "Minimal".into(),
        repo_id: Some(repo.id),
        ..Default::default()
    };
    no_context.reference_files.clear();
    let empty = compile_mission(
        &no_context,
        Some(&repo),
        None,
        &[],
        &std::env::temp_dir(),
        &std::env::temp_dir(),
        Timestamp::now(),
    );
    assert!(!empty.mission_md.contains("## Context"));
    assert!(!empty.mission_md.contains("## Goals & Requirements"));

    repo.verification_notes.clear();
    repo.commands = RepoCommands::default();
    no_context.attached_ci_workflows = vec![".github/workflows/ci.yml".into()];
    let fallback = compile_mission(
        &no_context,
        Some(&repo),
        None,
        &[],
        &std::env::temp_dir(),
        &std::env::temp_dir(),
        Timestamp::now(),
    );
    assert_eq!(fallback.mission_md.matches(".github/workflows/ci.yml").count(), 1);
    no_context.attached_ci_workflows.clear();
    let generic_fallback = compile_mission(
        &no_context,
        Some(&repo),
        None,
        &[],
        &std::env::temp_dir(),
        &std::env::temp_dir(),
        Timestamp::now(),
    );
    assert!(generic_fallback.mission_md.contains(
        "Check the requested outcome"
    ));
}

#[test]
fn legacy_settings_stats_and_chrono_missions_load_cleanly() {
    let temp = TempDir::new("legacy_formats");
    let storage = StorageManager::with_root(&temp.0);
    fs::write(
        storage.settings_path(),
        r#"
schema_version = 1

[data]
theme = "Light"
mcp_autostart = true
mcp_port = 7457
"#,
    )
    .expect("write legacy settings");
    fs::write(
        temp.0.join("stats.toml"),
        "schema_version = 1\n[data]\ncleared_today = 3\n",
    )
    .expect("write ignored legacy stats");
    fs::write(
        storage.missions_index_path(),
        r#"
schema_version = 1

[[data.items]]
id = "00000005-0000-4000-8000-000000000099"
title = "Legacy chrono mission"
status = "Done"
created_at = "2026-11-24T10:15:30.123456789Z"
dispatched_at = "2026-11-24T10:20:00+00:00"
completed_at = "2026-11-24T11:00:00Z"

[[data.items.reports]]
id = "00000006-0000-4000-8000-000000000099"
created_at = "2026-11-24T10:45:12.5Z"
agent = "Verifier"
verdict = "Approve"
summary = "Looks good"
"#,
    )
    .expect("write legacy chrono missions");

    let (data, warnings) = storage.load_or_seed().expect("load legacy stores");
    assert!(warnings.is_empty(), "unexpected legacy warnings: {warnings:?}");
    assert_eq!(data.settings.theme, ThemeMode::Light);
    assert_eq!(legacy_app_name_for_mode(false), "SquadDeck");
    assert_eq!(legacy_app_name_for_mode(true), "SquadDeck-dev");
    assert_eq!(data.missions.len(), 1);
    let mission = &data.missions[0];
    assert_eq!(mission.title, "Legacy chrono mission");
    assert_eq!(
        mission.created_at,
        "2026-11-24T10:15:30.123456789Z".parse::<Timestamp>().unwrap()
    );
    assert_eq!(
        mission.dispatched_at,
        Some("2026-11-24T10:20:00Z".parse::<Timestamp>().unwrap())
    );
    assert_eq!(mission.reports[0].verdict, ReportVerdict::Approve);
    assert!(
        !fs::read_dir(&temp.0)
            .expect("scan legacy backups")
            .filter_map(Result::ok)
            .any(|entry| entry.file_name().to_string_lossy().contains("stats.toml.bak"))
    );
}

#[test]
fn general_work_mission_compiles_without_pr_review_assumptions() {
    let repo = sample_repo();
    let mut mission = Mission {
        title: "General engineering task".into(),
        repo_id: Some(repo.id),
        extra_checks: vec!["Keep behavior backward-compatible.".into()],
        notes: "Preserve the existing public API.".into(),
        since_ref: "abc123".into(),
        ..Default::default()
    };
    let first_pass_id = mission.id;
    mission.carried_notes.push(CarriedNote {
        from_pass: 1,
        text: "The previous pass added a regression case.".into(),
    });
    let compiled = compile_mission(
        &mission,
        Some(&repo),
        None,
        &[],
        &std::env::temp_dir(),
        &std::env::temp_dir(),
        Timestamp::now(),
    );
    assert!(compiled.mission_md.contains("## Context"));
    assert!(compiled.mission_md.contains("Focus on changes since `abc123`."));
    assert!(compiled.mission_md.contains("The previous pass added a regression case."));
    assert!(!compiled.mission_md.contains("PR review"));

    let mut next = mission.create_next_pass(2, first_pass_id);
    next.carried_checks[0].disposition = CarriedDisposition::VerifyFix;
    next.carried_checks.push(CarriedCheck {
        text: "This issue is settled.".into(),
        from_pass: 1,
        disposition: CarriedDisposition::Settled,
    });
    let next_prompt = compile_mission(
        &next,
        Some(&repo),
        None,
        &[],
        &std::env::temp_dir(),
        &std::env::temp_dir(),
        Timestamp::now(),
    );
    assert!(next_prompt.one_liner.contains("Follow-up"));
    assert!(next_prompt.full_prompt.contains("[Verify Fix]"));
    assert!(next_prompt.mission_md.contains("[Verify Fix]"));
    assert!(!next_prompt.mission_md.contains("This issue is settled."));
}

#[test]
fn local_repo_worktree_detection_prompt_compilation_and_toml_compat() {
    let temp = TempDir::new("repo_inspection");
    let repo_path = temp.0.join("demo-repo");
    let worktree_path = temp.0.join("demo-feature");
    let admin_path = repo_path.join(".git/worktrees/demo-feature");
    fs::create_dir_all(repo_path.join(".git/refs/remotes/origin")).expect("create git metadata");
    fs::create_dir_all(repo_path.join(".git/refs/heads")).expect("create git branch refs");
    fs::create_dir_all(&worktree_path).expect("create linked checkout");
    fs::write(repo_path.join(".git/HEAD"), "ref: refs/heads/main\n").expect("write main HEAD");
    fs::write(
        repo_path.join(".git/refs/remotes/origin/HEAD"),
        "ref: refs/remotes/origin/main\n",
    )
    .expect("write remote HEAD");
    fs::write(repo_path.join("Cargo.toml"), "[package]\nname = \"demo-repo\"\n")
        .expect("write Rust manifest");
    fs::write(repo_path.join("AGENTS.md"), "# Repository rules\n").expect("write instructions");
    fs::create_dir_all(repo_path.join(".github/workflows")).expect("create CI folder");
    fs::write(repo_path.join(".github/workflows/ci.yml"), "name: CI\n").expect("write CI");
    fs::create_dir_all(&admin_path).expect("create worktree admin");
    fs::write(
        worktree_path.join(".git"),
        format!("gitdir: {}\n", admin_path.display()),
    )
    .expect("write worktree git pointer");
    fs::write(admin_path.join("commondir"), "../..\n").expect("write common git dir");
    fs::write(
        admin_path.join("gitdir"),
        format!("{}\n", worktree_path.join(".git").display()),
    )
    .expect("write worktree back pointer");
    fs::write(
        admin_path.join("HEAD"),
        "ref: refs/heads/feature/demo\n",
    )
    .expect("write worktree branch");
    fs::write(worktree_path.join("Cargo.toml"), "[package]\nname = \"demo-repo\"\n")
        .expect("write worktree manifest");
    fs::write(worktree_path.join("AGENTS.md"), "# Repository rules\n")
        .expect("write worktree instructions");
    fs::create_dir_all(worktree_path.join(".github/workflows"))
        .expect("create worktree CI folder");
    fs::write(
        worktree_path.join(".github/workflows/ci.yml"),
        "name: CI\n",
    )
    .expect("write worktree CI");

    let inspection = inspect_local_repo(&repo_path).expect("inspect local repo");
    assert!(inspection.has_agents_md);
    assert!(inspection.tech_stack.iter().any(|tag| tag == "Rust"));
    assert_eq!(inspection.ci_workflows, vec![".github/workflows/ci.yml"]);
    let workspace = inspect_git_workspace(&worktree_path).expect("inspect linked worktree");
    assert!(workspace.is_git_repo);
    assert_eq!(workspace.repo_name, "demo-repo");
    assert!(workspace.worktrees.iter().any(|worktree| {
        worktree.path == worktree_path && worktree.branch.as_deref() == Some("feature/demo")
    }));

    let mut mission = Mission::default();
    workspace.apply_to_mission(&mut mission, &worktree_path, None);
    let compiled = compile_mission(
        &mission,
        None,
        None,
        &[],
        &std::env::temp_dir(),
        &std::env::temp_dir(),
        Timestamp::now(),
    );
    assert!(compiled.mission_md.contains("feature/demo"));
    assert!(compiled.mission_md.contains("AGENTS.md"));
    assert!(compiled.mission_md.contains(".github/workflows/ci.yml"));
}

#[test]
fn report_cli_locks_storage_and_snooze_features_remain_persisted() {
    let temp = TempDir::new("report_cli");
    let storage = StorageManager::with_root(&temp.0);
    let mission = Mission {
        title: "Report CLI target".into(),
        ..Default::default()
    };
    storage
        .save_missions(std::slice::from_ref(&mission))
        .expect("save target mission");
    let args = vec![
        "--mission".into(),
        mission.id.to_string(),
        "--agent".into(),
        "Agent".into(),
        "--verdict".into(),
        "request_changes".into(),
        "--summary".into(),
        "A confirmed issue".into(),
        "--finding".into(),
        "major|Short title|src/lib.rs:42|Details".into(),
    ];
    let output = run_report_command(&storage, &args).expect("submit structured report");
    assert!(output.contains("Attached Needs Follow-up report"));
    assert!(output.contains(&format!("to task {}", mission.id)));
    assert!(!storage.missions_lock_path().exists());

    // Also verify the primary `--task` flag and `task_id` TOML key work alongside `--mission` / `mission_id`.
    let task_flag_args = vec![
        "--task".into(),
        mission.id.to_string(),
        "--verdict".into(),
        "complete".into(),
        "--summary".into(),
        "Follow-up verified".into(),
    ];
    let task_output = run_report_command(&storage, &task_flag_args).expect("submit with --task");
    assert!(task_output.contains("Attached Complete report"));

    let (parsed_id, parsed_report) = shipdeck::report_cli::parse_inbox_report_toml(&format!(
        "task_id = \"{}\"\nverdict = \"complete\"\nsummary = \"Task TOML works\"\n",
        mission.id
    ))
    .expect("parse task_id TOML");
    assert_eq!(parsed_id, mission.id.to_string());
    assert_eq!(parsed_report.summary, "Task TOML works");

    let persisted = storage.load_missions().expect("load reported mission");
    assert_eq!(persisted[0].reports.len(), 2);
    assert_eq!(persisted[0].reports[0].agent, "Agent");
    assert_eq!(persisted[0].reports[0].findings[0].severity, FindingSeverity::Major);
    assert_eq!(
        persisted[0].reports[0].findings[0].file.as_deref(),
        Some("src/lib.rs")
    );
    assert_eq!(persisted[0].reports[0].findings[0].line, Some(42));
}

#[test]
fn mission_snooze_persists_round_trip() {
    let temp = TempDir::new("mission_snooze");
    let storage = StorageManager::with_root(&temp.0);
    let until: Timestamp = "2026-12-14T09:00:00Z".parse().expect("valid wake time");
    let mission = Mission {
        title: "Snoozed mission".into(),
        snoozed_until: Some(until),
        ..Default::default()
    };
    storage
        .save_missions(std::slice::from_ref(&mission))
        .expect("persist snooze");
    let loaded = storage.load_missions().expect("reload snooze");
    assert_eq!(loaded, vec![mission.clone()]);
    assert_eq!(loaded[0].snoozed_until, Some(until));
    assert!(loaded[0].is_snoozed_at(Timestamp::from_second(until.as_second() - 1).unwrap()));
    assert_eq!(
        Mission::duplicate_task(&loaded, mission.id, &[])
            .unwrap()
            .snoozed_until,
        None
    );
    assert_eq!(mission.create_next_pass(2, mission.id).snoozed_until, None);
}

#[test]
fn snooze_presets_sort_dedupe_and_validate_custom_wake_times() {
    let morning = utc_zoned(2026, 12, 10, 9, 0);
    let presets = resolve_snooze_presets(&morning);
    assert_eq!(presets.last().map(|preset| preset.label.as_str()), Some("Indefinitely"));
    assert!(is_indefinite_snooze(presets.last().unwrap().snoozed_until));
    let finite: Vec<_> = presets
        .iter()
        .filter(|preset| !is_indefinite_snooze(preset.snoozed_until))
        .collect();
    assert!(finite.windows(2).all(|pair| pair[0].snoozed_until <= pair[1].snoozed_until));
    let wake_minutes: HashSet<_> = finite
        .iter()
        .map(|preset| preset.snoozed_until.as_second().div_euclid(60))
        .collect();
    assert_eq!(wake_minutes.len(), finite.len());
    assert!(presets.iter().any(|preset| preset.label == "This evening"));

    let until = resolve_custom_date_time("2026-12-14", "14:30", &morning)
        .expect("resolve custom date and time");
    assert_eq!(format_wake_summary(until, &morning), "Mon, Dec 14 at 2:30 PM");
    assert_eq!(
        format_snoozed_until_phrase(indefinite_snooze_until(), &morning),
        "Snoozed indefinitely"
    );
    assert!(resolve_custom_date_time("2026-02-30", "10:00", &morning).is_err());
    let now = morning.timestamp();
    let after_45 = resolve_custom_duration("45", DurationUnit::Minutes, now)
        .expect("resolve duration");
    assert_eq!(after_45.as_second(), now.as_second() + 45 * 60);
    assert!(resolve_custom_duration("0", DurationUnit::Minutes, now).is_err());
    assert_eq!(
        snooze_wake_label(after_45, now),
        "45m"
    );
}

#[test]
fn app_directory_names_keep_debug_release_isolation() {
    assert_eq!(default_app_name_for_mode(true), "ShipDeck-dev");
    assert_eq!(default_app_name_for_mode(false), "ShipDeck");
}

#[test]
fn mission_last_step_round_trips_and_stays_backwards_compatible() {
    use shipdeck::model::WizardStep;

    let temp = TempDir::new("last_step_compat");
    let storage = StorageManager::with_root(&temp.0);

    // 1. Legacy mission without `last_step` deserializes with `last_step == None`.
    let legacy = Mission {
        title: "Legacy mission".into(),
        last_step: None,
        ..Default::default()
    };
    let saved = Mission {
        title: "Saved step mission".into(),
        last_step: Some(WizardStep::Step2Checks),
        ..Default::default()
    };
    storage
        .save_missions(&[legacy.clone(), saved.clone()])
        .expect("save missions");

    let raw = std::fs::read_to_string(storage.missions_index_path()).expect("read missions.toml");
    // `last_step = None` is omitted from TOML.
    assert!(raw.contains("last_step = \"Step2Checks\""));

    let loaded = storage.load_missions().expect("reload missions");
    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded[0].last_step, None);
    assert_eq!(loaded[1].last_step, Some(WizardStep::Step2Checks));
}

#[test]
fn report_verdict_and_mission_ref_support_generic_and_pr_workflows() {
    assert_eq!(ReportVerdict::parse("complete"), Some(ReportVerdict::Approve));
    assert_eq!(ReportVerdict::parse("ready"), Some(ReportVerdict::Approve));
    assert_eq!(ReportVerdict::parse("approve"), Some(ReportVerdict::Approve));
    assert_eq!(
        ReportVerdict::parse("needs_follow_up"),
        Some(ReportVerdict::RequestChanges)
    );
    assert_eq!(
        ReportVerdict::parse("request_changes"),
        Some(ReportVerdict::RequestChanges)
    );
    assert_eq!(ReportVerdict::parse("note"), Some(ReportVerdict::Comment));
    assert_eq!(ReportVerdict::parse("comment"), Some(ReportVerdict::Comment));
    assert_eq!(ReportVerdict::parse("blocked"), Some(ReportVerdict::Blocked));

    let pr_mission = Mission {
        pr_ref: "#123".into(),
        ..Default::default()
    };
    assert_eq!(pr_mission.display_label(&[], "New Task"), "PR #123");

    let task_mission = Mission {
        pr_ref: "ENG-456".into(),
        ..Default::default()
    };
    assert_eq!(task_mission.display_label(&[], "New Task"), "ENG-456");
}

#[test]
fn reference_images_are_scoped_to_managed_storage() {
    use shipdeck::storage::reference_images::{markdown, parse_line, save, thumbnail};

    let temp = TempDir::new("attachments with spaces");
    let storage = StorageManager::with_root(&temp.0);
    let oversized = egui::ColorImage::filled([8193, 1], egui::Color32::BLACK);
    assert!(save(&temp.0, &oversized).is_err());
    let image = egui::ColorImage::filled([8, 8], egui::Color32::WHITE);
    let path = save(&temp.0, &image).unwrap();
    assert!(thumbnail(&temp.0, &path).is_ok());
    let mut task = Mission {
        extra_checks: vec![markdown(&path)],
        ..Default::default()
    };
    assert_eq!(task.display_label(&[], "Task"), "Reference image");
    task.extra_checks[0].insert_str(0, "Match this icon.\n\n");
    assert_eq!(task.display_label(&[], "Task"), "Match this icon.");
    let external = temp.0.join(path.file_name().unwrap());
    fs::copy(&path, &external).unwrap();
    assert!(parse_line(&temp.0, &markdown(&external)).is_none());
    assert!(thumbnail(&temp.0, &external).is_err());
    storage.clear_all_data().unwrap();
    assert!(!path.exists());
    assert!(external.exists());
}

#[test]
fn selective_findings_follow_up_pass_carries_only_chosen_findings() {
    use shipdeck::ShipDeckApp;
    use shipdeck::ui::theme::ThemeTokens;

    let temp = TempDir::new("selective_findings");
    let storage = StorageManager::with_root(&temp.0);
    let report = AgentReport {
        id: Uuid::new_v4(),
        agent: "Reviewer".into(),
        verdict: ReportVerdict::RequestChanges,
        summary: "Three findings discovered.".into(),
        suggested_verifications: Vec::new(),
        findings: vec![
            ReportFinding {
                severity: FindingSeverity::Blocker,
                title: "Fix SQL injection".into(),
                file: Some("src/db.rs".into()),
                line: Some(14),
                details: "Use parameterized query".into(),
            },
            ReportFinding {
                severity: FindingSeverity::Major,
                title: "Handle empty payload".into(),
                file: Some("src/api.rs".into()),
                line: Some(88),
                details: "Return 400".into(),
            },
            ReportFinding {
                severity: FindingSeverity::Minor,
                title: "Rename helper".into(),
                file: Some("src/util.rs".into()),
                line: Some(9),
                details: "Clarify intent".into(),
            },
        ],
        created_at: Timestamp::now(),
    };
    let report_id = report.id;
    let mission = Mission {
        title: "API hardening".into(),
        extra_checks: vec!["Audit input validation".into()],
        reports: vec![report],
        status: MissionStatus::Dispatched,
        ..Default::default()
    };
    let mission_id = mission.id;
    let data = AppData {
        missions: vec![mission],
        ..Default::default()
    };
    storage.save_all(&data).expect("save seed");

    let mut app = ShipDeckApp::new(storage);
    let tokens = ThemeTokens::dark();
    let next_id = app
        .start_fix_pass_from_report_selection(mission_id, report_id, &[0, 2], &tokens)
        .expect("create selective follow-up pass");

    let next_pass = app
        .data
        .missions
        .iter()
        .find(|m| m.id == next_id)
        .expect("new follow-up pass exists");
    let joined = next_pass.extra_checks.join("\n");
    assert!(joined.contains("Fix SQL injection"), "expected finding 0: {joined}");
    assert!(joined.contains("Rename helper"), "expected finding 2: {joined}");
    assert!(
        !joined.contains("Handle empty payload"),
        "finding 1 should have been excluded: {joined}"
    );
    assert!(next_pass.reference_files.iter().any(|f| f == "src/db.rs"));
    assert!(next_pass.reference_files.iter().any(|f| f == "src/util.rs"));
    assert!(!next_pass.reference_files.iter().any(|f| f == "src/api.rs"));
}

#[test]
fn brief_identity_tracks_untitled_work_and_distinguishes_matching_titles() {
    let tmp = TempDir::new("brief_identity");
    let now = Timestamp::now();
    let compile = |task: &Mission| compile_mission(task, None, None, &[], &tmp.0, &tmp.0, now);
    let mut task = Mission {
        extra_checks: vec![
            "Keep notes when switching\n![Reference image](</local/private.png>)".into(),
        ],
        ..Default::default()
    };
    let brief = compile(&task);
    assert!(brief.one_liner.contains("Keep notes when switching"));
    assert!(!brief.one_liner.contains("private.png"));
    assert!(
        brief
            .mission_md
            .starts_with("# Task: Keep notes when switching\n")
    );
    task.title = "Shared task title".repeat(12);
    let mut other = task.clone();
    other.id = Uuid::new_v4();
    let first_path = compile(&task).mission_file_path;
    assert_ne!(first_path, compile(&other).mission_file_path);
    assert_eq!(first_path, compile(&task).mission_file_path);
    assert!(first_path.file_name().unwrap().len() <= 80);
}

#[test]
fn staging_never_removes_replaced_unmatched_or_partial_reports() {
    let tmp = TempDir::new("drop_replacement");
    let storage = StorageManager::with_root(&tmp.0);
    let mut tasks = [Mission::default()];
    let inbox = storage.report_inbox_dir();
    fs::create_dir_all(&inbox).unwrap();
    let drop = inbox.join("reply.toml");
    let reply = format!("task_id = \"{}\"\nsummary = \"First\"", tasks[0].id);
    fs::write(&drop, &reply).unwrap();
    fs::write(inbox.join("partial.toml"), "summary = \"").unwrap();
    fs::write(
        inbox.join("other.toml"),
        format!("task_id = \"{}\"", Uuid::new_v4()),
    )
    .unwrap();
    storage
        .with_missions_lock(|| {
            let batch = storage.stage_report_inbox(&mut tasks);
            assert_eq!(batch.added, 1);
            fs::write(&drop, reply.replace("First", "Second")).unwrap();
            storage.save_missions(&tasks)?;
            batch.acknowledge();
            Ok(())
        })
        .unwrap();
    assert_eq!(fs::read_dir(&inbox).unwrap().count(), 3);
    assert!(fs::read_to_string(&drop).unwrap().contains("Second"));
    assert_eq!(
        storage.load_missions().unwrap()[0].reports[0].summary,
        "First"
    );
}
