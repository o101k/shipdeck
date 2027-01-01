mod project;
use serde_json::{Value, json};
use std::{
    env,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
};

#[derive(PartialEq, Clone, Copy, Default)]
enum Permission {
    #[default]
    Read,
    Report,
    Write,
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Agent {
    #[default]
    Codex,
    Claude,
    Antigravity,
    Cursor,
    Orca,
    T3,
}

impl Agent {
    fn file(self) -> Option<&'static str> {
        match self {
            Self::Codex => Some(".codex/config.toml"),
            Self::Cursor => Some(".cursor/mcp.json"),
            Self::Antigravity => Some(".agents/mcp_config.json"),
            _ => None,
        }
    }
}

#[derive(serde::Serialize)]
struct Launch {
    command: String,
    args: Vec<String>,
}

impl Launch {
    fn new(exe: &str, root: &str, permission: Permission) -> Self {
        let mut args = vec!["mcp".into(), "--data-dir".into(), root.into()];
        match permission {
            Permission::Read => (),
            Permission::Report => args.push("--reports".into()),
            Permission::Write => args.push("--write".into()),
        }
        Self {
            command: exe.into(),
            args,
        }
    }

    fn entry(&self, agent: Agent) -> Value {
        let mut entry = json!(self);
        if agent == Agent::Cursor {
            entry["type"] = json!("stdio");
        }
        entry
    }

    fn manual(&self, agent: Agent) -> String {
        let quote = |s: &str| {
            #[cfg(windows)]
            let escaped = s.replace('\'', "''");
            #[cfg(not(windows))]
            let escaped = s.replace('\'', "'\\''");
            format!("'{escaped}'")
        };
        let command = format!(
            "{} mcp --data-dir {}{}",
            quote(&self.command),
            quote(&self.args[2]),
            self.args
                .get(3)
                .map(|f| format!(" {f}"))
                .unwrap_or_default()
        );
        match agent {
            Agent::Codex => format!("codex mcp add shipdeck -- {command}"),
            Agent::Claude => format!("claude {} -- {command}", CLAUDE_ARGS.join(" ")),
            _ => {
                serde_json::to_string_pretty(&json!({"mcpServers":{"shipdeck":self.entry(agent)}}))
                    .unwrap()
            }
        }
    }
}

const CLAUDE_ARGS: [&str; 7] = [
    "mcp",
    "add",
    "--scope",
    "local",
    "--transport",
    "stdio",
    "shipdeck",
];
const CHECK_CLAUDE: &str = "Claude Code couldn't confirm setup. Check /mcp for an existing entry or Team restrictions. Ask your admin if blocked.";

fn register_claude(cli: &Path, project: &Path, launch: &Launch) -> &'static str {
    // Local scope follows the repo root. Avoid accidentally selecting a
    // parent repository (or another worktree) from a nested folder.
    if !project
        .join(".git")
        .symlink_metadata()
        .is_ok_and(|m| m.is_dir())
    {
        return "Select the Git repository root or use the command below from your intended Claude project.";
    }
    let result = Command::new(cli)
        .current_dir(project)
        .args(CLAUDE_ARGS)
        .arg("--")
        .arg(&launch.command)
        .args(&launch.args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .output();
    match result {
        Ok(output) if output.status.success() => {
            "Registered locally. Restart Claude Code here and check /mcp. Team policy may restrict servers."
        }
        Ok(output) if String::from_utf8_lossy(&output.stderr).contains("already exists") => {
            "Already registered. Check the existing command and access with claude mcp get shipdeck."
        }
        _ => CHECK_CLAUDE,
    }
}

