use uuid::Uuid;

use crate::model::{FocusChip, Playbook};
use crate::storage::AppData;

pub fn focus_chips_catalog() -> Vec<FocusChip> {
    vec![
        FocusChip {
            id: "write-tests".into(),
            label: "+ Write Tests".into(),
            prompt_injection: "Add focused tests for changed behavior and important edge cases.".into(),
        },
        FocusChip {
            id: "security-scan".into(),
            label: "+ Security Scan".into(),
            prompt_injection: "Review authentication, authorization, untrusted inputs, injection sinks, and secret handling where touched.".into(),
        },
        FocusChip {
            id: "edge-cases".into(),
            label: "+ Edge Cases".into(),
            prompt_injection: "Check relevant boundaries: empty inputs, duplicates, timeouts, retries, partial failures, and concurrency.".into(),
        },
        FocusChip {
            id: "migration-safety".into(),
            label: "+ Migration Safety".into(),
            prompt_injection: "Check data and configuration migrations for safe rollout, backfills, and rollback.".into(),
        },
        FocusChip {
            id: "ui-ux-check".into(),
            label: "+ UI/UX Check".into(),
            prompt_injection: "Check keyboard navigation, focus behavior, loading and error states, and visual contrast.".into(),
        },
        FocusChip {
            id: "perf-check".into(),
            label: "+ Perf Check".into(),
            prompt_injection: "Inspect hot paths for redundant work, allocations, lock contention, and blocking calls.".into(),
        },
        FocusChip {
            id: "docs-sync".into(),
            label: "+ Docs Sync".into(),
            prompt_injection: "Verify documentation and examples match the behavioral changes.".into(),
        },
        FocusChip {
            id: "rollback-plan".into(),
            label: "+ Rollback Plan".into(),
            prompt_injection: "Describe a practical rollback plan for the changed behavior.".into(),
        },
    ]
}

pub fn starter_playbooks_catalog() -> Vec<Playbook> {
    vec![
        Playbook {
            id: Uuid::new_v4(),
            name: "Feature Build".into(),
            slug: "feature-build".into(),
            description: "A focused path from existing conventions to verified implementation.".into(),
            category: "Build".into(),
            instructions: "Inspect existing conventions and nearby tests first. Make minimal, surgical changes, add or update tests, and run the relevant verification.".into(),
            checklist: vec![
                "Follow established project conventions.".into(),
                "Cover changed behavior with focused tests.".into(),
                "Run relevant verification and report exact results.".into(),
            ],
            fresh_review: true,
            output_notes: "Summarize the change, key decisions, and verification results.".into(),
        },
        Playbook {
            id: Uuid::new_v4(),
            name: "Create Pull Request".into(),
            slug: "create-pull-request".into(),
            description: "Implement or polish changes, verify checks, and open a clean PR.".into(),
            category: "Ship".into(),
            instructions: "Complete the scoped changes on a clean branch, run relevant verification checks, ensure the diff is focused, and prepare or open a pull request with a clear summary and test plan.".into(),
            checklist: vec![
                "Keep the branch diff focused on the requested scope.".into(),
                "Run relevant tests, lint, and build checks and record exact results.".into(),
                "Write a clear PR title, summary of changes, and verification notes.".into(),
            ],
            fresh_review: true,
            output_notes: "Include the branch/PR link, summary of changes, and exact verification results.".into(),
        },
        Playbook {
            id: Uuid::new_v4(),
            name: "Root-Cause Bugfix".into(),
            slug: "root-cause-bugfix".into(),
            description: "Prove the cause, reproduce the bug, then make the smallest clean fix.".into(),
            category: "Bugfix".into(),
            instructions: "Trace the behavior and prove the root cause before editing. Add a failing regression test, apply the smallest fix at the cause, and verify it.".into(),
            checklist: vec![
                "Demonstrate the root cause in source or with a reproduction.".into(),
                "Add a regression test that fails before the fix.".into(),
                "Run the regression test and relevant checks.".into(),
            ],
            fresh_review: true,
            output_notes: "State the root cause, fix, regression test, and verification.".into(),
        },
        Playbook {
            id: Uuid::new_v4(),
            name: "Adversarial PR Review".into(),
            slug: "adversarial-pr-review".into(),
            description: "A read-only review that reports only source-confirmed defects.".into(),
            category: "Review".into(),
            instructions: "Review the diff read-only. Report only defects confirmed directly in source, with precise file:line evidence; omit speculation and style-only feedback.".into(),
            checklist: vec![
                "Check correctness and relevant edge cases.".into(),
                "Check security, authorization, and untrusted inputs.".into(),
                "Identify missing regression tests for changed behavior.".into(),
                "Report only confirmed defects with file:line references.".into(),
            ],
            fresh_review: false,
            output_notes: "List confirmed findings by severity with file:line evidence, or state that no defects were found.".into(),
        },
        Playbook {
            id: Uuid::new_v4(),
            name: "Safe Refactor".into(),
            slug: "safe-refactor".into(),
            description: "Simplify structure while preserving observable behavior and contracts.".into(),
            category: "Refactor".into(),
            instructions: "Map callers, observable behavior, and persisted or public contracts before changing code. Keep the refactor scoped and verify behavior parity.".into(),
            checklist: vec![
                "Map callers and contracts before editing.".into(),
                "Preserve observable behavior and persisted schemas.".into(),
                "Verify parity with relevant tests and checks.".into(),
            ],
            fresh_review: true,
            output_notes: "Summarize structural changes and explain how behavior parity was verified.".into(),
        },
    ]
}

/// Starts from a clean slate; starter playbooks are opt-in imports.
pub fn seed_initial_data() -> AppData {
    AppData::default()
}
