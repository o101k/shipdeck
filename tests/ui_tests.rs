use std::fs;
use std::path::PathBuf;

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use uuid::Uuid;

use squaddeck::app::MainView;
use squaddeck::model::{
    AgentReport, AutonomyLevel, FindingSeverity, MissionMode, MissionStatus, OutputTab,
    ReportFinding, ReportVerdict, ThemeMode,
};
use squaddeck::storage::StorageManager;
use squaddeck::ui::left_rail::SidebarFilter;
use squaddeck::ui::wizard::WizardStep;
use squaddeck::{ActiveApp, SquadDeckApp};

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

fn new_home_harness(tmp: &TempDir) -> Harness<'static, SquadDeckApp> {
    let storage = StorageManager::with_root(&tmp.path);
    let app = SquadDeckApp::new(storage);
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

fn new_test_harness(tmp: &TempDir) -> Harness<'static, SquadDeckApp> {
    let storage = StorageManager::with_root(&tmp.path);
    let mut app = SquadDeckApp::new(storage);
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

fn start_normal_pr(harness: &mut Harness<'_, SquadDeckApp>) {
    harness.get_by_label("+ New PR").click();
    harness.run();
    assert!(
        harness.state().new_pr_modal.is_open(),
        "Clicking + New PR must open the PR mode confirmation modal"
    );
    harness.get_by_label("Normal Mode").click();
    harness.run();
    assert!(!harness.state().new_pr_modal.is_open());
}

fn start_fast_pr(harness: &mut Harness<'_, SquadDeckApp>) {
    harness.get_by_label("+ New PR").click();
    harness.run();
    assert!(
        harness.state().new_pr_modal.is_open(),
        "Clicking + New PR must open the PR mode confirmation modal"
    );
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
    assert_eq!(harness.state().data.templates.len(), 5);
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
    assert!(harness.query_by_label("Checks & Squad").is_some());

    // 2. Step 2: Pick template, toggle Focus Chips, add Extra Check, mute a subagent, advance to Step 3
    harness
        .get_by_label("Select Template: Bugfix & Regression Hunter")
        .click();
    harness.run();

    harness.get_by_label("+ Security Scan").click();
    harness.run();
    harness.get_by_label("+ Edge Cases").click();
    harness.run();

    harness.get_by_label("Add Extra Check").scroll_to_me();
    harness.run();
    harness.get_by_label("Add Extra Check").click();
    harness.run();
    harness.state_mut().wizard_state.new_extra_check =
        "Confirm single-flight lock prevents duplicate refresh calls".to_string();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(3);

    // Expand subagent customization and turn one agent Off
    harness
        .get_by_label("Subagents v")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Subagents v")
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

    let next_gen = harness.get_by_label("Next: Prompt ->");
    next_gen.scroll_to_me();
    harness.run();
    harness.get_by_label("Next: Prompt ->").click();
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
                .contains("Auto-detect the current branch, base branch, git diff, and any linked PR")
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
        "Mark Done  ({})",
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

    harness.get_by_label("<- Back").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step3Copy)
    );

    // 5. Visit My Templates & test Back to PR
    harness.get_by_label("Templates (5)").click();
    harness.run();
    assert_eq!(harness.state().main_view, MainView::Templates);
    assert!(harness.query_by_label("Agents").is_some());

    harness.get_by_label("<- Back").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step3Copy)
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
    assert!(harness.query_by_label("Repos").is_some());

    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(!harness.state().command_palette.is_open);
}

#[test]
fn step3_agent_reports_card_renders_findings() {
    let tmp = TempDir::new("agent_reports_ui");
    let mut harness = new_test_harness(&tmp);

    // Attach an AgentReport to the selected mission and verify it renders on Step 3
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

    assert!(harness.query_by_label("Reports").is_some());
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
fn step1_quick_add_repo_requires_only_name_and_jumps_to_checks() {
    let tmp = TempDir::new("quick_add_repo_ui");
    let mut harness = new_test_harness(&tmp);

    start_normal_pr(&mut harness);
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step1Repo)
    );

    harness.get_by_label("+ Add Repo").click();
    harness.run();
    assert!(harness.query_by_label("2. Local Folder (optional)").is_none());

    harness.state_mut().wizard_state.new_repo_name = "billing-worker".to_string();
    harness.run();
    harness.get_by_label("+ Run tests").click();
    harness.run();
    harness.get_by_label("Save & Next ->").click();
    harness.run();

    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step2Checks)
    );
    assert!(
        harness
            .state()
            .data
            .repos
            .iter()
            .any(|r| r.name == "billing-worker" && r.verification_notes == "Run tests")
    );
}

#[test]
fn step1_selecting_repo_applies_default_template_and_advanced_repos_keeps_slug_and_remote() {
    let tmp = TempDir::new("repo_default_tpl_ui");
    let mut harness = new_test_harness(&tmp);

    // pulse-web-app has a non-first default_template_id (Feature Verification Loop)
    let pulse_repo = harness
        .state()
        .data
        .repos
        .iter()
        .find(|r| r.name == "pulse-web-app")
        .cloned()
        .expect("pulse-web-app sample repo");
    assert!(pulse_repo.default_template_id.is_some());
    assert_ne!(
        pulse_repo.default_template_id,
        harness.state().data.templates.first().map(|t| t.id)
    );

    start_normal_pr(&mut harness);
    let new_mission_id = harness.state().selected_mission_id.expect("new mission");

    harness.get_by_label("Select Repo: pulse-web-app").click();
    harness.run();

    let mission = harness
        .state()
        .data
        .missions
        .iter()
        .find(|m| m.id == new_mission_id)
        .unwrap();
    assert_eq!(mission.repo_id, Some(pulse_repo.id));
    assert_eq!(mission.template_id, pulse_repo.default_template_id);

    // My Repos -> Advanced Options still exposes Remote URL & Slug alongside Local Folder
    harness.get_by_label("Repos (3)").click();
    harness.run();
    harness
        .get_by_label("Advanced & AGENTS.md v")
        .click();
    harness.run();
    assert!(harness.query_by_label("Remote URL").is_some());
    assert!(harness.query_by_label("Slug").is_some());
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
    harness.get_by_label("Save & Next ->").scroll_to_me();
    harness.run();
    harness.get_by_label("Save & Next ->").click();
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
        .get_by_label("Advanced & AGENTS.md v")
        .click();
    harness.run();
    assert!(
        harness.query_all_by_label("Architecture Notes").count() >= 2,
        "expected both Architecture Notes heading label and rich TextInput"
    );

    // 3. My Templates exposes rich editors for Agent Objective, Output Contract, and Guardrails
    harness.get_by_label("Templates (5)").click();
    harness.run();
    harness
        .get_all_by_label("Edit")
        .next()
        .expect("Edit button on first agent step")
        .click();
    harness.run();
    assert!(harness.query_by_label("Agent Objective").is_some());
    harness.get_by_label("Advanced v").click();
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
fn keyboard_navigation_focus_activation_and_step_shortcuts() {
    let tmp = TempDir::new("keyboard_nav_ui");
    let mut harness = new_test_harness(&tmp);

    // 1. Tab & Shift+Tab advance and reverse keyboard focus across interactive controls
    harness.key_press(egui::Key::Tab);
    harness.run();
    let first_focused = harness.ctx.memory(|m| m.focused());
    assert!(
        first_focused.is_some(),
        "pressing Tab should focus the first interactive widget"
    );

    harness.key_press(egui::Key::Tab);
    harness.run();
    let second_focused = harness.ctx.memory(|m| m.focused());
    assert!(
        second_focused.is_some() && second_focused != first_focused,
        "pressing Tab again should advance focus to the next interactive widget"
    );

    harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Tab);
    harness.run();
    let back_focused = harness.ctx.memory(|m| m.focused());
    assert_eq!(
        back_focused, first_focused,
        "Shift+Tab should move focus back to the previous widget"
    );

    // 2. Focusing a button and pressing Enter activates it (Theme toggle Dark -> Light)
    assert_eq!(harness.state().data.settings.theme, ThemeMode::Dark);
    harness.get_by_label("Dark").focus();
    harness.run();
    assert!(harness.get_by_label("Dark").is_focused());
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert_eq!(harness.state().data.settings.theme, ThemeMode::Light);

    // 3. Focusing an interactive card (Autonomy) and pressing Space activates it
    harness.get_by_label("Autonomous").focus();
    harness.run();
    assert!(harness.get_by_label("Autonomous").is_focused());
    harness.key_press(egui::Key::Space);
    harness.run();
    let sel_id = harness.state().selected_mission_id.expect("selected mission");
    assert_eq!(
        harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == sel_id)
            .unwrap()
            .autonomy,
        AutonomyLevel::Autonomous
    );

    // 3b. Focusing a stepper card and pressing Enter navigates to that wizard step
    harness.get_by_label("1. Repo").focus();
    harness.run();
    assert!(harness.get_by_label("1. Repo").is_focused());
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step1Repo)
    );

    // 4. Cmd/Ctrl+1/2/3 jump cleanly between Wizard steps
    harness
        .ctx
        .input_mut(|i| i.modifiers = egui::Modifiers::COMMAND);
    harness.key_press(egui::Key::Num1);
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step1Repo)
    );

    harness
        .ctx
        .input_mut(|i| i.modifiers = egui::Modifiers::COMMAND);
    harness.key_press(egui::Key::Num2);
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step2Checks)
    );

    harness
        .ctx
        .input_mut(|i| i.modifiers = egui::Modifiers::COMMAND);
    harness.key_press(egui::Key::Num3);
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step3Copy)
    );

    // 5. Command palette keyboard navigation with Tab / Shift+Tab / Enter
    harness
        .ctx
        .input_mut(|i| i.modifiers = egui::Modifiers::COMMAND);
    harness.key_press(egui::Key::K);
    harness.run();
    assert!(harness.state().command_palette.is_open);
    assert_eq!(harness.state().command_palette.selected_index, 0);

    harness.key_press(egui::Key::Tab);
    harness.run();
    assert_eq!(harness.state().command_palette.selected_index, 1);

    harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Tab);
    harness.run();
    assert_eq!(harness.state().command_palette.selected_index, 0);

    // Filter to "Repos" and activate via Enter
    harness.state_mut().command_palette.query = "Repos".to_string();
    harness.step();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(!harness.state().command_palette.is_open);
    assert_eq!(harness.state().main_view, MainView::Repos);

    // 6. Escape cancels guarded Delete Repo confirmation
    harness
        .get_by_label("Advanced & AGENTS.md v")
        .click();
    harness.run();
    harness.get_by_label("Delete Repo").scroll_to_me();
    harness.run();
    harness.get_by_label("Delete Repo").click();
    harness.run();
    assert!(harness.state().confirm_modal.is_open());
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(!harness.state().confirm_modal.is_open());
}