fn find_cli(name: &str) -> Option<PathBuf> {
    let mut dirs = env::split_paths(&env::var_os("PATH").unwrap_or_default()).collect::<Vec<_>>();
    if let Some(home) = env::home_dir() {
        dirs.push(home.join(".local/bin"));
    }
    #[cfg(target_os = "macos")]
    dirs.extend([
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
    ]);
    dirs.into_iter()
        .filter(|d| d.is_absolute())
        .map(|d| d.join(format!("{name}{}", env::consts::EXE_SUFFIX)))
        .find(|path| {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                path.metadata()
                    .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            }
            #[cfg(not(unix))]
            path.is_file()
        })
}

#[derive(Clone, Default)]
struct Setup {
    agent: Agent,
    permission: Permission,
    folder: String,
    claude: Option<PathBuf>,
    orca: bool,
    t3: bool,
    detected: Vec<&'static str>,
    status: Option<&'static str>,
    pending: Option<Arc<Mutex<Option<&'static str>>>>,
}

impl Setup {
    fn discover() -> Self {
        let claude = find_cli("claude");
        let mut detected = Vec::new();
        if claude.is_some() {
            detected.push("Claude Code");
        }
        for (name, label) in [
            ("codex", "Codex"),
            ("agy", "Antigravity"),
            ("cursor", "Cursor"),
            ("grok", "Grok Build"),
        ] {
            if find_cli(name).is_some() {
                detected.push(label);
            }
        }
        let (orca, t3) = crate::open_in::mcp_guide_apps();
        Self {
            orca,
            t3,
            claude,
            detected,
            ..Default::default()
        }
    }

    fn connect(&mut self, ui: &mut egui::Ui, launch: Launch, install: bool) {
        let folder = Path::new(&self.folder);
        let Ok(project) = folder.canonicalize() else {
            self.status = Some("Choose an existing project folder.");
            return;
        };
        if !folder.is_absolute()
            || !project.is_dir()
            || project.parent().is_none()
            || env::home_dir().and_then(|h| h.canonicalize().ok()).as_ref() == Some(&project)
        {
            self.status = Some("Use a full path to a project folder, not the home folder itself.");
            return;
        }
        let agent = self.agent;
        if agent == Agent::Claude {
            let Some(cli) = self.claude.clone() else {
                return;
            };
            let ctx = ui.ctx().clone();
            let pending = Arc::new(Mutex::new(None));
            self.pending = Some(pending.clone());
            std::thread::spawn(move || {
                let message = register_claude(&cli, &project, &launch);
                *pending.lock().unwrap() = Some(message);
                ctx.request_repaint();
            });
        } else {
            self.status = Some(
                project::configure(&project, agent, &launch, install).unwrap_or_else(|err| err),
            );
        }
    }

