use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use uuid::Uuid;

use squaddeck::SquadDeckApp;
use squaddeck::app::MainView;
use squaddeck::model::ThemeMode;
use squaddeck::storage::StorageManager;
use squaddeck::ui::wizard::WizardStep;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("squaddeck_vis_{prefix}_{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp dir");
        Self { path: dir }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn save_shot(harness: &mut Harness<'_, SquadDeckApp>, out_dir: &Path, filename: &str) {
    harness.run_steps(2);
    let img = harness.render().expect("wgpu render failed");
    let path = out_dir.join(filename);
    img.save(&path).expect("save screenshot png");
}

#[test]
#[ignore]
fn render_all_views_screenshots() {
    let tmp = TempDir::new("v2_shots");
    let out_dir = PathBuf::from("/tmp/squaddeck_v2_shots");
    if out_dir.exists() {
        let _ = fs::remove_dir_all(&out_dir);
    }
    fs::create_dir_all(&out_dir).expect("create /tmp/squaddeck_v2_shots");

    let storage = StorageManager::with_root(&tmp.path);
    let app = SquadDeckApp::new(storage);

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

    // 1. Step 1: Pick Repo (+ New PR Review)
    harness.get_by_label("+ New PR Review").click();
    harness.run_steps(2);
    harness.get_by_label("Select Repo: acme-api-rust").click();
    harness.remove_cursor();
    save_shot(&mut harness, &out_dir, "01_step1_pick_repo.png");

    // 2. Step 2: PR & Branch
    harness.get_by_label("Next: PR & Branch ->").click();
    harness.run_steps(2);
    if let Some(m_id) = harness.state().selected_mission_id
        && let Some(m) = harness
            .state_mut()
            .data
            .missions
            .iter_mut()
            .find(|m| m.id == m_id)
    {
        m.pr_ref = "#512".to_string();
        m.branch = "feat/oauth-refresh-lock".to_string();
        m.title = "Fix OAuth token refresh race".to_string();
    }
    harness.remove_cursor();
    save_shot(&mut harness, &out_dir, "02_step2_pr_and_branch.png");

    // 3. Step 3: What to Check
    harness.get_by_label("Next: What to Check ->").click();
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
    save_shot(&mut harness, &out_dir, "03_step3_what_to_check.png");

    // 4. Step 4: Copy & Send (after clicking Copy Prompt so toast + confetti show!)
    harness.get_by_label("Next: Generate Prompt ->").scroll_to_me();
    harness.run_steps(2);
    harness.get_by_label("Next: Generate Prompt ->").click();
    harness.run_steps(2);
    let copy_label = format!(
        "Copy Prompt for My Agent  ({})",
        squaddeck::ui::widgets::shortcut_label("Enter")
    );
    harness.get_by_label(copy_label.as_str()).click();
    harness.step();
    harness.remove_cursor();
    for _ in 0..4 {
        thread::sleep(Duration::from_millis(24));
        harness.step();
    }
    save_shot(&mut harness, &out_dir, "04_step4_copy_and_send.png");

    // 5. My Repos
    harness.get_by_label("My Repos (3)").click();
    harness.remove_cursor();
    save_shot(&mut harness, &out_dir, "05_my_repos.png");

    // 6. My Templates
    harness.get_by_label("My Templates (5)").click();
    harness.remove_cursor();
    save_shot(&mut harness, &out_dir, "06_my_templates.png");

    // 7. Step 4 Light Mode
    harness.state_mut().data.settings.theme = ThemeMode::Light;
    harness.state_mut().main_view = MainView::Wizard(WizardStep::Step4Copy);
    harness.remove_cursor();
    save_shot(&mut harness, &out_dir, "07_step4_light_mode.png");
}
