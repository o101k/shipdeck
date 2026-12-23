use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
#[cfg(unix)]
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
#[cfg(any(unix, windows))]
use std::process::{Command, Stdio};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListeningPort {
    pub port: u16,
    pub pid: u32,
    pub process_name: String,
    pub address: String,
    pub cwd: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspacePortHint {
    pub label: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KillPortOutcome {
    pub port: u16,
    pub killed_pids: Vec<u32>,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KillPortError {
    InvalidPort(String),
    NoProcessFound(u16),
    CommandFailed(String),
}

impl fmt::Display for KillPortError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPort(msg) | Self::CommandFailed(msg) => f.write_str(msg),
            Self::NoProcessFound(port) => {
                write!(f, "No listening process found on port {port}.")
            }
        }
    }
}

/// Parses a user-supplied TCP port string (accepts optional leading `:`, e.g. `3000` or `:3000`).
pub fn parse_port(input: &str) -> Result<u16, String> {
    let trimmed = input.trim();
    let cleaned = trimmed.strip_prefix(':').unwrap_or(trimmed).trim();
    if cleaned.is_empty() {
        return Err("Enter a port number between 1 and 65535.".to_string());
    }
    match cleaned.parse::<u16>() {
        Ok(port) if port >= 1 => Ok(port),
        _ => Err("Enter a valid port number between 1 and 65535.".to_string()),
    }
}

/// Finds and terminates process(es) currently listening on the given local TCP port.
pub fn kill_port(port: u16) -> Result<KillPortOutcome, KillPortError> {
    kill_listener(port, None)
}

/// A row action is limited to the displayed PID, even if the scan is stale
/// or several processes share the same port.
pub(crate) fn kill_listener(
    port: u16,
    expected_pid: Option<u32>,
) -> Result<KillPortOutcome, KillPortError> {
    if port == 0 {
        return Err(KillPortError::InvalidPort(
            "Enter a valid port number between 1 and 65535.".to_string(),
        ));
    }

    let pids = find_listening_pids(port)?;
    let target_pids = select_listener_pids(port, pids, expected_pid)?;

    let mut killed = Vec::new();
    let mut errors = Vec::new();
    for pid in target_pids {
        match terminate_pid(pid) {
            Ok(()) => killed.push(pid),
            Err(err) => errors.push(format!("PID {pid}: {err}")),
        }
    }

    if killed.is_empty() {
        return Err(KillPortError::CommandFailed(format!(
            "Failed to kill process on port {port}: {}",
            errors.join("; ")
        )));
    }

    let pid_list = killed
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    let mut message = if killed.len() == 1 {
        format!("Killed process on port {port} (PID {pid_list}).")
    } else {
        format!(
            "Killed {} processes on port {port} (PIDs {pid_list}).",
            killed.len()
        )
    };
    if !errors.is_empty() {
        message.push_str(&format!(" Some PIDs failed: {}", errors.join("; ")));
    }

    Ok(KillPortOutcome {
        port,
        killed_pids: killed,
        message,
    })
}

fn select_listener_pids(
    port: u16,
    mut pids: Vec<u32>,
    expected_pid: Option<u32>,
) -> Result<Vec<u32>, KillPortError> {
    let self_pid = std::process::id();
    pids.retain(|&pid| pid != 0 && pid != self_pid && expected_pid.is_none_or(|id| pid == id));
    if !pids.is_empty() {
        Ok(pids)
    } else if let Some(pid) = expected_pid {
        Err(KillPortError::CommandFailed(format!(
            "Cannot stop PID {pid} on port {port}. Refresh the listener list."
        )))
    } else {
        Err(KillPortError::NoProcessFound(port))
    }
}

/// Parses newline/whitespace-separated PIDs emitted by `lsof -nP -t -iTCP:<port> -sTCP:LISTEN`.
pub fn parse_lsof_pids(stdout: &str) -> Vec<u32> {
    let mut pids = BTreeSet::new();
    for token in stdout.split_whitespace() {
        if let Ok(pid) = token.trim().parse::<u32>()
            && pid > 0
        {
            pids.insert(pid);
        }
    }
    pids.into_iter().collect()
}