#[test]
fn accessibility_audit_passes_across_all_views_and_hover_states() {
    let tmp = TempDir::new("a11y_audit_ui");
    let mut harness = new_home_harness(&tmp);

    // Home tile screen (Dark + hover on tile)
    harness.check_accessibility();
    harness.get_by_label("Open PortsConfig").hover();
    harness.step();
    harness.check_accessibility();

    // PortsConfig sub-app + validation error state
    harness.get_by_label("Open PortsConfig").click();
    harness.run();
    harness.check_accessibility();
    harness.state_mut().ports_state.port_input = "0".to_string();
    harness.run();
    harness.get_by_label("Kill").click();
    harness.run();
    harness.check_accessibility();

    // Switch to SquadDeck via top bar
    harness.get_by_label("Switch to SquadDeck").click();
    harness.run();

    // Step 3 (Dark) + hover on primary CTA & Daily Momentum pill
    harness.check_accessibility();
    harness.get_by_label("Dark").hover();
    harness.step();
    harness.check_accessibility();

    // Step 1 + New PR Mode modal + Add Repo form with multi-block checklist in rich editor
    harness.get_by_label("+ New PR").click();
    harness.run();
    harness.check_accessibility();
    harness.get_by_label("Normal Mode").click();
    harness.run();
    harness.check_accessibility();
    harness.get_by_label("+ Add Repo").click();
    harness.run();
    harness.state_mut().wizard_state.new_repo_guidance =
        "## Checks\n- [ ] Verify auth\n- [x] Run tests".to_string();
    harness.run();
    harness.check_accessibility();

    // Step 2 + Subagents expanded + Focus chips
    harness.get_by_label("Select Repo: acme-api-rust").scroll_to_me();
    harness.run();
    harness.get_by_label("Select Repo: acme-api-rust").click();
    harness.run();
    harness
        .get_by_label("Subagents v")
        .click();
    harness.run();
    harness.check_accessibility();

    // My Repos + Advanced Options
    harness.get_by_label("Repos (3)").click();
    harness.run();
    harness
        .get_by_label("Advanced & AGENTS.md v")
        .click();
    harness.run();
    harness.check_accessibility();

    // My Templates + Expanded Agent + Advanced Step Settings (incl. Color swatches)
    harness.get_by_label("Templates (5)").click();
    harness.run();
    harness
        .get_all_by_label("Edit")
        .next()
        .expect("Edit button")
        .click();
    harness.run();
    harness.get_by_label("Advanced v").click();
    harness.run();
    assert!(harness.query_by_label("Color: Violet").is_some());
    harness.check_accessibility();

    // Command Palette open
    harness
        .ctx
        .input_mut(|i| i.modifiers = egui::Modifiers::COMMAND);
    harness.key_press(egui::Key::K);
    harness.run();
    harness.check_accessibility();
}

fn click_at(harness: &mut Harness<'_, SquadDeckApp>, pos: egui::Pos2) {
    harness.event(egui::Event::PointerMoved(pos));
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        });
    }
}

#[test]
fn tab_order_follows_visual_order_and_continues_from_clicks() {
    let tmp = TempDir::new("tab_order_and_click_anchor");
    let mut harness = new_test_harness(&tmp);
    harness.run();

    // 1. Fresh Tab traversal starts in visual left-to-right order across the Top Bar,
    //    then moves top-to-bottom into the Left Rail.
    // Also verify left-rail layout integrity: PR cards never overlap and bottom nav fits inside viewport.
    let pr_cards: Vec<egui::Rect> = harness
        .query_all_by_label_contains("PR Review: ")
        .map(|n| n.rect())
        .collect();
    assert!(pr_cards.len() >= 2, "expected at least two seeded PR cards");
    assert!(
        pr_cards[0].bottom() <= pr_cards[1].top(),
        "Selected PR card ({:?}) must not overlap the next PR card ({:?})",
        pr_cards[0],
        pr_cards[1]
    );
    let templates_btn_rect = harness.get_by_label("Templates (5)").rect();
    assert!(
        templates_btn_rect.bottom() <= harness.ctx.content_rect().bottom(),
        "My Templates nav button ({:?}) must stay within viewport bottom ({})",
        templates_btn_rect,
        harness.ctx.content_rect().bottom()
    );
    harness.key_press(egui::Key::Tab);
    harness.run();
    assert!(
        harness.get_by_label("Apps").is_focused(),
        "First Tab stop should be the leftmost top-bar switcher pill (Apps)"
    );

    harness.key_press(egui::Key::Tab);
    harness.run();
    assert!(
        harness.get_by_label("Switch to SquadDeck").is_focused(),
        "Second Tab stop should be Switch to SquadDeck"
    );

    harness.key_press(egui::Key::Tab);
    harness.run();
    assert!(
        harness.get_by_label("Switch to PortsConfig").is_focused(),
        "Third Tab stop should be Switch to PortsConfig"
    );

    harness.key_press(egui::Key::Tab);
    harness.run();
    assert!(
        harness
            .get_by_label("Daily PR review goal: 0 of 5")
            .is_focused(),
        "Fourth Tab stop should be the Daily Momentum pill"
    );

    harness.key_press(egui::Key::Tab);
    harness.run();
    assert!(
        harness.get_by_label("Focus 15:00").is_focused(),
        "Fifth Tab stop should be Focus timer"
    );

    harness.key_press(egui::Key::Tab);
    harness.run();
    assert!(
        harness.get_by_label("15m").is_focused(),
        "Sixth Tab stop should be sprint duration"
    );

    harness.key_press(egui::Key::Tab);
    harness.run();
    assert!(
        harness.get_by_label("Dark").is_focused(),
        "Seventh Tab stop should be the rightmost top-bar pill (Theme toggle)"
    );

    harness.key_press(egui::Key::Tab);
    harness.run();
    assert!(
        harness.get_by_label("+ New PR").is_focused(),
        "Next Tab stop after top bar should be + New PR at top of left rail"
    );

    // 2. Clicking an interactive control focuses it, and Tab continues to the next visual control.
    harness.get_by_label("Autonomous").click();
    harness.run();
    assert!(
        harness.get_by_label("Autonomous").is_focused(),
        "Clicking Autonomous card should focus it"
    );

    harness.key_press(egui::Key::Tab);
    harness.run();
    assert!(
        harness.get_by_label("Guided").is_focused(),
        "Tab after clicking Autonomous should focus Guided (not restart at top)"
    );

    harness.key_press(egui::Key::Tab);
    harness.run();
    assert!(
        harness.get_by_label("Strict").is_focused(),
        "Tab after Guided should focus Strict"
    );

    // 3. Clicking non-interactive space anchors Tab to the nearest control after the click.
    let heading_rect = harness
        .get_by_label("Autonomy")
        .rect();
    click_at(&mut harness, heading_rect.center());
    harness.run();
    assert!(
        harness.ctx.memory(|m| m.focused()).is_none(),
        "Clicking a non-interactive heading should clear direct widget focus"
    );

    harness.key_press(egui::Key::Tab);
    harness.run();
    assert!(
        harness.get_by_label("Autonomous").is_focused(),
        "Tab after clicking the autonomy heading should start at Autonomous, not the top bar"
    );

    // 4. Left rail bottom navigation tabs strictly top-to-bottom: My Repos -> My Templates.
    harness.get_by_label("Repos (3)").click();
    harness.run();
    assert!(harness.get_by_label("Repos (3)").is_focused());

    harness.key_press(egui::Key::Tab);
    harness.run();
    assert!(
        harness.get_by_label("Templates (5)").is_focused(),
        "Tab after My Repos should move down to My Templates"
    );

    // 5. Right-aligned page header actions tab left-to-right: + New -> Duplicate -> <- Back.
    harness.get_by_label("Templates (5)").click();
    harness.run();
    harness.get_by_label("+ New").click();
    harness.run();
    assert!(harness.get_by_label("+ New").is_focused());

    harness.key_press(egui::Key::Tab);
    harness.run();
    assert!(
        harness.get_by_label("Duplicate").is_focused(),
        "Tab after + New should move right to Duplicate"
    );

    harness.key_press(egui::Key::Tab);
    harness.run();
    assert!(
        harness.get_by_label("<- Back").is_focused(),
        "Tab after Duplicate should move right to <- Back"
    );
}

