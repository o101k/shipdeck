//! Insert only the new server. Never reserialize unrelated settings or secrets.
use super::{Agent, Launch};
use serde::de::IgnoredAny;
use serde_json::{Deserializer, Value};
use std::{
    fs,
    io::{ErrorKind, Write},
    path::Path,
};

const INVALID: &str = "Can't safely merge this config. Check its syntax or use manual setup.";
const CONFLICT: &str =
    "A different shipdeck entry exists. Review it in your client before changing access.";
const IO: &str = "Can't access this project config. Check folder permissions.";
const CHANGED: &str = "Config changed during setup. Check it again.";
const MATCH: &str =
    "Configured · command and access match. Restart the agent and ask for ShipDeck overview.";

// After full syntax validation, locate a member without reserializing
// credentials, large numbers or escaped strings. Let serde consume each
// key and value, including nested objects and strings containing braces.
fn member<'a>(object: &'a str, name: &str) -> Result<Option<&'a str>, &'static str> {
    let mut rest = object
        .trim_start()
        .strip_prefix('{')
        .ok_or(INVALID)?
        .trim_start();
    let mut found = None;
    while !rest.starts_with('}') {
        let mut key = Deserializer::from_str(rest).into_iter::<String>();
        let field = key.next().ok_or(INVALID)?.map_err(|_| INVALID)?;
        rest = rest[key.byte_offset()..]
            .trim_start()
            .strip_prefix(':')
            .ok_or(INVALID)?
            .trim_start();
        let mut value = Deserializer::from_str(rest).into_iter::<IgnoredAny>();
        value.next().ok_or(INVALID)?.map_err(|_| INVALID)?;
        let (raw, tail) = rest.split_at(value.byte_offset());
        if field == name && found.replace(raw).is_some() {
            return Err(INVALID);
        }
        rest = tail.trim_start();
        if let Some(next) = rest.strip_prefix(',') {
            rest = next.trim_start();
        }
    }
    Ok(found)
}

fn json_merge(source: &str, entry: &Value) -> Result<Option<String>, &'static str> {
    serde_json::from_str::<Value>(source).map_err(|_| INVALID)?;
    let (target, item) = if let Some(servers) = member(source, "mcpServers")? {
        if let Some(old) = member(servers, "shipdeck")? {
            return if serde_json::from_str::<Value>(old).is_ok_and(|value| value == *entry) {
                Ok(None)
            } else {
                Err(CONFLICT)
            };
        }
        (servers, format!(r#""shipdeck": {entry}"#))
    } else {
        (
            source.trim_start(),
            format!(r#""mcpServers": {{"shipdeck": {entry}}}"#),
        )
    };
    let empty = target[1..].trim_start().starts_with('}');
    let at = source.substr_range(target).ok_or(INVALID)?.start + 1;
    let mut merged = source.to_owned();
    merged.insert_str(
        at,
        &format!("\n    {item}{}", if empty { "\n" } else { "," }),
    );
    Ok(Some(merged))
}

fn toml_merge(source: &str, launch: &Launch) -> Result<Option<String>, &'static str> {
    let doc = source.parse::<toml::Table>().map_err(|_| INVALID)?;
    let server = toml::Value::try_from(launch).map_err(|_| INVALID)?;
    if let Some(servers) = doc.get("mcp_servers")
        && let Some(old) = servers.as_table().ok_or(INVALID)?.get("shipdeck")
    {
        return if old == &server {
            Ok(None)
        } else {
            Err(CONFLICT)
        };
    }
    Ok(Some(format!(
        "{source}\n[mcp_servers.shipdeck]\n{}",
        toml::to_string(launch).map_err(|_| INVALID)?
    )))
}

fn exists_checked(path: &Path, directory: bool) -> Result<bool, &'static str> {
    match path.symlink_metadata() {
        Ok(meta)
            if (directory && meta.is_dir())
                || (!directory && meta.is_file() && meta.len() <= 4 * 1024 * 1024) =>
        {
            Ok(true)
        }
        Ok(_) => Err("Choose a regular project folder and config file (no links, maximum 4 MiB)."),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(_) => Err(IO),
    }
}

fn snapshot(path: &Path) -> Result<Option<String>, &'static str> {
    if exists_checked(path.parent().ok_or(IO)?, true)? && exists_checked(path, false)? {
        fs::read_to_string(path).map(Some).map_err(|_| IO)
    } else {
        Ok(None)
    }
}

fn commit(path: &Path, original: Option<&str>, content: &str) -> Result<(), &'static str> {
    let dir = path.parent().ok_or(IO)?;
    if !exists_checked(dir, true)? {
        fs::create_dir(dir).map_err(|_| IO)?;
    }
    let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|_| IO)?;
    temp.write_all(content.as_bytes()).map_err(|_| IO)?;
    temp.as_file().sync_all().map_err(|_| IO)?;
    if snapshot(path)?.as_deref() != original {
        return Err(CHANGED);
    }
    if original.is_some() {
        if path.metadata().map_err(|_| IO)?.permissions().readonly() {
            return Err(IO);
        }
        temp.persist(path).map_err(|_| IO)?;
    } else {
        temp.persist_noclobber(path).map_err(|_| CHANGED)?;
    }
    Ok(())
}