/// Parses PIDs from Linux `ss -tlnp` output (looks for `pid=<num>` tokens).
pub fn parse_ss_pids(stdout: &str) -> Vec<u32> {
    let mut pids = BTreeSet::new();
    let mut rest = stdout;
    while let Some(idx) = rest.find("pid=") {
        let after = &rest[idx + 4..];
        let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(pid) = digits.parse::<u32>()
            && pid > 0
        {
            pids.insert(pid);
        }
        rest = after;
    }
    pids.into_iter().collect()
}

/// Parses PIDs from `fuser <port>/tcp` output (handles optional `<port>/tcp:` header and trailing letters).
pub fn parse_fuser_pids(stdout: &str) -> Vec<u32> {
    let mut pids = BTreeSet::new();
    let body = stdout
        .split_once(':')
        .map(|(_, right)| right)
        .unwrap_or(stdout);
    for token in body.split_whitespace() {
        let digits: String = token
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if let Ok(pid) = digits.parse::<u32>()
            && pid > 0
        {
            pids.insert(pid);
        }
    }
    pids.into_iter().collect()
}

/// Parses PIDs listening on `port` from Windows `netstat -ano -p tcp` output.
pub fn parse_netstat_pids(stdout: &str, port: u16) -> Vec<u32> {
    let mut pids = BTreeSet::new();
    let port_suffix = format!(":{port}");
    for line in stdout.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 5 {
            continue;
        }
        if !cols[0].eq_ignore_ascii_case("TCP") {
            continue;
        }
        let local_addr = cols[1];
        let state = cols[3];
        if !state.eq_ignore_ascii_case("LISTENING") {
            continue;
        }
        if !local_addr.ends_with(&port_suffix) {
            continue;
        }
        if let Ok(pid) = cols[4].parse::<u32>()
            && pid > 0
        {
            pids.insert(pid);
        }
    }
    pids.into_iter().collect()
}

#[cfg(unix)]
fn find_listening_pids(port: u16) -> Result<Vec<u32>, KillPortError> {
    // 1. Primary: `lsof` (standard on macOS and common on Linux)
    let lsof_arg = format!("-iTCP:{port}");
    match Command::new("lsof")
        .args(["-nP", "-t", &lsof_arg, "-sTCP:LISTEN"])
        .output()
    {
        Ok(output) => {
            let stdout = String::from_utf8_lossy(&output.stdout);
            let pids = parse_lsof_pids(&stdout);
            if !pids.is_empty() {
                return Ok(pids);
            }
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            if output.status.success() || stderr.is_empty() {
                return Ok(Vec::new());
            }
            return Err(KillPortError::CommandFailed(format!("lsof failed: {stderr}")));
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => {
            return Err(KillPortError::CommandFailed(format!(
                "Failed to run lsof: {err}"
            )));
        }
    }

    // 2. Fallback on Linux: `ss -tlnp sport = :<port>`
    let sport_expr = format!("sport = :{port}");
    match Command::new("ss")
        .args(["-tlnp", &sport_expr])
        .output()
    {
        Ok(output) if output.status.success() => {
            let stdout = String::from_utf8_lossy(&output.stdout);
            return Ok(parse_ss_pids(&stdout));
        }
        Ok(_) => {}
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => {
            return Err(KillPortError::CommandFailed(format!(
                "Failed to run ss: {err}"
            )));
        }
    }

    // 3. Fallback: `fuser <port>/tcp`
    let fuser_arg = format!("{port}/tcp");
    match Command::new("fuser").arg(&fuser_arg).output() {
        Ok(output) => {
            let stdout = String::from_utf8_lossy(&output.stdout);
            Ok(parse_fuser_pids(&stdout))
        }
        Err(err) if err.kind() == ErrorKind::NotFound => Err(KillPortError::CommandFailed(
            "Could not inspect ports: neither `lsof`, `ss`, nor `fuser` is installed.".to_string(),
        )),
        Err(err) => Err(KillPortError::CommandFailed(format!(
            "Failed to run fuser: {err}"
        ))),
    }
}

#[cfg(unix)]
fn terminate_pid(pid: u32) -> Result<(), String> {
    let pid_str = pid.to_string();
    let term = Command::new("kill")
        .args(["-TERM", &pid_str])
        .output()
        .map_err(|e| format!("failed to run kill: {e}"))?;

    if !term.status.success() {
        let stderr = String::from_utf8_lossy(&term.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "permission denied or process no longer running".to_string()
        } else {
            stderr
        });
    }

    // Give the process a brief grace window, then force-kill if it is still alive.
    std::thread::sleep(std::time::Duration::from_millis(120));
    let still_alive = Command::new("kill")
        .args(["-0", &pid_str])
        .output()
        .is_ok_and(|o| o.status.success());

    if still_alive {
        let force = Command::new("kill")
            .args(["-KILL", &pid_str])
            .output()
            .map_err(|e| format!("failed to run kill -KILL: {e}"))?;
        if !force.status.success() {
            let stderr = String::from_utf8_lossy(&force.stderr).trim().to_string();
            if !stderr.is_empty() {
                return Err(stderr);
            }
        }
    }

    Ok(())
}

