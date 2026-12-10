use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use jiff::{Timestamp, ZonedDateTime, civil::Date, tz::TimeZone};
use uuid::Uuid;

use shipdeck::compiler::{
    AgentsMdOptions, compile_mission, render_agents_md, render_agents_md_with_options,
    render_claude_skill, render_claude_subagents, render_cursor_rule,
};
use shipdeck::model::{
    AgentReport, AutonomyLevel, CarriedDisposition, DispatchStyle, FindingSeverity, Mission,
    MissionMode, MissionStatus, ModelHint, OrchestrationTemplate, RepoCommands, RepoProfile,
    RepoVar, ReportFinding, ReportVerdict, StageKind, SubagentBlueprint, SubagentStep, ThemeMode,
    parallel_write_conflict_waves,
};
use shipdeck::presets::{focus_chips_catalog, seed_initial_data, starter_templates_catalog};
use shipdeck::repo_inspect::{inspect_git_workspace, inspect_local_repo};
use shipdeck::report_cli::run_report_command;
use shipdeck::snooze::{
    DurationUnit, default_custom_date_time, format_snoozed_until_phrase, format_wake_summary,
    indefinite_snooze_until, is_indefinite_snooze, pick_snooze_preset, resolve_custom_date_time,
    resolve_custom_duration, resolve_snooze_presets, snooze_wake_label,
};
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
        ..Default::default()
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
        ..Default::default()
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

    // One-liner embeds mission file path and calm Strict Verifier evidence cue (no boosters)
    let expected_path_str = compiled.mission_file_path.display().to_string();
    assert!(compiled.one_liner.contains(&expected_path_str));
    assert!(
        compiled
            .one_liner
            .contains("Cite relevant command outputs and file:line references")
    );
    assert!(!compiled.one_liner.contains("zero unverified claims"));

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

    // Extra checks emitted once as completion criteria (no booster labels or redundant verifier callout)
    assert!(compiled.mission_md.contains("### Requirements & Checks"));
    assert!(
        compiled
            .mission_md
            .contains("Verify Stripe signature check precedes JSON decode.")
    );
    assert!(compiled.mission_md.contains("- **Completion Check:**"));
    assert!(!compiled.mission_md.contains("Requirements & Checks to Verify"));
    assert!(!compiled.mission_md.contains("(Mandatory)"));

    // Full prompt carries dispatch style without duplicating the Orchestrator & Model Policy
    assert!(compiled.full_prompt.contains("Strict Verifier"));
    assert_eq!(
        compiled
            .full_prompt
            .matches("Orchestrator & Model Policy")
            .count(),
        1
    );
    assert_eq!(
        compiled
            .mission_md
            .matches("Verify Stripe signature check precedes JSON decode.")
            .count(),
        1,
        "extra_checks should be emitted once instead of duplicated under the verifier wave"
    );

    // Test Concise & AutoFixAndVerify styles in one-liner (unhobbled: no fixed format or unbounded retry loops)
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
    assert!(concise.one_liner.contains("concise and high-signal"));
    assert!(!concise.one_liner.contains("TL;DR"));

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
    assert!(autofix.one_liner.contains("Fix safe issues directly"));
    assert!(!autofix.one_liner.contains("until green"));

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

