use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use uuid::Uuid;

use shipdeck::ShipDeckApp;
use shipdeck::app::MainView;
use shipdeck::model::{
    AutonomyLevel, DispatchStyle, Mission, MissionMode, MissionStatus, ModelHint,
    OrchestrationTemplate, RepoCommands, RepoProfile, StageKind, SubagentStep, ThemeMode,
};
use shipdeck::storage::{AppData, StorageManager};
use shipdeck::ui::wizard::WizardStep;

fn make_audit_step(name: &str, badge: &str, wave: u8) -> SubagentStep {
    SubagentStep {
        id: Uuid::new_v4(),
        blueprint_id: None,
        name: name.to_string(),
        role: format!("{name} Specialist"),
        badge_code: badge.to_string(),
        accent_hex: "#7C5CFF".to_string(),
        wave,
        stage_kind: if wave >= 3 {
            StageKind::VerifierLoop
        } else {
            StageKind::Parallel
        },
        model_hint: ModelHint::Balanced,
        model_name: String::new(),
        effort: String::new(),
        objective: format!("Execute {name} duties in {{{{REPO_NAME}}}}."),
        output_contract: "Concise verified report.".to_string(),
        guardrails: "Verify directly in source.".to_string(),
        can_edit_files: wave == 2,
        max_iterations: 1,
        ..Default::default()
    }
}

