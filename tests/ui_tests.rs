use std::fs;
use std::path::PathBuf;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use uuid::Uuid;

use squaddeck::SquadDeckApp;
use squaddeck::app::MainView;
use squaddeck::model::{
    AgentReport, AutonomyLevel, FindingSeverity, MissionStatus, OutputTab, ReportFinding,
    ReportVerdict, ThemeMode,
};
use squaddeck::storage::StorageManager;
use squaddeck::ui::wizard::WizardStep;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("squaddeck_ui_{prefix}_{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp dir");
        Self { path: dir }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn new_test_harness(tmp: &TempDir) -> Harness<'static, SquadDeckApp> {
    let storage = StorageManager::with_root(&tmp.path);
    let app = SquadDeckApp::new(storage);
    Harness::builder()
        .with_size(egui::vec2(1360.0, 860.0))
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, app| {
                app.render_in_ui(ui);
            },
            app,
        )
}

#[test]
fn wizard_end_to_end_four_step_flow_plus_repos_and_templates() {
    let tmp = TempDir::new("wizard_e2e");
    let mut harness = new_test_harness(&tmp);

    // Seeded initial state: first non-done mission is selected (Dispatched -> opens Step 4)
    assert_eq!(harness.state().data.missions.len(), 3);
    assert_eq!(harness.state().data.repos.len(), 3);
    assert_eq!(harness.state().data.templates.len(), 5);
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step4Copy)
    );

    // Toggle Dark -> Light -> Dark
    assert_eq!(harness.state().data.settings.theme, ThemeMode::Dark);
    harness.get_by_label("Dark").click();
    harness.run();
    assert_eq!(harness.state().data.settings.theme, ThemeMode::Light);
    harness.get_by_label("Light").click();
    harness.run();
    assert_eq!(harness.state().data.settings.theme, ThemeMode::Dark);

    // 1. Click + New PR Review -> starts fresh mission on Step 1: Pick Repo
    let initial_missions = harness.state().data.missions.len();
    harness.get_by_label("+ New PR Review").click();
    harness.run();
    assert_eq!(harness.state().data.missions.len(), initial_missions + 1);
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step1Repo)
    );
    assert!(harness.query_by_label("Which repo is this PR in?").is_some());

    let new_mission_id = harness.state().selected_mission_id.expect("new mission");

    // Pick acme-api-rust repo card, then advance to Step 2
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

    harness.get_by_label("Next: PR & Branch ->").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step2PrBranch)
    );
    assert!(harness.query_by_label("Link your PR and Branch").is_some());

    // 2. Step 2: Paste PR URL -> click Auto-fill from URL -> fill branch & title -> Next
    {
        let app = harness.state_mut();
        let m = app
            .data
            .missions
            .iter_mut()
            .find(|m| m.id == new_mission_id)
            .unwrap();
        m.pr_ref = "https://github.com/org/acme-api-rust/pull/512".to_string();
    }
    harness.run();
    harness.get_by_label("Auto-fill from URL").click();
    harness.run();
    {
        let app = harness.state_mut();
        let m = app
            .data
            .missions
            .iter_mut()
            .find(|m| m.id == new_mission_id)
            .unwrap();
        assert_eq!(m.pr_ref, "#512");
        m.branch = "feat/oauth-refresh-lock".to_string();
        m.title = "PR #512: Fix OAuth token refresh race".to_string();
    }
    harness.run();

    harness.get_by_label("Next: What to Check ->").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step3Checks)
    );
    assert!(harness.query_by_label("What should your agent check?").is_some());

    // 3. Step 3: Pick template, toggle Focus Chips, add Extra Check, mute a subagent, advance to Step 4
    harness
        .get_by_label("Select Template: Bugfix & Regression Hunter")
        .click();
    harness.run();

    harness.get_by_label("+ Security Scan").click();
    harness.run();
    harness.get_by_label("+ Edge Cases").click();
    harness.run();

    harness.get_by_label("Add Extra Check").click();
    harness.run();
    harness.state_mut().wizard_state.new_extra_check =
        "Confirm single-flight lock prevents duplicate refresh calls".to_string();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(3);

    // Expand subagent customization and turn one agent Off
    harness
        .get_by_label("Customize subagents for this PR v")
        .click();
    harness.run();
    harness
        .get_all_by_label("On")
        .next()
        .expect("On button for first subagent")
        .click();
    harness.run();

    let next_gen = harness.get_by_label("Next: Generate Prompt ->");
    next_gen.scroll_to_me();
    harness.run();
    harness.get_by_label("Next: Generate Prompt ->").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step4Copy)
    );
    assert!(
        harness
            .query_by_label("Ready! Copy & Paste to Your Agent")
            .is_some()
    );

    // 4. Step 4: Switch Autonomy -> switch Prompt Mode -> Copy Prompt -> Mark PR Done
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
                .contains("Confirm single-flight lock prevents duplicate refresh calls")
        );
    }

    harness.get_by_label("Guided").click();
    harness.run();

    harness.get_by_label("Full Prompt").click();
    harness.run();
    assert_eq!(harness.state().output_tab, OutputTab::FullPrompt);
    harness.get_by_label("Short Copy-Paste (Recommended)").click();
    harness.run();
    assert_eq!(harness.state().output_tab, OutputTab::OneLiner);

    let copy_label = format!(
        "Copy Prompt for My Agent  ({})",
        squaddeck::ui::widgets::shortcut_label("Enter")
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
        "Mark PR Done  ({})",
        squaddeck::ui::widgets::shortcut_label("D")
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
    assert_eq!(harness.state().data.stats.cleared_today, 1);
    assert_eq!(harness.state().data.stats.streak_days, 1);

    // 5. Visit My Repos & test plain-English verification chip + Back to PR
    harness.get_by_label("My Repos (3)").click();
    harness.run();
    assert_eq!(harness.state().main_view, MainView::Repos);
    assert!(harness.query_by_label("Repository Settings").is_some());

    harness.get_by_label("+ UI/E2E smoke").click();
    harness.run();
    assert!(
        harness.state().data.repos[0]
            .verification_notes
            .contains("UI/E2E smoke")
    );

    harness.get_by_label("<- Back to PR").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step4Copy)
    );

    // 6. Visit My Templates & test Back to PR
    harness.get_by_label("My Templates (5)").click();
    harness.run();
    assert_eq!(harness.state().main_view, MainView::Templates);
    assert!(harness.query_by_label("Agents in this Template").is_some());

    harness.get_by_label("<- Back to PR").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step4Copy)
    );
}

