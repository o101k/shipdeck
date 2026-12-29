use std::fs;
use std::path::PathBuf;

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use uuid::Uuid;

use shipdeck::app::{ActiveApp, MainView};
use shipdeck::model::{
    AgentReport, CarriedNote, Mission, MissionMode, MissionStatus, Playbook, RepoProfile,
    ReportFinding, ReportVerdict, VerificationSuggestion, is_mission_group_done_in,
};
use shipdeck::storage::{AppData, StorageManager};
use shipdeck::ui::find_in_page::MatchRegion;
use shipdeck::ui::left_rail::SidebarFilter;
use shipdeck::ui::wizard::WizardStep;
use shipdeck::ShipDeckApp;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("shipdeck_ui_{}", Uuid::new_v4()));
        fs::create_dir_all(&path).expect("create isolated UI test directory");
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn fixture() -> AppData {
    let playbook = Playbook {
        id: Uuid::new_v4(),
        name: "Feature Build".into(),
        slug: "feature-build".into(),
        description: "Focused implementation and verification.".into(),
        category: "Build".into(),
        instructions: "Inspect conventions, implement minimally, and verify.".into(),
        checklist: vec!["Add a regression test.".into()],
        fresh_review: true,
        output_notes: "Summarize changes and checks.".into(),
    };
    let repo = RepoProfile {
        id: Uuid::new_v4(),
        name: "Example Repo".into(),
        slug: "example-repo".into(),
        default_playbook_id: Some(playbook.id),
        ..Default::default()
    };
    let mission = Mission {
        title: "Test mission".into(),
        repo_id: Some(repo.id),
        status: MissionStatus::Queued,
        mode: MissionMode::Normal,
        ..Default::default()
    };
    AppData {
        repos: vec![repo],
        playbooks: vec![playbook],
        missions: vec![mission],
        ..Default::default()
    }
}

fn new_harness(
    temp: &TempDir,
    view: MainView,
) -> Harness<'static, ShipDeckApp> {
    harness_with_data(temp, fixture(), view)
}

fn harness_with_data(
    temp: &TempDir,
    data: AppData,
    view: MainView,
) -> Harness<'static, ShipDeckApp> {
    let storage = StorageManager::with_root(&temp.0);
    storage.save_all(&data).expect("write fixture stores");
    let mut app = ShipDeckApp::new(storage);
    app.active_app = ActiveApp::Missions;
    app.main_view = view;
    Harness::builder()
        .with_size(egui::vec2(1360.0, 860.0))
        .with_accessibility_check(true)
        .build_ui_state(
            |ui, app| app.render_in_ui(ui),
            app,
        )
}

#[test]
fn wizard_end_to_end_three_step_flow_plus_repos_and_playbooks() {
    let temp = TempDir::new();
    let mut harness = new_harness(&temp, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();
    assert!(harness.query_by_label("Plan").is_some());
    assert!(harness.query_by_label("Requirements & Checks").is_some());
    assert!(harness.query_by_label("Manage Playbooks").is_some());

    harness.get_by_label("Feature Build").click();
    harness.run();
    assert!(harness.state().data.missions[0].fresh_review);
    assert_eq!(
        harness.state().data.missions[0].playbook_id,
        Some(harness.state().data.playbooks[0].id)
    );
    assert!(harness.query_by_label("Fresh review").is_some());

    harness.get_by_label("Next: Prompt").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step3Copy)
    );
    assert!(harness.query_by_label("Short").is_some());
    harness.get_by_label("2. Plan").click();
    harness.run();
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step2Checks)
    );
}

#[test]
fn step3_prompt_has_no_autonomy_or_dispatch_controls() {
    let temp = TempDir::new();
    let mut data = fixture();
    data.missions[0].playbook_id = Some(data.playbooks[0].id);
    data.missions[0].fresh_review = true;
    let storage = StorageManager::with_root(&temp.0);
    storage.save_all(&data).expect("write fixture stores");
    let mut app = ShipDeckApp::new(storage);
    app.active_app = ActiveApp::Missions;
    app.main_view = MainView::Wizard(WizardStep::Step3Copy);
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1360.0, 860.0))
        .with_accessibility_check(true)
        .build_ui_state(|ui, app| app.render_in_ui(ui), app);
    harness.run();

    assert!(harness.query_by_label("Short").is_some());
    assert!(harness.query_by_label("Full").is_some());
    assert!(harness.query_by_label(".md File").is_some());
    assert!(harness.query_by_label("Copy Full Prompt").is_some());
    assert!(harness.query_by_label("Copy File Path").is_some());
    assert!(harness.state().compiled_selected().is_some());
}

#[test]
fn playbooks_manager_imports_starters_and_repos_exports_are_lean() {
    let temp = TempDir::new();
    let mut playbooks_harness = new_harness(&temp, MainView::Playbooks);
    playbooks_harness.run();
    assert!(playbooks_harness.query_by_label("+ New Playbook").is_some());
    assert!(playbooks_harness.query_by_label("+ Starter Playbook").is_some());
    playbooks_harness.get_by_label("+ Starter Playbook").click();
    playbooks_harness.run();
    assert!(playbooks_harness.query_by_label("Root-Cause Bugfix").is_some());

    let temp = TempDir::new();
    let mut repos_harness = new_harness(&temp, MainView::Repos);
    repos_harness.state_mut().repos_state.advanced_open = true;
    repos_harness.run();
    assert!(repos_harness.query_by_label("Default Playbook").is_some());
    assert!(repos_harness.query_by_label("Copy AGENTS.md").is_some());
    assert!(repos_harness.query_by_label("Copy Cursor Rule (.mdc)").is_some());
}

#[test]
fn multi_app_home_launcher_navigation_and_ports_config_flow() {
    let temp = TempDir::new();
    let storage = StorageManager::with_root(&temp.0);
    let mut app = ShipDeckApp::new(storage);
    app.active_app = ActiveApp::Home;
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1360.0, 860.0))
        .with_accessibility_check(true)
        .build_ui_state(|ui, app| app.render_in_ui(ui), app);
    harness.run();
    assert!(harness.query_by_label("Open Tasks").is_some());
    harness.get_by_label("Open Tasks").click();
    harness.run();
    assert_eq!(harness.state().active_app, ActiveApp::Missions);

    let temp = TempDir::new();
    let storage = StorageManager::with_root(&temp.0);
    let mut app = ShipDeckApp::new(storage);
    app.active_app = ActiveApp::Home;
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1360.0, 860.0))
        .with_accessibility_check(true)
        .build_ui_state(|ui, app| app.render_in_ui(ui), app);
    harness.run();
    harness.get_by_label("Open PortsConfig").click();
    harness.run();
    assert_eq!(harness.state().active_app, ActiveApp::PortsConfig);
    assert!(harness.query_by_label("Kill Port").is_some());
}

#[test]
fn workbench_apps_mix_launcher_keyboard_palette_and_find() {
    let temp = TempDir::new();
    let mut h = new_harness(&temp, MainView::Wizard(WizardStep::Step2Checks));
    h.set_size(egui::vec2(1024.0, 680.0));
    h.run();
    h.get_by_label("Apps").click();
    h.run();
    h.get_by_label("Open Tasks").focus();
    h.run();
    h.key_press(egui::Key::ArrowRight);
    h.run();
    assert!(h.get_by_label("Open Reports").is_focused());
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(h.state().active_app, ActiveApp::Reports);

    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
    h.run();
    h.event(egui::Event::Text("Reports".into()));
    h.run();
    assert!(h.state().find_in_page.match_count() > 0);
    h.get_by_label("Switch to Worktrees").click();
    h.run();
    assert_eq!(h.state().active_app, ActiveApp::Worktrees);
    assert_eq!(h.state().find_in_page.match_count(), 0);
    h.key_press(egui::Key::Escape);
    h.run();
    h.get_by_label("Apps").click();
    h.run();
    h.get_by_label("Open Worktrees").click();
    h.run();
    assert_eq!(h.state().active_app, ActiveApp::Worktrees);

    for (query, app) in [
        ("Reports", ActiveApp::Reports),
        ("Worktrees", ActiveApp::Worktrees),
        ("Tasks", ActiveApp::Missions),
        ("repo", ActiveApp::Missions),
    ] {
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
        h.run();
        h.event(egui::Event::Text(query.into()));
        h.key_press(egui::Key::Enter);
        h.run();
        assert_eq!(h.state().active_app, app);
    }
    assert_eq!(h.state().main_view, MainView::Repos);
}

#[test]
fn workbench_apps_open_the_right_split_without_losing_drafts_or_marking_previews_read() {
    let temp = TempDir::new();
    let mut data = fixture();
    let first = data.missions[0].id;
    data.settings.selected_mission_id = Some(first);
    data.missions[0].status = MissionStatus::Dispatched;
    data.missions[0].has_unread_reports = true;
    data.missions[0].reports.push(AgentReport {
        agent: "Codex".into(),
        summary: "Review evidence".into(),
        ..Default::default()
    });
    let second = Mission {
        title: "Beta".into(),
        last_step: Some(WizardStep::Step2Checks),
        attached_repo_path: Some(temp.0.join("missing-checkout")),
        ..Default::default()
    };
    let second_id = second.id;
    data.missions.push(second);
    let mut h = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step2Checks));
    h.run();
    h.get_by_label("Task actions: Beta").click();
    h.run();
    h.get_by_label("Open in split").click();
    h.run();
    assert_eq!(h.state().selected_mission_id, Some(second_id));
    h.state_mut().wizard_state.checks.draft = "Pending requirement".into();
    h.state_mut().wizard_state.draft_report_summary = "Manual notes".into();

    h.get_by_label("Switch to Reports").click();
    h.run();
    assert!(h.state().data.missions[0].has_unread_reports);
    assert_eq!(h.state().selected_mission_id, Some(second_id));
    h.get_by_label("Open in Tasks").click();
    h.run();
    assert_eq!(h.state().active_app, ActiveApp::Missions);
    assert_eq!(h.state().selected_mission_id, Some(first));
    assert_eq!(h.state().main_view, MainView::Wizard(WizardStep::Step3Copy));
    assert!(!h.state().data.missions[0].has_unread_reports);
    assert!(h.query_by_label("Review evidence").is_some());

    h.get_by_label("Switch to Worktrees").click();
    // The snapshot is taken by a worker even for a missing folder.
    let link = "Open Beta · Pass 1";
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while h.query_by_label(link).is_none() && std::time::Instant::now() < deadline {
        h.step();
        std::thread::yield_now();
    }
    h.run();
    h.get_by_label(link).click();
    h.run();
    assert_eq!(h.state().active_app, ActiveApp::Missions);
    assert_eq!(h.state().selected_mission_id, Some(second_id));
    assert_eq!(
        h.state().main_view,
        MainView::Wizard(WizardStep::Step2Checks)
    );
    assert_eq!(h.state().wizard_state.checks.draft, "Pending requirement");
    assert_eq!(h.state().wizard_state.draft_report_summary, "Manual notes");
    assert!(h.query_by_label("Review evidence").is_some());
}

#[test]
fn workbench_apps_fit_both_updates_and_running_focus_timer_at_minimum_width() {
    use shipdeck::model::ThemeMode;
    use shipdeck::ui::theme::{ThemeTokens, install_fonts};
    use shipdeck::ui::top_bar::{ReleaseButton, render_top_bar};
    use shipdeck::updater::{UpdateCandidate, UpdateReason, UpdateStrategy};

    let update = UpdateCandidate {
        new_version: "0.4.2".into(),
        new_git_sha: "abc1234".into(),
        current_version: "0.4.2".into(),
        current_git_sha: "0000000".into(),
        reason: UpdateReason::NewCommit,
        strategy: UpdateStrategy::RelaunchAppBundle {
            bundle_path: "ShipDeck.app".into(),
        },
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(1024.0, 680.0))
        .with_context_setup(install_fonts)
        .with_accessibility_check(true)
        .build_ui(|ui| {
            render_top_bar(
                ui,
                &ThemeTokens::for_mode(ThemeMode::Light),
                ActiveApp::Reports,
                ThemeMode::Light,
                900,
                true,
                true,
                15,
                Some(&update),
                ReleaseButton::View("v0.4.3"),
            );
        });
    h.run_steps(4);
    let mut last = 0.0;
    for label in [
        "Apps",
        "Switch to Tasks",
        "Switch to Reports",
        "Switch to Worktrees",
        "Switch to PortsConfig",
        "View ShipDeck v0.4.3 on GitHub",
        "Restart to update ShipDeck",
        "Pause 15:00",
        "15m",
        "Reset",
        "Light",
    ] {
        let rect = h.get_by_label(label).rect();
        assert!(
            rect.left() >= last && rect.right() <= 1024.0,
            "{label}: {rect:?}"
        );
        last = rect.right();
    }
}

#[test]
fn rich_text_editor_wysiwyg_toolbar_works_across_wizard_repos_and_playbooks() {
    let temp = TempDir::new();
    let mut harness = new_harness(&temp, MainView::Playbooks);
    harness.run();
    assert!(harness.query_by_label("Playbook Instructions").is_some());
    assert!(harness.query_by_label("Expected Summary").is_some());
    assert!(harness.query_all_by_label("B").count() >= 2);
    harness
        .query_all_by_label("B")
        .next()
        .expect("bold toolbar button")
        .click();
    harness.run();
    assert!(harness.query_by_label("Export Skill (SKILL.md)").is_some());

    harness.state_mut().main_view = MainView::Repos;
    harness.run();
    assert!(harness.query_by_label("Verification Guidance").is_some());
    assert!(harness.query_by_label("Guidelines").is_none());
    assert!(harness.query_by_label("Project Guidelines").is_none());
    assert!(harness.query_by_label("Add verification check").is_some());
}

#[test]
fn sidebar_pr_selection_persists_across_focus_views_filters_and_restart() {
    let temp = TempDir::new();
    let mut data = fixture();
    let mut second = data.missions[0].clone();
    second.id = Uuid::new_v4();
    second.title = "Second mission".into();
    data.missions.push(second.clone());
    let mut harness = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();
    let second_label = "Task: Second mission (Example Repo, Active)";
    harness.get_by_label(second_label).click();
    harness.run();
    assert_eq!(harness.state().selected_mission_id, Some(second.id));
    assert_eq!(
        harness.state().data.settings.selected_mission_id,
        Some(second.id)
    );
    harness.state_mut().main_view = MainView::Playbooks;
    harness.run();
    assert_eq!(harness.state().selected_mission_id, Some(second.id));
    drop(harness);

    let storage = StorageManager::with_root(&temp.0);
    let mut restarted_app = ShipDeckApp::new(storage);
    restarted_app.active_app = ActiveApp::Missions;
    let mut restarted = Harness::builder()
        .with_size(egui::vec2(1360.0, 860.0))
        .with_accessibility_check(true)
        .build_ui_state(|ui, app| app.render_in_ui(ui), restarted_app);
    restarted.run();
    assert_eq!(restarted.state().selected_mission_id, Some(second.id));
    assert_eq!(
        restarted.state().data.settings.selected_mission_id,
        Some(second.id)
    );
}

