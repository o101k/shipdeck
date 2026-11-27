use std::fs;
use std::path::PathBuf;
use std::process::Command;

use chrono::{NaiveDate, TimeZone, Utc};
use uuid::Uuid;

use squaddeck::compiler::{compile_mission, render_agents_md};
use squaddeck::fuzzy::fuzzy_match;
use squaddeck::git_probe::{
    list_worktrees, parse_head_content, parse_worktree_list_porcelain, probe_repo,
    read_head_branch,
};
use squaddeck::model::{
    AutonomyLevel, DailyStats, DispatchStyle, Mission, MissionStatus, RepoCommands, RepoProfile,
    RepoVar,
};
use squaddeck::presets::{
    focus_chips_catalog, merge_sample_presets, seed_initial_data,
    repos::REPO_ACME_API_RUST,
    templates::TPL_DEEP_PR_REVIEW,
};
use squaddeck::quick_add::parse_quick_add;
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
fn git_probe_standard_detached_and_worktree() {
    // 1. Standard .git directory with branch ref
    let std_repo = TempDir::new("git_std");
    fs::create_dir_all(std_repo.path.join(".git")).unwrap();
    fs::write(
        std_repo.path.join(".git/HEAD"),
        "ref: refs/heads/feat/stripe-webhook\n",
    )
    .unwrap();
    let (branch, detached) = read_head_branch(&std_repo.path).expect("read std head");
    assert_eq!(branch, "feat/stripe-webhook");
    assert!(!detached);

    // 2. Detached HEAD commit hash
    fs::write(
        std_repo.path.join(".git/HEAD"),
        "0123456789abcdef0123456789abcdef01234567\n",
    )
    .unwrap();
    let (hash, detached) = read_head_branch(&std_repo.path).expect("read detached head");
    assert_eq!(hash, "01234567");
    assert!(detached);

    // 3. Worktree / submodule .git file pointing via relative gitdir
    let wt_repo = TempDir::new("git_wt");
    let actual_gitdir = wt_repo.path.join(".actual_worktree_git");
    fs::create_dir_all(&actual_gitdir).unwrap();
    fs::write(
        actual_gitdir.join("HEAD"),
        "ref: refs/heads/fix/worktree-branch\n",
    )
    .unwrap();
    fs::write(wt_repo.path.join(".git"), "gitdir: .actual_worktree_git\n").unwrap();
    let (wt_branch, wt_detached) = read_head_branch(&wt_repo.path).expect("read worktree head");
    assert_eq!(wt_branch, "fix/worktree-branch");
    assert!(!wt_detached);

    // Direct parser edge check
    assert_eq!(
        parse_head_content("ref: refs/heads/main\n").unwrap(),
        ("main".to_string(), false)
    );

    // 4. Full probe_repo on a real initialized git repo (if git is installed)
    if Command::new("git").arg("--version").output().is_ok() {
        let real_repo = TempDir::new("git_real");
        let init_ok = Command::new("git")
            .args(["init", "-b", "main"])
            .current_dir(&real_repo.path)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if init_ok {
            fs::write(real_repo.path.join("dirty.txt"), "untracked").unwrap();
            let status = probe_repo(&real_repo.path);
            assert_eq!(status.branch.as_deref(), Some("main"));
            assert!(!status.is_detached);
            assert_eq!(status.dirty_files, Some(1));
        }
    }
}

