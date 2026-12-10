use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use uuid::Uuid;

use shipdeck::app::MainView;
use shipdeck::menu_bar::{
    FocusMenuBar, FocusMenuBarIcon, FocusMenuBarPresentation, FocusMenuBarSnapshot,
    MenuBarCommand,
};
use shipdeck::model::{
    AutonomyLevel, DispatchStyle, Mission, MissionMode, MissionStatus, ModelHint,
    OrchestrationTemplate, OutputTab, RepoCommands, RepoProfile, RepoVar, StageKind,
    SubagentStep, ThemeMode,
};
use shipdeck::storage::{AppData, StorageManager};
use shipdeck::ui::icon::{ARROW_SVG_URI, CHEVRON_SVG_URI, UiIcon, ensure_svg_loaders_installed};
use shipdeck::ui::left_rail::SidebarFilter;
use shipdeck::ui::wizard::WizardStep;
use shipdeck::{ActiveApp, ShipDeckApp};

const REPO_ACME_API_RUST: Uuid = Uuid::from_u128(0x0000_0002_0000_4000_8000_0000_0000_0001);
const REPO_PULSE_WEB_APP: Uuid = Uuid::from_u128(0x0000_0002_0000_4000_8000_0000_0000_0002);
const REPO_INFRA_K8S_GITOPS: Uuid = Uuid::from_u128(0x0000_0002_0000_4000_8000_0000_0000_0003);

const TPL_DEEP_PR_REVIEW: Uuid = Uuid::from_u128(0x0000_0003_0000_4000_8000_0000_0000_0001);
const TPL_BUGFIX_HUNTER: Uuid = Uuid::from_u128(0x0000_0003_0000_4000_8000_0000_0000_0002);
const TPL_FEATURE_VERIFICATION: Uuid = Uuid::from_u128(0x0000_0003_0000_4000_8000_0000_0000_0003);
const TPL_QUICK_SANITY: Uuid = Uuid::from_u128(0x0000_0003_0000_4000_8000_0000_0000_0004);
const TPL_REFACTOR_GUARD: Uuid = Uuid::from_u128(0x0000_0003_0000_4000_8000_0000_0000_0005);
const TPL_BUILD_AND_SHIP: Uuid = Uuid::from_u128(0x0000_0003_0000_4000_8000_0000_0000_0006);

fn fx_step_id(tpl_idx: u128, step_idx: u128) -> Uuid {
    Uuid::from_u128(0x0000_0004_0000_4000_8000_0000_0000_0000 | (tpl_idx << 8) | step_idx)
}

fn fx_step(
    id: Uuid,
    name: &str,
    role: &str,
    badge: &str,
    wave: u8,
    stage_kind: StageKind,
) -> SubagentStep {
    SubagentStep {
        id,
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
        objective: format!("Perform {name} work in {{{{REPO_NAME}}}}."),
        output_contract: "Concise report with file:line proof.".to_string(),
        guardrails: "Verify directly in source.".to_string(),
        can_edit_files: false,
        max_iterations: 1,
        ..Default::default()
    }
}

fn sample_fixture_app_data() -> AppData {
    let now = jiff::Timestamp::now();
    let templates = vec![
        OrchestrationTemplate {
            id: TPL_BUILD_AND_SHIP,
            name: "Plan, Build & Verify".to_string(),
            slug: "plan-build-verify".to_string(),
            description: "Codebase planner -> implementer -> verifier gate.".to_string(),
            category: "Build".to_string(),
            orchestrator_system_directive: "Plan, build, and verify work in {{REPO_NAME}}."
                .to_string(),
            steps: vec![
                fx_step(
                    fx_step_id(6, 1),
                    "Codebase Planner",
                    "Architecture & Task Planner",
                    "PLAN",
                    1,
                    StageKind::Sequential,
                ),
                fx_step(
                    fx_step_id(6, 2),
                    "Feature Implementer",
                    "Focused Code & Test Implementer",
                    "IMPL",
                    2,
                    StageKind::Sequential,
                ),
                fx_step(
                    fx_step_id(6, 3),
                    "Final Gate Verifier",
                    "Build & Test Gatekeeper",
                    "GATE",
                    3,
                    StageKind::VerifierLoop,
                ),
            ],
            final_output_contract: "Implementation summary + verification ledger.".to_string(),
            is_sample: false,
        },
        OrchestrationTemplate {
            id: TPL_DEEP_PR_REVIEW,
            name: "Deep PR Review Squad".to_string(),
            slug: "deep-pr-review".to_string(),
            description: "Diff cartography, security audit, tests, risk lead -> gate.".to_string(),
            category: "Review".to_string(),
            orchestrator_system_directive: "Audit changes in {{REPO_NAME}}.".to_string(),
            steps: vec![
                SubagentStep {
                    objective:
                        "Auto-detect the current branch/diff in {{REPO_NAME}} and map the blast radius."
                            .to_string(),
                    ..fx_step(
                        fx_step_id(1, 1),
                        "Diff Cartographer",
                        "Blast Radius Mapper",
                        "DIFF",
                        1,
                        StageKind::Parallel,
                    )
                },
                fx_step(
                    fx_step_id(1, 2),
                    "Security & Auth Auditor",
                    "Security Guard",
                    "SEC",
                    1,
                    StageKind::Parallel,
                ),
                fx_step(
                    fx_step_id(1, 3),
                    "Test-Gap Scout",
                    "Regression Coverage",
                    "TEST",
                    1,
                    StageKind::Parallel,
                ),
                fx_step(
                    fx_step_id(1, 4),
                    "Risk & Synthesis Lead",
                    "Synthesis Lead",
                    "RISK",
                    2,
                    StageKind::Sequential,
                ),
                fx_step(
                    fx_step_id(1, 5),
                    "Final Gate Verifier",
                    "Verification Gate",
                    "GATE",
                    3,
                    StageKind::VerifierLoop,
                ),
            ],
            final_output_contract: "Executive ship verdict + findings table.".to_string(),
            is_sample: false,
        },
        OrchestrationTemplate {
            id: TPL_BUGFIX_HUNTER,
            name: "Bugfix & Regression Hunter".to_string(),
            slug: "bugfix-hunter".to_string(),
            description: "Repro tracer -> minimal patch + regression test -> verifier.".to_string(),
            category: "Bugfix".to_string(),
            orchestrator_system_directive: "Fix root cause cleanly in {{REPO_NAME}}.".to_string(),
            steps: vec![
                fx_step(
                    fx_step_id(2, 1),
                    "Repro & Root Cause Tracer",
                    "Failure Localization",
                    "REPRO",
                    1,
                    StageKind::Sequential,
                ),
                fx_step(
                    fx_step_id(2, 2),
                    "Minimal Patch & Regression Test Author",
                    "Scoped Fix & Test",
                    "PATCH",
                    2,
                    StageKind::Sequential,
                ),
                fx_step(
                    fx_step_id(2, 3),
                    "Regression Verifier Loop",
                    "Gate Verifier",
                    "VRFY",
                    3,
                    StageKind::VerifierLoop,
                ),
            ],
            final_output_contract: "Root cause + minimal fix + regression test proof.".to_string(),
            is_sample: false,
        },
        OrchestrationTemplate {
            id: TPL_FEATURE_VERIFICATION,
            name: "Feature Verification Loop".to_string(),
            slug: "feature-verification".to_string(),
            description: "Spec audit + integration tests -> verifier loop.".to_string(),
            category: "Verification".to_string(),
            orchestrator_system_directive: "Verify feature in {{REPO_NAME}}.".to_string(),
            steps: vec![
                fx_step(
                    fx_step_id(3, 1),
                    "Spec & Edge-Case Auditor",
                    "Requirements Checker",
                    "SPEC",
                    1,
                    StageKind::Parallel,
                ),
                fx_step(
                    fx_step_id(3, 2),
                    "Integration Verifier Loop",
                    "Verification Gate",
                    "GATE",
                    2,
                    StageKind::VerifierLoop,
                ),
            ],
            final_output_contract: "Requirements matrix + checks.".to_string(),
            is_sample: false,
        },
        OrchestrationTemplate {
            id: TPL_QUICK_SANITY,
            name: "Quick 2-Min Sanity Check".to_string(),
            slug: "quick-sanity".to_string(),
            description: "Fast scout + lint & test check.".to_string(),
            category: "Quick".to_string(),
            orchestrator_system_directive: "Quick sanity pass in {{REPO_NAME}}.".to_string(),
            steps: vec![
                fx_step(
                    fx_step_id(4, 1),
                    "Fast Diff Scout",
                    "Blocker Check",
                    "FAST",
                    1,
                    StageKind::Parallel,
                ),
            ],
            final_output_contract: "Concise sanity verdict.".to_string(),
            is_sample: false,
        },
        OrchestrationTemplate {
            id: TPL_REFACTOR_GUARD,
            name: "Refactor & Architecture Guard".to_string(),
            slug: "refactor-architecture-guard".to_string(),
            description: "Boundary & coupling check + perf/API audit.".to_string(),
            category: "Architecture".to_string(),
            orchestrator_system_directive: "Guard architecture in {{REPO_NAME}}.".to_string(),
            steps: vec![
                fx_step(
                    fx_step_id(5, 1),
                    "Boundary & Coupling Check",
                    "Architecture Guard",
                    "DB",
                    1,
                    StageKind::Parallel,
                ),
                fx_step(
                    fx_step_id(5, 2),
                    "Gate Verifier",
                    "Build & Test Gatekeeper",
                    "GATE",
                    2,
                    StageKind::VerifierLoop,
                ),
            ],
            final_output_contract: "Architecture verdict.".to_string(),
            is_sample: false,
        },
    ];

    let repos = vec![
        RepoProfile {
            id: REPO_ACME_API_RUST,
            name: "acme-api-rust".to_string(),
            slug: "acme-api-rust".to_string(),
            remote_url: "https://github.com/org/acme-api-rust".to_string(),
            tech_stack: vec![
                "Rust".into(),
                "Axum".into(),
                "SQLx".into(),
                "Postgres".into(),
                "Tokio".into(),
            ],
            conventions: "Use typed domain errors with thiserror; never unwrap() in handlers."
                .to_string(),
            architecture_notes: "Hexagonal service layout under crates/.".to_string(),
            sensitive_paths: vec![
                "crates/api/src/routes/webhooks/".into(),
                "crates/api/src/auth/".into(),
                "migrations/".into(),
            ],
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
            default_template_id: Some(TPL_DEEP_PR_REVIEW),
            ..Default::default()
        },
        RepoProfile {
            id: REPO_PULSE_WEB_APP,
            name: "pulse-web-app".to_string(),
            slug: "pulse-web-app".to_string(),
            tech_stack: vec!["TypeScript".into(), "React 19".into(), "Next.js".into()],
            verification_notes: "Run unit tests, typecheck, and lint.".to_string(),
            default_template_id: Some(TPL_BUILD_AND_SHIP),
            ..Default::default()
        },
        RepoProfile {
            id: REPO_INFRA_K8S_GITOPS,
            name: "infra-k8s-gitops".to_string(),
            slug: "infra-k8s-gitops".to_string(),
            tech_stack: vec!["Kubernetes".into(), "Helm".into(), "Kustomize".into()],
            verification_notes: "Validate Helm templates and Kubernetes manifests.".to_string(),
            default_template_id: Some(TPL_REFACTOR_GUARD),
            ..Default::default()
        },
    ];

    let missions = vec![
        Mission {
            id: Uuid::from_u128(0x0000_0005_0000_4000_8000_0000_0000_0001),
            title: "Stripe webhook idempotency & replay guard".to_string(),
            repo_id: Some(REPO_ACME_API_RUST),
            template_id: Some(TPL_DEEP_PR_REVIEW),
            status: MissionStatus::Dispatched,
            active_chip_ids: vec![
                "security-scan".into(),
                "edge-cases".into(),
                "write-tests".into(),
            ],
            extra_checks: vec![
                "Verify duplicate Stripe event_id returns 200 OK without double-crediting ledger."
                    .to_string(),
            ],
            dispatch_style: DispatchStyle::StrictVerifier,
            autonomy: AutonomyLevel::Strict,
            mode: MissionMode::Normal,
            created_at: now,
            dispatched_at: Some(now),
            ..Default::default()
        },
        Mission {
            id: Uuid::from_u128(0x0000_0005_0000_4000_8000_0000_0000_0002),
            title: "Accessible auth modal & keyboard focus trap".to_string(),
            repo_id: Some(REPO_PULSE_WEB_APP),
            template_id: Some(TPL_BUILD_AND_SHIP),
            status: MissionStatus::Queued,
            active_chip_ids: vec!["ui-ux-check".into(), "write-tests".into()],
            dispatch_style: DispatchStyle::Concise,
            autonomy: AutonomyLevel::Guided,
            mode: MissionMode::Normal,
            created_at: now,
            ..Default::default()
        },
        Mission {
            id: Uuid::from_u128(0x0000_0005_0000_4000_8000_0000_0000_0003),
            title: "Staging-to-prod ingress rate-limit & PDB rollout".to_string(),
            repo_id: Some(REPO_INFRA_K8S_GITOPS),
            template_id: Some(TPL_REFACTOR_GUARD),
            status: MissionStatus::Reviewing,
            active_chip_ids: vec!["rollback-plan".into(), "migration-safety".into()],
            dispatch_style: DispatchStyle::AutoFixAndVerify,
            autonomy: AutonomyLevel::Guided,
            mode: MissionMode::Normal,
            created_at: now,
            dispatched_at: Some(now),
            ..Default::default()
        },
    ];

    AppData {
        repos,
        templates,
        missions,
        ..AppData::default()
    }
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("shipdeck_ui_{prefix}_{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp dir");
        Self { path: dir }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn new_home_harness(tmp: &TempDir) -> Harness<'static, ShipDeckApp> {
    let storage = StorageManager::with_root(&tmp.path);
    let app = ShipDeckApp::new(storage);
    Harness::builder()
        .with_size(egui::vec2(1360.0, 860.0))
        .with_accessibility_check(true)
        .build_ui_state(
            |ui, app| {
                app.render_in_ui(ui);
            },
            app,
        )
}

fn new_clean_test_harness(tmp: &TempDir) -> Harness<'static, ShipDeckApp> {
    let storage = StorageManager::with_root(&tmp.path);
    let mut app = ShipDeckApp::new(storage);
    app.active_app = ActiveApp::SquadDeck;
    Harness::builder()
        .with_size(egui::vec2(1360.0, 860.0))
        .with_accessibility_check(true)
        .build_ui_state(
            |ui, app| {
                app.render_in_ui(ui);
            },
            app,
        )
}

fn new_test_harness(tmp: &TempDir) -> Harness<'static, ShipDeckApp> {
    let storage = StorageManager::with_root(&tmp.path);
    if !storage.settings_path().exists() && !storage.missions_index_path().exists() {
        storage
            .save_all(&sample_fixture_app_data())
            .expect("seed ui test fixture data");
    }
    let mut app = ShipDeckApp::new(storage);
    app.active_app = ActiveApp::SquadDeck;
    Harness::builder()
        .with_size(egui::vec2(1360.0, 860.0))
        .with_accessibility_check(true)
        .build_ui_state(
            |ui, app| {
                app.render_in_ui(ui);
            },
            app,
        )
}

fn assert_new_mission_mode_cards_equal_size(harness: &Harness<'_, ShipDeckApp>) {
    let normal_rect = harness
        .get_by_role_and_label(egui::accesskit::Role::Button, "Normal Mode")
        .rect();
    let fast_rect = harness
        .get_by_role_and_label(egui::accesskit::Role::Button, "Fast Mode")
        .rect();
    assert!(
        (normal_rect.width() - fast_rect.width()).abs() < 0.5,
        "Normal Mode card ({normal_rect:?}) and Fast Mode card ({fast_rect:?}) should have equal width"
    );
    assert!(
        (normal_rect.height() - fast_rect.height()).abs() < 0.5,
        "Normal Mode card ({normal_rect:?}) and Fast Mode card ({fast_rect:?}) should have equal height"
    );
    assert!(
        (normal_rect.top() - fast_rect.top()).abs() < 0.5,
        "Normal Mode card ({normal_rect:?}) and Fast Mode card ({fast_rect:?}) should align at the top"
    );
    assert!(
        normal_rect.right() < fast_rect.left(),
        "Normal Mode card ({normal_rect:?}) should sit to the left of Fast Mode card ({fast_rect:?})"
    );
}

fn start_normal_pr(harness: &mut Harness<'_, ShipDeckApp>) {
    harness.get_by_label("+ New Mission").click();
    harness.run();
    assert!(
        harness.state().new_pr_modal.is_open(),
        "Clicking + New Mission must open the mission mode confirmation modal"
    );
    assert_new_mission_mode_cards_equal_size(harness);
    harness.get_by_label("Normal Mode").click();
    harness.run();
    assert!(!harness.state().new_pr_modal.is_open());
}

fn start_fast_pr(harness: &mut Harness<'_, ShipDeckApp>) {
    harness.get_by_label("+ New Mission").click();
    harness.run();
    assert!(
        harness.state().new_pr_modal.is_open(),
        "Clicking + New Mission must open the mission mode confirmation modal"
    );
    assert_new_mission_mode_cards_equal_size(harness);
    harness.get_by_label("Fast Mode").click();
    harness.run();
    assert!(!harness.state().new_pr_modal.is_open());
}

