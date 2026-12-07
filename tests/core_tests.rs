use std::fs;
use std::path::PathBuf;

use jiff::{Timestamp, ZonedDateTime, civil::Date};
use uuid::Uuid;

use shipdeck::compiler::{compile_mission, render_agents_md};
use shipdeck::model::{
    AutonomyLevel, DispatchStyle, Mission, MissionMode, MissionStatus, ModelHint,
    OrchestrationTemplate, RepoCommands, RepoProfile, RepoVar, StageKind, SubagentBlueprint,
    SubagentStep, ThemeMode,
};
use shipdeck::presets::{focus_chips_catalog, seed_initial_data};
use shipdeck::storage::mission_writer::mission_filename;
use shipdeck::storage::{
    AppData, StorageManager, default_app_name_for_mode, legacy_app_name_for_mode,
    migrate_legacy_data_dir_if_needed,
};
use shipdeck::storage::toml_store::{load_toml_safe, write_toml_atomic};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("shipdeck_{prefix}_{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp dir");
        Self { path: dir }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}
fn sample_step(name: &str, role: &str, badge: &str, wave: u8, stage_kind: StageKind) -> SubagentStep {
    SubagentStep {
        id: Uuid::new_v4(),
        blueprint_id: None,
        name: name.to_string(),
        role: role.to_string(),
        badge_code: badge.to_string(),
        accent_hex: "#7C5CFF".to_string(),
        wave,
        stage_kind,
        model_hint: ModelHint::Balanced,
        model_name: String::new(),
        effort: String::new(),
        objective: format!("Execute {name} responsibilities in {{{{REPO_NAME}}}}."),
        output_contract: "Concise report with file:line citations.".to_string(),
        guardrails: "Verify directly in source.".to_string(),
        can_edit_files: false,
        max_iterations: 1,
    }
}

fn sample_rust_repo(default_template_id: Option<Uuid>) -> RepoProfile {
    RepoProfile {
        id: Uuid::new_v4(),
        name: "acme-api-rust".to_string(),
        slug: "acme-api-rust".to_string(),
        local_path: None,
        remote_url: "https://github.com/org/acme-api-rust".to_string(),
        default_base_branch: String::new(),
        tech_stack: vec!["Rust".into(), "Axum".into(), "SQLx".into()],
        conventions: "Use typed domain errors with thiserror; never unwrap() in handlers."
            .to_string(),
        architecture_notes: "Hexagonal service layout in crates/.".to_string(),
        sensitive_paths: vec!["crates/api/src/auth/".into(), "migrations/".into()],
        verification_notes:
            "Run the workspace test suite, linter, and build/type checks; verify webhook & migration changes carefully."
                .to_string(),
        commands: RepoCommands::default(),
        custom_vars: vec![
            RepoVar {
                key: "SERVICE_PORT".to_string(),
                value: "8080".to_string(),
            },
            RepoVar {
                key: "DB_ENGINE".to_string(),
                value: "PostgreSQL 16".to_string(),
            },
        ],
        default_template_id,
        is_sample: false,
    }
}

fn sample_web_repo(default_template_id: Option<Uuid>) -> RepoProfile {
    RepoProfile {
        id: Uuid::new_v4(),
        name: "pulse-web-app".to_string(),
        slug: "pulse-web-app".to_string(),
        tech_stack: vec!["TypeScript".into(), "React".into()],
        conventions: "Strict TypeScript; accessible focus management.".to_string(),
        verification_notes: "Run unit tests, typecheck, and lint.".to_string(),
        default_template_id,
        ..Default::default()
    }
}

fn sample_deep_review_template() -> OrchestrationTemplate {
    OrchestrationTemplate {
        id: Uuid::new_v4(),
        name: "Deep PR Review Squad".to_string(),
        slug: "deep-pr-review".to_string(),
        description: "Multi-wave review squad.".to_string(),
        category: "Review".to_string(),
        orchestrator_system_directive:
            "Inspect {{REPO_NAME}} carefully against {{VERIFICATION_GUIDANCE}}.".to_string(),
        steps: vec![
            sample_step("Diff Cartographer", "Scope Mapper", "DIFF", 1, StageKind::Parallel),
            sample_step("Security & Auth Auditor", "Auth Guard", "SEC", 1, StageKind::Parallel),
            sample_step("Test-Gap Scout", "Coverage Scout", "TEST", 1, StageKind::Parallel),
            sample_step("Risk & Synthesis Lead", "Risk Lead", "RISK", 2, StageKind::Sequential),
            sample_step("Final Gate Verifier", "Verification Gate", "GATE", 3, StageKind::VerifierLoop),
        ],
        final_output_contract: "Summary, findings, and PASS/FAIL gate.".to_string(),
        is_sample: false,
    }
}

