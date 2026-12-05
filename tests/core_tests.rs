use std::fs;
use std::path::PathBuf;

use chrono::{NaiveDate, TimeZone, Utc};
use uuid::Uuid;

use squaddeck::compiler::{compile_mission, render_agents_md};
use squaddeck::fuzzy::fuzzy_match;
use squaddeck::model::{
    AgentReport, AutonomyLevel, DailyStats, DispatchStyle, Mission, MissionMode, MissionStatus,
    RepoCommands, RepoProfile, RepoVar, ReportVerdict, SubagentStep,
};
use squaddeck::presets::{
    focus_chips_catalog, merge_sample_presets, seed_initial_data,
    repos::REPO_ACME_API_RUST,
    templates::{TPL_BUGFIX_HUNTER, TPL_DEEP_PR_REVIEW},
};
use squaddeck::storage::mission_writer::{mission_filename, write_mission_file};
use squaddeck::storage::toml_store::{load_toml_safe, write_toml_atomic};
use squaddeck::storage::{AppData, StorageManager};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("squaddeck_{prefix}_{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp dir");
        Self { path: dir }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn toml_round_trip_and_corrupt_backup_recovery() {
    let tmp = TempDir::new("storage");
    let manager = StorageManager::with_root(&tmp.path);

    let (seeded, warnings) = manager.load_or_seed().expect("initial seed");
    assert!(warnings.is_empty());
    assert_eq!(seeded.repos.len(), 3);
    assert_eq!(seeded.templates.len(), 5);
    assert_eq!(seeded.blueprints.len(), 8);
    assert_eq!(seeded.missions.len(), 3);

    // Reload from disk and verify exact equality.
    let (reloaded, warnings2) = manager.load_or_seed().expect("reload");
    assert!(warnings2.is_empty());
    assert_eq!(seeded, reloaded);

    // Corrupt repos.toml and confirm safe recovery + .bak.<timestamp> creation.
    fs::write(manager.repos_path(), "<<< NOT VALID TOML >>> [[[").expect("corrupt write");
    let (recovered, warnings3) = manager.load_or_seed().expect("recover corrupt file");
    assert_eq!(warnings3.len(), 1);
    assert!(warnings3[0].contains("Corrupt TOML"));
    assert_eq!(recovered.repos.len(), 3); // fell back to sample repos safely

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
    let repo = seeded.repos[0].clone();
    write_toml_atomic(&custom_path, &repo).expect("atomic write");
    let (loaded_repo, warn_repo) = load_toml_safe::<RepoProfile>(&custom_path).expect("load repo");
    assert!(warn_repo.is_none());
    assert_eq!(loaded_repo.as_ref(), Some(&repo));
}

#[test]
fn deterministic_slug_and_mission_markdown_writer() {
    let tmp = TempDir::new("slug");
    let data = seed_initial_data();
    let repo = &data.repos[0];
    let fixed_dt = Utc.with_ymd_and_hms(2026, 11, 25, 14, 30, 0).unwrap();

    let mission = Mission {
        title: "Stripe Webhook Idempotency & Replay Guard (Fix!!)".to_string(),
        pr_ref: "#418".to_string(),
        ..Default::default()
    };

    let name_a = mission_filename(&mission, Some(repo), fixed_dt);
    let name_b = mission_filename(&mission, Some(repo), fixed_dt);
    assert_eq!(name_a, name_b);
    assert!(name_a.starts_with("2026-11-25-acme-api-rust-"));
    assert!(name_a.ends_with(".md"));
    assert!(name_a.len() <= 80);
    assert!(
        name_a
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.')
    );

    // Very long title must stay bounded <= 80 chars.
    let long_mission = Mission {
        title: "Extremely long PR title with lots of words and special chars @@@ ### $$$ to ensure bounded filename length".to_string(),
        pr_ref: "#9999".to_string(),
        ..Default::default()
    };
    let long_name = mission_filename(&long_mission, Some(repo), fixed_dt);
    assert!(long_name.len() <= 80);
    assert!(long_name.ends_with(".md"));

    let written_path =
        write_mission_file(&tmp.path, &name_a, "# Mission Body\n").expect("write md");
    assert_eq!(fs::read_to_string(written_path).unwrap(), "# Mission Body\n");
}

#[test]
fn daily_stats_streak_logic() {
    let mut stats = DailyStats::default();
    let day1 = NaiveDate::from_ymd_opt(2026, 11, 20).unwrap();
    let day2 = NaiveDate::from_ymd_opt(2026, 11, 21).unwrap();
    let day4 = NaiveDate::from_ymd_opt(2026, 11, 23).unwrap();

    // First completion ever
    stats.record_completion(day1);
    assert_eq!(stats.cleared_today, 1);
    assert_eq!(stats.streak_days, 1);
    assert_eq!(stats.total_cleared_all_time, 1);

    // Same day completion increments cleared_today, keeps streak_days = 1
    stats.record_completion(day1);
    assert_eq!(stats.cleared_today, 2);
    assert_eq!(stats.streak_days, 1);
    assert_eq!(stats.total_cleared_all_time, 2);

    // Consecutive day increments streak_days and resets cleared_today to 1
    stats.record_completion(day2);
    assert_eq!(stats.cleared_today, 1);
    assert_eq!(stats.streak_days, 2);
    assert_eq!(stats.total_cleared_all_time, 3);

    // Skipping a day resets streak_days to 1
    stats.record_completion(day4);
    assert_eq!(stats.cleared_today, 1);
    assert_eq!(stats.streak_days, 1);
    assert_eq!(stats.total_cleared_all_time, 4);
    assert_eq!(stats.last_active_date, Some(day4));
}

#[test]
fn fuzzy_match_ranking_and_indices() {
    let exact_boundary = fuzzy_match("dpr", "deep-pull-review").expect("matches boundary");
    let scattered = fuzzy_match("dpr", "dxxexxpxxpxxr").expect("matches scattered");
    assert!(
        exact_boundary.score > scattered.score,
        "boundary match ({}) should outrank scattered match ({})",
        exact_boundary.score,
        scattered.score
    );
    assert_eq!(exact_boundary.indices, vec![0, 5, 10]);

    let word_consecutive = fuzzy_match("dpr", "deep-pr-review").expect("matches d-pr");
    assert_eq!(word_consecutive.indices, vec![0, 5, 6]);

    let consecutive = fuzzy_match("stripe", "PR #418: Stripe webhook").expect("matches stripe");
    assert_eq!(consecutive.indices, vec![9, 10, 11, 12, 13, 14]);

    let camel = fuzzy_match("fgv", "FinalGateVerifier").expect("camelCase boundary");
    assert_eq!(camel.indices, vec![0, 5, 9]);

    assert!(fuzzy_match("zzz", "acme-api-rust").is_none());
}

#[test]
fn zero_metadata_mission_compiles_with_workspace_auto_detection_and_unique_filenames() {
    let tmp = TempDir::new("zero_meta");
    let data = seed_initial_data();
    let repo = data
        .repos
        .iter()
        .find(|r| r.id == REPO_ACME_API_RUST)
        .unwrap();
    let template = data
        .templates
        .iter()
        .find(|t| t.id == TPL_DEEP_PR_REVIEW)
        .unwrap();
    let catalog = focus_chips_catalog();
    let now = Utc.with_ymd_and_hms(2026, 11, 27, 14, 0, 0).unwrap();

    // Create two missions with zero manually typed PR number, branch, base branch, or title.
    let m1 = Mission {
        id: Uuid::from_u128(0x1111_2222_3333_4444_8555_6666_7777_8888),
        repo_id: Some(repo.id),
        template_id: Some(template.id),
        ..Default::default()
    };
    let m2 = Mission {
        id: Uuid::from_u128(0xaaaa_bbbb_cccc_4ddd_8eee_ffff_0000_1111),
        repo_id: Some(repo.id),
        template_id: Some(template.id),
        ..Default::default()
    };

    assert!(m1.pr_ref.is_empty());
    assert!(m1.branch.is_empty());
    assert!(m1.base_branch.is_empty());
    assert!(m1.title.is_empty());

    let compiled1 = compile_mission(&m1, Some(repo), Some(template), &catalog, &tmp.path, now);
    let compiled2 = compile_mission(&m2, Some(repo), Some(template), &catalog, &tmp.path, now);

    // Distinct filenames so rapid reviews on the same repo/day don't overwrite each other.
    assert_ne!(compiled1.mission_file_path, compiled2.mission_file_path);

    // Clean heading derived from template + repo (never "Untitled Mission")
    assert!(
        compiled1
            .mission_md
            .contains("# SquadDeck Mission: Deep PR Review Squad — acme-api-rust")
    );
    // Explicit workspace auto-detection guidance and zero ugly raw placeholders
    assert!(
        compiled1
            .mission_md
            .contains("Auto-detect the current branch, base branch, git diff, and any linked PR")
    );
    assert!(
        compiled1
            .one_liner
            .contains("Auto-detect the active branch, diff, and PR from this workspace.")
    );
    assert!(!compiled1.mission_md.contains("<PR>"));
    assert!(!compiled1.mission_md.contains("<branch>"));
    assert!(!compiled1.mission_md.contains("<worktree-path>"));
    assert!(!compiled1.mission_md.contains("{{"));

    // Legacy templates that still reference {{PR_REF}} / {{BRANCH}} / {{BASE_BRANCH}}
    // substitute natural English rather than ugly angle-bracket placeholders.
    let mut legacy_tpl = template.clone();
    legacy_tpl.orchestrator_system_directive =
        "Review {{PR_REF}} on {{BRANCH}} into {{BASE_BRANCH}} at {{WORKTREE_PATH}}.".to_string();
    let compiled_legacy =
        compile_mission(&m1, Some(repo), Some(&legacy_tpl), &catalog, &tmp.path, now);
    assert!(compiled_legacy.mission_md.contains(
        "Review the current PR / changes on the current branch into the repo's default base branch at the current working directory."
    ));
}