#[test]
fn workspace_form_focus_transitions_and_f6_navigation() {
    let tmp = TempDir::new("workspace_focus_transitions");
    let mut harness = new_test_harness(&tmp);
    harness.run();

    // 1. Clicking + New PR -> Normal Mode jumps focus directly to the first item of Step 1's form
    start_normal_pr(&mut harness);
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step1Repo)
    );
    assert!(
        harness
            .get_by_label("Select Repo: acme-api-rust")
            .is_focused(),
        "Starting a new PR review should immediately focus the first repo card in Step 1"
    );

    // 2. Clicking "Next: Checks ->" focuses the first item of Step 2's form (not the top bar!)
    harness
        .get_by_label("Next: Checks ->")
        .scroll_to_me();
    harness.run();
    harness.get_by_label("Next: Checks ->").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step2Checks)
    );
    assert!(
        harness
            .get_by_label("Select Template: Deep PR Review Squad")
            .is_focused(),
        "Clicking Next from Step 1 should immediately focus the first template card in Step 2"
    );

    // Tab continues sequentially inside Step 2's form
    harness.key_press(egui::Key::Tab);
    harness.run();
    assert!(
        harness
            .get_by_label("Select Template: Bugfix & Regression Hunter")
            .is_focused(),
        "Tab from first template card should advance to the second template card"
    );

    // 3. Clicking "Next: Prompt ->" focuses the first item of Step 3's form (Autonomous)
    harness
        .get_by_label("Next: Prompt ->")
        .scroll_to_me();
    harness.run();
    harness.get_by_label("Next: Prompt ->").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step3Copy)
    );
    assert!(
        harness.get_by_label("Autonomous").is_focused(),
        "Clicking Next from Step 2 should immediately focus Autonomous in Step 3"
    );

    // ArrowRight / Home / End navigate across the Autonomy composite group
    harness.key_press(egui::Key::ArrowRight);
    harness.run();
    assert!(
        harness.get_by_label("Guided").is_focused(),
        "ArrowRight on Autonomous should move focus to Guided"
    );
    harness.key_press(egui::Key::End);
    harness.run();
    assert!(
        harness.get_by_label("Strict").is_focused(),
        "End on Autonomy group should move focus to Strict"
    );
    harness.key_press(egui::Key::Home);
    harness.run();
    assert!(
        harness.get_by_label("Autonomous").is_focused(),
        "Home on Autonomy group should move focus back to Autonomous"
    );

    // 4. Clicking "<- Back" focuses Step 2's first form item; "<- Back" focuses Step 1's
    harness.get_by_label("<- Back").scroll_to_me();
    harness.run();
    harness.get_by_label("<- Back").click();
    harness.run();
    assert!(
        harness
            .get_by_label("Select Template: Deep PR Review Squad")
            .is_focused(),
        "Back to Edit from Step 3 should focus Step 2's first template card"
    );

    harness.get_by_label("<- Back").scroll_to_me();
    harness.run();
    harness.get_by_label("<- Back").click();
    harness.run();
    assert!(
        harness
            .get_by_label("Select Repo: acme-api-rust")
            .is_focused(),
        "Back from Step 2 should focus Step 1's first repo card"
    );

    // 5. Inline disclosure: + Add Repo focuses "Name", Escape closes & restores toggle
    harness.get_by_label("+ Add Repo").click();
    harness.run();
    assert!(
        harness.get_by_label("Name").is_focused(),
        "Opening + Add Repo should immediately focus the Repo Name field"
    );
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(!harness.state().wizard_state.add_repo_open);
    assert!(
        harness.get_by_label("+ Add Repo").is_focused(),
        "Pressing Escape in Add Repo form should close it and restore focus to + Add Repo"
    );

    // 6. F6 / Shift+F6 cycles between MainForm -> TopBar -> Sidebar -> MainForm (remembering focus)
    harness.key_press(egui::Key::F6);
    harness.run();
    assert!(
        harness.get_by_label("Apps").is_focused(),
        "F6 from MainForm should jump to TopBar workspace"
    );

    harness.key_press(egui::Key::F6);
    harness.run();
    assert!(
        harness.get_by_label("+ New PR").is_focused(),
        "F6 from TopBar should jump to Sidebar workspace"
    );

    harness.key_press(egui::Key::F6);
    harness.run();
    assert!(
        harness.get_by_label("+ Add Repo").is_focused(),
        "F6 from Sidebar should return to remembered control in MainForm workspace"
    );

    harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F6);
    harness.run();
    assert!(
        harness.get_by_label("+ New PR").is_focused(),
        "Shift+F6 from MainForm should move back to Sidebar workspace"
    );
}

#[test]
fn wai_aria_toolbar_roving_tabindex_and_focus_restoration() {
    let tmp = TempDir::new("roving_toolbar_and_restore");
    let mut harness = new_test_harness(&tmp);
    harness.run();

    // 1. WYSIWYG toolbar uses roving tabindex (1 single Tab stop + Arrow/Home/End navigation)
    start_normal_pr(&mut harness);
    harness.get_by_label("+ Add Repo").click();
    harness.run();
    assert!(harness.get_by_label("Name").is_focused());

    // Tab once from "Name" lands on the single toolbar Tab stop ("B")
    harness.key_press(egui::Key::Tab);
    harness.run();
    assert!(
        harness.get_by_label("B").is_focused(),
        "First Tab stop into WYSIWYG toolbar should focus the active roving tool (B)"
    );

    // ArrowRight / End / Home move within the toolbar
    harness.key_press(egui::Key::ArrowRight);
    harness.run();
    assert!(
        harness.get_by_label("I").is_focused(),
        "ArrowRight in toolbar should move roving focus from B to I"
    );
    harness.key_press(egui::Key::End);
    harness.run();
    assert!(
        harness.get_by_label("{ }").is_focused(),
        "End in toolbar should move roving focus to the last tool ({{ }})"
    );
    harness.key_press(egui::Key::Home);
    harness.run();
    assert!(
        harness.get_by_label("B").is_focused(),
        "Home in toolbar should move roving focus back to the first tool (B)"
    );

    // Tab once exits the entire 9-button toolbar directly into the text input canvas
    harness.key_press(egui::Key::Tab);
    harness.run();
    assert!(
        harness
            .get_by_label("New Repo Verification Guidance")
            .is_focused(),
        "Single Tab from toolbar should skip sibling tools and enter the rich text editor"
    );

    // 2. Command Palette restores previous focus on Escape
    harness.get_by_label("Dark").focus();
    harness.run();
    assert!(harness.get_by_label("Dark").is_focused());
    harness
        .ctx
        .input_mut(|i| i.modifiers = egui::Modifiers::COMMAND);
    harness.key_press(egui::Key::K);
    harness.run();
    assert!(harness.state().command_palette.is_open);

    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(!harness.state().command_palette.is_open);
    assert!(
        harness.get_by_label("Dark").is_focused(),
        "Closing Command Palette with Escape should restore focus to the previously focused widget"
    );

    // 3. Guarded Delete Repo focuses safe default ("Cancel") and Escape restores "Delete Repo"
    harness.get_by_label("Repos (3)").click();
    harness.run();
    harness
        .get_by_label("Advanced & AGENTS.md v")
        .click();
    harness.run();
    harness.get_by_label("Delete Repo").scroll_to_me();
    harness.run();
    harness.get_by_label("Delete Repo").click();
    harness.run();
    assert!(harness.state().confirm_modal.is_open());
    assert!(
        harness.get_by_label("Cancel").is_focused(),
        "Opening destructive Delete Repo confirmation should focus the safe Cancel button"
    );
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(!harness.state().confirm_modal.is_open());
    assert!(
        harness.get_by_label("Delete Repo").is_focused(),
        "Pressing Escape to cancel Delete Repo should restore focus to Delete Repo"
    );

    harness.check_accessibility();
}

#[test]
fn animations_interpolate_smoothly_and_settle_across_all_views() {
    let tmp = TempDir::new("animations_enabled_ui");
    let storage = StorageManager::with_root(&tmp.path);
    let app = SquadDeckApp::new(storage);
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1360.0, 860.0))
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(90)
        .with_accessibility_check(true)
        .build_ui_state(
            |ui, app| {
                app.render_in_ui(ui);
            },
            app,
        );

    // Enable real-time UI animations on both themes so motion primitives run full 60fps curves.
    harness.ctx.all_styles_mut(|style| {
        style.animation_time = 0.2;
    });
    harness.run();

    // 0. Home -> PortsConfig -> SquadDeck app switching transitions & PortsConfig validation shake.
    assert_eq!(harness.state().active_app, ActiveApp::Home);
    harness.get_by_label("Open PortsConfig").click();
    let ports_steps = harness.run();
    assert!(
        ports_steps >= 3,
        "Home -> PortsConfig app transition should animate over multiple frames, got {ports_steps}"
    );
    assert_eq!(harness.state().active_app, ActiveApp::PortsConfig);
    harness.state_mut().ports_state.port_input = "not-a-port".to_string();
    harness.run();
    harness.get_by_label("Kill").click();
    let ports_shake_steps = harness.run();
    assert!(
        ports_shake_steps >= 4,
        "PortsConfig validation shake should animate and settle, got {ports_shake_steps}"
    );
    harness.get_by_label("Switch to SquadDeck").click();
    harness.run();
    assert_eq!(harness.state().active_app, ActiveApp::SquadDeck);

    // 1. Dark <-> Light theme crossfade animates across multiple frames and settles cleanly.
    harness.get_by_label("Dark").click();
    let theme_steps = harness.run();
    assert!(
        theme_steps >= 5,
        "theme crossfade should animate smoothly over multiple frames, settled in {theme_steps}"
    );
    assert_eq!(harness.state().data.settings.theme, ThemeMode::Light);
    harness.get_by_label("Light").click();
    harness.run();
    assert_eq!(harness.state().data.settings.theme, ThemeMode::Dark);

    // 2. Wizard directional step transitions & animated inline disclosures settle cleanly.
    start_normal_pr(&mut harness);
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step1Repo)
    );

    harness.get_by_label("+ Add Repo").click();
    let expand_steps = harness.run();
    assert!(
        expand_steps >= 4,
        "Add Repo disclosure should smoothly expand over multiple frames, got {expand_steps}"
    );
    assert!(harness.get_by_label("Name").is_focused());
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(!harness.state().wizard_state.add_repo_open);

    // Step 1 -> Step 2 directional slide + focus chips + subagent disclosure.
    harness.get_by_label("Select Repo: acme-api-rust").click();
    let step2_steps = harness.run();
    assert!(
        step2_steps >= 4,
        "Wizard Step 1 -> 2 transition should animate over multiple frames, got {step2_steps}"
    );
    harness.get_by_label("+ Security Scan").click();
    harness.run();
    harness
        .get_by_label("Subagents v")
        .click();
    harness.run();
    harness
        .get_by_label("Next: Prompt ->")
        .scroll_to_me();
    harness.run();
    harness.get_by_label("Next: Prompt ->").click();
    harness.run();

    // 3. Step 3 gliding segmented tabs + copy/done celebration & eased daily progress bar.
    harness.get_by_label("Full").click();
    let tab_steps = harness.run();
    assert!(
        tab_steps >= 3,
        "Segmented tab glide should animate across frames, got {tab_steps}"
    );
    harness.get_by_label(".md File").click();
    harness.run();

    let done_label = format!(
        "Mark Done  ({})",
        squaddeck::ui::widgets::shortcut_label("D")
    );
    harness.get_by_label(done_label.as_str()).click();
    harness.run_steps(12);
    let mid_progress = harness.state().feedback.displayed_daily_progress;
    assert!(
        mid_progress > 0.0 && mid_progress <= 0.21,
        "Daily progress bar should ease smoothly toward 0.2, got {mid_progress}"
    );
    harness.run();

    // 4. Command palette smooth entrance & gliding selection highlight.
    harness
        .ctx
        .input_mut(|i| i.modifiers = egui::Modifiers::COMMAND);
    harness.key_press(egui::Key::K);
    let palette_steps = harness.run();
    assert!(
        palette_steps >= 4,
        "Command palette entrance should animate smoothly, got {palette_steps}"
    );
    harness.key_press(egui::Key::ArrowDown);
    harness.run();
    assert_eq!(harness.state().command_palette.selected_index, 1);
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(!harness.state().command_palette.is_open);

    // 5. My Repos and My Templates (agent drawer + color swatch).
    harness.get_by_label("Repos (3)").click();
    harness.run();
    harness
        .get_by_label("Advanced & AGENTS.md v")
        .click();
    harness.run();

    harness.get_by_label("Templates (5)").click();
    harness.run();
    harness
        .get_all_by_label("Edit")
        .next()
        .expect("Edit button")
        .click();
    harness.run();
    harness.get_by_label("Advanced v").click();
    harness.run();
    harness.get_by_label("Color: Mint").scroll_to_me();
    harness.run();
    harness.get_by_label("Color: Mint").click();
    harness.run();

    harness.check_accessibility();
}