pub(super) fn configure(
    project: &Path,
    agent: Agent,
    launch: &Launch,
    install: bool,
) -> Result<&'static str, &'static str> {
    let path = project.join(agent.file().ok_or(INVALID)?);
    let original = snapshot(&path)?;
    let merge = |source: &str| {
        if agent == Agent::Codex {
            toml_merge(source, launch)
        } else {
            json_merge(source, &launch.entry(agent))
        }
    };
    let empty = if agent == Agent::Codex { "" } else { "{}\n" };
    let Some(content) = merge(original.as_deref().unwrap_or(empty))? else {
        return Ok(MATCH);
    };
    // Validate the resulting document before any disk mutation (including
    // TOML inline tables which cannot be extended by appending a section).
    if merge(&content)?.is_some() {
        return Err(INVALID);
    }
    if !install {
        return Ok("No shipdeck entry in this project config.");
    }
    commit(&path, original.as_deref(), &content)?;
    Ok(MATCH)
}

#[cfg(test)]
mod tests {
    use super::super::Permission;
    use super::*;

    #[test]
    fn project_installs_are_additive_idempotent_and_never_upgrade() {
        for agent in [Agent::Codex, Agent::Antigravity, Agent::Cursor] {
            let temp = tempfile::tempdir().unwrap();
            let dir = temp.path();
            let launch = Launch::new(
                "/a user's app/shipdeck",
                r"C:\data with spaces",
                Permission::Read,
            );
            let path = dir.join(agent.file().unwrap());
            configure(dir, agent, &launch, false).unwrap();
            assert!(!path.exists());
            fs::create_dir(path.parent().unwrap()).unwrap();
            let existing = if agent == Agent::Codex {
                "# keep me\n[mcp_servers.other]\ncommand = 'keep'\n[other]\ntoken='dummy'"
            } else {
                r#"{ "value":12345678901234567890, "mcpServers":{"other":{"env":{"key":"dummy"}}} }"#
            };
            fs::write(&path, existing).unwrap();
            assert_eq!(configure(dir, agent, &launch, true), Ok(MATCH));
            let result = fs::read_to_string(&path).unwrap();
            if agent == Agent::Codex {
                assert!(result.starts_with(existing));
            } else {
                assert!(result.contains(r#""other":{"env":{"key":"dummy"}}"#));
                assert!(result.contains("12345678901234567890"));
            }
            assert_eq!(configure(dir, agent, &launch, true), Ok(MATCH));
            let changed = Launch::new(&launch.command, &launch.args[2], Permission::Write);
            assert_eq!(configure(dir, agent, &changed, true), Err(CONFLICT));
            assert_eq!(fs::read_to_string(path).unwrap(), result);
        }
    }

    #[test]
    fn json_insertion_finds_only_the_top_level_server_map() {
        let source = r#" { "nested": {"mcpServers":{"shipdeck":42}}, "text":"}\\\"{", "mcp\u0053ervers" : { } }"#;
        let entry = serde_json::json!({"command":"exe","args":["mcp"]});
        let merged = json_merge(source, &entry).unwrap().unwrap();
        let result: Value = serde_json::from_str(&merged).unwrap();
        assert_eq!(result["mcpServers"]["shipdeck"], entry);
        assert_eq!(result["nested"]["mcpServers"]["shipdeck"], 42);
        assert_eq!(json_merge(&merged, &entry), Ok(None));
    }

    #[test]
    fn invalid_and_concurrently_changed_files_survive() {
        let temp = tempfile::tempdir().unwrap();
        let launch = Launch::new("exe", "data", Permission::Report);
        for (agent, source) in [
            (Agent::Cursor, "{"),
            (Agent::Cursor, r#"{"mcpServers":null}"#),
            (Agent::Cursor, r#"{"mcpServers":{},"mcpServers":{}}"#),
            (Agent::Antigravity, r#"{"mcpServers":{"shipdeck":null}}"#),
            (Agent::Codex, "["),
            (Agent::Codex, "mcp_servers = {}"),
        ] {
            let path = temp.path().join(agent.file().unwrap());
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, source).unwrap();
            assert!(configure(temp.path(), agent, &launch, true).is_err());
            assert_eq!(commit(&path, Some("stale"), "replacement"), Err(CHANGED));
            assert_eq!(commit(&path, None, "replacement"), Err(CHANGED));
            assert_eq!(fs::read_to_string(&path).unwrap(), source);
            assert_eq!(path.parent().unwrap().read_dir().unwrap().count(), 1);
        }
    }

    #[cfg(unix)]
    #[test]
    fn linked_config_directory_is_never_followed() {
        let temp = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(other.path(), temp.path().join(".cursor")).unwrap();
        assert!(
            configure(
                temp.path(),
                Agent::Cursor,
                &Launch::new("exe", "data", Permission::Read),
                true
            )
            .is_err()
        );
        assert!(!other.path().join("mcp.json").exists());
    }
}