#[test]
fn agent_best_practices_compiler_harness_exports_inspector_and_report_loop() {
    let tmp = TempDir::new("agent_best_practices");
    let now: Timestamp = "2026-12-08T12:00:00Z".parse().unwrap();

    // 1. Starter squads catalog is opt-in and generates fresh UUIDs
    let starters = starter_templates_catalog();
    assert_eq!(starters.len(), 4);
    assert!(seed_initial_data().templates.is_empty());

    // 2. Build a repo with both notes + commands, env constraints, and has_agents_md
    let mut tpl = starters[0].clone(); // Plan, Implement & Independent Verify
    // Add a second parallel writer in Wave 2 to test parallel write-conflict detection
    let mut second_writer = SubagentStep {
        name: "UI Implementer".to_string(),
        role: "Frontend Writer".to_string(),
        badge_code: "UI".to_string(),
        wave: 2,
        stage_kind: StageKind::Parallel,
        can_edit_files: true,
        ..Default::default()
    };
    tpl.steps[1].stage_kind = StageKind::Parallel;
    tpl.steps.insert(2, second_writer.clone());
    assert_eq!(parallel_write_conflict_waves(&tpl.steps, &[]), vec![2]);

    // Isolating both writers clears the conflict warning
    tpl.steps[1].owned_paths = "src/compiler/".to_string();
    tpl.steps[2].use_worktree = true;
    assert!(parallel_write_conflict_waves(&tpl.steps, &[]).is_empty());

    // Keep second_writer referenced cleanly
    second_writer.use_worktree = true;
    assert!(second_writer.use_worktree);

    let mut repo = sample_rust_repo(Some(tpl.id));
    repo.has_agents_md = true;
    repo.environment_constraints =
        "Do not run local builds or tests; push and verify via GitHub Actions CI.".to_string();
    repo.commands = RepoCommands {
        test: "cargo test --locked".to_string(),
        lint: "cargo clippy --all-targets --locked -- -D warnings".to_string(),
        build: String::new(),
        typecheck: String::new(),
    };

    let mission = Mission {
        id: Uuid::new_v4(),
        title: "Harden compiler prompt output".to_string(),
        repo_id: Some(repo.id),
        template_id: Some(tpl.id),
        active_chip_ids: vec!["security-scan".into()], // no Security & Auth Auditor in this squad
        extra_checks: vec!["Preserve TOML backwards compatibility.".to_string()],
        non_goals: vec!["Do not change Cargo.toml dependencies.".to_string()],
        reference_files: vec!["src/compiler/mission_md.rs".to_string()],
        plan_before_editing: true,
        include_report_instructions: true,
        dispatch_style: DispatchStyle::AutoFixAndVerify,
        ..Default::default()
    };

    let compiled = compile_mission(
        &mission,
        Some(&repo),
        Some(&tpl),
        &focus_chips_catalog(),
        &tmp.path,
        now,
    );

    // Policy stated once, not repeated per step
    assert_eq!(
        compiled
            .mission_md
            .matches("fall back to the harness's default model")
            .count(),
        1
    );
    assert!(compiled.mission_md.contains("### Starting Files & Entrypoints"));
    assert!(compiled.mission_md.contains("`src/compiler/mission_md.rs`"));
    assert!(compiled.mission_md.contains("### Out of Scope / Non-Goals"));
    assert!(compiled.mission_md.contains("Do not change Cargo.toml dependencies."));
    assert!(compiled.mission_md.contains("Present a concise plan and wait for confirmation"));
    assert!(compiled.mission_md.contains("Subagent Handoffs"));
    assert!(compiled.mission_md.contains("Parallel Edit Isolation"));
    assert!(compiled.mission_md.contains("Owned Scope"));
    assert!(compiled.mission_md.contains("Worktree Isolated"));
    // Strict read-only separation preserved even under AutoFixAndVerify
    assert!(compiled.mission_md.contains("#### Final Gate Verifier (`Independent Reviewer & Gate` | Read-Only |"));
    assert!(
        compiled
            .mission_md
            .contains("Keep tests and lints intact rather than weakening them")
    );
    // Focus chip omits phantom role hint when no matching active step exists
    assert!(!compiled.mission_md.contains("Route to: Security & Auth Auditor"));
    // has_agents_md omits repeated conventions; emits both notes + commands + env constraints
    assert!(compiled.mission_md.contains("omitted here to avoid duplication"));
    assert!(!compiled.mission_md.contains("Use typed domain errors with thiserror"));
    assert!(compiled.mission_md.contains("### Environment Constraints"));
    assert!(compiled.mission_md.contains("cargo test --locked"));
    assert!(compiled.mission_md.contains("## Reporting Back to ShipDeck"));
    assert!(compiled.mission_md.contains(&mission.id.to_string()));
    assert!(compiled.one_liner.contains("Plan first"));

    // 3. Lean AGENTS.md vs squad-included, plus Claude & Cursor exports
    let lean_agents = render_agents_md_with_options(
        &repo,
        Some(&tpl),
        AgentsMdOptions {
            include_default_squad: false,
        },
    );
    assert!(!lean_agents.contains("## Default Subagent Squad"));
    assert!(lean_agents.contains("## Environment Constraints"));
    assert!(lean_agents.contains("cargo test --locked"));

    let claude_agents = render_claude_subagents(&tpl, Some(&repo));
    assert_eq!(claude_agents.len(), tpl.steps.len());
    assert!(claude_agents[0].0.starts_with(".claude/agents/"));
    assert!(claude_agents[0].1.contains("tools: Read, Grep, Glob, Bash"));
    assert!(claude_agents[1].1.contains("tools: Read, Grep, Glob, Edit, Write, Bash"));

    let (skill_path, skill_md) = render_claude_skill(&tpl, Some(&repo));
    assert_eq!(skill_path, ".claude/skills/plan-implement-verify/SKILL.md");
    assert!(skill_md.contains("name: plan-implement-verify"));

    let (cursor_path, cursor_mdc) = render_cursor_rule(&repo, Some(&tpl), false);
    assert_eq!(cursor_path, ".cursor/rules/acme-api-rust.mdc");
    assert!(cursor_mdc.contains("alwaysApply: true"));
    assert!(!cursor_mdc.contains("## Default Subagent Squad"));

    // 4. Read-only local repo inspector
    let fake_repo = TempDir::new("fake_repo");
    fs::create_dir_all(fake_repo.path.join(".git/refs/remotes/origin")).unwrap();
    fs::write(
        fake_repo.path.join(".git/refs/remotes/origin/HEAD"),
        "ref: refs/remotes/origin/main\n",
    )
    .unwrap();
    fs::write(fake_repo.path.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
    fs::write(fake_repo.path.join("AGENTS.md"), "# AGENTS\n").unwrap();
    fs::create_dir_all(fake_repo.path.join(".github/workflows")).unwrap();
    fs::write(fake_repo.path.join(".github/workflows/ci.yml"), "name: CI\n").unwrap();

    let inspected = inspect_local_repo(&fake_repo.path).expect("inspect local repo");
    assert_eq!(inspected.default_base_branch.as_deref(), Some("main"));
    assert!(inspected.has_agents_md);
    assert!(inspected.tech_stack.iter().any(|t| t == "Rust"));
    assert_eq!(inspected.commands.test, "cargo test");
    assert_eq!(inspected.ci_workflows, vec![".github/workflows/ci.yml"]);

    let mut empty_repo = RepoProfile::default();
    let applied = inspected.apply_to_repo(&mut empty_repo);
    assert!(!applied.is_empty());
    assert!(empty_repo.has_agents_md);
    assert_eq!(empty_repo.default_base_branch, "main");

    // 5. CLI report command + report-inbox ingestion + follow-up fix mission
    let store_dir = TempDir::new("report_loop");
    let storage = StorageManager::with_root(&store_dir.path);
    storage.save_missions(std::slice::from_ref(&mission)).unwrap();

    let cli_args: Vec<String> = [
        "--mission",
        &mission.id.to_string()[..8],
        "--agent",
        "Final Gate Verifier",
        "--verdict",
        "request_changes",
        "--summary",
        "Found 1 major issue in compiler output",
        "--finding",
        "major|Missing escape|src/compiler/harness_export.rs:210|Quote colons in YAML",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();
    let cli_msg = run_report_command(&storage, &cli_args).expect("run report CLI");
    assert!(cli_msg.contains("Request Changes"));

    let mut reloaded = storage.load_missions().expect("reload missions");
    assert_eq!(reloaded[0].status, MissionStatus::Reviewing);
    assert_eq!(reloaded[0].reports.len(), 1);
    assert_eq!(reloaded[0].reports[0].verdict, ReportVerdict::RequestChanges);
    assert_eq!(reloaded[0].reports[0].findings[0].severity, FindingSeverity::Major);
    assert_eq!(
        reloaded[0].reports[0].findings[0].file.as_deref(),
        Some("src/compiler/harness_export.rs")
    );
    assert_eq!(reloaded[0].reports[0].findings[0].line, Some(210));

    // Drop a TOML file in report-inbox/ and confirm automatic ingestion + file removal
    fs::create_dir_all(storage.report_inbox_dir()).unwrap();
    let inbox_file = storage.report_inbox_dir().join("001-verifier.toml");
    fs::write(
        &inbox_file,
        format!(
            "mission_id = \"{}\"\nagent = \"Security Auditor\"\nverdict = \"approve\"\nsummary = \"All clear\"\n",
            mission.id
        ),
    )
    .unwrap();
    let ingested = storage.ingest_report_inbox(&mut reloaded);
    assert_eq!(ingested, 1);
    assert!(!inbox_file.exists());
    assert_eq!(reloaded[0].reports.len(), 2);

    // Create follow-up fix mission from the first report's findings
    let fix_mission = reloaded[0].from_report_findings(&reloaded[0].reports[0], &[tpl]);
    assert!(fix_mission.title.starts_with("Fix:"));
    assert_eq!(fix_mission.dispatch_style, DispatchStyle::AutoFixAndVerify);
    assert!(fix_mission.extra_checks[0].contains("Missing escape"));
    assert!(
        fix_mission
            .reference_files
            .iter()
            .any(|f| f == "src/compiler/harness_export.rs")
    );
}

#[test]
fn legacy_missions_toml_without_pass_fields_loads_cleanly() {
    let tmp = TempDir::new("legacy_missions_pass");
    let storage = StorageManager::with_root(&tmp.path);
    let legacy_id = Uuid::new_v4();
    let legacy_toml = format!(
        r##"schema_version = 1

[data]
items = [
  {{ id = "{legacy_id}", title = "Legacy PR #12", pr_ref = "#12", branch = "feat/legacy", base_branch = "main", status = "Queued", active_chip_ids = [], disabled_step_ids = [], extra_checks = ["Check edge cases"], dispatch_style = "Concise", autonomy = "Guided", mode = "Normal", notes = "Legacy note", created_at = "2026-11-25T18:00:00Z" }}
]
"##
    );
    fs::write(storage.missions_index_path(), legacy_toml).expect("write legacy missions.toml");

    let loaded = storage.load_missions().expect("load legacy missions");
    assert_eq!(loaded.len(), 1);
    let m = &loaded[0];
    assert_eq!(m.id, legacy_id);
    assert_eq!(m.effective_pass_number(), 1);
    assert!(!m.is_follow_up_pass());
    assert!(m.series_id.is_none());
    assert!(m.pass_handoff_note.is_empty());
    assert!(m.since_ref.is_empty());
    assert!(m.carried_checks.is_empty());
    assert!(m.carried_notes.is_empty());
    assert_eq!(m.extra_checks, vec!["Check edge cases"]);
}

#[test]
fn multi_pass_carryover_dispositions_and_compiler_output() {
    let tmp = TempDir::new("multi_pass");
    let mut tpl = sample_deep_review_template();
    tpl.orchestrator_system_directive
        .push_str(" Running pass {{PASS_NUMBER}}.");
    let repo = sample_rust_repo(Some(tpl.id));

    let mut pass1 = Mission {
        id: Uuid::new_v4(),
        title: "Auth Token Refresh".to_string(),
        pr_ref: "#99".to_string(),
        branch: "feat/token-refresh".to_string(),
        base_branch: "main".to_string(),
        repo_id: Some(repo.id),
        template_id: Some(tpl.id),
        extra_checks: vec![
            "Surface 503 instead of silent catch on DB timeout".to_string(),
            "Do not introduce new crates".to_string(),
            "Agree on error enum naming".to_string(),
        ],
        notes: "Keep existing HttpOnly cookie strategy.".to_string(),
        dispatch_style: DispatchStyle::StrictVerifier,
        ..Default::default()
    };
    let series_id = pass1.id;
    pass1.series_id = Some(series_id);

    // Spawn Pass 2 from Pass 1
    let mut pass2 = pass1.next_pass(2, series_id);
    assert_eq!(pass2.effective_pass_number(), 2);
    assert!(pass2.is_follow_up_pass());
    assert_eq!(pass2.series_id, Some(series_id));
    assert_eq!(pass2.title, "Auth Token Refresh");
    assert_eq!(pass2.status, MissionStatus::Queued);
    assert!(pass2.extra_checks.is_empty());
    assert!(pass2.notes.is_empty());
    assert_eq!(pass2.carried_checks.len(), 3);
    assert!(
        pass2
            .carried_checks
            .iter()
            .all(|c| c.from_pass == 1 && c.disposition == CarriedDisposition::StillStands)
    );
    assert_eq!(pass2.carried_notes.len(), 1);
    assert_eq!(pass2.carried_notes[0].from_pass, 1);
    assert_eq!(
        pass2.carried_notes[0].text,
        "Keep existing HttpOnly cookie strategy."
    );

    // Tailor Pass 2 dispositions, handoff, diff ref, and add a new requirement
    pass2.carried_checks[0].disposition = CarriedDisposition::VerifyFix;
    pass2.carried_checks[2].disposition = CarriedDisposition::Settled;
    pass2.pass_handoff_note = "Author added mutex and surfaced 503 on timeout.".to_string();
    pass2.since_ref = "a1b2c3d".to_string();
    pass2
        .extra_checks
        .push("Verify lock ordering cannot deadlock on concurrent logout".to_string());
    pass2.notes = "Double-check refresh token rotation race.".to_string();

    let now: Timestamp = "2026-12-08T12:00:00Z".parse().unwrap();
    let compiled = compile_mission(
        &pass2,
        Some(&repo),
        Some(&tpl),
        &focus_chips_catalog(),
        &tmp.path,
        now,
    );

    // Distinct pass-2 filename so Pass 1 markdown is never clobbered
    let fname = compiled
        .mission_file_path
        .file_name()
        .unwrap()
        .to_string_lossy();
    assert!(
        fname.ends_with("-pass-2.md"),
        "expected pass-2 filename suffix, got {fname}"
    );
    assert!(compiled.one_liner.contains("Follow-up"));
    assert!(compiled.one_liner.contains("From previous passes: 2"));
    assert!(!compiled.one_liner.contains("Pass 2"));
    assert!(compiled.mission_md.contains("# SquadDeck Mission: Auth Token Refresh\n"));
    assert!(!compiled.mission_md.contains("(Pass 2)"));
    assert!(!compiled.mission_md.contains("(Pass 1)"));
    assert!(compiled.mission_md.contains("Follow-up Context:"));
    assert!(compiled.mission_md.contains("Previous passes have already been worked on"));
    assert!(compiled.mission_md.contains("Running pass 2."));
    assert!(compiled.mission_md.contains("Since Previous Pass:"));
    assert!(compiled.mission_md.contains("git diff a1b2c3d..HEAD"));
    assert!(compiled.mission_md.contains("Notes from Previous Passes:"));
    assert!(compiled.mission_md.contains("- **Context Notes:** Double-check refresh token rotation race."));
    assert!(compiled.mission_md.contains("### Requirements & Checks\n"));
    assert!(
        compiled
            .mission_md
            .contains("From Previous Passes (Context — Already Covered & Still Applies)")
    );
    assert!(
        compiled
            .mission_md
            .contains("1. [ ] Surface 503 instead of silent catch on DB timeout")
    );
    assert!(
        compiled
            .mission_md
            .contains("2. [ ] Do not introduce new crates")
    );
    assert!(
        !compiled.mission_md.contains("Agree on error enum naming"),
        "unchecked/settled items from previous passes should be omitted from Pass 2 brief"
    );

    // Pass 3 retains Pass 1 provenance on original items and tags Pass 2 items as Pass 2
    let pass3 = pass2.next_pass(3, series_id);
    assert_eq!(pass3.effective_pass_number(), 3);
    assert_eq!(pass3.carried_checks.len(), 4);
    assert_eq!(pass3.carried_checks[0].from_pass, 1);
    assert_eq!(pass3.carried_checks[0].disposition, CarriedDisposition::VerifyFix);
    assert_eq!(pass3.carried_checks[3].from_pass, 2);
    assert_eq!(
        pass3.carried_checks[3].text,
        "Verify lock ordering cannot deadlock on concurrent logout"
    );

    // Report-driven follow-up pass preserves prior checks as carried-over and loads findings as new
    let report = AgentReport {
        agent: "Verifier".to_string(),
        verdict: ReportVerdict::RequestChanges,
        summary: "Found lock inversion".to_string(),
        findings: vec![ReportFinding {
            severity: FindingSeverity::Blocker,
            title: "Lock inversion".to_string(),
            file: Some("src/auth.rs".to_string()),
            line: Some(88),
            details: "Acquire session lock before cache lock".to_string(),
        }],
        ..Default::default()
    };
    let report_pass = pass2.next_pass_from_report(&report, 3, series_id);
    assert_eq!(report_pass.effective_pass_number(), 3);
    assert_eq!(report_pass.series_id, Some(series_id));
    assert_eq!(report_pass.dispatch_style, DispatchStyle::AutoFixAndVerify);
    assert!(report_pass.extra_checks[0].contains("Lock inversion"));
    assert_eq!(report_pass.carried_checks.len(), 4);

    // Persist & reload all passes cleanly through StorageManager
    let storage = StorageManager::with_root(&tmp.path);
    storage
        .save_missions(&[pass3.clone(), pass2.clone(), pass1.clone()])
        .expect("save multi-pass missions");
    let reloaded = storage.load_missions().expect("reload multi-pass missions");
    assert_eq!(reloaded.len(), 3);
    assert_eq!(reloaded[0], pass3);
    assert_eq!(reloaded[1], pass2);
    assert_eq!(reloaded[2], pass1);
}

#[test]
fn local_repo_worktree_detection_prompt_compilation_and_toml_compat() {
    let root_tmp = TempDir::new("git_workspace_root");
    let main_repo = root_tmp.path.join("demo-repo");
    let wt_feature = root_tmp.path.join("wt-feature");
    let wt_detached = root_tmp.path.join("wt-detached");
    let wt_pruned = root_tmp.path.join("wt-pruned-missing");
    let nested_subdir = main_repo.join("src/nested");

    // Create main checkout (.git directory + refs/remotes/origin/HEAD + HEAD -> main)
    fs::create_dir_all(main_repo.join(".git/refs/remotes/origin")).unwrap();
    fs::create_dir_all(main_repo.join(".git/refs/heads")).unwrap();
    fs::create_dir_all(&nested_subdir).unwrap();
    fs::write(main_repo.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::write(
        main_repo.join(".git/refs/remotes/origin/HEAD"),
        "ref: refs/remotes/origin/main\n",
    )
    .unwrap();
    fs::write(main_repo.join("Cargo.toml"), "[package]\nname = \"demo-repo\"\n").unwrap();
    fs::write(main_repo.join("AGENTS.md"), "# Agent Rules\n").unwrap();
    fs::create_dir_all(main_repo.join(".github/workflows")).unwrap();
    fs::write(main_repo.join(".github/workflows/ci.yml"), "name: CI\n").unwrap();

    // Linked worktree 1: named feature branch
    let wt1_admin = main_repo.join(".git/worktrees/feat-payments");
    fs::create_dir_all(&wt1_admin).unwrap();
    fs::create_dir_all(&wt_feature).unwrap();
    fs::write(wt_feature.join(".git"), format!("gitdir: {}\n", wt1_admin.display())).unwrap();
    fs::write(wt1_admin.join("commondir"), "../..\n").unwrap();
    fs::write(
        wt1_admin.join("gitdir"),
        format!("{}\n", wt_feature.join(".git").display()),
    )
    .unwrap();
    fs::write(wt1_admin.join("HEAD"), "ref: refs/heads/feat/payments\n").unwrap();
    fs::write(wt_feature.join("Cargo.toml"), "[package]\nname = \"demo-repo\"\n").unwrap();
    fs::write(wt_feature.join("AGENTS.md"), "# Agent Rules\n").unwrap();
    fs::create_dir_all(wt_feature.join(".github/workflows")).unwrap();
    fs::write(wt_feature.join(".github/workflows/ci.yml"), "name: CI\n").unwrap();

    // Linked worktree 2: detached HEAD
    let wt2_admin = main_repo.join(".git/worktrees/detached-exp");
    fs::create_dir_all(&wt2_admin).unwrap();
    fs::create_dir_all(&wt_detached).unwrap();
    fs::write(wt_detached.join(".git"), format!("gitdir: {}\n", wt2_admin.display())).unwrap();
    fs::write(wt2_admin.join("commondir"), "../..\n").unwrap();
    fs::write(
        wt2_admin.join("gitdir"),
        format!("{}\n", wt_detached.join(".git").display()),
    )
    .unwrap();
    fs::write(
        wt2_admin.join("HEAD"),
        "abc1234567890abcdef1234567890abcdef12345\n",
    )
    .unwrap();

    // Stale/pruned worktree entry pointing to non-existent directory (must be ignored)
    let wt3_admin = main_repo.join(".git/worktrees/stale-gone");
    fs::create_dir_all(&wt3_admin).unwrap();
    fs::write(wt3_admin.join("commondir"), "../..\n").unwrap();
    fs::write(
        wt3_admin.join("gitdir"),
        format!("{}\n", wt_pruned.join(".git").display()),
    )
    .unwrap();
    fs::write(wt3_admin.join("HEAD"), "ref: refs/heads/stale/deleted\n").unwrap();

    // 1. Inspect from main repo root
    let from_main = inspect_git_workspace(&main_repo).expect("inspect main repo");
    assert!(from_main.is_git_repo);
    assert_eq!(from_main.repo_name, "demo-repo");
    assert_eq!(from_main.default_base_branch.as_deref(), Some("main"));
    assert_eq!(from_main.worktrees.len(), 3);
    assert!(from_main.worktrees[0].is_main);
    assert_eq!(from_main.worktrees[0].branch.as_deref(), Some("main"));
    assert_eq!(from_main.attached_checkout_idx, Some(0));

    // 2. Inspect directly from a linked worktree folder -> resolves main repo name & pre-selects that worktree
    let from_wt = inspect_git_workspace(&wt_feature).expect("inspect linked worktree");
    assert!(from_wt.is_git_repo);
    assert_eq!(from_wt.repo_name, "demo-repo");
    assert_eq!(from_wt.worktrees.len(), 3);
    let default_wt = from_wt.default_checkout().expect("default checkout");
    assert!(!default_wt.is_main);
    assert_eq!(default_wt.branch.as_deref(), Some("feat/payments"));

    // 3. Inspect from a nested subfolder inside the main repo
    let from_sub = inspect_git_workspace(&nested_subdir).expect("inspect nested subdir");
    assert!(from_sub.is_git_repo);
    assert_eq!(from_sub.repo_name, "demo-repo");
    assert_eq!(from_sub.worktrees.len(), 3);

    // 4. Inspect a plain non-git folder
    let plain_dir = root_tmp.path.join("plain-notes");
    fs::create_dir_all(&plain_dir).unwrap();
    let non_git = inspect_git_workspace(&plain_dir).expect("inspect non-git folder");
    assert!(!non_git.is_git_repo);
    assert_eq!(non_git.repo_name, "plain-notes");
    assert!(non_git.worktrees.is_empty());

    // 5. Attach worktree to a Mission (with NO saved RepoProfile) & compile prompt
    let mut mission = Mission {
        title: "Harden payment webhooks".to_string(),
        extra_checks: vec!["Check {{REPO_NAME}} in {{WORKTREE_PATH}}".to_string()],
        ..Default::default()
    };
    from_wt.apply_to_mission(&mut mission, &wt_feature, None);
    assert!(mission.has_attached_local_repo());
    assert_eq!(mission.attached_repo_display_name(), Some("demo-repo"));
    assert_eq!(mission.branch, "feat/payments");
    assert_eq!(mission.base_branch, "main");
    assert!(mission.worktree_path.is_some());
    assert_eq!(
        mission.attached_target_badge_and_label(),
        Some(("WT", "feat/payments".to_string()))
    );

    let now: Timestamp = "2026-12-08T15:00:00Z".parse().unwrap();
    let compiled_dir = TempDir::new("compiled_attached");
    let compiled = compile_mission(
        &mission,
        None,
        None,
        &focus_chips_catalog(),
        &compiled_dir.path,
        now,
    );
    assert!(
        compiled
            .mission_file_path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .contains("-demo-repo-")
    );
    assert!(compiled.mission_md.contains("Working Directory (Worktree)"));
    assert!(
        compiled
            .mission_md
            .contains(&wt_feature.display().to_string())
    );
    assert!(compiled.mission_md.contains("Main Repo Path"));
    assert!(
        compiled
            .mission_md
            .contains("`feat/payments` -> `main` _(compare against `main`, e.g. `git diff main...HEAD`)_")
    );
    assert!(compiled.mission_md.contains("## Repository Context: `demo-repo`"));
    assert!(compiled.mission_md.contains("Tech Stack (Detected):** Rust"));
    assert!(compiled.mission_md.contains("`AGENTS.md`"));
    assert!(compiled.mission_md.contains("`.github/workflows/ci.yml`"));
    assert!(!compiled.mission_md.contains("Auto-detect the current branch"));
    assert!(compiled.mission_md.contains("Check demo-repo in"));
    assert!(compiled.one_liner.contains("demo-repo"));
    assert!(compiled.one_liner.contains("branch feat/payments -> main"));
    assert!(compiled.one_liner.contains("Worktree:"));

    // 6. Switch target to main checkout -> worktree_path cleared, no redundant main -> main
    from_wt.apply_checkout_to_mission(&mut mission, &from_wt.worktrees[0]);
    assert!(mission.worktree_path.is_none());
    assert_eq!(mission.branch, "main");
    assert!(mission.base_branch.is_empty());
    assert_eq!(
        mission.attached_target_badge_and_label(),
        Some(("GIT", "main".to_string()))
    );
    let compiled_main = compile_mission(
        &mission,
        None,
        None,
        &focus_chips_catalog(),
        &compiled_dir.path,
        now,
    );
    assert!(compiled_main.mission_md.contains("Working Directory:**"));
    assert!(compiled_main.mission_md.contains("`main` _(current branch)_"));
    assert!(!compiled_main.mission_md.contains("`main` -> `main`"));
    assert!(compiled_main.one_liner.contains("Repo:"));

    // 7. Switch target to detached worktree
    let detached_wt = from_wt
        .worktrees
        .iter()
        .find(|w| w.is_detached())
        .expect("detached worktree");
    from_wt.apply_checkout_to_mission(&mut mission, detached_wt);
    assert!(mission.attached_is_detached);
    assert_eq!(mission.branch, "abc1234");
    assert_eq!(
        mission.attached_target_badge_and_label(),
        Some(("WT", "detached @ abc1234".to_string()))
    );

    // 8. Duplicate & next_pass preserve attached repo fields; clear removes them
    let dup = mission.duplicated(&[]);
    assert_eq!(dup.attached_repo_path, mission.attached_repo_path);
    assert_eq!(dup.attached_repo_name, mission.attached_repo_name);
    assert_eq!(dup.worktree_path, mission.worktree_path);
    assert_eq!(dup.attached_is_detached, mission.attached_is_detached);
    let next_p = mission.next_pass(2, mission.id);
    assert_eq!(next_p.attached_repo_path, mission.attached_repo_path);
    assert_eq!(next_p.attached_repo_name, mission.attached_repo_name);
    assert_eq!(next_p.worktree_path, mission.worktree_path);
    assert_eq!(next_p.attached_is_detached, mission.attached_is_detached);

    // 9. TOML persistence round-trip & legacy TOML backwards compatibility
    let store_tmp = TempDir::new("attached_repo_store");
    let storage = StorageManager::with_root(&store_tmp.path);
    storage
        .save_missions(std::slice::from_ref(&mission))
        .expect("save mission with attached repo");
    let reloaded = storage.load_missions().expect("reload mission");
    assert_eq!(reloaded[0], mission);

    let legacy_toml = r#"
schema_version = 1

[data]
items = [
  { id = "00000001-0000-4000-8000-000000000099", title = "Legacy Mission", pr_ref = "", branch = "feat/old", base_branch = "main", status = "Queued", active_chip_ids = [], disabled_step_ids = [], extra_checks = [], dispatch_style = "Concise", notes = "", created_at = "2026-11-01T10:00:00Z" }
]
"#;
    fs::write(storage.missions_index_path(), legacy_toml).expect("write legacy missions.toml");
    let legacy_loaded = storage.load_missions().expect("load legacy missions.toml");
    assert_eq!(legacy_loaded.len(), 1);
    assert_eq!(legacy_loaded[0].title, "Legacy Mission");
    assert!(legacy_loaded[0].attached_repo_path.is_none());
    assert!(legacy_loaded[0].attached_repo_name.is_empty());
    assert!(!legacy_loaded[0].attached_is_detached);
    assert!(legacy_loaded[0].resource_budget.is_empty());

    mission.clear_attached_local_repo();
    assert!(!mission.has_attached_local_repo());
    assert!(mission.attached_target_badge_and_label().is_none());
}

#[test]
fn unhobbled_final_prompt_avoids_boosters_rituals_and_mandatory_delegation() {
    let tmp = TempDir::new("unhobbled_final_prompt");
    let now: Timestamp = "2026-12-09T00:00:00Z".parse().unwrap();
    let tpl = sample_build_and_ship_template();
    let repo = sample_rust_repo(Some(tpl.id));
    let catalog = focus_chips_catalog();

    // 1. Guided mission with squad: goal/brief comes BEFORE execution approach & squad,
    // no boosters/ALL-CAPS banners, no fake Model Hint, no `max 1 pass(es)` on ordinary steps,
    // and delegation is explicitly optional (fold simple work into main loop).
    let guided_mission = Mission {
        id: Uuid::new_v4(),
        title: "Streamline webhook signature check".to_string(),
        repo_id: Some(repo.id),
        template_id: Some(tpl.id),
        extra_checks: vec!["Verify HMAC check happens before JSON decode.".to_string()],
        resource_budget: "~15 min — prioritize minimal fix".to_string(),
        include_report_instructions: true,
        dispatch_style: DispatchStyle::AutoFixAndVerify,
        autonomy: AutonomyLevel::Guided,
        ..Default::default()
    };
    let guided = compile_mission(
        &guided_mission,
        Some(&repo),
        Some(&tpl),
        &catalog,
        &tmp.path,
        now,
    );

    // Goal-first ordering in both mission_md and full_prompt
    let brief_pos = guided.mission_md.find("## Mission Brief").unwrap();
    let repo_pos = guided.mission_md.find("## Repository Context").unwrap();
    let approach_pos = guided.mission_md.find("## Execution Approach").unwrap();
    let squad_pos = guided
        .mission_md
        .find("## Suggested Squad (Adapt or Fold Into Main Loop)")
        .unwrap();
    assert!(brief_pos < repo_pos && repo_pos < approach_pos && approach_pos < squad_pos);
    assert!(guided.full_prompt.starts_with("# SquadDeck Mission: Streamline webhook signature check"));

    // Zero boosters, ALL-CAPS banners, or unbounded verification rituals across all prompt formats
    let banned_hobbles = [
        "SQUADDECK ORCHESTRATION DISPATCH",
        "(Mandatory)",
        "Strict Enforcement",
        "[PARALLEL]",
        "[SEQUENTIAL]",
        "[VERIFIER LOOP]",
        "Model Hint:",
        "zero unverified claims",
        "until green",
        "Requirements & Checks to Verify",
    ];
    for hobble in banned_hobbles {
        assert!(
            !guided.mission_md.contains(hobble)
                && !guided.full_prompt.contains(hobble)
                && !guided.one_liner.contains(hobble),
            "unexpected hobble '{hobble}' in compiled prompt"
        );
    }

    // Ordinary non-verifier steps omit `max 1 pass(es)`, while VerifierLoop retains a bounded retry cap
    assert!(
        guided
            .mission_md
            .contains("#### Codebase Planner (`Architecture Planner` | Read-Only)")
    );
    assert!(
        guided
            .mission_md
            .contains("#### Final Gate Verifier (`Verification Gate` | Read-Only | max 1 pass(es))")
    );
    assert!(
        guided
            .mission_md
            .contains("Run the relevant checks once on the finished work against the criteria above (skip intermediate review loops)")
    );
    // Reporting section also covers task/environment blockers
    assert!(
        guided
            .mission_md
            .contains("blocked by a task or environment issue (such as a missing file, broken tool, or failing credential)")
    );

    // Resource budget appears when set, and is preserved on duplicate & TOML round-trip
    assert!(
        guided
            .mission_md
            .contains("- **Time & Resource Budget:** ~15 min — prioritize minimal fix")
    );
    let dup_guided = guided_mission.duplicated(&[]);
    assert_eq!(dup_guided.resource_budget, guided_mission.resource_budget);
    let budget_store = StorageManager::with_root(&tmp.path);
    budget_store
        .save_missions(std::slice::from_ref(&guided_mission))
        .expect("save mission with resource_budget");
    let reloaded_budget = budget_store
        .load_missions()
        .expect("reload mission with resource_budget");
    assert_eq!(reloaded_budget[0].resource_budget, "~15 min — prioritize minimal fix");

    // 2. Mission WITHOUT any squad/template omits Orchestrator & Model Policy, subagent language, and unset budget
    let solo_mission = Mission {
        id: Uuid::new_v4(),
        title: "Fix typo in README".to_string(),
        repo_id: Some(repo.id),
        template_id: None,
        extra_checks: vec!["Fix spelling in install section.".to_string()],
        autonomy: AutonomyLevel::Guided,
        ..Default::default()
    };
    let solo = compile_mission(&solo_mission, Some(&repo), None, &catalog, &tmp.path, now);
    assert!(!solo.mission_md.contains("Orchestrator & Model Policy"));
    assert!(!solo.mission_md.contains("Subagent Handoffs"));
    assert!(!solo.mission_md.contains("Time & Resource Budget"));
    assert!(!solo.one_liner.contains("Act as the orchestrator"));

    // 3. Strict mode keeps ordered Execution Waves without boosters
    let mut strict_mission = guided_mission.clone();
    strict_mission.autonomy = AutonomyLevel::Strict;
    let strict = compile_mission(
        &strict_mission,
        Some(&repo),
        Some(&tpl),
        &catalog,
        &tmp.path,
        now,
    );
    assert!(strict.mission_md.contains("## Execution Waves"));
    assert!(strict.mission_md.contains("### Wave 1 — Sequential"));
    assert!(strict.mission_md.contains("### Wave 3 — Verifier Loop"));
    assert!(!strict.mission_md.contains("(Mandatory)"));
    assert!(!strict.mission_md.contains("Strict Enforcement"));

    // 4. Autonomous mode frames squad steps as optional focus areas (no waves or contracts)
    let mut auto_mission = guided_mission;
    auto_mission.autonomy = AutonomyLevel::Autonomous;
    let auto = compile_mission(
        &auto_mission,
        Some(&repo),
        Some(&tpl),
        &catalog,
        &tmp.path,
        now,
    );
    assert!(
        auto.mission_md
            .contains("## Optional Focus Areas (Delegate Only If Helpful)")
    );
    assert!(!auto.mission_md.contains("## Execution Waves"));
    assert!(!auto.mission_md.contains("## Final Output Contract"));
}

fn utc_zoned(year: i16, month: i8, day: i8, hour: i8, minute: i8) -> ZonedDateTime {
    jiff::civil::date(year, month, day)
        .at(hour, minute, 0, 0)
        .to_zoned_datetime(TimeZone::UTC)
        .expect("valid UTC zoned datetime")
}

#[test]
fn legacy_missions_toml_without_snooze_field_loads_cleanly() {
    let tmp = TempDir::new("legacy_missions_snooze");
    let storage = StorageManager::with_root(&tmp.path);
    let legacy_id = Uuid::new_v4();
    let legacy_toml = format!(
        r##"schema_version = 1

[data]
items = [
  {{ id = "{legacy_id}", title = "Legacy Mission", pr_ref = "#7", branch = "feat/legacy", base_branch = "main", status = "Queued", active_chip_ids = [], disabled_step_ids = [], extra_checks = [], dispatch_style = "Concise", autonomy = "Guided", mode = "Normal", notes = "", created_at = "2026-11-25T18:00:00Z" }}
]
"##
    );
    fs::write(storage.missions_index_path(), legacy_toml).expect("write legacy missions.toml");

    let loaded = storage.load_missions().expect("load legacy missions");
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].id, legacy_id);
    assert_eq!(loaded[0].snoozed_until, None);
    assert!(!loaded[0].is_snoozed_at(Timestamp::now()));
}

#[test]
fn mission_snooze_persists_round_trip() {
    let tmp = TempDir::new("mission_snooze_round_trip");
    let storage = StorageManager::with_root(&tmp.path);
    let until: Timestamp = "2026-12-14T09:00:00Z".parse().unwrap();
    let mission = Mission {
        id: Uuid::new_v4(),
        title: "Snoozed Mission".to_string(),
        status: MissionStatus::Queued,
        snoozed_until: Some(until),
        ..Default::default()
    };

    storage
        .save_missions(std::slice::from_ref(&mission))
        .expect("save snoozed mission");
    let loaded = storage.load_missions().expect("reload snoozed mission");
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0], mission);
    assert_eq!(loaded[0].snoozed_until, Some(until));
    let just_before = Timestamp::from_second(until.as_second() - 1).unwrap();
    assert!(loaded[0].is_snoozed_at(just_before));

    assert_eq!(mission.duplicated(&[]).snoozed_until, None);
    assert_eq!(mission.next_pass(2, mission.id).snoozed_until, None);

    let report = AgentReport {
        id: Uuid::new_v4(),
        created_at: Timestamp::now(),
        agent: "Verifier".to_string(),
        verdict: ReportVerdict::Approve,
        summary: "Looks good".to_string(),
        findings: Vec::new(),
    };
    let follow_up = mission.next_pass_from_report(&report, 2, mission.id);
    assert_eq!(follow_up.snoozed_until, None);
}