#[test]
fn wizard_end_to_end_three_step_flow_plus_repos_and_templates() {
    let tmp = TempDir::new("wizard_e2e");
    let mut harness = new_test_harness(&tmp);

    // Seeded initial state: first non-done mission is selected (Dispatched -> opens Step 3)
    assert_eq!(harness.state().data.missions.len(), 3);
    assert_eq!(harness.state().data.repos.len(), 3);
    assert_eq!(harness.state().data.templates.len(), 6);
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step3Copy)
    );

    // Toggle Dark -> Light -> Dark
    assert_eq!(harness.state().data.settings.theme, ThemeMode::Dark);
    harness.get_by_label("Dark").click();
    harness.run();
    assert_eq!(harness.state().data.settings.theme, ThemeMode::Light);
    harness.get_by_label("Light").click();
    harness.run();
    assert_eq!(harness.state().data.settings.theme, ThemeMode::Dark);

    // 1. Click + New PR -> choose Normal Mode -> starts fresh mission on Step 1: Pick Repo
    let initial_missions = harness.state().data.missions.len();
    start_normal_pr(&mut harness);
    assert_eq!(harness.state().data.missions.len(), initial_missions + 1);
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step1Repo)
    );
    assert!(harness.query_by_label("Select Repo").is_some());

    let new_mission_id = harness.state().selected_mission_id.expect("new mission");

    // Clicking a repo card selects it AND advances straight to Step 2 (What to Check) — no PR/branch form!
    harness.get_by_label("Select Repo: acme-api-rust").click();
    harness.run();
    assert_eq!(
        harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == new_mission_id)
            .unwrap()
            .repo_id,
        Some(harness.state().data.repos[0].id)
    );
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step2Checks)
    );
    assert!(harness.query_by_label("Squad & Plan").is_some());

    // 2. Step 2: Pick template, toggle Focus Chips, add Extra Check, mute a subagent, advance to Step 3
    harness
        .get_by_label("Select Template: Bugfix & Regression Hunter")
        .click();
    harness.run();

    harness.get_by_label("+ Security Scan").click();
    harness.run();
    harness.get_by_label("+ Edge Cases").click();
    harness.run();

    harness.get_by_label("Add Requirement or Check").scroll_to_me();
    harness.run();
    harness.get_by_label("Add Requirement or Check").click();
    harness.run();
    harness.state_mut().wizard_state.new_extra_check =
        "Confirm single-flight lock prevents duplicate refresh calls".to_string();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(3);

    // Expand subagent customization and turn one agent Off
    harness
        .get_by_label("Customize for This Mission")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Customize for This Mission")
        .click();
    harness.run();
    harness
        .get_all_by_label("On")
        .next()
        .expect("On button for first subagent")
        .scroll_to_me();
    harness.run();
    harness
        .get_all_by_label("On")
        .next()
        .expect("On button for first subagent")
        .click();
    harness.run();

    let next_gen = harness.get_by_label("Next: Prompt");
    next_gen.scroll_to_me();
    harness.run();
    harness.get_by_label("Next: Prompt").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step3Copy)
    );
    assert!(
        harness
            .query_by_label("Prompt")
            .is_some()
    );

    // 3. Step 3: Switch Autonomy -> switch Prompt Mode -> Copy Prompt -> Mark PR Done
    harness.get_by_label("Autonomous").click();
    harness.run();
    {
        let compiled = harness.state().compiled_selected().unwrap();
        assert_eq!(
            harness
                .state()
                .data
                .missions
                .iter()
                .find(|m| m.id == new_mission_id)
                .unwrap()
                .autonomy,
            AutonomyLevel::Autonomous
        );
        assert!(compiled.mission_md.contains("High Autonomy"));
        assert!(
            compiled
                .mission_md
                .contains("Auto-detect the current branch, repository state, and any relevant changes or PR context")
        );
        assert!(
            compiled
                .mission_md
                .contains("Confirm single-flight lock prevents duplicate refresh calls")
        );
    }

    harness.get_by_label("Guided").click();
    harness.run();

    harness.get_by_label("Full").click();
    harness.run();
    assert_eq!(harness.state().output_tab, OutputTab::FullPrompt);
    harness.get_by_label("Short").click();
    harness.run();
    assert_eq!(harness.state().output_tab, OutputTab::OneLiner);

    let copy_label = format!(
        "Copy Prompt  ({})",
        shipdeck::ui::widgets::shortcut_label("Enter")
    );
    harness.get_by_label(copy_label.as_str()).click();
    harness.run_steps(3);

    {
        let m = harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == new_mission_id)
            .unwrap();
        assert_eq!(m.status, MissionStatus::Dispatched);
        let md_path = m.last_mission_file.as_ref().expect("mission file written");
        assert!(md_path.exists());
    }

    let done_label = format!(
        "Mark Done  ({})",
        shipdeck::ui::widgets::shortcut_label("D")
    );
    harness.get_by_label(done_label.as_str()).click();
    harness.run_steps(3);
    assert_eq!(
        harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == new_mission_id)
            .unwrap()
            .status,
        MissionStatus::Done
    );
    assert_eq!(
        harness.state().feedback.latest_toast_message(),
        Some("Done")
    );
    assert!(
        harness
            .query_by_label("Daily mission goal: 1 of 5")
            .is_none()
    );
    assert!(
        harness
            .query_by_label("Daily mission goal: 0 of 5")
            .is_none()
    );

    // 4. Visit My Repos & verify streamlined form (no Default Base Branch / Local Folder in main form)
    harness.get_by_label("Repos (3)").click();
    harness.run();
    assert_eq!(harness.state().main_view, MainView::Repos);
    assert!(harness.query_by_label("Settings").is_some());
    assert!(harness.query_by_label("Default Base Branch").is_none());

    harness.get_by_label("+ UI/E2E smoke").click();
    harness.run();
    assert!(
        harness.state().data.repos[0]
            .verification_notes
            .contains("UI/E2E smoke")
    );

    harness.get_by_label("Back").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step3Copy)
    );

    // 5. Visit My Templates & test Back to PR
    harness.get_by_label("Templates (6)").click();
    harness.run();
    assert_eq!(harness.state().main_view, MainView::Templates);
    assert!(harness.query_by_label("Agents").is_some());

    harness.get_by_label("Back").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step3Copy)
    );
}

#[test]
fn rich_text_editor_wysiwyg_toolbar_works_across_wizard_repos_and_templates() {
    let tmp = TempDir::new("rich_editor_ui");
    let mut harness = new_test_harness(&tmp);

    // 1. Wizard Step 1 -> + Add Repo has always-WYSIWYG rich editor (no Edit/Preview split!)
    start_normal_pr(&mut harness);
    harness.get_by_label("+ Add Repo").click();
    harness.run();

    assert!(
        harness
            .query_by_label("New Repo Verification Guidance")
            .is_some()
    );
    assert!(
        harness.query_by_label("Preview").is_none(),
        "WYSIWYG editor should always render formatted directly with no Edit/Preview split"
    );

    // Click Bullet + Bold toolbar buttons and type directly into the WYSIWYG editor
    harness.get_by_label("•").click();
    harness.run();
    harness.get_by_label("B").click();
    harness.run();
    harness
        .input_mut()
        .events
        .push(egui::Event::Text("ok".to_string()));
    harness.run();

    // Underlying Markdown is updated cleanly while user never saw raw `**` or `- ` syntax
    assert_eq!(
        harness.state().wizard_state.new_repo_guidance,
        "- **ok**"
    );

    // Save the repo and verify guidance persists
    harness.state_mut().wizard_state.new_repo_name = "rich-notes-api".to_string();
    harness.run();
    harness.get_by_label("Save & Next").scroll_to_me();
    harness.run();
    harness.get_by_label("Save & Next").click();
    harness.run();
    assert!(
        harness
            .state()
            .data
            .repos
            .iter()
            .any(|r| r.name == "rich-notes-api" && r.verification_notes == "- **ok**")
    );

    // 2. My Repos exposes rich editors for Verification Guidance, Project Guidelines, and Architecture Notes
    harness.get_by_label("Repos (4)").click();
    harness.run();
    assert!(harness.query_by_label("Verification Guidance").is_some());
    assert!(harness.query_by_label("Project Guidelines").is_some());
    harness
        .get_by_label("Advanced & AGENTS.md")
        .click();
    harness.run();
    assert!(
        harness.query_all_by_label("Architecture Notes").count() >= 2,
        "expected both Architecture Notes heading label and rich TextInput"
    );

    // 3. My Templates exposes rich editors for Agent Objective, Output Contract, and Guardrails
    harness.get_by_label("Templates (6)").click();
    harness.run();
    harness
        .get_all_by_label("Edit")
        .next()
        .expect("Edit button on first agent step")
        .click();
    harness.run();
    assert!(harness.query_by_label("Agent Objective").is_some());
    harness.get_by_label("Advanced").click();
    harness.run();
    assert!(
        harness.query_all_by_label("Output Contract").count() >= 2,
        "expected both Output Contract label and rich TextInput"
    );
    assert!(
        harness.query_all_by_label("Guardrails").count() >= 2,
        "expected both Guardrails label and rich TextInput"
    );
}

#[test]
fn sidebar_pr_selection_persists_across_focus_views_filters_and_restart() {
    let tmp = TempDir::new("persist_sidebar_selection");
    let pr1_label = "Mission: Stripe webhook idempotency & replay guard (acme-api-rust, Active)";
    let pr2_label = "Mission: Accessible auth modal & keyboard focus trap (pulse-web-app, Active)";
    let pr2_done_label =
        "Mission: Accessible auth modal & keyboard focus trap (pulse-web-app, Done)";

    let second_id = {
        let mut harness = new_test_harness(&tmp);
        harness.run();

        let second_id = harness.state().data.missions[1].id;

        let count_labels_containing = |h: &Harness<'_, ShipDeckApp>, needle: &str| {
            h.query_all_by_role(egui::accesskit::Role::Label)
                .filter(|n| {
                    n.accesskit_node()
                        .value()
                        .is_some_and(|v| v.contains(needle))
                })
                .count()
        };

        // Initial seeded selection: PR #1 is selected in sidebar and shown in the wizard stepper pill.
        assert_eq!(
            harness
                .get_by_label(pr1_label)
                .accesskit_node()
                .toggled(),
            Some(egui::accesskit::Toggled::True),
            "First PR should initially be selected in the sidebar"
        );
        assert!(
            count_labels_containing(&harness, "Stripe webhook") >= 2,
            "Active PR title should appear in both the sidebar card and the wizard stepper pill"
        );
        assert_eq!(
            count_labels_containing(&harness, "Accessible auth modal"),
            1,
            "Unselected PR title should only appear in the sidebar"
        );
        assert!(harness.query_by_label("To Do").is_none());
        assert!(harness.query_by_label("Sent").is_none());
        assert!(harness.query_by_label("Reviewing").is_none());

        // Select PR #2 in the sidebar -> updates state and persists to settings.
        harness.get_by_label(pr2_label).click();
        harness.run();
        assert_eq!(harness.state().selected_mission_id, Some(second_id));
        assert_eq!(
            harness.state().data.settings.selected_mission_id,
            Some(second_id)
        );
        assert!(
            count_labels_containing(&harness, "Accessible auth modal") >= 2,
            "Newly selected PR title should appear in both sidebar and wizard stepper pill"
        );
        assert_eq!(
            count_labels_containing(&harness, "Stripe webhook"),
            1,
            "Previously selected PR title should no longer appear in the wizard stepper pill"
        );
        assert_eq!(
            harness
                .get_by_label(pr2_label)
                .accesskit_node()
                .toggled(),
            Some(egui::accesskit::Toggled::True),
        );
        assert_eq!(
            harness
                .get_by_label(pr1_label)
                .accesskit_node()
                .toggled(),
            Some(egui::accesskit::Toggled::False),
        );

        // Move focus elsewhere (top bar theme toggle, then wizard template card):
        // PR #2 is no longer focused, yet remains selected in the sidebar.
        harness.get_by_label("Dark").click();
        harness.run();
        let pr2_after_topbar = harness.get_by_label(pr2_label);
        assert!(!pr2_after_topbar.is_focused());
        assert_eq!(
            pr2_after_topbar.accesskit_node().toggled(),
            Some(egui::accesskit::Toggled::True),
            "PR #2 must stay selected in the sidebar when focus moves to the top bar"
        );

        harness
            .get_by_label("Select Template: Deep PR Review Squad")
            .click();
        harness.run();
        let pr2_after_wizard = harness.get_by_label(pr2_label);
        assert!(!pr2_after_wizard.is_focused());
        assert_eq!(
            pr2_after_wizard.accesskit_node().toggled(),
            Some(egui::accesskit::Toggled::True),
            "PR #2 must stay selected in the sidebar when focus moves into the wizard form"
        );

        // Switch to My Repos and My Templates:
        // Only the active sidebar nav button should show as selected (matching the panel),
        // while the remembered PR card is NOT shown as selected until we return to its panel.
        for (nav_label, expected_view) in [
            ("Repos (3)", MainView::Repos),
            ("Templates (6)", MainView::Templates),
        ] {
            harness
                .get_by_role_and_label(egui::accesskit::Role::Button, nav_label)
                .click();
            harness.run();
            assert_eq!(harness.state().main_view, expected_view);
            assert_eq!(
                harness.state().selected_mission_id,
                Some(second_id),
                "Remembered PR id should still persist while viewing {nav_label}"
            );
            assert_eq!(
                harness
                    .get_by_role_and_label(egui::accesskit::Role::Button, nav_label)
                    .accesskit_node()
                    .toggled(),
                Some(egui::accesskit::Toggled::True),
                "{nav_label} should be marked selected"
            );
            assert_eq!(
                harness
                    .get_by_label(pr2_label)
                    .accesskit_node()
                    .toggled(),
                Some(egui::accesskit::Toggled::False),
                "PR card must NOT appear selected in sidebar while viewing {nav_label}"
            );
            assert_eq!(
                harness
                    .get_by_label(pr1_label)
                    .accesskit_node()
                    .toggled(),
                Some(egui::accesskit::Toggled::False),
                "Other PR cards must remain unselected while viewing {nav_label}"
            );
        }

        // Switching sidebar filter to Done while viewing My Templates does NOT pin a
        // hidden-selected PR banner because the PR is not currently displayed in the panel.
        let pinned_label =
            "Current mission (hidden by filter): Accessible auth modal & keyboard focus trap";
        harness.get_by_label("Done 0").click();
        harness.run();
        assert!(
            harness.query_by_label(pinned_label).is_none(),
            "Hidden-PR banner must not appear when a non-PR view is shown in the panel"
        );

        // Returning via "Back" shows PR #2 in the panel again, deselects My Templates,
        // and now pins the hidden-selected PR indicator since filter is Done.
        harness.get_by_label("Back").click();
        harness.run();
        assert_eq!(
            harness.state().main_view,
            MainView::Wizard(WizardStep::Step2Checks)
        );
        assert_eq!(
            harness
                .get_by_role_and_label(egui::accesskit::Role::Button, "Templates (6)")
                .accesskit_node()
                .toggled(),
            Some(egui::accesskit::Toggled::False),
            "My Templates nav button should deselect when returning to the PR wizard"
        );
        let pinned = harness.get_by_label(pinned_label);
        assert_eq!(
            pinned.accesskit_node().toggled(),
            Some(egui::accesskit::Toggled::True),
        );
        pinned.click();
        harness.run();
        assert_eq!(harness.state().sidebar_filter, SidebarFilter::Active);
        assert_eq!(
            harness
                .get_by_label(pr2_label)
                .accesskit_node()
                .toggled(),
            Some(egui::accesskit::Toggled::True),
        );

        // Clicking the PR card directly from My Templates returns to its wizard and selects it again.
        harness
            .get_by_role_and_label(egui::accesskit::Role::Button, "Templates (6)")
            .click();
        harness.run();
        assert_eq!(
            harness
                .get_by_label(pr2_label)
                .accesskit_node()
                .toggled(),
            Some(egui::accesskit::Toggled::False),
        );
        harness.get_by_label(pr2_label).click();
        harness.run();
        assert_eq!(
            harness.state().main_view,
            MainView::Wizard(WizardStep::Step2Checks)
        );
        assert_eq!(
            harness
                .get_by_label(pr2_label)
                .accesskit_node()
                .toggled(),
            Some(egui::accesskit::Toggled::True),
        );
        assert_eq!(
            harness
                .get_by_role_and_label(egui::accesskit::Role::Button, "Templates (6)")
                .accesskit_node()
                .toggled(),
            Some(egui::accesskit::Toggled::False),
        );

        harness.check_accessibility();
        second_id
    };

    // Restart #1: fresh ShipDeckApp restores the persisted selected PR from settings.toml.
    {
        let mut harness = new_test_harness(&tmp);
        harness.run();
        assert_eq!(harness.state().selected_mission_id, Some(second_id));
        assert_eq!(
            harness
                .get_by_label(pr2_label)
                .accesskit_node()
                .toggled(),
            Some(egui::accesskit::Toggled::True),
            "Persisted PR selection must be restored and shown selected after restart"
        );

        // Navigate to Step 3 and mark PR #2 Done -> advances directly to the next active PR (#3).
        let third_id = harness.state().data.missions[2].id;
        harness.get_by_label("3. Prompt").click();
        harness.run();
        let done_label = format!(
            "Mark Done  ({})",
            shipdeck::ui::widgets::shortcut_label("D")
        );
        harness.get_by_label(done_label.as_str()).click();
        harness.run_steps(3);
        assert_eq!(
            harness
                .state()
                .data
                .missions
                .iter()
                .find(|m| m.id == second_id)
                .unwrap()
                .status,
            MissionStatus::Done
        );
        assert_eq!(
            harness.state().selected_mission_id,
            Some(third_id),
            "Marking a PR Done should jump directly to the next active PR"
        );

        // Explicitly select the Done PR from the Done filter so Restart #2 verifies restoring it.
        harness.get_by_label("Done 1").click();
        harness.run();
        harness.get_by_label(pr2_done_label).click();
        harness.run();
        assert_eq!(harness.state().selected_mission_id, Some(second_id));
    }

    // Restart #2: restoring a persisted Done PR automatically selects the Done sidebar filter
    // so the active PR is immediately visible and selected.
    {
        let mut harness = new_test_harness(&tmp);
        harness.run();
        assert_eq!(harness.state().selected_mission_id, Some(second_id));
        assert_eq!(harness.state().sidebar_filter, SidebarFilter::Done);
        assert_eq!(
            harness
                .get_by_label(pr2_done_label)
                .accesskit_node()
                .toggled(),
            Some(egui::accesskit::Toggled::True),
            "Persisted Done PR should be visible and selected on restart"
        );
        harness.check_accessibility();
    }
}

#[test]
fn multi_app_home_launcher_navigation_and_ports_config_flow() {
    let tmp = TempDir::new("multi_app_dashboard");
    let mut harness = new_home_harness(&tmp);
    harness.run();

    // 1. App launches on the Home multi-app tile screen (no SquadDeck sidebar yet).
    assert_eq!(harness.state().active_app, ActiveApp::Home);
    assert!(harness.query_by_role_and_label(egui::accesskit::Role::Label, "ShipDeck").is_some());
    assert!(harness.query_by_role_and_label(egui::accesskit::Role::Label, "Apps").is_some());
    assert!(harness.query_by_label("Open SquadDeck").is_some());
    assert!(harness.query_by_label("AI agent squads & playbooks.").is_some());
    assert!(harness.query_by_label("PR reviews & agent squads.").is_none());
    assert!(harness.query_by_label("Open PortsConfig").is_some());
    assert!(harness.query_by_label("+ New Mission").is_none());

    // Tiles do not overlap horizontally and align cleanly side by side.
    let sd_rect = harness.get_by_label("Open SquadDeck").rect();
    let pc_rect = harness.get_by_label("Open PortsConfig").rect();
    assert!(
        sd_rect.right() <= pc_rect.left(),
        "SquadDeck tile ({sd_rect:?}) and PortsConfig tile ({pc_rect:?}) should sit side by side without overlapping"
    );

    // ArrowRight / ArrowLeft move focus between app tiles.
    harness.get_by_label("Open SquadDeck").focus();
    harness.run();
    harness.key_press(egui::Key::ArrowRight);
    harness.run();
    assert!(harness.get_by_label("Open PortsConfig").is_focused());
    harness.key_press(egui::Key::ArrowLeft);
    harness.run();
    assert!(harness.get_by_label("Open SquadDeck").is_focused());

    // 2. Click PortsConfig tile -> opens PortsConfig in the same window and focuses Port.
    harness.get_by_label("Open PortsConfig").click();
    harness.run();
    assert_eq!(harness.state().active_app, ActiveApp::PortsConfig);
    assert!(harness.query_by_label("Kill Port").is_some());
    assert!(
        harness.get_by_label("Port").is_focused(),
        "Opening PortsConfig should immediately focus the Port input"
    );

    // 3. Invalid port submission displays an inline validation error and returns focus to Port.
    harness.state_mut().ports_state.port_input = "0".to_string();
    harness.run();
    harness.get_by_label("Kill").click();
    harness.run();
    assert!(
        harness
            .query_by_label("Enter a valid port number between 1 and 65535.")
            .is_some()
    );
    assert!(harness.get_by_label("Port").is_focused());

    // 4. Quick-fill chip populates the input and clears validation error.
    harness.get_by_label("Use port 3000").click();
    harness.run();
    assert_eq!(harness.state().ports_state.port_input, "3000");
    assert!(harness.state().ports_state.validation_error.is_none());
    assert!(harness.get_by_label("Port").is_focused());

    // 5. F6 cycles cleanly between MainForm and TopBar even when no sidebar is rendered.
    harness.key_press(egui::Key::F6);
    harness.run();
    assert!(harness.get_by_label("Apps").is_focused());
    harness.key_press(egui::Key::F6);
    harness.run();
    assert!(harness.get_by_label("Port").is_focused());

    // 6. Navigate back to Home via <- Apps, then into SquadDeck via its tile.
    harness.get_by_label("Back to Apps").click();
    harness.run();
    assert_eq!(harness.state().active_app, ActiveApp::Home);
    assert!(harness.get_by_label("Open SquadDeck").is_focused());

    harness.get_by_label("Open SquadDeck").click();
    harness.run();
    assert_eq!(harness.state().active_app, ActiveApp::SquadDeck);
    assert!(harness.query_by_label("+ New Mission").is_some());

    // 7. Top bar switcher lets you jump directly between sub-apps while preserving state.
    harness.get_by_label("Switch to PortsConfig").click();
    harness.run();
    assert_eq!(harness.state().active_app, ActiveApp::PortsConfig);
    assert_eq!(
        harness.state().ports_state.port_input, "3000",
        "PortsConfig input state should persist across sub-app switches"
    );

    // 8. Command palette can jump between apps from anywhere.
    harness
        .ctx
        .input_mut(|i| i.modifiers = egui::Modifiers::COMMAND);
    harness.key_press(egui::Key::K);
    harness.run();
    harness.state_mut().command_palette.query = "Apps".to_string();
    harness.step();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert_eq!(harness.state().active_app, ActiveApp::Home);

    harness.check_accessibility();
}

