use std::collections::BTreeSet;
use std::fmt;
#[cfg(unix)]
use std::io::ErrorKind;
#[cfg(any(unix, windows))]
use std::process::Command;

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
    if port == 0 {
        return Err(KillPortError::InvalidPort(
            "Enter a valid port number between 1 and 65535.".to_string(),
        ));
    }

    let pids = find_listening_pids(port)?;
    let self_pid = std::process::id();
    let target_pids: Vec<u32> = pids.into_iter().filter(|&pid| pid != self_pid).collect();

    if target_pids.is_empty() {
        return Err(KillPortError::NoProcessFound(port));
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_port_accepts_valid_ports_and_rejects_invalid() {
        assert_eq!(parse_port("3000"), Ok(3000));
        assert_eq!(parse_port("  :8080  "), Ok(8080));
        assert_eq!(parse_port("1"), Ok(1));
        assert_eq!(parse_port("65535"), Ok(65535));

        assert!(parse_port("").is_err());
        assert!(parse_port("   ").is_err());
        assert!(parse_port(":").is_err());
        assert!(parse_port("0").is_err());
        assert!(parse_port("65536").is_err());
        assert!(parse_port("-80").is_err());
        assert!(parse_port("abc").is_err());
    }

    #[test]
    fn pid_parsers_extract_deduplicated_sorted_pids() {
        assert_eq!(parse_lsof_pids("4210\n1082\n4210\n"), vec![1082, 4210]);
        assert_eq!(parse_lsof_pids(""), Vec::<u32>::new());

        let ss_out = "State  Recv-Q Send-Q Local Address:Port Peer Address:Port Process\n\
                      LISTEN 0      511    127.0.0.1:3000     0.0.0.0:*         users:((\"node\",pid=9123,fd=21),(\"node\",pid=9123,fd=22))\n\
                      LISTEN 0      511    [::1]:3000         [::]:*            users:((\"node\",pid=8001,fd=20))";
        assert_eq!(parse_ss_pids(ss_out), vec![8001, 9123]);

        assert_eq!(parse_fuser_pids("3000/tcp:  4512e  1024\n"), vec![1024, 4512]);
        assert_eq!(parse_fuser_pids("  777  888 "), vec![777, 888]);

        let netstat_out = "\
Active Connections\n\
  Proto  Local Address          Foreign Address        State           PID\n\
  TCP    0.0.0.0:3000           0.0.0.0:0              LISTENING       14220\n\
  TCP    127.0.0.1:30000        0.0.0.0:0              LISTENING       99999\n\
  TCP    [::1]:3000             [::]:0                 LISTENING       8812\n\
  TCP    127.0.0.1:3000         127.0.0.1:51234        ESTABLISHED     5555\n";
        assert_eq!(parse_netstat_pids(netstat_out, 3000), vec![8812, 14220]);
    }
}