#[test]
fn sidebar_pr_selection_persists_across_focus_views_filters_and_restart() {
    let tmp = TempDir::new("persist_sidebar_selection");
    let pr1_label = "PR Review: Stripe webhook idempotency & replay guard (acme-api-rust, Active)";
    let pr2_label = "PR Review: Accessible auth modal & keyboard focus trap (pulse-web-app, Active)";
    let pr2_done_label =
        "PR Review: Accessible auth modal & keyboard focus trap (pulse-web-app, Done)";

    let second_id = {
        let mut harness = new_test_harness(&tmp);
        harness.run();

        let second_id = harness.state().data.missions[1].id;

        let count_labels_containing = |h: &Harness<'_, SquadDeckApp>, needle: &str| {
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
            ("Templates (5)", MainView::Templates),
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
            "Current PR (hidden by filter): Accessible auth modal & keyboard focus trap";
        harness.get_by_label("Done 0").click();
        harness.run();
        assert!(
            harness.query_by_label(pinned_label).is_none(),
            "Hidden-PR banner must not appear when a non-PR view is shown in the panel"
        );

        // Returning via "<- Back" shows PR #2 in the panel again, deselects My Templates,
        // and now pins the hidden-selected PR indicator since filter is Done.
        harness.get_by_label("<- Back").click();
        harness.run();
        assert_eq!(
            harness.state().main_view,
            MainView::Wizard(WizardStep::Step2Checks)
        );
        assert_eq!(
            harness
                .get_by_role_and_label(egui::accesskit::Role::Button, "Templates (5)")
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
            .get_by_role_and_label(egui::accesskit::Role::Button, "Templates (5)")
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
                .get_by_role_and_label(egui::accesskit::Role::Button, "Templates (5)")
                .accesskit_node()
                .toggled(),
            Some(egui::accesskit::Toggled::False),
        );

        harness.check_accessibility();
        second_id
    };

    // Restart #1: fresh SquadDeckApp restores the persisted selected PR from settings.toml.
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
    assert!(harness.query_by_role_and_label(egui::accesskit::Role::Label, "Apps").is_some());
    assert!(harness.query_by_label("Open SquadDeck").is_some());
    assert!(harness.query_by_label("Open PortsConfig").is_some());
    assert!(harness.query_by_label("+ New PR").is_none());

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
    harness.get_by_label("<- Apps").click();
    harness.run();
    assert_eq!(harness.state().active_app, ActiveApp::Home);
    assert!(harness.get_by_label("Open SquadDeck").is_focused());

    harness.get_by_label("Open SquadDeck").click();
    harness.run();
    assert_eq!(harness.state().active_app, ActiveApp::SquadDeck);
    assert!(harness.query_by_label("+ New PR").is_some());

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

    let deep_tpl_id = harness.state().data.templates[0].id;
    let deep_step0_id = harness.state().data.templates[0].steps[0].id;
    let bugfix_tpl_id = harness.state().data.templates[1].id;
    let bugfix_step0_id = harness.state().data.templates[1].steps[0].id;

    // 1. Expand subagents for Deep PR Review Squad and customize Diff Cartographer for this PR
    harness
        .get_by_label("Subagents v")
        .click();
    harness.run();
    harness
        .get_by_label("Customize Diff Cartographer for this PR")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Customize Diff Cartographer for this PR")
        .click();
    harness.run();
    harness
        .get_by_label("PR-Specific Instructions for Diff Cartographer")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("PR-Specific Instructions for Diff Cartographer")
        .click();
    harness.run();
    harness
        .input_mut()
        .events
        .push(egui::Event::Text("Map all billing callers".to_string()));
    harness.run();

    // Stored per-PR on the mission without mutating the shared squad template,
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
            !harness.state().data.templates[0].steps[0]
                .objective
                .contains("Map all billing callers")
        );
        let row0_rect = harness
            .get_by_label("Customize Diff Cartographer for this PR")
            .rect();
        let row1_rect = harness
            .get_by_label("Customize Security & Auth Auditor for this PR")
            .rect();
        let expanded_span = row1_rect.min.y - row0_rect.max.y;
        assert!(
            expanded_span < 260.0,
            "Expanded subagent customization panel should stay compact, got {expanded_span:.1}px"
        );
    }

    // 2. Switch to Bugfix & Regression Hunter on the SAME PR and customize its subagent independently
    harness
        .get_by_label("Select Template: Bugfix & Regression Hunter")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Select Template: Bugfix & Regression Hunter")
        .click();
    harness.run();

    harness
        .get_by_label("Customize Repro & Root Cause Tracer for this PR")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Customize Repro & Root Cause Tracer for this PR")
        .click();
    harness.run();
    harness
        .get_by_label("PR-Specific Instructions for Repro & Root Cause Tracer")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("PR-Specific Instructions for Repro & Root Cause Tracer")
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
        .get_by_label("Next: Prompt ->")
        .scroll_to_me();
    harness.run();
    harness.get_by_label("Next: Prompt ->").click();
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
        .find("- **PR-Specific Instructions:** Map all billing callers")
        .expect("diff cartographer PR-specific instructions");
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

    // 1. Open My Templates, expand first agent (Diff Cartographer), enter plain-English Model Name & Effort
    harness.get_by_label("Templates (5)").click();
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

    harness.get_by_label("<- Back").click();
    harness.run();
    harness.get_by_label("2. Checks").click();
    harness.run();

    harness
        .get_by_label("Subagents v")
        .click();
    harness.run();
    assert!(
        harness
            .query_by_label("· Model: Claude Sonnet 4.6 · Effort: medium")
            .is_some(),
        "expected inherited agent model & effort summary on PR subagent row"
    );

    // 5. Customize Diff Cartographer's own PR copy of Model and Effort
    harness
        .get_by_label("Customize Diff Cartographer for this PR")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Customize Diff Cartographer for this PR")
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

    // 7. Resetting reverts the PR copy back to the shared template agent's values
    harness
        .get_by_label("Clear PR customization for Diff Cartographer")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Clear PR customization for Diff Cartographer")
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
fn rich_text_editor_command_a_selects_entire_multiline_document() {
    let tmp = TempDir::new("rich_editor_select_all_ui");
    let mut harness = new_test_harness(&tmp);

    // Open Wizard Step 1 -> + Add Repo to access a multi-block WYSIWYG rich editor
    start_normal_pr(&mut harness);
    harness.get_by_label("+ Add Repo").click();
    harness.run();

    let initial_md = "## Checks\n- Run tests\n- Verify auth";
    harness.state_mut().wizard_state.new_repo_guidance = initial_md.to_string();
    harness.run();

    // Focus the middle block (block 2) and press Cmd/Ctrl+A
    let block2 = harness.get_by_label("New Repo Verification Guidance (block 2)");
    block2.scroll_to_me();
    harness.run();
    harness
        .get_by_label("New Repo Verification Guidance (block 2)")
        .click();
    harness.run();

    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();

    // 1. Copy while all blocks are selected copies the entire multi-block Markdown document
    harness.event(egui::Event::Copy);
    harness.step();
    assert!(
        harness
            .output()
            .platform_output
            .commands
            .iter()
            .any(|cmd| matches!(cmd, egui::OutputCommand::CopyText(s) if s == initial_md)),
        "Cmd/Ctrl+A followed by Copy should copy the full multi-block document, got: {:?}",
        harness.output().platform_output.commands
    );

    // 2. Formatting while still selected applies across all blocks (Cmd/Ctrl+B)
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::B);
    harness.run();
    assert_eq!(
        harness.state().wizard_state.new_repo_guidance,
        "## **Checks**\n- **Run tests**\n- **Verify auth**"
    );

    // 3. Backspace while all blocks are selected clears the entire document (not just one line)
    harness.key_press(egui::Key::Backspace);
    harness.run();
    assert_eq!(harness.state().wizard_state.new_repo_guidance, "");

    // 4. Typing after Cmd/Ctrl+A replaces all blocks with the new text
    harness.state_mut().wizard_state.new_repo_guidance = "Line one\nLine two\nLine three".to_string();
    harness.run();
    harness
        .get_by_label("New Repo Verification Guidance (block 3)")
        .click();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    harness.event(egui::Event::Text("Fresh start".to_string()));
    harness.run();
    assert_eq!(harness.state().wizard_state.new_repo_guidance, "Fresh start");

    // 5. Pasting after Cmd/Ctrl+A replaces the entire document with parsed multi-block Markdown
    harness.state_mut().wizard_state.new_repo_guidance = "Alpha\nBeta\nGamma".to_string();
    harness.run();
    harness
        .get_by_label("New Repo Verification Guidance (block 2)")
        .click();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    harness.event(egui::Event::Paste("# Title\n- Bullet one".to_string()));
    harness.run();
    assert_eq!(
        harness.state().wizard_state.new_repo_guidance,
        "# Title\n- Bullet one"
    );

    // 6. Cut after Cmd/Ctrl+A copies the entire document and clears every block
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    harness.event(egui::Event::Cut);
    harness.step();
    assert!(
        harness
            .output()
            .platform_output
            .commands
            .iter()
            .any(|cmd| matches!(cmd, egui::OutputCommand::CopyText(s) if s == "# Title\n- Bullet one")),
        "Cmd/Ctrl+A followed by Cut should copy the full multi-block document"
    );
    harness.run();
    assert_eq!(harness.state().wizard_state.new_repo_guidance, "");

    // 7. ArrowRight collapses the whole-document selection to the end so Backspace deletes one char
    harness.state_mut().wizard_state.new_repo_guidance = "First\nSecond".to_string();
    harness.run();
    harness
        .get_by_label("New Repo Verification Guidance (block 2)")
        .click();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    harness.key_press(egui::Key::ArrowRight);
    harness.run();
    harness.key_press(egui::Key::Backspace);
    harness.run();
    assert_eq!(
        harness.state().wizard_state.new_repo_guidance,
        "First\nSecon"
    );

    harness.check_accessibility();
}

