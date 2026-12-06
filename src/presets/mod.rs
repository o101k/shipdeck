use crate::model::FocusChip;
use crate::storage::AppData;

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

/// Returns a clean-slate `AppData` on fresh first launch (zero sample repos,
/// templates, blueprints, or missions).
pub fn seed_initial_data() -> AppData {
    AppData::default()
}
