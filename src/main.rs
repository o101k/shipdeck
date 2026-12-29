use std::path::PathBuf;
use std::process;

use shipdeck::ShipDeckApp;
use shipdeck::storage::{
    DATA_DIR_ENV_VAR, LEGACY_DATA_DIR_ENV_VAR, StorageManager, default_app_name, env_data_dir,
};
use shipdeck::ui::icon::{build_app_icon, export_icon_ppm};

fn default_storage(cli_override: Option<PathBuf>, migrate_legacy: bool) -> StorageManager {
    StorageManager::resolve_default_with_migration(
        cli_override,
        env_data_dir(),
        cfg!(debug_assertions),
        migrate_legacy,
    )
    .unwrap_or_else(|_| {
        StorageManager::with_root(std::env::temp_dir().join(default_app_name()))
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct GuiLaunchOptions {
    data_dir: Option<PathBuf>,
    fresh: bool,
    report_args: Option<Vec<String>>,
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(first) = args.first().map(String::as_str) {
        match first {
            "mcp" => {
                if let Err(message) = shipdeck::mcp::run(&args[1..]) {
                    eprintln!("{message}");
                    process::exit(1);
                }
                return Ok(());
            }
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
            "-V" | "--version" => {
                println!("{}", shipdeck::updater::format_version_string());
                process::exit(0);
            }
            "--build-info" => {
                print!("{}", shipdeck::updater::format_build_info_toml());
                process::exit(0);
            }
            "-h" | "--help" => {
                print_gui_usage();
                process::exit(0);
            }
            _ => {}
        }
    }

    let launch_opts = match parse_gui_options(&args, cfg!(debug_assertions)) {
        Ok(opts) => opts,
        Err(err) => {
            eprintln!("Error: {err}");
            print_gui_usage();
            process::exit(1);
        }
    };

    if let Some(report_args) = launch_opts.report_args {
        let storage = default_storage(launch_opts.data_dir, true);
        match shipdeck::report_cli::run_report_command(&storage, &report_args) {
            Ok(msg) => {
                println!("{msg}");
                process::exit(0);
            }
            Err(err) => {
                eprintln!("Error: {err}");
                process::exit(1);
            }
        }
    }

    let storage = default_storage(launch_opts.data_dir, !launch_opts.fresh);
    if cfg!(debug_assertions) && launch_opts.fresh {
        if let Err(err) = storage.clear_all_data() {
            eprintln!("Failed to clear ShipDeck dev data: {err}");
            process::exit(1);
        }
        eprintln!("Cleared ShipDeck dev data at {}", storage.root_dir().display());
    }

    let window_title = if cfg!(debug_assertions) {
        "ShipDeck (Dev) — Tasks & Dev Tools"
    } else {
        "ShipDeck — Tasks & Dev Tools"
    };

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(window_title)
            .with_inner_size([1360.0, 860.0])
            .with_min_inner_size([1024.0, 680.0])
            .with_icon(build_app_icon()),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };

    #[cfg(target_os = "macos")]
    let _notification_delegate = shipdeck::notify::macos::install();

    eframe::run_native(
        "ShipDeck",
        native_options,
        Box::new(move |cc| {
            #[cfg(target_os = "macos")]
            shipdeck::notify::macos::attach(cc.egui_ctx.clone());
            let menu_bar = shipdeck::menu_bar::create_platform_menu_bar(cc.egui_ctx.clone());
            let notifier = shipdeck::notify::create_platform_notifier();
            Ok(Box::new(
                ShipDeckApp::new(storage)
                    .with_focus_menu_bar(menu_bar)
                    .with_desktop_notifier(notifier),
            ))
        }),
    )
}

fn parse_gui_options(args: &[String], is_debug: bool) -> Result<GuiLaunchOptions, String> {
    let mut data_dir: Option<PathBuf> = None;
    let mut fresh = false;
    let mut report_args: Option<Vec<String>> = None;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "report" {
            report_args = Some(args[i + 1..].to_vec());
            break;
        } else if matches!(arg, "--data-dir" | "-d") {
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
        } else if arg == "--fresh" {
            if !is_debug {
                return Err(
                    "--fresh is only supported in dev/debug builds (run with `cargo run -- --fresh`)"
                        .to_string(),
                );
            }
            fresh = true;
            i += 1;
        } else {
            // Ignore unknown platform flags (e.g. macOS Finder `-psn_...` launch args).
            i += 1;
        }
    }
    Ok(GuiLaunchOptions {
        data_dir,
        fresh,
        report_args,
    })
}

fn print_gui_usage() {
    let fresh_line = if cfg!(debug_assertions) {
        "\x20     --fresh             Clear all local ShipDeck dev data and start fresh (dev builds only)\n"
    } else {
        ""
    };
    eprintln!(
        "Usage: shipdeck [options] [subcommand]\n\
         \n\
         Subcommands:\n\
         \x20 mcp [options]           Local agent server (shipdeck mcp --help)\n\
         \x20 report [options]        Attach an agent report to a mission (`shipdeck report --help`)\n\
         \n\
         Options:\n\
         \x20 -d, --data-dir <PATH>   Override ShipDeck data directory\n\
         {fresh_line}\
         \x20 -V, --version           Show ShipDeck version and commit\n\
         \x20 -h, --help              Show this help message\n\
         \n\
         Environment:\n\
         \x20 {DATA_DIR_ENV_VAR}       Default data directory override (lower precedence than --data-dir)\n\
         \x20 {LEGACY_DATA_DIR_ENV_VAR}     Legacy fallback if {DATA_DIR_ENV_VAR} is unset"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(raw: &[&str]) -> Vec<String> {
        raw.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn parse_gui_options_accepts_fresh_in_debug_and_rejects_in_release() {
        assert_eq!(
            parse_gui_options(&args(&["--fresh"]), true).unwrap(),
            GuiLaunchOptions {
                data_dir: None,
                fresh: true,
                report_args: None,
            }
        );

        let release_err = parse_gui_options(&args(&["--fresh"]), false)
            .expect_err("--fresh must be refused in release builds");
        assert!(release_err.contains("--fresh"));
        assert!(release_err.contains("dev/debug"));
    }

    #[test]
    fn parse_gui_options_combines_fresh_data_dir_and_platform_args() {
        assert_eq!(
            parse_gui_options(&args(&["-d", "/tmp/shipdeck", "--fresh"]), true).unwrap(),
            GuiLaunchOptions {
                data_dir: Some(PathBuf::from("/tmp/shipdeck")),
                fresh: true,
                report_args: None,
            }
        );
        assert_eq!(
            parse_gui_options(
                &args(&["-psn_0_12345", "--data-dir=/tmp/other", "--fresh"]),
                true,
            )
            .unwrap(),
            GuiLaunchOptions {
                data_dir: Some(PathBuf::from("/tmp/other")),
                fresh: true,
                report_args: None,
            }
        );
        assert_eq!(
            parse_gui_options(
                &args(&["--data-dir", "/tmp/sd", "report", "--mission", "abc"]),
                false,
            )
            .unwrap(),
            GuiLaunchOptions {
                data_dir: Some(PathBuf::from("/tmp/sd")),
                fresh: false,
                report_args: Some(args(&["--mission", "abc"])),
            }
        );
        assert!(parse_gui_options(&args(&["--data-dir"]), true).is_err());
    }
}