fn sample_build_and_ship_template() -> OrchestrationTemplate {
    OrchestrationTemplate {
        id: Uuid::new_v4(),
        name: "Plan, Build & Verify".to_string(),
        slug: "plan-build-verify".to_string(),
        description: "Plan -> implement -> verify gate.".to_string(),
        category: "Build".to_string(),
        orchestrator_system_directive: "Plan, build, and verify work in {{REPO_NAME}}.".to_string(),
        steps: vec![
            sample_step("Codebase Planner", "Architecture Planner", "PLAN", 1, StageKind::Sequential),
            sample_step("Feature Implementer", "Code & Test Implementer", "IMPL", 2, StageKind::Sequential),
            sample_step("Final Gate Verifier", "Verification Gate", "GATE", 3, StageKind::VerifierLoop),
        ],
        final_output_contract: "Summary of changes and gate output.".to_string(),
        is_sample: false,
    }
}

#[test]
fn toml_round_trip_and_corrupt_backup_recovery() {
    let tmp = TempDir::new("storage");
    let manager = StorageManager::with_root(&tmp.path);

    let (seeded, warnings) = manager.load_or_seed().expect("initial seed");
    assert!(warnings.is_empty());
    assert_eq!(seeded, seed_initial_data());
    assert!(seeded.repos.is_empty());
    assert!(seeded.templates.is_empty());
    assert!(seeded.blueprints.is_empty());
    assert!(seeded.missions.is_empty());

    // Reload from disk and verify exact equality.
    let (reloaded, warnings2) = manager.load_or_seed().expect("reload");
    assert!(warnings2.is_empty());
    assert_eq!(seeded, reloaded);

    // Corrupt repos.toml and confirm safe recovery + .bak.<timestamp> creation.
    fs::write(manager.repos_path(), "<<< NOT VALID TOML >>> [[[").expect("corrupt write");
    let (recovered, warnings3) = manager.load_or_seed().expect("recover corrupt file");
    assert_eq!(warnings3.len(), 1);
    assert!(warnings3[0].contains("Corrupt TOML"));
    assert!(recovered.repos.is_empty()); // fell back to clean-slate default safely

    let has_backup = fs::read_dir(&tmp.path)
        .expect("read dir")
        .filter_map(Result::ok)
        .any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("repos.toml.bak.")
        });
    assert!(has_backup, "expected repos.toml.bak.<timestamp> backup file");

    // Verify direct atomic write + safe load for missing / schema-future files.
    let missing_path = tmp.path.join("does_not_exist.toml");
    let (none_val, none_warn) = load_toml_safe::<RepoProfile>(&missing_path).expect("missing");
    assert!(none_val.is_none());
    assert!(none_warn.is_none());

    let custom_path = tmp.path.join("custom_repo.toml");
    let repo = sample_rust_repo(None);
    write_toml_atomic(&custom_path, &repo).expect("atomic write");
    let (loaded_repo, warn_repo) = load_toml_safe::<RepoProfile>(&custom_path).expect("load repo");
    assert!(warn_repo.is_none());
    assert_eq!(loaded_repo.as_ref(), Some(&repo));
}
#[test]
fn compiler_substitution_disabled_steps_extra_checks_styles_and_agents_md() {
    let tmp = TempDir::new("compiler");
    let mut template = sample_deep_review_template();
    let mut repo = sample_rust_repo(Some(template.id));
    repo.custom_vars.push(RepoVar {
        key: "CUSTOM_GATE".to_string(),
        value: "cargo sqlx prepare --check".to_string(),
    });
    // Include custom variable in template objective to verify {{CUSTOM_VAR}} substitution
    template.steps[4].objective.push_str(" Also run {{CUSTOM_GATE}}.");

    let muted_step_id = template.steps[1].id; // Security & Auth Auditor
    let mission = Mission {
        id: Uuid::new_v4(),
        title: "PR #418: Stripe webhook idempotency".to_string(),
        pr_ref: "#418".to_string(),
        branch: "feat/stripe-idempotency".to_string(),
        base_branch: "main".to_string(),
        repo_id: Some(repo.id),
        template_id: Some(template.id),
        status: MissionStatus::Queued,
        active_chip_ids: vec!["write-tests".into(), "edge-cases".into()],
        disabled_step_ids: vec![muted_step_id],
        extra_checks: vec![
            "Verify Stripe signature check precedes JSON decode.".to_string(),
            "Run {{CUSTOM_GATE}} cleanly.".to_string(),
        ],
        dispatch_style: DispatchStyle::StrictVerifier,
        notes: "Check {{DB_ENGINE}} unique constraint.".to_string(),
        ..Default::default()
    };

    let now: Timestamp = "2026-11-25T18:00:00Z".parse().unwrap();
    let catalog = focus_chips_catalog();
    let compiled = compile_mission(
        &mission,
        Some(&repo),
        Some(&template),
        &catalog,
        &tmp.path,
        now,
    );

    // One-liner embeds mission file path and Strict Verifier style
    let expected_path_str = compiled.mission_file_path.display().to_string();
    assert!(compiled.one_liner.contains(&expected_path_str));
    assert!(compiled.one_liner.contains("Strict Verifier"));
    assert!(compiled.approx_words_one_liner > 5);
    assert!(compiled.approx_tokens_full > 50);

    // Built-in & custom vars substituted everywhere, including plain-English Verification Guidance
    assert!(compiled.mission_md.contains("acme-api-rust"));
    assert!(compiled.mission_md.contains("feat/stripe-idempotency"));
    assert!(compiled.mission_md.contains("### Verification Guidance"));
    assert!(compiled.mission_md.contains(
        "Run the workspace test suite, linter, and build/type checks; verify webhook & migration changes carefully."
    ));
    assert!(
        compiled
            .mission_md
            .contains("Figure out the exact commands from the repository's config, scripts, or CI setup.")
    );
    assert!(compiled.mission_md.contains("cargo sqlx prepare --check"));
    assert!(compiled.mission_md.contains("PostgreSQL 16"));
    assert!(!compiled.mission_md.contains("{{CUSTOM_GATE}}"));
    assert!(!compiled.mission_md.contains("{{VERIFICATION_GUIDANCE}}"));
    assert!(!compiled.mission_md.contains("{{TEST_CMD}}"));

    // Disabled step excluded cleanly and wave notes muted count
    assert!(!compiled.mission_md.contains("#### Security & Auth Auditor"));
    assert!(compiled.mission_md.contains("(1 muted)"));

    // Extra checks injected into Mission Brief AND Final Gate Verifier wave (Guided default)
    assert!(compiled.mission_md.contains("Requirements & Checks"));
    assert!(
        compiled
            .mission_md
            .contains("Verify Stripe signature check precedes JSON decode.")
    );
    assert!(
        compiled
            .mission_md
            .contains("Requirements & Checks to Verify")
    );
    assert!(!compiled.mission_md.contains("(Mandatory)"));

    // Full prompt respects dispatch style
    assert!(compiled.full_prompt.contains("OPERATING MODE: STRICT VERIFIER"));

    // Test Concise & AutoFixAndVerify styles in one-liner
    let mut concise_mission = mission.clone();
    concise_mission.dispatch_style = DispatchStyle::Concise;
    let concise = compile_mission(
        &concise_mission,
        Some(&repo),
        Some(&template),
        &catalog,
        &tmp.path,
        now,
    );
    assert!(concise.one_liner.contains("TL;DR"));

    let mut autofix_mission = mission.clone();
    autofix_mission.dispatch_style = DispatchStyle::AutoFixAndVerify;
    let autofix = compile_mission(
        &autofix_mission,
        Some(&repo),
        Some(&template),
        &catalog,
        &tmp.path,
        now,
    );
    assert!(autofix.one_liner.contains("Auto-Fix & Verify"));

    // Test muting all steps in a wave produces clean skipped-wave notice
    let mut all_wave2_muted = mission.clone();
    all_wave2_muted.disabled_step_ids = vec![template.steps[3].id];
    let wave_muted = compile_mission(
        &all_wave2_muted,
        Some(&repo),
        Some(&template),
        &catalog,
        &tmp.path,
        now,
    );
    assert!(wave_muted.mission_md.contains("Wave 2 — _(Skipped:"));

    // Test AGENTS.md export
    let agents_md = render_agents_md(&repo, Some(&template));
    assert!(agents_md.contains("# AGENTS.md — acme-api-rust"));
    assert!(agents_md.contains("## Verification Guidance"));
    assert!(agents_md.contains(
        "Run the workspace test suite, linter, and build/type checks; verify webhook & migration changes carefully."
    ));
    assert!(
        agents_md
            .contains("Figure out the exact commands from the repository's config, scripts, or CI setup.")
    );
    assert!(agents_md.contains("Deep PR Review Squad"));
    assert!(agents_md.contains("`{{CUSTOM_GATE}}` = `cargo sqlx prepare --check`"));
}
#[test]
fn daily_rolling_backups_snapshot_once_per_day_and_prune_oldest() {
    let tmp = TempDir::new("daily_backups");
    let manager = StorageManager::with_root(&tmp.path);

    let day1 = Date::new(2026, 11, 20).unwrap();
    // Empty root has nothing to back up yet.
    assert_eq!(
        manager
            .create_daily_backup_with_limit(day1, 3)
            .expect("empty backup check"),
        None
    );

    // Initial seed writes the 5 TOML store files (without creating a backup before they exist).
    let (_seeded, warnings) = manager.load_or_seed().expect("initial seed");
    assert!(warnings.is_empty());

    // Manual non-date folder in backups/ must never be pruned.
    let manual_dir = manager.backups_dir().join("manual-keep");
    fs::create_dir_all(&manual_dir).expect("create manual backup folder");

    let snap1 = manager
        .create_daily_backup_with_limit(day1, 3)
        .expect("day1 backup")
        .expect("expected day1 snapshot path");
    assert!(snap1.join("settings.toml").exists());
    assert!(!snap1.join("stats.toml").exists());
    assert!(snap1.join("repos.toml").exists());
    assert!(snap1.join("templates.toml").exists());
    assert!(snap1.join("blueprints.toml").exists());
    assert!(snap1.join("missions.toml").exists());

    // Calling again on the same day is a no-op.
    assert_eq!(
        manager
            .create_daily_backup_with_limit(day1, 3)
            .expect("repeat day1 backup"),
        None
    );

    // Create 4 more daily backups with retention limit 3 -> keeps newest 3 dated snapshots.
    for offset in 1_i8..=4 {
        let day = Date::new(2026, 11, 20 + offset).unwrap();
        let created = manager
            .create_daily_backup_with_limit(day, 3)
            .expect("subsequent backup");
        assert!(created.is_some());
    }

    assert!(!manager.backups_dir().join("2026-11-20").exists());
    assert!(!manager.backups_dir().join("2026-11-21").exists());
    assert!(manager.backups_dir().join("2026-11-22").exists());
    assert!(manager.backups_dir().join("2026-11-23").exists());
    assert!(manager.backups_dir().join("2026-11-24").exists());
    assert!(
        manual_dir.exists(),
        "non-dated manual backup folder must not be pruned"
    );

    // Reloading an existing store automatically creates today's backup without warnings.
    let (_reloaded, reload_warnings) = manager.load_or_seed().expect("reload existing");
    assert!(reload_warnings.is_empty());
    let today_label = ZonedDateTime::now().date().strftime("%Y-%m-%d").to_string();
    assert!(manager.backups_dir().join(today_label).exists());
}
#[test]
fn legacy_settings_toml_with_removed_mcp_fields_loads_cleanly() {
    let tmp = TempDir::new("legacy_mcp_settings_compat");
    let manager = StorageManager::with_root(&tmp.path);

    let legacy_settings_toml = r#"
schema_version = 1

[data]
theme = "Light"
default_dispatch_style = "StrictVerifier"
default_autonomy = "Strict"
auto_copy_on_dispatch = false
auto_mark_dispatched_on_copy = false
default_sprint_minutes = 25
hide_done_in_queue = true
mcp_autostart = true
mcp_port = 7457
"#;
    fs::write(manager.settings_path(), legacy_settings_toml).expect("write legacy settings.toml");

    let (loaded, warnings) = manager.load_or_seed().expect("load legacy settings");
    assert!(
        warnings.is_empty(),
        "Legacy settings.toml with removed mcp_* keys must load cleanly without warnings, got: {warnings:?}"
    );
    assert_eq!(loaded.settings.theme, ThemeMode::Light);
    assert_eq!(loaded.settings.default_dispatch_style, DispatchStyle::StrictVerifier);
    assert_eq!(loaded.settings.default_autonomy, AutonomyLevel::Strict);
    assert!(!loaded.settings.auto_copy_on_dispatch);
    assert!(!loaded.settings.auto_mark_dispatched_on_copy);
    assert_eq!(loaded.settings.default_sprint_minutes, 25);
    assert!(loaded.settings.hide_done_in_queue);

    // Confirm no .bak file was created for settings.toml
    let has_bak = fs::read_dir(&tmp.path)
        .expect("read dir")
        .filter_map(Result::ok)
        .any(|e| e.file_name().to_string_lossy().contains("settings.toml.bak"));
    assert!(!has_bak, "Legacy settings.toml should not trigger a backup/reset");
}