#[cfg(windows)]
fn find_listening_pids(port: u16) -> Result<Vec<u32>, KillPortError> {
    let output = Command::new("netstat")
        .args(["-ano", "-p", "tcp"])
        .output()
        .map_err(|e| KillPortError::CommandFailed(format!("Failed to run netstat: {e}")))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(KillPortError::CommandFailed(format!(
            "netstat failed: {stderr}"
        )));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(parse_netstat_pids(&stdout, port))
}

#[cfg(windows)]
fn terminate_pid(pid: u32) -> Result<(), String> {
    let pid_str = pid.to_string();
    let output = Command::new("taskkill")
        .args(["/PID", &pid_str, "/F"])
        .output()
        .map_err(|e| format!("failed to run taskkill: {e}"))?;

    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let detail = if !stderr.is_empty() { stderr } else { stdout };
        Err(if detail.is_empty() {
            "taskkill exited with an error".to_string()
        } else {
            detail
        })
    }
}

#[cfg(not(any(unix, windows)))]
fn find_listening_pids(_port: u16) -> Result<Vec<u32>, KillPortError> {
    Err(KillPortError::CommandFailed(
        "Killing local ports is not supported on this operating system.".to_string(),
    ))
}

#[cfg(not(any(unix, windows)))]
fn terminate_pid(_pid: u32) -> Result<(), String> {
    Err("Not supported on this operating system.".to_string())
}

fn split_host_port(endpoint: &str) -> Option<(String, u16)> {
    let (host, port_str) = endpoint.rsplit_once(':')?;
    if host.is_empty() {
        return None;
    }
    let port = port_str.parse::<u16>().ok()?;
    if port == 0 {
        return None;
    }
    Some((host.to_string(), port))
}

fn normalize_listening_ports(mut ports: Vec<ListeningPort>) -> Vec<ListeningPort> {
    ports.sort_by(|a, b| {
        a.port
            .cmp(&b.port)
            .then_with(|| a.pid.cmp(&b.pid))
            .then_with(|| a.process_name.is_empty().cmp(&b.process_name.is_empty()))
    });
    ports.dedup_by(|a, b| a.port == b.port && a.pid == b.pid);
    ports
}

/// Parses listening TCP sockets from `lsof -nP -iTCP -sTCP:LISTEN` output.
pub fn parse_lsof_listening_ports(stdout: &str) -> Vec<ListeningPort> {
    let mut ports = Vec::new();
    for line in stdout.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 8 || cols[0].eq_ignore_ascii_case("COMMAND") {
            continue;
        }
        if cols.last() != Some(&"(LISTEN)") {
            continue;
        }
        let Ok(pid) = cols[1].parse::<u32>() else {
            continue;
        };
        if pid == 0 {
            continue;
        }
        let name_col = cols[cols.len() - 2];
        let Some((address, port)) = split_host_port(name_col) else {
            continue;
        };
        let process_name = cols[0].replace("\\x20", " ");
        ports.push(ListeningPort {
            port,
            pid,
            process_name,
            address,
            cwd: None,
        });
    }
    normalize_listening_ports(ports)
}

