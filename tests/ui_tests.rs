use std::fs;
use std::path::PathBuf;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use uuid::Uuid;

use squaddeck::SquadDeckApp;
use squaddeck::model::{ActiveTab, AutonomyLevel, MissionStatus, ThemeMode};
use squaddeck::storage::StorageManager;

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
fn boots_with_seeded_data_and_renders_all_four_tabs() {
    let tmp = TempDir::new("tabs");
    let mut harness = new_test_harness(&tmp);

    // Seeded missions & active tab
    assert_eq!(harness.state().data.missions.len(), 3);
    assert_eq!(harness.state().data.repos.len(), 3);
    assert_eq!(harness.state().data.templates.len(), 5);
    assert_eq!(harness.state().active_tab, ActiveTab::Missions);

    assert!(harness.query_by_label("LIVE DISPATCH").is_some());

    // Switch through Repos, Squads, and Blueprints tabs via clicks
    harness.get_by_label("Repos").click();
    harness.run();
    assert_eq!(harness.state().active_tab, ActiveTab::Repos);
    assert!(harness.query_by_label("REPOSITORY PROFILE").is_some());
    assert!(
        harness
            .query_by_label("VERIFICATION GUIDANCE (OPTIONAL · PLAIN ENGLISH)")
            .is_some()
    );
    assert!(harness.query_by_label("VERIFICATION COMMANDS").is_none());

    // Clicking a 1-click verification pill appends plain-English phrase cleanly
    harness.get_by_label("+ UI/E2E smoke").click();
    harness.run();
    assert!(
        harness.state().data.repos[0]
            .verification_notes
            .contains("UI/E2E smoke")
    );

    harness.get_by_label("Squads").click();
    harness.run();
    assert_eq!(harness.state().active_tab, ActiveTab::Squads);
    assert!(harness.query_by_label("WAVE PIPELINE").is_some());

    harness.get_by_label("Blueprints").click();
    harness.run();
    assert_eq!(harness.state().active_tab, ActiveTab::Blueprints);
    assert!(harness.query_by_label("SUBAGENT BLUEPRINTS").is_some());

    // Return to Missions tab
    harness.get_by_label("Missions").click();
    harness.run();
    assert_eq!(harness.state().active_tab, ActiveTab::Missions);
}

#[test]
fn command_palette_opens_filters_and_closes() {
    let tmp = TempDir::new("palette");
    let mut harness = new_test_harness(&tmp);

    assert!(!harness.state().command_palette.is_open);

    // Open via Search / Jump button
    harness.get_by_label("Search / Jump").click();
    harness.run();
    assert!(harness.state().command_palette.is_open);

    // Type a fuzzy filter query
    harness.state_mut().command_palette.query = "repos".to_string();
    harness.step();
    assert!(harness.query_by_label("Go to Repos Tab").is_some());

    // Close via Escape key
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(!harness.state().command_palette.is_open);
}