#[test]
fn step2_per_pr_subagent_customization_persists_across_squad_switches() {
    let tmp = TempDir::new("per_pr_subagent_custom_ui");
    let mut harness = new_test_harness(&tmp);

    // Start a fresh PR review and select a repo -> Step 2 (Deep PR Review Squad selected by default)
    start_normal_pr(&mut harness);
    let mission_id = harness.state().selected_mission_id.expect("new mission");

    harness.get_by_label("Select Repo: acme-api-rust").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step2Checks)
    );

    // Whole-PR instructions stay in Section 3 (no duplicate whole-squad textbox in Section 1)
    assert!(
        harness
            .query_by_label("Template PR-Specific Instructions")
            .is_none()
    );

    let deep_tpl_id = TPL_DEEP_PR_REVIEW;
    let deep_step0_id = harness
        .state()
        .data
        .templates
        .iter()
        .find(|t| t.id == deep_tpl_id)
        .unwrap()
        .steps[0]
        .id;
    let bugfix_tpl_id = TPL_BUGFIX_HUNTER;
    let bugfix_step0_id = harness
        .state()
        .data
        .templates
        .iter()
        .find(|t| t.id == bugfix_tpl_id)
        .unwrap()
        .steps[0]
        .id;

    // 1. Expand subagents for Deep PR Review Squad and customize Diff Cartographer for this mission
    harness
        .get_by_label("Customize for This Mission")
        .click();
    harness.run();
    harness
        .get_by_label("Customize Diff Cartographer for this mission")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Customize Diff Cartographer for this mission")
        .click();
    harness.run();
    harness
        .get_by_label("Mission-Specific Instructions for Diff Cartographer")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Mission-Specific Instructions for Diff Cartographer")
        .click();
    harness.run();
    harness
        .input_mut()
        .events
        .push(egui::Event::Text("Map all billing callers".to_string()));
    harness.run();

    // Stored per-mission on the mission without mutating the shared squad template,
    // and the expanded panel stays compact (no vertical whitespace blowup when Reset button appears)
    {
        let m = harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == mission_id)
            .unwrap();
        assert_eq!(
            m.step_custom_instructions(deep_tpl_id, deep_step0_id),
            Some("Map all billing callers")
        );
        assert!(
            !harness
                .state()
                .data
                .templates
                .iter()
                .find(|t| t.id == deep_tpl_id)
                .unwrap()
                .steps[0]
                .objective
                .contains("Map all billing callers")
        );
        let row0_rect = harness
            .get_by_label("Customize Diff Cartographer for this mission")
            .rect();
        let row1_rect = harness
            .get_by_label("Customize Security & Auth Auditor for this mission")
            .rect();
        let expanded_span = row1_rect.min.y - row0_rect.max.y;
        assert!(
            expanded_span < 260.0,
            "Expanded subagent customization panel should stay compact, got {expanded_span:.1}px"
        );
    }

    // 2. Switch to Bugfix & Regression Hunter on the SAME mission and customize its subagent independently
    harness
        .get_by_label("Select Template: Bugfix & Regression Hunter")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Select Template: Bugfix & Regression Hunter")
        .click();
    harness.run();

    harness
        .get_by_label("Customize Repro & Root Cause Tracer for this mission")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Customize Repro & Root Cause Tracer for this mission")
        .click();
    harness.run();
    harness
        .get_by_label("Mission-Specific Instructions for Repro & Root Cause Tracer")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Mission-Specific Instructions for Repro & Root Cause Tracer")
        .click();
    harness.run();
    harness
        .input_mut()
        .events
        .push(egui::Event::Text("Isolate duplicate charge race".to_string()));
    harness.run();

    // 3. Switch back to Deep PR Review Squad: both squads keep their separate per-PR subagent instructions
    harness
        .get_by_label("Select Template: Deep PR Review Squad")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Select Template: Deep PR Review Squad")
        .click();
    harness.run();

    {
        let m = harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == mission_id)
            .unwrap();
        assert_eq!(
            m.step_custom_instructions(deep_tpl_id, deep_step0_id),
            Some("Map all billing callers")
        );
        assert_eq!(
            m.step_custom_instructions(bugfix_tpl_id, bugfix_step0_id),
            Some("Isolate duplicate charge race")
        );
    }

    // 4. Advance to Step 3 and verify summary badge + compiled prompt
    harness
        .get_by_label("Next: Prompt")
        .scroll_to_me();
    harness.run();
    harness.get_by_label("Next: Prompt").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step3Copy)
    );
    assert!(harness.query_by_label("1 custom").is_some());
    let compiled = harness.state().compiled_selected().expect("compiled");
    let obj_pos = compiled
        .mission_md
        .find("Auto-detect the current branch/diff")
        .expect("diff cartographer generic objective");
    let custom_pos = compiled
        .mission_md
        .find("- **Mission-Specific Instructions:** Map all billing callers")
        .expect("diff cartographer mission-specific instructions");
    assert!(obj_pos < custom_pos);
    assert!(
        !compiled
            .mission_md
            .contains("Isolate duplicate charge race")
    );

    harness.check_accessibility();
}

#[test]
fn per_agent_plain_english_model_and_effort_in_templates_and_pr_copy() {
    let tmp = TempDir::new("agent_model_effort_ui");
    let mut harness = new_test_harness(&tmp);

    // 1. Open My Templates, expand first agent (Codebase Planner), enter plain-English Model Name & Effort
    harness.get_by_label("Templates (6)").click();
    harness.run();
    assert_eq!(harness.state().main_view, MainView::Templates);

    harness
        .get_all_by_label("Edit")
        .next()
        .expect("Edit button on first agent")
        .click();
    harness.run();

    harness.get_by_label("Model").click();
    harness.run();
    harness
        .input_mut()
        .events
        .push(egui::Event::Text("Claude Sonnet 4.6".to_string()));
    harness.run();

    harness.get_by_label("Effort").click();
    harness.run();
    harness
        .input_mut()
        .events
        .push(egui::Event::Text("medium".to_string()));
    harness.run();

    assert_eq!(
        harness.state().data.templates[0].steps[0].model_name,
        "Claude Sonnet 4.6"
    );
    assert_eq!(harness.state().data.templates[0].steps[0].effort, "medium");
    harness.check_accessibility();

    // 2. Duplicating the template preserves per-agent model_name and effort
    harness.get_by_label("Duplicate").click();
    harness.run();
    let dup = harness
        .state()
        .data
        .templates
        .last()
        .expect("duplicated template");
    assert_eq!(dup.steps[0].model_name, "Claude Sonnet 4.6");
    assert_eq!(dup.steps[0].effort, "medium");

    // 3. Reloading from disk confirms template agent persistence
    let reloaded = StorageManager::with_root(&tmp.path)
        .load_or_seed()
        .expect("reload templates")
        .0;
    assert_eq!(
        reloaded.templates[0].steps[0].model_name,
        "Claude Sonnet 4.6"
    );
    assert_eq!(reloaded.templates[0].steps[0].effort, "medium");

    // 4. Open Wizard Step 2 on the PR, expand Customize subagents -> shows inherited template model/effort
    let tpl_id = harness.state().data.templates[0].id;
    let sel_id = harness.state().selected_mission_id.expect("selected mission");
    harness
        .state_mut()
        .data
        .missions
        .iter_mut()
        .find(|m| m.id == sel_id)
        .unwrap()
        .template_id = Some(tpl_id);
    harness.run();

    harness.get_by_label("Back").click();
    harness.run();
    harness.get_by_label("2. Plan").click();
    harness.run();

    harness
        .get_by_label("Customize for This Mission")
        .click();
    harness.run();
    assert!(
        harness
            .query_by_label("· Model: Claude Sonnet 4.6 · Effort: medium")
            .is_some(),
        "expected inherited agent model & effort summary on PR subagent row"
    );

    // 5. Customize Codebase Planner's own mission copy of Model and Effort
    harness
        .get_by_label("Customize Codebase Planner for this mission")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Customize Codebase Planner for this mission")
        .click();
    harness.run();

    // Select-all + replace Model for this PR only
    harness.get_by_label("Model:").scroll_to_me();
    harness.run();
    harness.get_by_label("Model:").click();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    harness
        .input_mut()
        .events
        .push(egui::Event::Text("GPT-5.4".to_string()));
    harness.run();

    // Select-all + replace Effort for this PR only
    harness.get_by_label("Effort:").click();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    harness
        .input_mut()
        .events
        .push(egui::Event::Text("high reasoning".to_string()));
    harness.run();

    // Shared template step stays untouched; PR copy has its own override!
    assert_eq!(
        harness.state().data.templates[0].steps[0].model_name,
        "Claude Sonnet 4.6"
    );
    assert_eq!(harness.state().data.templates[0].steps[0].effort, "medium");
    {
        let step0 = &harness.state().data.templates[0].steps[0];
        let m = harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == sel_id)
            .unwrap();
        assert_eq!(m.effective_step_model_name(tpl_id, step0), Some("GPT-5.4"));
        assert_eq!(
            m.effective_step_effort(tpl_id, step0),
            Some("high reasoning")
        );
    }
    harness.check_accessibility();

    // 6. Compiled prompt reflects PR override + chat orchestrator + ceiling + fallback
    let compiled = harness
        .state()
        .compiled_selected()
        .expect("compiled mission");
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
    assert!(compiled.mission_md.contains("- **Model:** `GPT-5.4`"));
    assert!(compiled.mission_md.contains("- **Effort:** `high reasoning`"));
    assert!(
        compiled
            .mission_md
            .contains("fall back to the harness's default model")
    );
    assert!(
        compiled
            .one_liner
            .contains("Act as the orchestrator using the model selected in this chat")
    );

    // 7. Resetting reverts the mission copy back to the shared template agent's values
    harness
        .get_by_label("Clear mission customization for Codebase Planner")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Clear mission customization for Codebase Planner")
        .click();
    harness.run();
    {
        let step0 = &harness.state().data.templates[0].steps[0];
        let m = harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == sel_id)
            .unwrap();
        assert_eq!(
            m.effective_step_model_name(tpl_id, step0),
            Some("Claude Sonnet 4.6")
        );
        assert_eq!(m.effective_step_effort(tpl_id, step0), Some("medium"));
    }
}

#[test]
fn step2_inline_pr_squads_create_fork_edit_and_delete_without_touching_generic_templates() {
    let tmp = TempDir::new("step2_inline_pr_squads_ui");
    let mut harness = new_test_harness(&tmp);

    let initial_generic_templates = harness.state().data.templates.clone();
    assert_eq!(initial_generic_templates.len(), 6);

    // 1. Start a new PR review and pick a repo -> lands on Step 2
    start_normal_pr(&mut harness);
    let mission_id = harness.state().selected_mission_id.expect("new mission");
    harness.get_by_label("Select Repo: acme-api-rust").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step2Checks)
    );

    // 2. Click "+ New Mission Squad" directly in Step 2 -> creates mission-only squad without touching Templates
    harness.get_by_label("+ New Mission Squad").click();
    harness.run();
    assert_eq!(harness.state().data.templates, initial_generic_templates);
    assert!(harness.query_by_label("Templates (6)").is_some());
    assert!(harness.state().wizard_state.pr_squad_editor_open);
    assert!(harness.query_by_label("Name").is_some());

    // Rename the PR-only squad directly in Step 2
    harness.get_by_label("Name").scroll_to_me();
    harness.run();
    harness.get_by_label("Name").click();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    harness
        .input_mut()
        .events
        .push(egui::Event::Text("Auth Rollout Squad".to_string()));
    harness.run();

    // Add a custom agent directly inside the PR-only squad and configure its name & model
    harness.get_by_label("+ Add Agent").scroll_to_me();
    harness.run();
    harness.get_by_label("+ Add Agent").click();
    harness.run();
    assert!(harness.query_by_label("Agent").is_some());

    harness.get_by_label("Agent").scroll_to_me();
    harness.run();
    harness.get_by_label("Agent").click();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    harness
        .input_mut()
        .events
        .push(egui::Event::Text("Token Scope Auditor".to_string()));
    harness.run();

    harness
        .get_by_label("Model")
        .scroll_to_me();
    harness.run();
    harness.get_by_label("Model").click();
    harness.run();
    harness
        .input_mut()
        .events
        .push(egui::Event::Text("Claude Opus 4.6".to_string()));
    harness.run();

    // Expand optional directive & output contract editor and check accessibility
    harness
        .get_by_label("Directive & Output")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Directive & Output")
        .click();
    harness.run();
    assert!(
        harness
            .query_by_label("Mission Squad Orchestrator Directive")
            .is_some()
    );
    assert!(
        harness
            .query_by_label("Mission Squad Final Output Contract")
            .is_some()
    );
    harness.check_accessibility();

    // 3. Switch to a shared generic template and click "Fork for Mission" -> forks a 2nd mission-only squad
    harness
        .get_by_label("Select Template: Deep PR Review Squad")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Select Template: Deep PR Review Squad")
        .click();
    harness.run();

    harness.get_by_label("Fork for Mission").scroll_to_me();
    harness.run();
    harness.get_by_label("Fork for Mission").click();
    harness.run();

    {
        let m = harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == mission_id)
            .unwrap();
        assert_eq!(m.local_templates.len(), 2);
        assert_eq!(m.local_templates[0].name, "Auth Rollout Squad");
        assert_eq!(m.local_templates[0].steps[0].name, "Token Scope Auditor");
        assert_eq!(m.local_templates[0].steps[0].model_name, "Claude Opus 4.6");
        assert_eq!(
            m.local_templates[1].name,
            "Deep PR Review Squad (Mission Copy)"
        );
        assert_eq!(m.template_id, Some(m.local_templates[1].id));
    }
    assert_eq!(
        harness.state().data.templates,
        initial_generic_templates,
        "Generic templates must remain completely untouched"
    );

    // 4. Switch back to "Auth Rollout Squad" and verify Step 3 + compiled output
    harness
        .get_by_label("Select Mission Squad: Auth Rollout Squad")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Select Mission Squad: Auth Rollout Squad")
        .click();
    harness.run();

    harness
        .get_by_label("Next: Prompt")
        .scroll_to_me();
    harness.run();
    harness.get_by_label("Next: Prompt").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step3Copy)
    );
    assert!(harness.query_by_label("Mission-Only").is_some());
    let compiled = harness
        .state()
        .compiled_selected()
        .expect("compiled PR-local squad");
    assert!(compiled.mission_md.contains("Auth Rollout Squad"));
    assert!(compiled.mission_md.contains("Token Scope Auditor"));
    assert!(compiled.mission_md.contains("`Claude Opus 4.6`"));
    harness.check_accessibility();

    // 5. Return to Step 2 and verify auto-forking from "Customize subagents for this mission" via "+ Custom"
    harness.get_by_label("2. Plan").click();
    harness.run();
    harness
        .get_by_label("Select Template: Bugfix & Regression Hunter")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Select Template: Bugfix & Regression Hunter")
        .click();
    harness.run();
    harness
        .get_by_label("Customize for This Mission")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Customize for This Mission")
        .click();
    harness.run();
    harness.get_by_label("+ Add Agent").scroll_to_me();
    harness.run();
    harness.get_by_label("+ Add Agent").click();
    harness.run();

    {
        let m = harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == mission_id)
            .unwrap();
        assert_eq!(m.local_templates.len(), 3);
        let auto_forked = &m.local_templates[2];
        assert_eq!(auto_forked.name, "Bugfix & Regression Hunter (Mission Copy)");
        let bugfix_base_steps = initial_generic_templates
            .iter()
            .find(|t| t.id == TPL_BUGFIX_HUNTER)
            .unwrap()
            .steps
            .len();
        assert_eq!(auto_forked.steps.len(), bugfix_base_steps + 1);
        assert_eq!(auto_forked.steps.last().unwrap().name, "");
    }

    // 6. Delete the auto-forked mission-only squad via guarded Delete Mission Squad -> Delete
    harness.get_by_label("Delete Mission Squad").scroll_to_me();
    harness.run();
    harness.get_by_label("Delete Mission Squad").click();
    harness.run();
    harness.get_by_label("Delete").scroll_to_me();
    harness.run();
    harness.get_by_label("Delete").click();
    harness.run();

    {
        let m = harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == mission_id)
            .unwrap();
        assert_eq!(m.local_templates.len(), 2);
    }
    assert_eq!(harness.state().data.templates, initial_generic_templates);
    harness.check_accessibility();
}

#[test]
fn sidebar_pr_rename_updates_card_stepper_pill_and_persists() {
    let tmp = TempDir::new("sidebar_pr_rename");
    let new_mission_id = {
        let mut harness = new_test_harness(&tmp);
        harness.run();

        start_normal_pr(&mut harness);
        let new_id = harness.state().selected_mission_id.expect("new mission");

        // Open inline mission rename from the sidebar mission actions menu
        harness
            .get_by_label("Mission actions: New Mission")
            .click();
        harness.run();
        harness.get_by_label("Rename").click();
        harness.run();
        assert_eq!(harness.state().left_rail_state.renaming_mission_id, Some(new_id));
        assert!(
            harness.get_by_label("Mission name").is_focused(),
            "Opening sidebar mission rename should focus the Mission name input"
        );

        // Escape cancels without changing the title
        harness.state_mut().left_rail_state.rename_buf = "Aborted Name".to_string();
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert_eq!(harness.state().left_rail_state.renaming_mission_id, None);
        assert_eq!(
            harness
                .state()
                .data
                .missions
                .iter()
                .find(|m| m.id == new_id)
                .unwrap()
                .title,
            ""
        );

        // Re-open via menu, enter a real name, and save
        harness
            .get_by_label("Mission actions: New Mission")
            .click();
        harness.run();
        harness.get_by_label("Rename").click();
        harness.run();
        harness.state_mut().left_rail_state.rename_buf =
            "Payments Webhook Idempotency".to_string();
        harness.run();
        harness.get_by_label("Save mission name").click();
        harness.run();

        assert_eq!(harness.state().left_rail_state.renaming_mission_id, None);
        let m = harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == new_id)
            .unwrap();
        assert_eq!(m.title, "Payments Webhook Idempotency");
        assert!(
            harness
                .query_by_label(
                    "Mission: Payments Webhook Idempotency (No repo, Active)"
                )
                .is_some(),
            "Sidebar card label should reflect the renamed mission"
        );
        let compiled = harness.state().compiled_selected().expect("compiled");
        assert!(
            compiled
                .mission_md
                .contains("# SquadDeck Mission: Payments Webhook Idempotency")
        );

        harness.check_accessibility();
        new_id
    };

    // Reload from disk and verify the custom PR name persisted
    let mut reloaded = new_test_harness(&tmp);
    reloaded.run();
    let persisted = reloaded
        .state()
        .data
        .missions
        .iter()
        .find(|m| m.id == new_mission_id)
        .expect("persisted mission");
    assert_eq!(persisted.title, "Payments Webhook Idempotency");
    reloaded.check_accessibility();
}

