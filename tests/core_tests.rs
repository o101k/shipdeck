use std::fs;
use std::path::PathBuf;

use jiff::{Timestamp, civil::Date};
use uuid::Uuid;

use shipdeck::compiler::{
    compile_mission, render_agents_md, render_claude_skill, render_cursor_rule,
};
use shipdeck::model::{
    AgentReport, CarriedCheck, CarriedDisposition, CarriedNote, FocusChip, Mission, MissionMode,
    MissionStatus, Playbook, RepoCommands, RepoProfile, ReportFinding, ReportVerdict,
};
use shipdeck::presets::{focus_chips_catalog, seed_initial_data, starter_playbooks_catalog};
use shipdeck::storage::toml_store::{
    CURRENT_SCHEMA_VERSION, load_toml_safe, write_toml_atomic,
};
use shipdeck::storage::{
    AppData, DirtyStores, StorageManager, default_app_name_for_mode,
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
fn daily_backups_locks_and_fresh_cleanup_preserve_storage_invariants() {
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

    for legacy in ["stats.toml", "blueprints.toml", "templates.toml"] {
        fs::write(temp.0.join(legacy), "legacy").expect("write legacy marker");
    }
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
}

#[test]
fn corrupt_toml_is_backed_up_and_atomic_round_trip_works() {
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
fn legacy_directory_migration_copies_current_stores_without_removing_source() {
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

    assert!(
        migrate_legacy_data_dir_if_needed(&legacy, &target).expect("migrate current store files")
    );
    assert!(legacy.join("repos.toml").exists());
    assert!(target.join("repos.toml").exists());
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
    let compiled = compile_mission(
        &mission,
        Some(&repo),
        Some(&playbook),
        &chips,
        &std::env::temp_dir(),
        Timestamp::now(),
    );

    assert!(compiled.mission_md.starts_with("# Mission: Improve review output"));
    assert!(compiled.mission_md.contains("## Goals & Requirements"));
    assert!(compiled.mission_md.contains("[Verify Fix] Verify token redaction."));
    assert!(compiled.mission_md.contains("## Starting Files & Entrypoints"));
    assert!(compiled.mission_md.contains("## Out of Scope"));
    assert!(compiled.mission_md.contains("## Focus Areas"));
    assert!(compiled.mission_md.contains("## Playbook: Feature Build"));
    assert!(compiled.mission_md.contains("## Repository Context"));
    assert!(compiled.mission_md.contains("## Execution Notes"));
    assert!(compiled.mission_md.contains("Fresh-Context Review"));
    assert!(compiled.mission_md.contains("shipdeck report --mission"));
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
    assert!(compiled.one_liner.contains("Playbook: Feature Build"));
    assert!(compiled.one_liner.contains("Fresh review"));
    assert!(!compiled.one_liner.contains("orchestrator"));
    let dispatch_style = ["Dispatch", "Style"].concat();
    assert!(!compiled.one_liner.contains(dispatch_style.as_str()));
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
        Timestamp::now(),
    );
    assert!(!compiled.mission_md.contains("## Execution Notes"));
    assert!(compiled.mission_md.contains("workspace"));
    assert!(compiled.one_liner.contains("Auto-detect"));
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
    assert!(!agents.contains("Subagent"));
    assert!(!agents.contains("Model Policy"));

    let (skill_path, skill) = render_claude_skill(&playbook, Some(&repo));
    assert_eq!(skill_path, ".claude/skills/feature-build/SKILL.md");
    assert!(skill.contains("name: \"Feature Build\""));
    assert!(skill.contains("## Checklist"));
    assert!(skill.contains("Fresh-Context Review"));
    assert!(skill.contains("Expected Summary"));
    assert!(skill.contains("Repository Context"));

    let (rule_path, rule) = render_cursor_rule(&repo);
    assert_eq!(rule_path, ".cursor/rules/shipdeck.mdc");
    assert!(rule.contains("alwaysApply: true"));
    assert!(rule.contains("Generated by ShipDeck"));
    assert!(!rule.contains("Subagent"));
}

#[test]
fn mission_duplicate_and_follow_up_carry_the_useful_plan_context() {
    let playbook = sample_playbook();
    let mission = Mission {
        title: "Original".into(),
        playbook_id: Some(playbook.id),
        fresh_review: true,
        plan_before_editing: true,
        non_goals: vec!["No unrelated cleanup.".into()],
        reference_files: vec!["src/lib.rs".into()],
        resource_budget: "Keep it short.".into(),
        extra_checks: vec!["Verify the result.".into()],
        ..Default::default()
    };
    let duplicate = mission.duplicated(std::slice::from_ref(&playbook));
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
            "mission_id = \"{}\"\nagent = \"Agent\"\nverdict = \"request_changes\"\nsummary = \"One confirmed defect\"\n",
            mission.id
        ),
    )
    .expect("write report inbox item");
    assert_eq!(storage.ingest_report_inbox(&mut missions), 1);
    assert!(!inbox.exists());
    assert_eq!(missions[0].reports.len(), 1);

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
    assert!(follow_up.title.starts_with("Fix:"));
    assert!(follow_up.extra_checks[0].contains("Missing validation"));
    assert!(follow_up.reference_files.iter().any(|file| file == "src/input.rs"));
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
fn app_directory_names_keep_debug_release_isolation() {
    assert_eq!(default_app_name_for_mode(true), "ShipDeck-dev");
    assert_eq!(default_app_name_for_mode(false), "ShipDeck");
}