/// Parses listening TCP sockets from Linux `ss -tlnp` output.
pub fn parse_ss_listening_ports(stdout: &str) -> Vec<ListeningPort> {
    let mut ports = Vec::new();
    for line in stdout.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        let local_idx = if cols.first().is_some_and(|c| c.eq_ignore_ascii_case("LISTEN")) {
            3
        } else if cols.get(1).is_some_and(|c| c.eq_ignore_ascii_case("LISTEN")) {
            4
        } else {
            continue;
        };
        let Some(local_addr) = cols.get(local_idx) else {
            continue;
        };
        let Some((address, port)) = split_host_port(local_addr) else {
            continue;
        };

        let Some(users_pos) = line.find("users:") else {
            continue;
        };
        let mut rest = &line[users_pos + 6..];
        while let Some(idx) = rest.find("pid=") {
            let prefix = &rest[..idx];
            let process_name = prefix
                .trim_end()
                .strip_suffix(',')
                .and_then(|s| s.trim_end().strip_suffix('"'))
                .and_then(|s| s.rfind('"').map(|start| s[start + 1..].to_string()))
                .unwrap_or_default();

            let after = &rest[idx + 4..];
            let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(pid) = digits.parse::<u32>()
                && pid > 0
            {
                ports.push(ListeningPort {
                    port,
                    pid,
                    process_name,
                    address: address.clone(),
                    cwd: None,
                });
            }
            rest = &after[digits.len()..];
        }
    }
    normalize_listening_ports(ports)
}

/// Parses listening TCP sockets from Windows `netstat -ano -p tcp` output.
pub fn parse_netstat_listening_ports(stdout: &str) -> Vec<ListeningPort> {
    let mut ports = Vec::new();
    for line in stdout.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 5 {
            continue;
        }
        if !cols[0].eq_ignore_ascii_case("TCP") || !cols[3].eq_ignore_ascii_case("LISTENING") {
            continue;
        }
        let Some((address, port)) = split_host_port(cols[1]) else {
            continue;
        };
        let Ok(pid) = cols[4].parse::<u32>() else {
            continue;
        };
        if pid == 0 {
            continue;
        }
        ports.push(ListeningPort {
            port,
            pid,
            process_name: String::new(),
            address,
            cwd: None,
        });
    }
    normalize_listening_ports(ports)
}

/// Parses `lsof -a -d cwd -Fn -p <pids>` output into a `pid -> cwd` map.
pub fn parse_lsof_cwd_output(stdout: &str) -> BTreeMap<u32, PathBuf> {
    let mut map = BTreeMap::new();
    let mut current_pid: Option<u32> = None;

    for line in stdout.lines() {
        if let Some(rest) = line.strip_prefix('p') {
            current_pid = rest.trim().parse::<u32>().ok().filter(|&p| p > 0);
        } else if let Some(rest) = line.strip_prefix('n')
            && let Some(pid) = current_pid
            && !rest.is_empty()
            && !rest.starts_with('(')
        {
            map.entry(pid).or_insert_with(|| PathBuf::from(rest));
        }
    }

    map
}

/// Matches a process working directory against known workspace/repo paths, returning
/// the label of the most specific (longest) matching workspace.
pub fn match_workspace_label<'a>(
    cwd: Option<&Path>,
    hints: &'a [WorkspacePortHint],
) -> Option<&'a str> {
    let cwd = cwd?;
    if cwd.as_os_str().is_empty() {
        return None;
    }
    let canon_cwd = std::fs::canonicalize(cwd).ok();

    let mut best: Option<(usize, usize, &'a str)> = None;
    for hint in hints {
        if hint.path.as_os_str().is_empty() || hint.label.trim().is_empty() {
            continue;
        }
        let matched_specificity = if cwd.starts_with(&hint.path) {
            Some((hint.path.components().count(), hint.path.as_os_str().len()))
        } else if let Some(ref c_cwd) = canon_cwd
            && let Ok(c_hint) = std::fs::canonicalize(&hint.path)
            && c_cwd.starts_with(&c_hint)
        {
            Some((c_hint.components().count(), c_hint.as_os_str().len()))
        } else {
            None
        };

        if let Some((comp_len, byte_len)) = matched_specificity {
            let is_better = match best {
                None => true,
                Some((best_comp, best_bytes, _)) => (comp_len, byte_len) > (best_comp, best_bytes),
            };
            if is_better {
                best = Some((comp_len, byte_len, hint.label.as_str()));
            }
        }
    }

    best.map(|(_, _, label)| label)
}

/// Lists local listening TCP ports, sorted by port ascending and deduplicated by `(port, pid)`.
pub fn list_listening_ports() -> Result<Vec<ListeningPort>, String> {
    let mut ports = list_listening_ports_platform()?;
    ports = normalize_listening_ports(ports);
    Ok(ports)
}

