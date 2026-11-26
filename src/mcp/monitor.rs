//! Background controller used by the desktop app: polls daemon health, tails the log, and runs
//! start / stop / restart commands on a worker thread so the UI never blocks.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::daemon::{self, McpPaths, ServerStatus, build_id};
use super::log::{clear, tail_lines};

const LOG_TAIL_LINES: usize = 500;
const POLL_INTERVAL: Duration = Duration::from_millis(1000);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpCommand {
    /// Start if stopped; restart if a daemon from another build / data dir is running.
    EnsureRunning,
    Start,
    Stop,
    Restart,
    ClearLogs,
}

#[derive(Debug, Clone, Default)]
pub struct McpSnapshot {
    /// `None` until the first probe completes.
    pub status: Option<ServerStatus>,
    pub log_lines: Vec<String>,
    /// Human-readable action currently in progress (e.g. "Restarting…").
    pub busy: Option<String>,
    pub last_error: Option<String>,
    pub last_message: Option<String>,
    pub log_path: PathBuf,
    pub data_dir: PathBuf,
    pub port: u16,
}

pub struct McpMonitor {
    tx: Sender<McpCommand>,
    snapshot: Arc<Mutex<McpSnapshot>>,
    port: Arc<AtomicU16>,
}

impl McpMonitor {
    /// Spawns the worker. `repaint` is invoked after every refresh so the UI can redraw.
    pub fn spawn(
        data_dir: PathBuf,
        exe: PathBuf,
        port: u16,
        repaint: impl Fn() + Send + 'static,
    ) -> Self {
        let paths = McpPaths::new(&data_dir.join("mcp"));
        let snapshot = Arc::new(Mutex::new(McpSnapshot {
            log_path: paths.log.clone(),
            data_dir: data_dir.clone(),
            port,
            ..Default::default()
        }));
        let port_cell = Arc::new(AtomicU16::new(port));
        let (tx, rx) = mpsc::channel::<McpCommand>();

        let snap = Arc::clone(&snapshot);
        let port_ref = Arc::clone(&port_cell);
        std::thread::Builder::new()
            .name("squaddeck-mcp-monitor".into())
            .spawn(move || {
                let mut last_refresh = Instant::now() - POLL_INTERVAL;
                loop {
                    let wait = POLL_INTERVAL.saturating_sub(last_refresh.elapsed());
                    match rx.recv_timeout(wait) {
                        Ok(cmd) => {
                            let port = port_ref.load(Ordering::Relaxed);
                            run_command(cmd, &snap, &paths, &data_dir, &exe, port, &repaint);
                        }
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                    let port = port_ref.load(Ordering::Relaxed);
                    let status = daemon::probe(&paths, port);
                    let lines = tail_lines(&paths.log, LOG_TAIL_LINES);
                    if let Ok(mut s) = snap.lock() {
                        s.status = Some(status);
                        s.log_lines = lines;
                        s.port = port;
                    }
                    last_refresh = Instant::now();
                    repaint();
                }
            })
            .expect("spawn MCP monitor thread");

        Self {
            tx,
            snapshot,
            port: port_cell,
        }
    }

    pub fn send(&self, cmd: McpCommand) {
        let _ = self.tx.send(cmd);
    }

    pub fn set_port(&self, port: u16) {
        self.port.store(port, Ordering::Relaxed);
    }

    pub fn snapshot(&self) -> McpSnapshot {
        self.snapshot.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Cheap status read for the sidebar indicator.
    pub fn status(&self) -> Option<ServerStatus> {
        self.snapshot.lock().ok().and_then(|s| s.status.clone())
    }

    pub fn is_busy(&self) -> bool {
        self.snapshot
            .lock()
            .map(|s| s.busy.is_some())
            .unwrap_or(false)
    }
}

fn run_command(
    cmd: McpCommand,
    snap: &Arc<Mutex<McpSnapshot>>,
    paths: &McpPaths,
    data_dir: &Path,
    exe: &Path,
    port: u16,
    repaint: &impl Fn(),
) {
    let label = match cmd {
        McpCommand::EnsureRunning | McpCommand::Start => "Starting…",
        McpCommand::Stop => "Stopping…",
        McpCommand::Restart => "Restarting…",
        McpCommand::ClearLogs => "Clearing logs…",
    };
    if let Ok(mut s) = snap.lock() {
        s.busy = Some(label.to_string());
        s.last_error = None;
    }
    repaint();

    let outcome: Result<Option<String>, String> = match cmd {
        McpCommand::Start => daemon::start(exe, data_dir, port)
            .map(|i| Some(format!("MCP server running on port {} (pid {})", i.port, i.pid))),
        McpCommand::Stop => daemon::stop(paths, port).map(|_| Some("MCP server stopped".into())),
        McpCommand::Restart => daemon::restart(exe, data_dir, port)
            .map(|i| Some(format!("MCP server restarted (pid {})", i.pid))),
        McpCommand::ClearLogs => clear(&paths.log).map(|_| None),
        McpCommand::EnsureRunning => match daemon::probe(paths, port) {
            ServerStatus::Running(info)
                if info.build_id == build_id()
                    && info.data_dir == data_dir.display().to_string()
                    && info.port == port =>
            {
                Ok(None)
            }
            ServerStatus::Running(_) => daemon::restart(exe, data_dir, port)
                .map(|i| Some(format!("Restarted MCP server with this build (pid {})", i.pid))),
            ServerStatus::Stopped => daemon::start(exe, data_dir, port)
                .map(|i| Some(format!("MCP server started in background (pid {})", i.pid))),
            ServerStatus::PortBusy(p) => Err(format!(
                "Port {p} is used by another program — change the MCP port."
            )),
        },
    };

    if let Ok(mut s) = snap.lock() {
        s.busy = None;
        match outcome {
            Ok(msg) => {
                if msg.is_some() {
                    s.last_message = msg;
                }
            }
            Err(e) => s.last_error = Some(e),
        }
    }
}