#[test]
fn compiler_substitution_disabled_steps_extra_checks_styles_and_agents_md() {
    let tmp = TempDir::new("compiler");
    let data = seed_initial_data();
    let mut repo = data
        .repos
        .iter()
        .find(|r| r.id == REPO_ACME_API_RUST)
        .unwrap()
        .clone();
    repo.custom_vars.push(RepoVar {
        key: "CUSTOM_GATE".to_string(),
        value: "cargo sqlx prepare --check".to_string(),
    });

    let mut template = data
        .templates
        .iter()
        .find(|t| t.id == TPL_DEEP_PR_REVIEW)
        .unwrap()
        .clone();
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

    let now = Utc.with_ymd_and_hms(2026, 11, 25, 18, 0, 0).unwrap();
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

    // Extra checks injected into PR Mission Brief AND Final Gate Verifier wave (Guided default)
    assert!(compiled.mission_md.contains("PR-Specific Checks"));
    assert!(
        compiled
            .mission_md
            .contains("Verify Stripe signature check precedes JSON decode.")
    );
    assert!(compiled.mission_md.contains("PR Checks to Verify"));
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
fn verification_guidance_auto_detect_and_legacy_commands_compat() {
    let tmp = TempDir::new("verification_compat");
    let data = seed_initial_data();
    let mut template = data
        .templates
        .iter()
        .find(|t| t.id == TPL_DEEP_PR_REVIEW)
        .unwrap()
        .clone();
    template.steps[4]
        .objective
        .push_str(" Legacy fallback: {{TEST_CMD}} / {{LINT_CMD}}.");

    let catalog = focus_chips_catalog();
    let now = Utc.with_ymd_and_hms(2026, 11, 26, 11, 0, 0).unwrap();

    // 1. Blank verification_notes + blank commands -> auto-detect guidance everywhere
    let blank_repo = RepoProfile {
        id: Uuid::new_v4(),
        name: "zero-config-repo".to_string(),
        slug: "zero-config-repo".to_string(),
        default_base_branch: "main".to_string(),
        ..Default::default()
    };
    let mission = Mission {
        id: Uuid::new_v4(),
        title: "PR #77: Zero-setup verification".to_string(),
        pr_ref: "#77".to_string(),
        branch: "feat/zero-setup".to_string(),
        repo_id: Some(blank_repo.id),
        template_id: Some(template.id),
        ..Default::default()
    };

    let compiled_blank = compile_mission(
        &mission,
        Some(&blank_repo),
        Some(&template),
        &catalog,
        &tmp.path,
        now,
    );
    assert!(compiled_blank.mission_md.contains("### Verification Guidance"));
    assert!(compiled_blank.mission_md.contains(
        "- Auto-detect and run the repository's standard verification checks (tests, lint, typecheck, build as applicable)."
    ));
    assert!(
        compiled_blank
            .mission_md
            .contains("auto-detect and run the repository's standard verification checks")
    );
    assert!(compiled_blank.mission_md.contains("the repo's test suite"));
    assert!(compiled_blank.mission_md.contains("the repo's linter"));

    let blank_agents = render_agents_md(&blank_repo, Some(&template));
    assert!(blank_agents.contains("## Verification Guidance"));
    assert!(blank_agents.contains(
        "- Auto-detect and run the repository's standard verification checks (tests, lint, typecheck, build as applicable)."
    ));

    // 2. Legacy TOML with [commands] and no verification_notes deserializes & renders cleanly
    let legacy_repo_toml = r#"
id = "00000002-0000-4000-8000-000000000088"
name = "legacy-service"
slug = "legacy-service"
default_base_branch = "main"

[commands]
test = "pytest -q"
lint = "ruff check ."
build = ""
typecheck = "mypy src"
"#;
    let legacy_repo: RepoProfile =
        toml::from_str(legacy_repo_toml).expect("parse legacy repo TOML");
    assert!(legacy_repo.verification_notes.is_empty());
    assert_eq!(
        legacy_repo.commands,
        RepoCommands {
            test: "pytest -q".to_string(),
            lint: "ruff check .".to_string(),
            build: String::new(),
            typecheck: "mypy src".to_string(),
        }
    );

    let compiled_legacy = compile_mission(
        &mission,
        Some(&legacy_repo),
        Some(&template),
        &catalog,
        &tmp.path,
        now,
    );
    assert!(compiled_legacy.mission_md.contains("- **Test:** `pytest -q`"));
    assert!(compiled_legacy.mission_md.contains("- **Lint:** `ruff check .`"));
    assert!(compiled_legacy.mission_md.contains("- **Typecheck:** `mypy src`"));
    assert!(compiled_legacy.mission_md.contains("Legacy fallback: pytest -q / ruff check ."));

    let legacy_agents = render_agents_md(&legacy_repo, Some(&template));
    assert!(legacy_agents.contains("- **Test:** `pytest -q`"));
    assert!(legacy_agents.contains("- **Lint:** `ruff check .`"));
    assert!(legacy_agents.contains("- **Typecheck:** `mypy src`"));
}

#[test]
fn presets_merge_is_idempotent() {
    let mut data: AppData = seed_initial_data();
    let repo_count = data.repos.len();
    let tpl_count = data.templates.len();
    let bp_count = data.blueprints.len();

    // Merging again should not duplicate anything
    merge_sample_presets(&mut data);
    assert_eq!(data.repos.len(), repo_count);
    assert_eq!(data.templates.len(), tpl_count);
    assert_eq!(data.blueprints.len(), bp_count);

    // Deleting one sample repo and one template, then merging, restores only the missing ones
    data.repos.remove(0);
    data.templates.remove(1);
    merge_sample_presets(&mut data);
    assert_eq!(data.repos.len(), repo_count);
    assert_eq!(data.templates.len(), tpl_count);
    assert_eq!(data.blueprints.len(), bp_count);
}

#[test]
fn autonomy_levels_compile_modes_and_toml_backwards_compat() {
    let tmp = TempDir::new("autonomy");
    let data = seed_initial_data();
    let repo = data
        .repos
        .iter()
        .find(|r| r.id == REPO_ACME_API_RUST)
        .unwrap();
    let template = data
        .templates
        .iter()
        .find(|t| t.id == TPL_DEEP_PR_REVIEW)
        .unwrap();
    let catalog = focus_chips_catalog();
    let now = Utc.with_ymd_and_hms(2026, 11, 26, 10, 0, 0).unwrap();

    let mut base_mission = Mission {
        id: Uuid::new_v4(),
        title: "PR #501: Auth session rotation".to_string(),
        pr_ref: "#501".to_string(),
        branch: "feat/session-rotation".to_string(),
        base_branch: "main".to_string(),
        repo_id: Some(repo.id),
        template_id: Some(template.id),
        status: MissionStatus::Queued,
        active_chip_ids: vec!["security-scan".into()],
        disabled_step_ids: vec![template.steps[1].id],
        extra_checks: vec!["Verify token rotation invalidates prior refresh token.".to_string()],
        dispatch_style: DispatchStyle::Concise,
        notes: "Touch auth/session.rs carefully.".to_string(),
        ..Default::default()
    };
    assert_eq!(base_mission.autonomy, AutonomyLevel::Guided);

    // 1. Autonomous mode: high autonomy, no rigid boilerplate
    base_mission.autonomy = AutonomyLevel::Autonomous;
    let auto = compile_mission(
        &base_mission,
        Some(repo),
        Some(template),
        &catalog,
        &tmp.path,
        now,
    );
    assert!(auto.one_liner.contains("context & goals"));
    assert!(auto.one_liner.contains("Decide your own subagent split"));
    assert!(auto.mission_md.contains("High Autonomy"));
    assert!(auto.mission_md.contains("### PR-Specific Things to Check"));
    assert!(auto.mission_md.contains("### Suggested Focus Angles"));
    assert!(
        auto.mission_md
            .contains("## Suggested Specialist Angles (Adapt Freely)")
    );
    assert!(!auto.mission_md.contains("Mandatory"));
    assert!(!auto.mission_md.contains("Guardrails:"));
    assert!(!auto.mission_md.contains("Output Contract:"));
    assert!(!auto.mission_md.contains("## Final Output Contract"));
    assert!(!auto.mission_md.contains("max 1 pass(es)"));
    assert!(!auto.mission_md.contains("[PARALLEL]"));
    assert!(!auto.mission_md.contains("Read-Only"));
    assert!(auto.full_prompt.contains("full autonomy"));
    assert!(
        !auto
            .full_prompt
            .contains("Coordinate all active subagent waves in order")
    );

    // 2. Guided mode (default): structured playbook inviting adaptation
    base_mission.autonomy = AutonomyLevel::Guided;
    let guided = compile_mission(
        &base_mission,
        Some(repo),
        Some(template),
        &catalog,
        &tmp.path,
        now,
    );
    assert!(guided.one_liner.contains("as a playbook"));
    assert!(guided.one_liner.contains("adapt the subagent plan"));
    assert!(guided.mission_md.contains("Guided Playbook (Default)"));
    assert!(guided.mission_md.contains("### PR-Specific Checks"));
    assert!(!guided.mission_md.contains("(Mandatory)"));
    assert!(guided.mission_md.contains("PR Checks to Verify"));
    assert!(guided.mission_md.contains("## Execution Waves"));
    assert!(guided.full_prompt.contains("flexible playbook"));

    // 3. Strict mode: full wave ordering, guardrails, and mandatory enforcement
    base_mission.autonomy = AutonomyLevel::Strict;
    let strict = compile_mission(
        &base_mission,
        Some(repo),
        Some(template),
        &catalog,
        &tmp.path,
        now,
    );
    assert!(strict.one_liner.contains("and execute the"));
    assert!(strict.mission_md.contains("Strict Enforcement"));
    assert!(strict.mission_md.contains("### PR-Specific Extra Checks (Mandatory)"));
    assert!(strict.mission_md.contains("Mandatory PR Extra Checks to Verify"));
    assert!(strict.mission_md.contains("## Execution Waves"));
    assert!(strict.mission_md.contains("## Final Output Contract"));
    assert!(strict.mission_md.contains("Guardrails:"));
    assert!(
        strict
            .full_prompt
            .contains("Coordinate all active subagent waves in order")
    );

    // 4. Backwards-compatible TOML deserialization when `autonomy` / `default_autonomy` are omitted
    let legacy_mission_toml = r##"
id = "00000005-0000-4000-8000-000000000099"
title = "Legacy PR #12"
pr_ref = "#12"
branch = "fix/legacy"
base_branch = "main"
status = "Queued"
dispatch_style = "Concise"
"##;
    let parsed_mission: Mission = toml::from_str(legacy_mission_toml).expect("parse legacy mission");
    assert_eq!(parsed_mission.autonomy, AutonomyLevel::Guided);

    let legacy_settings_toml = r#"
theme = "Dark"
default_dispatch_style = "Concise"
auto_copy_on_dispatch = true
auto_mark_dispatched_on_copy = true
default_sprint_minutes = 15
hide_done_in_queue = false
"#;
    let parsed_settings: squaddeck::model::AppSettings =
        toml::from_str(legacy_settings_toml).expect("parse legacy settings");
    assert_eq!(parsed_settings.default_autonomy, AutonomyLevel::Guided);
}

#[test]
fn legacy_worktree_metadata_remains_compatible_in_compiler_and_toml() {
    let data = seed_initial_data();
    let mut repo = data.repos[0].clone();
    repo.local_path = Some(PathBuf::from("/code/acme-api"));
    let template = &data.templates[0];
    let catalog = focus_chips_catalog();
    let tmp = TempDir::new("wt_compile");
    let now = Utc.with_ymd_and_hms(2026, 4, 20, 12, 0, 0).unwrap();

    let mut mission = Mission {
        title: "Worktree PR".to_string(),
        pr_ref: "#512".to_string(),
        branch: "feat/worktree-flow".to_string(),
        base_branch: "main".to_string(),
        worktree_path: Some(PathBuf::from("/code/acme-api-wt-512")),
        repo_id: Some(repo.id),
        template_id: Some(template.id),
        notes: "Inspect changes at {{WORKTREE_PATH}}.".to_string(),
        ..Default::default()
    };

    let compiled = compile_mission(
        &mission,
        Some(&repo),
        Some(template),
        &catalog,
        &tmp.path,
        now,
    );
    assert!(
        compiled
            .mission_md
            .contains("- **Worktree Path:** `/code/acme-api-wt-512`")
    );
    assert!(
        compiled
            .mission_md
            .contains("do not `git checkout` this branch in the main repo")
    );
    assert!(
        compiled
            .mission_md
            .contains("- **Working Directory (Worktree):** `/code/acme-api-wt-512`")
    );
    assert!(
        compiled
            .mission_md
            .contains("- **Main Repo Path:** `/code/acme-api`")
    );
    assert!(
        compiled
            .mission_md
            .contains("Inspect changes at /code/acme-api-wt-512.")
    );
    assert!(
        compiled
            .one_liner
            .contains("Worktree: /code/acme-api-wt-512")
    );

    // TOML roundtrip preserves legacy worktree_path
    let encoded = toml::to_string(&mission).expect("encode mission");
    let decoded: Mission = toml::from_str(&encoded).expect("decode mission");
    assert_eq!(
        decoded.worktree_path,
        Some(PathBuf::from("/code/acme-api-wt-512"))
    );

    // Clearing worktree_path falls back to standard Local Path
    mission.worktree_path = None;
    let compiled_no_wt = compile_mission(
        &mission,
        Some(&repo),
        Some(template),
        &catalog,
        &tmp.path,
        now,
    );
    assert!(
        compiled_no_wt
            .mission_md
            .contains("- **Local Path:** `/code/acme-api`")
    );
    assert!(!compiled_no_wt.mission_md.contains("Worktree Path:"));
}

#[test]
fn font_definitions_and_standalone_apply_theme_register_semibold_and_fallbacks() {
    use egui::{FontFamily, TextStyle};
    use squaddeck::model::ThemeMode;
    use squaddeck::ui::theme::{apply_theme, build_font_definitions, semibold_family};

    let defs = build_font_definitions();
    assert!(defs.font_data.contains_key("inter_regular"));
    assert!(defs.font_data.contains_key("inter_semibold"));
    assert!(defs.font_data.contains_key("jetbrains_mono"));

    let prop = defs
        .families
        .get(&FontFamily::Proportional)
        .expect("Proportional family");
    assert_eq!(prop.first().map(String::as_str), Some("inter_regular"));
    assert!(
        prop.len() > 1,
        "Proportional family should preserve egui fallback fonts"
    );

    let mono = defs
        .families
        .get(&FontFamily::Monospace)
        .expect("Monospace family");
    assert_eq!(mono.first().map(String::as_str), Some("jetbrains_mono"));
    assert!(
        mono.len() > 1,
        "Monospace family should preserve egui fallback fonts"
    );

    let semi = defs
        .families
        .get(&semibold_family())
        .expect("SemiBold family");
    assert_eq!(semi.first().map(String::as_str), Some("inter_semibold"));
    assert!(semi.contains(&"inter_regular".to_string()));

    // Calling apply_theme on a fresh Context without prior install_fonts must auto-install fonts
    // and never panic when laying out Heading or SemiBold text.
    let ctx = egui::Context::default();
    let _tokens = apply_theme(&ctx, ThemeMode::Dark);
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("Heading uses SemiBold automatically");
            ui.label(
                egui::RichText::new("Explicit SemiBold")
                    .family(semibold_family())
                    .size(16.0),
            );
            assert_eq!(
                ui.style().text_styles.get(&TextStyle::Heading),
                Some(&egui::FontId::new(16.0, semibold_family()))
            );
        });
    });
    output.textures_delta.clear();
}