#[test]
fn legacy_stats_toml_on_disk_is_ignored_cleanly_without_warnings_or_backup() {
    let tmp = TempDir::new("legacy_stats_compat");
    let manager = StorageManager::with_root(&tmp.path);

    let settings_toml = r#"
schema_version = 1

[data]
theme = "Light"
"#;
    fs::write(manager.settings_path(), settings_toml).expect("write settings.toml");

    let legacy_stats_toml = r#"
schema_version = 1

[data]
cleared_today = 3
daily_goal = 5
streak_days = 4
total_cleared_all_time = 21
last_active_date = "2026-12-06"
"#;
    let legacy_stats_path = tmp.path.join("stats.toml");
    fs::write(&legacy_stats_path, legacy_stats_toml).expect("write legacy stats.toml");

    let (loaded, warnings) = manager
        .load_or_seed()
        .expect("load stores with legacy stats");
    assert!(
        warnings.is_empty(),
        "Legacy stats.toml on disk must be ignored cleanly without warnings, got: {warnings:?}"
    );
    assert_eq!(loaded.settings.theme, ThemeMode::Light);

    let has_bak = fs::read_dir(&tmp.path)
        .expect("read dir")
        .filter_map(Result::ok)
        .any(|e| e.file_name().to_string_lossy().contains(".bak."));
    assert!(
        !has_bak,
        "Legacy stats.toml should not trigger a backup/reset"
    );

    // Even corrupt/unparseable legacy stats.toml on disk must be ignored without warnings or .bak files.
    fs::write(&legacy_stats_path, "not = [valid").expect("write corrupt legacy stats.toml");
    let (reloaded, reload_warnings) = manager
        .load_or_seed()
        .expect("load stores with corrupt legacy stats");
    assert!(
        reload_warnings.is_empty(),
        "Corrupt legacy stats.toml must not emit warnings, got: {reload_warnings:?}"
    );
    assert_eq!(reloaded.settings.theme, ThemeMode::Light);

    let has_bak_after = fs::read_dir(&tmp.path)
        .expect("read dir")
        .filter_map(Result::ok)
        .any(|e| e.file_name().to_string_lossy().contains(".bak."));
    assert!(
        !has_bak_after,
        "Corrupt legacy stats.toml should not trigger a backup/reset"
    );

    manager.save_all(&reloaded).expect("save all current stores");
}