#[test]
fn step2_extra_checks_edit_reorder_and_confirm_delete_modal() {
    let tmp = TempDir::new("step2_checks_edit_reorder_delete");
    let mut harness = new_test_harness(&tmp);

    start_normal_pr(&mut harness);
    harness.get_by_label("Select Repo: acme-api-rust").click();
    harness.run();

    let mission_id = harness.state().selected_mission_id.expect("mission id");

    // Submit 3 PR-specific checks
    for text in ["First check", "Second check", "Third check"] {
        harness.state_mut().wizard_state.new_extra_check = text.to_string();
        harness.run();
        harness.get_by_label("Add").scroll_to_me();
        harness.run();
        harness.get_by_label("Add").click();
        harness.run();
    }

    let get_checks = |h: &Harness<'_, ShipDeckApp>| {
        h.state()
            .data
            .missions
            .iter()
            .find(|m| m.id == mission_id)
            .unwrap()
            .extra_checks
            .clone()
    };
    assert_eq!(
        get_checks(&harness),
        vec!["First check", "Second check", "Third check"]
    );

    // Reorder: Move item 3 up -> [First, Third, Second], then Move item 1 down -> [Third, First, Second]
    harness.get_by_label("Move item 3 up").scroll_to_me();
    harness.run();
    harness.get_by_label("Move item 3 up").click();
    harness.run();
    assert_eq!(
        get_checks(&harness),
        vec!["First check", "Third check", "Second check"]
    );

    harness.get_by_label("Move item 1 down").scroll_to_me();
    harness.run();
    harness.get_by_label("Move item 1 down").click();
    harness.run();
    assert_eq!(
        get_checks(&harness),
        vec!["Third check", "First check", "Second check"]
    );

    // Edit item 2: cancel via Escape first, then save real edit
    harness.get_by_label("Edit item 2").scroll_to_me();
    harness.run();
    harness.get_by_label("Edit item 2").click();
    harness.run();
    assert_eq!(harness.state().wizard_state.editing_extra_check_idx, Some(1));
    assert_eq!(
        harness.state().wizard_state.editing_extra_check_buf,
        "First check"
    );

    harness.state_mut().wizard_state.editing_extra_check_buf = "Should not save".to_string();
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert_eq!(harness.state().wizard_state.editing_extra_check_idx, None);
    assert_eq!(get_checks(&harness)[1], "First check");

    harness.get_by_label("Edit item 2").click();
    harness.run();
    harness.state_mut().wizard_state.editing_extra_check_buf =
        "**Updated first check** with `proof`".to_string();
    harness.run();
    harness.get_by_label("Save item edit").scroll_to_me();
    harness.run();
    harness.get_by_label("Save item edit").click();
    harness.run();
    assert_eq!(harness.state().wizard_state.editing_extra_check_idx, None);
    assert_eq!(
        get_checks(&harness),
        vec![
            "Third check",
            "**Updated first check** with `proof`",
            "Second check"
        ]
    );

    // Verify compiled prompt reflects updated order and edited text
    let compiled = harness.state().compiled_selected().expect("compiled");
    let pos_third = compiled.mission_md.find("Third check").unwrap();
    let pos_updated = compiled
        .mission_md
        .find("**Updated first check** with `proof`")
        .unwrap();
    let pos_second = compiled.mission_md.find("Second check").unwrap();
    assert!(pos_third < pos_updated && pos_updated < pos_second);

    // Delete item 1 -> opens confirmation modal; Cancel keeps it; Delete removes it
    harness.get_by_label("Remove item 1").scroll_to_me();
    harness.run();
    harness.get_by_label("Remove item 1").click();
    harness.run();
    assert!(
        harness.state().confirm_modal.is_open(),
        "Deleting an item must open the confirmation modal"
    );
    assert_eq!(get_checks(&harness).len(), 3);
    assert!(harness.get_by_label("Cancel").is_focused());

    harness.get_by_label("Cancel").click();
    harness.run();
    assert!(!harness.state().confirm_modal.is_open());
    assert_eq!(get_checks(&harness).len(), 3);

    harness.get_by_label("Remove item 1").click();
    harness.run();
    assert!(harness.state().confirm_modal.is_open());
    harness.get_by_label("Delete").click();
    harness.run();
    assert!(!harness.state().confirm_modal.is_open());
    assert_eq!(
        get_checks(&harness),
        vec!["**Updated first check** with `proof`", "Second check"]
    );

    harness.check_accessibility();
}

#[test]
fn confirm_delete_modal_guards_sidebar_pr_and_repo_and_template_items() {
    let tmp = TempDir::new("confirm_delete_everywhere");
    let mut harness = new_test_harness(&tmp);
    harness.run();

    // 1. Sidebar PR delete (inside 3-dots PR actions menu) opens confirmation modal
    let initial_missions = harness.state().data.missions.len();
    assert_eq!(initial_missions, 3);
    let pr_actions_label = "Mission actions: Stripe webhook idempotency & replay guard";
    assert!(
        harness
            .query_by_label("Delete PR: Stripe webhook idempotency & replay guard")
            .is_none(),
        "Inline X delete button should no longer sit directly on the PR card"
    );
    harness.get_by_label(pr_actions_label).click();
    harness.run();
    harness
        .get_by_role_and_label(egui::accesskit::Role::MenuItem, "Delete")
        .click();
    harness.run();
    assert!(harness.state().confirm_modal.is_open());
    assert_eq!(
        harness.state().data.missions.len(),
        initial_missions,
        "PR must not be deleted until user confirms in modal"
    );
    assert!(harness.get_by_label("Cancel").is_focused());

    harness.get_by_label("Cancel").click();
    harness.run();
    assert!(!harness.state().confirm_modal.is_open());
    assert_eq!(harness.state().data.missions.len(), initial_missions);
    assert!(
        harness.get_by_label(pr_actions_label).is_focused(),
        "Cancelling PR delete modal should restore focus to the PR actions menu trigger"
    );

    harness.get_by_label(pr_actions_label).click();
    harness.run();
    harness
        .get_by_role_and_label(egui::accesskit::Role::MenuItem, "Delete")
        .click();
    harness.run();
    harness.get_by_label("Delete").click();
    harness.run();
    assert!(!harness.state().confirm_modal.is_open());
    assert_eq!(harness.state().data.missions.len(), initial_missions - 1);

    // 2. My Repos: edit, reorder, and confirmation-modal delete for tags, sensitive paths, and custom vars
    harness.get_by_label("Repos (3)").click();
    harness.run();
    harness
        .get_by_label("Advanced & AGENTS.md")
        .click();
    harness.run();

    let repo_id = harness
        .state()
        .repos_state
        .selected_repo_id
        .expect("selected repo");

    // Tech stack tags: reorder & edit & guarded delete
    let initial_tags = harness.state().data.repos[0].tech_stack.clone();
    assert!(initial_tags.len() >= 2);
    let first_tag = initial_tags[0].clone();
    let second_tag = initial_tags[1].clone();

    let move_right_label = format!("Move tag {first_tag} right");
    harness.get_by_label(&move_right_label).scroll_to_me();
    harness.run();
    harness.get_by_label(&move_right_label).click();
    harness.run();
    assert_eq!(harness.state().data.repos[0].tech_stack[0], second_tag);
    assert_eq!(harness.state().data.repos[0].tech_stack[1], first_tag);

    let edit_tag_label = format!("Edit tag {first_tag}");
    harness.get_by_label(&edit_tag_label).click();
    harness.run();
    harness.state_mut().repos_state.editing_tag_buf = "Rust 2024".to_string();
    harness.run();
    harness.get_by_label("Save tag").click();
    harness.run();
    assert_eq!(harness.state().data.repos[0].tech_stack[1], "Rust 2024");

    let remove_tag_label = "Remove tag Rust 2024";
    harness.get_by_label(remove_tag_label).click();
    harness.run();
    assert!(harness.state().confirm_modal.is_open());
    assert!(
        harness.state().data.repos[0]
            .tech_stack
            .contains(&"Rust 2024".to_string())
    );
    harness.get_by_label("Delete").click();
    harness.run();
    assert!(
        !harness.state().data.repos[0]
            .tech_stack
            .contains(&"Rust 2024".to_string())
    );

    // Sensitive paths: add, reorder, edit, and guarded delete
    {
        let r = harness
            .state_mut()
            .data
            .repos
            .iter_mut()
            .find(|r| r.id == repo_id)
            .unwrap();
        r.sensitive_paths = vec!["src/auth/".to_string(), "src/billing/".to_string()];
    }
    harness.run();

    harness.get_by_label("Move sensitive path 2 up").scroll_to_me();
    harness.run();
    harness.get_by_label("Move sensitive path 2 up").click();
    harness.run();
    assert_eq!(
        harness.state().data.repos[0].sensitive_paths,
        vec!["src/billing/", "src/auth/"]
    );

    harness
        .get_by_label("Edit sensitive path src/billing/")
        .click();
    harness.run();
    harness.state_mut().repos_state.editing_path_buf = "crates/billing/".to_string();
    harness.run();
    harness.get_by_label("Save sensitive path").click();
    harness.run();
    assert_eq!(
        harness.state().data.repos[0].sensitive_paths,
        vec!["crates/billing/", "src/auth/"]
    );

    harness
        .get_by_label("Remove sensitive path crates/billing/")
        .click();
    harness.run();
    assert!(harness.state().confirm_modal.is_open());
    assert_eq!(harness.state().data.repos[0].sensitive_paths.len(), 2);
    harness.get_by_label("Delete").click();
    harness.run();
    assert_eq!(
        harness.state().data.repos[0].sensitive_paths,
        vec!["src/auth/"]
    );

    // Custom vars: reorder, edit, and guarded delete
    {
        let r = harness
            .state_mut()
            .data
            .repos
            .iter_mut()
            .find(|r| r.id == repo_id)
            .unwrap();
        r.custom_vars = vec![
            shipdeck::model::RepoVar {
                key: "API".to_string(),
                value: "v1".to_string(),
            },
            shipdeck::model::RepoVar {
                key: "ENV".to_string(),
                value: "prod".to_string(),
            },
        ];
    }
    harness.run();

    harness.get_by_label("Move variable ENV up").scroll_to_me();
    harness.run();
    harness.get_by_label("Move variable ENV up").click();
    harness.run();
    assert_eq!(harness.state().data.repos[0].custom_vars[0].key, "ENV");
    assert_eq!(harness.state().data.repos[0].custom_vars[1].key, "API");

    harness.get_by_label("Edit variable ENV").click();
    harness.run();
    harness.state_mut().repos_state.editing_var_value = "staging".to_string();
    harness.run();
    harness.get_by_label("Save variable").click();
    harness.run();
    assert_eq!(
        harness.state().data.repos[0].custom_vars[0].value,
        "staging"
    );

    harness.get_by_label("Remove variable ENV").click();
    harness.run();
    assert!(harness.state().confirm_modal.is_open());
    assert_eq!(harness.state().data.repos[0].custom_vars.len(), 2);
    harness.get_by_label("Delete").click();
    harness.run();
    assert_eq!(harness.state().data.repos[0].custom_vars.len(), 1);
    assert_eq!(harness.state().data.repos[0].custom_vars[0].key, "API");

    // 3. My Templates: Delete Agent opens confirmation modal
    harness.get_by_label("Templates (6)").click();
    harness.run();
    let initial_steps = harness.state().data.templates[0].steps.len();
    assert!(initial_steps >= 2);

    harness
        .get_all_by_label("Edit")
        .next()
        .expect("first agent Edit")
        .click();
    harness.run();
    harness
        .get_by_label("Advanced")
        .scroll_to_me();
    harness.run();
    harness.get_by_label("Advanced").click();
    harness.run();
    harness.get_by_label("Delete Agent").scroll_to_me();
    harness.run();
    harness.get_by_label("Delete Agent").click();
    harness.run();
    assert!(harness.state().confirm_modal.is_open());
    assert_eq!(harness.state().data.templates[0].steps.len(), initial_steps);

    harness.get_by_label("Cancel").click();
    harness.run();
    assert!(!harness.state().confirm_modal.is_open());
    assert_eq!(harness.state().data.templates[0].steps.len(), initial_steps);

    harness.get_by_label("Delete Agent").click();
    harness.run();
    harness.get_by_label("Delete").click();
    harness.run();
    assert!(!harness.state().confirm_modal.is_open());
    assert_eq!(
        harness.state().data.templates[0].steps.len(),
        initial_steps - 1
    );

    harness.check_accessibility();
}

#[test]
fn fast_mode_pr_end_to_end_direct_forms_without_saved_repos_or_templates() {
    let tmp = TempDir::new("fast_mode_e2e_ui");
    let fast_mission_id = {
        let mut harness = new_test_harness(&tmp);
        harness.run();

        let baseline_repos = harness.state().data.repos.clone();
        let baseline_templates = harness.state().data.templates.clone();

        // 1. Create a Fast Mode PR via the confirmation modal
        start_fast_pr(&mut harness);
        let mission_id = harness.state().selected_mission_id.expect("fast mission");
        assert_eq!(
            harness.state().main_view,
            MainView::Wizard(WizardStep::Step1Repo)
        );
        {
            let m = harness
                .state()
                .data
                .missions
                .iter()
                .find(|m| m.id == mission_id)
                .unwrap();
            assert_eq!(m.mode, MissionMode::Fast);
            assert!(m.repo_id.is_none());
        }

        // Step 1 shows direct inline repo/context form — zero saved repo cards!
        assert!(harness.query_by_label("Select Repo: acme-api-rust").is_none());
        assert!(harness.query_by_label("+ Add Repo").is_none());
        assert!(
            harness.get_by_label("Repo").is_focused(),
            "Fast Mode Step 1 should immediately focus Repo Name for direct typing"
        );

        harness.event(egui::Event::Text("checkout-service".to_string()));
        harness.run();

        harness.get_by_label("Mission Title").click();
        harness.run();
        harness.event(egui::Event::Text("Idempotent Checkout Retry".to_string()));
        harness.run();

        harness.get_by_label("+ Run tests").click();
        harness.run();
        harness.check_accessibility();

        // Saved My Repos remains completely untouched
        assert_eq!(harness.state().data.repos, baseline_repos);

        // 2. Step 2: direct requirements & agents forms — zero saved templates, chips, or preset menus!
        harness.get_by_label("Next: Plan").scroll_to_me();
        harness.run();
        harness.get_by_label("Next: Plan").click();
        harness.run();
        assert_eq!(
            harness.state().main_view,
            MainView::Wizard(WizardStep::Step2Checks)
        );
        assert!(
            harness
                .query_by_label("Select Template: Deep PR Review Squad")
                .is_none()
        );
        assert!(harness.query_by_label("+ Security Scan").is_none());
        assert!(harness.query_by_label("+ Preset v").is_none());
        assert!(harness.query_by_label("+ Saved Agent").is_none());
        assert!(
            harness.get_by_label("Add Requirement or Check").is_focused(),
            "Fast Mode Step 2 should immediately focus the requirements input"
        );

        // Write requirements directly
        harness.event(egui::Event::Text(
            "Verify idempotency key check happens before payment charge".to_string(),
        ));
        harness.run();
        harness.key_press(egui::Key::Enter);
        harness.run();

        harness.state_mut().wizard_state.new_extra_check =
            "Confirm retry backoff caps at 30 seconds".to_string();
        harness.run();
        harness.get_by_label("Add").click();
        harness.run();

        // Add a custom agent directly inside Fast Mode Step 2 (blank starter fields, zero boilerplate)
        harness.get_by_label("+ Add Agent").scroll_to_me();
        harness.run();
        harness.get_by_label("+ Add Agent").click();
        harness.run();
        assert!(
            harness.get_by_label("Agent").is_focused(),
            "Clicking + Add Agent should immediately focus Agent"
        );

        harness.event(egui::Event::Text("Payment Guard".to_string()));
        harness.run();

        harness.get_by_label("Role").click();
        harness.run();
        harness.event(egui::Event::Text("Idempotency".to_string()));
        harness.run();

        harness
            .get_by_label("Model")
            .scroll_to_me();
        harness.run();
        harness.get_by_label("Model").click();
        harness.run();
        harness.event(egui::Event::Text("Claude Sonnet 4.6".to_string()));
        harness.run();

        harness.get_by_label("Effort").click();
        harness.run();
        harness.event(egui::Event::Text("high".to_string()));
        harness.run();

        harness.get_by_label("Agent Objective").scroll_to_me();
        harness.run();
        harness.get_by_label("Agent Objective").click();
        harness.run();
        harness.event(egui::Event::Text(
            "Audit every retry path for duplicate payment side effects.".to_string(),
        ));
        harness.run();

        // Saved My Templates and My Repos remain completely untouched
        assert_eq!(harness.state().data.repos, baseline_repos);
        assert_eq!(harness.state().data.templates, baseline_templates);
        harness.check_accessibility();

        // 3. Step 3: Copy & Send renders Fast Mode badges & self-contained compiled prompt
        harness
            .get_by_label("Next: Prompt")
            .scroll_to_me();
        harness.run();
        harness.get_by_label("Next: Prompt").click();
        harness.run();
        assert_eq!(
            harness.state().main_view,
            MainView::Wizard(WizardStep::Step3Copy)
        );
        assert!(harness.query_by_label("Fast").is_some());
        assert!(harness.query_by_label("1 agent").is_some());
        assert!(harness.query_by_label("2 requirements").is_some());
        assert!(harness.query_by_label("No template").is_none());
        assert!(harness.query_by_label("No repo").is_none());

        let compiled = harness
            .state()
            .compiled_selected()
            .expect("compiled fast mode mission");
        assert!(
            compiled
                .mission_md
                .contains("# SquadDeck Mission: Idempotent Checkout Retry")
        );
        assert!(
            compiled
                .mission_md
                .contains("## Repository Context: `checkout-service`")
        );
        assert!(compiled.mission_md.contains("Run tests"));
        assert!(
            compiled
                .mission_md
                .contains("Verify idempotency key check happens before payment charge")
        );
        assert!(
            compiled
                .mission_md
                .contains("Confirm retry backoff caps at 30 seconds")
        );
        assert!(compiled.mission_md.contains("Payment Guard"));
        assert!(compiled.mission_md.contains("`Claude Sonnet 4.6`"));
        assert!(compiled.mission_md.contains("`high`"));
        assert!(
            compiled
                .mission_md
                .contains("Audit every retry path for duplicate payment side effects.")
        );
        assert!(!compiled.mission_md.contains("acme-api-rust"));
        assert!(!compiled.mission_md.contains("Deep PR Review Squad"));
        assert!(!compiled.mission_md.contains("{{"));

        // Sidebar card shows the Fast Mode mission cleanly
        assert!(
            harness
                .query_by_label("Mission: Idempotent Checkout Retry (checkout-service, Active)")
                .is_some()
        );
        harness.check_accessibility();
        mission_id
    };

    // 4. Reload from disk and verify full Fast Mode persistence
    let mut reloaded = new_test_harness(&tmp);
    reloaded.run();
    assert_eq!(reloaded.state().selected_mission_id, Some(fast_mission_id));
    assert_eq!(
        reloaded.state().main_view,
        MainView::Wizard(WizardStep::Step2Checks)
    );
    let persisted = reloaded
        .state()
        .data
        .missions
        .iter()
        .find(|m| m.id == fast_mission_id)
        .expect("persisted fast mission");
    assert_eq!(persisted.mode, MissionMode::Fast);
    assert!(persisted.repo_id.is_none());
    assert_eq!(persisted.title, "Idempotent Checkout Retry");
    assert_eq!(
        persisted.inline_repo.as_ref().map(|r| r.name.as_str()),
        Some("checkout-service")
    );
    assert_eq!(persisted.extra_checks.len(), 2);
    assert_eq!(persisted.local_templates.len(), 1);
    assert_eq!(persisted.local_templates[0].steps[0].name, "Payment Guard");
    reloaded.check_accessibility();
}

