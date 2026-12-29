use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use jiff::Timestamp;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const CURRENT_SCHEMA_VERSION: u32 = 2;
const STALE_LOCK_AGE: Duration = Duration::from_secs(30);
const LOCK_RETRY_INTERVAL: Duration = Duration::from_millis(10);

/// Cross-process advisory lock backed by an atomically created lockfile (`create_new`).
///
/// Automatically removes the lockfile on drop. Stale lockfiles older than `STALE_LOCK_AGE`
/// (e.g. left behind after a hard crash) are cleaned up so callers never deadlock permanently.
#[derive(Debug)]
pub struct FileLockGuard {
    path: PathBuf,
    _coordination: fs::File,
}

impl Drop for FileLockGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Acquires an exclusive advisory lockfile at `lock_path`, retrying until `timeout` elapses.
pub fn acquire_file_lock(lock_path: &Path, timeout: Duration) -> Result<FileLockGuard, String> {
    let parent = lock_path
        .parent()
        .ok_or_else(|| format!("Invalid lock path without parent: {}", lock_path.display()))?;
    fs::create_dir_all(parent)
        .map_err(|e| format!("Failed to create lock directory {}: {e}", parent.display()))?;

    let deadline = Instant::now() + timeout;
    // Serialize stale-file recovery too. A long-running live writer must never
    // lose ownership just because the legacy lockfile grew older than 30s.
    // Keep a stable inode. The OS drops this lock on close or process death.
    let coordination = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path.with_extension("guard"))
        .map_err(|e| format!("Cannot open storage guard: {e}"))?;
    loop {
        match coordination.try_lock() {
            Ok(()) => break,
            Err(fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                thread::sleep(LOCK_RETRY_INTERVAL)
            }
            Err(e) => return Err(format!("Cannot lock storage: {e}")),
        }
    }
    loop {
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(lock_path)
        {
            Ok(mut file) => {
                let _ = writeln!(
                    file,
                    "pid={}\ncreated_at={}",
                    std::process::id(),
                    Timestamp::now()
                );
                return Ok(FileLockGuard {
                    path: lock_path.to_path_buf(),
                    _coordination: coordination,
                });
            }
            Err(err) if err.kind() == ErrorKind::AlreadyExists => {
                if is_lock_stale(lock_path, STALE_LOCK_AGE) {
                    let _ = fs::remove_file(lock_path);
                    continue;
                }
                if Instant::now() >= deadline {
                    return Err(format!(
                        "Timed out waiting for storage lock {}",
                        lock_path.display()
                    ));
                }
                thread::sleep(LOCK_RETRY_INTERVAL);
            }
            Err(err) => {
                return Err(format!(
                    "Failed to create storage lock {}: {err}",
                    lock_path.display()
                ));
            }
        }
    }
}

fn is_lock_stale(lock_path: &Path, max_age: Duration) -> bool {
    let Ok(meta) = fs::metadata(lock_path) else {
        return false;
    };
    let Ok(modified) = meta.modified() else {
        return false;
    };
    SystemTime::now()
        .duration_since(modified)
        .is_ok_and(|age| age > max_age)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TomlEnvelope<T> {
    #[serde(default = "default_schema_version")]
    schema_version: u32,
    data: T,
}

fn default_schema_version() -> u32 {
    CURRENT_SCHEMA_VERSION
}

/// Atomically writes `data` wrapped in a versioned TOML envelope to `path`
/// using a sibling `.tmp` file, `sync_all`, and `rename`.
pub fn write_toml_atomic<T: Serialize>(path: &Path, data: &T) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("Invalid target path without parent: {}", path.display()))?;
    fs::create_dir_all(parent)
        .map_err(|e| format!("Failed to create directory {}: {e}", parent.display()))?;

    let envelope = TomlEnvelope {
        schema_version: CURRENT_SCHEMA_VERSION,
        data,
    };
    let serialized =
        toml::to_string_pretty(&envelope).map_err(|e| format!("TOML serialization error: {e}"))?;

    write_bytes_atomic(path, serialized.as_bytes())
}