    fn show(&mut self, ui: &mut egui::Ui, exe: &str, root: &str) {
        if let Some(job) = &self.pending {
            let message = *job.lock().unwrap();
            if message.is_none() {
                ui.label("Registering with Claude Code…");
                return;
            }
            self.status = message;
            self.pending = None;
        }
        let before = (self.agent, self.permission, self.folder.clone());
        ui.horizontal_wrapped(|ui| {
            for (agent, label) in [
                (Agent::Codex, "Codex"),
                (Agent::Claude, "Claude Code"),
                (Agent::Antigravity, "Antigravity"),
                (Agent::Cursor, "Grok Build / Cursor"),
            ] {
                ui.selectable_value(&mut self.agent, agent, label);
            }
            if self.orca {
                ui.selectable_value(&mut self.agent, Agent::Orca, "Orca");
            }
            if self.t3 {
                ui.selectable_value(&mut self.agent, Agent::T3, "T3 Code");
            }
        });
        if before.0 != self.agent {
            self.permission = Permission::Read;
            self.status = None;
        }
        if !self.detected.is_empty() {
            ui.weak(format!("Local CLIs found · {}", self.detected.join(", ")));
        }
        ui.add_space(6.);
        ui.label(format!("Shares all briefs, reports, images and profiles in {root} with the agent and its model provider."));
        ui.horizontal_wrapped(|ui| {
            ui.radio_value(&mut self.permission, Permission::Read, "Read only");
            ui.radio_value(
                &mut self.permission,
                Permission::Report,
                "Read and submit reports",
            );
            ui.radio_value(
                &mut self.permission,
                Permission::Write,
                "Edit and submit reports",
            );
        });
        let agent = self.agent;
        let launch = Launch::new(exe, root, self.permission);
        if agent != Agent::Codex && [exe, root].iter().any(|s| s.contains("${")) {
            ui.label("This client may expand variables in paths. Use paths without ${…} before connecting.");
            return;
        }
        match agent {
            Agent::Orca => {
                ui.strong("Add to Orca");
                ui.label(
                    "1. Open Settings → MCP servers (or Skills & MCP) and select this computer.",
                );
                ui.label("2. Choose Add a server → Custom server. Paste the copied setup, review it and select Add.");
                ui.label("3. Open shipdeck and review Agents and Workspaces. Orca shares new servers with all by default.");
                if ui.button("Copy for Orca").clicked() {
                    ui.ctx().copy_text(launch.manual(agent));
                }
                return;
            }
            Agent::T3 => {
                ui.strong("Add to T3 Code");
                ui.label("1. Open Settings → Tools. Select this computer and All projects. All supported agents there will share access.");
                ui.label("2. Under Found in your agents, choose Add only if the existing shipdeck command and access match.");
                ui.label("3. Otherwise choose Add server, name it shipdeck and copy these values in order.");
                for (index, value) in std::iter::once(&launch.command)
                    .chain(&launch.args)
                    .enumerate()
                {
                    ui.horizontal_wrapped(|ui| {
                        let label = if index == 0 {
                            "command".to_owned()
                        } else {
                            format!("argument {index}")
                        };
                        if ui.button(format!("Copy {label}")).clicked() {
                            ui.ctx().copy_text(value.clone());
                        }
                        ui.monospace(value);
                    });
                }
                return;
            }
            _ => (),
        }
        if let Some(file) = agent.file() {
            ui.label(format!("Trusted project only · {file} · adds shipdeck without replacing other entries. Keep personal paths out of Git."));
        } else if let Some(cli) = &self.claude {
            ui.label(format!(
                "Private to this Git project · runs {} mcp add --scope local. Team policies apply.",
                cli.display()
            ));
        } else {
            ui.label("Claude CLI not found. Run this command in your trusted project, then check /mcp. Team policies apply.");
        }
        if agent != Agent::Claude || self.claude.is_some() {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Choose project…").clicked()
                    && let Some(folder) = rfd::FileDialog::new().pick_folder()
                {
                    self.folder = folder.to_str().unwrap_or_default().to_owned();
                }
                ui.add(egui::TextEdit::singleline(&mut self.folder).hint_text("Full project path"));
            });
            if before != (self.agent, self.permission, self.folder.clone()) {
                self.status = None;
            }
            ui.add_enabled_ui(!self.folder.is_empty(), |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Connect").clicked() {
                        self.connect(ui, launch, true);
                    } else if agent.file().is_some() && ui.button("Check config").clicked() {
                        self.connect(ui, launch, false);
                    }
                });
            });
            if let Some(message) = self.status {
                ui.label(message);
            }
        } else {
            self.status = None;
        }
        let guidance = match agent {
            Agent::Codex => {
                "This alternative is user-wide. Check codex mcp get shipdeck first to avoid replacing an existing server."
            }
            Agent::Claude => "Run from your project root. Local scope is private to you.",
            _ => "Merge only the shipdeck entry into mcpServers in the project file above.",
        };
        egui::CollapsingHeader::new("Manual setup")
            .id_salt(agent as u8)
            .default_open(agent == Agent::Claude && self.claude.is_none())
            .show(ui, |ui| {
                let manual = Launch::new(exe, root, self.permission).manual(agent);
                ui.label(guidance);
                if ui.button("Copy setup").clicked() {
                    ui.ctx().copy_text(manual.clone());
                }
                ui.monospace(manual);
            });
    }
}