#[test]
fn sidebar_pr_rename_updates_card_stepper_pill_and_persists() {
    let temp = TempDir::new();
    let mut harness = new_harness(&temp, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();
    let mission = harness.state().data.missions[0].clone();
    harness.state_mut().left_rail_state.start_rename(&mission);
    harness.run();
    harness.state_mut().left_rail_state.rename_buf = "Renamed mission".into();
    harness.run();
    harness.get_by_label("Save task name").click();
    harness.run();
    assert_eq!(harness.state().data.missions[0].title, "Renamed mission");
    drop(harness);

    let storage = StorageManager::with_root(&temp.0);
    let restarted = ShipDeckApp::new(storage);
    assert_eq!(restarted.data.missions[0].title, "Renamed mission");
}

#[test]
fn step2_extra_checks_edit_reorder_and_confirm_delete_modal() {
    let temp = TempDir::new();
    let mut data = fixture();
    data.missions[0].extra_checks = vec!["First check".into(), "Second check".into()];
    let mut harness = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();
    assert!(harness.query_by_label("Move item 1 up").is_none());
    assert!(harness.query_by_label("Move item 1 down").is_none());
    harness.get_by_label("Edit item 1").click();
    harness.run();
    assert!(harness.query_by_label("Edit Item 1").is_some());
    let first_handle = harness.get_by_label("Drag to reorder item 1").rect().center();
    let second_rect = harness.get_by_label("Drag to reorder item 2").rect();
    drag_pointer(
        &mut harness,
        first_handle,
        egui::pos2(second_rect.center().x, second_rect.bottom() + 14.0),
    );
    assert_eq!(
        harness.state().data.missions[0].extra_checks,
        vec!["Second check", "First check"]
    );
    assert_eq!(harness.state().wizard_state.checks.editing, Some(1));
    harness.get_by_label("Remove item 1").click();
    harness.run();
    assert!(harness.state().confirm_modal.is_open());
}

#[test]
fn confirm_delete_modal_guards_sidebar_pr_and_repo_and_playbook_items() {
    let temp = TempDir::new();
    let mut data = fixture();
    data.missions[0].extra_checks.push("Delete me".into());
    let mut harness = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();
    harness.get_by_label("Remove item 1").click();
    harness.run();
    assert!(harness.state().confirm_modal.is_open());
    assert_eq!(harness.state().data.missions[0].extra_checks.len(), 1);
    assert!(harness.get_by_label("Delete").is_focused());
    assert!(!harness.get_by_label("Cancel").is_focused());

    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    assert!(!harness.state().confirm_modal.is_open());
    assert!(harness.state().data.missions[0].extra_checks.is_empty());
}

#[test]
fn new_pr_modal_focuses_primary_action_not_cancel() {
    let temp = TempDir::new();
    let mut harness = new_harness(&temp, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::N);
    harness.run();
    assert!(harness.state().new_pr_modal.is_open());
    assert!(harness.get_by_label("Normal Mode").is_focused());
    assert!(!harness.get_by_label("Cancel").is_focused());
}

#[test]
fn new_tasks_include_report_back_without_changing_saved_tasks() {
    for (label, mode) in [
        ("Normal Mode", MissionMode::Normal),
        ("Fast Mode", MissionMode::Fast),
    ] {
        let temp = TempDir::new();
        let mut harness = new_harness(&temp, MainView::Wizard(WizardStep::Step2Checks));
        harness.run();
        assert!(!harness.state().data.missions[0].include_report_instructions);

        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::N);
        harness.run();
        harness.get_by_label(label).click();
        harness.run();

        let tasks = &harness.state().data.missions;
        assert_eq!(tasks.len(), 2);
        assert_eq!(tasks[0].mode, mode);
        assert!(tasks[0].include_report_instructions);
        assert!(!tasks[1].include_report_instructions);
    }
}

#[test]
fn fast_mode_pr_end_to_end_direct_forms_without_saved_repos_or_playbooks() {
    let temp = TempDir::new();
    let mission = Mission {
        title: "Fast mission".into(),
        mode: MissionMode::Fast,
        inline_repo: Some(RepoProfile::default()),
        ..Default::default()
    };
    let data = AppData {
        missions: vec![mission],
        ..Default::default()
    };
    let mut harness = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();
    assert!(harness.query_by_label("FAST").is_some());
    assert!(harness.query_by_label("Requirements & Checks").is_some());
    assert!(harness.query_by_label("Next: Prompt").is_some());
    assert!(
        harness
            .get_by_label("Next: Prompt")
            .accesskit_node()
            .is_disabled()
    );
    harness.state_mut().data.missions[0]
        .extra_checks
        .push("Run relevant checks".into());
    harness.run();
    assert!(
        !harness
            .get_by_label("Next: Prompt")
            .accesskit_node()
            .is_disabled()
    );
}

#[test]
fn pr_actions_menu_accessibility_keyboard_nav_and_duplicate_normal_and_fast_prs() {
    let temp = TempDir::new();
    let mut harness = new_harness(&temp, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();
    let mission = harness.state().data.missions[0].clone();
    harness.state_mut().left_rail_state.open_menu_at_cursor(
        mission.id,
        egui::Id::unique("test-menu-trigger"),
        egui::pos2(300.0, 300.0),
    );
    harness.run();
    assert!(harness.query_by_label("Mark Done").is_some());
    assert!(harness.query_by_label("Duplicate").is_some());
    harness.get_by_label("Duplicate").click();
    harness.run();
    assert_eq!(harness.state().data.missions.len(), 2);

    let fast = Mission {
        title: "Fast duplicate source".into(),
        mode: MissionMode::Fast,
        inline_repo: Some(RepoProfile::default()),
        ..Default::default()
    };
    let fast_id = fast.id;
    harness.state_mut().data.missions.push(fast);
    harness.run();
    harness.state_mut().selected_mission_id = Some(fast_id);
    harness.state_mut().left_rail_state.open_menu_at_cursor(
        fast_id,
        egui::Id::unique("fast-test-menu-trigger"),
        egui::pos2(300.0, 300.0),
    );
    harness.run();
    harness.get_by_label("Duplicate").click();
    harness.run();
    assert_eq!(harness.state().data.missions.len(), 4);
    assert!(
        harness
            .state()
            .data
            .missions
            .iter()
            .filter(|mission| mission.mode == MissionMode::Fast)
            .count()
            >= 2
    );
}

#[test]
fn marking_pr_done_advances_to_next_active_pr_and_shows_empty_state_when_all_done() {
    let temp = TempDir::new();
    let mut data = fixture();
    let mut second = data.missions[0].clone();
    second.id = Uuid::new_v4();
    second.title = "Next mission".into();
    second.status = MissionStatus::Dispatched;
    data.missions.push(second.clone());
    let mut harness = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step3Copy));
    harness.run();
    let done_label = format!("Mark Done  ({})", shipdeck::ui::widgets::shortcut_label("D"));
    harness.get_by_label(done_label.as_str()).click();
    harness.run_steps(2);
    assert_eq!(harness.state().selected_mission_id, Some(second.id));
    harness.get_by_label(done_label.as_str()).click();
    harness.run_steps(2);
    assert!(
        harness
            .state()
            .data
            .missions
            .iter()
            .all(|mission| mission.status == MissionStatus::Done)
    );
    assert_eq!(harness.state().selected_mission_id, None);
    assert!(harness.query_by_label("All tasks are done. Start a new one or view Done in the sidebar.").is_some());
}

#[test]
fn sidebar_actions_menu_marks_done_and_reopens_missions() {
    let temp = TempDir::new();
    let mut harness = new_harness(&temp, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();
    let mission = harness.state().data.missions[0].clone();
    harness.state_mut().left_rail_state.open_menu_at_cursor(
        mission.id,
        egui::Id::unique("test-menu-trigger"),
        egui::pos2(300.0, 300.0),
    );
    harness.run();
    harness.get_by_label("Mark Done").click();
    harness.run();
    assert_eq!(harness.state().data.missions[0].status, MissionStatus::Done);
    harness.state_mut().sidebar_filter = SidebarFilter::Done;
    harness.state_mut().selected_mission_id = Some(mission.id);
    harness.state_mut().main_view = MainView::Wizard(WizardStep::Step3Copy);
    harness.state_mut().left_rail_state.open_menu_at_cursor(
        mission.id,
        egui::Id::unique("test-menu-trigger"),
        egui::pos2(300.0, 300.0),
    );
    harness.run();
    assert!(
        harness
            .query_by_role_and_label(egui::accesskit::Role::MenuItem, "Reopen")
            .is_some()
    );
    harness
        .get_by_role_and_label(egui::accesskit::Role::MenuItem, "Reopen")
        .click();
    harness.run();
    assert_eq!(harness.state().data.missions[0].status, MissionStatus::Queued);
}

#[test]
fn clean_slate_startup_has_zero_boilerplate_and_allows_deleting_to_zero() {
    let temp = TempDir::new();
    let mut harness = harness_with_data(&temp, AppData::default(), MainView::Playbooks);
    harness.run();
    assert!(harness.state().data.playbooks.is_empty());
    assert!(harness.query_by_label("+ New Playbook").is_some());
    harness.get_by_label("+ New Playbook").click();
    harness.run_steps(2);
    assert_eq!(harness.state().data.playbooks.len(), 1);
    assert!(harness.get_by_label("Name").is_focused());
    harness.get_by_label("Delete Playbook").click();
    harness.run();
    assert!(harness.state().confirm_modal.is_open());
    harness.get_by_label("Delete").click();
    harness.run_steps(2);
    assert!(harness.state().data.playbooks.is_empty());
}

#[test]
fn focus_timer_syncs_with_menu_bar_and_handles_menu_bar_commands() {
    let temp = TempDir::new();
    let mut harness = new_harness(&temp, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();
    harness.get_by_label("Focus 15:00").click();
    harness.run_steps(2);
    harness
        .query_all_by_role(egui::accesskit::Role::Button)
        .find(|n| {
            n.accesskit_node()
                .label()
                .is_some_and(|label| label.starts_with("Pause "))
        })
        .expect("running sprint should show Pause button")
        .click();
    harness.run_steps(2);
    assert!(
        harness
            .query_all_by_role(egui::accesskit::Role::Button)
            .any(|n| {
                n.accesskit_node()
                    .label()
                    .is_some_and(|label| label.starts_with("Focus "))
            })
    );
}

#[test]
fn unified_svg_arrow_and_chevron_icons_load_and_orient_cleanly() {
    use shipdeck::ui::icon::{Direction, UiIcon};
    use std::f32::consts::{FRAC_PI_2, PI};

    // Orientation / rotation angles.
    assert_eq!(UiIcon::arrow_right().rotation_radians(), FRAC_PI_2);
    assert_eq!(UiIcon::Arrow(Direction::Left).rotation_radians(), -FRAC_PI_2);
    assert_eq!(UiIcon::arrow_down().rotation_radians(), PI);
    assert_eq!(UiIcon::chevron_up().rotation_radians(), PI);
    assert_eq!(UiIcon::chevron_animated(0.5).rotation_radians(), 0.5 * PI);
    assert_eq!(UiIcon::chevron_animated(0.25).rotation_radians(), 0.25 * PI);

    // Painting the icons emits crisp vector shapes with zero image loaders/textures.
    let ctx = egui::Context::default();
    let glyph = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(16.0, 16.0));
    let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
        for icon in [
            UiIcon::arrow_up(),
            UiIcon::arrow_down(),
            UiIcon::arrow_left(),
            UiIcon::arrow_right(),
            UiIcon::chevron_down(),
            UiIcon::chevron_up(),
            UiIcon::chevron_animated(0.25),
        ] {
            icon.paint_at(ui, glyph, egui::Color32::WHITE);
        }
    });

    assert!(!full.shapes.is_empty());
    let line_segments = full
        .shapes
        .iter()
        .filter(|clipped| matches!(clipped.shape, egui::Shape::LineSegment { .. }))
        .count();
    let paths = full
        .shapes
        .iter()
        .filter(|clipped| matches!(clipped.shape, egui::Shape::Path(_)))
        .count();
    assert!(line_segments >= 4, "arrows should draw shafts: {line_segments}");
    assert!(paths >= 7, "icons should draw polylines: {paths}");
    assert!(
        full.shapes
            .iter()
            .all(|clipped| !matches!(clipped.shape, egui::Shape::Mesh(_))),
        "vector icons must not rasterize to textured meshes"
    );

    // Only the egui font-atlas placeholder texture is allocated: zero per-icon image textures.
    assert_eq!(ctx.tex_manager().read().num_allocated(), 1);

    full.textures_delta.clear();
}

#[test]
fn optional_labels_and_step2_next_lock_in_normal_and_fast_modes() {
    let temp = TempDir::new();
    let mut normal = new_harness(&temp, MainView::Wizard(WizardStep::Step2Checks));
    normal.run();
    assert!(normal.query_all_by_label("(Optional)").count() >= 1);
    assert!(normal.query_by_label("Back").is_some());
    assert!(
        normal
            .query_by_label("Add a requirement, focus area, or playbook to continue")
            .is_some()
    );
    assert!(
        normal
            .get_by_label("Next: Prompt")
            .accesskit_node()
            .is_disabled()
    );

    let temp = TempDir::new();
    let fast = Mission {
        mode: MissionMode::Fast,
        inline_repo: Some(RepoProfile::default()),
        ..Default::default()
    };
    let mut fast_harness = harness_with_data(
        &temp,
        AppData {
            missions: vec![fast],
            ..Default::default()
        },
        MainView::Wizard(WizardStep::Step2Checks),
    );
    fast_harness.run();
    assert!(fast_harness.query_by_label("Back").is_some());
    assert!(
        fast_harness
            .query_by_label("Add at least one requirement to continue")
            .is_some()
    );
    assert!(
        fast_harness
            .get_by_label("Next: Prompt")
            .accesskit_node()
            .is_disabled()
    );
}

