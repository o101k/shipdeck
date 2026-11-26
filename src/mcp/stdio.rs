//! stdio transport: newline-delimited JSON-RPC on stdin/stdout (`squaddeck mcp stdio`).
//!
//! stdout carries protocol messages only; all diagnostics go to the shared server log.

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::Arc;

use super::daemon::McpPaths;
use super::log::ServerLog;
use super::protocol::McpServer;
use super::VERSION;
use crate::storage::StorageManager;

pub fn run_stdio(data_dir: PathBuf) -> Result<(), String> {
    let storage = StorageManager::with_root(data_dir);
    let paths = McpPaths::new(&storage.mcp_dir());
    let log = Arc::new(ServerLog::open(
        &paths.log,
        &format!("[stdio {}]", std::process::id()),
        false,
    ));
    log.info(format!("stdio session started (v{VERSION})"));
    let server = McpServer::new(storage, Arc::clone(&log));

    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(resp) = server.handle_text(&line) {
            let mut out = serde_json::to_string(&resp).map_err(|e| e.to_string())?;
            out.push('\n');
            stdout
                .write_all(out.as_bytes())
                .and_then(|_| stdout.flush())
                .map_err(|e| e.to_string())?;
        }
    }
    log.info("stdio session ended");
    Ok(())
}