#[test]
fn legacy_chrono_timestamps_and_dates_in_toml_load_cleanly() {
    let tmp = TempDir::new("legacy_chrono_compat");
    let manager = StorageManager::with_root(&tmp.path);

    let legacy_stats_toml = r#"
schema_version = 1

[data]
cleared_today = 2
daily_goal = 5
streak_days = 3
total_cleared_all_time = 10
last_active_date = "2026-11-24"
"#;
    fs::write(tmp.path.join("stats.toml"), legacy_stats_toml).expect("write legacy stats.toml");

    let legacy_missions_toml = r#"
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
"#;
    fs::write(manager.missions_index_path(), legacy_missions_toml)
        .expect("write legacy missions.toml");

    let (loaded, warnings) = manager
        .load_or_seed()
        .expect("load legacy chrono stores");
    assert!(
        warnings.is_empty(),
        "Legacy chrono timestamps/dates must load cleanly without warnings, got: {warnings:?}"
    );

    assert_eq!(loaded.missions.len(), 1);
    let m = &loaded.missions[0];
    assert_eq!(m.title, "Legacy chrono mission");
    assert_eq!(
        m.created_at,
        "2026-11-24T10:15:30.123456789Z".parse::<Timestamp>().unwrap()
    );
    assert_eq!(
        m.dispatched_at,
        Some("2026-11-24T10:20:00Z".parse::<Timestamp>().unwrap())
    );
    assert_eq!(
        m.completed_at,
        Some("2026-11-24T11:00:00Z".parse::<Timestamp>().unwrap())
    );
    assert_eq!(m.reports.len(), 1);
    assert_eq!(
        m.reports[0].created_at,
        "2026-11-24T10:45:12.5Z".parse::<Timestamp>().unwrap()
    );

    let has_bak = fs::read_dir(&tmp.path)
        .expect("read dir")
        .filter_map(Result::ok)
        .any(|e| e.file_name().to_string_lossy().contains(".bak."));
    assert!(
        !has_bak,
        "Legacy chrono TOML stores should not trigger a backup/reset"
    );
}