#[test]
fn pr_actions_menu_accessibility_keyboard_nav_and_duplicate_normal_and_fast_prs() {
    let tmp = TempDir::new("pr_actions_menu_duplicate_ui");
    let (dup_normal_id, dup_fast_id) = {
        let mut harness = new_test_harness(&tmp);
        harness.run();

        let baseline_repos = harness.state().data.repos.clone();
        let baseline_templates = harness.state().data.templates.clone();

        // 1. Create a Normal Mode PR, customize it, and mark it Done (with a report)
        start_normal_pr(&mut harness);
        let normal_orig_id = harness.state().selected_mission_id.expect("normal pr");
        harness.get_by_label("Select Repo: acme-api-rust").click();
        harness.run();
        harness.get_by_label("+ Security Scan").click();
        harness.run();
        {
            let m = harness
                .state_mut()
                .data
                .missions
                .iter_mut()
                .find(|m| m.id == normal_orig_id)
                .unwrap();
            m.title = "Billing Retry Lock".to_string();
            m.extra_checks
                .push("Verify single-flight lock on retry".to_string());
            m.status = MissionStatus::Done;
            m.dispatched_at = Some(jiff::Timestamp::now());
            m.completed_at = Some(jiff::Timestamp::now());
            m.reports.push(shipdeck::model::AgentReport {
                id: uuid::Uuid::new_v4(),
                created_at: jiff::Timestamp::now(),
                agent: "Verifier".to_string(),
                verdict: shipdeck::model::ReportVerdict::Approve,
                summary: "Verified".to_string(),
                findings: Vec::new(),
            });
        }
        harness.state_mut().sidebar_filter = SidebarFilter::Done;
        harness.run();

        // 2. Verify accessible PR actions menu button & WAI-ARIA keyboard navigation
        // Focus the trigger button via Tab after clicking the PR card
        harness
            .get_by_label("Mission: Billing Retry Lock (acme-api-rust, Done)")
            .click();
        harness.run();
        harness.key_press(egui::Key::Tab);
        harness.run();

        let trigger = harness.get_by_label("Mission actions: Billing Retry Lock");
        assert!(trigger.is_focused(), "Tab from selected mission card should focus mission actions menu trigger");
        assert_eq!(
            trigger.accesskit_node().data().is_expanded(),
            Some(false),
            "Closed mission actions trigger should expose expanded=false"
        );
        assert_eq!(
            trigger.accesskit_node().has_popup(),
            Some(egui::accesskit::HasPopup::Menu),
            "Mission actions trigger should expose has_popup=Menu"
        );
        harness.check_accessibility();

        // ArrowDown opens the menu and focuses first MenuItem ("Reopen" on a Done mission)
        harness.key_press(egui::Key::ArrowDown);
        harness.run();
        assert!(harness.state().left_rail_state.is_menu_open());
        assert_eq!(
            harness
                .get_by_label("Mission actions: Billing Retry Lock")
                .accesskit_node()
                .data()
                .is_expanded(),
            Some(true),
            "Open mission actions trigger should expose expanded=true"
        );
        assert!(
            harness
                .get_by_role_and_label(egui::accesskit::Role::MenuItem, "Reopen")
                .is_focused(),
            "ArrowDown on Done mission actions trigger should focus Reopen"
        );
        harness.check_accessibility();

        // ArrowDown cycles Reopen -> New Pass -> Rename -> Duplicate -> Delete -> Reopen
        harness.key_press(egui::Key::ArrowDown);
        harness.run();
        assert!(
            harness
                .get_by_role_and_label(egui::accesskit::Role::MenuItem, "New Pass")
                .is_focused(),
            "ArrowDown inside menu should focus New Pass"
        );
        harness.key_press(egui::Key::ArrowDown);
        harness.run();
        assert!(
            harness
                .get_by_role_and_label(egui::accesskit::Role::MenuItem, "Rename")
                .is_focused(),
            "ArrowDown inside menu should focus Rename"
        );
        harness.key_press(egui::Key::ArrowDown);
        harness.run();
        assert!(
            harness
                .get_by_role_and_label(egui::accesskit::Role::MenuItem, "Duplicate")
                .is_focused(),
            "ArrowDown inside menu should focus Duplicate"
        );
        harness.key_press(egui::Key::ArrowDown);
        harness.run();
        assert!(
            harness
                .get_by_role_and_label(egui::accesskit::Role::MenuItem, "Delete")
                .is_focused(),
            "ArrowDown inside menu should focus Delete"
        );
        harness.check_accessibility();
        harness.key_press(egui::Key::ArrowDown);
        harness.run();
        assert!(
            harness
                .get_by_role_and_label(egui::accesskit::Role::MenuItem, "Reopen")
                .is_focused(),
            "ArrowDown from Delete should wrap to Reopen"
        );

        // Escape closes menu and restores focus to the trigger button
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert!(!harness.state().left_rail_state.is_menu_open());
        assert!(
            harness
                .get_by_label("Mission actions: Billing Retry Lock")
                .is_focused(),
            "Escape from mission actions menu should restore focus to the menu trigger"
        );

        // 3. Open menu with ArrowUp (focuses last item: Delete), move up to Duplicate, and activate via Enter
        harness.key_press(egui::Key::ArrowUp);
        harness.run();
        assert!(
            harness
                .get_by_role_and_label(egui::accesskit::Role::MenuItem, "Delete")
                .is_focused(),
            "ArrowUp on PR actions trigger should open menu with focus on Delete"
        );
        harness.key_press(egui::Key::ArrowUp);
        harness.run();
        assert!(
            harness
                .get_by_role_and_label(egui::accesskit::Role::MenuItem, "Duplicate")
                .is_focused(),
            "ArrowUp from Delete should focus Duplicate"
        );
        harness.key_press(egui::Key::Enter);
        harness.run();

        assert!(!harness.state().left_rail_state.is_menu_open());
        let dup_n_id = harness.state().selected_mission_id.expect("duplicated normal pr");
        assert_ne!(dup_n_id, normal_orig_id);
        assert_eq!(
            harness.state().sidebar_filter,
            SidebarFilter::Active,
            "Duplicating a Done PR should switch sidebar filter to Active so the new To Do PR is visible"
        );
        {
            let dup = harness
                .state()
                .data
                .missions
                .iter()
                .find(|m| m.id == dup_n_id)
                .unwrap();
            assert_eq!(dup.title, "Billing Retry Lock (Copy)");
            assert_eq!(dup.mode, MissionMode::Normal);
            assert_eq!(dup.status, MissionStatus::Queued);
            assert!(dup.dispatched_at.is_none());
            assert!(dup.completed_at.is_none());
            assert!(dup.reports.is_empty());
            assert_eq!(dup.extra_checks, vec!["Verify single-flight lock on retry"]);
            assert!(dup.active_chip_ids.contains(&"security-scan".to_string()));
        }
        harness.check_accessibility();

        // 4. Create a Dispatched Fast Mode PR and duplicate it via the menu
        start_fast_pr(&mut harness);
        let fast_orig_id = harness.state().selected_mission_id.expect("fast pr");
        {
            let m = harness
                .state_mut()
                .data
                .missions
                .iter_mut()
                .find(|m| m.id == fast_orig_id)
                .unwrap();
            m.title = "Fast Auth Hotfix".to_string();
            m.status = MissionStatus::Dispatched;
            m.dispatched_at = Some(jiff::Timestamp::now());
            let r = m.ensure_inline_repo_mut();
            r.name = "auth-edge".to_string();
            r.verification_notes = "Run cargo test -p auth-edge".to_string();
            m.extra_checks.push("Check JWT expiry skew".to_string());
        }
        harness.run();

        harness
            .get_by_label("Mission actions: Fast Auth Hotfix")
            .click();
        harness.run();
        harness
            .get_by_role_and_label(egui::accesskit::Role::MenuItem, "Duplicate")
            .click();
        harness.run();

        let dup_f_id = harness.state().selected_mission_id.expect("duplicated fast pr");
        assert_ne!(dup_f_id, fast_orig_id);
        {
            let dup = harness
                .state()
                .data
                .missions
                .iter()
                .find(|m| m.id == dup_f_id)
                .unwrap();
            assert_eq!(dup.title, "Fast Auth Hotfix (Copy)");
            assert_eq!(dup.mode, MissionMode::Fast);
            assert_eq!(dup.status, MissionStatus::Queued);
            assert!(dup.dispatched_at.is_none());
            assert!(dup.reports.is_empty());
            assert_eq!(
                dup.inline_repo.as_ref().map(|r| r.name.as_str()),
                Some("auth-edge")
            );
            assert_eq!(dup.extra_checks, vec!["Check JWT expiry skew"]);
        }

        // Neither My Repos nor My Templates were mutated
        assert_eq!(harness.state().data.repos, baseline_repos);
        assert_eq!(harness.state().data.templates, baseline_templates);
        harness.check_accessibility();

        (dup_n_id, dup_f_id)
    };

    // 5. Reload from disk and verify both duplicated PRs persisted cleanly
    let mut reloaded = new_test_harness(&tmp);
    reloaded.run();
    let p_norm = reloaded
        .state()
        .data
        .missions
        .iter()
        .find(|m| m.id == dup_normal_id)
        .expect("persisted normal duplicate");
    assert_eq!(p_norm.title, "Billing Retry Lock (Copy)");
    assert_eq!(p_norm.status, MissionStatus::Queued);

    let p_fast = reloaded
        .state()
        .data
        .missions
        .iter()
        .find(|m| m.id == dup_fast_id)
        .expect("persisted fast duplicate");
    assert_eq!(p_fast.title, "Fast Auth Hotfix (Copy)");
    assert_eq!(p_fast.mode, MissionMode::Fast);
    assert_eq!(p_fast.status, MissionStatus::Queued);
    reloaded.check_accessibility();
}

#[test]
fn marking_pr_done_advances_to_next_active_pr_and_shows_empty_state_when_all_done() {
    let tmp = TempDir::new("mark_done_advance_and_empty");
    let mut harness = new_test_harness(&tmp);
    harness.run();

    let id0 = harness.state().data.missions[0].id;
    let id1 = harness.state().data.missions[1].id;
    let id2 = harness.state().data.missions[2].id;
    assert_eq!(harness.state().selected_mission_id, Some(id0));

    let done_label = format!(
        "Mark Done  ({})",
        shipdeck::ui::widgets::shortcut_label("D")
    );

    // 1. Mark PR #1 Done -> jumps directly to PR #2
    harness.get_by_label(done_label.as_str()).scroll_to_me();
    harness.run();
    harness.get_by_label(done_label.as_str()).click();
    harness.run_steps(3);
    assert_eq!(harness.state().selected_mission_id, Some(id1));

    // 2. Navigate to Step 3 on PR #2 and mark Done -> jumps directly to PR #3
    harness.get_by_label("3. Prompt").click();
    harness.run();
    harness.get_by_label(done_label.as_str()).scroll_to_me();
    harness.run();
    harness.get_by_label(done_label.as_str()).click();
    harness.run_steps(3);
    assert_eq!(harness.state().selected_mission_id, Some(id2));

    // 3. Navigate to Step 3 on the last active PR (#3) and mark Done -> shows empty page
    harness.get_by_label("3. Prompt").click();
    harness.run();
    harness.get_by_label(done_label.as_str()).scroll_to_me();
    harness.run();
    harness.get_by_label(done_label.as_str()).click();
    harness.run_steps(3);
    assert_eq!(harness.state().selected_mission_id, None);
    assert_eq!(harness.query_all_by_label("No active missions").count(), 2);
    assert!(
        harness
            .query_by_label("All missions are done. Start a new one or view Done in the sidebar.")
            .is_some()
    );
    harness.check_accessibility();

    // 4. Restarting with zero active missions stays on the empty page instead of reopening a Done mission
    let mut reloaded = new_test_harness(&tmp);
    reloaded.run();
    assert_eq!(reloaded.state().selected_mission_id, None);
    assert_eq!(reloaded.query_all_by_label("No active missions").count(), 2);

    // 5. Creating a mission while Done missions exist and deleting that last Active mission also shows the
    //    empty page instead of falling back to a Done mission inside the Active filter.
    reloaded.get_all_by_label("+ New Mission").next().unwrap().click();
    reloaded.run();
    reloaded.get_by_label("Normal Mode").click();
    reloaded.run();
    assert!(reloaded.state().selected_mission_id.is_some());
    assert_eq!(reloaded.state().sidebar_filter, SidebarFilter::Active);

    reloaded.get_by_label("Mission actions: New Mission").click();
    reloaded.run();
    reloaded
        .get_by_role_and_label(egui::accesskit::Role::MenuItem, "Delete")
        .click();
    reloaded.run();
    reloaded.get_by_label("Delete").click();
    reloaded.run();
    assert_eq!(reloaded.state().selected_mission_id, None);
    assert_eq!(reloaded.state().sidebar_filter, SidebarFilter::Active);
    assert_eq!(reloaded.query_all_by_label("No active missions").count(), 2);
    assert!(reloaded.query_by_label("Show").is_none());

    // 6. Opening a Done mission and switching to the empty Active tab clearly labels the banner as
    //    "Currently open (Done)" separated from the "No active missions" empty state.
    reloaded.get_by_label("Done 3").click();
    reloaded.run();
    reloaded
        .get_by_label("Mission: Stripe webhook idempotency & replay guard (acme-api-rust, Done)")
        .click();
    reloaded.run();
    reloaded.get_by_label("Active 0").click();
    reloaded.run();
    assert!(reloaded.query_by_label("Currently open (Done)").is_some());
    assert!(reloaded.query_by_label("No active missions").is_some());
    reloaded.check_accessibility();
}

fn right_click_at(harness: &mut Harness<'_, ShipDeckApp>, pos: egui::Pos2) {
    harness.event(egui::Event::PointerMoved(pos));
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::default(),
        });
    }
}

#[test]
fn sidebar_actions_menu_marks_done_and_reopens_missions() {
    let tmp = TempDir::new("sidebar_menu_mark_done_reopen");
    let (id0, id1, id2) = {
        let mut harness = new_test_harness(&tmp);
        harness.run();

        let id0 = harness.state().data.missions[0].id;
        let id1 = harness.state().data.missions[1].id;
        let id2 = harness.state().data.missions[2].id;
        assert_eq!(harness.state().selected_mission_id, Some(id0));

        // 1. Open 3-dots actions menu on active selected mission -> shows "Mark Done" -> click it
        harness
            .get_by_label("Mission actions: Stripe webhook idempotency & replay guard")
            .click();
        harness.run();
        assert!(
            harness
                .query_by_role_and_label(egui::accesskit::Role::MenuItem, "Mark Done")
                .is_some()
        );
        assert!(
            harness
                .query_by_role_and_label(egui::accesskit::Role::MenuItem, "Reopen")
                .is_none()
        );
        harness
            .get_by_role_and_label(egui::accesskit::Role::MenuItem, "Mark Done")
            .click();
        harness.run_steps(3);

        assert!(!harness.state().left_rail_state.is_menu_open());
        let m0 = harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == id0)
            .unwrap();
        assert_eq!(m0.status, MissionStatus::Done);
        assert!(m0.completed_at.is_some());
        assert_eq!(
            harness.state().feedback.latest_toast_message(),
            Some("Done")
        );
        assert_eq!(
            harness.state().selected_mission_id,
            Some(id1),
            "Marking the selected mission Done from the sidebar menu should advance to the next active mission"
        );
        harness.check_accessibility();

        // 2. Right-click an unselected active mission card -> Mark Done without switching selection
        let card2_rect = harness
            .get_by_label(
                "Mission: Staging-to-prod ingress rate-limit & PDB rollout (infra-k8s-gitops, Active)",
            )
            .rect();
        right_click_at(&mut harness, card2_rect.center());
        harness.run();
        assert_eq!(
            harness.state().left_rail_state.open_menu_mission_id,
            Some(id2)
        );
        assert_eq!(harness.state().selected_mission_id, Some(id1));

        harness
            .get_by_role_and_label(egui::accesskit::Role::MenuItem, "Mark Done")
            .click();
        harness.run_steps(3);
        assert!(!harness.state().left_rail_state.is_menu_open());
        let m2 = harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == id2)
            .unwrap();
        assert_eq!(m2.status, MissionStatus::Done);
        assert!(m2.completed_at.is_some());
        assert_eq!(
            harness.state().feedback.latest_toast_message(),
            Some("Done")
        );
        assert_eq!(
            harness.state().selected_mission_id,
            Some(id1),
            "Marking an unselected mission Done must keep the current mission selected"
        );
        harness.check_accessibility();

        // 3. Switch to Done filter, select mission #0, open actions menu -> shows "Reopen" -> reopen it
        harness.get_by_label("Done 2").click();
        harness.run();
        harness
            .get_by_label(
                "Mission: Stripe webhook idempotency & replay guard (acme-api-rust, Done)",
            )
            .click();
        harness.run();
        harness
            .get_by_label("Mission actions: Stripe webhook idempotency & replay guard")
            .click();
        harness.run();
        assert!(
            harness
                .query_by_role_and_label(egui::accesskit::Role::MenuItem, "Reopen")
                .is_some()
        );
        assert!(
            harness
                .query_by_role_and_label(egui::accesskit::Role::MenuItem, "Mark Done")
                .is_none()
        );
        harness
            .get_by_role_and_label(egui::accesskit::Role::MenuItem, "Reopen")
            .click();
        harness.run_steps(3);

        let m0 = harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == id0)
            .unwrap();
        assert_eq!(m0.status, MissionStatus::Queued);
        assert!(m0.completed_at.is_none());
        assert_eq!(harness.state().selected_mission_id, Some(id0));
        assert_eq!(
            harness.state().sidebar_filter,
            SidebarFilter::Active,
            "Reopening a selected Done mission should switch the Done filter back to Active"
        );
        assert!(
            harness
                .get_by_label("Mission actions: Stripe webhook idempotency & replay guard")
                .is_focused(),
            "Reopening from the 3-dots menu should restore focus to the menu trigger"
        );
        harness.check_accessibility();

        (id0, id1, id2)
    };

    // 4. Reload from disk and verify statuses persisted
    let mut reloaded = new_test_harness(&tmp);
    reloaded.run();
    assert_eq!(reloaded.state().selected_mission_id, Some(id0));

    let p0 = reloaded
        .state()
        .data
        .missions
        .iter()
        .find(|m| m.id == id0)
        .unwrap();
    assert_eq!(p0.status, MissionStatus::Queued);
    assert!(p0.completed_at.is_none());

    let p1 = reloaded
        .state()
        .data
        .missions
        .iter()
        .find(|m| m.id == id1)
        .unwrap();
    assert_eq!(p1.status, MissionStatus::Queued);

    let p2 = reloaded
        .state()
        .data
        .missions
        .iter()
        .find(|m| m.id == id2)
        .unwrap();
    assert_eq!(p2.status, MissionStatus::Done);
    assert!(p2.completed_at.is_some());
    reloaded.check_accessibility();
}

