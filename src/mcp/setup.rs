use serde_json::json;
use std::path::Path;

fn quote(s: &str) -> String {
    #[cfg(windows)]
    let escaped = s.replace('\'', "''");
    #[cfg(not(windows))]
    let escaped = s.replace('\'', "'\\''");
    format!("'{escaped}'")
}

#[derive(PartialEq, Clone, Copy, Default)]
enum Permission {
    #[default]
    Read,
    Report,
    Write,
}

fn snippets(exe: &str, root: &str, permission: Permission) -> [(String, String); 4] {
    let mut args = vec!["mcp", "--data-dir", root];
    let flag = match permission {
        Permission::Read => "",
        Permission::Report => "--reports",
        Permission::Write => "--write",
    };
    let mut command = format!("{} mcp --data-dir {}", quote(exe), quote(root));
    if !flag.is_empty() {
        args.push(flag);
        command.push(' ');
        command.push_str(flag);
    }
    let config = |typed: bool| {
        let mut entry = json!({"command":exe,"args":args});
        if typed {
            entry["type"] = json!("stdio");
        }
        serde_json::to_string_pretty(&json!({"mcpServers":{"shipdeck":entry}})).unwrap()
    };
    [
        (
            "Codex · user".into(),
            format!("codex mcp add shipdeck -- {command}"),
        ),
        (
            "Claude Code · local project".into(),
            format!("claude mcp add --scope local --transport stdio shipdeck -- {command}"),
        ),
        ("Grok / Cursor · .cursor/mcp.json".into(), config(true)),
        (
            "Antigravity · .agents/mcp_config.json".into(),
            config(false),
        ),
    ]
}

pub(crate) fn render_setup(ui: &mut egui::Ui, dir: &Path) {
    ui.add_space(18.);
    ui.heading("Connect an agent via MCP");
    ui.label("Copy a command for your shell or merge the JSON into a private project config. Nothing is installed automatically.");
    ui.weak("Grants the selected client access to every brief, report, image and profile here. Codex registration applies to your user account. Never commit this machine’s paths.");
    let id = ui.scope_id().with("mcp-write");
    let mut permission = ui
        .data(|d| d.get_temp::<Permission>(id))
        .unwrap_or_default();
    ui.horizontal_wrapped(|ui| {
        ui.radio_value(&mut permission, Permission::Read, "Read only");
        ui.radio_value(
            &mut permission,
            Permission::Report,
            "Read and submit reports",
        );
        ui.radio_value(
            &mut permission,
            Permission::Write,
            "Edit and submit reports",
        );
    });
    ui.data_mut(|d| d.insert_temp(id, permission));
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Ok(root) = dir.canonicalize() else { return };
    let (Some(exe), Some(root)) = (exe.to_str(), root.to_str()) else {
        return;
    };
    for (label, config) in snippets(exe, root, permission) {
        ui.horizontal(|ui| {
            if ui.button(format!("Copy {label}")).clicked() {
                ui.ctx().copy_text(config.clone());
            }
            ui.collapsing(format!("Preview {label}"), |ui| {
                ui.monospace(&config);
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snippets_quote_paths_and_never_escalate() {
        let exe = "/test user's apps/ShipDeck";
        let root = "/project/$private";
        for (access, flag) in [
            (Permission::Read, None),
            (Permission::Report, Some("--reports")),
            (Permission::Write, Some("--write")),
        ] {
            let items = snippets(exe, root, access);
            for (_, text) in &items {
                assert!(!text.contains("--local") && !text.contains("--allow-delete"));
                assert_eq!(text.contains("--write"), flag == Some("--write"));
                assert_eq!(text.contains("--reports"), flag == Some("--reports"));
            }
            #[cfg(unix)]
            assert!(items[0].1.contains("'\\''"));
            for (_, text) in &items[2..] {
                let config: serde_json::Value = serde_json::from_str(text).unwrap();
                let item = &config["mcpServers"]["shipdeck"];
                assert_eq!(item["command"], exe);
                assert_eq!(item["args"][2], root);
                assert_eq!(item["args"][3].as_str(), flag);
            }
        }
    }
}
