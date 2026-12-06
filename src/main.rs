use std::path::PathBuf;
use std::process;

use shipdeck::ShipDeckApp;
use shipdeck::storage::{
    DATA_DIR_ENV_VAR, LEGACY_DATA_DIR_ENV_VAR, StorageManager, default_app_name, env_data_dir,
};
use shipdeck::ui::icon::{build_app_icon, export_icon_ppm};

fn default_storage(cli_override: Option<PathBuf>) -> StorageManager {
    StorageManager::resolve_default(cli_override, env_data_dir(), cfg!(debug_assertions))
        .unwrap_or_else(|_| {
            StorageManager::with_root(std::env::temp_dir().join(default_app_name()))
        })
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(first) = args.first().map(String::as_str) {
        match first {
            "--export-icon" => {
                let out_path = args
                    .get(1)
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("AppIcon.ppm"));
                if let Err(err) = export_icon_ppm(&out_path, 512) {
                    eprintln!("Failed to export icon: {err}");
                    process::exit(1);
                }
                process::exit(0);
            }
            "-h" | "--help" => {
                print_gui_usage();
                process::exit(0);
            }
            _ => {}
        }
    }

    let data_dir_override = match parse_gui_data_dir(&args) {
        Ok(dir) => dir,
        Err(err) => {
            eprintln!("Error: {err}");
            print_gui_usage();
            process::exit(1);
        }
    };

    let storage = default_storage(data_dir_override);

    let window_title = if cfg!(debug_assertions) {
        "ShipDeck (Dev) — Agent Squads & Dev Tools"
    } else {
        "ShipDeck — Agent Squads & Dev Tools"
    };

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(window_title)
            .with_inner_size([1360.0, 860.0])
            .with_min_inner_size([1024.0, 680.0])
            .with_icon(build_app_icon()),
        ..Default::default()
    };

    eframe::run_native(
        "ShipDeck",
        native_options,
        Box::new(move |_cc| Ok(Box::new(ShipDeckApp::new(storage)))),
    )
}

fn parse_gui_data_dir(args: &[String]) -> Result<Option<PathBuf>, String> {
    let mut data_dir: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if matches!(arg, "--data-dir" | "-d") {
            let val = args
                .get(i + 1)
                .ok_or_else(|| "--data-dir requires a path".to_string())?;
            if val.trim().is_empty() {
                return Err("--data-dir path must not be empty".to_string());
            }
            data_dir = Some(PathBuf::from(val));
            i += 2;
        } else if let Some(val) = arg.strip_prefix("--data-dir=") {
            if val.trim().is_empty() {
                return Err("--data-dir path must not be empty".to_string());
            }
            data_dir = Some(PathBuf::from(val));
            i += 1;
        } else {
            // Ignore unknown platform flags (e.g. macOS Finder `-psn_...` launch args).
            i += 1;
        }
    }
    Ok(data_dir)
}

fn print_gui_usage() {
    eprintln!(
        "Usage: shipdeck [options]\n\
         \n\
         Options:\n\
         \x20 -d, --data-dir <PATH>   Override ShipDeck data directory\n\
         \x20 -h, --help              Show this help message\n\
         \n\
         Environment:\n\
         \x20 {DATA_DIR_ENV_VAR}       Default data directory override (lower precedence than --data-dir)\n\
         \x20 {LEGACY_DATA_DIR_ENV_VAR}     Legacy fallback if {DATA_DIR_ENV_VAR} is unset"
    );
}