#[cfg(unix)]
fn list_listening_ports_platform() -> Result<Vec<ListeningPort>, String> {
    let mut lsof_error: Option<String> = None;

    match Command::new("lsof")
        .args(["-nP", "-iTCP", "-sTCP:LISTEN"])
        .output()
    {
        Ok(output) => {
            let stdout = String::from_utf8_lossy(&output.stdout);
            let mut ports = parse_lsof_listening_ports(&stdout);
            if !ports.is_empty() {
                enrich_unix_cwds(&mut ports);
                return Ok(ports);
            }
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            if output.status.success() || stderr.is_empty() {
                return Ok(Vec::new());
            }
            lsof_error = Some(format!("lsof failed: {stderr}"));
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => {
            lsof_error = Some(format!("Failed to run lsof: {err}"));
        }
    }

    match Command::new("ss").args(["-tlnp"]).output() {
        Ok(output) if output.status.success() => {
            let stdout = String::from_utf8_lossy(&output.stdout);
            let mut ports = parse_ss_listening_ports(&stdout);
            enrich_unix_cwds(&mut ports);
            Ok(ports)
        }
        Ok(output) => {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            Err(lsof_error.unwrap_or_else(|| {
                if stderr.is_empty() {
                    "ss exited with an error".to_string()
                } else {
                    format!("ss failed: {stderr}")
                }
            }))
        }
        Err(err) if err.kind() == ErrorKind::NotFound => Err(lsof_error.unwrap_or_else(|| {
            "Could not inspect ports: neither `lsof` nor `ss` is installed.".to_string()
        })),
        Err(err) => Err(lsof_error.unwrap_or_else(|| format!("Failed to run ss: {err}"))),
    }
}

#[cfg(target_os = "linux")]
fn enrich_unix_cwds(ports: &mut [ListeningPort]) {
    let mut cache: BTreeMap<u32, Option<PathBuf>> = BTreeMap::new();
    for entry in ports {
        let cwd = cache
            .entry(entry.pid)
            .or_insert_with(|| std::fs::read_link(format!("/proc/{}/cwd", entry.pid)).ok());
        entry.cwd = cwd.clone();
    }
}

#[cfg(all(unix, not(target_os = "linux")))]
fn enrich_unix_cwds(ports: &mut [ListeningPort]) {
    let pids: BTreeSet<u32> = ports.iter().map(|p| p.pid).collect();
    if pids.is_empty() {
        return;
    }
    let pids_csv = pids
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let Ok(output) = Command::new("lsof")
        .args(["-a", "-d", "cwd", "-Fn", "-p", &pids_csv])
        .output()
    else {
        return;
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    let cwds = parse_lsof_cwd_output(&stdout);
    for entry in ports {
        if let Some(cwd) = cwds.get(&entry.pid) {
            entry.cwd = Some(cwd.clone());
        }
    }
}

#[cfg(windows)]
fn list_listening_ports_platform() -> Result<Vec<ListeningPort>, String> {
    let output = Command::new("netstat")
        .args(["-ano", "-p", "tcp"])
        .output()
        .map_err(|e| format!("Failed to run netstat: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "netstat exited with an error".to_string()
        } else {
            format!("netstat failed: {stderr}")
        });
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut ports = parse_netstat_listening_ports(&stdout);
    enrich_windows_process_names(&mut ports);
    Ok(ports)
}

#[cfg(windows)]
fn enrich_windows_process_names(ports: &mut [ListeningPort]) {
    if ports.is_empty() {
        return;
    }
    let Ok(output) = Command::new("tasklist").args(["/FO", "CSV", "/NH"]).output() else {
        return;
    };
    if !output.status.success() {
        return;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut names: BTreeMap<u32, String> = BTreeMap::new();
    for line in stdout.lines() {
        let mut fields = line.split("\",\"");
        let Some(raw_name) = fields.next() else {
            continue;
        };
        let Some(raw_pid) = fields.next() else {
            continue;
        };
        let name = raw_name.trim().trim_start_matches('"').trim_end_matches('"');
        let pid_str = raw_pid.trim().trim_matches('"');
        if let Ok(pid) = pid_str.parse::<u32>()
            && pid > 0
            && !name.is_empty()
        {
            names.entry(pid).or_insert_with(|| name.to_string());
        }
    }
    for entry in ports {
        if entry.process_name.is_empty()
            && let Some(name) = names.get(&entry.pid)
        {
            entry.process_name = name.clone();
        }
    }
}

#[cfg(not(any(unix, windows)))]
fn list_listening_ports_platform() -> Result<Vec<ListeningPort>, String> {
    Err("Inspecting listening ports is not supported on this operating system.".to_string())
}

/// Opens `http://localhost:<port>` in the default system browser.
pub fn open_localhost_port(port: u16) -> Result<(), String> {
    if port == 0 {
        return Err("Enter a valid port number between 1 and 65535.".to_string());
    }
    let url = format!("http://localhost:{port}");

    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(&url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to open {url}: {e}"))?;
        Ok(())
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("xdg-open")
            .arg(&url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to open {url}: {e}"))?;
        Ok(())
    }

    #[cfg(windows)]
    {
        Command::new("cmd")
            .args(["/C", "start", "", &url])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to open {url}: {e}"))?;
        Ok(())
    }

    #[cfg(not(any(unix, windows)))]
    {
        let _ = url;
        Err("Opening localhost URLs is not supported on this operating system.".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listener_row_never_targets_peers_or_replacement_processes() {
        let this = std::process::id();
        let selected = this + 1;
        let peer = this + 2;
        let listeners = vec![0, this, selected, peer];
        assert_eq!(
            select_listener_pids(3000, listeners.clone(), Some(selected)),
            Ok(vec![selected])
        );
        assert!(select_listener_pids(3000, vec![peer], Some(selected)).is_err());
        assert!(select_listener_pids(3000, listeners.clone(), Some(this)).is_err());
        assert_eq!(select_listener_pids(3000, listeners, None), Ok(vec![selected, peer]));
    }

    #[test]
    fn parse_lsof_listening_ports_handles_ipv4_ipv6_escaped_names_and_dedup() {
        let sample = "\
COMMAND     PID   USER   FD   TYPE             DEVICE SIZE/OFF NODE NAME
vite\\x20dev 2001  omar   18u  IPv6 0x1111222233334444      0t0  TCP [::1]:5173 (LISTEN)
node       1001   omar   22u  IPv4 0x1234567890abcdef      0t0  TCP *:3000 (LISTEN)
node       1001   omar   23u  IPv6 0x1234567890abcde0      0t0  TCP *:3000 (LISTEN)
python3    3001   omar    4u  IPv4 0xabcdef1234567890      0t0  TCP 127.0.0.1:8000 (LISTEN)
node       1001   omar   24u  IPv4 0x1234567890abcde1      0t0  TCP 127.0.0.1:3000->127.0.0.1:51234 (ESTABLISHED)
";
        let ports = parse_lsof_listening_ports(sample);
        assert_eq!(
            ports,
            vec![
                ListeningPort {
                    port: 3000,
                    pid: 1001,
                    process_name: "node".to_string(),
                    address: "*".to_string(),
                    cwd: None,
                },
                ListeningPort {
                    port: 5173,
                    pid: 2001,
                    process_name: "vite dev".to_string(),
                    address: "[::1]".to_string(),
                    cwd: None,
                },
                ListeningPort {
                    port: 8000,
                    pid: 3001,
                    process_name: "python3".to_string(),
                    address: "127.0.0.1".to_string(),
                    cwd: None,
                },
            ]
        );
    }

    #[test]
    fn parse_ss_listening_ports_handles_single_multi_and_root_sockets() {
        let sample = "\
State  Recv-Q Send-Q Local Address:Port Peer Address:PortProcess
LISTEN 0      4096      127.0.0.1:8080      0.0.0.0:*    users:((\"cargo-watch\",pid=900,fd=5))
LISTEN 0      4096          [::1]:3000         [::]:*    users:((\"node\",pid=1234,fd=20),(\"next server\",pid=1235,fd=21))
LISTEN 0      4096        0.0.0.0:3000      0.0.0.0:*    users:((\"node\",pid=1234,fd=22))
LISTEN 0      0        127.0.0.53%lo:53     0.0.0.0:*
";
        let ports = parse_ss_listening_ports(sample);
        assert_eq!(
            ports,
            vec![
                ListeningPort {
                    port: 3000,
                    pid: 1234,
                    process_name: "node".to_string(),
                    address: "[::1]".to_string(),
                    cwd: None,
                },
                ListeningPort {
                    port: 3000,
                    pid: 1235,
                    process_name: "next server".to_string(),
                    address: "[::1]".to_string(),
                    cwd: None,
                },
                ListeningPort {
                    port: 8080,
                    pid: 900,
                    process_name: "cargo-watch".to_string(),
                    address: "127.0.0.1".to_string(),
                    cwd: None,
                },
            ]
        );
    }

    #[test]
    fn parse_netstat_listening_ports_filters_listening_sorts_and_dedups() {
        let sample = "\
Active Connections

  Proto  Local Address          Foreign Address        State           PID
  TCP    0.0.0.0:8080           0.0.0.0:0              LISTENING       4444
  TCP    127.0.0.1:3000         0.0.0.0:0              LISTENING       1111
  TCP    [::1]:3000             [::]:0                 LISTENING       1111
  TCP    [::1]:5173             [::]:0                 LISTENING       2222
  TCP    192.168.1.5:55120      140.82.112.4:443       ESTABLISHED     9044
";
        let ports = parse_netstat_listening_ports(sample);
        assert_eq!(
            ports,
            vec![
                ListeningPort {
                    port: 3000,
                    pid: 1111,
                    process_name: String::new(),
                    address: "127.0.0.1".to_string(),
                    cwd: None,
                },
                ListeningPort {
                    port: 5173,
                    pid: 2222,
                    process_name: String::new(),
                    address: "[::1]".to_string(),
                    cwd: None,
                },
                ListeningPort {
                    port: 8080,
                    pid: 4444,
                    process_name: String::new(),
                    address: "0.0.0.0".to_string(),
                    cwd: None,
                },
            ]
        );
    }

    #[test]
    fn parse_lsof_cwd_output_maps_pids_with_and_without_fd_lines() {
        let sample = "\
p12345
fcwd
n/Users/dev/projects/shipdeck
p23456
n/Users/dev/projects/my app
p34567
fcwd
n(readlink: Permission denied)
";
        let map = parse_lsof_cwd_output(sample);
        assert_eq!(
            map.get(&12345),
            Some(&PathBuf::from("/Users/dev/projects/shipdeck"))
        );
        assert_eq!(
            map.get(&23456),
            Some(&PathBuf::from("/Users/dev/projects/my app"))
        );
        assert_eq!(map.get(&34567), None);
    }

    #[test]
    fn match_workspace_label_prefers_most_specific_path_and_respects_boundaries() {
        let hints = vec![
            WorkspacePortHint {
                label: "shipdeck".to_string(),
                path: PathBuf::from("/work/shipdeck"),
            },
            WorkspacePortHint {
                label: "shipdeck (feat/ports)".to_string(),
                path: PathBuf::from("/work/shipdeck/.worktrees/feat-ports"),
            },
            WorkspacePortHint {
                label: "api".to_string(),
                path: PathBuf::from("/work/api"),
            },
        ];

        assert_eq!(match_workspace_label(None, &hints), None);
        assert_eq!(
            match_workspace_label(Some(Path::new("/work/shipdeck")), &hints),
            Some("shipdeck")
        );
        assert_eq!(
            match_workspace_label(Some(Path::new("/work/shipdeck/src")), &hints),
            Some("shipdeck")
        );
        assert_eq!(
            match_workspace_label(
                Some(Path::new("/work/shipdeck/.worktrees/feat-ports/web")),
                &hints
            ),
            Some("shipdeck (feat/ports)")
        );
        assert_eq!(
            match_workspace_label(Some(Path::new("/work/shipdeck-other")), &hints),
            None
        );
    }

    #[test]
    fn open_localhost_port_rejects_port_zero() {
        assert!(open_localhost_port(0).is_err());
    }

    #[test]
    fn list_listening_ports_detects_bound_ephemeral_tcp_listener() {
        let listener =
            std::net::TcpListener::bind("127.0.0.1:0").expect("bind ephemeral local TCP port");
        let port = listener.local_addr().expect("read local addr").port();
        let self_pid = std::process::id();

        let ports = list_listening_ports().expect("list listening ports");
        let found = ports
            .iter()
            .find(|p| p.port == port && p.pid == self_pid)
            .expect("ephemeral listener should appear in list_listening_ports");
        assert_eq!(found.port, port);
        assert_eq!(found.pid, self_pid);
        #[cfg(target_os = "linux")]
        assert!(found.cwd.is_some());

        drop(listener);
    }
}

