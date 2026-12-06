use std::collections::{BTreeMap, HashSet};

use jiff::Timestamp;
use uuid::Uuid;

use crate::model::{
    AppSettings, AutonomyLevel, DailyStats, DispatchStyle, FocusChip, Mission, MissionMode,
    MissionStatus,
};
use crate::storage::AppData;

pub mod blueprints;
pub mod repos;
pub mod templates;

use repos::{REPO_ACME_API_RUST, REPO_INFRA_K8S_GITOPS, REPO_PULSE_WEB_APP};
use templates::{TPL_DEEP_PR_REVIEW, TPL_FEATURE_VERIFICATION, TPL_REFACTOR_GUARD};

pub const MISSION_SAMPLE_STRIPE: Uuid = Uuid::from_u128(0x0000_0005_0000_4000_8000_0000_0000_0001);
pub const MISSION_SAMPLE_MODAL: Uuid = Uuid::from_u128(0x0000_0005_0000_4000_8000_0000_0000_0002);
pub const MISSION_SAMPLE_INGRESS: Uuid =
    Uuid::from_u128(0x0000_0005_0000_4000_8000_0000_0000_0003);

/// Returns the 8 built-in Focus Chips that inject targeted instructions
/// without cluttering templates.
pub fn focus_chips_catalog() -> Vec<FocusChip> {
    vec![
        FocusChip {
            id: "write-tests".to_string(),
            label: "+ Write Tests".to_string(),
            prompt_injection: "Require concrete unit/integration test additions for every modified behavior and edge path; verify they fail before and pass after.".to_string(),
            target_role_hint: Some("Test-Gap Scout".to_string()),
        },
        FocusChip {
            id: "security-scan".to_string(),
            label: "+ Security Scan".to_string(),
            prompt_injection: "Perform a strict security sweep: authn/authz checks, signature verification, replay protection, injection sinks, and secret handling.".to_string(),
            target_role_hint: Some("Security & Auth Auditor".to_string()),
        },
        FocusChip {
            id: "edge-cases".to_string(),
            label: "+ Edge Cases".to_string(),
            prompt_injection: "Stress-test boundary conditions: empty inputs, nulls, duplicates, timeouts, retries, partial failures, and concurrent races.".to_string(),
            target_role_hint: Some("Risk & Synthesis Lead".to_string()),
        },
        FocusChip {
            id: "migration-safety".to_string(),
            label: "+ Migration Safety".to_string(),
            prompt_injection: "Audit schema/config migrations for zero-downtime expand-contract safety, table locks, backfills, and clean rollback.".to_string(),
            target_role_hint: Some("Migration & Data Guard".to_string()),
        },
        FocusChip {
            id: "ui-ux-check".to_string(),
            label: "+ UI/UX Check".to_string(),
            prompt_injection: "Audit keyboard navigation, focus traps, loading/empty/error states, and dark/light visual contrast.".to_string(),
            target_role_hint: Some("UI/UX & A11y Critic".to_string()),
        },
        FocusChip {
            id: "perf-check".to_string(),
            label: "+ Perf Check".to_string(),
            prompt_injection: "Inspect hot paths for N+1 queries, redundant allocations, lock contention, and blocking calls.".to_string(),
            target_role_hint: Some("Perf & Allocation Hawk".to_string()),
        },
        FocusChip {
            id: "docs-sync".to_string(),
            label: "+ Docs Sync".to_string(),
            prompt_injection: "Verify README, inline docstrings, API schemas, and changelog entries match the behavioral changes.".to_string(),
            target_role_hint: None,
        },
        FocusChip {
            id: "rollback-plan".to_string(),
            label: "+ Rollback Plan".to_string(),
            prompt_injection: "Produce an explicit, step-by-step rollback / feature-flag kill-switch plan in case of production regression.".to_string(),
            target_role_hint: Some("Final Gate Verifier".to_string()),
        },
    ]
}

