use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::Local;

/// Rotate the log once it grows past this size (checked when a server starts).
const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
}

impl Level {
    fn tag(self) -> &'static str {
        match self {
            Self::Info => "INFO ",
            Self::Warn => "WARN ",
            Self::Error => "ERROR",
        }
    }
}

/// Append-only, line-oriented log shared by the HTTP daemon and stdio sessions.
/// The desktop app tails this file to show live server activity.
pub struct ServerLog {
    path: PathBuf,
    prefix: String,
    file: Mutex<Option<File>>,
    echo_stderr: bool,
}

impl ServerLog {
    /// Opens (creating if needed) the log at `path`. `prefix` tags every line (e.g. `[stdio]`).
    pub fn open(path: &Path, prefix: &str, echo_stderr: bool) -> Self {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let file = OpenOptions::new().create(true).append(true).open(path).ok();
        Self {
            path: path.to_path_buf(),
            prefix: prefix.to_string(),
            file: Mutex::new(file),
            echo_stderr,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn info(&self, msg: impl AsRef<str>) {
        self.write(Level::Info, msg.as_ref());
    }

    pub fn warn(&self, msg: impl AsRef<str>) {
        self.write(Level::Warn, msg.as_ref());
    }

    pub fn error(&self, msg: impl AsRef<str>) {
        self.write(Level::Error, msg.as_ref());
    }

    pub fn write(&self, level: Level, msg: &str) {
        let ts = Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
        let prefix = if self.prefix.is_empty() {
            String::new()
        } else {
            format!("{} ", self.prefix)
        };
        let line = format!("{ts} {} {prefix}{}\n", level.tag(), msg.replace('\n', " "));
        if let Ok(mut guard) = self.file.lock()
            && let Some(f) = guard.as_mut()
        {
            let _ = f.write_all(line.as_bytes());
            let _ = f.flush();
        }
        if self.echo_stderr {
            eprint!("{line}");
        }
    }
}

/// Moves `path` to `path.1` if it exceeds the size cap so the log never grows unbounded.
pub fn rotate_if_large(path: &Path) {
    if let Ok(meta) = fs::metadata(path)
        && meta.len() > MAX_LOG_BYTES
    {
        let mut rotated = path.as_os_str().to_owned();
        rotated.push(".1");
        let _ = fs::rename(path, PathBuf::from(rotated));
    }
}

/// Returns up to `max_lines` trailing lines of the log (reads at most the last 128 KiB).
pub fn tail_lines(path: &Path, max_lines: usize) -> Vec<String> {
    const WINDOW: u64 = 128 * 1024;
    let Ok(mut f) = File::open(path) else {
        return Vec::new();
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let start = len.saturating_sub(WINDOW);
    if f.seek(SeekFrom::Start(start)).is_err() {
        return Vec::new();
    }
    let mut buf = Vec::with_capacity((len - start) as usize);
    if f.read_to_end(&mut buf).is_err() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&buf);
    let mut lines: Vec<&str> = text.lines().collect();
    if start > 0 && !lines.is_empty() {
        // First line is probably cut in half.
        lines.remove(0);
    }
    let skip = lines.len().saturating_sub(max_lines);
    lines[skip..].iter().map(|s| s.to_string()).collect()
}

/// Truncates the log file (used by the "Clear" button in the app).
pub fn clear(path: &Path) -> Result<(), String> {
    OpenOptions::new()
        .write(true)
        .truncate(true)
        .create(true)
        .open(path)
        .map(|_| ())
        .map_err(|e| format!("Failed to clear {}: {e}", path.display()))
}