#[test]
fn wizard_extra_check_shift_enter_inserts_newline_instead_of_submitting() {
    let tmp = TempDir::new("wizard_extra_check_shift_enter");
    let mut harness = new_test_harness(&tmp);

    // Navigate to Step 2 ("Checks & Squad") -> Section 3 ("Add Extra Check")
    harness.get_by_label("2. Checks").click();
    harness.run();
    let mission_id = harness.state().selected_mission_id.expect("selected mission");
    let initial_checks = harness
        .state()
        .data
        .missions
        .iter()
        .find(|m| m.id == mission_id)
        .unwrap()
        .extra_checks
        .len();

    harness.get_by_label("Add Extra Check").scroll_to_me();
    harness.run();
    harness.get_by_label("Add Extra Check").click();
    harness.run();

    // Type line 1 and press Shift+Enter -> must create a new line, NOT submit!
    harness.event(egui::Event::Text("First check line".to_string()));
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Enter);
    harness.run();

    assert_eq!(
        harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == mission_id)
            .unwrap()
            .extra_checks
            .len(),
        initial_checks,
        "Shift+Enter must not submit the single-line extra check"
    );
    assert_eq!(
        harness.state().wizard_state.new_extra_check,
        "First check line\n"
    );

    // Type line 2; now in multi-line mode, plain Enter adds line 3 instead of submitting
    harness.event(egui::Event::Text("Second check line".to_string()));
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    harness.event(egui::Event::Text("Third check line".to_string()));
    harness.run();
    assert_eq!(
        harness.state().wizard_state.new_extra_check,
        "First check line\nSecond check line\nThird check line"
    );
    assert_eq!(
        harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == mission_id)
            .unwrap()
            .extra_checks
            .len(),
        initial_checks
    );

    // Clicking Add submits the multi-line note and clears the draft
    harness.get_by_label("Add").scroll_to_me();
    harness.run();
    harness.get_by_label("Add").click();
    harness.run();
    let checks_after_add = &harness
        .state()
        .data
        .missions
        .iter()
        .find(|m| m.id == mission_id)
        .unwrap()
        .extra_checks;
    assert_eq!(checks_after_add.len(), initial_checks + 1);
    assert_eq!(
        checks_after_add.last().unwrap(),
        "First check line\nSecond check line\nThird check line"
    );
    assert_eq!(harness.state().wizard_state.new_extra_check, "");

    // Plain Enter on a fresh single-line note still submits immediately
    harness.get_by_label("Add Extra Check").scroll_to_me();
    harness.run();
    harness.get_by_label("Add Extra Check").click();
    harness.run();
    harness.event(egui::Event::Text("Single line check".to_string()));
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    let checks_after_enter = &harness
        .state()
        .data
        .missions
        .iter()
        .find(|m| m.id == mission_id)
        .unwrap()
        .extra_checks;
    assert_eq!(checks_after_enter.len(), initial_checks + 2);
    assert_eq!(checks_after_enter.last().unwrap(), "Single line check");

    harness.check_accessibility();
}

#[test]
fn submitted_extra_checks_render_wysiwyg_rich_text_without_raw_markdown() {
    let tmp = TempDir::new("submitted_rich_text_ui");
    let mut harness = new_test_harness(&tmp);

    // Navigate to Step 2 -> Section 3 ("Add Extra Check")
    harness.get_by_label("2. Checks").click();
    harness.run();

    // Submit a rich multi-block note containing heading, bold, inline code, checklist, quote, and code block
    harness.state_mut().wizard_state.new_extra_check =
        "## Auth Checks\n- Verify **JWT** in `auth.rs`\n- [ ] Check *replay* guard\n> Keep diff minimal\n```rust\nassert!(ok);\n```"
            .to_string();
    harness.run();
    harness.get_by_label("Add").scroll_to_me();
    harness.run();
    harness.get_by_label("Add").click();
    harness.run();

    // Submitted item renders clean WYSIWYG visible text with zero raw Markdown syntax markers
    assert!(harness.query_by_label("Auth Checks").is_some());
    assert!(harness.query_by_label("Verify JWT in auth.rs").is_some());
    assert!(harness.query_by_label("Check replay guard").is_some());
    assert!(harness.query_by_label("Keep diff minimal").is_some());
    assert!(harness.query_by_label("assert!(ok);").is_some());

    assert!(harness.query_by_label("## Auth Checks").is_none());
    assert!(harness.query_by_label("- Verify **JWT** in `auth.rs`").is_none());
    assert!(harness.query_by_label("- [ ] Check *replay* guard").is_none());
    assert!(harness.query_by_label("> Keep diff minimal").is_none());

    // Submit a two-line plain note and verify lines stay stacked vertically (not collapsed)
    harness.state_mut().wizard_state.new_extra_check = "Alpha line\nBeta line".to_string();
    harness.run();
    harness.get_by_label("Add").scroll_to_me();
    harness.run();
    harness.get_by_label("Add").click();
    harness.run();

    let alpha_rect = harness.get_by_label("Alpha line").rect();
    let beta_rect = harness.get_by_label("Beta line").rect();
    assert!(
        beta_rect.min.y >= alpha_rect.max.y,
        "Multi-line submitted notes should render on separate rows (alpha={alpha_rect:?}, beta={beta_rect:?})"
    );

    harness.check_accessibility();
}

#[test]
fn mouse_clicks_hide_active_focus_ring_while_keyboard_navigation_shows_it() {
    use squaddeck::ui::widgets::is_keyboard_focus_visible;

    let tmp = TempDir::new("mouse_focus_visible_ui");
    let mut harness = new_test_harness(&tmp);
    harness.run();

    // 1. Fresh launch has no visible keyboard focus ring.
    assert!(!is_keyboard_focus_visible(&harness.ctx));

    // 2. Clicking buttons, cards, and nav items with the mouse does NOT show the focus ring,
    //    even while preserving logical focus for subsequent Tab/arrow continuation.
    harness.get_by_label("Autonomous").click();
    harness.run();
    assert!(harness.get_by_label("Autonomous").is_focused());
    assert!(
        !is_keyboard_focus_visible(&harness.ctx),
        "Clicking a card with the mouse must not display an active focus ring"
    );

    harness.get_by_label("Dark").click();
    harness.run();
    assert!(
        !is_keyboard_focus_visible(&harness.ctx),
        "Clicking a top-bar button with the mouse must not display an active focus ring"
    );

    start_normal_pr(&mut harness);
    assert!(harness.get_by_label("Select Repo: acme-api-rust").is_focused());
    assert!(
        !is_keyboard_focus_visible(&harness.ctx),
        "Mouse-triggered form transition must not display a focus ring on the next step's entry card"
    );

    // 3. Pressing Tab immediately switches to keyboard focus visibility.
    harness.key_press(egui::Key::Tab);
    harness.run();
    assert!(
        is_keyboard_focus_visible(&harness.ctx),
        "Pressing Tab must show the keyboard focus ring"
    );

    // 4. Clicking again with the mouse immediately clears the visible focus ring.
    harness.get_by_label("Select Repo: acme-api-rust").click();
    harness.run();
    assert!(
        !is_keyboard_focus_visible(&harness.ctx),
        "Clicking with the mouse must clear the visible focus ring"
    );

    // 5. Clicking a card in a horizontal group then pressing ArrowRight turns the ring back on.
    harness.get_by_label("3. Prompt").click();
    harness.run();
    harness.get_by_label("Autonomous").click();
    harness.run();
    assert!(!is_keyboard_focus_visible(&harness.ctx));

    harness.key_press(egui::Key::ArrowRight);
    harness.run();
    assert!(harness.get_by_label("Guided").is_focused());
    assert!(
        is_keyboard_focus_visible(&harness.ctx),
        "Arrow-key navigation in a horizontal group must show the keyboard focus ring"
    );

    // 6. Clicking a built-in checkbox with the mouse toggles it without leaving it active-focused.
    harness.get_by_label("Templates (5)").click();
    harness.run();
    assert!(!is_keyboard_focus_visible(&harness.ctx));
    harness
        .get_all_by_label("Edit")
        .next()
        .expect("Edit button")
        .click();
    harness.run();
    harness.get_by_label("Advanced v").click();
    harness.run();

    let cb_label = "Can edit files";
    let before = harness.state().data.templates[0].steps[0].can_edit_files;
    harness.get_by_label(cb_label).scroll_to_me();
    harness.run();
    harness.get_by_label(cb_label).click();
    harness.run();
    assert_eq!(harness.state().data.templates[0].steps[0].can_edit_files, !before);
    assert!(
        !harness.get_by_label(cb_label).is_focused(),
        "Mouse-clicking a checkbox must not leave it stuck in egui's active-focus style"
    );
    assert!(!is_keyboard_focus_visible(&harness.ctx));

    // 7. F6 workspace cycling shows the keyboard focus ring; mouse click clears it again.
    harness.key_press(egui::Key::F6);
    harness.run();
    assert!(
        is_keyboard_focus_visible(&harness.ctx),
        "F6 workspace cycling must show the keyboard focus ring"
    );

    harness.get_by_label("Repos (3)").click();
    harness.run();
    assert!(!is_keyboard_focus_visible(&harness.ctx));

    // 8. Guarded delete opened by mouse does not show ring on Cancel; Escape restores with ring.
    harness
        .get_by_label("Advanced & AGENTS.md v")
        .click();
    harness.run();
    harness.get_by_label("Delete Repo").scroll_to_me();
    harness.run();
    harness.get_by_label("Delete Repo").click();
    harness.run();
    assert!(harness.get_by_label("Cancel").is_focused());
    assert!(!is_keyboard_focus_visible(&harness.ctx));

    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.get_by_label("Delete Repo").is_focused());
    assert!(
        is_keyboard_focus_visible(&harness.ctx),
        "Escape focus restoration must show the keyboard focus ring"
    );

    harness.check_accessibility();
}

