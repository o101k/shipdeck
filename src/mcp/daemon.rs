//! Lifecycle management for the background MCP daemon (`squaddeck mcp serve`).
//!
//! The daemon is a detached child process, so it keeps running after the desktop app quits.
//! It records `<data_dir>/mcp/server.json` (pid, port, per-run control token) and logs to
//! `<data_dir>/mcp/server.log`. These helpers are blocking — call them off the UI thread.

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, UNIX_EPOCH};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::VERSION;
use crate::storage::toml_store::write_bytes_atomic;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpPaths {
    pub dir: PathBuf,
    pub state: PathBuf,
    pub log: PathBuf,
}

impl McpPaths {
    pub fn new(mcp_dir: &Path) -> Self {
        Self {
            dir: mcp_dir.to_path_buf(),
            state: mcp_dir.join("server.json"),
            log: mcp_dir.join("server.log"),
        }
    }
}

/// Written by the running daemon so other processes can find / stop it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerState {
    pub pid: u32,
    pub port: u16,
    pub version: String,
    pub build_id: String,
    pub started_at: DateTime<Utc>,
    pub control_token: String,
    pub data_dir: String,
    pub exe: String,
}

/// Identity info returned by `GET /health`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HealthInfo {
    pub version: String,
    pub build_id: String,
    pub pid: u32,
    pub port: u16,
    pub started_at: Option<DateTime<Utc>>,
    pub data_dir: String,
    pub requests_served: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerStatus {
    Running(HealthInfo),
    Stopped,
    /// Something that isn't SquadDeck is listening on the port.
    PortBusy(u16),
}

impl ServerStatus {
    pub fn is_running(&self) -> bool {
        matches!(self, Self::Running(_))
    }
}

/// Identifies this exact binary (version + executable mtime) so the app can restart a
/// daemon left over from an older build.
pub fn build_id() -> String {
    let mtime = std::env::current_exe()
        .ok()
        .and_then(|p| fs::metadata(p).ok())
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{VERSION}+{mtime}")
}

pub fn write_state(paths: &McpPaths, state: &ServerState) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(state).map_err(|e| e.to_string())?;
    write_bytes_atomic(&paths.state, &json)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&paths.state, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn read_state(paths: &McpPaths) -> Option<ServerState> {
    let raw = fs::read(&paths.state).ok()?;
    serde_json::from_slice(&raw).ok()
}

pub fn remove_state(paths: &McpPaths) {
    let _ = fs::remove_file(&paths.state);
}

/// Tiny blocking HTTP/1.1 client for talking to the local daemon.
pub fn http_request(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
    timeout: Duration,
) -> Result<(u16, String), String> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream =
        TcpStream::connect_timeout(&addr, timeout.min(Duration::from_millis(500)))
            .map_err(|e| e.to_string())?;
    stream.set_read_timeout(Some(timeout)).ok();
    stream.set_write_timeout(Some(timeout)).ok();
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    req.push_str(body);
    stream
        .write_all(req.as_bytes())
        .map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&raw).to_string();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((text.as_str(), ""));
    let status = head
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| "malformed HTTP response".to_string())?;
    Ok((status, body.to_string()))
}

/// Checks whether a SquadDeck MCP server answers on `port`.
pub fn probe_port(port: u16) -> ServerStatus {
    match http_request(port, "GET", "/health", &[], "", Duration::from_millis(800)) {
        Ok((200, body)) => {
            let Ok(v) = serde_json::from_str::<Value>(&body) else {
                return ServerStatus::PortBusy(port);
            };
            if v.get("name").and_then(Value::as_str) != Some(super::SERVER_NAME) {
                return ServerStatus::PortBusy(port);
            }
            let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            ServerStatus::Running(HealthInfo {
                version: s("version"),
                build_id: s("build_id"),
                pid: v.get("pid").and_then(Value::as_u64).unwrap_or(0) as u32,
                port: v.get("port").and_then(Value::as_u64).unwrap_or(port as u64) as u16,
                started_at: v
                    .get("started_at")
                    .and_then(Value::as_str)
                    .and_then(|t| t.parse().ok()),
                data_dir: s("data_dir"),
                requests_served: v.get("requests_served").and_then(Value::as_u64).unwrap_or(0),
            })
        }
        Ok(_) => ServerStatus::PortBusy(port),
        Err(_) => ServerStatus::Stopped,
    }
}

