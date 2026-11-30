use std::path::PathBuf;
use std::process;

use squaddeck::SquadDeckApp;
use squaddeck::mcp::daemon::{self, McpPaths, ServerStatus};
use squaddeck::mcp::{DEFAULT_PORT, endpoint_url, http, stdio};
use squaddeck::model::AppSettings;
use squaddeck::storage::{
    DATA_DIR_ENV_VAR, StorageManager, default_app_name, env_data_dir, toml_store,
};
use squaddeck::ui::icon::{build_app_icon, export_icon_ppm};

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
            "mcp" => {
                if let Err(err) = run_mcp_cli(&args[1..]) {
                    eprintln!("Error: {err}");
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
        "SquadDeck (Dev) — PR Mission & Agent Squad Orchestrator"
    } else {
        "SquadDeck — PR Mission & Agent Squad Orchestrator"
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
        "SquadDeck",
        native_options,
        Box::new(move |cc| {
            let mut app = SquadDeckApp::new(storage);
            app.start_mcp_monitor(cc.egui_ctx.clone());
            Ok(Box::new(app))
        }),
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
        "Usage: squaddeck [options]\n\
         \x20      squaddeck mcp <subcommand> [options]\n\
         \n\
         Options:\n\
         \x20 -d, --data-dir <PATH>   Override SquadDeck data directory\n\
         \x20 -h, --help              Show this help message\n\
         \n\
         Environment:\n\
         \x20 {DATA_DIR_ENV_VAR}       Default data directory override (lower precedence than --data-dir)"
    );
}

fn run_mcp_cli(args: &[String]) -> Result<(), String> {
    let Some(sub) = args.first().map(String::as_str) else {
        print_mcp_usage();
        return Err("missing mcp subcommand".to_string());
    };
    if matches!(sub, "-h" | "--help" | "help") {
        print_mcp_usage();
        return Ok(());
    }

    let mut port_override: Option<u16> = None;
    let mut data_dir_override: Option<PathBuf> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--port" | "-p" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "--port requires a port number".to_string())?;
                let parsed: u16 = val
                    .parse()
                    .map_err(|_| format!("invalid port number: {val}"))?;
                port_override = Some(parsed);
                i += 2;
            }
            "--data-dir" | "-d" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "--data-dir requires a path".to_string())?;
                if val.trim().is_empty() {
                    return Err("--data-dir path must not be empty".to_string());
                }
                data_dir_override = Some(PathBuf::from(val));
                i += 2;
            }
            "-h" | "--help" => {
                print_mcp_usage();
                return Ok(());
            }
            other => {
                if let Some(val) = other.strip_prefix("--data-dir=") {
                    if val.trim().is_empty() {
                        return Err("--data-dir path must not be empty".to_string());
                    }
                    data_dir_override = Some(PathBuf::from(val));
                    i += 1;
                } else {
                    return Err(format!("unknown option: {other}"));
                }
            }
        }
    }

    let storage = default_storage(data_dir_override);
    let data_dir = storage.root_dir().to_path_buf();
    let paths = McpPaths::new(&storage.mcp_dir());
    let port = port_override.unwrap_or_else(|| resolve_configured_port(&storage));

    match sub {
        "serve" => http::serve_forever(data_dir, port),
        "stdio" => stdio::run_stdio(data_dir),
        "start" => {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let info = daemon::start(&exe, &data_dir, port)?;
            println!(
                "SquadDeck MCP server running on {} (pid {}, v{})",
                endpoint_url(info.port),
                info.pid,
                info.version
            );
            Ok(())
        }
        "stop" => {
            daemon::stop(&paths, port)?;
            println!("SquadDeck MCP server stopped.");
            Ok(())
        }
        "restart" => {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let info = daemon::restart(&exe, &data_dir, port)?;
            println!(
                "SquadDeck MCP server restarted on {} (pid {}, v{})",
                endpoint_url(info.port),
                info.pid,
                info.version
            );
            Ok(())
        }
        "status" => {
            match daemon::probe(&paths, port) {
                ServerStatus::Running(info) => {
                    println!(
                        "Running — {} (pid {}, v{}, requests served: {}, data dir: {})",
                        endpoint_url(info.port),
                        info.pid,
                        info.version,
                        info.requests_served,
                        info.data_dir
                    );
                }
                ServerStatus::Stopped => {
                    println!("Stopped (configured port {port})");
                }
                ServerStatus::PortBusy(p) => {
                    println!("PortBusy — port {p} is in use by another program");
                }
            }
            Ok(())
        }
        other => {
            print_mcp_usage();
            Err(format!("unknown mcp subcommand: {other}"))
        }
    }
}

fn resolve_configured_port(storage: &StorageManager) -> u16 {
    toml_store::load_toml_safe::<AppSettings>(&storage.settings_path())
        .ok()
        .and_then(|(opt, _warn)| opt)
        .map(|s| s.mcp_port)
        .unwrap_or(DEFAULT_PORT)
}

fn print_mcp_usage() {
    eprintln!(
        "Usage: squaddeck mcp <subcommand> [options]\n\
         \n\
         Subcommands:\n\
           serve    Run the Streamable HTTP MCP server in the foreground\n\
           stdio    Run the stdio MCP server (for clients that spawn a process)\n\
           start    Start the detached background MCP server\n\
           stop     Stop the background MCP server\n\
           restart  Restart the background MCP server\n\
           status   Check whether the background MCP server is running\n\
         \n\
         Options:\n\
           --port <PORT>       TCP port (default: settings.mcp_port or {DEFAULT_PORT})\n\
           --data-dir <PATH>   SquadDeck data directory (or set {DATA_DIR_ENV_VAR})"
    );
}