#[test]
fn mission_filename_preserves_short_id_for_extra_checks_and_long_chip_lists() {
    let tmp = TempDir::new("filename_unique");
    let data = seed_initial_data();
    let repo = data
        .repos
        .iter()
        .find(|r| r.id == REPO_ACME_API_RUST)
        .unwrap();
    let template = data
        .templates
        .iter()
        .find(|t| t.id == TPL_DEEP_PR_REVIEW)
        .unwrap();
    let catalog = focus_chips_catalog();
    let now = Utc.with_ymd_and_hms(2026, 11, 27, 14, 0, 0).unwrap();

    // Two missions with identical long extra checks still get distinct filenames with short_id intact.
    let id1 = Uuid::from_u128(0x1111_2222_3333_4444_8555_6666_7777_8888);
    let id2 = Uuid::from_u128(0xaaaa_bbbb_cccc_4ddd_8eee_ffff_0000_1111);
    let long_check =
        "Verify authentication middleware rejects expired tokens and logs replay attempts".to_string();
    let m1 = Mission {
        id: id1,
        repo_id: Some(repo.id),
        template_id: Some(template.id),
        extra_checks: vec![long_check.clone()],
        ..Default::default()
    };
    let m2 = Mission {
        id: id2,
        repo_id: Some(repo.id),
        template_id: Some(template.id),
        extra_checks: vec![long_check],
        ..Default::default()
    };
    let f1 = mission_filename(&m1, Some(repo), now);
    let f2 = mission_filename(&m2, Some(repo), now);
    assert_ne!(f1, f2);
    assert!(f1.ends_with("-11112222.md"), "got {f1}");
    assert!(f2.ends_with("-aaaabbbb.md"), "got {f2}");

    // Many active focus chips must not truncate away the short_id suffix.
    let many_chips: Vec<String> = catalog.iter().take(5).map(|c| c.id.clone()).collect();
    let c1 = Mission {
        id: id1,
        repo_id: Some(repo.id),
        active_chip_ids: many_chips.clone(),
        ..Default::default()
    };
    let c2 = Mission {
        id: id2,
        repo_id: Some(repo.id),
        active_chip_ids: many_chips,
        ..Default::default()
    };
    let fc1 = mission_filename(&c1, Some(repo), now);
    let fc2 = mission_filename(&c2, Some(repo), now);
    assert_ne!(fc1, fc2);
    assert!(fc1.ends_with("-11112222.md"), "got {fc1}");
    assert!(fc2.ends_with("-aaaabbbb.md"), "got {fc2}");

    // Whitespace-only pr_ref/branch should behave as empty and emit workspace auto-detection.
    let ws_mission = Mission {
        id: id1,
        pr_ref: "   ".to_string(),
        branch: " \t ".to_string(),
        repo_id: Some(repo.id),
        template_id: Some(template.id),
        ..Default::default()
    };
    let compiled = compile_mission(&ws_mission, Some(repo), Some(template), &catalog, &tmp.path, now);
    assert!(compiled.mission_md.contains("Auto-detect the current branch"));
    assert!(!compiled.mission_md.contains("**PR Reference:**"));
    assert!(!compiled.mission_md.contains("**Branch:**"));
    assert!(compiled.one_liner.contains("Auto-detect the active branch, diff, and PR from this workspace."));
}

#[test]
fn mission_display_label_fallback_order() {
    let data = seed_initial_data();
    let mut m = Mission {
        title: "Custom Title".to_string(),
        extra_checks: vec!["Check rate limiter".to_string()],
        template_id: Some(TPL_DEEP_PR_REVIEW),
        pr_ref: "#418".to_string(),
        branch: "feat/rate-limit".to_string(),
        ..Default::default()
    };
    assert_eq!(m.display_label(&data.templates, "Fallback"), "Custom Title");

    m.title.clear();
    assert_eq!(m.display_label(&data.templates, "Fallback"), "Check rate limiter");

    m.extra_checks.clear();
    assert_eq!(m.display_label(&data.templates, "Fallback"), "Deep PR Review Squad");

    m.template_id = None;
    assert_eq!(m.display_label(&data.templates, "Fallback"), "PR #418");

    m.pr_ref.clear();
    assert_eq!(m.display_label(&data.templates, "Fallback"), "feat/rate-limit");

    m.branch.clear();
    assert_eq!(m.display_label(&data.templates, "Fallback"), "Fallback");
}

#[test]
fn rich_doc_wysiwyg_parsing_editing_and_layout_preserve_clean_text() {
    use squaddeck::ui::rich_editor::{
        BlockKind, InlineStyle, InlineToggle, RichDoc, build_block_layout_job,
    };
    use squaddeck::ui::theme::ThemeTokens;

    // 1. Parse Markdown into clean visible WYSIWYG blocks (zero raw **, *, `, ###, - markers)
    let md = "## Verification\n- Run `cargo test` in **workspace**\n- [ ] Check *auth* migrations\n- [x] Confirm **café** encoding\n1. Inspect diff\n2. Check rollback\n> Keep changes minimal\n```bash\ncargo clippy\n```";
    let doc = RichDoc::from_markdown(md);
    assert_eq!(doc.blocks.len(), 8);

    assert_eq!(doc.blocks[0].kind, BlockKind::Heading(2));
    assert_eq!(doc.blocks[0].text, "Verification");

    assert_eq!(doc.blocks[1].kind, BlockKind::BulletItem);
    assert_eq!(doc.blocks[1].text, "Run cargo test in workspace");
    assert!(!doc.blocks[1].text.contains('`'));
    assert!(!doc.blocks[1].text.contains("**"));
    assert!(doc.blocks[1].styles[4].code); // 'c' in cargo test
    assert!(doc.blocks[1].styles[18].bold); // 'w' in workspace

    assert_eq!(doc.blocks[2].kind, BlockKind::CheckItem { checked: false });
    assert_eq!(doc.blocks[2].text, "Check auth migrations");
    assert!(doc.blocks[2].styles[6].italic);

    assert_eq!(doc.blocks[3].kind, BlockKind::CheckItem { checked: true });
    assert_eq!(doc.blocks[3].text, "Confirm café encoding");
    assert_eq!(doc.blocks[3].styles.len(), doc.blocks[3].text.chars().count());

    assert_eq!(doc.blocks[4].kind, BlockKind::NumberedItem);
    assert_eq!(doc.blocks[5].kind, BlockKind::NumberedItem);
    assert_eq!(doc.blocks[6].kind, BlockKind::Quote);
    assert_eq!(
        doc.blocks[7].kind,
        BlockKind::CodeBlock {
            lang: "bash".to_string()
        }
    );
    assert_eq!(doc.blocks[7].text, "cargo clippy");

    // Round-trip back to clean Markdown
    assert_eq!(doc.to_markdown(), md);

    // 2. Typing with active bold style + toggling inline styles + splitting/merging blocks
    let mut live = RichDoc::default();
    let bold_style = InlineStyle {
        bold: true,
        italic: false,
        code: false,
    };
    let before = live.blocks[0].text.clone();
    live.blocks[0].text.push_str("Check auth");
    live.blocks[0].sync_styles_after_edit(&before, bold_style);
    assert_eq!(live.to_markdown(), "**Check auth**");

    // Unbold "auth" selection
    live.blocks[0].toggle_inline_style(6, 10, InlineToggle::Bold);
    assert_eq!(live.to_markdown(), "**Check** auth");

    // Markdown auto-shortcut: typing "- " turns paragraph into a real BulletItem
    let mut shortcut_doc = RichDoc::default();
    let b0 = shortcut_doc.blocks[0].text.clone();
    shortcut_doc.blocks[0].text.push_str("- Run tests");
    shortcut_doc.blocks[0].sync_styles_after_edit(&b0, InlineStyle::default());
    assert_eq!(shortcut_doc.blocks[0].try_apply_markdown_shortcut(), Some(2));
    assert_eq!(shortcut_doc.blocks[0].kind, BlockKind::BulletItem);
    assert_eq!(shortcut_doc.blocks[0].text, "Run tests");

    // Enter continues bullet list; Enter on empty bullet exits list
    let (idx2, pos2) = shortcut_doc.split_block_on_enter(0, 9);
    assert_eq!((idx2, pos2), (1, 0));
    assert_eq!(shortcut_doc.blocks[1].kind, BlockKind::BulletItem);
    let (idx_exit, _) = shortcut_doc.split_block_on_enter(1, 0);
    assert_eq!(idx_exit, 1);
    assert_eq!(shortcut_doc.blocks[1].kind, BlockKind::Paragraph);

    // Backspace at start merges paragraph back into previous block
    shortcut_doc.blocks[1].text = " now".to_string();
    shortcut_doc.blocks[1].styles = vec![InlineStyle::default(); 4];
    let merged = shortcut_doc.handle_backspace_at_start(1);
    assert_eq!(merged, Some((0, 9)));
    assert_eq!(shortcut_doc.blocks.len(), 1);
    assert_eq!(shortcut_doc.blocks[0].text, "Run tests now");

    // 3. LayoutJob invariant: job.text matches visible block.text byte-for-byte
    for tokens in [ThemeTokens::dark(), ThemeTokens::light()] {
        for block in &doc.blocks {
            let job = build_block_layout_job(&block.text, &block.kind, &block.styles, &tokens, 600.0);
            assert_eq!(job.text, block.text);
        }
    }
}