#[test]
fn step2_inline_pr_squads_create_fork_edit_and_delete_without_touching_generic_templates() {
    let tmp = TempDir::new("step2_inline_pr_squads_ui");
    let mut harness = new_test_harness(&tmp);

    let initial_generic_templates = harness.state().data.templates.clone();
    assert_eq!(initial_generic_templates.len(), 5);

    // 1. Start a new PR review and pick a repo -> lands on Step 2
    start_normal_pr(&mut harness);
    let mission_id = harness.state().selected_mission_id.expect("new mission");
    harness.get_by_label("Select Repo: acme-api-rust").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step2Checks)
    );

    // 2. Click "+ New PR Squad" directly in Step 2 -> creates PR-only squad without touching My Templates
    harness.get_by_label("+ New PR Squad").click();
    harness.run();
    assert_eq!(harness.state().data.templates, initial_generic_templates);
    assert!(harness.query_by_label("Templates (5)").is_some());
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
    harness.get_by_label("+ Custom").scroll_to_me();
    harness.run();
    harness.get_by_label("+ Custom").click();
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
        .get_by_label("Directive & Output v")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Directive & Output v")
        .click();
    harness.run();
    assert!(
        harness
            .query_by_label("PR Squad Orchestrator Directive")
            .is_some()
    );
    assert!(
        harness
            .query_by_label("PR Squad Final Output Contract")
            .is_some()
    );
    harness.check_accessibility();

    // 3. Switch to a shared generic template and click "Fork for PR" -> forks a 2nd PR-only squad
    harness
        .get_by_label("Select Template: Deep PR Review Squad")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Select Template: Deep PR Review Squad")
        .click();
    harness.run();

    harness.get_by_label("Fork for PR").scroll_to_me();
    harness.run();
    harness.get_by_label("Fork for PR").click();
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
            "Deep PR Review Squad (PR Copy)"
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
        .get_by_label("Select PR Squad: Auth Rollout Squad")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Select PR Squad: Auth Rollout Squad")
        .click();
    harness.run();

    harness
        .get_by_label("Next: Prompt ->")
        .scroll_to_me();
    harness.run();
    harness.get_by_label("Next: Prompt ->").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step3Copy)
    );
    assert!(harness.query_by_label("PR-Only").is_some());
    let compiled = harness
        .state()
        .compiled_selected()
        .expect("compiled PR-local squad");
    assert!(compiled.mission_md.contains("Auth Rollout Squad"));
    assert!(compiled.mission_md.contains("Token Scope Auditor"));
    assert!(compiled.mission_md.contains("`Claude Opus 4.6`"));
    harness.check_accessibility();

    // 5. Return to Step 2 and verify auto-forking from "Customize subagents for this PR" via "+ Custom"
    harness.get_by_label("2. Checks").click();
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
        .get_by_label("Subagents v")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Subagents v")
        .click();
    harness.run();
    harness.get_by_label("+ Custom").scroll_to_me();
    harness.run();
    harness.get_by_label("+ Custom").click();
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
        assert_eq!(auto_forked.name, "Bugfix & Regression Hunter (PR Copy)");
        assert_eq!(
            auto_forked.steps.len(),
            initial_generic_templates[1].steps.len() + 1
        );
        assert_eq!(auto_forked.steps.last().unwrap().name, "Custom Agent");
    }

    // 6. Delete the auto-forked PR-only squad via guarded Delete PR Squad -> Delete
    harness.get_by_label("Delete PR Squad").scroll_to_me();
    harness.run();
    harness.get_by_label("Delete PR Squad").click();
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

        // Open inline PR rename from the sidebar PR actions menu
        harness
            .get_by_label("PR actions: New PR")
            .click();
        harness.run();
        harness.get_by_label("Rename").click();
        harness.run();
        assert_eq!(harness.state().left_rail_state.renaming_mission_id, Some(new_id));
        assert!(
            harness.get_by_label("PR name").is_focused(),
            "Opening sidebar PR rename should focus the PR name input"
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
            .get_by_label("PR actions: New PR")
            .click();
        harness.run();
        harness.get_by_label("Rename").click();
        harness.run();
        harness.state_mut().left_rail_state.rename_buf =
            "Payments Webhook Idempotency".to_string();
        harness.run();
        harness.get_by_label("Save PR name").click();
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
                    "PR Review: Payments Webhook Idempotency (No repo, Active)"
                )
                .is_some(),
            "Sidebar card label should reflect the renamed PR"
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

    let get_checks = |h: &Harness<'_, SquadDeckApp>| {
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

    // Reorder: Move check 3 up -> [First, Third, Second], then Move check 1 down -> [Third, First, Second]
    harness.get_by_label("Move check 3 up").scroll_to_me();
    harness.run();
    harness.get_by_label("Move check 3 up").click();
    harness.run();
    assert_eq!(
        get_checks(&harness),
        vec!["First check", "Third check", "Second check"]
    );

    harness.get_by_label("Move check 1 down").scroll_to_me();
    harness.run();
    harness.get_by_label("Move check 1 down").click();
    harness.run();
    assert_eq!(
        get_checks(&harness),
        vec!["Third check", "First check", "Second check"]
    );

    // Edit check 2: cancel via Escape first, then save real edit
    harness.get_by_label("Edit check 2").scroll_to_me();
    harness.run();
    harness.get_by_label("Edit check 2").click();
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

    harness.get_by_label("Edit check 2").click();
    harness.run();
    harness.state_mut().wizard_state.editing_extra_check_buf =
        "**Updated first check** with `proof`".to_string();
    harness.run();
    harness.get_by_label("Save check edit").scroll_to_me();
    harness.run();
    harness.get_by_label("Save check edit").click();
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

    // Delete check 1 -> opens confirmation modal; Cancel keeps it; Delete removes it
    harness.get_by_label("Remove check 1").scroll_to_me();
    harness.run();
    harness.get_by_label("Remove check 1").click();
    harness.run();
    assert!(
        harness.state().confirm_modal.is_open(),
        "Deleting a PR check must open the confirmation modal"
    );
    assert_eq!(get_checks(&harness).len(), 3);
    assert!(harness.get_by_label("Cancel").is_focused());

    harness.get_by_label("Cancel").click();
    harness.run();
    assert!(!harness.state().confirm_modal.is_open());
    assert_eq!(get_checks(&harness).len(), 3);

    harness.get_by_label("Remove check 1").click();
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
    let pr_actions_label = "PR actions: Stripe webhook idempotency & replay guard";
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
        .get_by_label("Advanced & AGENTS.md v")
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
            squaddeck::model::RepoVar {
                key: "API".to_string(),
                value: "v1".to_string(),
            },
            squaddeck::model::RepoVar {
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
    harness.get_by_label("Templates (5)").click();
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
        .get_by_label("Advanced v")
        .scroll_to_me();
    harness.run();
    harness.get_by_label("Advanced v").click();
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
fn new_pr_mode_modal_confirmation_cancel_and_keyboard_navigation() {
    let tmp = TempDir::new("new_pr_mode_modal_ui");
    let mut harness = new_test_harness(&tmp);
    harness.run();

    let initial_missions = harness.state().data.missions.len();
    assert!(!harness.state().new_pr_modal.is_open());

    // 1. Clicking + New PR opens the confirmation modal without creating a mission yet
    harness.get_by_label("+ New PR").click();
    harness.run();
    assert!(harness.state().new_pr_modal.is_open());
    assert_eq!(harness.state().data.missions.len(), initial_missions);
    assert!(harness.query_by_label("New PR").is_some());
    assert!(
        harness.get_by_label("Normal Mode").is_focused(),
        "Opening the New PR Mode modal should focus Normal Mode by default"
    );
    harness.check_accessibility();

    // 2. ArrowRight / ArrowLeft switch focus cleanly between Normal Mode and Fast Mode
    harness.key_press(egui::Key::ArrowRight);
    harness.run();
    assert!(
        harness.get_by_label("Fast Mode").is_focused(),
        "ArrowRight should move focus from Normal Mode to Fast Mode"
    );
    harness.key_press(egui::Key::ArrowLeft);
    harness.run();
    assert!(
        harness.get_by_label("Normal Mode").is_focused(),
        "ArrowLeft should move focus from Fast Mode back to Normal Mode"
    );

    // 3. Escape dismisses the modal without creating a PR and restores focus to + New PR
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(!harness.state().new_pr_modal.is_open());
    assert_eq!(harness.state().data.missions.len(), initial_missions);
    assert!(
        harness.get_by_label("+ New PR").is_focused(),
        "Cancelling the New PR Mode modal should restore focus to + New PR"
    );

    // 4. Cancel button also dismisses without creating a PR
    harness.get_by_label("+ New PR").click();
    harness.run();
    assert!(harness.state().new_pr_modal.is_open());
    harness.get_by_label("Cancel").click();
    harness.run();
    assert!(!harness.state().new_pr_modal.is_open());
    assert_eq!(harness.state().data.missions.len(), initial_missions);

    // 5. Cmd/Ctrl+N opens the modal; ArrowRight -> Enter creates a Fast Mode PR directly
    harness
        .ctx
        .input_mut(|i| i.modifiers = egui::Modifiers::COMMAND);
    harness.key_press(egui::Key::N);
    harness.run();
    assert!(harness.state().new_pr_modal.is_open());
    harness.key_press(egui::Key::ArrowRight);
    harness.run();
    assert!(harness.get_by_label("Fast Mode").is_focused());
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(!harness.state().new_pr_modal.is_open());
    assert_eq!(harness.state().data.missions.len(), initial_missions + 1);
    let created_id = harness.state().selected_mission_id.expect("created PR");
    let created = harness
        .state()
        .data
        .missions
        .iter()
        .find(|m| m.id == created_id)
        .unwrap();
    assert_eq!(created.mode, MissionMode::Fast);
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step1Repo)
    );

    // 6. Command Palette "New PR" also opens the mode confirmation modal
    harness
        .ctx
        .input_mut(|i| i.modifiers = egui::Modifiers::COMMAND);
    harness.key_press(egui::Key::K);
    harness.run();
    harness.state_mut().command_palette.query = "New PR".to_string();
    harness.step();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(harness.state().new_pr_modal.is_open());
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(!harness.state().new_pr_modal.is_open());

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

        harness.get_by_label("PR Title").click();
        harness.run();
        harness.event(egui::Event::Text("Idempotent Checkout Retry".to_string()));
        harness.run();

        harness.get_by_label("+ Run tests").click();
        harness.run();
        harness.check_accessibility();

        // Saved My Repos remains completely untouched
        assert_eq!(harness.state().data.repos, baseline_repos);

        // 2. Step 2: direct requirements & agents forms — zero saved templates, chips, or preset menus!
        harness.get_by_label("Next: Checks ->").scroll_to_me();
        harness.run();
        harness.get_by_label("Next: Checks ->").click();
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
        assert!(
            harness.get_by_label("Add Extra Check").is_focused(),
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
            .get_by_label("Next: Prompt ->")
            .scroll_to_me();
        harness.run();
        harness.get_by_label("Next: Prompt ->").click();
        harness.run();
        assert_eq!(
            harness.state().main_view,
            MainView::Wizard(WizardStep::Step3Copy)
        );
        assert!(harness.query_by_label("Fast").is_some());
        assert!(harness.query_by_label("1 agent").is_some());
        assert!(harness.query_by_label("2 checks").is_some());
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

        // Sidebar card shows the Fast Mode PR cleanly
        assert!(
            harness
                .query_by_label("PR Review: Idempotent Checkout Retry (checkout-service, Active)")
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
            m.dispatched_at = Some(chrono::Utc::now());
            m.completed_at = Some(chrono::Utc::now());
            m.reports.push(squaddeck::model::AgentReport {
                id: uuid::Uuid::new_v4(),
                created_at: chrono::Utc::now(),
                agent: "Verifier".to_string(),
                verdict: squaddeck::model::ReportVerdict::Approve,
                summary: "Verified".to_string(),
                findings: Vec::new(),
            });
        }
        harness.state_mut().sidebar_filter = SidebarFilter::Done;
        harness.run();

        // 2. Verify accessible PR actions menu button & WAI-ARIA keyboard navigation
        // Focus the trigger button via Tab after clicking the PR card
        harness
            .get_by_label("PR Review: Billing Retry Lock (acme-api-rust, Done)")
            .click();
        harness.run();
        harness.key_press(egui::Key::Tab);
        harness.run();

        let trigger = harness.get_by_label("PR actions: Billing Retry Lock");
        assert!(trigger.is_focused(), "Tab from selected PR card should focus PR actions menu trigger");
        assert_eq!(
            trigger.accesskit_node().data().is_expanded(),
            Some(false),
            "Closed PR actions trigger should expose expanded=false"
        );
        assert_eq!(
            trigger.accesskit_node().has_popup(),
            Some(egui::accesskit::HasPopup::Menu),
            "PR actions trigger should expose has_popup=Menu"
        );
        harness.check_accessibility();

        // ArrowDown opens the menu and focuses first MenuItem ("Rename")
        harness.key_press(egui::Key::ArrowDown);
        harness.run();
        assert!(harness.state().left_rail_state.is_menu_open());
        assert_eq!(
            harness
                .get_by_label("PR actions: Billing Retry Lock")
                .accesskit_node()
                .data()
                .is_expanded(),
            Some(true),
            "Open PR actions trigger should expose expanded=true"
        );
        assert!(
            harness
                .get_by_role_and_label(egui::accesskit::Role::MenuItem, "Rename")
                .is_focused(),
            "ArrowDown on PR actions trigger should focus Edit name"
        );
        harness.check_accessibility();

        // ArrowDown cycles Rename -> Duplicate -> Delete -> Rename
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
                .get_by_role_and_label(egui::accesskit::Role::MenuItem, "Rename")
                .is_focused(),
            "ArrowDown from Delete should wrap to Rename"
        );

        // Escape closes menu and restores focus to the trigger button
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert!(!harness.state().left_rail_state.is_menu_open());
        assert!(
            harness
                .get_by_label("PR actions: Billing Retry Lock")
                .is_focused(),
            "Escape from PR actions menu should restore focus to the menu trigger"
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
            m.dispatched_at = Some(chrono::Utc::now());
            let r = m.ensure_inline_repo_mut();
            r.name = "auth-edge".to_string();
            r.verification_notes = "Run cargo test -p auth-edge".to_string();
            m.extra_checks.push("Check JWT expiry skew".to_string());
        }
        harness.run();

        harness
            .get_by_label("PR actions: Fast Auth Hotfix")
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
fn sidebar_pr_names_wrap_full_text_across_lines() {
    let tmp = TempDir::new("sidebar_pr_names_wrap");
    let mut harness = new_test_harness(&tmp);
    harness.run();

    let short_title = "Short PR";
    let long_title =
        "Refactor payments webhook idempotency verification and dead-letter retry handling";
    let unbroken_title =
        "RefactorPaymentsWebhookIdempotencyVerificationAndDeadLetterRetryHandling";

    // Create 3 active PRs: short, long multi-word, and long unbroken
    start_normal_pr(&mut harness);
    let short_id = harness.state().selected_mission_id.expect("short pr");
    start_normal_pr(&mut harness);
    let long_id = harness.state().selected_mission_id.expect("long pr");
    start_normal_pr(&mut harness);
    let unbroken_id = harness.state().selected_mission_id.expect("unbroken pr");

    {
        let missions = &mut harness.state_mut().data.missions;
        for m in missions.iter_mut() {
            if m.id == short_id {
                m.title = short_title.to_string();
            } else if m.id == long_id {
                m.title = long_title.to_string();
            } else if m.id == unbroken_id {
                m.title = unbroken_title.to_string();
            }
        }
    }
    harness.state_mut().selected_mission_id = Some(short_id);
    harness.run();

    let sidebar_right = 250.0;
    let sidebar_label_rect = |h: &Harness<SquadDeckApp>, text: &str| -> egui::Rect {
        h.get_all_by_label(text)
            .map(|n| n.rect())
            .find(|r| r.right() <= sidebar_right + 1.0)
            .unwrap_or_else(|| panic!("expected sidebar label for '{text}' within left rail"))
    };

    // Baseline: short 1-line PR card
    let short_label_rect = sidebar_label_rect(&harness, short_title);
    let short_card_rect = harness
        .get_by_label("PR Review: Short PR (No repo, Active)")
        .rect();

    // Unselected long multi-word PR wraps into multiple lines within the sidebar
    let long_unselected_label_rect = sidebar_label_rect(&harness, long_title);
    let long_unselected_card_rect = harness
        .get_by_label(&format!("PR Review: {long_title} (No repo, Active)"))
        .rect();
    assert!(
        long_unselected_label_rect.height() > short_label_rect.height() * 1.8,
        "Expected unselected long PR name to wrap across multiple lines: long_h={}, short_h={}",
        long_unselected_label_rect.height(),
        short_label_rect.height(),
    );
    assert!(
        long_unselected_card_rect.height() > short_card_rect.height() + 12.0,
        "Expected card to expand vertically for wrapped PR name: long_card_h={}, short_card_h={}",
        long_unselected_card_rect.height(),
        short_card_rect.height(),
    );
    assert!(
        long_unselected_card_rect.right() <= sidebar_right,
        "Wrapped PR card must stay within sidebar width: right={}",
        long_unselected_card_rect.right(),
    );

    // Unselected long unbroken PR name (no spaces/dashes) also wraps within sidebar bounds
    let unbroken_label_rect = sidebar_label_rect(&harness, unbroken_title);
    let unbroken_card_rect = harness
        .get_by_label(&format!("PR Review: {unbroken_title} (No repo, Active)"))
        .rect();
    assert!(
        unbroken_label_rect.height() > short_label_rect.height() * 1.8,
        "Expected unbroken long PR name to wrap across multiple lines: unbroken_h={}, short_h={}",
        unbroken_label_rect.height(),
        short_label_rect.height(),
    );
    assert!(
        unbroken_card_rect.right() <= sidebar_right,
        "Unbroken PR card must stay within sidebar width: right={}",
        unbroken_card_rect.right(),
    );

    // Select the long multi-word PR: wrapped title must stay left-aligned and clear of top-right action buttons
    harness
        .get_by_label(&format!("PR Review: {long_title} (No repo, Active)"))
        .click();
    harness.run();
    assert_eq!(harness.state().selected_mission_id, Some(long_id));

    let long_selected_label_rect = sidebar_label_rect(&harness, long_title);
    let long_selected_card_rect = harness
        .get_by_label(&format!("PR Review: {long_title} (No repo, Active)"))
        .rect();
    let menu_btn_rect = harness
        .get_by_label(&format!("PR actions: {long_title}"))
        .rect();
    assert!(
        harness
            .query_by_label(&format!("Delete PR: {long_title}"))
            .is_none(),
        "Delete action should live inside the 3-dots menu rather than taking card header width"
    );

    assert!(
        (long_selected_label_rect.left() - long_unselected_label_rect.left()).abs() < 1.0,
        "Selected and unselected wrapped PR titles should share the same left edge: sel={}, unsel={}",
        long_selected_label_rect.left(),
        long_unselected_label_rect.left(),
    );
    assert!(
        long_selected_label_rect.height() > short_label_rect.height() * 1.8,
        "Expected selected long PR name to wrap across multiple lines: selected_h={}, short_h={}",
        long_selected_label_rect.height(),
        short_label_rect.height(),
    );
    assert!(
        long_selected_label_rect.right() <= menu_btn_rect.left() + 0.5,
        "Wrapped PR title must not overlap PR actions button: title_right={}, menu_left={}",
        long_selected_label_rect.right(),
        menu_btn_rect.left(),
    );
    assert!(
        long_selected_card_rect.contains_rect(menu_btn_rect),
        "Action menu button must stay inside the expanded card bounds",
    );
    assert!(
        long_selected_card_rect.top() <= long_selected_label_rect.top()
            && long_selected_card_rect.bottom() >= long_selected_label_rect.bottom(),
        "Wrapped PR title must stay vertically inside the card bounds: card={:?}, label={:?}",
        long_selected_card_rect,
        long_selected_label_rect,
    );
    assert!(
        long_selected_card_rect.right() <= sidebar_right,
        "Selected wrapped PR card must stay within sidebar width: right={}",
        long_selected_card_rect.right(),
    );

    // Clicking the PR actions button on the wrapped selected card still opens the actions menu
    harness
        .get_by_label(&format!("PR actions: {long_title}"))
        .click();
    harness.run();
    assert!(harness.state().left_rail_state.is_menu_open());
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(!harness.state().left_rail_state.is_menu_open());

    // Switch sidebar filter to Done so the selected Active PR renders in the pinned hidden-selected card
    harness.state_mut().sidebar_filter = SidebarFilter::Done;
    harness.run();

    let pinned_card_rect = harness
        .get_by_label(&format!("Current PR (hidden by filter): {long_title}"))
        .rect();
    let pinned_label_rect = sidebar_label_rect(&harness, long_title);
    let show_rect = sidebar_label_rect(&harness, "Show");

    assert!(
        pinned_label_rect.height() > short_label_rect.height() * 1.8,
        "Expected hidden-selected pinned PR name to wrap across multiple lines: pinned_h={}, short_h={}",
        pinned_label_rect.height(),
        short_label_rect.height(),
    );
    assert!(
        pinned_label_rect.right() <= show_rect.left() + 0.5,
        "Wrapped pinned PR title must not overlap 'Show' label: title_right={}, show_left={}",
        pinned_label_rect.right(),
        show_rect.left(),
    );
    assert!(
        pinned_card_rect.right() <= sidebar_right,
        "Pinned hidden-selected card must stay within sidebar width: right={}",
        pinned_card_rect.right(),
    );
    assert!(
        pinned_card_rect.top() <= pinned_label_rect.top()
            && pinned_card_rect.bottom() >= pinned_label_rect.bottom(),
        "Wrapped pinned PR title must stay vertically inside pinned card: card={:?}, label={:?}",
        pinned_card_rect,
        pinned_label_rect,
    );

    harness.check_accessibility();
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
        squaddeck::ui::widgets::shortcut_label("D")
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
    assert_eq!(harness.query_all_by_label("No active PRs").count(), 2);
    assert!(
        harness
            .query_by_label("All PRs are done. Start a new one or view Done in the sidebar.")
            .is_some()
    );
    harness.check_accessibility();

    // 4. Restarting with zero active PRs stays on the empty page instead of reopening a Done PR
    let mut reloaded = new_test_harness(&tmp);
    reloaded.run();
    assert_eq!(reloaded.state().selected_mission_id, None);
    assert_eq!(reloaded.query_all_by_label("No active PRs").count(), 2);

    // 5. Creating a PR while Done PRs exist and deleting that last Active PR also shows the
    //    empty page instead of falling back to a Done PR inside the Active filter.
    reloaded.get_all_by_label("+ New PR").next().unwrap().click();
    reloaded.run();
    reloaded.get_by_label("Normal Mode").click();
    reloaded.run();
    assert!(reloaded.state().selected_mission_id.is_some());
    assert_eq!(reloaded.state().sidebar_filter, SidebarFilter::Active);

    reloaded.get_by_label("PR actions: New PR").click();
    reloaded.run();
    reloaded
        .get_by_role_and_label(egui::accesskit::Role::MenuItem, "Delete")
        .click();
    reloaded.run();
    reloaded.get_by_label("Delete").click();
    reloaded.run();
    assert_eq!(reloaded.state().selected_mission_id, None);
    assert_eq!(reloaded.state().sidebar_filter, SidebarFilter::Active);
    assert_eq!(reloaded.query_all_by_label("No active PRs").count(), 2);
    assert!(reloaded.query_by_label("Show").is_none());

    // 6. Opening a Done PR and switching to the empty Active tab clearly labels the banner as
    //    "Currently open (Done)" separated from the "No active PRs" empty state.
    reloaded.get_by_label("Done 3").click();
    reloaded.run();
    reloaded
        .get_by_label("PR Review: Stripe webhook idempotency & replay guard (acme-api-rust, Done)")
        .click();
    reloaded.run();
    reloaded.get_by_label("Active 0").click();
    reloaded.run();
    assert!(reloaded.query_by_label("Currently open (Done)").is_some());
    assert!(reloaded.query_by_label("No active PRs").is_some());
    reloaded.check_accessibility();
}

