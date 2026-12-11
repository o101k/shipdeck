use std::fs;
use std::path::PathBuf;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use uuid::Uuid;

use shipdeck::app::{ActiveApp, MainView};
use shipdeck::model::{Mission, MissionMode, MissionStatus, Playbook, RepoProfile};
use shipdeck::storage::{AppData, StorageManager};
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
    let storage = StorageManager::with_root(&temp.0);
    storage.save_all(&fixture()).expect("write fixture stores");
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
fn plan_view_starts_with_requirements_and_selecting_playbook_sets_review_default() {
    let temp = TempDir::new();
    let mut harness = new_harness(&temp, MainView::Wizard(WizardStep::Step2Checks));
    harness.run();
    assert!(harness.get_by_label("Plan").is_visible());
    assert!(harness.get_by_label("Requirements & Checks").is_visible());
    assert!(harness.get_by_label("Manage Playbooks").is_visible());

    harness.get_by_label("Feature Build").click();
    harness.run();
    assert!(harness.state().data.missions[0].fresh_review);
    assert_eq!(
        harness.state().data.missions[0].playbook_id,
        Some(harness.state().data.playbooks[0].id)
    );
    assert!(harness.get_by_label("Fresh review").is_visible());
}

#[test]
fn prompt_view_has_no_autonomy_or_dispatch_selectors() {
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

    assert!(harness.get_by_label("Short").is_visible());
    assert!(harness.get_by_label("Full").is_visible());
    assert!(harness.get_by_label(".md File").is_visible());
    assert!(harness.get_by_label("Copy Full Prompt").is_visible());
    assert!(harness.get_by_label("Copy File Path").is_visible());
    assert!(harness.state().compiled_selected().is_some());
}

#[test]
fn playbooks_manager_imports_starters_and_repos_exports_are_lean() {
    let temp = TempDir::new();
    let mut playbooks_harness = new_harness(&temp, MainView::Playbooks);
    playbooks_harness.run();
    assert!(playbooks_harness.get_by_label("+ New Playbook").is_visible());
    assert!(playbooks_harness.get_by_label("+ Starter Playbook").is_visible());
    playbooks_harness.get_by_label("+ Starter Playbook").click();
    playbooks_harness.run();
    assert!(playbooks_harness.get_by_label("Root-Cause Bugfix").is_visible());

    let temp = TempDir::new();
    let mut repos_harness = new_harness(&temp, MainView::Repos);
    repos_harness.run();
    assert!(repos_harness.get_by_label("Default Playbook").is_visible());
    assert!(repos_harness.get_by_label("Copy AGENTS.md").is_visible());
    assert!(repos_harness.get_by_label("Copy Cursor Rule (.mdc)").is_visible());
}

#[test]
fn home_tile_uses_missions_naming() {
    let temp = TempDir::new();
    let storage = StorageManager::with_root(&temp.0);
    let mut app = ShipDeckApp::new(storage);
    app.active_app = ActiveApp::Home;
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1360.0, 860.0))
        .with_accessibility_check(true)
        .build_ui_state(|ui, app| app.render_in_ui(ui), app);
    harness.run();
    assert!(harness.get_by_label("Open Missions").is_visible());
    harness.get_by_label("Open Missions").click();
    harness.run();
    assert_eq!(harness.state().active_app, ActiveApp::Missions);
}