#[test]
fn legacy_squaddeck_data_dir_migrates_non_destructively_to_shipdeck() {
    assert_eq!(default_app_name_for_mode(false), "ShipDeck");
    assert_eq!(default_app_name_for_mode(true), "ShipDeck-dev");
    assert_eq!(legacy_app_name_for_mode(false), "SquadDeck");
    assert_eq!(legacy_app_name_for_mode(true), "SquadDeck-dev");

    let legacy = TempDir::new("legacy_squaddeck");
    let target = TempDir::new("target_shipdeck");
    let legacy_manager = StorageManager::with_root(&legacy.path);

    let (mut legacy_data, warnings) = legacy_manager.load_or_seed().expect("seed legacy store");
    assert!(warnings.is_empty());

    legacy_data.repos.push(RepoProfile {
        name: "legacy-custom-repo".to_string(),
        slug: "legacy-custom-repo".to_string(),
        ..Default::default()
    });
    legacy_manager
        .save_repos(&legacy_data.repos)
        .expect("save custom repo in legacy store");

    let legacy_mission_dir = legacy.path.join("missions");
    fs::create_dir_all(&legacy_mission_dir).expect("create legacy missions dir");
    let sample_mission_path = legacy_mission_dir.join("2026-11-25-sample.md");
    fs::write(&sample_mission_path, "# Legacy Mission\n").expect("write legacy mission file");

    let backup_day = Date::new(2026, 11, 25).unwrap();
    let created_backup = legacy_manager
        .create_daily_backup_if_needed(backup_day)
        .expect("create legacy backup");
    assert!(created_backup.is_some());

    let migrated = migrate_legacy_data_dir_if_needed(&legacy.path, &target.path)
        .expect("migrate legacy data dir");
    assert!(migrated, "expected first-run migration to occur");

    let target_manager = StorageManager::with_root(&target.path);
    let (mut loaded_target, target_warnings) = target_manager
        .load_or_seed()
        .expect("load migrated ShipDeck store");
    assert!(target_warnings.is_empty());
    assert!(
        loaded_target
            .repos
            .iter()
            .any(|r| r.name == "legacy-custom-repo"),
        "expected custom repo to migrate into ShipDeck store"
    );
    assert_eq!(
        fs::read_to_string(target.path.join("missions/2026-11-25-sample.md"))
            .expect("read migrated mission file"),
        "# Legacy Mission\n"
    );
    assert!(target.path.join("backups/2026-11-25/repos.toml").exists());
    assert!(
        legacy_manager.repos_path().exists(),
        "migration must leave legacy SquadDeck directory intact"
    );

    // Once ShipDeck has its own stores, subsequent runs must not overwrite them.
    loaded_target.settings.theme = ThemeMode::Light;
    target_manager
        .save_settings(&loaded_target.settings)
        .expect("save modified ShipDeck settings");

    let migrated_again = migrate_legacy_data_dir_if_needed(&legacy.path, &target.path)
        .expect("repeat migration check");
    assert!(
        !migrated_again,
        "migration must be skipped once target ShipDeck store exists"
    );

    let (reloaded_target, _) = target_manager
        .load_or_seed()
        .expect("reload ShipDeck store");
    assert_eq!(reloaded_target.settings.theme, ThemeMode::Light);
}

