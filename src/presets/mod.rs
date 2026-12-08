use uuid::Uuid;

use crate::model::{
    FocusChip, ModelHint, OrchestrationTemplate, StageKind, SubagentStep,
};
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

/// Returns opt-in best-practice starter squad templates that users can import on demand
/// from the Templates view (never auto-seeded on fresh launch).
pub fn starter_templates_catalog() -> Vec<OrchestrationTemplate> {
    vec![
        OrchestrationTemplate {
            id: Uuid::new_v4(),
            name: "Plan, Implement & Independent Verify".to_string(),
            slug: "plan-implement-verify".to_string(),
            description: "Read-only planner -> single-writer implementer -> independent read-only verifier loop."
                .to_string(),
            category: "Build".to_string(),
            orchestrator_system_directive:
                "Keep planning, implementation, and final verification strictly separated in {{REPO_NAME}}. Never let the writer self-certify without independent verification."
                    .to_string(),
            steps: vec![
                SubagentStep {
                    id: Uuid::new_v4(),
                    name: "Architecture & Scope Scout".to_string(),
                    role: "Read-Only Planner".to_string(),
                    badge_code: "PLAN".to_string(),
                    accent_hex: "#38BDF8".to_string(),
                    wave: 1,
                    stage_kind: StageKind::Sequential,
                    model_hint: ModelHint::DeepReason,
                    objective: "Inspect relevant files, existing conventions, and test patterns in {{REPO_NAME}}. Produce a crisp file-by-file plan and list edge cases or breaking-change risks."
                        .to_string(),
                    output_contract: "Numbered implementation plan with exact file:line references, edge cases, and verification plan."
                        .to_string(),
                    guardrails: "Read-only exploration; do not edit files.".to_string(),
                    can_edit_files: false,
                    max_iterations: 1,
                    ..Default::default()
                },
                SubagentStep {
                    id: Uuid::new_v4(),
                    name: "Focused Implementer".to_string(),
                    role: "Single-Writer Implementer".to_string(),
                    badge_code: "IMPL".to_string(),
                    accent_hex: "#7C5CFF".to_string(),
                    wave: 2,
                    stage_kind: StageKind::Sequential,
                    model_hint: ModelHint::Balanced,
                    objective: "Implement the approved plan in {{REPO_NAME}} with minimal, surgical diffs and add unit/integration tests covering the new behavior and edge cases."
                        .to_string(),
                    output_contract: "Summary of changed files, key decisions, and tests added."
                        .to_string(),
                    guardrails: "Stay strictly within scope and non-goals; avoid unrelated refactors."
                        .to_string(),
                    can_edit_files: true,
                    max_iterations: 1,
                    ..Default::default()
                },
                SubagentStep {
                    id: Uuid::new_v4(),
                    name: "Final Gate Verifier".to_string(),
                    role: "Independent Reviewer & Gate".to_string(),
                    badge_code: "GATE".to_string(),
                    accent_hex: "#22D399".to_string(),
                    wave: 3,
                    stage_kind: StageKind::VerifierLoop,
                    model_hint: ModelHint::DeepReason,
                    objective: "Audit the diff against all requirements and run verification guidance ({{VERIFICATION_GUIDANCE}}). Flag any regressions, missing tests, or contract violations."
                        .to_string(),
                    output_contract: "PASS/FAIL verdict, exact command results, and severity-ranked findings with file:line anchors."
                        .to_string(),
                    guardrails: "Remain read-only so review stays objective; never rubber-stamp unverified claims."
                        .to_string(),
                    can_edit_files: false,
                    max_iterations: 2,
                    ..Default::default()
                },
            ],
            final_output_contract:
                "TL;DR summary, changed files list, verification results with exact command output, and any remaining risks or follow-ups."
                    .to_string(),
            is_sample: false,
        },
        OrchestrationTemplate {
            id: Uuid::new_v4(),
            name: "Root-Cause Bug Fix & Regression Test".to_string(),
            slug: "root-cause-bugfix".to_string(),
            description: "Reproduce first -> minimal root-cause fix -> independent verification."
                .to_string(),
            category: "Bugfix".to_string(),
            orchestrator_system_directive:
                "Prove the root cause in {{REPO_NAME}} before editing. Fix the underlying defect rather than masking symptoms."
                    .to_string(),
            steps: vec![
                SubagentStep {
                    id: Uuid::new_v4(),
                    name: "Root-Cause Investigator".to_string(),
                    role: "Bug Tracer".to_string(),
                    badge_code: "BUG".to_string(),
                    accent_hex: "#F59E0B".to_string(),
                    wave: 1,
                    stage_kind: StageKind::Sequential,
                    model_hint: ModelHint::DeepReason,
                    objective: "Trace the bug end-to-end in {{REPO_NAME}}, identify the exact root cause with file:line evidence, and design a minimal failing regression test."
                        .to_string(),
                    output_contract: "Root-cause chain, reproduction steps, and minimal regression test specification."
                        .to_string(),
                    guardrails: "Read-only investigation; verify hypotheses in code rather than guessing."
                        .to_string(),
                    can_edit_files: false,
                    max_iterations: 1,
                    ..Default::default()
                },
                SubagentStep {
                    id: Uuid::new_v4(),
                    name: "Minimal Patch Author".to_string(),
                    role: "Fix & Regression Writer".to_string(),
                    badge_code: "FIX".to_string(),
                    accent_hex: "#7C5CFF".to_string(),
                    wave: 2,
                    stage_kind: StageKind::Sequential,
                    model_hint: ModelHint::Balanced,
                    objective: "Add the regression test first, apply the smallest clean fix at the root cause, and ensure related callers handle the fixed behavior."
                        .to_string(),
                    output_contract: "Files modified, explanation of fix, and regression test coverage."
                        .to_string(),
                    guardrails: "Do not weaken existing tests or add broad workarounds.".to_string(),
                    can_edit_files: true,
                    max_iterations: 1,
                    ..Default::default()
                },
                SubagentStep {
                    id: Uuid::new_v4(),
                    name: "Final Gate Verifier".to_string(),
                    role: "Regression Gatekeeper".to_string(),
                    badge_code: "GATE".to_string(),
                    accent_hex: "#22D399".to_string(),
                    wave: 3,
                    stage_kind: StageKind::VerifierLoop,
                    model_hint: ModelHint::Balanced,
                    objective: "Confirm the regression test genuinely covers the bug, audit nearby edge cases, and verify {{VERIFICATION_GUIDANCE}}."
                        .to_string(),
                    output_contract: "PASS/FAIL verdict with test output and residual risk check."
                        .to_string(),
                    guardrails: "Read-only verification; require fresh check results after final edit."
                        .to_string(),
                    can_edit_files: false,
                    max_iterations: 2,
                    ..Default::default()
                },
            ],
            final_output_contract:
                "Root cause, minimal fix summary, regression test reference, and verification results."
                    .to_string(),
            is_sample: false,
        },
        OrchestrationTemplate {
            id: Uuid::new_v4(),
            name: "Adversarial PR Review".to_string(),
            slug: "adversarial-pr-review".to_string(),
            description: "Parallel read-only specialists (correctness, security, tests) -> risk synthesis."
                .to_string(),
            category: "Review".to_string(),
            orchestrator_system_directive:
                "Review changes in {{REPO_NAME}} adversarially. Prioritize concrete bugs, security holes, and missing tests over style nits."
                    .to_string(),
            steps: vec![
                SubagentStep {
                    id: Uuid::new_v4(),
                    name: "Correctness & Edge-Case Auditor".to_string(),
                    role: "Risk & Synthesis Lead".to_string(),
                    badge_code: "CORE".to_string(),
                    accent_hex: "#38BDF8".to_string(),
                    wave: 1,
                    stage_kind: StageKind::Parallel,
                    model_hint: ModelHint::DeepReason,
                    objective: "Inspect logic changes, error handling, state transitions, concurrency, and backwards compatibility across the diff in {{REPO_NAME}}."
                        .to_string(),
                    output_contract: "Severity-ranked correctness findings with exact file:line citations and failure scenarios."
                        .to_string(),
                    guardrails: "Read-only; report only real, verifiable defects (zero speculative filler)."
                        .to_string(),
                    can_edit_files: false,
                    max_iterations: 1,
                    ..Default::default()
                },
                SubagentStep {
                    id: Uuid::new_v4(),
                    name: "Security & Auth Auditor".to_string(),
                    role: "Security & Auth Auditor".to_string(),
                    badge_code: "SEC".to_string(),
                    accent_hex: "#FB7185".to_string(),
                    wave: 1,
                    stage_kind: StageKind::Parallel,
                    model_hint: ModelHint::DeepReason,
                    objective: "Audit authn/authz boundaries, untrusted input handling, secrets, injection sinks, and sensitive paths in {{REPO_NAME}}."
                        .to_string(),
                    output_contract: "Security findings with exploit path, severity, and concrete remediation."
                        .to_string(),
                    guardrails: "Read-only; check sensitive paths explicitly.".to_string(),
                    can_edit_files: false,
                    max_iterations: 1,
                    ..Default::default()
                },
                SubagentStep {
                    id: Uuid::new_v4(),
                    name: "Test-Gap Scout".to_string(),
                    role: "Test-Gap Scout".to_string(),
                    badge_code: "TEST".to_string(),
                    accent_hex: "#22D399".to_string(),
                    wave: 1,
                    stage_kind: StageKind::Parallel,
                    model_hint: ModelHint::FastScout,
                    objective: "Identify untested branches, brittle assertions, and missing regression cases in the diff."
                        .to_string(),
                    output_contract: "List of highest-value missing tests with exact target functions/files."
                        .to_string(),
                    guardrails: "Read-only; focus on behavioral coverage rather than coverage percentages."
                        .to_string(),
                    can_edit_files: false,
                    max_iterations: 1,
                    ..Default::default()
                },
                SubagentStep {
                    id: Uuid::new_v4(),
                    name: "Final Gate Verifier".to_string(),
                    role: "Final Gate Verifier".to_string(),
                    badge_code: "GATE".to_string(),
                    accent_hex: "#F59E0B".to_string(),
                    wave: 2,
                    stage_kind: StageKind::VerifierLoop,
                    model_hint: ModelHint::DeepReason,
                    objective: "Deduplicate Wave 1 findings, verify each reported issue against actual source code, check {{VERIFICATION_GUIDANCE}}, and issue the final verdict."
                        .to_string(),
                    output_contract: "Ship/Hold verdict, deduplicated findings (Blocker -> Minor), and verification ledger."
                        .to_string(),
                    guardrails: "Drop any finding you cannot confirm directly in source.".to_string(),
                    can_edit_files: false,
                    max_iterations: 1,
                    ..Default::default()
                },
            ],
            final_output_contract:
                "Verdict (Approve / Request Changes / Blocked), prioritized findings with file:line proof, and verification summary."
                    .to_string(),
            is_sample: false,
        },
        OrchestrationTemplate {
            id: Uuid::new_v4(),
            name: "Safe Refactor (Zero Behavior Change)".to_string(),
            slug: "safe-refactor".to_string(),
            description: "Caller & contract mapper -> scoped refactorer -> parity verifier loop."
                .to_string(),
            category: "Refactor".to_string(),
            orchestrator_system_directive:
                "Preserve external behavior, persisted schemas, and public contracts in {{REPO_NAME}} while simplifying internal structure."
                    .to_string(),
            steps: vec![
                SubagentStep {
                    id: Uuid::new_v4(),
                    name: "Contract & Caller Mapper".to_string(),
                    role: "Blast-Radius Scout".to_string(),
                    badge_code: "MAP".to_string(),
                    accent_hex: "#38BDF8".to_string(),
                    wave: 1,
                    stage_kind: StageKind::Sequential,
                    model_hint: ModelHint::FastScout,
                    objective: "Map every caller, public API, serialization contract, and test touching the refactor target in {{REPO_NAME}}."
                        .to_string(),
                    output_contract: "Caller map, invariants that must stay identical, and safe step-by-step refactor sequence."
                        .to_string(),
                    guardrails: "Read-only mapping; flag any hidden coupling or persisted format dependencies."
                        .to_string(),
                    can_edit_files: false,
                    max_iterations: 1,
                    ..Default::default()
                },
                SubagentStep {
                    id: Uuid::new_v4(),
                    name: "Scoped Refactorer".to_string(),
                    role: "Behavior-Preserving Writer".to_string(),
                    badge_code: "REF".to_string(),
                    accent_hex: "#7C5CFF".to_string(),
                    wave: 2,
                    stage_kind: StageKind::Sequential,
                    model_hint: ModelHint::Balanced,
                    objective: "Execute the refactor cleanly without altering observable behavior, keeping changes easy to review."
                        .to_string(),
                    output_contract: "Summary of structural changes and confirmation of preserved invariants."
                        .to_string(),
                    guardrails: "Zero behavioral changes or opportunistic feature additions."
                        .to_string(),
                    can_edit_files: true,
                    max_iterations: 1,
                    ..Default::default()
                },
                SubagentStep {
                    id: Uuid::new_v4(),
                    name: "Parity Verifier".to_string(),
                    role: "Regression Gatekeeper".to_string(),
                    badge_code: "GATE".to_string(),
                    accent_hex: "#22D399".to_string(),
                    wave: 3,
                    stage_kind: StageKind::VerifierLoop,
                    model_hint: ModelHint::Balanced,
                    objective: "Diff-audit every public boundary for unintended behavior drift and verify {{VERIFICATION_GUIDANCE}}."
                        .to_string(),
                    output_contract: "Parity checklist, command results, and PASS/FAIL verdict."
                        .to_string(),
                    guardrails: "Read-only; flag any accidental contract or schema drift.".to_string(),
                    can_edit_files: false,
                    max_iterations: 2,
                    ..Default::default()
                },
            ],
            final_output_contract:
                "Refactor summary, contract-parity confirmation, and verification output."
                    .to_string(),
            is_sample: false,
        },
    ]
}

/// Returns a clean-slate `AppData` on fresh first launch (zero sample repos,
/// templates, blueprints, or missions).
pub fn seed_initial_data() -> AppData {
    AppData::default()
}
