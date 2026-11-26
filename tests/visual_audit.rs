use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use uuid::Uuid;

use squaddeck::SquadDeckApp;
use squaddeck::model::{ActiveTab, ThemeMode};
use squaddeck::storage::StorageManager;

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

fn reset_clean_dir(dir: &Path) {
    if dir.exists() {
        let _ = fs::remove_dir_all(dir);
    }
    fs::create_dir_all(dir).expect("create output dir");
}

fn emit_frame(
    harness: &mut Harness<'_, SquadDeckApp>,
    frames_dir: &Path,
    frame_idx: &mut usize,
    repeat_count: usize,
) -> PathBuf {
    let img = harness.render().expect("wgpu render failed");
    *frame_idx += 1;
    let first_path = frames_dir.join(format!("frame_{:04}.png", *frame_idx));
    img.save(&first_path).expect("save video frame png");

    for _ in 1..repeat_count {
        *frame_idx += 1;
        let dup_path = frames_dir.join(format!("frame_{:04}.png", *frame_idx));
        if fs::hard_link(&first_path, &dup_path).is_err() {
            fs::copy(&first_path, &dup_path).expect("copy duplicated video frame");
        }
    }

    first_path
}

fn save_hero_step(frame_path: &Path, steps_dir: &Path, filename: &str) {
    let dest = steps_dir.join(filename);
    fs::copy(frame_path, &dest).expect("copy hero step png");
}

#[test]
#[ignore]
fn render_all_views_screenshots() {
    let tmp = TempDir::new("shots");
    let out_dir = PathBuf::from("/tmp/squaddeck_shots");
    fs::create_dir_all(&out_dir).expect("create /tmp/squaddeck_shots");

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

    // 1. Missions Dark
    harness.state_mut().data.settings.theme = ThemeMode::Dark;
    harness.state_mut().active_tab = ActiveTab::Missions;
    save_shot(&mut harness, &out_dir, "01_missions_dark.png");

    // 2. Missions Light
    harness.state_mut().data.settings.theme = ThemeMode::Light;
    save_shot(&mut harness, &out_dir, "02_missions_light.png");

    // 3. Repos Dark
    harness.state_mut().data.settings.theme = ThemeMode::Dark;
    harness.state_mut().active_tab = ActiveTab::Repos;
    save_shot(&mut harness, &out_dir, "03_repos_dark.png");

    // 4. Squads Dark
    harness.state_mut().active_tab = ActiveTab::Squads;
    save_shot(&mut harness, &out_dir, "04_squads_dark.png");

    // 5. Blueprints Dark
    harness.state_mut().active_tab = ActiveTab::Blueprints;
    save_shot(&mut harness, &out_dir, "05_blueprints_dark.png");

    // 6. Command Palette Dark (open with query "sec")
    harness.state_mut().active_tab = ActiveTab::Missions;
    harness.state_mut().command_palette.open();
    harness.state_mut().command_palette.query = "sec".to_string();
    save_shot(&mut harness, &out_dir, "06_command_palette_dark.png");
}