#[test]
fn general_work_mission_compiles_without_pr_review_assumptions() {
    let tmp = TempDir::new("general_work_mission");
    let build_tpl = sample_build_and_ship_template();
    let repo = sample_web_repo(Some(build_tpl.id));
    let catalog = focus_chips_catalog();
    let now: Timestamp = "2026-12-06T00:00:00Z".parse().unwrap();

    // 1. Standard feature/implementation mission with empty pr_ref & branch
    let build_mission = Mission {
        id: Uuid::new_v4(),
        title: "Add OAuth PKCE login flow".to_string(),
        repo_id: Some(repo.id),
        template_id: Some(build_tpl.id),
        extra_checks: vec!["Verify PKCE code challenge uses S256.".to_string()],
        ..Default::default()
    };
    let compiled = compile_mission(
        &build_mission,
        Some(&repo),
        Some(&build_tpl),
        &catalog,
        &tmp.path,
        now,
    );

    assert!(compiled.mission_md.contains("## Mission Brief"));
    assert!(compiled.mission_md.contains("### Requirements & Checks"));
    assert!(compiled.mission_md.contains("Plan, Build & Verify"));
    assert!(
        compiled
            .one_liner
            .contains("Auto-detect the active branch, repository context")
    );
    let forbidden_phrases = [
        "PR Mission Brief",
        "PR-Specific",
        "Custom Review Plan",
        "Default Review Squad",
        "Review the current changes",
        "Auto-detect the current branch, base branch, git diff, and any linked PR",
    ];
    for forbidden in forbidden_phrases {
        assert!(
            !compiled.mission_md.contains(forbidden)
                && !compiled.one_liner.contains(forbidden)
                && !compiled.full_prompt.contains(forbidden),
            "compiled prompt should not assume PR review ({forbidden})"
        );
    }

    // 2. Normal Mode custom local squad (empty directive) & Fast Mode (no template)
    let mut normal_local_mission = Mission {
        id: Uuid::new_v4(),
        title: "Refactor worker queue".to_string(),
        repo_id: Some(repo.id),
        extra_checks: vec!["Use a bounded mpsc channel.".to_string()],
        ..Default::default()
    };
    normal_local_mission.add_new_local_template(String::new(), String::new());
    let templates = vec![build_tpl];
    let normal_local_tpl = normal_local_mission.resolve_template(&templates);
    let normal_local_compiled = compile_mission(
        &normal_local_mission,
        Some(&repo),
        normal_local_tpl,
        &catalog,
        &tmp.path,
        now,
    );

    let mut fast_mission = Mission {
        id: Uuid::new_v4(),
        mode: MissionMode::Fast,
        extra_checks: vec!["Migrate worker queue to bounded channel.".to_string()],
        ..Default::default()
    };
    fast_mission.ensure_fast_local_template_idx();
    let fast_tpl = fast_mission.resolve_template(&templates);
    let fast_compiled = compile_mission(&fast_mission, None, fast_tpl, &catalog, &tmp.path, now);

    for (label, c) in [
        ("normal_local", &normal_local_compiled),
        ("fast_mode", &fast_compiled),
    ] {
        for forbidden in forbidden_phrases {
            assert!(
                !c.mission_md.contains(forbidden)
                    && !c.one_liner.contains(forbidden)
                    && !c.full_prompt.contains(forbidden),
                "{label} compiled prompt should not assume PR review ({forbidden})"
            );
        }
    }

    // 3. Empty mission filename uses "-mission-" rather than "-review-"
    let empty_mission = Mission::default();
    let filename = mission_filename(&empty_mission, None, now);
    assert!(
        filename.contains("-mission-"),
        "expected '-mission-' in empty mission filename, got {filename}"
    );
    assert!(!filename.contains("-review-"));
}

