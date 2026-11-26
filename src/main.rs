use std::path::PathBuf;
use std::process;

use squaddeck::SquadDeckApp;
use squaddeck::storage::StorageManager;
use squaddeck::ui::icon::{build_app_icon, export_icon_ppm};

fn main() -> eframe::Result<()> {
    let mut args = std::env::args().skip(1);
    if let Some(flag) = args.next()
        && flag == "--export-icon"
    {
        let out_path = args
            .next()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("AppIcon.ppm"));
        if let Err(err) = export_icon_ppm(&out_path, 512) {
            eprintln!("Failed to export icon: {err}");
            process::exit(1);
        }
        process::exit(0);
    }

    let storage = StorageManager::new().unwrap_or_else(|_| {
        StorageManager::with_root(std::env::temp_dir().join("SquadDeck"))
    });

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("SquadDeck — PR Mission & Agent Squad Orchestrator")
            .with_inner_size([1360.0, 860.0])
            .with_min_inner_size([1024.0, 680.0])
            .with_icon(build_app_icon()),
        ..Default::default()
    };

    eframe::run_native(
        "SquadDeck",
        native_options,
        Box::new(move |_cc| Ok(Box::new(SquadDeckApp::new(storage)))),
    )
}