pub fn sample_missions() -> Vec<Mission> {
    let now = Timestamp::now();
    vec![
        Mission {
            id: MISSION_SAMPLE_STRIPE,
            title: "Stripe webhook idempotency & replay guard".to_string(),
            pr_ref: String::new(),
            branch: String::new(),
            base_branch: String::new(),
            worktree_path: None,
            repo_id: Some(REPO_ACME_API_RUST),
            template_id: Some(TPL_DEEP_PR_REVIEW),
            status: MissionStatus::Dispatched,
            active_chip_ids: vec![
                "security-scan".into(),
                "edge-cases".into(),
                "write-tests".into(),
            ],
            disabled_step_ids: Vec::new(),
            extra_checks: vec![
                "Verify duplicate Stripe event_id returns 200 OK without double-crediting ledger."
                    .to_string(),
                "Confirm HMAC signature verification runs before JSON payload deserialization."
                    .to_string(),
            ],
            dispatch_style: DispatchStyle::StrictVerifier,
            autonomy: AutonomyLevel::Strict,
            mode: MissionMode::Normal,
            notes: "High-priority billing PR. Double-check Postgres unique constraint + retry backoff."
                .to_string(),
            last_mission_file: None,
            created_at: now,
            dispatched_at: Some(now),
            completed_at: None,
            reports: Vec::new(),
            template_customizations: BTreeMap::new(),
            local_templates: Vec::new(),
            inline_repo: None,
        },
        Mission {
            id: MISSION_SAMPLE_MODAL,
            title: "Accessible auth modal & keyboard focus trap".to_string(),
            pr_ref: String::new(),
            branch: String::new(),
            base_branch: String::new(),
            worktree_path: None,
            repo_id: Some(REPO_PULSE_WEB_APP),
            template_id: Some(TPL_FEATURE_VERIFICATION),
            status: MissionStatus::Queued,
            active_chip_ids: vec!["ui-ux-check".into(), "write-tests".into()],
            disabled_step_ids: Vec::new(),
            extra_checks: vec![
                "Check Escape key closes modal and restores focus to trigger button.".to_string(),
                "Verify Playwright auth-modal spec passes in headless Chromium.".to_string(),
            ],
            dispatch_style: DispatchStyle::Concise,
            autonomy: AutonomyLevel::Guided,
            mode: MissionMode::Normal,
            notes: "Verify mobile viewport scroll lock and screen-reader aria-labelledby.".to_string(),
            last_mission_file: None,
            created_at: now,
            dispatched_at: None,
            completed_at: None,
            reports: Vec::new(),
            template_customizations: BTreeMap::new(),
            local_templates: Vec::new(),
            inline_repo: None,
        },
        Mission {
            id: MISSION_SAMPLE_INGRESS,
            title: "Staging-to-prod ingress rate-limit & PDB rollout".to_string(),
            pr_ref: String::new(),
            branch: String::new(),
            base_branch: String::new(),
            worktree_path: None,
            repo_id: Some(REPO_INFRA_K8S_GITOPS),
            template_id: Some(TPL_REFACTOR_GUARD),
            status: MissionStatus::Reviewing,
            active_chip_ids: vec!["rollback-plan".into(), "migration-safety".into()],
            disabled_step_ids: Vec::new(),
            extra_checks: vec![
                "Ensure PodDisruptionBudget minAvailable leaves >=1 pod during node drain."
                    .to_string(),
            ],
            dispatch_style: DispatchStyle::AutoFixAndVerify,
            autonomy: AutonomyLevel::Guided,
            mode: MissionMode::Normal,
            notes: "Confirm kustomize build clusters/prod renders clean diff with zero secret leaks."
                .to_string(),
            last_mission_file: None,
            created_at: now,
            dispatched_at: Some(now),
            completed_at: None,
            reports: Vec::new(),
            template_customizations: BTreeMap::new(),
            local_templates: Vec::new(),
            inline_repo: None,
        },
    ]
}

/// Seeds a fresh first-launch `AppData` with 3 sample repos, 5 templates, 8 blueprints,
/// and 3 vibrant starter missions (1 Dispatched, 1 Queued, 1 Reviewing).
pub fn seed_initial_data() -> AppData {
    AppData {
        settings: AppSettings::default(),
        stats: DailyStats::default(),
        repos: repos::sample_repos(),
        templates: templates::sample_templates(),
        blueprints: blueprints::sample_blueprints(),
        missions: sample_missions(),
    }
}

/// Idempotently restores any missing sample repos, templates, and blueprints without
/// overwriting or duplicating existing entries (matched by `id` or non-empty `slug`).
pub fn merge_sample_presets(data: &mut AppData) {
    let mut existing_bp_ids: HashSet<Uuid> = data.blueprints.iter().map(|b| b.id).collect();
    let mut existing_bp_slugs: HashSet<String> = data
        .blueprints
        .iter()
        .filter(|b| !b.slug.is_empty())
        .map(|b| b.slug.clone())
        .collect();
    for bp in blueprints::sample_blueprints() {
        if !existing_bp_ids.contains(&bp.id) && !existing_bp_slugs.contains(&bp.slug) {
            existing_bp_ids.insert(bp.id);
            existing_bp_slugs.insert(bp.slug.clone());
            data.blueprints.push(bp);
        }
    }

    let mut existing_tpl_ids: HashSet<Uuid> = data.templates.iter().map(|t| t.id).collect();
    let mut existing_tpl_slugs: HashSet<String> = data
        .templates
        .iter()
        .filter(|t| !t.slug.is_empty())
        .map(|t| t.slug.clone())
        .collect();
    for tpl in templates::sample_templates() {
        if !existing_tpl_ids.contains(&tpl.id) && !existing_tpl_slugs.contains(&tpl.slug) {
            existing_tpl_ids.insert(tpl.id);
            existing_tpl_slugs.insert(tpl.slug.clone());
            data.templates.push(tpl);
        }
    }

    let mut existing_repo_ids: HashSet<Uuid> = data.repos.iter().map(|r| r.id).collect();
    let mut existing_repo_slugs: HashSet<String> = data
        .repos
        .iter()
        .filter(|r| !r.slug.is_empty())
        .map(|r| r.slug.clone())
        .collect();
    for repo in repos::sample_repos() {
        if !existing_repo_ids.contains(&repo.id) && !existing_repo_slugs.contains(&repo.slug) {
            existing_repo_ids.insert(repo.id);
            existing_repo_slugs.insert(repo.slug.clone());
            data.repos.push(repo);
        }
    }
}