#[test]
fn snooze_presets_resolve_sort_dedupe_and_skip_past_evening() {
    // Thursday 2026-12-10, 09:00 UTC.
    let morning = utc_zoned(2026, 12, 10, 9, 0);
    let presets = resolve_snooze_presets(&morning);
    let labels: Vec<&str> = presets.iter().map(|preset| preset.label.as_str()).collect();
    assert!(labels.contains(&"This evening"));
    assert_eq!(presets.last().map(|p| p.label.as_str()), Some("Indefinitely"));
    assert!(is_indefinite_snooze(
        presets.last().expect("indefinite preset").snoozed_until
    ));

    let finite: Vec<_> = presets
        .iter()
        .filter(|preset| !is_indefinite_snooze(preset.snoozed_until))
        .collect();
    for pair in finite.windows(2) {
        assert!(
            pair[0].snoozed_until <= pair[1].snoozed_until,
            "finite presets should be sorted soonest-first"
        );
    }
    let minutes: HashSet<i64> = finite
        .iter()
        .map(|preset| preset.snoozed_until.as_second().div_euclid(60))
        .collect();
    assert_eq!(
        minutes.len(),
        finite.len(),
        "presets should be deduplicated by wake minute"
    );

    let hour = presets
        .iter()
        .find(|preset| preset.id == "after:60")
        .expect("one hour preset");
    assert_eq!(hour.when_label, "10:00 AM");
    let evening = presets
        .iter()
        .find(|preset| preset.id == "at:today:18:00")
        .expect("evening preset");
    assert_eq!(evening.when_label, "6:00 PM");
    let tomorrow = presets
        .iter()
        .find(|preset| preset.id == "at:tomorrow:09:00")
        .expect("tomorrow preset");
    assert_eq!(tomorrow.when_label, "9:00 AM");
    let monday = presets
        .iter()
        .find(|preset| preset.id == "at:monday:09:00")
        .expect("monday preset");
    assert_eq!(monday.label, "Next week");
    assert_eq!(monday.when_label, "Mon 9:00 AM");

    // After 18:00 local the evening preset is omitted.
    let evening_now = utc_zoned(2026, 12, 10, 19, 0);
    let evening_presets = resolve_snooze_presets(&evening_now);
    assert!(
        !evening_presets
            .iter()
            .any(|preset| preset.id == "at:today:18:00")
    );

    // Sunday: tomorrow (Monday 09:00) and the next-Monday preset collapse.
    let sunday = utc_zoned(2026, 12, 13, 9, 0);
    let sunday_presets = resolve_snooze_presets(&sunday);
    let tomorrow_count = sunday_presets
        .iter()
        .filter(|preset| preset.label == "Tomorrow")
        .count();
    assert_eq!(tomorrow_count, 1);
    let sunday_minutes: HashSet<i64> = sunday_presets
        .iter()
        .filter(|preset| !is_indefinite_snooze(preset.snoozed_until))
        .map(|preset| preset.snoozed_until.as_second().div_euclid(60))
        .collect();
    assert_eq!(
        sunday_minutes.len(),
        sunday_presets.len() - 1,
        "Sunday presets should not duplicate wake minutes"
    );
    assert_eq!(
        sunday_presets.last().map(|p| p.label.as_str()),
        Some("Indefinitely")
    );
}