fn right_click_at(harness: &mut Harness<'_, SquadDeckApp>, pos: egui::Pos2) {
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
fn right_click_on_sidebar_pr_card_opens_actions_menu_at_exact_cursor_position() {
    let tmp = TempDir::new("right_click_pr_card_menu");
    let mut harness = new_test_harness(&tmp);
    harness.run();

    let id0 = harness.state().data.missions[0].id;
    let id1 = harness.state().data.missions[1].id;
    assert_eq!(harness.state().selected_mission_id, Some(id0));

    // 1. Right-click on the selected PR card away from the 3-dots button -> opens menu at exact cursor pos
    let card0_rect = harness
        .get_by_label("PR Review: Stripe webhook idempotency & replay guard (acme-api-rust, Active)")
        .rect();
    let pos1 = egui::Pos2::new(card0_rect.left() + 34.0, card0_rect.top() + 18.0);
    right_click_at(&mut harness, pos1);
    harness.run();

    assert!(harness.state().left_rail_state.is_menu_open());
    assert_eq!(harness.state().left_rail_state.menu_cursor_pos, Some(pos1));
    assert!(
        harness
            .query_by_role_and_label(
                egui::accesskit::Role::Menu,
                "PR actions menu: Stripe webhook idempotency & replay guard",
            )
            .is_some()
    );
    let rename0_rect = harness
        .get_by_role_and_label(egui::accesskit::Role::MenuItem, "Rename")
        .rect();
    // Menu Frame has 5px inner_margin (+ 1px stroke), so first MenuItem sits ~5-6px inside the Area's top-left at `pos1`.
    assert!(
        (rename0_rect.min.x - pos1.x - 5.5).abs() <= 2.0
            && (rename0_rect.min.y - pos1.y - 5.5).abs() <= 2.0,
        "Expected right-click menu first item {:?} to sit right inside menu top-left at cursor {:?}",
        rename0_rect.min,
        pos1,
    );
    assert!(
        harness
            .query_by_role_and_label(egui::accesskit::Role::MenuItem, "Duplicate")
            .is_some()
    );
    assert!(
        harness
            .query_by_role_and_label(egui::accesskit::Role::MenuItem, "Delete")
            .is_some()
    );
    harness.check_accessibility();

    // Dismiss via Escape, then verify clicking the 3-dots trigger clears cursor mode
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(!harness.state().left_rail_state.is_menu_open());

    harness
        .get_by_label("PR actions: Stripe webhook idempotency & replay guard")
        .click();
    harness.run();
    assert!(harness.state().left_rail_state.is_menu_open());
    assert_eq!(harness.state().left_rail_state.menu_cursor_pos, None);
    harness.key_press(egui::Key::Escape);
    harness.run();

    // 2. Right-click on an unselected PR card -> opens that PR's actions menu at exact cursor pos
    let card1_rect = harness
        .get_by_label(
            "PR Review: Accessible auth modal & keyboard focus trap (pulse-web-app, Active)",
        )
        .rect();
    let pos2 = egui::Pos2::new(card1_rect.left() + 52.0, card1_rect.top() + 22.0);
    right_click_at(&mut harness, pos2);
    harness.run();

    assert_eq!(harness.state().left_rail_state.open_menu_mission_id, Some(id1));
    assert_eq!(harness.state().left_rail_state.menu_cursor_pos, Some(pos2));
    assert_eq!(
        harness.state().selected_mission_id,
        Some(id0),
        "Right-clicking an unselected PR card should open its menu without forcibly switching active PR"
    );
    assert!(
        harness
            .query_by_role_and_label(
                egui::accesskit::Role::Menu,
                "PR actions menu: Accessible auth modal & keyboard focus trap",
            )
            .is_some()
    );
    let rename1_rect = harness
        .get_by_role_and_label(egui::accesskit::Role::MenuItem, "Rename")
        .rect();
    assert!(
        ((rename1_rect.min - rename0_rect.min) - (pos2 - pos1)).length() < 0.5,
        "Expected menu position delta {:?} to match exact cursor delta {:?}",
        rename1_rect.min - rename0_rect.min,
        pos2 - pos1,
    );
    harness.check_accessibility();

    // Delete unselected PR #1 from its right-click menu -> PR #0 remains selected
    harness
        .get_by_role_and_label(egui::accesskit::Role::MenuItem, "Delete")
        .click();
    harness.run();
    assert!(harness.state().confirm_modal.is_open());
    harness.get_by_label("Delete").click();
    harness.run();
    assert!(!harness.state().data.missions.iter().any(|m| m.id == id1));
    assert_eq!(harness.state().selected_mission_id, Some(id0));
    harness.check_accessibility();
}