#[test]
fn clean_slate_startup_has_zero_boilerplate_and_allows_deleting_to_zero() {
    let tmp = TempDir::new("clean_slate_zero");
    let mut harness = new_clean_test_harness(&tmp);
    harness.run();

    assert!(harness.state().data.repos.is_empty());
    assert!(harness.state().data.templates.is_empty());
    assert!(harness.state().data.blueprints.is_empty());
    assert!(harness.state().data.missions.is_empty());

    assert!(harness.query_by_label("Repos (0)").is_some());
    assert!(harness.query_by_label("Templates (0)").is_some());
    assert!(harness.query_by_label("Start a Mission").is_some());
    assert!(harness.query_by_label("Manage Repos").is_some());
    assert!(harness.query_by_label("Manage Templates").is_some());
    assert!(harness.query_by_label("Restore Samples").is_none());
    harness.check_accessibility();

    // Manage Repos -> clean empty state -> + Add Repo -> Delete down to 0
    harness.get_by_label("Manage Repos").click();
    harness.run();
    assert_eq!(harness.state().main_view, MainView::Repos);
    assert!(harness.query_by_label("No saved repos yet").is_some());
    assert!(harness.query_by_label("Restore Samples").is_none());

    harness.get_by_label("+ Add Repo").click();
    harness.run();
    assert_eq!(harness.state().data.repos.len(), 1);
    assert!(harness.get_by_label("Name").is_focused());
    harness.event(egui::Event::Text("clean-repo".to_string()));
    harness.run();
    assert_eq!(harness.state().data.repos[0].name, "clean-repo");

    harness.get_by_label("Advanced & AGENTS.md").scroll_to_me();
    harness.run();
    harness.get_by_label("Advanced & AGENTS.md").click();
    harness.run();
    harness.get_by_label("Delete Repo").scroll_to_me();
    harness.run();
    harness.get_by_label("Delete Repo").click();
    harness.run();
    assert!(harness.state().confirm_modal.is_open());
    harness.get_by_label("Delete").click();
    harness.run();
    assert!(harness.state().data.repos.is_empty());
    assert!(harness.query_by_label("No saved repos yet").is_some());

    // Templates -> clean empty state -> + New Template -> Directive & Output + + Add Agent -> Delete down to 0
    harness.get_by_label("Templates (0)").click();
    harness.run();
    assert_eq!(harness.state().main_view, MainView::Templates);
    assert!(harness.query_by_label("No reusable templates yet").is_some());
    assert!(harness.query_by_label("+ Preset v").is_none());

    harness.get_by_label("+ New Template").click();
    harness.run();
    assert_eq!(harness.state().data.templates.len(), 1);
    assert!(harness.get_by_label("Name").is_focused());
    harness.event(egui::Event::Text("Clean Squad".to_string()));
    harness.run();

    harness.get_by_label("Directive & Output").click();
    harness.run();
    assert!(harness.query_by_label("Template Orchestrator Directive").is_some());
    assert!(harness.query_by_label("Template Final Output Contract").is_some());

    assert!(harness.query_by_label("+ Preset v").is_none());
    assert!(harness.query_by_label("+ Saved Agent").is_none());
    harness.get_by_label("+ Add Agent").scroll_to_me();
    harness.run();
    harness.get_by_label("+ Add Agent").click();
    harness.run();
    assert_eq!(harness.state().data.templates[0].steps.len(), 1);
    assert_eq!(harness.state().data.templates[0].steps[0].name, "");
    harness.event(egui::Event::Text("Reviewer".to_string()));
    harness.run();
    assert_eq!(harness.state().data.templates[0].steps[0].name, "Reviewer");

    harness.get_by_label("Delete Template").scroll_to_me();
    harness.run();
    harness.get_by_label("Delete Template").click();
    harness.run();
    assert!(harness.state().confirm_modal.is_open());
    harness.get_by_label("Delete").click();
    harness.run();
    assert!(harness.state().data.templates.is_empty());
    assert!(harness.query_by_label("No reusable templates yet").is_some());
    harness.check_accessibility();
}

#[test]
fn step2_clean_slate_navigation_between_reusable_templates_and_mission_squads() {
    let tmp = TempDir::new("clean_slate_step2_nav");
    let mut harness = new_clean_test_harness(&tmp);
    harness.run();

    // Start Normal Mode mission on clean slate -> Step 2 shows clear choice
    harness.get_by_label("Start a Mission").click();
    harness.run();
    harness.get_by_label("Normal Mode").click();
    harness.run();
    let mission_id = harness.state().selected_mission_id.expect("created mission");
    assert!(harness.query_by_label("Manage Repos").is_some());

    harness.get_by_label("2. Plan").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step2Checks)
    );
    assert!(harness.query_by_label("No squad selected yet").is_some());
    assert!(harness.query_by_label("+ New Reusable Template").is_some());
    assert!(harness.query_by_label("+ Custom Squad for This Mission").is_some());
    harness.check_accessibility();

    // + New Reusable Template -> opens Templates, focuses Name, <- Back returns directly to Step 2
    harness.get_by_label("+ New Reusable Template").click();
    harness.run();
    assert_eq!(harness.state().main_view, MainView::Templates);
    assert_eq!(harness.state().data.templates.len(), 1);
    assert!(harness.get_by_label("Name").is_focused());
    harness.event(egui::Event::Text("Feature Squad".to_string()));
    harness.run();

    harness.get_by_label("+ Add Agent").scroll_to_me();
    harness.run();
    harness.get_by_label("+ Add Agent").click();
    harness.run();
    harness.event(egui::Event::Text("Implementer".to_string()));
    harness.run();

    harness.get_by_label("Back").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step2Checks),
        "Returning from Templates after Step 2 template creation must restore Step 2"
    );
    assert!(harness.query_by_label("Select Template: Feature Squad").is_some());

    // Edit Template -> round-trips back to Step 2
    harness.get_by_label("Edit Template").scroll_to_me();
    harness.run();
    harness.get_by_label("Edit Template").click();
    harness.run();
    assert_eq!(harness.state().main_view, MainView::Templates);
    harness.get_by_label("Back").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step2Checks)
    );

    // Clear Squad -> detaches reusable template cleanly
    harness.get_by_label("Clear Squad").scroll_to_me();
    harness.run();
    harness.get_by_label("Clear Squad").click();
    harness.run();
    assert_eq!(
        harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == mission_id)
            .unwrap()
            .template_id,
        None
    );

    // Create Mission-Only Squad -> configure -> promote via "Save as Template"
    harness.get_by_label("+ New Mission Squad").scroll_to_me();
    harness.run();
    harness.get_by_label("+ New Mission Squad").click();
    harness.run();
    harness.get_by_label("Name").scroll_to_me();
    harness.run();
    harness.get_by_label("Name").click();
    harness.run();
    harness.event(egui::Event::Text("Hotfix Crew".to_string()));
    harness.run();
    harness.get_by_label("+ Add Agent").scroll_to_me();
    harness.run();
    harness.get_by_label("+ Add Agent").click();
    harness.run();
    harness.event(egui::Event::Text("Fixer".to_string()));
    harness.run();
    assert!(harness.query_by_label("Templates (1)").is_some());

    harness.get_by_label("Save as Template").scroll_to_me();
    harness.run();
    harness.get_by_label("Save as Template").click();
    harness.run();
    assert!(harness.query_by_label("Templates (2)").is_some());
    assert_eq!(harness.state().data.templates.len(), 2);
    assert_eq!(harness.state().data.templates[1].name, "Hotfix Crew");
    assert_eq!(harness.state().data.templates[1].steps[0].name, "Fixer");
    let m = harness
        .state()
        .data
        .missions
        .iter()
        .find(|m| m.id == mission_id)
        .unwrap();
    assert!(m.local_templates.is_empty());
    assert_eq!(m.template_id, Some(harness.state().data.templates[1].id));
    harness.check_accessibility();
}

#[derive(Default)]
struct MockMenuBarState {
    snapshots: Vec<FocusMenuBarSnapshot>,
    last_snapshot: Option<FocusMenuBarSnapshot>,
    queued: VecDeque<MenuBarCommand>,
    cleared: bool,
}

struct MockFocusMenuBar {
    state: Arc<Mutex<MockMenuBarState>>,
}

impl FocusMenuBar for MockFocusMenuBar {
    fn sync(&mut self, snapshot: FocusMenuBarSnapshot) {
        let mut st = self.state.lock().unwrap();
        if st.last_snapshot != Some(snapshot) {
            st.snapshots.push(snapshot);
            st.last_snapshot = Some(snapshot);
        }
    }

    fn drain_commands(&mut self) -> Vec<MenuBarCommand> {
        let mut st = self.state.lock().unwrap();
        st.queued.drain(..).collect()
    }

    fn clear(&mut self) {
        let mut st = self.state.lock().unwrap();
        st.cleared = true;
    }
}

#[test]
fn focus_timer_syncs_with_menu_bar_and_handles_menu_bar_commands() {
    let tmp = TempDir::new("focus_menu_bar");
    let storage = StorageManager::with_root(&tmp.path);
    let menu_state = Arc::new(Mutex::new(MockMenuBarState::default()));
    let app = ShipDeckApp::new(storage).with_focus_menu_bar(Box::new(MockFocusMenuBar {
        state: Arc::clone(&menu_state),
    }));

    assert_eq!(
        menu_state.lock().unwrap().last_snapshot,
        Some(FocusMenuBarSnapshot::Hidden)
    );

    let mut harness = Harness::builder()
        .with_size(egui::vec2(1360.0, 860.0))
        .with_accessibility_check(true)
        .build_ui_state(
            |ui, app| {
                app.render_in_ui(ui);
            },
            app,
        );
    harness.run();

    // 1. Start focus sprint from top bar -> menu bar receives Running snapshot and top bar shows Pause.
    harness.get_by_label("Focus 15:00").click();
    harness.run_steps(2);

    let running_snap = menu_state
        .lock()
        .unwrap()
        .last_snapshot
        .expect("menu bar should have a snapshot");
    match running_snap {
        FocusMenuBarSnapshot::Running {
            remaining_secs,
            default_minutes,
        } => {
            assert_eq!(default_minutes, 15);
            assert!((895..=900).contains(&remaining_secs));
        }
        other => panic!("expected Running snapshot, got {other:?}"),
    }
    let running_pres = FocusMenuBarPresentation::from_snapshot(running_snap)
        .expect("Running snapshot should produce presentation");
    assert_eq!(running_pres.icon, FocusMenuBarIcon::Timer);
    assert_eq!(running_pres.icon.sf_symbol_name(), "timer");
    assert_eq!(running_pres.primary_action_label, "Pause");
    assert_eq!(running_pres.reset_action_label, "Reset & Hide");
    assert!(
        harness
            .query_all_by_role(egui::accesskit::Role::Button)
            .any(|n| {
                n.accesskit_node()
                    .label()
                    .is_some_and(|l| l.starts_with("Pause "))
            }),
        "Top bar focus pill should switch to Pause while sprint is running"
    );

    // 2. Pause via menu bar command -> menu bar transitions to Paused.
    menu_state
        .lock()
        .unwrap()
        .queued
        .push_back(MenuBarCommand::TogglePauseResume);
    harness.run_steps(2);

    let paused_snap = menu_state
        .lock()
        .unwrap()
        .last_snapshot
        .expect("menu bar should record Paused snapshot");
    assert!(matches!(
        paused_snap,
        FocusMenuBarSnapshot::Paused {
            default_minutes: 15,
            ..
        }
    ));
    let paused_pres = FocusMenuBarPresentation::from_snapshot(paused_snap)
        .expect("Paused snapshot should produce presentation");
    assert_eq!(paused_pres.icon, FocusMenuBarIcon::Paused);
    assert_eq!(paused_pres.icon.sf_symbol_name(), "pause.circle");
    assert_eq!(paused_pres.primary_action_label, "Resume");
    assert_eq!(paused_pres.reset_action_label, "Reset & Hide");

    // 3. Resume via menu bar command and exercise background tick (simulating occluded/minimized window).
    menu_state
        .lock()
        .unwrap()
        .queued
        .push_back(MenuBarCommand::TogglePauseResume);
    harness.run_steps(2);
    let ctx = harness.ctx.clone();
    harness.state_mut().tick_background_focus(&ctx);
    assert!(matches!(
        menu_state.lock().unwrap().last_snapshot,
        Some(FocusMenuBarSnapshot::Running {
            default_minutes: 15,
            ..
        })
    ));

    // 4. Reset via menu bar command -> hides menu bar item and restores top bar Focus 15:00.
    menu_state
        .lock()
        .unwrap()
        .queued
        .push_back(MenuBarCommand::Reset);
    harness.run_steps(2);
    assert_eq!(
        menu_state.lock().unwrap().last_snapshot,
        Some(FocusMenuBarSnapshot::Hidden)
    );
    assert!(harness.query_by_label("Focus 15:00").is_some());

    // 5. Start sprint via Command Palette -> menu bar transitions back to Running.
    harness
        .ctx
        .input_mut(|i| i.modifiers = egui::Modifiers::COMMAND);
    harness.key_press(egui::Key::K);
    harness.run_steps(2);
    harness
        .ctx
        .input_mut(|i| i.modifiers = egui::Modifiers::NONE);
    harness.state_mut().command_palette.query = "Toggle Sprint Timer".to_string();
    harness.step();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    assert!(matches!(
        menu_state.lock().unwrap().last_snapshot,
        Some(FocusMenuBarSnapshot::Running {
            default_minutes: 15,
            ..
        })
    ));

    // 6. Cycling sprint duration pill updates to 25m and hides active menu bar item.
    harness.get_by_label("15m").click();
    harness.run_steps(2);
    assert!(harness.query_by_label("25m").is_some());
    assert_eq!(
        menu_state.lock().unwrap().last_snapshot,
        Some(FocusMenuBarSnapshot::Hidden)
    );

    // 7. Done presentation contract formats icon, labels, and action buttons cleanly.
    let done_pres = FocusMenuBarPresentation::from_snapshot(FocusMenuBarSnapshot::Done {
        default_minutes: 25,
    })
    .expect("Done snapshot should produce presentation");
    assert_eq!(done_pres.icon, FocusMenuBarIcon::Done);
    assert_eq!(done_pres.icon.sf_symbol_name(), "checkmark.circle");
    assert_eq!(done_pres.compact_title, " Done");
    assert_eq!(done_pres.fallback_title, "Focus Done");
    assert_eq!(done_pres.button_title(true), " Done");
    assert_eq!(done_pres.button_title(false), "Focus Done");
    assert_eq!(done_pres.primary_action_label, "Start Again (25m)");
    assert_eq!(done_pres.reset_action_label, "Dismiss");

    harness.check_accessibility();

    let recorded = menu_state.lock().unwrap().snapshots.clone();
    assert!(recorded.contains(&FocusMenuBarSnapshot::Hidden));
    assert!(
        recorded
            .iter()
            .any(|s| matches!(s, FocusMenuBarSnapshot::Running { .. }))
    );
    assert!(
        recorded
            .iter()
            .any(|s| matches!(s, FocusMenuBarSnapshot::Paused { .. }))
    );

    eframe::App::on_exit(harness.state_mut());
    assert!(menu_state.lock().unwrap().cleared);
}

#[test]
fn unified_svg_arrow_and_chevron_icons_load_and_orient_cleanly() {
    use std::f32::consts::{FRAC_PI_2, PI};

    assert_ne!(ARROW_SVG_URI, CHEVRON_SVG_URI);

    for arrow in [
        UiIcon::arrow_up(),
        UiIcon::arrow_down(),
        UiIcon::arrow_left(),
        UiIcon::arrow_right(),
    ] {
        assert_eq!(arrow.uri(), ARROW_SVG_URI);
    }
    assert!(UiIcon::arrow_up().rotation_radians().abs() < 1e-5);
    assert!((UiIcon::arrow_down().rotation_radians() - PI).abs() < 1e-5);
    assert!((UiIcon::arrow_left().rotation_radians() + FRAC_PI_2).abs() < 1e-5);
    assert!((UiIcon::arrow_right().rotation_radians() - FRAC_PI_2).abs() < 1e-5);

    assert_eq!(UiIcon::chevron(false).uri(), CHEVRON_SVG_URI);
    assert_eq!(UiIcon::chevron(true).uri(), CHEVRON_SVG_URI);
    assert!(UiIcon::chevron(false).rotation_radians().abs() < 1e-5);
    assert!((UiIcon::chevron(true).rotation_radians() - PI).abs() < 1e-5);
    assert!((UiIcon::chevron_animated(0.5).rotation_radians() - FRAC_PI_2).abs() < 1e-5);

    let tmp_home = TempDir::new("unified_svg_home");
    let mut home_harness = new_home_harness(&tmp_home);
    home_harness.run();

    ensure_svg_loaders_installed(&home_harness.ctx);
    let size_hint = egui::load::SizeHint::Size {
        width: 16,
        height: 16,
        maintain_aspect_ratio: false,
    };
    for icon in [UiIcon::arrow_up(), UiIcon::chevron_down()] {
        let poll = icon
            .source()
            .load(&home_harness.ctx, egui::TextureOptions::LINEAR, size_hint)
            .expect("SVG icon should decode cleanly");
        match poll {
            egui::load::TexturePoll::Ready { texture } => {
                assert!(
                    (texture.size.x - 16.0).abs() < 0.5 && (texture.size.y - 16.0).abs() < 0.5,
                    "Expected 16x16 rasterized SVG texture for {}, got {:?}",
                    icon.uri(),
                    texture.size
                );
            }
            egui::load::TexturePoll::Pending { .. } => {
                panic!("Expected immediate synchronous SVG rasterization for {}", icon.uri());
            }
        }
    }

    // PortsConfig uses SVG leading arrow with distinct accessible label ("Back to Apps")
    home_harness.get_by_label("Open PortsConfig").click();
    home_harness.run();
    assert!(home_harness.query_by_label("Back to Apps").is_some());
    assert!(home_harness.query_by_label("<- Apps").is_none());
    home_harness.get_by_label("Back to Apps").click();
    home_harness.run();
    home_harness.check_accessibility();

    // SquadDeck Wizard Step 2 and Repos use clean labels with SVG chevrons & arrows
    let tmp_squad = TempDir::new("unified_svg_squad");
    let mut harness = new_test_harness(&tmp_squad);
    harness.run();
    harness.get_by_label("2. Plan").click();
    harness.run();
    assert!(harness.query_by_label("Customize for This Mission").is_some());
    assert!(harness.query_by_label("Customize for This Mission v").is_none());
    assert!(harness.query_by_label("Next: Prompt").is_some());
    assert!(harness.query_by_label("Next: Prompt ->").is_none());

    harness.get_by_label("Repos (3)").click();
    harness.run();
    assert!(harness.query_by_label("Advanced & AGENTS.md").is_some());
    assert!(harness.query_by_label("Advanced & AGENTS.md v").is_none());
    harness.get_by_label("Advanced & AGENTS.md").scroll_to_me();
    harness.run();
    harness.get_by_label("Advanced & AGENTS.md").click();
    harness.run();
    assert!(harness.query_by_label("Move tag Rust left").is_some());
    assert!(harness.query_by_label("Move tag Rust right").is_some());
    assert!(harness.query_by_label("Move sensitive path 1 up").is_some());
    assert!(harness.query_by_label("Move sensitive path 1 down").is_some());
    harness.check_accessibility();
}