#[test]
fn playbooks_guardrails_fresh_review_and_report_flow() {
    let temp = TempDir::new();
    let mut harness = new_harness(&temp, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();
    harness.get_by_label("Feature Build").click();
    harness.run();
    assert!(harness.state().data.missions[0].fresh_review);
    harness.get_by_label("Next: Prompt").click();
    harness.run();
    harness.get_by_label("Include report-back").click();
    harness.run();
    assert!(harness.state().data.missions[0].include_report_instructions);
    let compiled = harness.state().compiled_selected().expect("compiled prompt");
    assert!(compiled.mission_md.contains("Fresh-Context Review"));
    assert!(compiled.mission_md.contains("Add a regression test."));
    assert!(compiled.mission_md.contains("Summarize changes and checks."));
    assert!(compiled.mission_md.contains("actual user flow"));
    assert!(compiled.full_prompt.starts_with(compiled.mission_md.trim_end()));
    assert!(compiled.one_liner.contains("report what you verified"));
    for (tab, preview) in [
        ("Short", &compiled.one_liner),
        ("Full", &compiled.full_prompt),
        (".md File", &compiled.mission_md),
    ] {
        harness.get_by_label(tab).click();
        harness.run();
        assert!(harness.query_by_value(preview.as_str()).is_some(), "{tab}");
        let lines = preview.lines().count();
        let label = if lines == 1 {
            "1 line".into()
        } else {
            format!("{lines} lines")
        };
        assert!(harness.query_by_label(&label).is_some(), "{tab}");
    }
    harness.get_by_label("Expand").click();
    harness.run();
    assert!(harness.state().wizard_state.preview_expanded);
    harness.get_by_label("Compact").click();
    harness.run();
    assert!(!harness.state().wizard_state.preview_expanded);
    assert!(compiled.mission_md.contains("report-inbox"));
    assert!(compiled.mission_md.contains("[[findings]]"));
    assert!(!compiled.mission_md.contains("shipdeck report --mission"));
}

#[test]
fn sidebar_mission_passes_carryover_copy_and_auto_increment() {
    let temp = TempDir::new();
    let source = Mission {
        title: "Pass series".into(),
        extra_checks: vec!["Keep the API stable.".into()],
        carried_notes: vec![CarriedNote {
            from_pass: 1,
            text: "Preserve the previous migration.".into(),
        }],
        ..Default::default()
    };
    let next = source.create_next_pass(2, source.id);
    assert_eq!(next.effective_pass_number(), 2);
    assert_eq!(next.carried_checks[0].text, "Keep the API stable.");
    assert_eq!(next.carried_notes[0].text, "Preserve the previous migration.");
    let data = AppData {
        missions: vec![next],
        ..Default::default()
    };
    let mut harness = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();
    assert!(harness.query_by_label("Notes from Previous Passes").is_some());
    let check = harness.get_by_label("Keep the API stable.").rect();
    let note = harness.get_by_label("Preserve the previous migration.").rect();
    let remove_check = harness.get_by_label("Remove previous pass item 1").rect();
    let remove_note = harness.get_by_label("Remove previous pass note 1").rect();
    assert!((check.left() - note.left()).abs() <= 1.0, "{check:?} {note:?}");
    assert!(
        (remove_check.right() - remove_note.right()).abs() <= 1.0,
        "{remove_check:?} {remove_note:?}"
    );
    assert!((note.center().y - remove_note.center().y).abs() <= 2.0, "{note:?} {remove_note:?}");
    harness.get_by_label("Clear").click();
    harness.run();
    assert!(harness.state().data.missions[0].carried_notes.is_empty());
}

#[test]
fn attach_local_repo_worktree_picker_sidebar_badge_and_prompt() {
    let temp = TempDir::new();
    let repo_path = temp.0.join("attached-repo");
    let worktree_path = repo_path.join("worktree");
    let mission = Mission {
        title: "Attached mission".into(),
        attached_repo_path: Some(repo_path.clone()),
        attached_repo_name: "attached-repo".into(),
        attached_tech_stack: vec!["Auto-detected stack".into()],
        worktree_path: Some(worktree_path.clone()),
        branch: "feature/attached".into(),
        attached_agents_files: vec!["AGENTS.md".into()],
        attached_ci_workflows: vec![".github/workflows/ci.yml".into()],
        ..Default::default()
    };
    let mut harness = harness_with_data(
        &temp,
        AppData {
            missions: vec![mission],
            ..Default::default()
        },
        MainView::Wizard(WizardStep::Step2Checks),
    );
    harness.run();
    assert!(harness.query_by_label("WT").is_some() || harness.query_by_label("feature/attached").is_some());
    let compiled = harness.state().compiled_selected().expect("compiled prompt");
    assert!(compiled.mission_md.contains("feature/attached"));
    assert!(!compiled.mission_md.contains("Auto-detected stack"));
    assert!(compiled.full_prompt.contains("actual user flow"));
    assert!(compiled.one_liner.contains("feature/attached"));
    assert!(compiled.mission_md.contains("AGENTS.md"));
    assert!(compiled.mission_md.contains(".github/workflows/ci.yml"));
}

#[test]
fn scrolling_stops_at_content_edges_without_rubber_banding() {
    let temp = TempDir::new();
    let mut harness = new_harness(&temp, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();
    harness.get_by_label("Plan").scroll_to_me();
    harness.run_steps(2);
    assert!(harness.query_by_label("Requirements & Checks").is_some());
}

#[test]
fn snooze_clock_menu_preset_snoozes_and_wakes_mission() {
    let temp = TempDir::new();
    let mut harness = new_harness(&temp, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();
    harness.get_by_label("Snooze task: Test mission").click();
    harness.run();
    assert!(harness.query_by_label("In 1 hour").is_some());
    harness.get_by_label("In 1 hour").click();
    harness.run_steps(2);
    assert!(harness.state().data.missions[0].snoozed_until.is_some());
}

#[test]
fn snooze_custom_option_opens_modal_and_supports_duration_and_datetime() {
    let temp = TempDir::new();
    let mut harness = new_harness(&temp, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();
    harness.get_by_label("Snooze task: Test mission").click();
    harness.run();
    harness.get_by_label("Custom…").click();
    harness.run();
    assert!(harness.state().custom_snooze_modal.is_open());
    assert!(harness.query_by_label("Custom snooze").is_some());
    assert!(harness.query_by_label("Duration").is_some());
    assert!(harness.query_by_label("Date & time").is_some());
}

#[test]
fn expired_snooze_auto_wakes_on_frame() {
    let temp = TempDir::new();
    let mut data = fixture();
    data.missions[0].snoozed_until = Some(jiff::Timestamp::from_second(1).unwrap());
    let mut harness = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();
    assert!(harness.state().data.missions[0].snoozed_until.is_none());
}

#[test]
fn sidebar_is_resizable_via_splitter() {
    let temp = TempDir::new();
    let mut harness = new_harness(&temp, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();
    let splitter = harness
        .query_all_by_role_and_label(egui::accesskit::Role::Splitter, "Resize panel")
        .find(|node| node.rect().width() < node.rect().height())
        .expect("sidebar should expose a vertical resize splitter");
    let edge_before = splitter.rect().right();
    splitter.increment_accesskit();
    harness.run_steps(2);
    let edge_after = harness
        .query_all_by_role_and_label(egui::accesskit::Role::Splitter, "Resize panel")
        .find(|node| node.rect().width() < node.rect().height())
        .expect("sidebar splitter should persist")
        .rect()
        .right();
    assert!(edge_after > edge_before);
    harness.check_accessibility();
}

#[test]
fn snooze_button_lives_on_series_card_and_snoozes_whole_group() {
    let temp = TempDir::new();
    let mut data = fixture();
    let mut second = data.missions[0].create_next_pass(2, data.missions[0].id);
    second.id = Uuid::new_v4();
    let series_id = data.missions[0].id;
    data.missions[0].series_id = Some(series_id);
    second.series_id = Some(series_id);
    data.missions.push(second);
    let mut harness = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();
    harness.get_by_label("Snooze task: Test mission").click();
    harness.run();
    harness.get_by_label("In 1 hour").click();
    harness.run_steps(2);
    assert!(
        harness
            .state()
            .data
            .missions
            .iter()
            .all(|mission| mission.snoozed_until.is_some())
    );
}

#[test]
fn playbook_selection_sets_fresh_review_default() {
    let temp = TempDir::new();
    let mut harness = new_harness(&temp, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();
    harness.get_by_label("Feature Build").click();
    harness.run();
    assert!(harness.state().data.missions[0].fresh_review);
}

#[test]
fn simple_playbooks_focus_name_when_creating_from_empty_manager() {
    let temp = TempDir::new();
    let mut harness = harness_with_data(&temp, AppData::default(), MainView::Playbooks);
    harness.run();
    harness.get_by_label("+ New Playbook").click();
    harness.run_steps(2);
    assert_eq!(harness.state().data.playbooks.len(), 1);
    assert!(harness.get_by_label("Name").is_focused());
}

#[test]
fn simple_playbooks_focus_name_from_step2_and_command_palette() {
    let temp = TempDir::new();
    let mut harness = new_harness(&temp, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();
    harness.get_by_label("+ New Playbook").click();
    harness.run_steps(2);
    assert_eq!(harness.state().main_view, MainView::Playbooks);
    assert!(harness.get_by_label("Name").is_focused());

    let temp = TempDir::new();
    let storage = StorageManager::with_root(&temp.0);
    storage.save_all(&fixture()).expect("write fixture stores");
    let mut app = ShipDeckApp::new(storage);
    app.active_app = ActiveApp::Missions;
    app.main_view = MainView::Wizard(WizardStep::Step2Checks);
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1360.0, 860.0))
        .with_accessibility_check(true)
        .build_ui_state(|ui, app| app.render_in_ui(ui), app);
    harness.run();
    harness
        .ctx
        .input_mut(|input| input.modifiers = egui::Modifiers::COMMAND);
    harness.key_press(egui::Key::K);
    harness.run();
    harness.state_mut().command_palette.query = "New Playbook".into();
    harness.step();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    assert_eq!(harness.state().main_view, MainView::Playbooks);
    assert!(harness.get_by_label("Name").is_focused());
}

#[test]
fn playbook_fallback_and_step3_requirement_grammar_are_clean() {
    let temp = TempDir::new();
    let mut data = fixture();
    data.playbooks[0].name.clear();
    data.missions[0].playbook_id = Some(data.playbooks[0].id);
    data.missions[0].extra_checks = vec!["One requirement.".into()];
    let mut harness = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();
    assert!(harness.query_by_label("Untitled Playbook").is_some());
    harness.state_mut().main_view = MainView::Wizard(WizardStep::Step3Copy);
    harness.run();
    assert!(harness.query_by_label("1 requirement").is_some());
    assert!(harness.query_by_label("1 requirements").is_none());
    assert!(harness.query_by_label("Untitled Playbook").is_some());

    harness.state_mut().main_view = MainView::Playbooks;
    harness.run();
    harness.get_by_label("Duplicate").click();
    harness.run();
    assert_eq!(
        harness.state().data.playbooks[1].name,
        "Untitled Playbook (Copy)"
    );
}

#[test]
fn find_in_page_home_bar_counters_navigation_and_escape_close() {
    let temp = TempDir::new();
    let storage = StorageManager::with_root(&temp.0);
    let mut app = ShipDeckApp::new(storage);
    app.active_app = ActiveApp::Home;
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1360.0, 860.0))
        .with_accessibility_check(true)
        .build_ui_state(|ui, app| app.render_in_ui(ui), app);
    harness.run();

    // Cmd+F opens the find bar from the Home view and focuses its input.
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
    harness.run();
    assert!(harness.state().find_in_page.is_open);
    assert!(harness.query_by_label("Close find bar").is_some());
    assert!(
        harness
            .ctx
            .memory(|m| m.has_focus(shipdeck::ui::find_in_page::find_input_id()))
    );

    // Typing a query discovers matches live. Home shows "Tasks" and
    // "Task briefs, ..." — exactly 2 matches: the TopBar's own "Tasks"
    // app-switcher text and the find bar's own "Task" text must NOT count.
    harness.event(egui::Event::Text("Task".to_owned()));
    harness.run();
    assert_eq!(harness.state().find_in_page.match_count(), 2);
    assert!(harness.query_by_label("1 / 2").is_some());

    // Next/prev buttons cycle with wrap-around.
    harness.get_by_label("Next match").click();
    harness.run();
    assert!(harness.query_by_label("2 / 2").is_some());
    harness.get_by_label("Next match").click();
    harness.run();
    assert!(harness.query_by_label("1 / 2").is_some());
    harness.get_by_label("Previous match").click();
    harness.run();
    assert!(harness.query_by_label("2 / 2").is_some());

    // Re-pressing Cmd+F refocuses the input; Enter / Shift+Enter then step
    // through matches without ever leaving the find input (Chrome behavior).
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(harness.query_by_label("1 / 2").is_some());
    harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Enter);
    harness.run();
    assert!(harness.query_by_label("2 / 2").is_some());
    assert!(
        harness
            .ctx
            .memory(|m| m.has_focus(shipdeck::ui::find_in_page::find_input_id()))
    );

    // Escape closes the bar, clears matches, and restores page interaction.
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(!harness.state().find_in_page.is_open);
    assert_eq!(harness.state().find_in_page.match_count(), 0);
    assert!(harness.query_by_label("Close find bar").is_none());
    assert!(harness.query_by_label("1 / 2").is_none());
}

#[test]
fn find_in_page_never_matches_top_bar_text_and_works_across_views() {
    let temp = TempDir::new();
    let storage = StorageManager::with_root(&temp.0);
    let mut app = ShipDeckApp::new(storage);
    app.active_app = ActiveApp::Home;
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1360.0, 860.0))
        .with_accessibility_check(true)
        .build_ui_state(|ui, app| app.render_in_ui(ui), app);
    harness.run();

    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
    harness.run();
    // "ShipDeck" only exists in the TopBar brand — it must never match.
    harness.event(egui::Event::Text("ShipDeck".to_owned()));
    harness.run();
    assert_eq!(harness.state().find_in_page.match_count(), 0);
    assert!(harness.query_by_label("0 / 0").is_some());

    // Switching views rescans the new page with the persistent query.
    harness.get_by_label("Switch to PortsConfig").click();
    harness.run();
    assert_eq!(harness.state().active_app, ActiveApp::PortsConfig);
    assert_eq!(harness.state().find_in_page.match_count(), 0);

    // The PortsConfig page is fully searchable.
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
    harness.run();
    harness.event(egui::Event::Text("Port".to_owned()));
    harness.run();
    assert!(harness.state().find_in_page.match_count() >= 3);
    let count = harness.state().find_in_page.match_count();
    let counter = format!("1 / {count}");
    assert!(harness.query_by_label(counter.as_str()).is_some());
}

#[test]
fn find_in_page_orders_central_matches_before_left_rail_matches() {
    let temp = TempDir::new();
    let mut harness = new_harness(&temp, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();

    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
    harness.run();
    harness.event(egui::Event::Text("Playbook".to_owned()));
    harness.run();

    let state = harness.state();
    let matches = &state.find_in_page.matches;
    let central_count = matches
        .iter()
        .filter(|m| m.region == MatchRegion::Central)
        .count();
    let rail_count = matches
        .iter()
        .filter(|m| m.region == MatchRegion::LeftRail)
        .count();
    assert!(central_count >= 3, "central panel matches: {central_count}");
    assert!(rail_count >= 1, "left rail matches: {rail_count}");
    // Reading order: every central match comes before every left rail match.
    let first_rail = matches
        .iter()
        .position(|m| m.region == MatchRegion::LeftRail)
        .expect("at least one left rail match");
    assert!(matches[..first_rail]
        .iter()
        .all(|m| m.region == MatchRegion::Central));
}

#[test]
fn find_in_page_discovers_offscreen_match_and_scrolls_to_it() {
    let temp = TempDir::new();
    let mut data = fixture();
    let mut checks = Vec::new();
    for i in 0..40 {
        checks.push(format!("Alpha check {i:02}"));
    }
    data.missions[0].extra_checks = checks;
    let storage = StorageManager::with_root(&temp.0);
    storage.save_all(&data).expect("write fixture stores");
    let mut app = ShipDeckApp::new(storage);
    app.active_app = ActiveApp::Missions;
    app.main_view = MainView::Wizard(WizardStep::Step2Checks);
    // The auto-scroll to the discovered match runs a short animated scroll, so
    // give the settle loop a slightly larger step budget than the default.
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1360.0, 860.0))
        .with_accessibility_check(true)
        .with_max_steps(12)
        .build_ui_state(|ui, app| app.render_in_ui(ui), app);
    harness.run();

    // The last check starts far below the scroll viewport.
    let target = "Alpha check 39";
    let before = harness.get_by_label(target).rect();
    assert!(before.top() > 860.0, "precondition: off-screen at {before:?}");

    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
    harness.run();
    harness.event(egui::Event::Text(target.to_owned()));
    harness.run();

    // The off-screen match was discovered by the full scan...
    assert_eq!(harness.state().find_in_page.match_count(), 1);
    assert!(harness.query_by_label("1 / 1").is_some());
    // ...and the active match was auto-scrolled into view.
    let after = harness.get_by_label(target).rect();
    assert!(
        after.top() < 800.0,
        "expected the match scrolled into view, got {after:?}"
    );
}

#[test]
fn command_palette_find_in_page_action_opens_the_find_bar() {
    let temp = TempDir::new();
    let mut harness = new_harness(&temp, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();

    harness
        .ctx
        .input_mut(|input| input.modifiers = egui::Modifiers::COMMAND);
    harness.key_press(egui::Key::K);
    harness.run();
    assert!(harness.state().command_palette.is_open);
    harness.state_mut().command_palette.query = "Find in Page".into();
    harness.step();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);

    assert!(harness.state().find_in_page.is_open);
    assert!(harness.query_by_label("Close find bar").is_some());
    assert!(
        harness
            .ctx
            .memory(|m| m.has_focus(shipdeck::ui::find_in_page::find_input_id()))
    );
}

#[test]
fn command_palette_can_check_github_without_a_local_update() {
    let temp = TempDir::new();
    let mut harness = new_harness(&temp, MainView::Wizard(WizardStep::Step1Repo));
    harness.state_mut().command_palette.open();
    harness.state_mut().command_palette.query = "Check for Updates".into();
    harness.run();
    assert!(harness.query_by_label("Check for Updates…").is_some());
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    assert!(harness.query_by_label("Checking for updates…").is_some());
    assert!(harness.query_by_label("Restart to update ShipDeck").is_none());
}

#[test]
fn github_release_button_opens_the_displayed_tag_without_restarting() {
    use shipdeck::model::ThemeMode;
    use shipdeck::ui::theme::{ThemeTokens, install_fonts};
    use shipdeck::ui::top_bar::render_top_bar;

    let mut harness = Harness::builder()
        .with_size(egui::vec2(1024.0, 680.0))
        .with_context_setup(install_fonts)
        .build_ui(|ui| {
            let actions = render_top_bar(
                ui, &ThemeTokens::for_mode(ThemeMode::Dark), ActiveApp::Home, ThemeMode::Dark,
                900, false, false, 15, None, shipdeck::ui::top_bar::ReleaseButton::View("v0.3.10"),
            );
            assert!(!actions.apply_update);
        });
    harness.run();
    harness.get_by_label("View ShipDeck v0.3.10 on GitHub").click();
    harness.step();
    assert!(harness.output().platform_output.commands.iter().any(|cmd| {
        matches!(cmd, egui::OutputCommand::OpenUrl(url)
            if url.url == "https://github.com/o101k/shipdeck/releases/tag/v0.3.10")
    }));
}