#[test]
fn rich_doc_whole_document_selection_operations() {
    use squaddeck::ui::rich_editor::{BlockKind, InlineStyle, InlineToggle, RichDoc};

    // 1. Toggle inline styles across all non-code blocks while leaving code blocks plain
    let mut doc = RichDoc::from_markdown("## Checks\n- Run tests\n```bash\ncargo test\n```");
    assert_eq!(doc.effective_inline_style_all(), InlineStyle::default());

    let turned_on = doc.toggle_inline_style_all(InlineToggle::Bold);
    assert!(turned_on);
    assert!(doc.effective_inline_style_all().bold);
    assert_eq!(
        doc.to_markdown(),
        "## **Checks**\n- **Run tests**\n```bash\ncargo test\n```"
    );

    let turned_off = doc.toggle_inline_style_all(InlineToggle::Bold);
    assert!(!turned_off);
    assert!(!doc.effective_inline_style_all().bold);
    assert_eq!(
        doc.to_markdown(),
        "## Checks\n- Run tests\n```bash\ncargo test\n```"
    );

    // 2. Toggle block kind across all blocks (convert all -> bullets, then back -> paragraphs)
    let mut list_doc = RichDoc::from_markdown("Alpha\nBeta\nGamma");
    list_doc.toggle_block_kind_all(BlockKind::BulletItem);
    assert_eq!(list_doc.to_markdown(), "- Alpha\n- Beta\n- Gamma");
    list_doc.toggle_block_kind_all(BlockKind::BulletItem);
    assert_eq!(list_doc.to_markdown(), "Alpha\nBeta\nGamma");

    // 3. Converting all blocks to CodeBlock merges lines into one code block
    list_doc.toggle_block_kind_all(BlockKind::CodeBlock {
        lang: String::new(),
    });
    assert_eq!(list_doc.blocks.len(), 1);
    assert_eq!(list_doc.to_markdown(), "```\nAlpha\nBeta\nGamma\n```");

    // 4. Replace all with pasted Markdown (normalizing CRLF), plain text, and clear
    list_doc.replace_all_with_markdown("# Title\r\n- Item 1\r\n- Item 2");
    assert_eq!(list_doc.blocks.len(), 3);
    assert_eq!(list_doc.to_markdown(), "# Title\n- Item 1\n- Item 2");

    list_doc.replace_all_with_text(
        "Fresh",
        InlineStyle {
            bold: true,
            italic: false,
            code: false,
        },
    );
    assert_eq!(list_doc.blocks.len(), 1);
    assert_eq!(list_doc.to_markdown(), "**Fresh**");

    list_doc.clear();
    assert!(list_doc.is_completely_empty());
    assert_eq!(list_doc.to_markdown(), "");
}

#[test]
fn rich_markdown_in_verification_and_checks_compiles_cleanly() {
    let tmp = TempDir::new("rich_compile");
    let data = seed_initial_data();
    let mut repo = data
        .repos
        .iter()
        .find(|r| r.id == REPO_ACME_API_RUST)
        .unwrap()
        .clone();
    repo.verification_notes = "- Run `cargo test`\n- Check **auth/** migrations".to_string();
    repo.conventions = "### Rules\n- No `.unwrap()` in handlers".to_string();

    let template = data
        .templates
        .iter()
        .find(|t| t.id == TPL_DEEP_PR_REVIEW)
        .unwrap();
    let catalog = focus_chips_catalog();
    let now = Utc.with_ymd_and_hms(2026, 11, 27, 18, 30, 0).unwrap();

    let mission = Mission {
        id: Uuid::new_v4(),
        repo_id: Some(repo.id),
        template_id: Some(template.id),
        extra_checks: vec!["Check **rate limiter**:\n- Verify Redis fallback".to_string()],
        ..Default::default()
    };

    let compiled = compile_mission(&mission, Some(&repo), Some(template), &catalog, &tmp.path, now);
    // Must not double-prefix bulleted verification notes with "- - "
    assert!(!compiled.mission_md.contains("- - Run `cargo test`"));
    assert!(compiled.mission_md.contains("- Run `cargo test`\n- Check **auth/** migrations"));
    // Multi-line extra check indents continuation cleanly
    assert!(
        compiled
            .mission_md
            .contains("1. [ ] Check **rate limiter**:\n   - Verify Redis fallback")
    );

    let agents = render_agents_md(&repo, Some(template));
    assert!(!agents.contains("- - Run `cargo test`"));
    assert!(agents.contains("- Run `cargo test`\n- Check **auth/** migrations"));
}

#[test]
fn selected_mission_id_round_trips_in_settings_toml_and_stays_backwards_compat() {
    let tmp = TempDir::new("selected_mission_persist");
    let manager = StorageManager::with_root(&tmp.path);

    let (mut data, warnings) = manager.load_or_seed().expect("initial seed");
    assert!(warnings.is_empty());
    assert_eq!(data.settings.selected_mission_id, None);

    let target_id = data.missions[1].id;
    data.settings.selected_mission_id = Some(target_id);
    manager.save_all(&data).expect("save settings");

    let (reloaded, warnings2) = manager.load_or_seed().expect("reload");
    assert!(warnings2.is_empty());
    assert_eq!(reloaded.settings.selected_mission_id, Some(target_id));

    // Legacy settings.toml without selected_mission_id deserializes cleanly to None.
    let legacy_settings_toml = r#"
theme = "Light"
default_dispatch_style = "Concise"
auto_copy_on_dispatch = true
auto_mark_dispatched_on_copy = true
default_sprint_minutes = 15
hide_done_in_queue = false
"#;
    let parsed: squaddeck::model::AppSettings =
        toml::from_str(legacy_settings_toml).expect("parse legacy settings");
    assert_eq!(parsed.selected_mission_id, None);
}

