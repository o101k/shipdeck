//! Manual, hermetic desktop loop timing. Compare the same profile and hardware.
//! cargo test --locked --test workflow_perf -- --ignored --nocapture
use std::time::Instant;

use egui_kittest::Harness;
use shipdeck::app::{ActiveApp, MainView, ShipDeckApp};
use shipdeck::model::{AgentReport, Mission, WizardStep};
use shipdeck::storage::StorageManager;
use shipdeck::ui::theme::ThemeTokens;

fn median_ms(mut work: impl FnMut()) -> f64 {
    let mut samples = Vec::new();
    for i in 0..16 {
        let start = Instant::now();
        work();
        if i >= 5 {
            samples.push(start.elapsed().as_secs_f64() * 1000.0);
        }
    }
    samples.sort_by(f64::total_cmp);
    samples[5]
}

#[test]
#[ignore = "manual timing, no hardware-dependent CI threshold"]
fn desktop_loop() {
    for count in [100, 1000] {
        let temp = tempfile::tempdir().unwrap();
        let storage = StorageManager::with_root(temp.path());
        let mut app = ShipDeckApp::new(storage);
        app.data.missions = (0..count)
            .map(|i| Mission {
                title: format!("Feature {i}"),
                last_step: Some(WizardStep::Step2Checks),
                extra_checks: vec!["Verify the new behavior on a clean checkout.".into()],
                reports: vec![AgentReport {
                    summary: "Verified with a local integration test.".into(),
                    ..Default::default()
                }],
                ..Default::default()
            })
            .collect();
        app.selected_mission_id = Some(app.data.missions[0].id);
        app.data.settings.selected_mission_id = app.selected_mission_id;
        app.active_app = ActiveApp::Missions;
        app.main_view = MainView::Wizard(WizardStep::Step2Checks);
        app.storage.save_all(&app.data).unwrap();
        let ctx = egui::Context::default();
        let logic = median_ms(|| app.tick_background_focus(&ctx));
        let poll = median_ms(|| app.poll_external_mission_changes_now(&ThemeTokens::dark()));
        let mut h = Harness::builder()
            .with_size(egui::vec2(1360.0, 860.0))
            .build_ui_state(
                |ui, app: &mut ShipDeckApp| {
                    app.tick_background_focus(ui.ctx());
                    app.render_in_ui(ui);
                },
                app,
            );
        let frame = median_ms(|| h.step());
        println!(
            "{count} tasks, median ms: logic {logic:.4}, idle poll {poll:.4}, Plan frame (logic + UI) {frame:.3}"
        );
    }
}