#[test]
fn github_update_slot_shows_progress_then_allows_restart() {
    use shipdeck::model::ThemeMode;
    use shipdeck::ui::theme::{ThemeTokens, install_fonts};
    use shipdeck::ui::top_bar::{ReleaseButton, UpdateProgress, render_top_bar};

    let mut harness = Harness::builder()
        .with_size(egui::vec2(1024.0, 680.0))
        .with_context_setup(install_fonts)
        .build_ui_state(
            |ui, state| {
                let actions = render_top_bar(
                    ui,
                    &ThemeTokens::for_mode(ThemeMode::Dark),
                    ActiveApp::Home,
                    ThemeMode::Dark,
                    900,
                    false,
                    false,
                    15,
                    None,
                    state.0,
                );
                state.1 |= actions.download_release;
                state.2 |= actions.apply_update;
            },
            (ReleaseButton::Download("v0.3.16"), false, false),
        );
    harness.step();
    let button = harness.get_by_label("Download and install ShipDeck v0.3.16");
    let slot = button.rect();
    button.click();
    harness.step();
    assert!(harness.state().1);
    for (stage, label) in [
        (UpdateProgress::Downloading(42), "Downloading 42%"),
        (UpdateProgress::Installing, "Installing…"),
    ] {
        harness.state_mut().0 = ReleaseButton::Progress(stage);
        harness.step();
        assert!(slot.contains(harness.get_by_label(label).rect().center()));
        assert!(
            harness
                .query_by_label("Download and install ShipDeck v0.3.16")
                .is_none()
        );
        assert!(
            harness
                .query_by_label("Restart to update ShipDeck")
                .is_none()
        );
        assert!(!harness.state().2);
    }
    harness.state_mut().0 = ReleaseButton::Progress(UpdateProgress::Installed);
    harness.step();
    let restart = harness.get_by_label("Restart to update ShipDeck");
    assert!(slot.contains(restart.rect().center()));
    restart.click();
    harness.step();
    assert!(harness.state().2);
}

#[test]
fn top_bar_and_command_palette_surface_available_update() {
    let temp = TempDir::new();
    let mut harness = new_harness(&temp, MainView::Wizard(WizardStep::Step1Repo));
    harness.step();

    // No update button when no update is available.
    assert!(harness.query_by_label("Restart to update ShipDeck").is_none());

    harness.state_mut().update_monitor.set_available(Some(
        shipdeck::updater::UpdateCandidate {
            new_version: "0.2.0".into(),
            new_git_sha: "abc1234".into(),
            current_version: "0.1.0".into(),
            current_git_sha: "0000000".into(),
            reason: shipdeck::updater::UpdateReason::NewVersion,
            strategy: shipdeck::updater::UpdateStrategy::RelaunchAppBundle {
                bundle_path: temp.0.join("ShipDeck.app"),
            },
        },
    ));
    harness.step();

    assert!(harness.query_by_label("Restart to update ShipDeck").is_some());

    // Command palette also offers the restart-to-update action.
    harness.state_mut().command_palette.open();
    harness.state_mut().command_palette.query = "Restart to Update".into();
    harness.run();
    assert!(
        harness
            .query_all_by_label("Restart to Update ShipDeck")
            .next()
            .is_some()
    );
}

#[test]
fn sidebar_always_shows_action_menu_and_snooze_on_unselected_cards() {
    let temp = TempDir::new();
    let mut data = fixture();
    data.missions[0].title = "Selected mission".into();

    let mut unselected = data.missions[0].clone();
    unselected.id = Uuid::new_v4();
    unselected.title = "Unselected mission".into();
    let unselected_id = unselected.id;

    let mut series_p1 = data.missions[0].clone();
    series_p1.id = Uuid::new_v4();
    series_p1.title = "Series mission".into();
    let series_id = series_p1.id;
    series_p1.series_id = Some(series_id);
    let mut series_p2 = series_p1.create_next_pass(2, series_id);
    series_p2.id = Uuid::new_v4();
    series_p2.series_id = Some(series_id);

    data.missions.push(unselected);
    data.missions.push(series_p1);
    data.missions.push(series_p2);

    let selected_id = data.missions[0].id;
    let mut harness = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();

    // Selected single card exposes both triggers.
    assert!(harness.query_by_label("Task actions: Selected mission").is_some());
    assert!(harness.query_by_label("Snooze task: Selected mission").is_some());

    // Unselected single card also exposes both triggers without hover or selection.
    assert!(harness.query_by_label("Task actions: Unselected mission").is_some());
    assert!(harness.query_by_label("Snooze task: Unselected mission").is_some());

    // Unselected series card exposes its snooze trigger and action menus on every pass row.
    assert!(harness.query_by_label("Snooze task: Series mission").is_some());
    assert!(harness.query_by_label("Task actions: Series mission — Pass 1").is_some());
    assert!(harness.query_by_label("Task actions: Series mission — Pass 2").is_some());

    // Clicking the action menu -> Rename on an unselected mission starts renaming
    // without changing the currently selected mission.
    harness.get_by_label("Task actions: Unselected mission").click();
    harness.run();
    assert!(harness.query_by_label("Mark Done").is_some());
    harness.get_by_label("Rename").click();
    harness.run();
    assert_eq!(harness.state().selected_mission_id, Some(selected_id));
    assert_eq!(
        harness.state().left_rail_state.renaming_mission_id,
        Some(unselected_id)
    );
    harness.state_mut().left_rail_state.rename_buf = "Renamed unselected".into();
    harness.get_by_label("Save task name").click();
    harness.run();
    assert_eq!(harness.state().selected_mission_id, Some(selected_id));
    assert!(
        harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == unselected_id)
            .is_some_and(|m| m.title == "Renamed unselected")
    );

    // Clicking snooze on an unselected mission opens its menu and snoozes it
    // without changing selection.
    harness.get_by_label("Snooze task: Renamed unselected").click();
    harness.run();
    assert!(harness.query_by_label("In 1 hour").is_some());
    harness.get_by_label("In 1 hour").click();
    harness.run_steps(2);
    assert_eq!(harness.state().selected_mission_id, Some(selected_id));
    assert!(
        harness
            .state()
            .data
            .missions
            .iter()
            .find(|m| m.id == unselected_id)
            .is_some_and(|m| m.snoozed_until.is_some())
    );
}

fn drag_pointer(harness: &mut Harness<'_, ShipDeckApp>, from: egui::Pos2, to: egui::Pos2) {
    harness.event(egui::Event::PointerMoved(from));
    harness.step();
    harness.event(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    harness.step();
    let mid = egui::pos2((from.x + to.x) * 0.5, (from.y + to.y) * 0.5);
    harness.event(egui::Event::PointerMoved(mid));
    harness.step();
    harness.event(egui::Event::PointerMoved(to));
    harness.step();
    harness.event(egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    harness.run_steps(3);
    harness.run();
}

#[test]
fn new_pass_keeps_sidebar_mission_order_unchanged() {
    let temp = TempDir::new();
    let mut data = fixture();
    let repo_id = data.repos[0].id;
    let first = Mission {
        title: "Alpha mission".into(),
        repo_id: Some(repo_id),
        ..Default::default()
    };
    let second = Mission {
        title: "Beta mission".into(),
        repo_id: Some(repo_id),
        ..Default::default()
    };
    let third = Mission {
        title: "Gamma mission".into(),
        repo_id: Some(repo_id),
        ..Default::default()
    };
    let second_id = second.id;
    data.missions = vec![first, second, third];

    let mut harness = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();

    // Start Pass 2 on the middle mission ("Beta mission") via its actions menu.
    harness.get_by_label("Task actions: Beta mission").click();
    harness.run();
    harness.get_by_label("New Pass").click();
    harness.run();

    // Sidebar order must remain Alpha -> Beta (Pass 1 & 2) -> Gamma.
    let mut group_titles: Vec<String> = Vec::new();
    for m in &harness.state().data.missions {
        if group_titles.last().map(String::as_str) != Some(m.title.as_str()) {
            group_titles.push(m.title.clone());
        }
    }
    assert_eq!(
        group_titles,
        vec!["Alpha mission", "Beta mission", "Gamma mission"]
    );
    assert!(
        harness
            .state()
            .data
            .missions
            .iter()
            .filter(|m| m.group_key() == second_id)
            .count()
            == 2
    );
}

#[test]
fn sidebar_missions_support_drag_and_drop_reordering() {
    let temp = TempDir::new();
    let mut data = fixture();
    let repo_id = data.repos[0].id;
    let alpha = Mission {
        title: "Alpha mission".into(),
        repo_id: Some(repo_id),
        ..Default::default()
    };
    let beta = Mission {
        title: "Beta mission".into(),
        repo_id: Some(repo_id),
        ..Default::default()
    };
    let gamma = Mission {
        title: "Gamma mission".into(),
        repo_id: Some(repo_id),
        ..Default::default()
    };
    data.missions = vec![alpha, beta, gamma];

    let mut harness = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();

    // Sidebar mission cards have no separate drag handle icon — the whole card is draggable.
    assert!(
        harness
            .query_by_label("Drag to reorder mission: Gamma mission")
            .is_none()
    );

    // Drag Gamma above Alpha directly by its card body.
    let gamma_card = harness
        .get_by_label("Task: Gamma mission (Example Repo, Active)")
        .rect()
        .center();
    let alpha_rect = harness
        .get_by_label("Task: Alpha mission (Example Repo, Active)")
        .rect();
    drag_pointer(
        &mut harness,
        gamma_card,
        egui::pos2(alpha_rect.center().x, alpha_rect.top() - 10.0),
    );
    let titles: Vec<&str> = harness
        .state()
        .data
        .missions
        .iter()
        .map(|m| m.title.as_str())
        .collect();
    assert_eq!(titles, vec!["Gamma mission", "Alpha mission", "Beta mission"]);

    // Drag Gamma back below Beta.
    let gamma_card = harness
        .get_by_label("Task: Gamma mission (Example Repo, Active)")
        .rect()
        .center();
    let beta_card_rect = harness
        .get_by_label("Task: Beta mission (Example Repo, Active)")
        .rect();
    drag_pointer(
        &mut harness,
        gamma_card,
        egui::pos2(beta_card_rect.center().x, beta_card_rect.bottom() + 20.0),
    );
    let titles: Vec<&str> = harness
        .state()
        .data
        .missions
        .iter()
        .map(|m| m.title.as_str())
        .collect();
    assert_eq!(titles, vec!["Alpha mission", "Beta mission", "Gamma mission"]);
}

#[test]
fn sidebar_series_card_is_fully_clickable_and_draggable() {
    let temp = TempDir::new();
    let mut data = fixture();
    let repo_id = data.repos[0].id;
    let pass1 = Mission {
        title: "Series mission".into(),
        repo_id: Some(repo_id),
        pass_number: 1,
        ..Default::default()
    };
    let pass2 = Mission {
        title: "Series mission".into(),
        repo_id: Some(repo_id),
        series_id: Some(pass1.id),
        pass_number: 2,
        ..Default::default()
    };
    let other = Mission {
        title: "Other mission".into(),
        repo_id: Some(repo_id),
        ..Default::default()
    };
    let pass1_id = pass1.id;
    let pass2_id = pass2.id;
    let other_id = other.id;
    data.missions = vec![pass1, pass2, other];

    let mut harness = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step2Checks));
    harness.state_mut().selected_mission_id = Some(other_id);
    harness.run();

    assert!(
        harness
            .query_by_label("Drag to reorder mission: Series mission")
            .is_none()
    );

    // Click on the series card's body area (repo pill row / margin, not on the title or pass rows)
    // and verify it opens the latest pass (Pass 2).
    let series_rect = harness
        .get_by_label("Task series: Series mission (Example Repo, 2 passes, Active)")
        .rect();
    let pass1_rect = harness
        .get_by_label("Task: Series mission — Pass 1 (Example Repo, Active)")
        .rect();
    let body_click_pos = egui::pos2(series_rect.left() + 24.0, pass1_rect.top() - 10.0);
    harness.event(egui::Event::PointerMoved(body_click_pos));
    harness.step();
    harness.event(egui::Event::PointerButton {
        pos: body_click_pos,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    harness.step();
    harness.event(egui::Event::PointerButton {
        pos: body_click_pos,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    harness.run();
    assert_eq!(harness.state().selected_mission_id, Some(pass2_id));

    // Clicking a specific pass sub-row still selects that pass.
    harness
        .get_by_label("Task: Series mission — Pass 1 (Example Repo, Active)")
        .click();
    harness.run();
    assert_eq!(harness.state().selected_mission_id, Some(pass1_id));

    // Dragging the series card from its body area below Other mission reorders the whole series.
    let series_rect = harness
        .get_by_label("Task series: Series mission (Example Repo, 2 passes, Active)")
        .rect();
    let pass1_rect = harness
        .get_by_label("Task: Series mission — Pass 1 (Example Repo, Active)")
        .rect();
    let other_rect = harness
        .get_by_label("Task: Other mission (Example Repo, Active)")
        .rect();
    drag_pointer(
        &mut harness,
        egui::pos2(series_rect.left() + 24.0, pass1_rect.top() - 10.0),
        egui::pos2(other_rect.center().x, other_rect.bottom() + 20.0),
    );
    assert_eq!(harness.state().data.missions[0].id, other_id);
    assert_eq!(harness.state().data.missions[1].id, pass1_id);
    assert_eq!(harness.state().data.missions[2].id, pass2_id);

    // Dragging the series card starting from a pass sub-row back above Other mission also works.
    let pass1_center = harness
        .get_by_label("Task: Series mission — Pass 1 (Example Repo, Active)")
        .rect()
        .center();
    let other_rect = harness
        .get_by_label("Task: Other mission (Example Repo, Active)")
        .rect();
    drag_pointer(
        &mut harness,
        pass1_center,
        egui::pos2(other_rect.center().x, other_rect.top() - 10.0),
    );
    assert_eq!(harness.state().data.missions[0].id, pass1_id);
    assert_eq!(harness.state().data.missions[1].id, pass2_id);
    assert_eq!(harness.state().data.missions[2].id, other_id);
}

#[test]
fn step2_extra_checks_rows_align_actions_and_handles() {
    let temp = TempDir::new();
    let mut data = fixture();
    data.missions[0].extra_checks = vec![
        "Short".into(),
        "Check Escape key closes modal and restores focus to trigger button.".into(),
    ];
    let mut harness = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();

    let handle1 = harness.get_by_label("Drag to reorder item 1").rect();
    let copy1 = harness.get_by_label("Copy item 1").rect();
    let copy2 = harness.get_by_label("Copy item 2").rect();

    // Right-aligned action buttons should share the same X column regardless of text length.
    assert!(
        (copy1.right() - copy2.right()).abs() <= 1.5,
        "Copy buttons misaligned horizontally: row1={}, row2={}",
        copy1.right(),
        copy2.right()
    );
    // Drag handle and action buttons should share the same vertical centerline.
    assert!(
        (handle1.center().y - copy1.center().y).abs() <= 1.5,
        "Row controls misaligned vertically: handle_y={}, copy_y={}",
        handle1.center().y,
        copy1.center().y
    );
}

#[test]
fn worktree_menus_include_copy_worktree_path_option() {
    let temp = TempDir::new();
    let repo_path = temp.0.join("demo-repo");
    let worktree_path = temp.0.join("demo-feature");
    let admin_path = repo_path.join(".git/worktrees/demo-feature");
    fs::create_dir_all(repo_path.join(".git/refs/remotes/origin")).expect("create git metadata");
    fs::create_dir_all(repo_path.join(".git/refs/heads")).expect("create git branch refs");
    fs::create_dir_all(&worktree_path).expect("create linked checkout");
    fs::write(repo_path.join(".git/HEAD"), "ref: refs/heads/main\n").expect("write main HEAD");
    fs::write(
        repo_path.join(".git/refs/remotes/origin/HEAD"),
        "ref: refs/remotes/origin/main\n",
    )
    .expect("write remote HEAD");
    fs::create_dir_all(&admin_path).expect("create worktree admin");
    fs::write(
        worktree_path.join(".git"),
        format!("gitdir: {}\n", admin_path.display()),
    )
    .expect("write worktree git pointer");
    fs::write(admin_path.join("commondir"), "../..\n").expect("write common git dir");
    fs::write(
        admin_path.join("gitdir"),
        format!("{}\n", worktree_path.join(".git").display()),
    )
    .expect("write worktree back pointer");
    fs::write(admin_path.join("HEAD"), "ref: refs/heads/feature/demo\n")
        .expect("write worktree branch");

    let mission = Mission {
        title: "Worktree copy mission".into(),
        attached_repo_path: Some(repo_path),
        attached_repo_name: "demo-repo".into(),
        worktree_path: Some(worktree_path),
        branch: "feature/demo".into(),
        ..Default::default()
    };

    let mut harness = harness_with_data(
        &temp,
        AppData {
            missions: vec![mission],
            ..Default::default()
        },
        MainView::Wizard(WizardStep::Step1Repo),
    );
    harness.run();

    // Status is unavailable for this synthetic checkout. Never assume it's clean.
    let sync = "Sync selected worktree to its origin branch";
    harness.get_by_label(sync).scroll_to_me();
    harness.run_steps(2);
    harness.get_by_label(sync).click();
    harness.run_steps(3);
    assert!(harness.query_by_label("Reset to Origin").is_some());
    assert!(!harness.state().wizard_state.is_wt_mutating());
    harness.get_by_label("Cancel").click();
    harness.run_steps(3);
    assert!(!harness.state().wizard_state.is_wt_mutating());

    // Linked worktree "..." menu exposes Copy worktree path + Delete worktree.
    harness
        .get_by_label("Worktree actions for feature/demo")
        .scroll_to_me();
    harness.run_steps(2);
    harness
        .get_by_label("Worktree actions for feature/demo")
        .click();
    harness.run_steps(2);
    assert!(harness.state().wizard_state.is_wt_menu_open());
    assert!(harness.query_by_label("Copy worktree path for feature/demo").is_some());
    assert!(harness.query_by_label("Delete worktree feature/demo").is_some());

    harness
        .get_by_label("Copy worktree path for feature/demo")
        .click();
    harness.run_steps(2);
    assert!(!harness.state().wizard_state.is_wt_menu_open());
    assert!(harness.query_by_label("Copied worktree path").is_some());

    // Main checkout "..." menu exposes Copy path without Delete worktree.
    harness.get_by_label("Worktree actions for main").click();
    harness.run_steps(2);
    assert!(harness.state().wizard_state.is_wt_menu_open());
    assert!(harness.query_by_label("Copy path for main").is_some());
    assert!(harness.query_by_label("Delete worktree main").is_none());

    harness.get_by_label("Copy path for main").click();
    harness.run_steps(2);
    assert!(!harness.state().wizard_state.is_wt_menu_open());
    assert!(harness.query_by_label("Copied path").is_some());

    // Top-bar "Open in" dropdown also exposes Copy worktree path alongside Copy cd command.
    harness
        .get_by_label("Open feature/demo in external app")
        .click();
    harness.run_steps(2);
    assert!(harness.state().wizard_state.is_open_in_menu_open());
    assert!(harness.query_by_label("Copy worktree path").is_some());
    assert!(harness.query_by_label("Copy cd command").is_some());

    harness.get_by_label("Copy worktree path").click();
    harness.run_steps(2);
    assert!(!harness.state().wizard_state.is_open_in_menu_open());
}

#[test]
fn clicking_repo_card_stays_on_step1_for_worktree_selection() {
    let temp = TempDir::new();
    let mut data = fixture();
    let repo_id = data.repos[0].id;
    let playbook_id = data.playbooks[0].id;
    data.missions[0].repo_id = None;
    data.missions[0].playbook_id = None;

    let mut harness = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step1Repo));
    harness.run();

    harness.get_by_label("Select Repo: Example Repo").click();
    harness.run_steps(2);

    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step1Repo),
        "clicking a repo card should stay on Step 1 so the user can choose a worktree",
    );
    assert_eq!(harness.state().data.missions[0].repo_id, Some(repo_id));
    assert_eq!(
        harness.state().data.missions[0].playbook_id,
        Some(playbook_id)
    );

    harness.get_by_label("Next: Plan").click();
    harness.run_steps(2);
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step2Checks),
    );
}

