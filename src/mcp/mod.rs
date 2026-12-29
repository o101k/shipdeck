//! Local MCP entry point. No network transport, GUI bootstrap or updater.
macro_rules! patch {
    ($dest:expr,$source:expr,$($field:ident),+ $(,)?) => {
        $(if let Some(value)=$source.$field { $dest.$field=value; })+
    };
}

mod attachments;
mod catalog;
mod profiles;
mod protocol;
mod reports;
mod setup;
mod tasks;

use crate::storage::{StorageManager, env_data_dir};
pub(crate) use setup::render_setup;
use std::{io, path::PathBuf};

const USAGE: &str = "shipdeck mcp [--data-dir PATH] [--reports | --write [--allow-delete]] [--local]\nReads the selected ShipDeck workspace via stdio. --reports adds submission. --write enables edits and reports. --allow-delete also enables confirmed record deletion. --local permits saved checkout inspection and listening port numbers.";

#[derive(Default, Clone, Copy)]
struct Access {
    reports: bool,
    write: bool,
    delete: bool,
    local: bool,
}

pub fn run(args: &[String]) -> Result<(), &'static str> {
    let mut access = Access::default();
    let mut dir = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                eprintln!("{USAGE}");
                return Ok(());
            }
            "--data-dir" | "-d" if dir.is_none() => {
                let path = args
                    .next()
                    .filter(|s| !s.is_empty() && !s.starts_with('-'))
                    .ok_or(USAGE)?;
                dir = Some(PathBuf::from(path));
            }
            "--reports" => access.reports = true,
            "--write" => access.write = true,
            "--allow-delete" => access.delete = true,
            "--local" => access.local = true,
            _ => return Err(USAGE),
        }
    }
    if access.delete && !access.write {
        return Err(USAGE);
    }
    let storage = StorageManager::resolve_default_with_migration(
        dir,
        env_data_dir(),
        cfg!(debug_assertions),
        false,
    )
    .map_err(|_| "ShipDeck workspace unavailable")?;
    protocol::serve(&storage, access, io::stdin().lock(), io::stdout().lock())
        .map_err(|_| "MCP stdio closed")
}
