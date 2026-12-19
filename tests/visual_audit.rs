use std::fs;
#[cfg(feature = "visual-audit")]
use std::path::Path;
use std::path::PathBuf;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use uuid::Uuid;

use shipdeck::app::{ActiveApp, MainView};
use shipdeck::model::{Mission, MissionMode, Playbook, RepoProfile};
use shipdeck::storage::{AppData, StorageManager};
use shipdeck::ui::wizard::WizardStep;
use shipdeck::ShipDeckApp;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("shipdeck_visual_{}", Uuid::new_v4()));
        fs::create_dir_all(&path).expect("create isolated visual audit directory");
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn app_data() -> AppData {
    let playbook = Playbook {
        id: Uuid::new_v4(),
        name: "Safe Refactor".into(),
        slug: "safe-refactor".into(),
        description: "Preserve behavior while simplifying structure.".into(),
        category: "Refactor".into(),
        instructions: "Map callers and contracts before editing.".into(),
        checklist: vec!["Verify behavior parity.".into()],
        fresh_review: true,
        output_notes: "Summarize preserved behavior.".into(),
    };
    let repo = RepoProfile {
        id: Uuid::new_v4(),
        name: "Audit Repo".into(),
        slug: "audit-repo".into(),
        default_playbook_id: Some(playbook.id),
        ..Default::default()
    };
    let mission = Mission {
        title: "Refactor safely".into(),
        repo_id: Some(repo.id),
        playbook_id: Some(playbook.id),
        active_chip_ids: vec!["write-tests".into()],
        extra_checks: vec!["Preserve observable behavior.".into()],
        ..Default::default()
    };
    AppData {
        repos: vec![repo],
        playbooks: vec![playbook],
        missions: vec![mission],
        ..Default::default()
    }
}

fn harness(temp: &TempDir, view: MainView) -> Harness<'static, ShipDeckApp> {
    let storage = StorageManager::with_root(&temp.0);
    storage.save_all(&app_data()).expect("write fixture stores");
    let mut app = ShipDeckApp::new(storage);
    app.active_app = ActiveApp::Missions;
    app.main_view = view;
    Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .with_accessibility_check(true)
        .build_ui_state(|ui, app| app.render_in_ui(ui), app)
}

#[cfg(feature = "visual-audit")]
fn save_shot(harness: &mut Harness<'_, ShipDeckApp>, out_dir: &Path, filename: &str) {
    harness.run_steps(2);
    harness.remove_cursor();
    let image = harness.render().expect("headless wgpu render");
    image
        .save(out_dir.join(filename))
        .expect("save visual audit screenshot");
}