/// Probes the port recorded in the state file (if any), then `fallback_port`.
pub fn probe(paths: &McpPaths, fallback_port: u16) -> ServerStatus {
    if let Some(state) = read_state(paths)
        && state.port != fallback_port
        && let st @ ServerStatus::Running(_) = probe_port(state.port)
    {
        return st;
    }
    probe_port(fallback_port)
}

/// Spawns `exe mcp serve` as a detached background process and waits until it's healthy.
pub fn start(exe: &Path, data_dir: &Path, port: u16) -> Result<HealthInfo, String> {
    let paths = McpPaths::new(&data_dir.join("mcp"));
    match probe(&paths, port) {
        ServerStatus::Running(info) => return Ok(info),
        ServerStatus::PortBusy(p) => {
            return Err(format!(
                "Port {p} is already used by another program. Pick a different port."
            ));
        }
        ServerStatus::Stopped => {}
    }

    fs::create_dir_all(&paths.dir).map_err(|e| e.to_string())?;
    super::log::rotate_if_large(&paths.log);
    let log_out = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&paths.log)
        .map_err(|e| format!("Cannot open log {}: {e}", paths.log.display()))?;
    let log_err = log_out.try_clone().map_err(|e| e.to_string())?;

    let mut cmd = Command::new(exe);
    cmd.arg("mcp")
        .arg("serve")
        .arg("--port")
        .arg(port.to_string())
        .arg("--data-dir")
        .arg(data_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log_out))
        .stderr(Stdio::from(log_err));
    detach(&mut cmd);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to launch {}: {e}", exe.display()))?;
    let pid = child.id();
    // Reap the child when it eventually exits so it never lingers as a zombie while the app runs.
    std::thread::spawn(move || {
        let _ = child.wait();
    });

    let deadline = Instant::now() + Duration::from_secs(6);
    while Instant::now() < deadline {
        if let ServerStatus::Running(info) = probe_port(port) {
            return Ok(info);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(format!(
        "Server (pid {pid}) did not become healthy on port {port}; see the logs for details."
    ))
}

/// Stops the daemon: graceful `/control/shutdown` first, then OS-level kill as a fallback.
pub fn stop(paths: &McpPaths, fallback_port: u16) -> Result<(), String> {
    let info = match probe(paths, fallback_port) {
        ServerStatus::Running(info) => info,
        ServerStatus::Stopped => {
            remove_state(paths);
            return Ok(());
        }
        ServerStatus::PortBusy(p) => {
            return Err(format!("Port {p} is used by another program, not SquadDeck."));
        }
    };

    if let Some(state) = read_state(paths).filter(|s| s.pid == info.pid) {
        let _ = http_request(
            info.port,
            "POST",
            "/control/shutdown",
            &[("X-SquadDeck-Token", state.control_token.as_str())],
            "",
            Duration::from_secs(2),
        );
        if wait_until_stopped(info.port, Duration::from_secs(3)) {
            remove_state(paths);
            return Ok(());
        }
    }

    if info.pid != 0 {
        kill_pid(info.pid);
        if wait_until_stopped(info.port, Duration::from_secs(3)) {
            remove_state(paths);
            return Ok(());
        }
    }
    Err(format!(
        "Could not stop the MCP server (pid {}). Try ending it from your task manager.",
        info.pid
    ))
}

pub fn restart(exe: &Path, data_dir: &Path, port: u16) -> Result<HealthInfo, String> {
    let paths = McpPaths::new(&data_dir.join("mcp"));
    stop(&paths, port)?;
    start(exe, data_dir, port)
}

fn wait_until_stopped(port: u16, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if !probe_port(port).is_running() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

#[cfg(unix)]
fn detach(cmd: &mut Command) {
    use std::os::unix::process::CommandExt;
    // Own process group: Ctrl+C / terminal hang-ups aimed at the app don't reach the daemon.
    cmd.process_group(0);
}

#[cfg(windows)]
fn detach(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
}

#[cfg(not(any(unix, windows)))]
fn detach(_cmd: &mut Command) {}

fn kill_pid(pid: u32) {
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .arg("-TERM")
            .arg(pid.to_string())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}