#[test]
fn per_pr_subagent_customization_compiles_after_generic_objective_and_round_trips_toml() {
    let tmp = TempDir::new("tpl_custom");
    let manager = StorageManager::with_root(&tmp.path);
    let (mut data, warnings) = manager.load_or_seed().expect("seed");
    assert!(warnings.is_empty());

    let mut repo = data
        .repos
        .iter()
        .find(|r| r.id == REPO_ACME_API_RUST)
        .unwrap()
        .clone();
    repo.custom_vars.push(RepoVar {
        key: "MIGRATION_CMD".to_string(),
        value: "sqlx migrate info".to_string(),
    });

    let deep_tpl = data
        .templates
        .iter()
        .find(|t| t.id == TPL_DEEP_PR_REVIEW)
        .unwrap()
        .clone();
    let bugfix_tpl = data
        .templates
        .iter()
        .find(|t| t.id == TPL_BUGFIX_HUNTER)
        .unwrap()
        .clone();
    let catalog = focus_chips_catalog();
    let now = Utc.with_ymd_and_hms(2026, 11, 29, 12, 0, 0).unwrap();

    let mut mission = Mission {
        id: Uuid::new_v4(),
        title: "PR #612: Idempotent webhook retries".to_string(),
        repo_id: Some(repo.id),
        template_id: Some(deep_tpl.id),
        extra_checks: vec!["General PR check: verify retry jitter bounds.".to_string()],
        reports: vec![AgentReport {
            agent: "Reviewer".to_string(),
            verdict: ReportVerdict::Comment,
            summary: "Initial pass.".to_string(),
            ..Default::default()
        }],
        ..Default::default()
    };

    // Customize individual subagents independently across two different squads on the SAME PR
    let sec_step = &deep_tpl.steps[1];
    mission.set_step_custom_instructions(
        deep_tpl.id,
        sec_step.id,
        "Double-check HMAC constant-time comparison in {{REPO_NAME}}.\n- Run `{{MIGRATION_CMD}}`"
            .to_string(),
    );
    let repro_step = &bugfix_tpl.steps[0];
    mission.set_step_custom_instructions(
        bugfix_tpl.id,
        repro_step.id,
        "Reproduce the duplicate-credit race condition under concurrent webhooks.".to_string(),
    );

    assert!(mission.has_template_customization_for(&deep_tpl));
    assert!(mission.has_template_customization_for(&bugfix_tpl));
    assert_eq!(mission.customized_step_count(&deep_tpl), 1);
    assert_eq!(mission.customized_step_count(&bugfix_tpl), 1);

    // 1. Guided mode: subagent PR-specific instructions appear right after that subagent's generic objective
    let compiled_deep = compile_mission(
        &mission,
        Some(&repo),
        Some(&deep_tpl),
        &catalog,
        &tmp.path,
        now,
    );
    let sec_obj_pos = compiled_deep
        .mission_md
        .find("Audit auth boundaries, signature checks")
        .expect("security auditor generic objective");
    let sec_custom_pos = compiled_deep
        .mission_md
        .find("- **PR-Specific Instructions:**")
        .expect("security auditor PR-specific instructions");
    assert!(
        sec_obj_pos < sec_custom_pos,
        "Subagent PR-specific instructions must appear after its generic objective"
    );
    assert!(
        compiled_deep
            .mission_md
            .contains("Double-check HMAC constant-time comparison in acme-api-rust.")
    );
    assert!(
        compiled_deep
            .mission_md
            .contains("  - Run `sqlx migrate info`")
    );
    assert!(
        compiled_deep
            .mission_md
            .contains("General PR check: verify retry jitter bounds.")
    );
    assert!(compiled_deep.one_liner.contains("Custom agents: 1"));
    // Bugfix Hunter's subagent customization must NOT leak into Deep PR Review Squad output
    assert!(
        !compiled_deep
            .mission_md
            .contains("Reproduce the duplicate-credit race condition")
    );

    // 2. Autonomous mode emits subagent PR-specific focus cleanly with no strict boilerplate
    mission.autonomy = AutonomyLevel::Autonomous;
    let compiled_auto = compile_mission(
        &mission,
        Some(&repo),
        Some(&deep_tpl),
        &catalog,
        &tmp.path,
        now,
    );
    assert!(
        compiled_auto
            .mission_md
            .contains("  - **PR-Specific Focus:**")
    );
    assert!(
        compiled_auto
            .mission_md
            .contains("Double-check HMAC constant-time comparison in acme-api-rust.")
    );
    assert!(!compiled_auto.mission_md.contains("Mandatory"));

    // 3. Switching active squad to Bugfix Hunter emits Bugfix Hunter's subagent customization only
    mission.autonomy = AutonomyLevel::Guided;
    mission.template_id = Some(bugfix_tpl.id);
    let compiled_bugfix = compile_mission(
        &mission,
        Some(&repo),
        Some(&bugfix_tpl),
        &catalog,
        &tmp.path,
        now,
    );
    let repro_obj_pos = compiled_bugfix
        .mission_md
        .find("Reproduce the bug, trace state flow")
        .expect("repro tracer generic objective");
    let repro_custom_pos = compiled_bugfix
        .mission_md
        .find("- **PR-Specific Instructions:** Reproduce the duplicate-credit race condition under concurrent webhooks.")
        .expect("repro tracer PR-specific instructions");
    assert!(repro_obj_pos < repro_custom_pos);
    assert!(
        !compiled_bugfix
            .mission_md
            .contains("Double-check HMAC constant-time comparison")
    );

    // 4. Full StorageManager TOML round-trip (with reports + nested BTreeMap customizations)
    data.missions.insert(0, mission.clone());
    manager
        .save_all(&data)
        .expect("save with template customizations");
    let (reloaded, reload_warnings) = manager.load_or_seed().expect("reload");
    assert!(reload_warnings.is_empty());
    let reloaded_mission = reloaded
        .missions
        .iter()
        .find(|m| m.id == mission.id)
        .expect("reloaded mission");
    assert_eq!(reloaded_mission, &mission);
    assert_eq!(
        reloaded_mission.step_custom_instructions(deep_tpl.id, sec_step.id),
        Some(
            "Double-check HMAC constant-time comparison in {{REPO_NAME}}.\n- Run `{{MIGRATION_CMD}}`"
        )
    );
    assert_eq!(
        reloaded_mission.step_custom_instructions(bugfix_tpl.id, repro_step.id),
        Some("Reproduce the duplicate-credit race condition under concurrent webhooks.")
    );

    // 5. Clearing subagent instructions prunes empty entries cleanly
    let mut cleared = mission.clone();
    cleared.clear_step_custom_instructions(bugfix_tpl.id, repro_step.id);
    assert!(!cleared.template_customizations.contains_key(&bugfix_tpl.id));
    cleared.clear_step_custom_instructions(deep_tpl.id, sec_step.id);
    assert!(!cleared.template_customizations.contains_key(&deep_tpl.id));
    assert!(!cleared.has_template_customization_for(&deep_tpl));

    // Uncustomized squad does not emit "Custom agents:" in one-liner
    cleared.template_id = Some(deep_tpl.id);
    let compiled_plain = compile_mission(
        &cleared,
        Some(&repo),
        Some(&deep_tpl),
        &catalog,
        &tmp.path,
        now,
    );
    assert!(!compiled_plain.one_liner.contains("Custom agents:"));
}

#[test]
fn per_agent_model_and_effort_compile_pr_overrides_fallback_and_toml_compat() {
    use squaddeck::model::{OrchestrationTemplate, ResolvedHarnessModel, SubagentStep};

    let tmp = TempDir::new("agent_model_effort");
    let manager = StorageManager::with_root(&tmp.path);
    let (mut data, warnings) = manager.load_or_seed().expect("seed");
    assert!(warnings.is_empty());

    let repo = data
        .repos
        .iter()
        .find(|r| r.id == REPO_ACME_API_RUST)
        .unwrap()
        .clone();
    let mut tpl = data
        .templates
        .iter()
        .find(|t| t.id == TPL_DEEP_PR_REVIEW)
        .unwrap()
        .clone();

    // 1. Default sample subagent steps have blank model & effort -> fall back to harness default
    assert!(tpl.steps[0].model_name.is_empty());
    assert!(tpl.steps[0].effort.is_empty());
    assert_eq!(tpl.steps[0].model_effort_summary(), None);

    let available = ["claude-opus-4-6", "claude-sonnet-4-6", "gpt-5.4", "gemini-2.5-pro"];
    let harness_default = "claude-sonnet-4-6";

    let blank_resolved = tpl.steps[0].resolve_model_for_harness(&available, harness_default);
    assert_eq!(
        blank_resolved,
        ResolvedHarnessModel::FallbackDefault(harness_default)
    );
    assert!(blank_resolved.is_fallback());
    assert_eq!(blank_resolved.model_id(), harness_default);

    // 2. Plain-English model names on each agent match normalized harness IDs
    tpl.steps[0].model_name = "Claude Opus 4.6".to_string();
    assert_eq!(
        tpl.steps[0].resolve_model_for_harness(&available, harness_default),
        ResolvedHarnessModel::Matched("claude-opus-4-6")
    );

    tpl.steps[0].model_name = "GPT 5.4".to_string();
    assert_eq!(
        tpl.steps[0].resolve_model_for_harness(&available, harness_default),
        ResolvedHarnessModel::Matched("gpt-5.4")
    );

    tpl.steps[0].model_name = "gpt5.4".to_string();
    assert_eq!(
        tpl.steps[0].resolve_model_for_harness(&available, harness_default),
        ResolvedHarnessModel::Matched("gpt-5.4")
    );

    tpl.steps[0].model_name = "GEMINI-2.5-PRO".to_string();
    assert_eq!(
        tpl.steps[0].resolve_model_for_harness(&available, harness_default),
        ResolvedHarnessModel::Matched("gemini-2.5-pro")
    );

    // 3. Non-existent model falls back cleanly to the harness default model
    tpl.steps[0].model_name = "Imaginary Ultra 9000".to_string();
    let missing_resolved = tpl.steps[0].resolve_model_for_harness(&available, harness_default);
    assert_eq!(
        missing_resolved,
        ResolvedHarnessModel::FallbackDefault(harness_default)
    );
    assert!(missing_resolved.is_fallback());
    assert_eq!(missing_resolved.model_id(), harness_default);

    // 4. Configure distinct plain-English model & effort on different agents in the template
    tpl.steps[0].model_name = "Claude Sonnet 4.6".to_string();
    tpl.steps[0].effort = "low".to_string();
    tpl.steps[1].model_name = "Claude Opus 4.6".to_string();
    tpl.steps[1].effort = "high reasoning".to_string();
    assert_eq!(
        tpl.steps[0].model_effort_summary().as_deref(),
        Some("Model: Claude Sonnet 4.6 · Effort: low")
    );
    assert_eq!(
        tpl.steps[1].model_effort_summary().as_deref(),
        Some("Model: Claude Opus 4.6 · Effort: high reasoning")
    );

    // 5. Compiled outputs emit per-agent model & effort, chat-as-orchestrator, model ceiling, and fallback
    let catalog = focus_chips_catalog();
    let now = Utc.with_ymd_and_hms(2026, 11, 30, 12, 0, 0).unwrap();
    for autonomy in [AutonomyLevel::Autonomous, AutonomyLevel::Guided, AutonomyLevel::Strict] {
        let mission = Mission {
            repo_id: Some(repo.id),
            template_id: Some(tpl.id),
            autonomy,
            ..Default::default()
        };
        let compiled = compile_mission(&mission, Some(&repo), Some(&tpl), &catalog, &tmp.path, now);
        assert!(
            compiled
                .mission_md
                .contains("The model currently selected in this chat is the Lead Orchestrator")
        );
        assert!(
            compiled
                .mission_md
                .contains("never assign any subagent a model higher than the model selected in this chat")
        );
        assert!(
            compiled
                .mission_md
                .contains("fall back to the harness's default model")
        );
        assert!(compiled.mission_md.contains("`Claude Sonnet 4.6`"));
        assert!(compiled.mission_md.contains("`low`"));
        assert!(compiled.mission_md.contains("`Claude Opus 4.6`"));
        assert!(compiled.mission_md.contains("`high reasoning`"));

        assert!(
            compiled
                .one_liner
                .contains("Act as the orchestrator using the model selected in this chat")
        );
        assert!(
            compiled
                .one_liner
                .contains("no subagent model should be higher than the model selected in this chat")
        );
        assert!(
            compiled
                .full_prompt
                .contains("The model currently selected in this chat is the Lead Orchestrator")
        );
        assert!(
            compiled
                .full_prompt
                .contains("never assign any subagent a model higher than the model selected in this chat")
        );
    }

    let agents_md = render_agents_md(&repo, Some(&tpl));
    assert!(agents_md.contains("The model currently selected in the chat acts as the Lead Orchestrator"));
    assert!(agents_md.contains("never assign any subagent a model higher than the model selected in the chat"));
    assert!(agents_md.contains("_Model:_ `Claude Sonnet 4.6`"));
    assert!(agents_md.contains("_Effort:_ `low`"));
    assert!(agents_md.contains("_Model:_ `Claude Opus 4.6`"));
    assert!(agents_md.contains("_Effort:_ `high reasoning`"));

    // 6. Per-PR customization overrides an agent's model & effort without mutating the shared template
    let mut pr_mission = Mission {
        id: Uuid::new_v4(),
        repo_id: Some(repo.id),
        template_id: Some(tpl.id),
        ..Default::default()
    };
    pr_mission.set_step_custom_model_name(tpl.id, &tpl.steps[0], "GPT-5.4".to_string());
    pr_mission.set_step_custom_effort(tpl.id, &tpl.steps[0], "medium".to_string());
    // Also override step 1 to empty string -> explicitly clears to harness default on this PR
    pr_mission.set_step_custom_model_name(tpl.id, &tpl.steps[1], String::new());

    assert_eq!(tpl.steps[0].model_name, "Claude Sonnet 4.6");
    assert_eq!(tpl.steps[1].model_name, "Claude Opus 4.6");
    assert_eq!(
        pr_mission.effective_step_model_name(tpl.id, &tpl.steps[0]),
        Some("GPT-5.4")
    );
    assert_eq!(
        pr_mission.effective_step_effort(tpl.id, &tpl.steps[0]),
        Some("medium")
    );
    assert_eq!(
        pr_mission.effective_step_model_name(tpl.id, &tpl.steps[1]),
        None
    );
    assert_eq!(
        pr_mission.resolve_step_model_for_harness(
            tpl.id,
            &tpl.steps[0],
            &available,
            harness_default
        ),
        ResolvedHarnessModel::Matched("gpt-5.4")
    );
    assert_eq!(
        pr_mission.resolve_step_model_for_harness(
            tpl.id,
            &tpl.steps[1],
            &available,
            harness_default
        ),
        ResolvedHarnessModel::FallbackDefault(harness_default)
    );
    assert_eq!(pr_mission.customized_step_count(&tpl), 2);

    let compiled_pr =
        compile_mission(&pr_mission, Some(&repo), Some(&tpl), &catalog, &tmp.path, now);
    assert!(compiled_pr.mission_md.contains("- **Model:** `GPT-5.4`"));
    assert!(compiled_pr.mission_md.contains("- **Effort:** `medium`"));
    assert!(!compiled_pr.mission_md.contains("`Claude Sonnet 4.6`"));
    assert!(!compiled_pr.mission_md.contains("`Claude Opus 4.6`"));
    assert!(compiled_pr.one_liner.contains("Custom agents: 2"));

    // Resetting step customization reverts back to shared template values and prunes empty entries
    pr_mission.clear_step_customization(tpl.id, tpl.steps[0].id);
    pr_mission.clear_step_customization(tpl.id, tpl.steps[1].id);
    assert!(!pr_mission.template_customizations.contains_key(&tpl.id));
    assert_eq!(
        pr_mission.effective_step_model_name(tpl.id, &tpl.steps[0]),
        Some("Claude Sonnet 4.6")
    );

    // 7. Persist both template per-agent settings and PR overrides via StorageManager
    data.templates[0].steps[0].model_name = "Claude Sonnet 4.6".to_string();
    data.templates[0].steps[0].effort = "low".to_string();
    pr_mission.set_step_custom_model_name(tpl.id, &tpl.steps[0], "GPT-5.4".to_string());
    pr_mission.set_step_custom_effort(tpl.id, &tpl.steps[0], "high".to_string());
    data.missions.insert(0, pr_mission.clone());
    manager.save_all(&data).expect("save templates and missions");
    let (reloaded, warnings2) = manager.load_or_seed().expect("reload");
    assert!(warnings2.is_empty());
    assert_eq!(reloaded.templates[0].steps[0].model_name, "Claude Sonnet 4.6");
    assert_eq!(reloaded.templates[0].steps[0].effort, "low");
    let reloaded_m = reloaded
        .missions
        .iter()
        .find(|m| m.id == pr_mission.id)
        .expect("reloaded mission");
    assert_eq!(
        reloaded_m.effective_step_model_name(tpl.id, &reloaded.templates[0].steps[0]),
        Some("GPT-5.4")
    );
    assert_eq!(
        reloaded_m.effective_step_effort(tpl.id, &reloaded.templates[0].steps[0]),
        Some("high")
    );

    // 8. Backwards-compatible TOML deserialization when step model_name/effort are omitted
    let legacy_step_toml = r#"
id = "00000004-0000-4000-8000-000000000199"
name = "Legacy Scout"
role = "Reviewer"
"#;
    let parsed_step: SubagentStep =
        toml::from_str(legacy_step_toml).expect("parse legacy subagent step");
    assert!(parsed_step.model_name.is_empty());
    assert!(parsed_step.effort.is_empty());

    let legacy_tpl_toml = r#"
id = "00000003-0000-4000-8000-000000000099"
name = "Legacy Template"
slug = "legacy-template"
description = "Old format"
category = "PR Review"
"#;
    let _parsed_tpl: OrchestrationTemplate =
        toml::from_str(legacy_tpl_toml).expect("parse legacy template");
}