#[test]
fn custom_snooze_resolution_validates_date_time_and_duration() {
    let now = utc_zoned(2026, 12, 10, 9, 0);
    let now_ts = now.timestamp();

    let wake = resolve_custom_date_time("2026-12-14", "14:30", &now).expect("valid date/time");
    assert_eq!(
        format_wake_summary(wake, &now),
        "Mon, Dec 14 at 2:30 PM"
    );
    assert_eq!(
        format_snoozed_until_phrase(wake, &now),
        "Snoozed until Mon, Dec 14 at 2:30 PM"
    );
    assert_eq!(
        format_snoozed_until_phrase(indefinite_snooze_until(), &now),
        "Snoozed indefinitely"
    );
    let wake_12h =
        resolve_custom_date_time("2026-12-14", "2:30 PM", &now).expect("valid 12h time");
    assert_eq!(wake, wake_12h);

    assert!(resolve_custom_date_time("2026-02-30", "10:00", &now).is_err());
    assert!(resolve_custom_date_time("2026-12-14", "25:00", &now).is_err());
    assert!(resolve_custom_date_time("2026-12-14", "10:75", &now).is_err());
    assert!(resolve_custom_date_time("2026-12-09", "10:00", &now).is_err());

    let plus_45 = resolve_custom_duration("45", DurationUnit::Minutes, now_ts)
        .expect("45 minutes");
    assert_eq!(plus_45.as_second(), now_ts.as_second() + 45 * 60);
    let plus_2h = resolve_custom_duration("2", DurationUnit::Hours, now_ts).expect("2 hours");
    assert_eq!(plus_2h.as_second(), now_ts.as_second() + 2 * 3600);
    let plus_3d = resolve_custom_duration("3", DurationUnit::Days, now_ts).expect("3 days");
    assert_eq!(plus_3d.as_second(), now_ts.as_second() + 3 * 86_400);
    assert!(resolve_custom_duration("0", DurationUnit::Minutes, now_ts).is_err());
    assert!(resolve_custom_duration("-1", DurationUnit::Hours, now_ts).is_err());
    assert!(resolve_custom_duration("abc", DurationUnit::Days, now_ts).is_err());

    assert_eq!(
        snooze_wake_label(
            Timestamp::from_second(now_ts.as_second() + 45 * 60).unwrap(),
            now_ts
        ),
        "45m"
    );
    assert_eq!(
        snooze_wake_label(
            Timestamp::from_second(now_ts.as_second() + 2 * 3600).unwrap(),
            now_ts
        ),
        "2h"
    );
    assert_eq!(
        snooze_wake_label(
            Timestamp::from_second(now_ts.as_second() + 3 * 86_400).unwrap(),
            now_ts
        ),
        "3d"
    );
    assert_eq!(
        snooze_wake_label(indefinite_snooze_until(), now_ts),
        "∞"
    );
    assert_eq!(snooze_wake_label(now_ts, now_ts), "now");

    let presets = resolve_snooze_presets(&now);
    let one_hour = presets
        .iter()
        .find(|preset| preset.id == "after:60")
        .expect("one hour preset");
    let click = Timestamp::from_second(now_ts.as_second() + 600).unwrap();
    assert_eq!(
        pick_snooze_preset(one_hour, click)
            .expect("duration preset always resolves")
            .as_second(),
        click.as_second() + 3600
    );
    let evening = presets
        .iter()
        .find(|preset| preset.id == "at:today:18:00")
        .expect("evening preset");
    let after_evening = utc_zoned(2026, 12, 10, 20, 0).timestamp();
    assert!(pick_snooze_preset(evening, after_evening).is_none());
    let indefinite = presets
        .iter()
        .find(|preset| preset.id == "indefinite")
        .expect("indefinite preset");
    assert_eq!(
        pick_snooze_preset(indefinite, now_ts),
        Some(indefinite_snooze_until())
    );

    let (date, time) = default_custom_date_time(&now);
    assert_eq!(date, "2026-12-10");
    assert_eq!(time, "10:00");
}