#[test]
#[ignore]
fn record_step_by_step_demo() {
    let tmp = TempDir::new("demo");
    let demo_root = PathBuf::from("/tmp/squaddeck_demo");
    let steps_dir = demo_root.join("steps");
    let frames_dir = demo_root.join("frames");
    reset_clean_dir(&steps_dir);
    reset_clean_dir(&frames_dir);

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

    let mut frame_idx = 0usize;

    // Step 1: Initial Missions screen (Dark mode)
    harness.run_steps(2);
    let step1_frame = emit_frame(&mut harness, &frames_dir, &mut frame_idx, 14);
    save_hero_step(&step1_frame, &steps_dir, "step_01_mission_control.png");

    // Step 2: Quick Add PR + toggle Focus Chips + add 2 Extra Checks
    harness.get_by_label("Quick Add PR").click();
    harness.run_steps(2);
    harness.state_mut().quick_add_input =
        "https://github.com/org/acme-api-rust/pull/512 Fix OAuth token refresh race".to_string();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(3);
    harness.remove_cursor();
    harness.step();
    // Emit a short transitional frame right after Quick Add
    emit_frame(&mut harness, &frames_dir, &mut frame_idx, 3);

    harness.get_by_label("+ Security Scan").click();
    harness.run_steps(2);
    harness.get_by_label("+ Write Tests").click();
    harness.run_steps(2);
    harness.get_by_label("+ Edge Cases").click();
    harness.run_steps(2);

    harness.get_by_label("Add Extra Check").click();
    harness.run_steps(2);
    harness.state_mut().workspace_state.new_extra_check =
        "Verify concurrent refresh calls share a single flight lock".to_string();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(3);

    harness.get_by_label("Add Extra Check").click();
    harness.run_steps(2);
    harness.state_mut().workspace_state.new_extra_check =
        "Add regression test for expired refresh token returning 401".to_string();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(3);
    harness.remove_cursor();
    harness.step();

    let step2_frame = emit_frame(&mut harness, &frames_dir, &mut frame_idx, 14);
    save_hero_step(&step2_frame, &steps_dir, "step_02_quick_add_and_checks.png");

    // Step 3: Mute 1 subagent step, switch Dispatch Style to Auto-Fix, click Full Prompt tab
    harness
        .get_all_by_label("Active")
        .next()
        .expect("Active toggle button for Wave 1 step")
        .click();
    harness.run_steps(2);

    harness.get_by_label("Auto-Fix").click();
    harness.run_steps(2);

    harness.get_by_label("Full Prompt").click();
    harness.run_steps(2);
    harness.remove_cursor();
    harness.step();

    let step3_frame = emit_frame(&mut harness, &frames_dir, &mut frame_idx, 14);
    save_hero_step(&step3_frame, &steps_dir, "step_03_mute_step_and_full_prompt.png");

    // Step 4: Switch back to One-Liner and click Copy One-Liner & Write .md -> live confetti + toast
    harness.get_by_label("One-Liner").click();
    harness.run_steps(2);

    let copy_btn_label = format!(
        "Copy One-Liner & Write .md  ({})",
        squaddeck::ui::widgets::shortcut_label("Enter")
    );
    harness.get_by_label(copy_btn_label.as_str()).click();
    harness.step();
    harness.remove_cursor();
    assert!(
        harness
            .state()
            .dopamine
            .latest_toast_message()
            .is_some_and(|m| m.starts_with("Copied One-Liner & wrote")),
        "expected Copy One-Liner toast, got {:?}",
        harness.state().dopamine.latest_toast_message()
    );

    let mut step4_hero = None;
    for burst_i in 0..8 {
        thread::sleep(Duration::from_millis(28));
        harness.step();
        let frame_path = emit_frame(&mut harness, &frames_dir, &mut frame_idx, 1);
        if burst_i == 4 {
            step4_hero = Some(frame_path);
        }
    }
    if let Some(hero) = step4_hero {
        save_hero_step(&hero, &steps_dir, "step_04_dispatch_confetti_toast.png");
    }
    // Hold briefly at end of burst
    emit_frame(&mut harness, &frames_dir, &mut frame_idx, 6);

    // Step 5: Start Focus Sprint timer and click Mark PR Done -> confetti + progress + toast + Next Queued PR
    harness.get_by_label("Focus 15:00").click();
    harness.step();
    thread::sleep(Duration::from_millis(250));
    harness.step();
    // Ensure timer visually ticks into 14:59 even if step dt happened right on a second boundary
    let deadline = std::time::Instant::now() + Duration::from_millis(900);
    while harness
        .query_by_label("Pause 14:59")
        .is_none()
        && std::time::Instant::now() < deadline
    {
        thread::sleep(Duration::from_millis(50));
        harness.step();
    }

    harness.get_by_label("Mark PR Done").click();
    harness.step();
    harness.remove_cursor();
    assert_eq!(
        harness.state().dopamine.latest_toast_message(),
        Some("Mission Done! 1/5 today")
    );

    let mut step5_hero = None;
    for burst_i in 0..8 {
        thread::sleep(Duration::from_millis(28));
        harness.step();
        let frame_path = emit_frame(&mut harness, &frames_dir, &mut frame_idx, 1);
        if burst_i == 4 {
            step5_hero = Some(frame_path);
        }
    }
    if let Some(hero) = step5_hero {
        save_hero_step(&hero, &steps_dir, "step_05_sprint_and_pr_done.png");
    }
    emit_frame(&mut harness, &frames_dir, &mut frame_idx, 6);

    // Step 6: Open Command Palette and type "s" -> "se" -> "sec"
    harness.state_mut().command_palette.open();
    harness.run_steps(2);
    emit_frame(&mut harness, &frames_dir, &mut frame_idx, 2);

    for partial in ["s", "se", "sec"] {
        harness.state_mut().command_palette.query = partial.to_string();
        harness.run_steps(2);
        let repeat = if partial == "sec" { 14 } else { 2 };
        let frame_path = emit_frame(&mut harness, &frames_dir, &mut frame_idx, repeat);
        if partial == "sec" {
            save_hero_step(&frame_path, &steps_dir, "step_06_command_palette.png");
        }
    }

    // Step 7: Close palette, switch to Repos tab, scroll to & click Copy AGENTS.md -> toast + particle burst
    harness.key_press(egui::Key::Escape);
    harness.run_steps(2);
    harness.get_by_label("Repos").click();
    harness.run_steps(2);
    emit_frame(&mut harness, &frames_dir, &mut frame_idx, 3);

    harness.get_by_label("Copy AGENTS.md").scroll_to_me();
    harness.run_steps(4);
    harness.get_by_label("Copy AGENTS.md").click();
    harness.step();
    harness.remove_cursor();
    assert_eq!(
        harness.state().dopamine.latest_toast_message(),
        Some("Copied AGENTS.md for acme-api-rust")
    );

    let mut step7_hero = None;
    for burst_i in 0..8 {
        thread::sleep(Duration::from_millis(28));
        harness.step();
        let frame_path = emit_frame(&mut harness, &frames_dir, &mut frame_idx, 1);
        if burst_i == 3 {
            step7_hero = Some(frame_path);
        }
    }
    if let Some(hero) = step7_hero {
        save_hero_step(&hero, &steps_dir, "step_07_repos_and_agents_md.png");
    }
    emit_frame(&mut harness, &frames_dir, &mut frame_idx, 6);

    // Step 8: Switch to Squads tab -> 3-wave visual pipeline + Step Inspector
    harness.get_by_label("Squads").click();
    harness.run_steps(3);
    harness.remove_cursor();
    harness.step();

    let step8_frame = emit_frame(&mut harness, &frames_dir, &mut frame_idx, 14);
    save_hero_step(&step8_frame, &steps_dir, "step_08_squads_pipeline.png");

    // Step 9: Switch to Blueprints tab and click + Add to Active Squad
    harness.get_by_label("Blueprints").click();
    harness.run_steps(3);
    emit_frame(&mut harness, &frames_dir, &mut frame_idx, 3);

    harness
        .get_all_by_label("+ Add to Active Squad")
        .nth(1)
        .expect("Add Security & Auth Auditor to Active Squad")
        .click();
    harness.run_steps(3);
    harness.remove_cursor();
    harness.step();
    assert_eq!(
        harness.state().dopamine.latest_toast_message(),
        Some("Added Security & Auth Auditor to Deep PR Review Squad")
    );

    let step9_frame = emit_frame(&mut harness, &frames_dir, &mut frame_idx, 14);
    save_hero_step(&step9_frame, &steps_dir, "step_09_blueprints_library.png");

    // Step 10: Switch back to Missions tab and toggle Light Mode
    harness.get_by_label("Missions").click();
    harness.run_steps(2);
    harness.get_by_label("Dark").click();
    harness.run_steps(3);
    harness.remove_cursor();
    harness.step();

    let step10_frame = emit_frame(&mut harness, &frames_dir, &mut frame_idx, 14);
    save_hero_step(&step10_frame, &steps_dir, "step_10_light_mode.png");

    println!(
        "Recorded 10 hero steps in {} and {} total video frames in {}",
        steps_dir.display(),
        frame_idx,
        frames_dir.display()
    );
}