#[test]
fn optional_labels_and_step2_next_lock_in_normal_and_fast_modes() {
    let tmp = TempDir::new("optional_and_lock_next");
    let mut harness = new_clean_test_harness(&tmp);
    harness.run();

    // 1. Normal Mode Step 1: Repo selection is optional, Next: Plan stays unlocked, 3. Prompt is locked
    harness.get_by_label("Start a Mission").click();
    harness.run();
    harness.get_by_label("Normal Mode").click();
    harness.run();
    let normal_id = harness.state().selected_mission_id.expect("normal mission");

    assert!(harness.query_by_label("Select Repo").is_some());
    assert!(harness.query_all_by_label("(Optional)").count() >= 1);
    assert!(
        !harness
            .get_by_label("Next: Plan")
            .accesskit_node()
            .is_disabled(),
        "Normal Mode Step 1 Next: Plan should stay enabled when repo is optional"
    );
    assert!(
        harness
            .get_by_label("3. Prompt")
            .accesskit_node()
            .is_disabled(),
        "3. Prompt stepper pill must be disabled until Step 2 has at least one item to verify"
    );

    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num3);
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step1Repo),
        "Cmd/Ctrl+3 must not jump past an empty Step 2 plan"
    );

    harness.get_by_label("Next: Plan").scroll_to_me();
    harness.run();
    harness.get_by_label("Next: Plan").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step2Checks)
    );
    assert_eq!(
        harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == normal_id)
            .unwrap()
            .repo_id,
        None
    );

    // 2. Normal Mode Step 2: empty plan locks Next: Prompt ->, 3. Prompt, and Cmd/Ctrl+3
    assert!(harness.query_by_label("1+ REQUIRED").is_some());
    assert!(harness.query_all_by_label("(Optional)").count() >= 3);
    assert!(
        harness
            .get_by_label("Next: Prompt")
            .accesskit_node()
            .is_disabled()
    );
    assert!(
        harness
            .get_by_label("3. Prompt")
            .accesskit_node()
            .is_disabled()
    );
    assert!(
        harness
            .query_all_by_label("Pick a squad, focus, or add a requirement to continue")
            .next()
            .is_some()
    );

    harness.get_by_label("Next: Prompt").scroll_to_me();
    harness.run();
    harness.get_by_label("Next: Prompt").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step2Checks)
    );
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num3);
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step2Checks)
    );

    // Typing a draft requirement without clicking Add keeps Next locked with guidance
    harness.state_mut().wizard_state.new_extra_check = "Draft requirement".to_string();
    harness.run();
    assert!(
        harness
            .get_by_label("Next: Prompt")
            .accesskit_node()
            .is_disabled()
    );
    assert!(
        harness
            .query_all_by_label("Click Add to save your requirement to continue")
            .next()
            .is_some()
    );

    // Creating a blank Mission-Only Squad (0 agents) still keeps Next locked
    harness.state_mut().wizard_state.new_extra_check.clear();
    harness.run();
    harness
        .get_by_label("+ Custom Squad for This Mission")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("+ Custom Squad for This Mission")
        .click();
    harness.run();
    assert!(
        harness
            .get_by_label("Next: Prompt")
            .accesskit_node()
            .is_disabled(),
        "A blank squad with zero agents must keep Next: Prompt locked"
    );
    assert!(
        harness
            .query_all_by_label("Add an active agent, focus, or requirement to continue")
            .next()
            .is_some()
    );

    // Toggling a Focus chip unlocks Next: Prompt and 3. Prompt; toggling it off re-locks them
    harness.get_by_label("+ Security Scan").scroll_to_me();
    harness.run();
    harness.get_by_label("+ Security Scan").click();
    harness.run();
    assert!(harness.query_by_label("1+ REQUIRED").is_none());
    assert!(
        !harness
            .get_by_label("Next: Prompt")
            .accesskit_node()
            .is_disabled()
    );
    assert!(
        !harness
            .get_by_label("3. Prompt")
            .accesskit_node()
            .is_disabled()
    );
    harness.check_accessibility();

    harness.get_by_label("+ Security Scan").click();
    harness.run();
    assert!(harness.query_by_label("1+ REQUIRED").is_some());
    assert!(
        harness
            .get_by_label("Next: Prompt")
            .accesskit_node()
            .is_disabled()
    );

    // Adding a requirement unlocks Next: Prompt and lets us proceed to Step 3
    harness.state_mut().wizard_state.new_extra_check = "Verify webhook signatures".to_string();
    harness.run();
    harness.get_by_label("Add").scroll_to_me();
    harness.run();
    harness.get_by_label("Add").click();
    harness.run();
    assert!(
        !harness
            .get_by_label("Next: Prompt")
            .accesskit_node()
            .is_disabled()
    );
    harness.get_by_label("Next: Prompt").scroll_to_me();
    harness.run();
    harness.get_by_label("Next: Prompt").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step3Copy)
    );

    // Going back to Step 2: adding an agent, removing the requirement, then muting the sole agent re-locks Next
    harness.get_by_label("2. Plan").click();
    harness.run();
    harness.get_by_label("+ Add Agent").scroll_to_me();
    harness.run();
    harness.get_by_label("+ Add Agent").click();
    harness.run();
    harness.event(egui::Event::Text("Verifier".to_string()));
    harness.run();
    harness
        .state_mut()
        .data
        .missions
        .iter_mut()
        .find(|m| m.id == normal_id)
        .unwrap()
        .extra_checks
        .clear();
    harness.run();
    assert!(
        !harness
            .get_by_label("Next: Prompt")
            .accesskit_node()
            .is_disabled(),
        "Active non-empty agent should unlock Next: Prompt"
    );
    harness.get_by_label("On").scroll_to_me();
    harness.run();
    harness.get_by_label("On").click();
    harness.run();
    assert!(
        harness
            .get_by_label("Next: Prompt")
            .accesskit_node()
            .is_disabled(),
        "Muting the sole agent with no focus or requirement must re-lock Next: Prompt"
    );
    harness.get_by_label("Off").scroll_to_me();
    harness.run();
    harness.get_by_label("Off").click();
    harness.run();
    assert!(
        !harness
            .get_by_label("Next: Prompt")
            .accesskit_node()
            .is_disabled(),
        "Unmuting the agent must unlock Next: Prompt again"
    );

    // 3. Normal Mode Step 1 + Add Repo (required Name) and Clear Repo
    harness.get_by_label("1. Repo").click();
    harness.run();
    harness.get_by_label("+ Add Repo").scroll_to_me();
    harness.run();
    harness.get_by_label("+ Add Repo").click();
    harness.run();
    assert!(
        harness
            .get_by_label("Save & Next")
            .accesskit_node()
            .is_disabled(),
        "Save & Next must be disabled until repo Name is entered"
    );
    assert!(harness.query_by_label("Repo name required").is_some());
    harness.state_mut().wizard_state.new_repo_name = "demo-api".to_string();
    harness.run();
    assert!(
        !harness
            .get_by_label("Save & Next")
            .accesskit_node()
            .is_disabled()
    );
    harness.get_by_label("Save & Next").scroll_to_me();
    harness.run();
    harness.get_by_label("Save & Next").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step2Checks)
    );
    assert!(
        harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == normal_id)
            .unwrap()
            .repo_id
            .is_some()
    );

    harness.get_by_label("1. Repo").click();
    harness.run();
    harness.get_by_label("Clear Repo").click();
    harness.run();
    assert_eq!(
        harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == normal_id)
            .unwrap()
            .repo_id,
        None
    );
    assert!(
        !harness
            .get_by_label("Next: Plan")
            .accesskit_node()
            .is_disabled()
    );

    // 4. Fast Mode: Step 1 optional fields stay unlocked; Step 2 locks Next until requirement or non-empty agent exists
    start_fast_pr(&mut harness);
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step1Repo)
    );
    assert!(harness.query_all_by_label("(Optional)").count() >= 4);
    assert!(
        !harness
            .get_by_label("Next: Plan")
            .accesskit_node()
            .is_disabled()
    );
    assert!(
        harness
            .get_by_label("3. Prompt")
            .accesskit_node()
            .is_disabled()
    );
    harness.check_accessibility();

    harness.get_by_label("Next: Plan").scroll_to_me();
    harness.run();
    harness.get_by_label("Next: Plan").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step2Checks)
    );
    assert!(harness.query_by_label("1+ REQUIRED").is_some());
    assert!(harness.query_all_by_label("(Optional)").count() >= 2);
    assert!(
        harness
            .get_by_label("Next: Prompt")
            .accesskit_node()
            .is_disabled()
    );
    assert!(
        harness
            .get_by_label("3. Prompt")
            .accesskit_node()
            .is_disabled()
    );
    assert!(
        harness
            .query_all_by_label("Add at least one requirement or agent to continue")
            .next()
            .is_some()
    );

    // Adding a blank agent without filling any field keeps Next locked
    harness.get_by_label("+ Add Agent").scroll_to_me();
    harness.run();
    harness.get_by_label("+ Add Agent").click();
    harness.run();
    assert!(
        harness
            .get_by_label("Next: Prompt")
            .accesskit_node()
            .is_disabled(),
        "A blank Fast Mode agent must not unlock Next: Prompt"
    );

    // Naming the agent unlocks Next: Prompt; muting it re-locks Next: Prompt
    assert!(harness.get_by_label("Agent").is_focused());
    harness.event(egui::Event::Text("Audit".to_string()));
    harness.run();
    assert!(harness.query_by_label("1+ REQUIRED").is_none());
    assert!(
        !harness
            .get_by_label("Next: Prompt")
            .accesskit_node()
            .is_disabled()
    );

    harness.get_by_label("On").scroll_to_me();
    harness.run();
    harness.get_by_label("On").click();
    harness.run();
    assert!(
        harness
            .get_by_label("Next: Prompt")
            .accesskit_node()
            .is_disabled()
    );

    // Adding a requirement unlocks Next: Prompt and allows advancing to Step 3
    harness.state_mut().wizard_state.new_extra_check = "Run cargo check".to_string();
    harness.run();
    harness.get_by_label("Add").scroll_to_me();
    harness.run();
    harness.get_by_label("Add").click();
    harness.run();
    assert!(
        !harness
            .get_by_label("Next: Prompt")
            .accesskit_node()
            .is_disabled()
    );
    harness.check_accessibility();

    harness.get_by_label("Next: Prompt").scroll_to_me();
    harness.run();
    harness.get_by_label("Next: Prompt").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step3Copy)
    );
    harness.check_accessibility();
}

#[test]
fn best_practices_ui_starter_squad_guardrails_dispatch_report_and_repo_lesson() {
    let tmp = TempDir::new("best_practices_ui");
    let mut harness = new_test_harness(&tmp);
    harness.run();

    // 1. Open Templates and import an opt-in Starter Squad
    harness.get_by_label("Templates (6)").click();
    harness.run();
    let before_tpl_count = harness.state().data.templates.len();
    harness.get_by_label("+ Starter Squad").click();
    harness.run();
    harness
        .get_by_label("Plan, Implement & Independent Verify (3 agents)")
        .click();
    harness.run();
    assert_eq!(harness.state().data.templates.len(), before_tpl_count + 1);

    // Verify VerifierLoop step exposes bounded Max retries control and omits obsolete Tier dropdown
    harness
        .get_by_label("Toggle agent details: Final Gate Verifier")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Toggle agent details: Final Gate Verifier")
        .click();
    harness.run();
    harness.get_by_label("Advanced").scroll_to_me();
    harness.run();
    harness.get_by_label("Advanced").click();
    harness.run();
    assert!(
        harness
            .query_all_by_label("— Wave 3 · Verifier Loop · max 2 pass(es)")
            .next()
            .is_some()
    );
    assert!(harness.query_all_by_label("Max retries:").next().is_some());
    assert_eq!(harness.query_all_by_label("Tier:").count(), 0);

    // 2. Return to active mission, open Step 2 Scope/Plan Guardrails
    harness.get_by_label("Back").click();
    harness.run();
    harness.get_by_label("2. Plan").click();
    harness.run();

    harness
        .get_by_label("Scope, Files & Plan Guardrails")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Scope, Files & Plan Guardrails")
        .click();
    harness.run();
    harness
        .get_by_label("Confirm plan before editing files")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Confirm plan before editing files")
        .click();
    harness.run();

    harness.state_mut().wizard_state.new_non_goal =
        "No schema breaking changes".to_string();
    harness.run();
    harness.get_by_label("Add non-goal").scroll_to_me();
    harness.run();
    harness.get_by_label("Add non-goal").click();
    harness.run();

    // Verify Time & Resource Budget input exists on Step 2 and flows into compiled Step 3 brief
    assert!(
        harness
            .query_all_by_label("Time & Resource Budget")
            .next()
            .is_some()
    );
    {
        let selected_id = harness.state().selected_mission_id.unwrap();
        harness
            .state_mut()
            .data
            .missions
            .iter_mut()
            .find(|m| m.id == selected_id)
            .unwrap()
            .resource_budget = "~20 min — keep scope tight".to_string();
    }
    harness.run();

    // 3. Step 3: switch Dispatch Style, toggle report-back CLI, log a report, save a repo lesson
    harness.get_by_label("3. Prompt").click();
    harness.run();
    harness.get_by_label("Auto-Fix & Verify").click();
    harness.run();
    harness.get_by_label("Include report-back CLI").click();
    harness.run();
    {
        let compiled = harness.state().compiled_selected().unwrap();
        assert!(compiled.mission_md.contains("Auto-Fix & Verify"));
        assert!(compiled.mission_md.contains("No schema breaking changes"));
        assert!(
            compiled
                .mission_md
                .contains("- **Time & Resource Budget:** ~20 min — keep scope tight")
        );
        assert!(compiled.mission_md.contains("## Reporting Back to ShipDeck"));
    }

    // Attach a report with a finding and spin up a follow-up fix mission
    harness.get_by_label("+ Log Report").scroll_to_me();
    harness.run();
    harness.get_by_label("+ Log Report").click();
    harness.run();
    harness.state_mut().wizard_state.draft_report_summary =
        "Verifier caught a missing edge-case test".to_string();
    harness.state_mut().wizard_state.draft_report_finding =
        "major|Missing retry cap test|src/retry.rs:19|Add max-attempt boundary test".to_string();
    harness.run();
    harness.get_by_label("Attach Report").scroll_to_me();
    harness.run();
    harness.get_by_label("Attach Report").click();
    harness.run();

    // Save a durable lesson to the linked repo
    harness.get_by_label("+ Save Lesson").scroll_to_me();
    harness.run();
    harness.get_by_label("+ Save Lesson").click();
    harness.run();
    harness.state_mut().wizard_state.lesson_draft =
        "Always verify retry cap edge cases".to_string();
    harness.run();
    harness.get_by_label("Save Rule").scroll_to_me();
    harness.run();
    harness.get_by_label("Save Rule").click();
    harness.run();
    assert!(harness.state().data.repos.iter().any(|r| {
        r.conventions
            .contains("- Always verify retry cap edge cases")
    }));

    // Create Follow-Up Fix Mission from Findings
    let missions_before = harness.state().data.missions.len();
    harness
        .get_by_label("Create Fix Mission from Findings")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Create Fix Mission from Findings")
        .click();
    harness.run();
    assert_eq!(harness.state().data.missions.len(), missions_before + 1);
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step2Checks)
    );
    let sel_id = harness.state().selected_mission_id.unwrap();
    let fix = harness
        .state()
        .data
        .missions
        .iter()
        .find(|m| m.id == sel_id)
        .unwrap();
    assert!(fix.title.starts_with("Fix:"));
    assert!(
        fix.extra_checks
            .iter()
            .any(|c| c.contains("Missing retry cap test"))
    );
    harness.check_accessibility();
}

#[test]
fn sidebar_mission_passes_carryover_copy_and_auto_increment() {
    let tmp = TempDir::new("mission_passes");
    let mut harness = new_test_harness(&tmp);
    harness.run();
    let pass1_id = harness.state().selected_mission_id.expect("selected mission");

    // 1. Step 2 and Step 3 stay clean (no manual pass stepper, no handoff/diff inputs, no in-pane pass button)
    {
        let m = harness
            .state_mut()
            .data
            .missions
            .iter_mut()
            .find(|m| m.id == pass1_id)
            .unwrap();
        m.notes = "Pass 1 context: keep retry backoff exponential.".to_string();
    }
    harness.state_mut().main_view = MainView::Wizard(WizardStep::Step2Checks);
    harness.run();
    assert!(harness.query_by_label("Increase pass number").is_none());
    assert!(harness.query_by_label("What changed since previous pass").is_none());
    assert!(harness.query_by_label("Incremental diff ref (git)").is_none());
    harness.check_accessibility();

    harness.state_mut().main_view = MainView::Wizard(WizardStep::Step3Copy);
    harness.run();
    assert!(harness.query_by_label("Start Pass 2").is_none());

    // 2. Create Pass 2 from the sidebar actions menu
    harness
        .get_by_label("Mission actions: Stripe webhook idempotency & replay guard")
        .click();
    harness.run();
    harness
        .get_by_role_and_label(egui::accesskit::Role::MenuItem, "New Pass")
        .click();
    harness.run();

    let pass2_id = harness.state().selected_mission_id.expect("pass 2 selected");
    assert_ne!(pass2_id, pass1_id);
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step2Checks)
    );
    assert_eq!(harness.state().sidebar_filter, SidebarFilter::Active);

    // Pass 1 is auto-marked Done and grouped with Pass 2 under the same series_id
    {
        let pass1 = harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == pass1_id)
            .unwrap();
        let pass2 = harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == pass2_id)
            .unwrap();
        assert_eq!(pass1.status, MissionStatus::Done);
        assert_eq!(pass2.status, MissionStatus::Queued);
        assert_eq!(pass1.series_id, Some(pass1_id));
        assert_eq!(pass2.series_id, Some(pass1_id));
        assert_eq!(pass2.effective_pass_number(), 2);
        assert!(!pass2.carried_checks.is_empty());
        assert!(pass2.carried_checks.iter().all(|c| c.from_pass == 1));
        assert_eq!(pass2.carried_notes.len(), 1);
        assert!(
            pass2.carried_notes[0]
                .text
                .contains("keep retry backoff exponential")
        );
    }

    // 3. Sidebar groups Pass 1 & Pass 2 under the same mission without inflating the Active group count
    assert!(
        harness
            .query_by_label(
                "Mission: Stripe webhook idempotency & replay guard — Pass 1 (acme-api-rust, Done)"
            )
            .is_some()
    );
    assert!(
        harness
            .query_by_label(
                "Mission: Stripe webhook idempotency & replay guard — Pass 2 (acme-api-rust, Active)"
            )
            .is_some()
    );
    assert!(harness.query_by_label("Active 3").is_some());
    harness.check_accessibility();

    // 4. Flip back to Pass 1 in sidebar: stays on Step 2 so user can inspect & copy persisted Pass 1 items
    harness
        .get_by_label(
            "Mission: Stripe webhook idempotency & replay guard — Pass 1 (acme-api-rust, Done)",
        )
        .click();
    harness.run();
    assert_eq!(harness.state().selected_mission_id, Some(pass1_id));
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step2Checks)
    );
    assert!(harness.query_by_label("Copy item 1").is_some());
    harness.get_by_label("Copy item 1").scroll_to_me();
    harness.run();
    harness.get_by_label("Copy item 1").click();
    harness.run();

    // 5. Return to Pass 2: see older pass items, copy them, and uncheck/recheck cleanly
    harness
        .get_by_label(
            "Mission: Stripe webhook idempotency & replay guard — Pass 2 (acme-api-rust, Active)",
        )
        .click();
    harness.run();
    assert!(harness.query_by_label("Copy previous pass item 1").is_some());
    assert!(harness.query_by_label("Copy all previous pass items").is_some());

    // Compiled prompt includes the checked older item under "From Previous Passes" without naming pass numbers
    {
        let compiled = harness.state().compiled_selected().expect("compiled pass 2");
        assert!(!compiled.mission_md.contains("(Pass 2)"));
        assert!(!compiled.mission_md.contains("(Pass 1)"));
        assert!(!compiled.one_liner.contains("Pass 2"));
        assert!(compiled.mission_md.contains("Follow-up Context:"));
        assert!(compiled.mission_md.contains("Notes from Previous Passes:"));
        assert!(compiled.mission_md.contains("### From Previous Passes"));
    }

    // Unchecking the checkbox skips the older item in Pass 2's prompt without deleting it
    harness
        .get_by_label("Include previous pass item 1 (Pass 1)")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Include previous pass item 1 (Pass 1)")
        .click();
    harness.run();
    {
        let pass2 = harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == pass2_id)
            .unwrap();
        assert!(!pass2.carried_checks[0].disposition.is_active());
        let compiled = harness.state().compiled_selected().expect("compiled pass 2");
        assert!(!compiled.mission_md.contains("From Previous Passes"));
    }
    harness
        .get_by_label("Include previous pass item 1 (Pass 1)")
        .click();
    harness.run();

    // 6. Clicking "+ Pass 3" in the sidebar auto-increments based on latest created pass
    harness
        .get_by_label("Start Pass 3 for Stripe webhook idempotency & replay guard")
        .click();
    harness.run();
    let pass3_id = harness.state().selected_mission_id.expect("pass 3 selected");
    assert_ne!(pass3_id, pass2_id);
    {
        let pass3 = harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == pass3_id)
            .unwrap();
        assert_eq!(pass3.effective_pass_number(), 3);
        assert_eq!(pass3.series_id, Some(pass1_id));
    }

    // 7. Collapse and expand the mission series in the sidebar
    harness
        .get_by_label("Toggle passes for Stripe webhook idempotency & replay guard")
        .click();
    harness.run();
    assert!(
        harness
            .query_by_label(
                "Mission: Stripe webhook idempotency & replay guard — Pass 1 (acme-api-rust, Done)"
            )
            .is_none()
    );
    harness
        .get_by_label("Toggle passes for Stripe webhook idempotency & replay guard")
        .click();
    harness.run();
    assert!(
        harness
            .query_by_label(
                "Mission: Stripe webhook idempotency & replay guard — Pass 1 (acme-api-rust, Done)"
            )
            .is_some()
    );
    harness.check_accessibility();
}

