//! Minimal MCP "Streamable HTTP" transport on top of `std::net` (no async runtime).
//!
//! - `POST /mcp`   JSON-RPC request(s) -> `application/json` response (or `202` for notifications).
//! - `GET  /mcp`   `405` (we don't open server-initiated SSE streams; allowed by the spec).
//! - `GET  /health` liveness + identity info used by the app / CLI.
//! - `POST /control/shutdown` graceful stop, requires the per-run control token.
//!
//! Binds to `127.0.0.1` only and validates `Host` / `Origin` to block DNS-rebinding attacks.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use chrono::Utc;
use serde_json::{Value, json};

use super::daemon::{McpPaths, ServerState, build_id, remove_state, write_state};
use super::log::{ServerLog, rotate_if_large};
use super::protocol::McpServer;
use super::{VERSION, endpoint_url};
use crate::storage::StorageManager;

const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;

pub struct HttpServer {
    listener: TcpListener,
    port: u16,
    server: Arc<McpServer>,
    state: ServerState,
    paths: Option<McpPaths>,
}

impl HttpServer {
    /// Binds `127.0.0.1:port` (use `0` for an ephemeral port in tests).
    ///
    /// When `write_state_file` is true the server records its pid/port/control token in
    /// `<data_dir>/mcp/server.json` so the app and CLI can find and stop it.
    pub fn bind(
        storage: StorageManager,
        port: u16,
        log: Arc<ServerLog>,
        write_state_file: bool,
    ) -> Result<Self, String> {
        let listener = TcpListener::bind(("127.0.0.1", port))
            .map_err(|e| format!("Could not listen on 127.0.0.1:{port}: {e}"))?;
        let port = listener.local_addr().map(|a| a.port()).unwrap_or(port);
        let paths = McpPaths::new(&storage.mcp_dir());
        let state = ServerState {
            pid: std::process::id(),
            port,
            version: VERSION.to_string(),
            build_id: build_id(),
            started_at: Utc::now(),
            control_token: uuid::Uuid::new_v4().to_string(),
            data_dir: storage.root_dir().display().to_string(),
            exe: std::env::current_exe()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
        };
        if write_state_file {
            write_state(&paths, &state)?;
        }
        Ok(Self {
            listener,
            port,
            server: Arc::new(McpServer::new(storage, log)),
            state,
            paths: write_state_file.then_some(paths),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn control_token(&self) -> &str {
        &self.state.control_token
    }

    /// Accept loop; runs until the process exits (or a shutdown request is received).
    pub fn run(self) {
        let log = Arc::clone(&self.server.log);
        log.info(format!(
            "SquadDeck MCP server v{VERSION} listening on {} (pid {}, data dir {})",
            endpoint_url(self.port),
            self.state.pid,
            self.state.data_dir
        ));
        let shared = Arc::new(Shared {
            server: Arc::clone(&self.server),
            state: self.state.clone(),
            paths: self.paths.clone(),
        });
        for stream in self.listener.incoming() {
            match stream {
                Ok(stream) => {
                    let shared = Arc::clone(&shared);
                    std::thread::spawn(move || {
                        if let Err(e) = handle_connection(stream, &shared) {
                            shared.server.log.warn(format!("Connection error: {e}"));
                        }
                    });
                }
                Err(e) => log.warn(format!("Accept failed: {e}")),
            }
        }
    }
}

struct Shared {
    server: Arc<McpServer>,
    state: ServerState,
    paths: Option<McpPaths>,
}

/// Entry point for `squaddeck mcp serve`: binds, writes the state file, and serves forever.
pub fn serve_forever(data_dir: PathBuf, port: u16) -> Result<(), String> {
    let storage = StorageManager::with_root(data_dir);
    let paths = McpPaths::new(&storage.mcp_dir());
    rotate_if_large(&paths.log);
    let log = Arc::new(ServerLog::open(&paths.log, "", false));
    let server = match HttpServer::bind(storage, port, Arc::clone(&log), true) {
        Ok(s) => s,
        Err(e) => {
            log.error(&e);
            return Err(e);
        }
    };
    server.run();
    Ok(())
}

struct Request {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn read_request(stream: &mut TcpStream) -> Result<Option<Request>, String> {
    let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
    let mut request_line = String::new();
    if reader
        .read_line(&mut request_line)
        .map_err(|e| e.to_string())?
        == 0
    {
        return Ok(None);
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_ascii_uppercase();
    let target = parts.next().unwrap_or("/").to_string();
    let path = target.split('?').next().unwrap_or("/").to_string();

    let mut headers = HashMap::new();
    let mut header_bytes = request_line.len();
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).map_err(|e| e.to_string())?;
        header_bytes += n;
        if header_bytes > MAX_HEADER_BYTES {
            return Err("headers too large".to_string());
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if n == 0 || trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let chunked = headers
        .get("transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));
    let body = if chunked {
        read_chunked(&mut reader)?
    } else {
        let len: usize = headers
            .get("content-length")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        if len > MAX_BODY_BYTES {
            return Err("body too large".to_string());
        }
        let mut body = vec![0u8; len];
        reader.read_exact(&mut body).map_err(|e| e.to_string())?;
        body
    };

    Ok(Some(Request {
        method,
        path,
        headers,
        body,
    }))
}

fn read_chunked(reader: &mut impl BufRead) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    loop {
        let mut size_line = String::new();
        reader.read_line(&mut size_line).map_err(|e| e.to_string())?;
        let size_hex = size_line.trim().split(';').next().unwrap_or("0");
        let size = usize::from_str_radix(size_hex, 16).map_err(|_| "bad chunk size")?;
        if size == 0 {
            // Consume optional trailers up to the blank line.
            loop {
                let mut l = String::new();
                if reader.read_line(&mut l).map_err(|e| e.to_string())? == 0
                    || l.trim().is_empty()
                {
                    break;
                }
            }
            return Ok(body);
        }
        if body.len() + size > MAX_BODY_BYTES {
            return Err("body too large".to_string());
        }
        let start = body.len();
        body.resize(start + size, 0);
        reader
            .read_exact(&mut body[start..])
            .map_err(|e| e.to_string())?;
        let mut crlf = [0u8; 2];
        reader.read_exact(&mut crlf).map_err(|e| e.to_string())?;
    }
}

fn write_response(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    content_type: Option<&str>,
    body: &[u8],
    extra_headers: &[(&str, &str)],
) -> std::io::Result<()> {
    let mut head = format!("HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n", body.len());
    if let Some(ct) = content_type {
        head.push_str(&format!("Content-Type: {ct}\r\n"));
    }
    for (k, v) in extra_headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

fn write_json(stream: &mut TcpStream, status: u16, reason: &str, v: &Value) -> std::io::Result<()> {
    let body = serde_json::to_vec(v).unwrap_or_default();
    write_response(stream, status, reason, Some("application/json"), &body, &[])
}

fn is_local_host(host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    let bare = if let Some(rest) = h.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        h.split(':').next().unwrap_or("")
    };
    matches!(bare, "127.0.0.1" | "localhost" | "::1")
}

/// Rejects browser requests from non-local origins (DNS-rebinding protection, per MCP spec).
fn origin_allowed(headers: &HashMap<String, String>) -> bool {
    if let Some(host) = headers.get("host")
        && !is_local_host(host)
    {
        return false;
    }
    match headers.get("origin") {
        None => true,
        Some(origin) => {
            let o = origin.trim().to_ascii_lowercase();
            if o == "null" {
                return true;
            }
            match o.split_once("://") {
                Some((scheme, rest)) if scheme == "http" || scheme == "https" => {
                    is_local_host(rest.split('/').next().unwrap_or(""))
                }
                // Non-web schemes (vscode-webview://, app://, ...) are local apps.
                _ => true,
            }
        }
    }
}

fn handle_connection(mut stream: TcpStream, shared: &Shared) -> Result<(), String> {
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .map_err(|e| e.to_string())?;
    let Some(req) = read_request(&mut stream)? else {
        return Ok(());
    };
    let log = &shared.server.log;

    if !origin_allowed(&req.headers) {
        log.warn(format!(
            "Rejected {} {} from origin {:?} / host {:?}",
            req.method,
            req.path,
            req.headers.get("origin"),
            req.headers.get("host")
        ));
        let _ = write_json(&mut stream, 403, "Forbidden", &json!({ "error": "forbidden origin" }));
        return Ok(());
    }

    let res = match (req.method.as_str(), req.path.as_str()) {
        ("POST", "/mcp") | ("POST", "/mcp/") | ("POST", "/") => {
            let body = String::from_utf8_lossy(&req.body);
            match shared.server.handle_text(&body) {
                Some(resp) => write_json(&mut stream, 200, "OK", &resp),
                None => write_response(&mut stream, 202, "Accepted", None, b"", &[]),
            }
        }
        ("GET", "/mcp") | ("GET", "/mcp/") | ("DELETE", "/mcp") | ("DELETE", "/mcp/") => {
            write_response(
                &mut stream,
                405,
                "Method Not Allowed",
                None,
                b"",
                &[("Allow", "POST")],
            )
        }
        ("GET", "/health") | ("GET", "/") => write_json(
            &mut stream,
            200,
            "OK",
            &json!({
                "name": super::SERVER_NAME,
                "version": shared.state.version,
                "build_id": shared.state.build_id,
                "pid": shared.state.pid,
                "port": shared.state.port,
                "started_at": shared.state.started_at,
                "data_dir": shared.state.data_dir,
                "requests_served": shared.server.requests_served.load(Ordering::Relaxed),
            }),
        ),
        ("POST", "/control/shutdown") => {
            let token = req
                .headers
                .get("x-squaddeck-token")
                .map(String::as_str)
                .unwrap_or("");
            if token != shared.state.control_token {
                log.warn("Rejected shutdown request with invalid control token");
                write_json(&mut stream, 401, "Unauthorized", &json!({ "error": "bad token" }))
            } else {
                log.info("Shutdown requested from SquadDeck — stopping server");
                let r = write_json(&mut stream, 200, "OK", &json!({ "ok": true }));
                let _ = stream.shutdown(Shutdown::Both);
                if let Some(paths) = &shared.paths {
                    remove_state(paths);
                }
                std::thread::spawn(|| {
                    std::thread::sleep(Duration::from_millis(50));
                    std::process::exit(0);
                });
                r
            }
        }
        _ => write_json(&mut stream, 404, "Not Found", &json!({ "error": "not found" })),
    };
    res.map_err(|e| e.to_string())
}