#[test]
fn command_palette_opens_filters_and_navigates() {
    let tmp = TempDir::new("palette");
    let mut harness = new_test_harness(&tmp);

    assert!(!harness.state().command_palette.is_open);

    // Open via Cmd/Ctrl+K
    harness
        .ctx
        .input_mut(|i| i.modifiers = egui::Modifiers::COMMAND);
    harness.key_press(egui::Key::K);
    harness.run();
    assert!(harness.state().command_palette.is_open);

    harness.state_mut().command_palette.query = "repos".to_string();
    harness.step();
    assert!(harness.query_by_label("Open My Repos").is_some());

    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(!harness.state().command_palette.is_open);
}

#[test]
fn mcp_server_view_via_mcp_tab_and_agent_reports() {
    let tmp = TempDir::new("mcp_ui");
    let mut harness = new_test_harness(&tmp);

    // 1. Navigate to MCP Server view from left rail
    harness.get_by_label("MCP Server").click();
    harness.run();
    assert_eq!(harness.state().main_view, MainView::McpServer);
    assert!(harness.query_by_label("Background Server Status").is_some());
    assert!(harness.query_by_label("Connect Your Agent").is_some());
    assert!(harness.query_by_label("Live Server Logs").is_some());

    // Return to active PR wizard (Step 4)
    harness.get_by_label("<- Back to PR").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step4Copy)
    );

    // 2. Switch to "Via MCP" output tab
    harness.get_by_label("Via MCP").click();
    harness.run();
    assert_eq!(harness.state().output_tab, OutputTab::Mcp);

    // 3. Attach an AgentReport to the selected mission and verify it renders on Step 4
    let sel_id = harness.state().selected_mission_id.expect("selected mission");
    {
        let app = harness.state_mut();
        let m = app.data.missions.iter_mut().find(|m| m.id == sel_id).unwrap();
        m.reports.push(AgentReport {
            agent: "Claude Code".to_string(),
            verdict: ReportVerdict::Approve,
            summary: "All webhook idempotency guards verified.".to_string(),
            findings: vec![ReportFinding {
                severity: FindingSeverity::Minor,
                title: "Consider adding metric counter".to_string(),
                file: Some("src/webhooks.rs".to_string()),
                line: Some(42),
                details: "Track duplicate deliveries in Prometheus.".to_string(),
            }],
            ..Default::default()
        });
    }
    harness.run();

    assert!(harness.query_by_label("Agent Reports").is_some());
    assert!(harness.query_by_label("Claude Code").is_some());
    assert!(
        harness
            .query_by_label("All webhook idempotency guards verified.")
            .is_some()
    );
    assert!(
        harness
            .query_by_label("Consider adding metric counter")
            .is_some()
    );
}

#[test]
fn step2_worktree_picker_selects_worktree_and_branch() {
    let tmp = TempDir::new("worktree_ui");
    let mut harness = new_test_harness(&tmp);

    let main_path = PathBuf::from("/tmp/fake-acme-main");
    let wt_path = PathBuf::from("/tmp/fake-acme-payments-wt");

    let mission_id = harness.state().selected_mission_id.expect("selected mission");
    {
        let app = harness.state_mut();
        app.data.repos[0].local_path = Some(main_path.clone());
        let m = app
            .data
            .missions
            .iter_mut()
            .find(|m| m.id == mission_id)
            .unwrap();
        m.repo_id = Some(app.data.repos[0].id);
        m.branch.clear();
        m.worktree_path = None;
        app.worktrees_cache.insert(
            main_path.clone(),
            Ok(vec![
                squaddeck::git_probe::WorktreeInfo {
                    path: wt_path.clone(),
                    head: Some("1234567890abcdef".to_string()),
                    branch: Some("feat/payments-wt".to_string()),
                    is_detached: false,
                    is_bare: false,
                    is_main: false,
                    is_prunable: false,
                },
                squaddeck::git_probe::WorktreeInfo {
                    path: main_path.clone(),
                    head: Some("abcdef1234567890".to_string()),
                    branch: Some("main".to_string()),
                    is_detached: false,
                    is_bare: false,
                    is_main: true,
                    is_prunable: false,
                },
            ]),
        );
        app.main_view = MainView::Wizard(WizardStep::Step2PrBranch);
    }
    harness.run();

    // Linked worktree pill is shown and clicking it sets both worktree_path and branch
    harness
        .get_by_label("feat/payments-wt · fake-acme-payments-wt")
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
        assert_eq!(m.worktree_path.as_ref(), Some(&wt_path));
        assert_eq!(m.branch, "feat/payments-wt");
    }
    assert!(harness.query_by_label("WORKTREE").is_some());

    // Clicking Clear removes the worktree override
    harness.get_by_label("Clear").click();
    harness.run();
    {
        let m = harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == mission_id)
            .unwrap();
        assert!(m.worktree_path.is_none());
    }
}