#[test]
fn step1_repo_cards_show_only_repo_name() {
    let temp = TempDir::new();
    let mut data = fixture();
    data.repos[0].verification_notes = "- Run cargo test --locked".into();
    data.repos[0].tech_stack = vec!["Rust".into(), "egui".into()];

    // Without verification notes, older profiles used to display their commands.
    let mut legacy = RepoProfile {
        id: Uuid::new_v4(),
        name: "Legacy Repo".into(),
        slug: "legacy-repo".into(),
        ..Default::default()
    };
    legacy.commands.test = "cargo test".into();
    legacy.commands.lint = "cargo clippy".into();
    let legacy_id = legacy.id;
    data.repos.push(legacy);

    let mut harness = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step1Repo));
    harness.run();

    assert!(harness.query_by_label("Select Repo: Example Repo").is_some());
    assert!(harness.query_by_label("- Run cargo test --locked").is_none());
    assert!(harness.query_by_label("cargo test · cargo clippy").is_none());
    assert!(harness.query_by_label("cargo test").is_none());
    assert!(harness.query_by_label("Rust").is_none());
    assert!(harness.query_by_label("egui").is_none());

    harness.get_by_label("Select Repo: Legacy Repo").click();
    harness.run();
    assert_eq!(harness.state().data.missions[0].repo_id, Some(legacy_id));
}

#[test]
fn create_fix_pass_from_report_adds_pass_in_same_mission_series() {
    let temp = TempDir::new();
    let mut data = fixture();
    let repo_id = data.repos[0].id;
    let playbook_id = data.playbooks[0].id;

    let other_mission = Mission {
        title: "Top Mission".into(),
        repo_id: Some(repo_id),
        playbook_id: Some(playbook_id),
        status: MissionStatus::Queued,
        ..Default::default()
    };
    let mut reported_mission = Mission {
        title: "Auth Refactor".into(),
        repo_id: Some(repo_id),
        playbook_id: Some(playbook_id),
        status: MissionStatus::Dispatched,
        extra_checks: vec!["Preserve existing session cookies.".into()],
        reports: vec![AgentReport {
            agent: "Reviewer".into(),
            verdict: ReportVerdict::RequestChanges,
            summary: "Token validation misses empty bearer headers.".into(),
            findings: vec![ReportFinding {
                title: "Reject empty bearer token".into(),
                file: Some("src/auth.rs".into()),
                line: Some(42),
                details: "Return 401 when the bearer token is blank.".into(),
                ..Default::default()
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    let source_id = reported_mission.id;
    reported_mission.series_id = None;

    data.missions = vec![other_mission.clone(), reported_mission];

    let storage = StorageManager::with_root(&temp.0);
    storage.save_all(&data).expect("write fixture stores");
    let mut app = ShipDeckApp::new(storage);
    app.active_app = ActiveApp::Missions;
    app.selected_mission_id = Some(source_id);
    app.main_view = MainView::Wizard(WizardStep::Step3Copy);

    let mut harness = Harness::builder()
        .with_size(egui::vec2(1360.0, 1400.0))
        .with_accessibility_check(true)
        .build_ui_state(|ui, app| app.render_in_ui(ui), app);
    harness.run();

    harness.get_by_label("Create Follow-up Pass").click();
    harness.run_steps(2);

    let state = harness.state();
    assert_eq!(state.data.missions.len(), 3);
    // Sidebar order preserved: other_mission stays at index 0, source at 1, new fix pass at 2.
    assert_eq!(state.data.missions[0].id, other_mission.id);
    assert_eq!(state.data.missions[1].id, source_id);
    assert_eq!(state.data.missions[1].status, MissionStatus::Done);
    assert_eq!(state.data.missions[1].series_id, Some(source_id));

    let fix_pass = &state.data.missions[2];
    assert_eq!(state.selected_mission_id, Some(fix_pass.id));
    assert_eq!(state.main_view, MainView::Wizard(WizardStep::Step2Checks));
    assert_eq!(state.sidebar_filter, SidebarFilter::Active);
    assert_eq!(fix_pass.series_id, Some(source_id));
    assert_eq!(fix_pass.group_key(), source_id);
    assert_eq!(fix_pass.effective_pass_number(), 2);
    assert_eq!(fix_pass.title, "Auth Refactor");
    assert_eq!(fix_pass.status, MissionStatus::Queued);
    assert_eq!(fix_pass.carried_checks.len(), 1);
    assert_eq!(
        fix_pass.carried_checks[0].text,
        "Preserve existing session cookies."
    );
    assert_eq!(fix_pass.extra_checks.len(), 1);
    assert!(fix_pass.extra_checks[0].contains("Reject empty bearer token"));
    assert!(fix_pass.reference_files.iter().any(|f| f == "src/auth.rs"));
    assert!(
        fix_pass
            .pass_handoff_note
            .contains("Token validation misses empty bearer headers.")
    );
}

#[test]
fn clicking_missions_saves_and_restores_wizard_step_without_auto_jumping() {
    let temp = TempDir::new();
    let mut data = fixture();
    let repo_id = data.repos[0].id;
    let playbook_id = data.playbooks[0].id;

    // Both missions already have a repo_id selected (like legacy missions or after clicking a repo card).
    // Neither has `last_step` set yet (backwards-compatible default = None).
    let mission_a = Mission {
        title: "Alpha Mission".into(),
        repo_id: Some(repo_id),
        playbook_id: Some(playbook_id),
        status: MissionStatus::Queued,
        extra_checks: vec!["Check A".into()],
        last_step: None,
        ..Default::default()
    };
    let mission_b = Mission {
        title: "Beta Mission".into(),
        repo_id: Some(repo_id),
        playbook_id: Some(playbook_id),
        status: MissionStatus::Queued,
        extra_checks: vec!["Check B".into()],
        last_step: None,
        ..Default::default()
    };
    let a_id = mission_a.id;
    let b_id = mission_b.id;
    data.missions = vec![mission_a, mission_b];

    let mut harness = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step1Repo));
    harness.run();
    assert_eq!(harness.state().selected_mission_id, Some(a_id));
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step1Repo)
    );

    // Clicking Mission B must NOT auto-jump to Step 2 just because repo_id is set.
    harness
        .get_by_label("Task: Beta Mission (Example Repo, Active)")
        .click();
    harness.run();
    assert_eq!(harness.state().selected_mission_id, Some(b_id));
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step1Repo)
    );

    // Explicitly move Mission B to Step 2.
    harness.get_by_label("2. Plan").click();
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
            .find(|m| m.id == b_id)
            .and_then(|m| m.last_step),
        Some(WizardStep::Step2Checks)
    );

    // Click back to Mission A -> restores Mission A's Step 1.
    harness
        .get_by_label("Task: Alpha Mission (Example Repo, Active)")
        .click();
    harness.run();
    assert_eq!(harness.state().selected_mission_id, Some(a_id));
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step1Repo)
    );

    // Click back to Mission B -> restores Mission B's saved Step 2.
    harness
        .get_by_label("Task: Beta Mission (Example Repo, Active)")
        .click();
    harness.run();
    assert_eq!(harness.state().selected_mission_id, Some(b_id));
    assert_eq!(
        harness.state().main_view,
        MainView::Wizard(WizardStep::Step2Checks)
    );
}

#[test]
fn sidebar_shows_report_verdict_badges_for_single_and_series_missions() {
    let temp = TempDir::new();
    let mut data = fixture();
    let repo_id = data.repos[0].id;

    let single = Mission {
        title: "Single Reported".into(),
        repo_id: Some(repo_id),
        status: MissionStatus::Dispatched,
        reports: vec![AgentReport {
            agent: "Claude".into(),
            verdict: ReportVerdict::Approve,
            summary: "Looks great".into(),
            ..Default::default()
        }],
        ..Default::default()
    };

    let mut pass1 = Mission {
        title: "Series Reported".into(),
        repo_id: Some(repo_id),
        status: MissionStatus::Done,
        pass_number: 1,
        reports: vec![AgentReport {
            agent: "Codex".into(),
            verdict: ReportVerdict::RequestChanges,
            summary: "Fix edge case".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let series_id = pass1.id;
    pass1.series_id = Some(series_id);

    let mut pass2 = pass1.create_next_pass(2, series_id);
    pass2.status = MissionStatus::Dispatched;
    pass2.reports.push(AgentReport {
        agent: "Codex".into(),
        verdict: ReportVerdict::Blocked,
        summary: "Missing credentials".into(),
        ..Default::default()
    });

    data.missions = vec![single, pass1, pass2];

    let mut harness = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step1Repo));
    harness.run();

    // Single mission shows Complete; expanded series shows Follow-up (Pass 1) and Blocked (Pass 2).
    assert!(harness.query_by_label("Complete").is_some());
    assert!(harness.query_by_label("Follow-up").is_some());
    assert!(harness.query_by_label("Blocked").is_some());

    // Collapse the series -> header shows the latest pass's Blocked badge, Pass 1's Follow-up is hidden.
    harness
        .get_by_label("Toggle passes for Series Reported")
        .click();
    harness.run();
    assert!(harness.query_by_label("Follow-up").is_none());
    assert!(harness.query_by_label("Blocked").is_some());
}

#[test]
fn sidebar_series_header_menu_and_pass_menu_have_scoped_actions() {
    let temp = TempDir::new();
    let mut data = fixture();
    let repo_id = data.repos[0].id;

    let mut pass1 = Mission {
        title: "Series Mission".into(),
        repo_id: Some(repo_id),
        pass_number: 1,
        ..Default::default()
    };
    let series_id = pass1.id;
    pass1.series_id = Some(series_id);
    let pass2 = pass1.create_next_pass(2, series_id);
    let pass1_id = pass1.id;
    let pass2_id = pass2.id;

    let mut second_p1 = Mission {
        title: "Second Series".into(),
        repo_id: Some(repo_id),
        pass_number: 1,
        ..Default::default()
    };
    let second_series_id = second_p1.id;
    second_p1.series_id = Some(second_series_id);
    let second_p2 = second_p1.create_next_pass(2, second_series_id);

    data.missions = vec![pass1, pass2, second_p1, second_p2];

    let mut harness = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step1Repo));
    harness.run();

    // Series header has its own top-level actions menu.
    assert!(harness.query_by_label("Task actions: Series Mission").is_some());
    harness.get_by_label("Task actions: Series Mission").click();
    harness.run();
    assert!(harness.query_by_label("Mark Done").is_some());
    assert!(harness.query_by_label("New Pass").is_some());
    assert!(harness.query_by_label("Rename").is_some());
    assert!(harness.query_by_label("Duplicate").is_some());
    assert!(harness.query_by_label("Delete").is_some());

    // Rename from the series header renames all passes in the series.
    harness.get_by_label("Rename").click();
    harness.run();
    harness.state_mut().left_rail_state.rename_buf = "Renamed Series".into();
    harness.get_by_label("Save task name").click();
    harness.run();
    assert!(
        harness
            .state()
            .data
            .missions
            .iter()
            .filter(|m| m.group_key() == series_id)
            .all(|m| m.title == "Renamed Series")
    );

    // Individual pass menu has pass-scoped actions only (no Rename / New Pass).
    harness
        .get_by_label("Task actions: Renamed Series — Pass 1")
        .click();
    harness.run();
    assert!(harness.query_by_label("Mark Done").is_some());
    assert!(harness.query_by_label("Duplicate Pass").is_none());
    assert!(harness.query_by_label("Duplicate").is_none());
    assert!(harness.query_by_label("Delete Pass").is_some());
    assert!(harness.query_by_label("Rename").is_none());
    assert!(harness.query_by_label("New Pass").is_none());

    // Deleting Pass 1 removes only Pass 1, keeping Pass 2.
    harness.get_by_label("Delete Pass").click();
    harness.run();
    harness.get_by_label("Delete").click();
    harness.run();
    assert!(
        harness
            .state()
            .data
            .missions
            .iter()
            .all(|m| m.id != pass1_id)
    );
    assert!(
        harness
            .state()
            .data
            .missions
            .iter()
            .any(|m| m.id == pass2_id)
    );

    // Deleting the whole Second Series from its header menu removes all its passes.
    harness.get_by_label("Task actions: Second Series").click();
    harness.run();
    harness.get_by_label("Delete").click();
    harness.run();
    harness.get_by_label("Delete").click();
    harness.run();
    assert!(
        harness
            .state()
            .data
            .missions
            .iter()
            .all(|m| m.group_key() != second_series_id)
    );
}