/// Atomically writes raw UTF-8 bytes to `path` via a sibling `.tmp` file + `sync_all` + `rename`.
pub fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("Invalid target path without parent: {}", path.display()))?;
    fs::create_dir_all(parent)
        .map_err(|e| format!("Failed to create directory {}: {e}", parent.display()))?;

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("data.toml");
    let tmp_name = format!(".{file_name}.{}.tmp", Uuid::new_v4());
    let tmp_path = parent.join(tmp_name);

    let write_res = (|| -> Result<(), String> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&tmp_path)
            .map_err(|e| format!("Failed to open temp file {}: {e}", tmp_path.display()))?;
        file.write_all(bytes)
            .map_err(|e| format!("Failed to write temp file {}: {e}", tmp_path.display()))?;
        file.sync_all()
            .map_err(|e| format!("Failed to sync temp file {}: {e}", tmp_path.display()))?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    fs::rename(&tmp_path, path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        format!(
            "Failed to atomically rename {} -> {}: {e}",
            tmp_path.display(),
            path.display()
        )
    })
}

/// Safely loads a versioned TOML file.
///
/// - If the file does not exist, returns `Ok((None, None))`.
/// - If the file is corrupt or unparseable, backs it up to `<file>.bak.<timestamp>` and
///   returns `Ok((None, Some(warning_message)))` without crashing.
pub fn load_toml_safe<T: DeserializeOwned>(
    path: &Path,
) -> Result<(Option<T>, Option<String>), String> {
    if !path.exists() {
        return Ok((None, None));
    }

    let raw = match fs::read_to_string(path) {
        Ok(content) => content,
        Err(err) => {
            let backup_note = backup_corrupt_file(path);
            let msg = format!("Could not read {}: {err}. {backup_note}", path.display());
            return Ok((None, Some(msg)));
        }
    };

    match toml::from_str::<TomlEnvelope<T>>(&raw) {
        Ok(env) => {
            let warning = if env.schema_version > CURRENT_SCHEMA_VERSION {
                Some(format!(
                    "{} has newer schema_version={} (expected <= {}); loaded best-effort.",
                    path.display(),
                    env.schema_version,
                    CURRENT_SCHEMA_VERSION
                ))
            } else {
                None
            };
            Ok((Some(env.data), warning))
        }
        Err(parse_err) => {
            let backup_note = backup_corrupt_file(path);
            let msg = format!(
                "Corrupt TOML in {} ({parse_err}). {backup_note}",
                path.display()
            );
            Ok((None, Some(msg)))
        }
    }
}

fn backup_corrupt_file(path: &Path) -> String {
    let timestamp = Timestamp::now().strftime("%Y%m%dT%H%M%SZ");
    let backup_path = build_backup_path(path, &timestamp.to_string());
    match fs::rename(path, &backup_path) {
        Ok(()) => format!("Backed up corrupt file to {}", backup_path.display()),
        Err(rename_err) => match fs::copy(path, &backup_path) {
            Ok(_) => format!(
                "Copied corrupt file to {} (rename failed: {rename_err})",
                backup_path.display()
            ),
            Err(copy_err) => {
                format!("Failed to back up corrupt file ({rename_err}; copy failed: {copy_err})")
            }
        },
    }
}

fn build_backup_path(path: &Path, timestamp: &str) -> PathBuf {
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("corrupt.toml");
    let backup_name = format!("{file_name}.bak.{timestamp}");
    match path.parent() {
        Some(parent) => parent.join(backup_name),
        None => PathBuf::from(backup_name),
    }
}

/// Unlike interactive startup recovery, a background reader must never move,
/// repair, or overwrite a store that it cannot completely interpret.
pub(super) fn read_strict<T: DeserializeOwned + Default>(path: &Path) -> Result<T, String> {
    let invalid = || "Unreadable, unsupported or unsafe ShipDeck store".to_string();
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(T::default()),
        Ok(meta) if meta.is_file() => (),
        _ => return Err(invalid()),
    }
    let raw = fs::read_to_string(path).map_err(|_| invalid())?;
    let env: TomlEnvelope<T> = toml::from_str(&raw).map_err(|_| invalid())?;
    if env.schema_version > CURRENT_SCHEMA_VERSION {
        return Err(invalid());
    }
    Ok(env.data)
}