#[test]
fn theme_focus_chips_quick_add_extra_checks_mute_and_done_workflow() {
    let tmp = TempDir::new("workflow");
    let mut harness = new_test_harness(&tmp);

    // 1. Toggle Dark -> Light -> Dark theme
    assert_eq!(harness.state().data.settings.theme, ThemeMode::Dark);
    harness.get_by_label("Dark").click();
    harness.run();
    assert_eq!(harness.state().data.settings.theme, ThemeMode::Light);
    harness.get_by_label("Light").click();
    harness.run();
    assert_eq!(harness.state().data.settings.theme, ThemeMode::Dark);

    // 2. Quick-add a new PR mission
    let initial_count = harness.state().data.missions.len();
    harness.get_by_label("Quick Add PR").click();
    harness.run();
    harness.state_mut().quick_add_input = "#512 Fix session cookie SameSite".to_string();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(4);

    assert_eq!(harness.state().data.missions.len(), initial_count + 1);
    let selected_id = harness.state().selected_mission_id.expect("selected");
    let added = harness
        .state()
        .data
        .missions
        .iter()
        .find(|m| m.id == selected_id)
        .unwrap();
    assert_eq!(added.pr_ref, "#512");
    assert_eq!(added.title, "PR #512: Fix session cookie SameSite");
    assert_eq!(added.status, MissionStatus::Queued);

    // 3. Toggle a Focus Chip and verify compiled output updates
    let before_compiled = harness.state().compiled_selected().unwrap();
    assert!(!before_compiled.mission_md.contains("+ Security Scan"));

    harness.get_by_label("+ Security Scan").click();
    harness.run();
    let after_chip = harness.state().compiled_selected().unwrap();
    assert!(after_chip.mission_md.contains("+ Security Scan"));

    // 4. Add an Extra Check and verify compiled output embeds it
    harness.get_by_label("Add Extra Check").click();
    harness.run();
    harness.state_mut().workspace_state.new_extra_check =
        "Confirm SameSite=Lax on OAuth callback cookie".to_string();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(4);

    let after_check = harness.state().compiled_selected().unwrap();
    assert!(
        after_check
            .mission_md
            .contains("Confirm SameSite=Lax on OAuth callback cookie")
    );

    // 5. Mute a subagent step and verify it disappears from compiled markdown
    assert!(after_check.mission_md.contains("#### Diff Cartographer"));
    harness
        .get_all_by_label("Active")
        .next()
        .expect("Active toggle button")
        .click();
    harness.run();
    let after_mute = harness.state().compiled_selected().unwrap();
    assert!(!after_mute.mission_md.contains("#### Diff Cartographer"));

    // 6. Copy One-Liner & Write .md -> writes file and advances Queued -> Dispatched
    let copy_btn_label = format!(
        "Copy One-Liner & Write .md  ({})",
        squaddeck::ui::widgets::shortcut_label("Enter")
    );
    harness.get_by_label(copy_btn_label.as_str()).click();
    harness.run_steps(4);

    let dispatched = harness
        .state()
        .data
        .missions
        .iter()
        .find(|m| m.id == selected_id)
        .unwrap();
    assert_eq!(dispatched.status, MissionStatus::Dispatched);
    let md_path = dispatched
        .last_mission_file
        .as_ref()
        .expect("mission file written");
    assert!(md_path.exists());

    // 7. Mark PR Done -> updates status + DailyStats
    harness.get_by_label("Mark PR Done").click();
    harness.run_steps(4);
    let done_mission = harness
        .state()
        .data
        .missions
        .iter()
        .find(|m| m.id == selected_id)
        .unwrap();
    assert_eq!(done_mission.status, MissionStatus::Done);
    assert_eq!(harness.state().data.stats.cleared_today, 1);
    assert_eq!(harness.state().data.stats.streak_days, 1);

    // 8. Switch Agent Autonomy via Dispatch Dock 3-pill selector
    assert_eq!(done_mission.autonomy, AutonomyLevel::Guided);
    harness.get_by_label("Autonomous").click();
    harness.run();
    let auto_mission = harness
        .state()
        .data
        .missions
        .iter()
        .find(|m| m.id == selected_id)
        .unwrap();
    assert_eq!(auto_mission.autonomy, AutonomyLevel::Autonomous);
    assert!(
        harness
            .state()
            .compiled_selected()
            .unwrap()
            .mission_md
            .contains("High Autonomy")
    );

    harness.get_by_label("Strict").click();
    harness.run();
    let strict_mission = harness
        .state()
        .data
        .missions
        .iter()
        .find(|m| m.id == selected_id)
        .unwrap();
    assert_eq!(strict_mission.autonomy, AutonomyLevel::Strict);
    assert!(
        harness
            .state()
            .compiled_selected()
            .unwrap()
            .mission_md
            .contains("Strict Enforcement")
    );
}