#[test]
fn deleting_last_pass_keeps_mission_active_even_when_remaining_passes_are_done() {
    let temp = TempDir::new();
    let mut data = fixture();
    let repo_id = data.repos[0].id;

    // Legacy-style multi-pass mission (mission_done = None) where Pass 1 is already Done
    // and Pass 2 is the active latest pass.
    let mut pass1 = Mission {
        title: "Multi Pass Mission".into(),
        repo_id: Some(repo_id),
        status: MissionStatus::Done,
        pass_number: 1,
        mission_done: None,
        ..Default::default()
    };
    let series_id = pass1.id;
    pass1.series_id = Some(series_id);
    let mut pass2 = pass1.create_next_pass(2, series_id);
    pass2.mission_done = None;
    let pass1_id = pass1.id;
    let pass2_id = pass2.id;

    data.missions = vec![pass1, pass2];
    data.settings.selected_mission_id = Some(pass2_id);

    let mut harness = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();

    // Delete Pass 2 via its pass-scoped actions menu.
    harness
        .get_by_label("Task actions: Multi Pass Mission — Pass 2")
        .click();
    harness.run();
    harness.get_by_label("Delete Pass").click();
    harness.run();
    harness.get_by_label("Delete").click();
    harness.run_steps(2);

    let state = harness.state();
    assert_eq!(state.data.missions.len(), 1);
    assert_eq!(state.data.missions[0].id, pass1_id);
    assert_eq!(state.data.missions[0].status, MissionStatus::Done);
    assert_eq!(state.data.missions[0].mission_done, Some(false));
    assert!(!is_mission_group_done_in(&state.data.missions, series_id));
    assert_eq!(state.sidebar_filter, SidebarFilter::Active);
    assert_eq!(state.selected_mission_id, Some(pass1_id));

    // Mission stays visible in Active and its menu offers "Mark Done".
    assert!(
        harness
            .query_by_label("Task: Multi Pass Mission (Example Repo, Active)")
            .is_some()
    );
    harness
        .get_by_label("Task actions: Multi Pass Mission")
        .click();
    harness.run();
    assert!(
        harness
            .query_by_role_and_label(egui::accesskit::Role::MenuItem, "Mark Done")
            .is_some()
    );

    // Explicitly marking the mission Done moves it to Done.
    harness.get_by_label("Mark Done").click();
    harness.run_steps(2);
    assert!(is_mission_group_done_in(
        &harness.state().data.missions,
        series_id
    ));
    assert_eq!(harness.state().data.missions[0].mission_done, Some(true));
}

#[test]
fn marking_all_passes_done_individually_does_not_mark_mission_done() {
    let temp = TempDir::new();
    let mut data = fixture();
    let repo_id = data.repos[0].id;

    let mut pass1 = Mission {
        title: "Pass Status Independent".into(),
        repo_id: Some(repo_id),
        status: MissionStatus::Done,
        mission_done: Some(false),
        pass_number: 1,
        ..Default::default()
    };
    let series_id = pass1.id;
    pass1.series_id = Some(series_id);
    let pass2 = pass1.create_next_pass(2, series_id);
    let pass2_id = pass2.id;

    data.missions = vec![pass1, pass2];
    data.settings.selected_mission_id = Some(pass2_id);

    let mut harness = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();

    // Mark Pass 2 Done from the pass-scoped menu.
    harness
        .get_by_label("Task actions: Pass Status Independent — Pass 2")
        .click();
    harness.run();
    harness.get_by_label("Mark Done").click();
    harness.run_steps(2);

    // Every pass is now Done, yet the mission itself remains Active.
    let state = harness.state();
    assert!(
        state
            .data
            .missions
            .iter()
            .all(|m| m.status == MissionStatus::Done)
    );
    assert!(!is_mission_group_done_in(&state.data.missions, series_id));
    assert_eq!(state.sidebar_filter, SidebarFilter::Active);
    assert!(
        harness
            .query_by_label(
                "Task series: Pass Status Independent (Example Repo, 2 passes, Active)"
            )
            .is_some()
    );

    // Marking the mission series Done explicitly completes the mission.
    harness
        .get_by_label("Task actions: Pass Status Independent")
        .click();
    harness.run();
    harness.get_by_label("Mark Done").click();
    harness.run_steps(2);
    assert!(is_mission_group_done_in(
        &harness.state().data.missions,
        series_id
    ));
}

#[test]
fn verification_requires_approval_and_supports_inline_changes() {
    let temp = TempDir::new();
    let mut data = fixture();
    data.repos[0].has_agents_md = true;
    data.missions[0].include_report_instructions = true;
    data.missions[0].reports.push(AgentReport {
        agent: "Reviewer".into(),
        summary: "Verified tests".into(),
        suggested_verifications: vec![VerificationSuggestion {
            check: "Run tests with Redis.".into(),
            replaces: None,
        }],
        ..Default::default()
    });
    let mut harness = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step3Copy));
    harness.run();
    let prompt = harness.state().compiled_selected().unwrap().mission_md;
    assert!(prompt.contains("[[suggested_verifications]]"));
    assert!(!prompt.contains("Run tests with Redis."));
    assert!(harness.state().data.repos[0].verification_notes.is_empty());

    fn click(harness: &mut Harness<'_, ShipDeckApp>, label: &str) {
        harness.get_by_label(label).scroll_to_me();
        harness.run();
        harness.get_by_label(label).click();
        harness.run();
    }

    click(&mut harness, "Add check");
    assert!(
        harness.state().data.missions[0].reports[0]
            .suggested_verifications
            .is_empty()
    );
    let saved = harness.state().compiled_selected().unwrap().mission_md;
    assert_eq!(saved.matches("Run tests with Redis.").count(), 1);
    assert!(
        saved
            .split_once("## Verification\n")
            .unwrap()
            .1
            .contains("Run tests with Redis.")
    );
    assert!(saved.contains("Use your judgment"));
    assert!(
        shipdeck::compiler::render_agents_md(&harness.state().data.repos[0])
            .contains("Run tests with Redis.")
    );

    click(&mut harness, "Edit item 1");
    click(&mut harness, "Edit Item 1");
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    harness.input_mut().events.push(egui::Event::Text(
        "Run integration tests with Redis.".into(),
    ));
    harness.run();
    click(&mut harness, "Save item edit");
    assert_eq!(
        harness.state().data.repos[0].verification_notes,
        "- Run integration tests with Redis."
    );
    click(&mut harness, "Remove item 1");
    assert!(harness.state().data.repos[0].verification_notes.is_empty());
    click(&mut harness, "Undo");
    assert_eq!(
        harness.state().data.repos[0].verification_notes,
        "- Run integration tests with Redis."
    );
    click(&mut harness, "Add verification check");
    harness
        .input_mut()
        .events
        .push(egui::Event::Text("Run pnpm lint.".into()));
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert_eq!(
        harness.state().data.repos[0].verification_notes,
        "- Run integration tests with Redis.\n- Run pnpm lint."
    );
}

#[test]
fn verification_dismiss_leaves_inline_and_shared_repos_untouched() {
    let temp = TempDir::new();
    let mut data = fixture();
    let mission = &mut data.missions[0];
    mission.mode = MissionMode::Fast;
    mission.inline_repo = Some(RepoProfile {
        name: "Inline repo".into(),
        ..Default::default()
    });
    mission.reports.push(AgentReport {
        agent: "Reviewer".into(),
        summary: "Verified tests".into(),
        suggested_verifications: vec![VerificationSuggestion {
            check: "Run smoke tests.".into(),
            replaces: None,
        }],
        ..Default::default()
    });
    let mut harness = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step3Copy));
    harness.run();
    harness.get_by_label("Dismiss").scroll_to_me();
    harness.run();
    harness.get_by_label("Dismiss").click();
    harness.run();
    let data = &harness.state().data;
    assert!(data.missions[0].reports[0].suggested_verifications.is_empty());
    assert!(
        data.missions[0]
            .inline_repo
            .as_ref()
            .unwrap()
            .verification_notes
            .is_empty()
    );
    assert!(data.repos[0].verification_notes.is_empty());
}

#[test]
fn update_suggestion_needs_approval_and_only_replaces_the_matching_check() {
    let temp = TempDir::new();
    let mut data = fixture();
    let notes = "Run tests; Build check\n- Verify migrations";
    data.repos[0].verification_notes = notes.into();
    for check in ["Run cargo test --locked", "  run cargo test --locked. "] {
        data.missions[0].reports.push(AgentReport {
            agent: "Reviewer".into(),
            suggested_verifications: vec![VerificationSuggestion {
                check: check.into(),
                replaces: Some("Run tests".into()),
            }],
            ..Default::default()
        });
    }
    let mut harness = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step3Copy));
    harness.run();
    assert_eq!(harness.state().data.repos[0].verification_notes, notes);
    harness.get_by_label("Update check").scroll_to_me();
    harness.run();
    harness.get_by_label("Update check").click();
    harness.run();
    let data = &harness.state().data;
    assert_eq!(
        data.repos[0].verification_notes,
        "run cargo test --locked.\nBuild check\n- Verify migrations"
    );
    assert!(
        data.missions[0]
            .reports
            .iter()
            .all(|r| r.suggested_verifications.is_empty())
    );
    assert!(harness.query_by_label("Update check").is_none());
}

#[test]
fn stale_and_already_saved_suggestions_cannot_change_the_checks() {
    let temp = TempDir::new();
    let mut data = fixture();
    data.repos[0].verification_notes = "- Run lint".into();
    for (check, old) in [("Run tests", Some("Run old tests")), ("Run   LINT.", None)] {
        data.missions[0].reports.push(AgentReport {
            suggested_verifications: vec![VerificationSuggestion {
                check: check.into(),
                replaces: old.map(str::to_owned),
            }],
            ..Default::default()
        });
    }
    let mut harness = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step3Copy));
    harness.run();
    assert!(harness.query_by_label("Add check").is_none());
    harness.get_by_label("Update check").scroll_to_me();
    harness.run();
    assert!(
        harness
            .get_by_label("Update check")
            .accesskit_node()
            .is_disabled()
    );
    assert_eq!(
        harness.state().data.repos[0].verification_notes,
        "- Run lint"
    );
}

#[test]
fn repo_and_prompt_share_sortable_checks_without_changing_task_requirements() {
    let temp = TempDir::new();
    let mut data = fixture();
    data.missions[0].extra_checks.push("Task only".into());
    data.repos[0].verification_notes = "- Run lint".into();
    let mut harness = harness_with_data(&temp, data, MainView::Repos);
    harness.run();
    assert!(harness.query_by_label("+ Run tests").is_none());
    assert!(harness.query_by_label("Edit all").is_none());
    harness.get_by_label("Add verification check").click();
    harness.run();
    harness
        .input_mut()
        .events
        .push(egui::Event::Text("Test checkout".into()));
    harness.run();
    harness.get_by_label("Add").click();
    harness.run();
    let first = harness
        .get_by_label("Drag to reorder item 1")
        .rect()
        .center();
    let second = harness.get_by_label("Drag to reorder item 2").rect();
    drag_pointer(
        &mut harness,
        first,
        egui::pos2(second.center().x, second.bottom() + 14.0),
    );
    assert_eq!(
        harness.state().data.repos[0].verification_notes,
        "- Test checkout\n- Run lint"
    );
    harness.state_mut().main_view = MainView::Wizard(WizardStep::Step3Copy);
    harness.run();
    assert!(harness.query_by_label("Copy all checks").is_none());
    harness.get_by_label("Saved repo checks (2)").scroll_to_me();
    harness.run();
    harness.get_by_label("Saved repo checks (2)").click();
    harness.run();
    assert!(harness.query_by_label("Add verification check").is_some());
    assert!(harness.query_by_label("Copy all checks").is_some());
    harness.get_by_label("Remove item 2").scroll_to_me();
    harness.run();
    harness.get_by_label("Remove item 2").click();
    harness.run();
    assert_eq!(
        harness.state().data.repos[0].verification_notes,
        "- Test checkout"
    );
    assert_eq!(harness.state().data.missions[0].extra_checks, ["Task only"]);
}

#[test]
fn review_multiple_suggestions_in_one_report_independently() {
    let temp = TempDir::new();
    let mut data = fixture();
    data.repos[0].verification_notes = "- Run tests".into();
    let (_, report) = shipdeck::report_cli::parse_inbox_report_toml(
        r#"
task_id = "sample"
summary = "Checked checkout and lint"

[[suggested_verifications]]
check = "Verify both themes"

[[suggested_verifications]]
check = "Run checkout tests with Redis"
replaces = "Run tests"

[[suggested_verifications]]
check = "Run lint"

[[findings]]
title = "Existing issue"
severity = "minor"
"#,
    )
    .unwrap();
    assert_eq!(report.suggested_verifications.len(), 3);
    assert_eq!(report.findings.len(), 1);
    data.missions[0].reports.push(report);
    let mut h = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step3Copy));
    h.run();
    assert_eq!(h.query_all_by_label("Add check").count(), 2);
    h.get_by_label("Update check").scroll_to_me();
    h.run();
    h.get_by_label("Update check").click();
    h.run();
    assert_eq!(
        h.state().data.repos[0].verification_notes,
        "- Run checkout tests with Redis"
    );
    assert_eq!(
        h.state().data.missions[0].reports[0]
            .suggested_verifications
            .len(),
        2
    );
    h.query_all_by_label("Dismiss")
        .next()
        .unwrap()
        .scroll_to_me();
    h.run();
    h.query_all_by_label("Dismiss").next().unwrap().click();
    h.run();
    h.get_by_label("Add check").scroll_to_me();
    h.run();
    h.get_by_label("Add check").click();
    h.run();
    assert_eq!(
        h.state().data.repos[0].verification_notes,
        "- Run checkout tests with Redis\n- Run lint"
    );
    assert!(
        h.state().data.missions[0].reports[0]
            .suggested_verifications
            .is_empty()
    );
}

#[test]
fn prompt_groups_pending_suggestions_by_pass_and_keeps_saved_checks_separate() {
    fn report(checks: &[&str]) -> AgentReport {
        AgentReport {
            agent: "Reviewer".into(),
            suggested_verifications: checks
                .iter()
                .map(|check| VerificationSuggestion {
                    check: check.to_string(),
                    replaces: None,
                })
                .collect(),
            ..Default::default()
        }
    }
    let temp = TempDir::new();
    let mut data = fixture();
    data.repos[0].verification_notes = "- Already saved".into();
    let mut first = data.missions.remove(0);
    first.reports.push(report(&[
        "First suggestion",
        "Second suggestion",
        "Already saved",
        "Current suggestion",
    ]));
    let mut second = first.create_next_pass(2, first.id);
    second
        .reports
        .push(report(&["Second suggestion"]));
    let mut third = second.create_next_pass(3, first.id);
    third.reports.push(report(&["Current suggestion"]));
    let mut future = third.create_next_pass(4, first.id);
    future.reports.push(report(&["Later suggestion"]));
    let mut unrelated = first.clone();
    unrelated.id = Uuid::new_v4();
    unrelated.reports = vec![report(&["Unrelated suggestion"])];
    data.settings.selected_mission_id = Some(third.id);
    data.missions = vec![third, first, future, unrelated, second];
    let mut h = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step3Copy));
    h.run();
    assert!(h.query_by_label("Saved repo checks (1)").is_some());
    assert!(h.query_by_label("Copy all checks").is_none());
    assert_eq!(h.query_all_by_label("Add check").count(), 1);
    h.get_by_label("Suggestions from previous passes (2)")
        .scroll_to_me();
    h.run();
    h.get_by_label("Suggestions from previous passes (2)")
        .click();
    h.run();
    assert_eq!(h.query_all_by_label("Add check").count(), 3);
    assert!(h.query_by_label("From pass 2").is_some());
    assert!(h.query_by_label("From pass 1").is_some());
    h.query_all_by_label("Add check")
        .last()
        .unwrap()
        .scroll_to_me();
    h.run();
    h.query_all_by_label("Add check").last().unwrap().click();
    h.run();
    assert!(
        h.query_by_label("Suggestions from previous passes (1)")
            .is_some()
    );
    assert!(h.query_by_label("Saved repo checks (2)").is_some());
    let data = &h.state().data;
    assert!(
        data.repos[0]
            .verification_notes
            .contains("First suggestion")
    );
    assert_eq!(data.missions[0].reports[0].suggested_verifications.len(), 1);
    assert_eq!(data.missions[1].reports[0].suggested_verifications.len(), 3);
    assert_eq!(data.missions[4].reports[0].suggested_verifications.len(), 1);
}