fn sample_audit_app_data() -> AppData {
    let tpl_review_id = Uuid::new_v4();
    let tpl_build_id = Uuid::new_v4();
    let tpl_guard_id = Uuid::new_v4();
    let repo_rust_id = Uuid::new_v4();
    let repo_web_id = Uuid::new_v4();
    let repo_infra_id = Uuid::new_v4();
    let now = jiff::Timestamp::now();

    let templates = vec![
        OrchestrationTemplate {
            id: tpl_build_id,
            name: "Plan, Build & Verify".to_string(),
            slug: "plan-build-verify".to_string(),
            description: "Plan -> implement -> verify gate.".to_string(),
            category: "Build".to_string(),
            orchestrator_system_directive: "Plan, implement, and verify work in {{REPO_NAME}}."
                .to_string(),
            steps: vec![
                make_audit_step("Codebase Planner", "PLAN", 1),
                make_audit_step("Feature Implementer", "IMPL", 2),
                make_audit_step("Final Gate Verifier", "GATE", 3),
            ],
            final_output_contract: "Summary + checks.".to_string(),
            is_sample: false,
        },
        OrchestrationTemplate {
            id: tpl_review_id,
            name: "Deep PR Review Squad".to_string(),
            slug: "deep-pr-review".to_string(),
            description: "Multi-angle review squad.".to_string(),
            category: "Review".to_string(),
            orchestrator_system_directive: "Review changes in {{REPO_NAME}}.".to_string(),
            steps: vec![
                make_audit_step("Diff Cartographer", "DIFF", 1),
                make_audit_step("Security & Auth Auditor", "SEC", 1),
                make_audit_step("Final Gate Verifier", "GATE", 3),
            ],
            final_output_contract: "Ship decision + checks.".to_string(),
            is_sample: false,
        },
        OrchestrationTemplate {
            id: Uuid::new_v4(),
            name: "Bugfix & Regression Hunter".to_string(),
            slug: "bugfix-hunter".to_string(),
            description: "Repro -> minimal patch -> verifier.".to_string(),
            category: "Bugfix".to_string(),
            orchestrator_system_directive: "Fix bug in {{REPO_NAME}}.".to_string(),
            steps: vec![
                make_audit_step("Repro Tracer", "BUG", 1),
                make_audit_step("Patch Author", "FIX", 2),
            ],
            final_output_contract: "Root cause + regression proof.".to_string(),
            is_sample: false,
        },
        OrchestrationTemplate {
            id: Uuid::new_v4(),
            name: "Feature Verification Loop".to_string(),
            slug: "feature-verification".to_string(),
            description: "Spec audit + tests.".to_string(),
            category: "Verification".to_string(),
            orchestrator_system_directive: "Verify feature in {{REPO_NAME}}.".to_string(),
            steps: vec![make_audit_step("Spec Auditor", "SPEC", 1)],
            final_output_contract: "Requirement ledger.".to_string(),
            is_sample: false,
        },
        OrchestrationTemplate {
            id: Uuid::new_v4(),
            name: "Quick 2-Min Sanity Check".to_string(),
            slug: "quick-sanity".to_string(),
            description: "Fast diff scout + checks.".to_string(),
            category: "Quick".to_string(),
            orchestrator_system_directive: "Quick sanity check on {{REPO_NAME}}.".to_string(),
            steps: vec![make_audit_step("Fast Diff Scout", "FAST", 1)],
            final_output_contract: "PASS/FAIL table.".to_string(),
            is_sample: false,
        },
        OrchestrationTemplate {
            id: tpl_guard_id,
            name: "Refactor & Architecture Guard".to_string(),
            slug: "refactor-guard".to_string(),
            description: "Boundary & compatibility guard.".to_string(),
            category: "Architecture".to_string(),
            orchestrator_system_directive: "Guard architecture in {{REPO_NAME}}.".to_string(),
            steps: vec![make_audit_step("Boundary Check", "ARCH", 1)],
            final_output_contract: "Architecture verdict.".to_string(),
            is_sample: false,
        },
    ];

    let repos = vec![
        RepoProfile {
            id: repo_rust_id,
            name: "acme-api-rust".to_string(),
            slug: "acme-api-rust".to_string(),
            tech_stack: vec!["Rust".into(), "Axum".into(), "SQLx".into()],
            conventions: "Typed errors; zero unwrap() in handlers.".to_string(),
            verification_notes: "Run workspace test suite and linter.".to_string(),
            commands: RepoCommands::default(),
            default_template_id: Some(tpl_review_id),
            ..Default::default()
        },
        RepoProfile {
            id: repo_web_id,
            name: "pulse-web-app".to_string(),
            slug: "pulse-web-app".to_string(),
            tech_stack: vec!["TypeScript".into(), "React".into()],
            default_template_id: Some(tpl_build_id),
            ..Default::default()
        },
        RepoProfile {
            id: repo_infra_id,
            name: "infra-k8s-gitops".to_string(),
            slug: "infra-k8s-gitops".to_string(),
            tech_stack: vec!["Kubernetes".into()],
            default_template_id: Some(tpl_guard_id),
            ..Default::default()
        },
    ];

    let missions = vec![
        Mission {
            id: Uuid::new_v4(),
            title: "Stripe webhook idempotency & replay guard".to_string(),
            repo_id: Some(repo_rust_id),
            template_id: Some(tpl_review_id),
            status: MissionStatus::Dispatched,
            dispatch_style: DispatchStyle::StrictVerifier,
            autonomy: AutonomyLevel::Strict,
            mode: MissionMode::Normal,
            created_at: now,
            dispatched_at: Some(now),
            ..Default::default()
        },
        Mission {
            id: Uuid::new_v4(),
            title: "Accessible auth modal & keyboard focus trap".to_string(),
            repo_id: Some(repo_web_id),
            template_id: Some(tpl_build_id),
            status: MissionStatus::Queued,
            dispatch_style: DispatchStyle::Concise,
            autonomy: AutonomyLevel::Guided,
            mode: MissionMode::Normal,
            created_at: now,
            ..Default::default()
        },
        Mission {
            id: Uuid::new_v4(),
            title: "Staging-to-prod ingress rate-limit & PDB rollout".to_string(),
            repo_id: Some(repo_infra_id),
            template_id: Some(tpl_guard_id),
            status: MissionStatus::Reviewing,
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
        let dir = std::env::temp_dir().join(format!("shipdeck_vis_{prefix}_{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp dir");
        Self { path: dir }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn save_shot(harness: &mut Harness<'_, ShipDeckApp>, out_dir: &Path, filename: &str) {
    harness.run_steps(2);
    let img = harness.render().expect("wgpu render failed");
    let path = out_dir.join(filename);
    img.save(&path).expect("save screenshot png");
}

#[test]
#[ignore]
fn render_all_views_screenshots() {
    let tmp = TempDir::new("v2_shots");
    let out_dir = PathBuf::from("/tmp/shipdeck_v2_shots");
    if out_dir.exists() {
        let _ = fs::remove_dir_all(&out_dir);
    }
    fs::create_dir_all(&out_dir).expect("create /tmp/shipdeck_v2_shots");

    let storage = StorageManager::with_root(&tmp.path);
    storage
        .save_all(&sample_audit_app_data())
        .expect("seed visual audit fixture");
    let app = ShipDeckApp::new(storage);

    let mut harness = Harness::builder()
        .with_size(egui::vec2(1360.0, 860.0))
        .with_accessibility_check(false)
        .wgpu()
        .build_ui_state(
            |ui, app| {
                app.render_in_ui(ui);
            },
            app,
        );

    // 0a. Home multi-app launcher screen
    harness.run_steps(2);
    harness.remove_cursor();
    save_shot(&mut harness, &out_dir, "00_home_apps.png");

    // 0b. PortsConfig sub-app
    harness.get_by_label("Open PortsConfig").click();
    harness.run_steps(2);
    harness.remove_cursor();
    save_shot(&mut harness, &out_dir, "00b_ports_config.png");

    // Enter SquadDeck sub-app
    harness.get_by_label("Switch to SquadDeck").click();
    harness.run_steps(2);

    // 1. Step 1: Select Repo (+ New Mission -> Normal Mode)
    harness.get_by_label("+ New Mission").click();
    harness.run_steps(2);
    harness.get_by_label("Normal Mode").click();
    harness.run_steps(2);
    harness.remove_cursor();
    save_shot(&mut harness, &out_dir, "01_step1_pick_repo.png");

    // 1b. Step 1: + Add Repo expanded showing live WYSIWYG formatting (zero raw Markdown!)
    harness.get_by_label("+ Add Repo").click();
    harness.run();
    harness.state_mut().wizard_state.new_repo_name = "payments-api".to_string();
    harness.state_mut().wizard_state.new_repo_guidance =
        "## Before Merging\n- Run `cargo test` and verify **idempotency** keys\n- [ ] Check *auth/middleware.rs* for token expiry\n- [x] Confirm SQLx migrations are reversible\n> Never leave `.unwrap()` in request handlers"
            .to_string();
    harness.run();
    harness.get_by_label("New Repo Verification Guidance").scroll_to_me();
    harness.run();
    harness.get_by_label("New Repo Verification Guidance").click();
    harness.run();
    harness.remove_cursor();
    save_shot(&mut harness, &out_dir, "01b_step1_add_repo_rich_editor.png");

    // Reset & collapse Add Repo before clicking repo card
    harness.state_mut().wizard_state.new_repo_name.clear();
    harness.state_mut().wizard_state.new_repo_guidance.clear();
    harness.get_by_label("- Close").click();
    harness.run();
    harness.get_by_label("Select Repo: acme-api-rust").scroll_to_me();
    harness.run();

    // 2. Clicking a repo card jumps straight to Step 2: Checks
    harness.get_by_label("Select Repo: acme-api-rust").click();
    harness.run_steps(2);
    harness.get_by_label("+ Security Scan").click();
    harness.get_by_label("+ Edge Cases").click();
    if let Some(m_id) = harness.state().selected_mission_id
        && let Some(m) = harness
            .state_mut()
            .data
            .missions
            .iter_mut()
            .find(|m| m.id == m_id)
    {
        m.extra_checks
            .push("Verify concurrent refresh calls share a single-flight lock.".to_string());
    }
    harness.remove_cursor();
    save_shot(&mut harness, &out_dir, "02_step2_what_to_check.png");

    // 3. Step 3: Prompt (after clicking Copy Prompt so toast + confetti show!)
    harness.get_by_label("Next: Prompt").scroll_to_me();
    harness.run();
    harness.get_by_label("Next: Prompt").click();
    harness.run();
    let copy_label = format!(
        "Copy Prompt  ({})",
        shipdeck::ui::widgets::shortcut_label("Enter")
    );
    harness.get_by_label(copy_label.as_str()).click();
    harness.step();
    harness.remove_cursor();
    for _ in 0..4 {
        thread::sleep(Duration::from_millis(24));
        harness.step();
    }
    save_shot(&mut harness, &out_dir, "03_step3_copy_and_send.png");

    // 4. Repos
    harness.get_by_label("Repos (3)").click();
    harness.remove_cursor();
    save_shot(&mut harness, &out_dir, "04_my_repos.png");

    // 5. Templates
    harness.get_by_label("Templates (6)").click();
    harness.remove_cursor();
    save_shot(&mut harness, &out_dir, "05_my_templates.png");

    // 6. Step 3 Light Mode
    harness.state_mut().data.settings.theme = ThemeMode::Light;
    harness.state_mut().main_view = MainView::Wizard(WizardStep::Step3Copy);
    harness.remove_cursor();
    save_shot(&mut harness, &out_dir, "06_step3_light_mode.png");
}