#[test]
fn storage_dir_resolution_separates_dev_release_and_honors_overrides() {
    use squaddeck::storage::default_app_name_for_mode;

    assert_eq!(default_app_name_for_mode(true), "SquadDeck-dev");
    assert_eq!(default_app_name_for_mode(false), "SquadDeck");

    let dev_mgr = StorageManager::resolve_default(None, None, true).expect("resolve dev dir");
    let rel_mgr = StorageManager::resolve_default(None, None, false).expect("resolve release dir");
    assert_ne!(
        dev_mgr.root_dir(),
        rel_mgr.root_dir(),
        "debug and release builds must use separate data directories"
    );

    let env_dir = PathBuf::from("/tmp/squaddeck-env-override");
    let cli_dir = PathBuf::from("/tmp/squaddeck-cli-override");

    let from_env = StorageManager::resolve_default(None, Some(env_dir.clone()), false)
        .expect("resolve env override");
    assert_eq!(from_env.root_dir(), env_dir.as_path());

    let from_cli = StorageManager::resolve_default(Some(cli_dir.clone()), Some(env_dir), true)
        .expect("resolve cli override");
    assert_eq!(from_cli.root_dir(), cli_dir.as_path());
}

#[test]
fn daily_rolling_backups_snapshot_once_per_day_and_prune_oldest() {
    let tmp = TempDir::new("daily_backups");
    let manager = StorageManager::with_root(&tmp.path);

    let day1 = NaiveDate::from_ymd_opt(2026, 11, 20).unwrap();
    // Empty root has nothing to back up yet.
    assert_eq!(
        manager
            .create_daily_backup_with_limit(day1, 3)
            .expect("empty backup check"),
        None
    );

    // Initial seed writes the 6 TOML store files (without creating a backup before they exist).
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
    assert!(snap1.join("stats.toml").exists());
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
    for offset in 1..=4 {
        let day = NaiveDate::from_ymd_opt(2026, 11, 20 + offset).unwrap();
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
    let today_label = chrono::Local::now().date_naive().format("%Y-%m-%d").to_string();
    assert!(manager.backups_dir().join(today_label).exists());
}

#[test]
fn dirty_stores_diff_and_targeted_save_leaves_untouched_files_alone() {
    use squaddeck::storage::DirtyStores;

    let tmp = TempDir::new("dirty_stores");
    let manager = StorageManager::with_root(&tmp.path);
    let (mut data, warnings) = manager.load_or_seed().expect("seed");
    assert!(warnings.is_empty());
    let baseline = data.clone();

    assert!(!DirtyStores::diff(&data, &baseline).any());

    // Simulate an external MCP writer adding a report to missions.toml on disk.
    let mut external_missions = data.missions.clone();
    let external_report = AgentReport {
        id: Uuid::new_v4(),
        created_at: Utc::now(),
        agent: "Claude Code".to_string(),
        verdict: ReportVerdict::Approve,
        summary: "Looks clean".to_string(),
        findings: Vec::new(),
    };
    external_missions[0].reports.push(external_report.clone());
    manager
        .save_missions(&external_missions)
        .expect("external missions save");

    // Mutate only settings in memory and save only dirty stores.
    data.settings.theme = data.settings.theme.toggle();
    let dirty = DirtyStores::diff(&data, &baseline);
    assert!(dirty.settings);
    assert!(!dirty.stats);
    assert!(!dirty.repos);
    assert!(!dirty.templates);
    assert!(!dirty.blueprints);
    assert!(!dirty.missions);

    manager.save_dirty(&data, dirty).expect("save dirty settings");

    // Reload: theme change persisted AND external missions.toml report was NOT clobbered.
    let (reloaded, _) = manager.load_or_seed().expect("reload");
    assert_eq!(reloaded.settings.theme, data.settings.theme);
    assert_eq!(reloaded.missions[0].reports.len(), 1);
    assert_eq!(reloaded.missions[0].reports[0].id, external_report.id);
}

#[test]
fn missions_lock_and_external_report_merge_prevent_lost_reports() {
    use std::sync::Arc;
    use std::thread;
    use std::time::Duration;

    use squaddeck::storage::toml_store::acquire_file_lock;

    let tmp = TempDir::new("missions_lock");
    let manager = StorageManager::with_root(&tmp.path);
    let (mut gui_data, _) = manager.load_or_seed().expect("seed");

    // External MCP server appends a report to missions.toml while GUI holds older missions in memory.
    let mut mcp_missions = gui_data.missions.clone();
    let report = AgentReport {
        id: Uuid::new_v4(),
        created_at: Utc::now(),
        agent: "Codex".to_string(),
        verdict: ReportVerdict::Comment,
        summary: "Found edge case".to_string(),
        findings: Vec::new(),
    };
    mcp_missions[0].reports.push(report.clone());
    manager
        .with_missions_lock(|| manager.save_missions(&mcp_missions))
        .expect("mcp locked save");

    // GUI edits notes on the same mission, acquires lock, merges external reports, and saves.
    gui_data.missions[0].notes = "Double-check retry backoff".to_string();
    let merged = manager
        .with_missions_lock(|| {
            let count = manager.merge_external_mission_reports(&mut gui_data.missions);
            manager.save_missions(&gui_data.missions)?;
            Ok(count)
        })
        .expect("gui locked merge+save");
    assert_eq!(merged, 1);

    // Merging a second time is idempotent (no duplicate reports).
    let merged_again = manager.merge_external_mission_reports(&mut gui_data.missions);
    assert_eq!(merged_again, 0);

    let (reloaded, _) = manager.load_or_seed().expect("reload");
    assert_eq!(reloaded.missions[0].notes, "Double-check retry backoff");
    assert_eq!(reloaded.missions[0].reports.len(), 1);
    assert_eq!(reloaded.missions[0].reports[0].id, report.id);

    // Verify lockfile mutual exclusion across threads and automatic cleanup on drop.
    let lock_path = Arc::new(manager.missions_lock_path());
    let guard = acquire_file_lock(&lock_path, Duration::from_secs(1)).expect("acquire lock");
    assert!(lock_path.exists());

    let lock_path_clone = Arc::clone(&lock_path);
    let waiter = thread::spawn(move || {
        let _g = acquire_file_lock(&lock_path_clone, Duration::from_secs(2))
            .expect("second thread acquires lock after release");
    });

    thread::sleep(Duration::from_millis(40));
    drop(guard);
    waiter.join().expect("waiter thread finished");
    assert!(
        !lock_path.exists(),
        "lockfile should be removed after all guards drop"
    );
}

#[test]
fn pr_local_templates_create_fork_compile_persist_and_legacy_toml_compat() {
    use squaddeck::model::{ModelHint, StageKind, SubagentStep};
    use squaddeck::storage::DirtyStores;

    let tmp = TempDir::new("pr_local_templates");
    let manager = StorageManager::with_root(&tmp.path);
    let (mut data, warnings) = manager.load_or_seed().expect("seed");
    assert!(warnings.is_empty());

    let baseline = data.clone();
    let repo = data
        .repos
        .iter()
        .find(|r| r.id == REPO_ACME_API_RUST)
        .unwrap()
        .clone();
    let shared_deep = data
        .templates
        .iter()
        .find(|t| t.id == TPL_DEEP_PR_REVIEW)
        .unwrap()
        .clone();
    let catalog = focus_chips_catalog();
    let now = Utc.with_ymd_and_hms(2026, 12, 1, 14, 0, 0).unwrap();

    // 1. Create a brand-new PR-local squad directly on a Mission (generic templates untouched)
    let mut mission = Mission {
        id: Uuid::new_v4(),
        repo_id: Some(repo.id),
        ..Default::default()
    };
    let custom_id = mission.add_new_local_template(
        "Billing Migration Squad".to_string(),
        "One-off squad for invoice backfill PR".to_string(),
    );
    assert!(mission.is_local_template(custom_id));
    assert_eq!(mission.template_id, Some(custom_id));
    assert_eq!(
        mission.display_label(&data.templates, "Fallback"),
        "Billing Migration Squad"
    );
    mission
        .local_template_mut(custom_id)
        .unwrap()
        .steps
        .push(SubagentStep {
            id: Uuid::new_v4(),
            name: "Backfill Verifier".to_string(),
            role: "SQL Backfill Specialist".to_string(),
            badge_code: "SQL".to_string(),
            accent_hex: "#22D399".to_string(),
            wave: 1,
            stage_kind: StageKind::Sequential,
            model_hint: ModelHint::DeepReason,
            model_name: "Claude Opus 4.6".to_string(),
            effort: "high".to_string(),
            objective: "Verify invoice backfill is idempotent in {{REPO_NAME}}.".to_string(),
            output_contract: "Pass/fail table with query plans.".to_string(),
            guardrails: "Do not modify production seed data.".to_string(),
            can_edit_files: false,
            max_iterations: 1,
            ..Default::default()
        });

    for autonomy in [AutonomyLevel::Autonomous, AutonomyLevel::Guided, AutonomyLevel::Strict] {
        mission.autonomy = autonomy;
        let resolved = mission.resolve_template(&data.templates);
        assert!(resolved.is_some());
        let compiled = compile_mission(&mission, Some(&repo), resolved, &catalog, &tmp.path, now);
        assert!(compiled.mission_md.contains("Billing Migration Squad"));
        assert!(compiled.mission_md.contains("Backfill Verifier"));
        assert!(compiled.mission_md.contains("idempotent in acme-api-rust"));
        assert!(compiled.mission_md.contains("`Claude Opus 4.6`"));
        assert!(compiled.mission_md.contains("`high`"));
        if autonomy != AutonomyLevel::Autonomous {
            assert!(compiled.one_liner.contains("Billing Migration Squad"));
        }
    }

    // 2. Fork a shared template after applying per-PR overrides & muting -> carries both over
    mission.autonomy = AutonomyLevel::Guided;
    mission.template_id = Some(shared_deep.id);
    let orig_step0 = &shared_deep.steps[0];
    let orig_step1 = &shared_deep.steps[1];
    mission.set_step_custom_model_name(shared_deep.id, orig_step0, "GPT-5.4".to_string());
    mission.set_step_custom_effort(shared_deep.id, orig_step0, "medium".to_string());
    mission.set_step_custom_instructions(
        shared_deep.id,
        orig_step0.id,
        "Check billing retry queue callers.".to_string(),
    );
    mission.disabled_step_ids.push(orig_step1.id);

    let forked_id = mission.fork_template_for_pr(&shared_deep);
    assert!(mission.is_local_template(forked_id));
    assert_eq!(mission.template_id, Some(forked_id));
    assert_eq!(mission.local_templates.len(), 2);

    let forked_tpl = mission.resolve_template(&data.templates).expect("forked tpl");
    assert_eq!(forked_tpl.name, format!("{} (PR Copy)", shared_deep.name));
    assert_eq!(forked_tpl.category, "PR-Only");
    assert_ne!(forked_tpl.steps[0].id, orig_step0.id);
    assert_eq!(forked_tpl.steps[0].model_name, "GPT-5.4");
    assert_eq!(forked_tpl.steps[0].effort, "medium");
    assert!(
        forked_tpl.steps[0]
            .objective
            .contains("Check billing retry queue callers.")
    );
    assert!(
        mission.disabled_step_ids.contains(&forked_tpl.steps[1].id),
        "muted step state must be preserved on the forked step's new ID"
    );

    // 3. Persistence: only missions.toml is dirty; templates.toml stays completely untouched
    data.missions.insert(0, mission.clone());
    let dirty = DirtyStores::diff(&data, &baseline);
    assert!(dirty.missions);
    assert!(!dirty.templates);
    manager.save_dirty(&data, dirty).expect("save dirty missions");

    let (reloaded, reload_warnings) = manager.load_or_seed().expect("reload");
    assert!(reload_warnings.is_empty());
    assert_eq!(reloaded.templates, baseline.templates);
    let reloaded_m = reloaded
        .missions
        .iter()
        .find(|m| m.id == mission.id)
        .expect("reloaded mission");
    assert_eq!(reloaded_m, &mission);
    assert_eq!(reloaded_m.local_templates.len(), 2);

    // 4. Deleting a PR-local template cleans up its step references & falls back cleanly
    let forked_step1_id = forked_tpl.steps[1].id;
    let mut after_remove = mission.clone();
    assert!(after_remove.remove_local_template(forked_id, &data.templates));
    assert!(!after_remove.is_local_template(forked_id));
    assert!(!after_remove.disabled_step_ids.contains(&forked_step1_id));
    assert_eq!(after_remove.template_id, Some(custom_id));
    assert!(after_remove.remove_local_template(custom_id, &data.templates));
    assert!(after_remove.local_templates.is_empty());
    assert_eq!(after_remove.template_id, data.templates.first().map(|t| t.id));

    // 5. Backwards-compatible TOML deserialization of legacy missions.toml without `local_templates`
    let legacy_mission_toml = r##"
id = "00000005-0000-4000-8000-000000000099"
title = "Legacy PR Review"
pr_ref = "#404"
branch = "fix/legacy"
base_branch = "main"
status = "Queued"
active_chip_ids = []
disabled_step_ids = []
extra_checks = ["Check legacy compat"]
dispatch_style = "Concise"
autonomy = "Guided"
notes = ""
created_at = "2026-11-01T10:00:00Z"
"##;
    let parsed_legacy: Mission =
        toml::from_str(legacy_mission_toml).expect("parse legacy mission without local_templates");
    assert_eq!(parsed_legacy.title, "Legacy PR Review");
    assert!(parsed_legacy.local_templates.is_empty());
    assert_eq!(parsed_legacy.mode, MissionMode::Normal);
    assert!(parsed_legacy.inline_repo.is_none());
}

#[test]
fn fast_mode_mission_isolation_compilation_persistence_and_toml_compat() {
    use squaddeck::storage::DirtyStores;

    let tmp = TempDir::new("fast_mode_mission");
    let manager = StorageManager::with_root(&tmp.path);
    let (mut data, warnings) = manager.load_or_seed().expect("seed");
    assert!(warnings.is_empty());
    let baseline = data.clone();

    let catalog = focus_chips_catalog();
    let now = Utc.with_ymd_and_hms(2026, 12, 1, 15, 0, 0).unwrap();

    // 1. Create a Fast Mode mission with zero links to shared repos or shared templates
    let mut mission = Mission {
        id: Uuid::new_v4(),
        title: "Checkout retry hardening".to_string(),
        mode: MissionMode::Fast,
        repo_id: Some(data.repos[0].id), // even if populated, Fast Mode must ignore shared repos!
        template_id: Some(data.templates[0].id), // and ignore shared templates!
        extra_checks: vec![
            "Verify retry backoff caps at 30s".to_string(),
            "Confirm duplicate webhook events are no-ops".to_string(),
        ],
        ..Default::default()
    };

    // Before filling inline_repo or fast local template, both resolve to None (never shared!)
    assert!(mission.is_fast_mode());
    assert!(mission.resolve_repo(&data.repos).is_none());
    assert!(mission.resolve_template(&data.templates).is_none());

    // Requirements-only Fast Mode PR compiles cleanly with zero empty squad/repo boilerplate
    let req_only = compile_mission(
        &mission,
        mission.resolve_repo(&data.repos),
        mission.resolve_template(&data.templates),
        &catalog,
        &tmp.path,
        now,
    );
    assert!(
        req_only
            .mission_md
            .contains("# SquadDeck Mission: Checkout retry hardening")
    );
    assert!(
        req_only
            .mission_md
            .contains("Verify retry backoff caps at 30s")
    );
    assert!(!req_only.mission_md.contains("acme-api-rust"));
    assert!(!req_only.mission_md.contains("Deep PR Review Squad"));
    assert!(!req_only.mission_md.contains("## Execution Waves"));
    assert!(!req_only.mission_md.contains("## Repository Context"));
    assert!(!req_only.mission_md.contains("{{"));

    // 2. Fill inline repo context & define a custom Fast Mode agent directly on the mission
    {
        let inline = mission.ensure_inline_repo_mut();
        inline.name = "checkout-service".to_string();
        inline.slug = "checkout-service".to_string();
        inline.verification_notes = "Run unit tests and check idempotency keys.".to_string();
    }
    let local_idx = mission.ensure_fast_local_template_idx();
    mission.local_templates[local_idx].steps.push(SubagentStep {
        id: Uuid::new_v4(),
        name: "Idempotency Auditor".to_string(),
        role: String::new(),
        model_name: "Claude Sonnet 4.6".to_string(),
        effort: "high".to_string(),
        objective: "Check every retry path in {{REPO_NAME}} for duplicate side effects.".to_string(),
        output_contract: String::new(),
        guardrails: String::new(),
        ..Default::default()
    });

    assert_eq!(
        mission.resolve_repo(&data.repos).map(|r| r.name.as_str()),
        Some("checkout-service")
    );
    assert!(mission.resolve_template(&data.templates).is_some());

    for autonomy in AutonomyLevel::all() {
        mission.autonomy = *autonomy;
        let compiled = compile_mission(
            &mission,
            mission.resolve_repo(&data.repos),
            mission.resolve_template(&data.templates),
            &catalog,
            &tmp.path,
            now,
        );
        assert!(compiled.mission_md.contains("## Repository Context: `checkout-service`"));
        assert!(
            compiled
                .mission_md
                .contains("Run unit tests and check idempotency keys.")
        );
        assert!(compiled.mission_md.contains("Idempotency Auditor"));
        assert!(
            compiled
                .mission_md
                .contains("Check every retry path in checkout-service for duplicate side effects.")
        );
        assert!(compiled.mission_md.contains("`Claude Sonnet 4.6`"));
        assert!(!compiled.mission_md.contains("- **Output Contract:**"));
        assert!(!compiled.mission_md.contains("- **Squad Template:**"));
        assert!(!compiled.mission_md.contains("acme-api-rust"));
        assert!(!compiled.mission_md.contains("Deep PR Review Squad"));
        assert!(!compiled.mission_md.contains("{{"));
    }

    // 3. Persistence: only missions.toml is dirty; repos.toml and templates.toml stay untouched
    mission.repo_id = None;
    data.missions.insert(0, mission.clone());
    let dirty = DirtyStores::diff(&data, &baseline);
    assert!(dirty.missions);
    assert!(!dirty.repos);
    assert!(!dirty.templates);
    manager.save_dirty(&data, dirty).expect("save fast mission");

    let (reloaded, reload_warnings) = manager.load_or_seed().expect("reload");
    assert!(reload_warnings.is_empty());
    assert_eq!(reloaded.repos, baseline.repos);
    assert_eq!(reloaded.templates, baseline.templates);
    let reloaded_m = reloaded
        .missions
        .iter()
        .find(|m| m.id == mission.id)
        .expect("reloaded fast mission");
    assert_eq!(reloaded_m, &mission);
    assert_eq!(reloaded_m.mode, MissionMode::Fast);
    assert_eq!(
        reloaded_m
            .inline_repo
            .as_ref()
            .map(|r| r.name.as_str()),
        Some("checkout-service")
    );

    // 4. Backwards-compatible TOML deserialization when `mode` and `inline_repo` are absent
    let legacy_toml = r##"
id = "00000005-0000-4000-8000-000000000123"
title = "Pre-Fast-Mode Mission"
status = "Queued"
dispatch_style = "Concise"
autonomy = "Guided"
"##;
    let parsed: Mission = toml::from_str(legacy_toml).expect("parse legacy mission");
    assert_eq!(parsed.mode, MissionMode::Normal);
    assert!(parsed.inline_repo.is_none());
}

#[test]
fn mission_duplication_copies_config_for_normal_and_fast_without_copying_status() {
    use squaddeck::storage::DirtyStores;

    let tmp = TempDir::new("mission_duplication");
    let manager = StorageManager::with_root(&tmp.path);
    let (mut data, warnings) = manager.load_or_seed().expect("seed");
    assert!(warnings.is_empty());
    let baseline = data.clone();

    let shared_tpl = data.templates[0].clone();
    let shared_step_0 = shared_tpl.steps[0].id;
    let shared_step_1 = shared_tpl.steps[1].id;

    // 1. Normal Mode PR in Done status with reports, timestamps, shared customizations, AND a PR-local squad
    let now = Utc.with_ymd_and_hms(2026, 12, 3, 12, 0, 0).unwrap();
    let mut normal_pr = Mission {
        id: Uuid::new_v4(),
        title: "Stripe Webhook Idempotency".to_string(),
        pr_ref: "#412".to_string(),
        branch: "fix/stripe-idempotency".to_string(),
        base_branch: "main".to_string(),
        repo_id: Some(data.repos[0].id),
        template_id: Some(shared_tpl.id),
        status: MissionStatus::Done,
        active_chip_ids: vec!["security".to_string(), "edge_cases".to_string()],
        disabled_step_ids: vec![shared_step_0],
        extra_checks: vec![
            "Verify duplicate event_id returns 200".to_string(),
            "Check rollback behavior".to_string(),
        ],
        dispatch_style: DispatchStyle::StrictVerifier,
        autonomy: AutonomyLevel::Strict,
        mode: MissionMode::Normal,
        notes: "Focus on ledger double-credit safety.".to_string(),
        last_mission_file: Some(PathBuf::from("/tmp/old-mission.md")),
        created_at: now,
        dispatched_at: Some(now),
        completed_at: Some(now),
        reports: vec![AgentReport {
            id: Uuid::new_v4(),
            created_at: now,
            agent: "Verifier".to_string(),
            verdict: ReportVerdict::Approve,
            summary: "Looks good".to_string(),
            findings: Vec::new(),
        }],
        ..Default::default()
    };
    normal_pr.set_step_custom_instructions(
        shared_tpl.id,
        shared_step_1,
        "Check webhook signature TTL".to_string(),
    );
    normal_pr.set_step_custom_model_name(
        shared_tpl.id,
        &shared_tpl.steps[1],
        "Claude Opus 4.6".to_string(),
    );
    normal_pr.set_step_custom_effort(
        shared_tpl.id,
        &shared_tpl.steps[1],
        "high".to_string(),
    );

    // Also attach a PR-local squad with a muted step and local customization, and select it
    let local_tpl_id = normal_pr.fork_template_for_pr(&shared_tpl);
    let local_step_0 = normal_pr.local_templates[0].steps[0].id;
    let local_step_1 = normal_pr.local_templates[0].steps[1].id;
    normal_pr.disabled_step_ids.push(local_step_0);
    normal_pr.set_step_custom_instructions(
        local_tpl_id,
        local_step_1,
        "Audit local retry loop".to_string(),
    );

    let dup_normal = normal_pr.duplicated(&data.templates);

    // Fresh identity & cleared lifecycle/status/run state
    assert_ne!(dup_normal.id, normal_pr.id);
    assert_eq!(dup_normal.title, "Stripe Webhook Idempotency (Copy)");
    assert_eq!(dup_normal.status, MissionStatus::Queued);
    assert!(dup_normal.dispatched_at.is_none());
    assert!(dup_normal.completed_at.is_none());
    assert!(dup_normal.last_mission_file.is_none());
    assert!(dup_normal.reports.is_empty());

    // Preserved Normal Mode config
    assert_eq!(dup_normal.mode, MissionMode::Normal);
    assert_eq!(dup_normal.repo_id, normal_pr.repo_id);
    assert_eq!(dup_normal.active_chip_ids, normal_pr.active_chip_ids);
    assert_eq!(dup_normal.extra_checks, normal_pr.extra_checks);
    assert_eq!(dup_normal.dispatch_style, DispatchStyle::StrictVerifier);
    assert_eq!(dup_normal.autonomy, AutonomyLevel::Strict);
    assert_eq!(dup_normal.notes, normal_pr.notes);
    assert_eq!(dup_normal.base_branch, "main");

    // Shared template customization and disabled step stay mapped to the shared IDs
    assert!(dup_normal.disabled_step_ids.contains(&shared_step_0));
    assert_eq!(
        dup_normal.step_custom_instructions(shared_tpl.id, shared_step_1),
        Some("Check webhook signature TTL")
    );
    assert_eq!(
        dup_normal.effective_step_model_name(shared_tpl.id, &shared_tpl.steps[1]),
        Some("Claude Opus 4.6")
    );

    // Local template & its step IDs are freshly remapped so they never collide with the original
    assert_eq!(dup_normal.local_templates.len(), 1);
    let dup_local_tpl = &dup_normal.local_templates[0];
    assert_ne!(dup_local_tpl.id, local_tpl_id);
    assert_eq!(dup_normal.template_id, Some(dup_local_tpl.id));
    let dup_local_step_0 = dup_local_tpl.steps[0].id;
    let dup_local_step_1 = dup_local_tpl.steps[1].id;
    assert_ne!(dup_local_step_0, local_step_0);
    assert_ne!(dup_local_step_1, local_step_1);
    assert!(dup_normal.disabled_step_ids.contains(&dup_local_step_0));
    assert!(!dup_normal.disabled_step_ids.contains(&local_step_0));
    assert_eq!(
        dup_normal.step_custom_instructions(dup_local_tpl.id, dup_local_step_1),
        Some("Audit local retry loop")
    );

    // 2. Fast Mode PR in Dispatched status with inline repo, checks, and custom agent
    let mut fast_pr = Mission {
        id: Uuid::new_v4(),
        title: String::new(),
        mode: MissionMode::Fast,
        status: MissionStatus::Dispatched,
        dispatched_at: Some(now),
        last_mission_file: Some(PathBuf::from("/tmp/fast-old.md")),
        extra_checks: vec!["Check cache invalidation".to_string()],
        inline_repo: Some(RepoProfile {
            id: Uuid::new_v4(),
            name: "checkout-service".to_string(),
            slug: "checkout-service".to_string(),
            verification_notes: "Run cargo test".to_string(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let fast_idx = fast_pr.ensure_fast_local_template_idx();
    let orig_fast_step_id = Uuid::new_v4();
    fast_pr.local_templates[fast_idx].steps.push(SubagentStep {
        id: orig_fast_step_id,
        name: "Cache Auditor".to_string(),
        role: "Concurrency".to_string(),
        objective: "Audit cache invalidation races.".to_string(),
        ..Default::default()
    });

    let dup_fast = fast_pr.duplicated(&data.templates);
    assert_ne!(dup_fast.id, fast_pr.id);
    assert_eq!(dup_fast.mode, MissionMode::Fast);
    assert_eq!(dup_fast.status, MissionStatus::Queued);
    assert!(dup_fast.dispatched_at.is_none());
    assert!(dup_fast.completed_at.is_none());
    assert!(dup_fast.last_mission_file.is_none());
    assert!(dup_fast.reports.is_empty());
    assert!(dup_fast.title.ends_with(" (Copy)"));
    assert_eq!(dup_fast.extra_checks, fast_pr.extra_checks);
    let dup_inline = dup_fast.inline_repo.as_ref().expect("inline repo copied");
    assert_ne!(dup_inline.id, fast_pr.inline_repo.as_ref().unwrap().id);
    assert_eq!(dup_inline.name, "checkout-service");
    assert_eq!(dup_inline.verification_notes, "Run cargo test");
    assert_eq!(dup_fast.local_templates.len(), 1);
    assert_ne!(dup_fast.local_templates[0].id, fast_pr.local_templates[0].id);
    assert_eq!(dup_fast.template_id, Some(dup_fast.local_templates[0].id));
    assert_eq!(dup_fast.local_templates[0].steps[0].name, "Cache Auditor");
    assert_ne!(dup_fast.local_templates[0].steps[0].id, orig_fast_step_id);

    // 3. Persistence touches only missions.toml (repos.toml and templates.toml remain untouched)
    data.missions.insert(0, dup_normal.clone());
    data.missions.insert(0, dup_fast.clone());
    let dirty = DirtyStores::diff(&data, &baseline);
    assert!(dirty.missions);
    assert!(!dirty.repos);
    assert!(!dirty.templates);
    manager.save_dirty(&data, dirty).expect("save duplicated missions");

    let (reloaded, reload_warnings) = manager.load_or_seed().expect("reload");
    assert!(reload_warnings.is_empty());
    assert!(reloaded.missions.iter().any(|m| m == &dup_normal));
    assert!(reloaded.missions.iter().any(|m| m == &dup_fast));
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
    assert_eq!(loaded.settings.theme, squaddeck::model::ThemeMode::Light);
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