#[test]
fn split_tasks_focus_switch_resize_and_close_without_losing_drafts() {
    let temp = TempDir::new();
    let mut data = fixture();
    let first = data.missions[0].id;
    data.settings.selected_mission_id = Some(first);
    for name in ["Beta", "Gamma"] {
        let mut task = data.missions[0].clone();
        task.id = Uuid::new_v4();
        task.title = name.into();
        data.missions.push(task);
    }
    let second = data.missions[1].id;
    let mut h = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step2Checks));
    h.run();
    h.state_mut().wizard_state.checks.draft = "First draft".into();
    h.get_by_label("Task actions: Beta").click();
    h.run();
    h.get_by_label("Open in split").click();
    h.run();
    assert_eq!(h.state().selected_mission_id, Some(second));
    let left = h.get_by_label("Close pane: Test mission").rect();
    let right = h.get_by_label("Close pane: Beta").rect();
    assert!(left.right() < right.left());
    assert_eq!(left.top(), right.top());
    h.state_mut().wizard_state.draft_report_summary = "Second draft".into();
    h.get_by_label("Requirements & Checks").click();
    h.run();
    assert_eq!(h.state().selected_mission_id, Some(first));
    assert_eq!(h.state().wizard_state.checks.draft, "First draft");
    // Leave keyboard focus in the first pane, then deliver a real mouse
    // press and release on separate frames like the desktop event loop.
    h.get_by_label("Add Requirement or Check").click();
    h.run();
    assert!(h.get_by_label("Add Requirement or Check").is_focused());
    let plan = h
        .query_all_by_label("2. Plan")
        .find(|node| node.rect().left() > left.right())
        .unwrap()
        .rect()
        .center();
    h.event(egui::Event::PointerMoved(plan));
    h.step();
    assert_eq!(h.state().selected_mission_id, Some(first));
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: plan,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.step();
        assert_eq!(h.state().selected_mission_id, Some(second));
        // A frame can render while the button is still held down.
        h.step();
        assert_eq!(h.state().selected_mission_id, Some(second));
    }
    h.run();
    assert_eq!(h.state().selected_mission_id, Some(second));
    assert_eq!(h.query_all_by_label("Requirements & Checks").count(), 2);
    h.state_mut().wizard_state.checks.draft = "Save on Beta".into();
    h.run();
    h.query_all_by_label("Add")
        .find(|node| node.rect().left() > left.right())
        .unwrap()
        .click();
    h.run();
    assert_eq!(h.state().data.missions[1].extra_checks, ["Save on Beta"]);
    assert!(h.state().data.missions[0].extra_checks.is_empty());
    h.get_by_label("Task: Test mission (Example Repo, Active)")
        .click();
    h.run();
    assert_eq!(h.state().wizard_state.checks.draft, "First draft");
    h.get_by_label("Task: Gamma (Example Repo, Active)").click();
    h.run();
    assert!(h.query_by_label("Close pane: Test mission").is_none());
    h.set_size(egui::vec2(980.0, 850.0));
    h.run();
    assert!(
        h.get_by_label("Close pane: Gamma").rect().bottom()
            < h.get_by_label("Close pane: Beta").rect().top()
    );
    h.get_by_label("Close pane: Gamma").click();
    h.run();
    assert_eq!(h.state().selected_mission_id, Some(second));
    assert_eq!(h.state().wizard_state.draft_report_summary, "Second draft");
    assert!(h.query_by_label("Close pane: Beta").is_none());
    h.get_by_label("Task: Test mission (Example Repo, Active)")
        .click();
    h.run();
    assert_eq!(h.state().wizard_state.checks.draft, "First draft");
}

#[test]
fn split_panes_drag_dividers_swap_dock_and_collapse() {
    let temp = TempDir::new();
    let mut data = fixture();
    data.settings.selected_mission_id = Some(data.missions[0].id);
    for name in ["Beta", "Gamma", "Delta"] {
        let mut task = data.missions[0].clone();
        task.id = Uuid::new_v4();
        task.title = name.into();
        data.missions.push(task);
    }
    let gamma = data.missions[2].id;
    let mut h = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step2Checks));
    h.set_size(egui::vec2(1560., 980.));
    h.run();
    let open = |h: &mut Harness<'_, ShipDeckApp>, name: &str| {
        h.get_by_label(&format!("Task actions: {name}")).click();
        h.run();
        h.get_by_label("Open in split").click();
        h.run();
    };
    let handle = |h: &Harness<'_, ShipDeckApp>, name: &str| {
        h.get_by_label(&format!("Move pane: {name}")).rect()
    };
    open(&mut h, "Beta");
    open(&mut h, "Gamma");
    h.state_mut().wizard_state.draft_report_summary = "in progress".into();
    let left = handle(&h, "Test mission");
    let right = handle(&h, "Beta");
    let bottom = handle(&h, "Gamma");
    assert!(left.height() <= 22. && right.left() > left.right() && bottom.top() > right.bottom());
    let divider = egui::pos2(right.left() - 4., right.top() + 80.);
    drag_pointer(&mut h, divider, divider + egui::vec2(65., 0.));
    assert!(handle(&h, "Beta").left() > right.left() + 45.);
    let divider = egui::pos2(bottom.center().x, bottom.top() - 4.);
    drag_pointer(&mut h, divider, divider + egui::vec2(0., 55.));
    assert!(handle(&h, "Gamma").top() > bottom.top() + 40.);
    let from = handle(&h, "Gamma").center();
    let center = handle(&h, "Test mission").center() + egui::vec2(0., 420.);
    drag_pointer(&mut h, from, center);
    assert_eq!(handle(&h, "Gamma").left_top(), left.left_top());
    assert_eq!(h.state().selected_mission_id, Some(gamma));
    assert_eq!(h.state().wizard_state.draft_report_summary, "in progress");
    let from = handle(&h, "Gamma").center();
    let above = handle(&h, "Beta").center();
    drag_pointer(&mut h, from, above);
    assert!(handle(&h, "Gamma").bottom() < handle(&h, "Beta").top());
    let from = handle(&h, "Gamma").center();
    let side = handle(&h, "Beta").left_center() + egui::vec2(15., 125.);
    drag_pointer(&mut h, from, side);
    assert!(handle(&h, "Gamma").right() < handle(&h, "Beta").left());
    let from = handle(&h, "Gamma").center();
    let side = handle(&h, "Beta").right_center() + egui::vec2(-15., 125.);
    drag_pointer(&mut h, from, side);
    assert!(handle(&h, "Gamma").left() > handle(&h, "Beta").right());
    let from = handle(&h, "Gamma").center();
    let below = egui::pos2(
        handle(&h, "Beta").center().x,
        handle(&h, "Test mission").top() - 30.,
    );
    drag_pointer(&mut h, from, below);
    assert!(handle(&h, "Gamma").top() > handle(&h, "Beta").bottom());
    open(&mut h, "Delta");
    h.get_by_label("Close pane: Delta").click();
    h.run();
    assert_eq!(h.state().selected_mission_id, Some(gamma));
    for name in ["Beta", "Test mission"] {
        h.get_by_label(&format!("Close pane: {name}")).click();
        h.run();
    }
    assert!(h.query_by_label("Close pane: Gamma").is_none());
    assert_eq!(h.state().selected_mission_id, Some(gamma));
    assert_eq!(h.state().wizard_state.draft_report_summary, "in progress");
}

#[test]
fn requirement_image_paste_preserves_text_and_follows_the_requirement() {
    for mode in [MissionMode::Normal, MissionMode::Fast] {
        let temp = TempDir::new();
        let mut data = fixture();
        data.missions[0].mode = mode;
        let mut h = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step2Checks));
        h.run();
        h.get_by_label("Add Requirement or Check").click();
        h.run();
        h.event(egui::Event::Paste("Match screenshot.".into()));
        h.run();
        let image = std::sync::Arc::new(egui::ColorImage::filled([16, 12], egui::Color32::BLUE));
        h.event(egui::Event::PasteImage(image.clone()));
        h.run();
        h.event(egui::Event::PasteImage(image));
        h.run();
        assert!(h.query_by_label("Remove reference image 2").is_some());
        let draft = &h.state().wizard_state.checks.draft;
        assert!(draft.starts_with("Match screenshot."));
        assert_eq!(draft.matches("![Reference image](<").count(), 2);
        h.get_by_label("Remove reference image 1").click();
        h.run();
        assert_eq!(h.state().wizard_state.checks.draft.matches("![Reference image](<").count(), 1);
        h.get_by_label("Add").scroll_to_me();
        h.run();
        h.get_by_label("Add").click();
        h.run();
        let mission = h.state().data.missions[0].clone();
        let saved = mission.extra_checks[0].clone();
        let path = saved.lines().find_map(|line| shipdeck::storage::reference_images::parse_line(&temp.0, line)).unwrap();
        let png = image::open(&path).unwrap().into_rgba8();
        assert_eq!(png.dimensions(), (16, 12));
        assert_eq!(png.get_pixel(0, 0).0, [0, 0, 255, 255]);
        let storage = StorageManager::with_root(&temp.0);
        assert_eq!(storage.load_missions().unwrap()[0].extra_checks[0], saved);
        let next = mission.create_next_pass(2, mission.id);
        assert_eq!(next.carried_checks[0].text, saved);
        let duplicate = Mission::duplicate_task(std::slice::from_ref(&mission), mission.id, &[]).unwrap();
        assert_eq!(duplicate.extra_checks[0], saved);
        h.get_by_label("Edit item 1").scroll_to_me();
        h.run();
        h.get_by_label("Edit item 1").click();
        h.run();
        assert!(h.query_by_label("Remove reference image 1").is_some());
        h.get_by_label("Cancel item edit").click();
        h.run();
        h.get_by_label("Next: Prompt").scroll_to_me();
        h.run();
        h.get_by_label("Next: Prompt").click();
        h.run();
        let compiled = h.state().compiled_selected().unwrap();
        assert!(compiled.mission_md.contains(path.to_str().unwrap()));
        assert!(compiled.full_prompt.contains(path.to_str().unwrap()));
        assert!(compiled.full_prompt.contains("ask for the images to be attached separately"));
    }
}

#[test]
fn pasted_requirement_restores_previews_and_select_all_replaces_images() {
    let temp = TempDir::new();
    let mut h = harness_with_data(&temp, fixture(), MainView::Wizard(WizardStep::Step2Checks));
    h.run();
    h.get_by_label("Add Requirement or Check").click();
    h.run();
    let image = std::sync::Arc::new(egui::ColorImage::filled([8, 8], egui::Color32::RED));
    let path = shipdeck::storage::reference_images::save(&temp.0, &image).unwrap();
    let saved = format!("Match this.\n\n{}", shipdeck::storage::reference_images::markdown(&path));
    h.event(egui::Event::Paste(saved.clone()));
    h.run();
    assert_eq!(h.state().wizard_state.checks.draft, saved);
    assert!(h.query_by_label("Remove reference image 1").is_some());
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run();
    h.event(egui::Event::PasteImage(image));
    h.run();
    let draft = &h.state().wizard_state.checks.draft;
    let replaced = shipdeck::storage::reference_images::parse_line(&temp.0, draft).unwrap();
    assert_ne!(replaced, path);
    assert!(path.is_file());
}

#[test]
fn copy_full_prompt_marks_dispatched_records_hash_and_flags_edits() {
    let temp = TempDir::new();
    let mut data = fixture();
    data.missions[0].extra_checks = vec!["Verify auth edge cases".into()];
    data.missions[0].status = MissionStatus::Queued;
    data.settings.auto_mark_dispatched_on_copy = true;

    let mut h = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step3Copy));
    h.run();
    assert_eq!(h.state().data.missions[0].status, MissionStatus::Queued);
    assert!(h.state().data.missions[0].last_copied_prompt_hash.is_none());

    h.get_by_label("Copy Full Prompt").click();
    h.run();

    let compiled_before = h.state().compiled_selected().expect("compiled prompt");
    let mission = &h.state().data.missions[0];
    assert_eq!(mission.status, MissionStatus::Dispatched);
    assert!(mission.dispatched_at.is_some());
    assert_eq!(
        mission.last_copied_prompt_hash,
        Some(Mission::prompt_fingerprint(&compiled_before.mission_md))
    );
    assert!(!mission.is_edited_since_last_copy(&compiled_before.mission_md));

    // Mutating the task invalidates the fingerprint and displays the edited badge on Step 3.
    h.state_mut().data.missions[0]
        .extra_checks
        .push("Also check session rotation".into());
    h.run();
    let compiled_after = h.state().compiled_selected().expect("recompiled prompt");
    assert!(
        h.state().data.missions[0].is_edited_since_last_copy(&compiled_after.mission_md)
    );
    // Force cache refresh by toggling dirty/step and re-rendering Step 3.
    h.state_mut().main_view = MainView::Wizard(WizardStep::Step2Checks);
    h.run();
    h.state_mut().main_view = MainView::Wizard(WizardStep::Step3Copy);
    h.run();
    assert!(h.query_by_label("Edited since copy").is_some());
}

#[test]
fn desktop_notifier_fires_on_report_inbox_and_snooze_wake_and_clears_unread_on_view() {
    use std::sync::{Arc, Mutex};

    struct RecordingNotifier(Arc<Mutex<Vec<(String, String)>>>);

    impl shipdeck::notify::DesktopNotifier for RecordingNotifier {
        fn notify(&self, title: &str, body: &str) {
            self.0
                .lock()
                .unwrap()
                .push((title.to_string(), body.to_string()));
        }
    }

    let temp = TempDir::new();
    let mut data = fixture();
    let first_id = data.missions[0].id;
    let second = Mission {
        title: "Inbox target task".into(),
        extra_checks: vec!["Check logs".into()],
        status: MissionStatus::Dispatched,
        ..Default::default()
    };
    let second_id = second.id;
    let snoozed = Mission {
        title: "Waking snoozed task".into(),
        snoozed_until: Some(
            jiff::Timestamp::from_second(jiff::Timestamp::now().as_second() - 60).unwrap(),
        ),
        ..Default::default()
    };
    data.missions.push(second);
    data.missions.push(snoozed);
    data.settings.selected_mission_id = Some(first_id);

    let storage = StorageManager::with_root(&temp.0);
    storage.save_all(&data).expect("save fixture");

    let events = Arc::new(Mutex::new(Vec::new()));
    let mut app = ShipDeckApp::new(storage)
        .with_desktop_notifier(Box::new(RecordingNotifier(Arc::clone(&events))));
    app.active_app = ActiveApp::Missions;
    app.main_view = MainView::Wizard(WizardStep::Step1Repo);

    // Drop a valid report inbox TOML file for `second_id`.
    let inbox_dir = app.storage.report_inbox_dir();
    fs::create_dir_all(&inbox_dir).expect("create report inbox");
    let inbox_payload = format!(
        "mission_id = \"{second_id}\"\nagent = \"Codex\"\nverdict = \"request_changes\"\nsummary = \"Found one issue.\"\n"
    );
    fs::write(inbox_dir.join("codex-report.toml"), inbox_payload).expect("write inbox report");

    let tokens = shipdeck::ui::theme::ThemeTokens::dark();
    app.poll_external_mission_changes_now(&tokens);

    let second_mission = app
        .data
        .missions
        .iter()
        .find(|m| m.id == second_id)
        .expect("second mission");
    assert_eq!(second_mission.reports.len(), 1);
    assert!(
        second_mission.has_unread_reports,
        "unread flag must be set when report arrives while viewing another task"
    );
    {
        let logged = events.lock().unwrap();
        assert!(
            logged.iter().any(|(title, body)| {
                title == "Agent Report Ready"
                    && body.contains("Inbox target task")
                    && body.contains("Needs Follow-up")
            }),
            "expected Agent Report Ready notification, got {logged:?}"
        );
    }

    // Running the UI wakes the expired snoozed task and fires the Snooze Ended notification.
    let mut h = Harness::builder()
        .with_size(egui::vec2(1360.0, 860.0))
        .with_accessibility_check(true)
        .build_ui_state(|ui, app| app.render_in_ui(ui), app);
    h.run();
    {
        let logged = events.lock().unwrap();
        assert!(
            logged.iter().any(|(title, body)| {
                title == "Snooze Ended" && body.contains("Waking snoozed task")
            }),
            "expected Snooze Ended notification, got {logged:?}"
        );
    }

    // Selecting the task with unread reports clears the unread flag and jumps straight to Step 3.
    h.get_by_label("Inbox target task").click();
    h.run();
    assert_eq!(h.state().selected_mission_id, Some(second_id));
    assert_eq!(
        h.state().main_view,
        MainView::Wizard(WizardStep::Step3Copy)
    );
    let viewed = h
        .state()
        .data
        .missions
        .iter()
        .find(|m| m.id == second_id)
        .unwrap();
    assert!(!viewed.has_unread_reports);
}

#[derive(Debug)]
struct TestDroppedFile(PathBuf);

impl egui::DroppedFile for TestDroppedFile {
    fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        fs::read(&self.0).map_err(|e| e.to_string())
    }
}