#[test]
fn attach_local_repo_worktree_picker_sidebar_badge_and_prompt() {
    let tmp = TempDir::new("attach_local_repo_ui");
    let git_tmp = TempDir::new("attach_local_git_fixture");
    let main_repo = git_tmp.path.join("shipdeck-demo");
    let wt_branch = git_tmp.path.join("wt-attach-feature");

    fs::create_dir_all(main_repo.join(".git/refs/remotes/origin")).unwrap();
    fs::write(main_repo.join(".git/HEAD"), "ref: refs/heads/master\n").unwrap();
    fs::write(
        main_repo.join(".git/refs/remotes/origin/HEAD"),
        "ref: refs/remotes/origin/master\n",
    )
    .unwrap();
    fs::write(main_repo.join("Cargo.toml"), "[package]\nname = \"shipdeck-demo\"\n").unwrap();
    fs::write(main_repo.join("AGENTS.md"), "# Demo Agents\n").unwrap();

    let wt_admin = main_repo.join(".git/worktrees/feat-attach");
    fs::create_dir_all(&wt_admin).unwrap();
    fs::create_dir_all(&wt_branch).unwrap();
    fs::write(wt_branch.join(".git"), format!("gitdir: {}\n", wt_admin.display())).unwrap();
    fs::write(wt_admin.join("commondir"), "../..\n").unwrap();
    fs::write(
        wt_admin.join("gitdir"),
        format!("{}\n", wt_branch.join(".git").display()),
    )
    .unwrap();
    fs::write(wt_admin.join("HEAD"), "ref: refs/heads/feat/attach-local-repo\n").unwrap();
    fs::write(wt_branch.join("Cargo.toml"), "[package]\nname = \"shipdeck-demo\"\n").unwrap();
    fs::write(wt_branch.join("AGENTS.md"), "# Demo Agents\n").unwrap();

    let mut harness = new_test_harness(&tmp);
    harness.run();

    // Start a brand-new Normal Mode mission (no saved repo selected -> optional!)
    harness.get_by_label("+ New Mission").click();
    harness.run();
    harness.get_by_label("Normal Mode").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step1Repo)
    );
    assert!(harness.query_by_label("Local Repo Folder").is_some());

    // Enter local repo path and click Attach
    harness.state_mut().wizard_state.attached_repo_path_buf = main_repo.display().to_string();
    harness.run();
    harness.get_by_label("Attach local repo folder").scroll_to_me();
    harness.run();
    harness.get_by_label("Attach local repo folder").click();
    harness.run();

    // Verify main checkout is initially active and reflected in sidebar
    let mission_id = harness.state().selected_mission_id.unwrap();
    {
        let mission = harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == mission_id)
            .unwrap();
        assert_eq!(mission.attached_repo_display_name(), Some("shipdeck-demo"));
        assert_eq!(mission.branch, "master");
        assert!(mission.worktree_path.is_none());
    }
    assert!(
        harness
            .query_by_label("Mission: master (shipdeck-demo, GIT master, Active)")
            .is_some(),
        "Sidebar card should display attached repo name and GIT branch badge"
    );

    // Choose the detected linked worktree target on Step 1
    let wt_card_label = format!(
        "Select target WORKTREE: feat/attach-local-repo ({})",
        wt_branch.display()
    );
    harness.get_by_label(wt_card_label.as_str()).scroll_to_me();
    harness.run();
    harness.get_by_label(wt_card_label.as_str()).click();
    harness.run();

    {
        let mission = harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == mission_id)
            .unwrap();
        assert_eq!(mission.branch, "feat/attach-local-repo");
        assert_eq!(mission.base_branch, "master");
        assert!(mission.worktree_path.is_some());
    }
    assert!(
        harness
            .query_by_label(
                "Mission: feat/attach-local-repo (shipdeck-demo, WT feat/attach-local-repo, Active)"
            )
            .is_some(),
        "Sidebar card should update to show WT badge and worktree branch"
    );

    // Proceed to Step 2 -> add a requirement -> Step 3 prompt includes attached worktree info
    harness.get_by_label("Next: Plan").scroll_to_me();
    harness.run();
    harness.get_by_label("Next: Plan").click();
    harness.run();
    harness.state_mut().wizard_state.new_extra_check =
        "Verify worktree prompt output".to_string();
    harness.run();
    harness.get_by_label("Add").scroll_to_me();
    harness.run();
    harness.get_by_label("Add").click();
    harness.run();
    harness.get_by_label("Next: Prompt").scroll_to_me();
    harness.run();
    harness.get_by_label("Next: Prompt").click();
    harness.run();

    {
        let compiled = harness.state().compiled_selected().unwrap();
        assert!(compiled.mission_md.contains("Working Directory (Worktree)"));
        assert!(compiled.mission_md.contains("feat/attach-local-repo"));
        assert!(compiled.mission_md.contains("`AGENTS.md`"));
        assert!(compiled.one_liner.contains("shipdeck-demo"));
        assert!(compiled.one_liner.contains("Worktree:"));
    }

    // Return to Step 1 and detach -> reverts cleanly because local repo is optional
    harness.get_by_label("1. Repo").click();
    harness.run();
    harness.get_by_label("Detach local repo folder").scroll_to_me();
    harness.run();
    harness.get_by_label("Detach local repo folder").click();
    harness.run();

    {
        let mission = harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == mission_id)
            .unwrap();
        assert!(!mission.has_attached_local_repo());
    }
    assert!(
        harness
            .query_by_label("Mission: Verify worktree prompt output (No repo, Active)")
            .is_some(),
        "Sidebar card should revert cleanly after detaching local repo"
    );
    harness.check_accessibility();
}

#[test]
fn scrolling_stops_at_content_edges_without_rubber_banding() {
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        let ctx = egui::Context::default();
        shipdeck::ui::theme::apply_theme(&ctx, mode);

        let egui_theme = match mode {
            ThemeMode::Dark => egui::Theme::Dark,
            ThemeMode::Light => egui::Theme::Light,
        };
        let style = ctx.style_of(egui_theme);

        // Overscroll stretch + spring-back must stay off so scrolling stops
        // hard at the first/last item instead of "keeping going" past the end.
        assert!(
            !style.spacing.scroll.kinetic.rubber_band,
            "{mode:?}: rubber-banding must be disabled app-wide"
        );
        // Touch-drag releases coast briefly (`UIScrollView` `.fast` ≈ 0.1 s,
        // `.normal` ≈ 0.5 s): keep the glide short and controlled.
        assert_eq!(style.spacing.scroll.kinetic.decay_time, 0.25);
        // The overlay scrollbar itself must stay in place.
        assert_eq!(style.spacing.scroll.bar_width, 7.0);
    }
}

#[test]
fn snooze_clock_menu_preset_snoozes_and_wakes_mission() {
    let tmp = TempDir::new("snooze_clock_menu");
    let mut harness = new_test_harness(&tmp);
    harness.run();

    let mission_id = harness.state().data.missions[0].id;
    let title = "Stripe webhook idempotency & replay guard";
    let clock_label = format!("Snooze mission: {title}");
    assert!(
        harness.query_by_label(&clock_label).is_some(),
        "Selected active mission should expose a snooze clock next to the 3-dots menu"
    );

    // Opening the clock shows the snooze dropdown, not the custom modal.
    harness.get_by_label(&clock_label).click();
    harness.run();
    assert_eq!(
        harness.state().left_rail_state.open_snooze_menu_mission_id,
        Some(mission_id)
    );
    assert!(!harness.state().custom_snooze_modal.is_open());
    assert!(
        harness
            .query_by_role_and_label(egui::accesskit::Role::MenuItem, "In 1 hour")
            .is_some()
    );

    // Clicking a preset snoozes immediately and closes the menu.
    harness
        .get_by_role_and_label(egui::accesskit::Role::MenuItem, "In 1 hour")
        .click();
    harness.run_steps(2);
    let until = harness
        .state()
        .data
        .missions
        .iter()
        .find(|m| m.id == mission_id)
        .and_then(|m| m.snoozed_until)
        .expect("mission should be snoozed");
    assert!(until > jiff::Timestamp::now());
    assert!(!harness.state().left_rail_state.is_snooze_menu_open());
    assert!(
        harness.query_by_label("Active 2").is_some(),
        "Active count should drop by one after snoozing"
    );
    assert!(
        harness.query_by_label("Snoozed missions (1)").is_some(),
        "Collapsed Snoozed shelf should appear below the active list"
    );

    // Expand the shelf and select the snoozed mission.
    harness.get_by_label("Snoozed missions (1)").click();
    harness.run();
    assert!(harness.state().left_rail_state.snoozed_section_expanded);
    let snoozed_card_label = format!("Mission: {title} (acme-api-rust, Snoozed)");
    harness.get_by_label(&snoozed_card_label).click();
    harness.run();

    // Its clock menu now offers Wake now.
    harness.get_by_label(&clock_label).click();
    harness.run();
    assert!(
        harness
            .query_by_role_and_label(egui::accesskit::Role::MenuItem, "Wake now")
            .is_some()
    );
    harness
        .get_by_role_and_label(egui::accesskit::Role::MenuItem, "Wake now")
        .click();
    harness.run_steps(2);

    let woken = harness
        .state()
        .data
        .missions
        .iter()
        .find(|m| m.id == mission_id)
        .unwrap();
    assert!(woken.snoozed_until.is_none());
    assert!(
        harness.query_by_label("Active 3").is_some(),
        "Waking the mission should restore the Active count"
    );
    assert!(harness.query_by_label("Snoozed missions (1)").is_none());
    harness.check_accessibility();
}

#[test]
fn snooze_custom_option_opens_modal_and_supports_duration_and_datetime() {
    let tmp = TempDir::new("snooze_custom_modal");
    let mut harness = new_test_harness(&tmp);
    harness.run();

    let mission_id = harness.state().data.missions[0].id;
    let title = "Stripe webhook idempotency & replay guard";

    let clock_label = format!("Snooze mission: {title}");

    // Escape dismisses the snooze dropdown cleanly and restores focus to the
    // clock trigger that opened it.
    harness.get_by_label(&clock_label).click();
    harness.run();
    assert!(harness.state().left_rail_state.is_snooze_menu_open());
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(
        !harness.state().left_rail_state.is_snooze_menu_open(),
        "Escape should dismiss the snooze dropdown"
    );
    assert!(
        harness.get_by_label(&clock_label).is_focused(),
        "Escape from the snooze dropdown should restore focus to the clock trigger"
    );
    harness.check_accessibility();

    harness.get_by_label(&clock_label).click();
    harness.run();
    harness
        .get_by_role_and_label(egui::accesskit::Role::MenuItem, "Custom…")
        .click();
    harness.run();
    assert!(harness.state().custom_snooze_modal.is_open());
    assert!(!harness.state().left_rail_state.is_snooze_menu_open());

    // Invalid date/time keeps the modal open with an inline error.
    harness.state_mut().custom_snooze_modal.date_input = "not-a-date".to_string();
    harness.run();
    harness.get_by_label("Snooze").click();
    harness.run();
    assert!(harness.state().custom_snooze_modal.is_open());
    assert!(harness.state().custom_snooze_modal.error.is_some());

    // Switch to Duration mode and submit a valid 2-hour snooze.
    harness.get_by_label("Duration").click();
    harness.run();
    assert_eq!(
        harness.state().custom_snooze_modal.mode,
        shipdeck::snooze::CustomSnoozeMode::Duration
    );
    harness.state_mut().custom_snooze_modal.duration_amount = "2".to_string();
    harness.state_mut().custom_snooze_modal.duration_unit =
        shipdeck::snooze::DurationUnit::Hours;
    harness.run();
    harness.get_by_label("Snooze").click();
    harness.run_steps(2);

    assert!(!harness.state().custom_snooze_modal.is_open());
    let duration_until = harness
        .state()
        .data
        .missions
        .iter()
        .find(|m| m.id == mission_id)
        .unwrap()
        .snoozed_until
        .expect("duration snooze should set snoozed_until");

    // Reopen Custom… on the snoozed card and submit a valid future date & time.
    harness.state_mut().sidebar_filter = SidebarFilter::Active;
    harness.state_mut().left_rail_state.snoozed_section_expanded = true;
    harness.state_mut().selected_mission_id = Some(mission_id);
    harness.run();
    harness.get_by_label(&clock_label).click();
    harness.run();
    harness
        .get_by_role_and_label(egui::accesskit::Role::MenuItem, "Custom…")
        .click();
    harness.run();
    assert!(harness.state().custom_snooze_modal.is_open());
    assert_eq!(
        harness.state().custom_snooze_modal.mode,
        shipdeck::snooze::CustomSnoozeMode::DateTime
    );

    // Pick a deterministic future wall-clock time: local noon two days out,
    // which is always a valid (non-DST-gap) instant.
    let future_date = jiff::ZonedDateTime::now()
        .date()
        .checked_add(jiff::Span::new().days(2))
        .expect("future date two days out");
    let date = format!(
        "{:04}-{:02}-{:02}",
        future_date.year(),
        future_date.month(),
        future_date.day()
    );
    let time = "12:00".to_string();
    {
        let modal = &mut harness.state_mut().custom_snooze_modal;
        modal.date_input = date.clone();
        modal.time_input = time.clone();
    }
    harness.run();
    let expected =
        shipdeck::snooze::resolve_custom_date_time(&date, &time, &jiff::ZonedDateTime::now())
            .expect("future noon date/time should resolve");
    harness.get_by_label("Snooze").click();
    harness.run_steps(2);

    assert!(!harness.state().custom_snooze_modal.is_open());
    let mission = harness
        .state()
        .data
        .missions
        .iter()
        .find(|m| m.id == mission_id)
        .unwrap();
    assert_eq!(
        mission.snoozed_until,
        Some(expected),
        "Date & time submission should update snoozed_until"
    );
    assert_ne!(
        mission.snoozed_until,
        Some(duration_until),
        "A second snooze should replace the previous wake time"
    );
    harness.check_accessibility();
}

#[test]
fn expired_snooze_auto_wakes_on_frame() {
    let tmp = TempDir::new("snooze_expired_auto_wake");
    let mut harness = new_test_harness(&tmp);
    harness.run();

    let mission_id = harness.state().data.missions[1].id;
    let past = jiff::Timestamp::from_second(jiff::Timestamp::now().as_second() - 60)
        .expect("past timestamp");
    {
        let mission = harness
            .state_mut()
            .data
            .missions
            .iter_mut()
            .find(|m| m.id == mission_id)
            .unwrap();
        mission.snoozed_until = Some(past);
    }
    harness.run();

    let mission = harness
        .state()
        .data
        .missions
        .iter()
        .find(|m| m.id == mission_id)
        .unwrap();
    assert!(
        mission.snoozed_until.is_none(),
        "Expired snoozes should wake automatically on the next frame"
    );
    assert!(
        harness
            .query_by_label(
                "Mission: Accessible auth modal & keyboard focus trap (pulse-web-app, Active)"
            )
            .is_some(),
        "Auto-woken mission should be visible in the Active list"
    );
    harness.check_accessibility();
}

#[test]
fn sidebar_is_resizable_via_splitter() {
    let tmp = TempDir::new("sidebar_resizable");
    let mut harness = new_test_harness(&tmp);
    harness.run();

    // The sidebar's edge splitter ("Resize panel"); the top bar is a fixed
    // panel and declares none. The geometry filter below stays as cheap
    // insurance in case another panel ever becomes resizable.
    let edge_before = harness
        .query_all_by_role_and_label(egui::accesskit::Role::Splitter, "Resize panel")
        .find(|node| node.rect().width() < node.rect().height())
        .expect("sidebar should expose a vertical resize splitter")
        .rect()
        .right();

    {
        let splitter = harness
            .query_all_by_role_and_label(egui::accesskit::Role::Splitter, "Resize panel")
            .find(|node| node.rect().width() < node.rect().height())
            .expect("sidebar splitter should be queryable");
        splitter.increment_accesskit();
    }
    harness.run_steps(2);

    let edge_after = harness
        .query_all_by_role_and_label(egui::accesskit::Role::Splitter, "Resize panel")
        .find(|node| node.rect().width() < node.rect().height())
        .expect("sidebar splitter should persist after resizing")
        .rect()
        .right();
    assert!(
        edge_after > edge_before + 20.0,
        "Sidebar should grow wider via its resize splitter ({edge_before:?} -> {edge_after:?})"
    );
    harness.check_accessibility();
}

#[test]
fn snooze_button_lives_on_series_card_and_snoozes_whole_group() {
    let tmp = TempDir::new("snooze_series_card");
    let mut harness = new_test_harness(&tmp);
    harness.run();
    let pass1_id = harness.state().selected_mission_id.expect("selected mission");
    let title = "Stripe webhook idempotency & replay guard";

    // Create Pass 2 so the mission renders as a multi-pass series card.
    harness
        .get_by_label(&format!("Mission actions: {title}"))
        .click();
    harness.run();
    harness
        .get_by_role_and_label(egui::accesskit::Role::MenuItem, "New Pass")
        .click();
    harness.run();
    let pass2_id = harness.state().selected_mission_id.expect("pass 2 selected");

    // The snooze button lives on the whole series card, not on each pass row.
    assert!(
        harness
            .query_by_label(&format!("Snooze mission: {title} — Pass 2"))
            .is_none(),
        "Pass sub-items should not carry their own snooze button"
    );
    let clock_label = format!("Snooze mission: {title}");
    assert!(
        harness.query_by_label(&clock_label).is_some(),
        "The series card header should expose the snooze clock for the whole group"
    );

    // Snoozing from the series card applies to the group's active pass.
    harness.get_by_label(&clock_label).click();
    harness.run();
    assert_eq!(
        harness.state().left_rail_state.open_snooze_menu_mission_id,
        Some(pass2_id)
    );
    harness
        .get_by_role_and_label(egui::accesskit::Role::MenuItem, "In 1 hour")
        .click();
    harness.run_steps(2);

    let (pass1, pass2) = {
        let missions = &harness.state().data.missions;
        let find = |id| missions.iter().find(|m| m.id == id).unwrap();
        (find(pass1_id), find(pass2_id))
    };
    assert!(
        pass2.snoozed_until.is_some_and(|until| until > jiff::Timestamp::now()),
        "The group's active pass should be snoozed"
    );
    assert!(
        pass1.snoozed_until.is_none(),
        "Done passes in the group stay untouched"
    );
    assert!(
        harness.query_by_label("Active 2").is_some(),
        "Snoozing the group should drop it from the Active list"
    );
    assert!(
        harness.query_by_label("Snoozed missions (1)").is_some(),
        "The snoozed group should appear in the Snoozed shelf"
    );

    // The snoozed status chip on the pass row aligns to the row's right edge,
    // matching where the "Done" status renders.
    harness.get_by_label("Snoozed missions (1)").click();
    harness.run();
    {
        let row = harness
            .get_by_label(&format!("Mission: {title} — Pass 2 (acme-api-rust, Snoozed)"))
            .rect();
        // The countdown label drifts between "1h" and "59m" with wall-clock
        // time, so match any "Snoozed …" text living inside the pass row.
        let chip = harness
            .query_all_by_label_contains("Snoozed ")
            .find(|node| row.contains(node.rect().center()))
            .expect("pass row should show a snoozed status chip")
            .rect();
        assert!(
            chip.right() > row.right() - 40.0,
            "Snoozed status chip should hug the pass row's right edge ({chip:?} in {row:?})"
        );
    }

    // Wake the whole group from the series card in the shelf.
    harness
        .get_by_label(&format!("Mission: {title} — Pass 2 (acme-api-rust, Snoozed)"))
        .click();
    harness.run();
    harness.get_by_label(&clock_label).click();
    harness.run();
    assert!(
        harness
            .query_by_role_and_label(egui::accesskit::Role::MenuItem, "Wake now")
            .is_some(),
        "Snoozed group should offer Wake now from its card"
    );
    harness
        .get_by_role_and_label(egui::accesskit::Role::MenuItem, "Wake now")
        .click();
    harness.run_steps(2);

    let pass2 = harness
        .state()
        .data
        .missions
        .iter()
        .find(|m| m.id == pass2_id)
        .unwrap();
    assert!(pass2.snoozed_until.is_none(), "Waking should clear the snooze");
    assert!(
        harness.query_by_label("Active 3").is_some(),
        "Waking the group should restore the Active count"
    );
    assert!(harness.query_by_label("Snoozed missions (1)").is_none());
    harness.check_accessibility();
}