#[test]
fn legacy_populated_stores_including_blueprints_load_cleanly() {
    let tmp = TempDir::new("legacy_populated_stores");
    let manager = StorageManager::with_root(&tmp.path);

    let tpl = sample_build_and_ship_template();
    let repo = sample_rust_repo(Some(tpl.id));
    let bp = SubagentBlueprint {
        id: Uuid::new_v4(),
        name: "Legacy Saved Agent".to_string(),
        slug: "legacy-saved-agent".to_string(),
        role: "Verifier".to_string(),
        badge_code: "VRF".to_string(),
        accent_hex: "#22D399".to_string(),
        default_stage_kind: StageKind::VerifierLoop,
        default_model_hint: ModelHint::Balanced,
        objective: "Check verification suite.".to_string(),
        output_contract: "PASS/FAIL ledger.".to_string(),
        guardrails: "Report exact results.".to_string(),
        can_edit_files: false,
        tags: vec!["legacy".to_string()],
        is_sample: true,
    };
    let mission = Mission {
        id: Uuid::new_v4(),
        title: "Legacy Existing Mission".to_string(),
        repo_id: Some(repo.id),
        template_id: Some(tpl.id),
        ..Default::default()
    };
    let populated = AppData {
        repos: vec![repo.clone()],
        templates: vec![tpl.clone()],
        blueprints: vec![bp.clone()],
        missions: vec![mission.clone()],
        ..AppData::default()
    };

    manager
        .save_all(&populated)
        .expect("save legacy populated stores");

    let (loaded, warnings) = manager.load_or_seed().expect("load legacy stores");
    assert!(
        warnings.is_empty(),
        "Existing user data including blueprints.toml must load without warnings: {warnings:?}"
    );
    assert_eq!(loaded.repos, populated.repos);
    assert_eq!(loaded.templates, populated.templates);
    assert_eq!(loaded.blueprints, populated.blueprints);
    assert_eq!(loaded.missions, populated.missions);
}