pub(crate) fn render_setup(ui: &mut egui::Ui, dir: &Path) {
    ui.add_space(18.);
    ui.heading("Connect an agent via MCP");
    let exe = env::current_exe().ok();
    let root = dir.canonicalize().ok();
    let (Some(exe), Some(root)) = (
        exe.as_deref().and_then(Path::to_str),
        root.as_deref().and_then(Path::to_str),
    ) else {
        ui.label("Can't resolve ShipDeck or its data folder. Check the paths before connecting.");
        return;
    };
    let id = ui.scope_id().with(("mcp-setup", root));
    let mut state = ui
        .data(|d| d.get_temp::<Setup>(id))
        .unwrap_or_else(Setup::discover);
    state.show(ui, exe, root);
    ui.data_mut(|d| d.insert_temp(id, state));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guided_setup_is_only_shown_for_detected_apps() {
        use egui_kittest::{Harness, kittest::Queryable};
        for (orca, t3) in [(false, false), (true, false), (false, true), (true, true)] {
            let state = Setup {
                orca,
                t3,
                ..Setup::default()
            };
            let mut h = Harness::builder()
                .with_size(egui::vec2(960., 640.))
                .with_context_setup(crate::ui::theme::install_fonts)
                .build_ui_state(|ui, state| state.show(ui, "/app", "/workspace"), state);
            h.run();
            assert_eq!(h.query_by_label("Orca").is_some(), orca);
            assert_eq!(h.query_by_label("T3 Code").is_some(), t3);
            if orca {
                h.get_by_label("Orca").click();
                h.run();
                h.get_by_label("Copy for Orca");
            }
            if t3 {
                h.get_by_label("T3 Code").click();
                h.run();
                h.get_by_label_contains("Found in your agents");
                h.get_by_label("Copy command");
            }
        }
    }

    #[test]
    fn manual_registration_quotes_paths_and_limits_permissions() {
        for (permission, flag) in [
            (Permission::Read, None),
            (Permission::Report, Some("--reports")),
            (Permission::Write, Some("--write")),
        ] {
            let launch = Launch::new("/test user's app", "/path/$private", permission);
            assert_eq!(launch.args.get(3).map(String::as_str), flag);
            for agent in [
                Agent::Codex,
                Agent::Claude,
                Agent::Cursor,
                Agent::Antigravity,
                Agent::Orca,
            ] {
                let text = launch.manual(agent);
                assert!(!text.contains("--local") && !text.contains("--allow-delete"));
                assert_eq!(text.contains("--write"), flag == Some("--write"));
                assert_eq!(text.contains("--reports"), flag == Some("--reports"));
            }
            #[cfg(unix)]
            assert!(launch.manual(Agent::Claude).contains(r#"'\''"#));
        }
    }

    #[cfg(unix)]
    #[test]
    fn claude_uses_private_scope_and_literal_arguments_and_handles_failure() {
        use std::{fs, os::unix::fs::PermissionsExt};
        let temp = tempfile::tempdir().unwrap();
        let cli = temp.path().join("fake claude");
        let launch = Launch::new("an exe", "$(touch unsafe)", Permission::Report);
        fs::write(&cli, "#!/bin/sh\nprintf '%s\\n' \"$@\" > argv\nexit 1\n").unwrap();
        fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
        register_claude(&cli, temp.path(), &launch);
        assert!(!temp.path().join("argv").exists());
        fs::create_dir(temp.path().join(".git")).unwrap();
        assert_eq!(register_claude(&cli, temp.path(), &launch), CHECK_CLAUDE);
        assert!(!temp.path().join("unsafe").exists());
        assert_eq!(
            fs::read_to_string(temp.path().join("argv")).unwrap(),
            "mcp\nadd\n--scope\nlocal\n--transport\nstdio\nshipdeck\n--\nan exe\nmcp\n--data-dir\n$(touch unsafe)\n--reports\n"
        );
    }
}