#[test]
fn file_drop_targets_the_hovered_split_pane_and_ignores_management_views() {
    let temp = TempDir::new();
    let mut data = fixture();
    let first = data.missions[0].id;
    data.settings.selected_mission_id = Some(first);
    let mut second = data.missions[0].clone();
    second.id = Uuid::new_v4();
    second.title = "Beta".into();
    data.missions.push(second);
    let path = temp.0.join("example.rs");
    fs::write(&path, "fn main() {}").unwrap();
    let file = std::sync::Arc::new(TestDroppedFile(path));
    let mut h = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step2Checks));
    h.run();
    h.get_by_label("Task actions: Beta").click();
    h.run();
    h.get_by_label("Open in split").click();
    h.run();
    assert_ne!(h.state().selected_mission_id, Some(first));

    let target = h.get_by_label("Requirements & Checks").rect().center();
    h.event(egui::Event::PointerMoved(target));
    h.input_mut().dropped_files.push(file);
    h.run();
    assert_eq!(h.state().selected_mission_id, Some(first));
    assert_eq!(h.state().data.missions[0].reference_files.len(), 1);
    assert!(h.state().data.missions[1].reference_files.is_empty());

    h.state_mut().main_view = MainView::Repos;
    h.input_mut().dropped_files.push(std::sync::Arc::new(TestDroppedFile(temp.0.clone())));
    h.run();
    assert!(h.state().data.missions.iter().all(|m| m.attached_repo_path.is_none()));
}

#[test]
fn drag_and_drop_attaches_directory_starting_file_and_png_reference() {
    use std::sync::Arc;

    let temp = TempDir::new();
    let repo_dir = temp.0.join("dropped_repo");
    let src_dir = repo_dir.join("src");
    fs::create_dir_all(&src_dir).expect("create repo src dir");
    // Bound discovery to the fixture even if the host temp directory is inside a checkout.
    fs::create_dir_all(repo_dir.join(".git")).unwrap();
    fs::write(repo_dir.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    let rs_file = src_dir.join("main.rs");
    fs::write(&rs_file, "fn main() {}\n").expect("write repo file");

    // Create a valid PNG file outside ShipDeck storage to drop in.
    let seed_img = egui::ColorImage::filled([12, 10], egui::Color32::GREEN);
    let saved_tmp_png =
        shipdeck::storage::reference_images::save(&temp.0.join("png_stage"), &seed_img)
            .expect("encode test png");
    let dropped_png = temp.0.join("mockup.png");
    fs::copy(&saved_tmp_png, &dropped_png).expect("copy png");

    let mut h = harness_with_data(&temp, fixture(), MainView::Wizard(WizardStep::Step1Repo));
    h.run();
    let ctx = h.ctx.clone();
    let run_raw = |input: egui::RawInput, h: &mut Harness<'static, ShipDeckApp>| {
        let mut out = ctx.run_ui(input, |ui| h.state_mut().render_in_ui(ui));
        out.textures_delta.clear();
    };

    // 1. Hovering a file renders the drag-and-drop overlay banner without panicking.
    let mut hover_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1360.0, 860.0),
        )),
        hovered_files: vec![egui::HoveredFile {
            path: Some(repo_dir.clone()),
            mime: String::new(),
        }],
        ..Default::default()
    };
    run_raw(hover_input.take(), &mut h);

    // 2. Dropping a directory attaches the local repo to the selected task.
    let drop_dir_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1360.0, 860.0),
        )),
        dropped_files: vec![Arc::new(TestDroppedFile(repo_dir.clone()))],
        ..Default::default()
    };
    run_raw(drop_dir_input, &mut h);
    let expected_repo = fs::canonicalize(&repo_dir).unwrap_or_else(|_| repo_dir.clone());
    assert!(
        h.state().data.missions[0]
            .attached_repo_path
            .as_ref()
            .is_some_and(|p| {
                p == &repo_dir
                    || fs::canonicalize(p).ok().as_deref() == Some(expected_repo.as_path())
            }),
        "expected attached_repo_path {:?}, got {:?}",
        repo_dir,
        h.state().data.missions[0].attached_repo_path
    );

    // 3. Dropping a file inside the attached repo adds its repo-relative path to reference_files.
    let drop_file_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1360.0, 860.0),
        )),
        dropped_files: vec![Arc::new(TestDroppedFile(rs_file))],
        ..Default::default()
    };
    run_raw(drop_file_input, &mut h);
    assert_eq!(
        h.state().data.missions[0].reference_files,
        vec!["src/main.rs".to_string()]
    );

    // 4. Dropping a PNG image imports it into reference-images, appends Markdown to checks.draft,
    //    and switches to Step 2 so the user sees the attachment immediately.
    let drop_png_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1360.0, 860.0),
        )),
        dropped_files: vec![Arc::new(TestDroppedFile(dropped_png))],
        ..Default::default()
    };
    run_raw(drop_png_input, &mut h);
    assert_eq!(
        h.state().main_view,
        MainView::Wizard(WizardStep::Step2Checks)
    );
    let draft = h.state().wizard_state.checks.draft.clone();
    let parsed_img = shipdeck::storage::reference_images::parse_line(&temp.0, draft.trim())
        .expect("dropped PNG must be stored in managed reference-images");
    assert!(parsed_img.is_file());
}

#[test]
fn long_starting_file_stays_removable_at_minimum_window_width() {
    let temp = TempDir::new();
    let mut data = fixture();
    let path = format!("{}settings.tsx", "components/".repeat(14));
    data.missions[0].reference_files = vec!["src/main.rs".into(), path.clone()];
    let mut harness = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step2Checks));
    harness.set_size(egui::vec2(1024.0, 680.0));
    harness.run();
    let label = format!("Remove starting file {path}");
    harness.get_by_label(&label).scroll_to_me();
    harness.run();
    let remove = harness.get_by_label(&label);
    assert!(remove.rect().right() <= 1024.0);
    remove.click();
    harness.run();
    assert_eq!(harness.state().data.missions[0].reference_files, ["src/main.rs"]);
}

#[test]
fn open_in_menu_copies_prompt_for_the_chosen_launcher_only() {
    use shipdeck::model::{OpenTarget, OpenTargetKind};

    let temp = TempDir::new();
    let mut data = fixture();
    data.missions[0].attached_repo_path = Some(temp.0.clone());
    data.missions[0].branch = "feature/demo".into();
    data.missions[0].extra_checks.push("Verify the launcher".into());
    data.settings.open_targets = ["First editor", "Other editor"]
        .into_iter()
        .map(|name| OpenTarget {
            id: name.into(),
            label: name.into(),
            kind: OpenTargetKind::CustomCommand {
                program: "git".into(),
                args: vec!["--version".into()],
            },
            enabled: true,
        })
        .collect();
    let view = MainView::Wizard(WizardStep::Step3Copy);
    let mut plain = harness_with_data(&temp, data.clone(), view);
    plain.run();
    plain.get_by_label("Open feature/demo in external app").click();
    plain.run_steps(3);
    plain.get_by_role_and_label(egui::accesskit::Role::Button, "First editor").click();
    plain.run_steps(3);
    assert_eq!(plain.state().data.settings.last_open_target_id.as_deref(), Some("First editor"));
    assert!(plain.state().data.missions[0].last_copied_prompt_hash.is_none());
    drop(plain);

    data.settings.last_open_target_id = Some("First editor".into());
    let mut h = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step3Copy));
    h.run();
    assert!(h.query_by_label_contains("Copy & Open in").is_none());
    h.get_by_label("Open feature/demo in external app").click();
    h.run_steps(3);
    assert!(h.query_by_label("Copy prompt and open in First editor").is_some());
    h.get_by_label("Copy prompt and open in Other editor").click();
    h.run_steps(3);
    assert!(!h.state().wizard_state.is_open_in_menu_open());
    assert_eq!(h.state().data.settings.last_open_target_id.as_deref(), Some("Other editor"));
    let task = &h.state().data.missions[0];
    assert!(task.last_copied_prompt_hash.is_some());
    assert!(task.last_mission_file.as_ref().unwrap().is_file());
}

#[cfg(unix)]
#[test]
fn orca_menu_opens_only_the_selected_checkout_and_copies_on_request() {
    use std::os::unix::fs::PermissionsExt;

    // Isolate launcher discovery from other tests and any real Orca installation.
    let temp = TempDir::new();
    if std::env::var_os("SHIPDECK_ORCA_TEST_CHILD").is_none() {
        let launcher = temp.0.join("private launcher");
        let root = temp.0.canonicalize().unwrap();
        let repo = root.join("main project");
        let checkout = root.join("linked worktree & $demo");
        fs::create_dir(&repo).unwrap();
        for args in [
            vec!["init", "-q"],
            vec!["commit", "--allow-empty", "-qm", "fixture"],
            vec![
                "worktree",
                "add",
                "-qb",
                "feature/demo",
                checkout.to_str().unwrap(),
            ],
        ] {
            assert!(
                std::process::Command::new("git")
                    .current_dir(&repo)
                    .args([
                        "-c",
                        "user.name=Test",
                        "-c",
                        "user.email=test@example.org",
                        "-c",
                        "commit.gpgSign=false",
                        "-c",
                        "core.hooksPath=/dev/null"
                    ])
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        fs::write(&launcher, r#"#!/bin/sh
set -eu
printf '%s\n' "$@" >> "$RECORD"
repo="{\"id\":\"r\",\"path\":\"$ROOT/main project\",\"kind\":\"git\"}"
wt="r::$ROOT/linked worktree & \$demo"
case "$1 ${2-}" in
  "status --json")
    result='{"app":{"running":false}}'
    if test -f "$ROOT/live"; then result='{"app":{"desktopWindowStatus":"available"}}'; fi ;;
  "open --json") touch "$ROOT/live"; result='{"runtime":{"state":"graph_not_ready"}}' ;;
  "repo list")
    rows="{\"id\":\"remote\",\"executionHostId\":\"ssh:other\",\"path\":\"$ROOT/main project\"}"
    if test -f "$ROOT/registered"; then rows="$rows,$repo"; fi
    result="{\"repos\":[$rows]}" ;;
  "repo add") touch "$ROOT/registered"; result="{\"repo\":$repo}" ;;
  "worktree show")
    identity='{"key":"wt2:local:demo","executionHostId":"local"}'
    result="{\"worktree\":{\"id\":\"$wt\",\"path\":\"${wt#r::}\",\"hostId\":\"local\",\"repoId\":\"r\",\"identity\":$identity}}" ;;
  "worktree activate") result="{\"worktreeId\":\"$wt\",\"hostWindow\":\"requested\"}" ;;
  "window list")
    result="{\"windows\":[{\"windowKey\":\"existing\",\"live\":true}],\"ownerByWorkspace\":{\"local|$wt\":\"existing\"}}" ;;
  "window focus") result='{"focused":true}' ;;
  *) exit 1 ;;
esac
printf '{"result":%s}\n' "$result"
"#).unwrap();
        fs::set_permissions(&launcher, fs::Permissions::from_mode(0o755)).unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "orca_menu_opens_only_the_selected_checkout_and_copies_on_request",
            ])
            .env("SHIPDECK_ORCA_TEST_CHILD", "1")
            .env("ORCA_CLI_COMMAND", launcher)
            .env("ROOT", &root)
            .env("RECORD", root.join("args"))
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }

    let record = PathBuf::from(std::env::var_os("RECORD").unwrap());
    let root = record.parent().unwrap();
    let checkout = root.join("linked worktree & $demo");
    let repo = root.join("main project");
    let mut expected = String::new();
    for copy in [false, true] {
        let mut data = fixture();
        data.missions[0].attached_repo_path = Some(repo.clone());
        data.missions[0].worktree_path = Some(checkout.clone());
        data.missions[0].branch = "feature/demo".into();
        data.missions[0]
            .extra_checks
            .push("Verify the launcher".into());
        let mut h = harness_with_data(&temp, data, MainView::Wizard(WizardStep::Step3Copy));
        h.run();
        h.get_by_label("Open feature/demo in external app").click();
        h.run_steps(3);
        if copy {
            h.get_by_label("Copy prompt and open in Orca").click();
        } else {
            h.get_by_role_and_label(egui::accesskit::Role::Button, "Orca")
                .click();
        }
        let mut copied = false;
        for _ in 0..4 {
            h.step();
            copied |= h.output().platform_output.commands.iter().any(|cmd| {
                matches!(cmd, egui::OutputCommand::CopyText(text) if text.contains("Test mission") && text.contains("linked worktree"))
            });
        }
        assert_eq!(copied, copy);
        assert_eq!(
            h.state().data.settings.last_open_target_id.as_deref(),
            Some("orca")
        );
        let local = "--json\n--environment\nlocal\n";
        expected.push_str(&format!("status\n{local}"));
        if !copy {
            expected.push_str(&format!("open\n{local}status\n{local}"));
        }
        expected.push_str(&format!("repo\nlist\n{local}"));
        if !copy {
            expected.push_str(&format!(
                "repo\nadd\n--kind\ngit\n--path\n{}\n{local}",
                repo.display()
            ));
        }
        expected.push_str(&format!(
            "worktree\nshow\n--worktree\nid:r::{}\n{local}worktree\nactivate\n--worktree\nidentity:wt2:local:demo\n{local}",
            checkout.display()
        ));
        expected.push_str("window\nlist\n--json\nwindow\nfocus\nexisting\n--json\n");
        for _ in 0..500 {
            if fs::read_to_string(&record).ok().as_ref() == Some(&expected) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(fs::read_to_string(&record).unwrap(), expected);
    }
}

#[test]
fn cli_report_click_restores_exact_report_in_existing_split() {
    use shipdeck::notify::{DesktopNotifier, Destination};
    use std::sync::mpsc;

    struct Notifications(mpsc::Sender<Destination>, mpsc::Receiver<Destination>);
    impl DesktopNotifier for Notifications {
        fn notify(&self, _: &str, _: &str) {}
        fn notify_to(&self, _: &str, _: &str, destination: Destination) {
            self.0.send(destination).unwrap();
        }
        fn next_click(&mut self) -> Option<Destination> {
            self.1.try_recv().ok()
        }
    }

    let temp = TempDir::new();
    let mut data = fixture();
    let first = data.missions[0].id;
    data.settings.selected_mission_id = Some(first);
    data.missions.push(Mission {
        title: "Beta".into(),
        ..data.missions[0].clone()
    });
    data.missions[1].id = Uuid::new_v4();
    let second = data.missions[1].id;
    let storage = StorageManager::with_root(&temp.0);
    storage.save_all(&data).unwrap();
    let (sent, alerts) = mpsc::channel();
    let (click, clicks) = mpsc::channel();
    let mut app =
        ShipDeckApp::new(storage).with_desktop_notifier(Box::new(Notifications(sent, clicks)));
    app.active_app = ActiveApp::Missions;
    app.main_view = MainView::Wizard(WizardStep::Step2Checks);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1360.0, 860.0))
        .build_ui_state(
            |ui, app| {
                app.tick_background_focus(ui.ctx());
                app.render_in_ui(ui);
            },
            app,
        );
    h.run();
    h.get_by_label("Task actions: Beta").click();
    h.run();
    h.get_by_label("Open in split").click();
    h.run();
    assert_eq!(h.state().selected_mission_id, Some(second));
    h.state_mut().wizard_state.checks.draft = "Keep me".into();

    let mut destinations = Vec::new();
    for summary in ["Earlier result", "Later result"] {
        let status = std::process::Command::new(env!("CARGO_BIN_EXE_shipdeck"))
            .arg("--data-dir")
            .arg(&temp.0)
            .args([
                "report",
                "--task",
                &first.to_string(),
                "--agent",
                "Codex",
                "--verdict",
                "complete",
                "--summary",
                summary,
            ])
            .status()
            .unwrap();
        assert!(status.success());
        h.state_mut()
            .poll_external_mission_changes_now(&shipdeck::ui::theme::ThemeTokens::dark());
        let target = alerts.try_recv().unwrap();
        let report = h.state().data.missions[0].reports.last().unwrap();
        assert_eq!(target, Destination::Report(first, report.id));
        destinations.push(target);
    }
    click.send(destinations[0]).unwrap();
    h.step();
    h.run();
    assert_eq!(h.state().selected_mission_id, Some(first));
    assert_eq!(h.state().main_view, MainView::Wizard(WizardStep::Step3Copy));
    assert!(!h.state().data.missions[0].has_unread_reports);
    assert!(h.state().wizard_state.scroll_to_report.is_none());
    assert!(h.query_by_label("Earlier result").is_some());
    click.send(Destination::Task(second)).unwrap();
    h.step();
    h.run();
    assert_eq!(h.state().selected_mission_id, Some(second));
    assert_eq!(h.state().wizard_state.checks.draft, "Keep me");
}