#[test]
fn quick_add_parses_urls_pr_refs_branches_and_plain_text() {
    let data = seed_initial_data();

    let url_parsed =
        parse_quick_add("https://github.com/org/acme-api-rust/pull/418", &data.repos);
    assert_eq!(url_parsed.pr_ref, "#418");
    assert_eq!(url_parsed.title, "PR #418");
    assert_eq!(url_parsed.matched_repo_id, Some(REPO_ACME_API_RUST));

    let pr_parsed = parse_quick_add("#418 Stripe webhook idempotency", &data.repos);
    assert_eq!(pr_parsed.pr_ref, "#418");
    assert_eq!(pr_parsed.title, "PR #418: Stripe webhook idempotency");

    let branch_parsed = parse_quick_add("feat/auth-modal fix focus trap", &data.repos);
    assert_eq!(branch_parsed.branch, "feat/auth-modal");
    assert_eq!(branch_parsed.title, "feat/auth-modal fix focus trap");

    let plain_parsed = parse_quick_add("Audit rate limiter burst config", &data.repos);
    assert_eq!(plain_parsed.title, "Audit rate limiter burst config");
    assert!(plain_parsed.pr_ref.is_empty());
    assert!(plain_parsed.branch.is_empty());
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
fn worktree_porcelain_parsing_discovery_and_compiler_integration() {
    // 1. Pure parser covers main, linked worktree, detached, bare, and prunable
    let porcelain = "\
worktree /code/my-app
HEAD 1111111111111111111111111111111111111111
branch refs/heads/main

worktree /code/my-app-pr-418
HEAD 2222222222222222222222222222222222222222
branch refs/heads/feat/stripe-webhook

worktree /code/my-app-detached
HEAD 3333333333333333333333333333333333333333
detached

worktree /code/my-app-gone
HEAD 4444444444444444444444444444444444444444
branch refs/heads/old-branch
prunable gitdir file points to non-existent location
";
    let parsed = parse_worktree_list_porcelain(porcelain);
    assert_eq!(parsed.len(), 4);
    assert!(parsed[0].is_main);
    assert_eq!(parsed[0].branch.as_deref(), Some("main"));
    assert!(!parsed[1].is_main);
    assert_eq!(parsed[1].branch.as_deref(), Some("feat/stripe-webhook"));
    assert_eq!(parsed[1].folder_name(), "my-app-pr-418");
    assert!(parsed[2].is_detached);
    assert_eq!(parsed[2].branch_or_head(), "detached@33333333");
    assert!(parsed[3].is_prunable);

    // 2. Real git repo + linked worktree discovery (linked worktrees ordered first)
    if Command::new("git").arg("--version").output().is_ok() {
        let base_tmp = TempDir::new("git_wt_real");
        let main_dir = base_tmp.path.join("main-repo");
        let wt_dir = base_tmp.path.join("wt-feature");
        fs::create_dir_all(&main_dir).unwrap();

        let init_ok = Command::new("git")
            .args(["init", "-b", "main"])
            .current_dir(&main_dir)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);

        if init_ok {
            fs::write(main_dir.join("README.md"), "hello\n").unwrap();
            let _ = Command::new("git")
                .args(["config", "user.email", "test@example.com"])
                .current_dir(&main_dir)
                .output();
            let _ = Command::new("git")
                .args(["config", "user.name", "Test User"])
                .current_dir(&main_dir)
                .output();
            let _ = Command::new("git")
                .args(["add", "."])
                .current_dir(&main_dir)
                .output();
            let commit_ok = Command::new("git")
                .args(["commit", "-m", "initial"])
                .current_dir(&main_dir)
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);

            if commit_ok {
                let wt_ok = Command::new("git")
                    .args([
                        "worktree",
                        "add",
                        "-b",
                        "feat/wt-branch",
                        wt_dir.to_str().unwrap(),
                    ])
                    .current_dir(&main_dir)
                    .output()
                    .map(|o| o.status.success())
                    .unwrap_or(false);

                if wt_ok {
                    let listed = list_worktrees(&main_dir).expect("list worktrees");
                    assert_eq!(listed.len(), 2);
                    // Linked worktree comes first, main checkout last
                    assert!(!listed[0].is_main);
                    assert_eq!(listed[0].branch.as_deref(), Some("feat/wt-branch"));
                    assert!(listed[1].is_main);
                    assert_eq!(listed[1].branch.as_deref(), Some("main"));

                    let wt_status = probe_repo(&wt_dir);
                    assert!(wt_status.is_worktree);
                    assert_eq!(wt_status.branch.as_deref(), Some("feat/wt-branch"));
                    assert_eq!(wt_status.dirty_files, Some(0));

                    let main_status = probe_repo(&main_dir);
                    assert!(!main_status.is_worktree);
                    assert_eq!(main_status.branch.as_deref(), Some("main"));
                }
            }
        }
    }

    // 3. Compiler emits worktree path + guidance and substitutes {{WORKTREE_PATH}}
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
    assert!(
        compiled
            .mcp_prompt
            .contains("Worktree: /code/acme-api-wt-512.")
    );

    // 4. TOML roundtrip preserves worktree_path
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