#[test]
fn storage_clear_all_data_wipes_all_shipdeck_state_and_starts_fresh() {
    let missing_dir = std::env::temp_dir().join(format!("shipdeck_missing_{}", Uuid::new_v4()));
    let missing_manager = StorageManager::with_root(&missing_dir);
    missing_manager
        .clear_all_data()
        .expect("clearing non-existent root must be a no-op");

    let tmp = TempDir::new("clear_all_data");
    let manager = StorageManager::with_root(&tmp.path);

    let tpl = sample_build_and_ship_template();
    let repo = sample_rust_repo(Some(tpl.id));
    let mut populated = AppData {
        repos: vec![repo.clone()],
        templates: vec![tpl.clone()],
        blueprints: vec![SubagentBlueprint {
            id: Uuid::new_v4(),
            name: "Dev Agent".to_string(),
            slug: "dev-agent".to_string(),
            ..Default::default()
        }],
        missions: vec![Mission {
            id: Uuid::new_v4(),
            title: "In-progress Mission".to_string(),
            repo_id: Some(repo.id),
            template_id: Some(tpl.id),
            ..Default::default()
        }],
        ..AppData::default()
    };
    populated.settings.theme = ThemeMode::Light;

    manager
        .save_all(&populated)
        .expect("save populated stores");

    let legacy_stats_path = tmp.path.join("stats.toml");
    fs::write(&legacy_stats_path, "schema_version = 1\n[data]\ndaily_goal = 5\n")
        .expect("write legacy stats.toml");

    let missions_dir = tmp.path.join("missions");
    fs::create_dir_all(&missions_dir).expect("create missions dir");
    fs::write(missions_dir.join("2026-12-06-mission.md"), "# Old Mission\n")
        .expect("write mission file");

    let backup_dir = manager
        .create_daily_backup_if_needed(Date::new(2026, 12, 6).unwrap())
        .expect("create backup")
        .expect("expected backup dir");
    assert!(backup_dir.exists());

    fs::write(tmp.path.join("repos.toml.bak.12345"), "corrupt backup").expect("write bak");
    fs::write(tmp.path.join("stats.toml.bak.12345"), "legacy stats backup")
        .expect("write legacy stats bak");
    fs::write(tmp.path.join(".missions.toml.abc.tmp"), "partial tmp").expect("write tmp");
    fs::write(tmp.path.join(".stats.toml.abc.tmp"), "legacy stats tmp")
        .expect("write legacy stats tmp");
    fs::write(manager.missions_lock_path(), "pid=1\n").expect("write lock");

    let unrelated = tmp.path.join("unrelated.txt");
    fs::write(&unrelated, "keep me").expect("write unrelated file");

    manager.clear_all_data().expect("clear all shipdeck data");

    assert!(!manager.settings_path().exists());
    assert!(!legacy_stats_path.exists());
    assert!(!manager.repos_path().exists());
    assert!(!manager.templates_path().exists());
    assert!(!manager.blueprints_path().exists());
    assert!(!manager.missions_index_path().exists());
    assert!(!manager.missions_lock_path().exists());
    assert!(!missions_dir.exists());
    assert!(!manager.backups_dir().exists());
    assert!(!tmp.path.join("repos.toml.bak.12345").exists());
    assert!(!tmp.path.join("stats.toml.bak.12345").exists());
    assert!(!tmp.path.join(".missions.toml.abc.tmp").exists());
    assert!(!tmp.path.join(".stats.toml.abc.tmp").exists());
    assert_eq!(fs::read_to_string(&unrelated).expect("read unrelated"), "keep me");

    let (fresh, warnings) = manager.load_or_seed().expect("reload after fresh clear");
    assert!(warnings.is_empty());
    assert_eq!(fresh, AppData::default());
    assert_eq!(fresh.settings.theme, ThemeMode::Dark);
    assert!(!legacy_stats_path.exists());
    assert!(fresh.repos.is_empty());
    assert!(fresh.templates.is_empty());
    assert!(fresh.blueprints.is_empty());
    assert!(fresh.missions.is_empty());
}