#[cfg(feature = "visual-audit")]
#[test]
#[ignore = "manual headless screenshot audit"]
fn render_all_views_screenshots() {
    let temp = TempDir::new();
    let out_dir = std::env::temp_dir().join(format!(
        "shipdeck_visual_audit_{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&out_dir).expect("create screenshot output directory");

    let storage = StorageManager::with_root(&temp.0);
    storage.save_all(&app_data()).expect("write screenshot fixture");
    let mut app = ShipDeckApp::new(storage);
    app.active_app = ActiveApp::Home;
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .with_accessibility_check(false)
        .wgpu()
        .build_ui_state(|ui, app| app.render_in_ui(ui), app);

    save_shot(&mut harness, &out_dir, "00_home.png");
    harness.state_mut().active_app = ActiveApp::Missions;
    harness.state_mut().main_view = MainView::Wizard(WizardStep::Step1Repo);
    save_shot(&mut harness, &out_dir, "01_mission_repo.png");
    harness.state_mut().main_view = MainView::Wizard(WizardStep::Step2Checks);
    save_shot(&mut harness, &out_dir, "02_mission_plan.png");
    harness.state_mut().main_view = MainView::Wizard(WizardStep::Step3Copy);
    save_shot(&mut harness, &out_dir, "03_mission_prompt.png");
    harness.state_mut().main_view = MainView::Repos;
    save_shot(&mut harness, &out_dir, "04_repos.png");
    harness.state_mut().main_view = MainView::Playbooks;
    save_shot(&mut harness, &out_dir, "05_playbooks.png");
}

#[test]
fn plan_visual_hierarchy_prioritizes_requirements_focus_and_playbook() {
    let temp = TempDir::new();
    let mut harness = harness(&temp, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();

    let plan = harness.get_by_label("Plan").rect();
    let requirements = harness.get_by_label("Requirements & Checks").rect();
    let focus = harness.get_by_label("Focus Areas").rect();
    let playbook = harness.get_by_label("Playbook").rect();
    assert!(plan.top() < requirements.top());
    assert!(requirements.top() < focus.top());
    assert!(focus.top() < playbook.top());
    assert!(harness.query_by_label("Safe Refactor").is_some());
}

#[test]
fn playbooks_view_and_missions_shell_render_without_agent_builder_widgets() {
    let temp = TempDir::new();
    let mut harness = harness(&temp, MainView::Playbooks);
    harness.run();
    assert!(harness.query_by_label("Playbooks").is_some());
    assert!(harness.query_by_label("+ New Playbook").is_some());
    assert!(
        harness
            .query_by_label("Default to an independent final self-review pass over the changes")
            .is_some()
    );
    assert!(harness.query_by_label("Expected Summary").is_some());
}

#[test]
fn fast_mode_uses_requirements_without_saved_repo_workflow() {
    let temp = TempDir::new();
    let storage = StorageManager::with_root(&temp.0);
    let mut data = app_data();
    data.missions[0].mode = MissionMode::Fast;
    data.missions[0].repo_id = None;
    data.missions[0].inline_repo = Some(RepoProfile::default());
    storage.save_all(&data).expect("write fast mission fixture");
    let mut app = ShipDeckApp::new(storage);
    app.active_app = ActiveApp::Missions;
    app.main_view = MainView::Wizard(WizardStep::Step2Checks);
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .with_accessibility_check(true)
        .build_ui_state(|ui, app| app.render_in_ui(ui), app);
    harness.run();
    assert!(harness.query_by_label("FAST").is_some());
    assert!(harness.query_by_label("Requirements & Checks").is_some());
}

#[test]
fn home_launcher_offers_quick_actions_and_resumes_selected_task_in_wizard() {
    let temp = TempDir::new();
    let mut harness = harness(&temp, MainView::Repos);
    harness.state_mut().active_app = ActiveApp::Home;
    let selected_id = harness
        .state()
        .selected_mission_id
        .expect("fixture selects task");
    harness.run();

    assert!(harness.query_by_label("New Task").is_some());
    assert!(harness.query_by_label("Search tasks & commands").is_some());
    assert!(harness.query_by_label("Open Tasks").is_some());
    assert!(harness.query_by_label("Open PortsConfig").is_some());
    assert!(
        harness
            .query_by_label("Resume: Refactor safely  ·  Audit Repo  ·  1. Repo")
            .is_some()
    );
    harness
        .get_by_label("Resume: Refactor safely  ·  Audit Repo  ·  1. Repo")
        .click();
    harness.run();
    assert_eq!(harness.state().active_app, ActiveApp::Missions);
    assert_eq!(harness.state().selected_mission_id, Some(selected_id));
    assert!(matches!(harness.state().main_view, MainView::Wizard(_)));
}

#[test]
fn home_launcher_new_task_and_search_buttons_open_existing_flows() {
    let temp = TempDir::new();
    let mut harness = harness(&temp, MainView::Repos);
    harness.state_mut().active_app = ActiveApp::Home;
    harness.run();

    harness.get_by_label("New Task").click();
    harness.run();
    assert!(harness.state().new_pr_modal.is_open());

    harness.key_press(egui::Key::Escape);
    harness.run();
    harness.get_by_label("Search tasks & commands").click();
    harness.run();
    assert!(harness.state().command_palette.is_open);
}
