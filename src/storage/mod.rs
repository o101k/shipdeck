use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use jiff::{ZonedDateTime, civil::Date};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::model::{AppSettings, Mission, Playbook, RepoProfile};
use crate::presets;

pub mod mission_writer;
pub mod reference_images;
pub mod toml_store;

/// Environment variable that overrides ShipDeck's storage root directory.
pub const DATA_DIR_ENV_VAR: &str = "SHIPDECK_DATA_DIR";

/// Legacy environment variable supported as a fallback when `SHIPDECK_DATA_DIR` is unset.
pub const LEGACY_DATA_DIR_ENV_VAR: &str = "SQUADDECK_DATA_DIR";

const STORE_FILENAMES: [&str; 4] = [
    "settings.toml",
    "repos.toml",
    "playbooks.toml",
    "missions.toml",
];

/// Store filenames from older ShipDeck versions that are no longer read or written,
/// but should still be cleaned up by `clear_all_data` (`--fresh`).
const LEGACY_STORE_FILENAMES: [&str; 3] = ["stats.toml", "blueprints.toml", "templates.toml"];

/// Maximum number of daily TOML snapshot directories retained under `<data_dir>/backups/`.
pub const MAX_DAILY_BACKUPS: usize = 10;

const MISSIONS_LOCK_TIMEOUT: Duration = Duration::from_secs(2);

/// Returns the platform application directory name for the current build mode:
/// `"ShipDeck-dev"` in debug builds so development runs never overwrite release data,
/// and `"ShipDeck"` in release builds.
pub const fn default_app_name() -> &'static str {
    default_app_name_for_mode(cfg!(debug_assertions))
}

/// Returns the platform application directory name for an explicit debug/release mode.
pub const fn default_app_name_for_mode(is_debug: bool) -> &'static str {
    if is_debug {
        "ShipDeck-dev"
    } else {
        "ShipDeck"
    }
}

/// Returns the legacy SquadDeck platform application directory name for an explicit debug/release mode.
pub const fn legacy_app_name_for_mode(is_debug: bool) -> &'static str {
    if is_debug {
        "SquadDeck-dev"
    } else {
        "SquadDeck"
    }
}

fn read_non_empty_env_path(var: &str) -> Option<PathBuf> {
    let raw = std::env::var_os(var)?;
    if raw.is_empty() || raw.to_str().is_some_and(|s| s.trim().is_empty()) {
        return None;
    }
    Some(PathBuf::from(raw))
}

/// Reads `SHIPDECK_DATA_DIR` (falling back to legacy `SQUADDECK_DATA_DIR`) from the environment,
/// ignoring unset or blank values.
pub fn env_data_dir() -> Option<PathBuf> {
    read_non_empty_env_path(DATA_DIR_ENV_VAR)
        .or_else(|| read_non_empty_env_path(LEGACY_DATA_DIR_ENV_VAR))
}

/// Non-destructively copies persisted store files, mission briefs, and daily backups from a
/// legacy SquadDeck data directory into `target_dir` when `target_dir` does not already hold
/// any store files. Returns `Ok(true)` if migration occurred, `Ok(false)` if skipped.
pub fn migrate_legacy_data_dir_if_needed(
    legacy_dir: &Path,
    target_dir: &Path,
) -> Result<bool, String> {
    if legacy_dir == target_dir || !legacy_dir.exists() {
        return Ok(false);
    }

    if STORE_FILENAMES
        .iter()
        .any(|name| target_dir.join(name).exists())
    {
        return Ok(false);
    }

    let mut pending_stores: Vec<(&'static str, Vec<u8>)> = Vec::new();
    for &name in &STORE_FILENAMES {
        let src_path = legacy_dir.join(name);
        if src_path.is_file() {
            let bytes = fs::read(&src_path).map_err(|e| {
                format!("Failed to read legacy store {}: {e}", src_path.display())
            })?;
            pending_stores.push((name, bytes));
        }
    }

    if pending_stores.is_empty() {
        return Ok(false);
    }

    fs::create_dir_all(target_dir).map_err(|e| {
        format!(
            "Failed to create storage root {}: {e}",
            target_dir.display()
        )
    })?;

    for (name, bytes) in pending_stores {
        toml_store::write_bytes_atomic(&target_dir.join(name), &bytes)?;
    }

    for subdir in ["missions", "backups"] {
        let src_subdir = legacy_dir.join(subdir);
        if src_subdir.is_dir() {
            copy_dir_recursive_missing(&src_subdir, &target_dir.join(subdir))?;
        }
    }

    Ok(true)
}

fn copy_dir_recursive_missing(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst)
        .map_err(|e| format!("Failed to create directory {}: {e}", dst.display()))?;
    let entries = fs::read_dir(src)
        .map_err(|e| format!("Failed to read directory {}: {e}", src.display()))?;

    for entry in entries {
        let entry = entry
            .map_err(|e| format!("Failed to read directory entry in {}: {e}", src.display()))?;
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        let file_type = entry
            .file_type()
            .map_err(|e| format!("Failed to inspect {}: {e}", src_path.display()))?;

        if file_type.is_dir() {
            copy_dir_recursive_missing(&src_path, &dst_path)?;
        } else if file_type.is_file() && !dst_path.exists() {
            let bytes = fs::read(&src_path)
                .map_err(|e| format!("Failed to read {}: {e}", src_path.display()))?;
            toml_store::write_bytes_atomic(&dst_path, &bytes)?;
        }
    }

    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AppData {
    pub settings: AppSettings,
    pub repos: Vec<RepoProfile>,
    pub playbooks: Vec<Playbook>,
    pub missions: Vec<Mission>,
}

/// Flags indicating which of ShipDeck's 4 TOML stores have unsaved changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DirtyStores {
    pub settings: bool,
    pub repos: bool,
    pub playbooks: bool,
    pub missions: bool,
}

impl DirtyStores {
    pub const fn all() -> Self {
        Self {
            settings: true,
            repos: true,
            playbooks: true,
            missions: true,
        }
    }

    pub fn diff(current: &AppData, previous: &AppData) -> Self {
        Self {
            settings: current.settings != previous.settings,
            repos: current.repos != previous.repos,
            playbooks: current.playbooks != previous.playbooks,
            missions: current.missions != previous.missions,
        }
    }

    pub const fn any(self) -> bool {
        self.settings
            || self.repos
            || self.playbooks
            || self.missions
    }
}

#[derive(Debug, Clone)]
pub struct StorageManager {
    root_dir: PathBuf,
}

/// Keep the original drop files until the corresponding task save succeeds.
#[derive(Default)]
#[must_use]
pub struct InboxBatch {
    pub added: usize,
    files: Vec<(PathBuf, String)>,
}

impl InboxBatch {
    /// Call under the same missions lock, after saving. A producer may have
    /// replaced its drop file with the next report in the meantime.
    pub fn acknowledge(self) {
        for (path, original) in self.files {
            if fs::read_to_string(&path).is_ok_and(|current| current == original) {
                let _ = fs::remove_file(path);
            }
        }
    }
}

impl StorageManager {
    /// Creates a `StorageManager` using `SHIPDECK_DATA_DIR` (or legacy `SQUADDECK_DATA_DIR`) if
    /// set, otherwise platform-standard directories via `directories::ProjectDirs` (`ShipDeck-dev`
    /// in debug builds, `ShipDeck` in release builds).
    pub fn new() -> Result<Self, String> {
        Self::resolve_default(None, env_data_dir(), cfg!(debug_assertions))
    }

    /// Resolves the storage root with deterministic precedence:
    /// 1. Explicit CLI `--data-dir` override
    /// 2. `SHIPDECK_DATA_DIR` (or legacy `SQUADDECK_DATA_DIR`) environment override
    /// 3. Platform `ProjectDirs` for `ShipDeck-dev` (debug) or `ShipDeck` (release),
    ///    non-destructively migrating data from legacy `SquadDeck-dev` / `SquadDeck` if needed
    pub fn resolve_default(
        cli_override: Option<PathBuf>,
        env_override: Option<PathBuf>,
        is_debug: bool,
    ) -> Result<Self, String> {
        Self::resolve_default_with_migration(cli_override, env_override, is_debug, true)
    }

    /// Resolves the storage root with optional legacy `SquadDeck` migration.
    /// Dev `--fresh` runs disable legacy migration so wiped dev stores start empty.
    pub fn resolve_default_with_migration(
        cli_override: Option<PathBuf>,
        env_override: Option<PathBuf>,
        is_debug: bool,
        migrate_legacy: bool,
    ) -> Result<Self, String> {
        if let Some(dir) = cli_override {
            return Ok(Self::with_root(dir));
        }
        if let Some(dir) = env_override {
            return Ok(Self::with_root(dir));
        }
        let app_name = default_app_name_for_mode(is_debug);
        let dirs = ProjectDirs::from("dev", "o101k", app_name)
            .ok_or_else(|| "Unable to resolve platform config/data directory".to_string())?;
        let root_dir = dirs.data_local_dir().to_path_buf();
        if migrate_legacy
            && let Some(legacy_dirs) =
                ProjectDirs::from("dev", "o101k", legacy_app_name_for_mode(is_debug))
        {
            let _ = migrate_legacy_data_dir_if_needed(legacy_dirs.data_local_dir(), &root_dir);
        }
        Ok(Self { root_dir })
    }

    /// Creates a `StorageManager` rooted at a specific directory (ideal for hermetic tests).
    pub fn with_root(root_dir: impl Into<PathBuf>) -> Self {
        Self {
            root_dir: root_dir.into(),
        }
    }

    pub fn root_dir(&self) -> &Path {
        &self.root_dir
    }

    pub fn missions_dir(&self, settings: &AppSettings) -> PathBuf {
        settings
            .missions_dir_override
            .clone()
            .unwrap_or_else(|| self.root_dir.join("missions"))
    }

    pub fn backups_dir(&self) -> PathBuf {
        self.root_dir.join("backups")
    }

    pub fn report_inbox_dir(&self) -> PathBuf {
        self.root_dir.join("report-inbox")
    }

    pub fn missions_lock_path(&self) -> PathBuf {
        self.root_dir.join(".missions.lock")
    }

    pub fn settings_path(&self) -> PathBuf {
        self.root_dir.join("settings.toml")
    }

    pub fn repos_path(&self) -> PathBuf {
        self.root_dir.join("repos.toml")
    }

    pub fn playbooks_path(&self) -> PathBuf {
        self.root_dir.join("playbooks.toml")
    }

    pub fn missions_index_path(&self) -> PathBuf {
        self.root_dir.join("missions.toml")
    }

    fn store_paths(&self) -> [PathBuf; 4] {
        [
            self.settings_path(),
            self.repos_path(),
            self.playbooks_path(),
            self.missions_index_path(),
        ]
    }

    /// Creates a daily snapshot of all existing TOML store files under
    /// `<data_dir>/backups/YYYY-MM-DD/` if one does not already exist for `today`,
    /// pruning older dated snapshots beyond `MAX_DAILY_BACKUPS`.
    pub fn create_daily_backup_if_needed(
        &self,
        today: Date,
    ) -> Result<Option<PathBuf>, String> {
        self.create_daily_backup_with_limit(today, MAX_DAILY_BACKUPS)
    }

    /// Like `create_daily_backup_if_needed`, with a configurable retention count.
    pub fn create_daily_backup_with_limit(
        &self,
        today: Date,
        max_backups: usize,
    ) -> Result<Option<PathBuf>, String> {
        let existing_files: Vec<PathBuf> = self
            .store_paths()
            .into_iter()
            .filter(|p| p.exists())
            .collect();
        if existing_files.is_empty() {
            return Ok(None);
        }

        let backups_root = self.backups_dir();
        let date_label = today.strftime("%Y-%m-%d").to_string();
        let target_dir = backups_root.join(&date_label);
        if target_dir.exists() {
            return Ok(None);
        }

        fs::create_dir_all(&backups_root).map_err(|e| {
            format!(
                "Failed to create backups directory {}: {e}",
                backups_root.display()
            )
        })?;

        let staging_dir = backups_root.join(format!(".tmp-{date_label}-{}", Uuid::new_v4()));
        fs::create_dir_all(&staging_dir).map_err(|e| {
            format!(
                "Failed to create staging backup directory {}: {e}",
                staging_dir.display()
            )
        })?;

        for src in &existing_files {
            if let Some(name) = src.file_name() {
                let dst = staging_dir.join(name);
                if let Err(err) = fs::copy(src, &dst) {
                    let _ = fs::remove_dir_all(&staging_dir);
                    return Err(format!(
                        "Failed to back up {} to {}: {err}",
                        src.display(),
                        dst.display()
                    ));
                }
            }
        }

        if let Err(err) = fs::rename(&staging_dir, &target_dir) {
            let _ = fs::remove_dir_all(&staging_dir);
            if target_dir.exists() {
                return Ok(None);
            }
            return Err(format!(
                "Failed to finalize daily backup {}: {err}",
                target_dir.display()
            ));
        }

        prune_old_daily_backups(&backups_root, max_backups.max(1));
        Ok(Some(target_dir))
    }

    /// Loads all application state from disk, seeding first-run presets if no store files exist yet.
    /// Returns `(AppData, warnings)` where any corrupt TOML files are backed up and reported as warnings.
    pub fn load_or_seed(&self) -> Result<(AppData, Vec<String>), String> {
        fs::create_dir_all(&self.root_dir).map_err(|e| {
            format!(
                "Failed to create storage root {}: {e}",
                self.root_dir.display()
            )
        })?;

        let existing_any = self.store_paths().iter().any(|p| p.exists());

        if !existing_any {
            let seeded = presets::seed_initial_data();
            self.save_all(&seeded)?;
            return Ok((seeded, Vec::new()));
        }

        let mut warnings = Vec::new();
        if let Err(err) = self.create_daily_backup_if_needed(ZonedDateTime::now().date()) {
            warnings.push(format!("Daily backup skipped: {err}"));
        }

        let seed_defaults = presets::seed_initial_data();

        let mut settings = load_part(&self.settings_path(), &mut warnings)?
            .unwrap_or_else(|| seed_defaults.settings.clone());
        settings.ensure_builtin_open_targets();
        let repos = load_vec_part(&self.repos_path(), &mut warnings)?
            .unwrap_or_else(|| seed_defaults.repos.clone());
        let playbooks = load_vec_part(&self.playbooks_path(), &mut warnings)?
            .unwrap_or_else(|| seed_defaults.playbooks.clone());
        let missions = load_vec_part(&self.missions_index_path(), &mut warnings)?
            .unwrap_or_default();

        Ok((
            AppData {
                settings,
                repos,
                playbooks,
                missions,
            },
            warnings,
        ))
    }

    /// Saves all TOML files atomically.
    pub fn save_all(&self, data: &AppData) -> Result<(), String> {
        self.save_dirty(data, DirtyStores::all())
    }

    /// Atomically writes only the TOML store files flagged in `dirty`.
    pub fn save_dirty(&self, data: &AppData, dirty: DirtyStores) -> Result<(), String> {
        if dirty.settings {
            self.save_settings(&data.settings)?;
        }
        if dirty.repos {
            self.save_repos(&data.repos)?;
        }
        if dirty.playbooks {
            self.save_playbooks(&data.playbooks)?;
        }
        if dirty.missions {
            self.save_missions(&data.missions)?;
        }
        Ok(())
    }

    /// Runs `f` while holding a cross-process advisory lock protecting `missions.toml`.
    pub fn with_missions_lock<R>(&self, f: impl FnOnce() -> Result<R, String>) -> Result<R, String> {
        let _guard = toml_store::acquire_file_lock(&self.missions_lock_path(), MISSIONS_LOCK_TIMEOUT)?;
        f()
    }

    /// Merges any newly appended `AgentReport` entries present in `missions.toml` on disk
    /// into the matching in-memory `missions` slice (deduplicated by `AgentReport.id`).
    /// Returns the number of newly merged reports.
    pub fn merge_external_mission_reports(&self, missions: &mut [Mission]) -> usize {
        self.try_merge_external_mission_reports(missions)
            .unwrap_or_default()
    }

    pub(crate) fn try_merge_external_mission_reports(
        &self,
        missions: &mut [Mission],
    ) -> Result<usize, String> {
        let by_id: std::collections::HashMap<_, _> = self
            .load_missions()?
            .into_iter()
            .filter(|m| !m.reports.is_empty())
            .map(|m| (m.id, m.reports))
            .collect();
        let mut merged = 0;
        for mem_mission in missions.iter_mut() {
            if let Some(reports) = by_id.get(&mem_mission.id) {
                for disk_report in reports {
                    if !mem_mission.reports.iter().any(|r| r.id == disk_report.id) {
                        mem_mission.reports.push(disk_report.clone());
                        mem_mission.mark_report_received();
                        merged += 1;
                    }
                }
            }
        }
        Ok(merged)
    }

    /// Compatibility entry point for callers without an existing transaction.
    /// Commit only incoming reports, preserving other tasks and local edits.
    pub fn ingest_report_inbox(&self, missions: &mut [Mission]) -> usize {
        self.with_missions_lock(|| {
            let mut staged = missions.to_vec();
            let batch = self.stage_report_inbox(&mut staged);
            let added = batch.added;
            if added > 0 {
                let mut disk = self.load_missions()?;
                for (old, new) in missions.iter().zip(&staged) {
                    if old.reports.len() == new.reports.len() {
                        continue;
                    }
                    if let Some(task) = disk.iter_mut().find(|m| m.id == old.id) {
                        for report in &new.reports[old.reports.len()..] {
                            if !task.reports.iter().any(|r| r.id == report.id) {
                                task.reports.push(report.clone());
                                task.mark_report_received();
                            }
                        }
                    } else {
                        disk.push(new.clone());
                    }
                }
                self.save_missions(&disk)?;
                missions.clone_from_slice(&staged);
            }
            batch.acknowledge();
            Ok(added)
        })
        .unwrap_or_default()
    }

    fn inbox_files(&self) -> impl Iterator<Item = PathBuf> {
        fs::read_dir(self.report_inbox_dir())
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
                    && path.is_file()
            })
    }

    pub(crate) fn has_matching_report(&self, missions: &[Mission]) -> bool {
        // Partial/invalid drops should not force a full task-store reload every poll.
        self.inbox_files().any(|path| {
            fs::read_to_string(path)
                .ok()
                .and_then(|raw| crate::report_cli::parse_inbox_report_toml(&raw).ok())
                .is_some_and(|(query, _)| {
                    crate::report_cli::find_mission_index(missions, &query).is_ok()
                })
        })
    }

    /// Attach valid reports to a working copy under the missions lock. Keep
    /// invalid and unrelated files in place. Discard the copy if saving fails.
    pub fn stage_report_inbox(&self, missions: &mut [Mission]) -> InboxBatch {
        let mut files: Vec<_> = self.inbox_files().collect();
        files.sort();

        let mut batch = InboxBatch::default();
        for path in files {
            let Ok(raw) = fs::read_to_string(&path) else {
                continue;
            };
            let Ok((mission_query, report)) = crate::report_cli::parse_inbox_report_toml(&raw)
            else {
                continue;
            };
            if let Ok((_, added)) =
                crate::report_cli::attach_report_in_memory(missions, &mission_query, report)
            {
                batch.files.push((path, raw));
                batch.added += usize::from(added);
            }
        }
        batch
    }

    /// Re-reads only `missions.toml` to pick up external disk changes.
    pub fn load_missions(&self) -> Result<Vec<Mission>, String> {
        let mut warnings = Vec::new();
        let missions = load_vec_part(&self.missions_index_path(), &mut warnings)?
            .unwrap_or_default();
        if let Some(w) = warnings.into_iter().next() {
            return Err(w);
        }
        Ok(missions)
    }

    /// Atomically writes only `settings.toml`.
    pub fn save_settings(&self, settings: &AppSettings) -> Result<(), String> {
        toml_store::write_toml_atomic(&self.settings_path(), settings)
    }

    /// Atomically writes only `repos.toml`.
    pub fn save_repos(&self, repos: &[RepoProfile]) -> Result<(), String> {
        toml_store::write_toml_atomic(&self.repos_path(), &VecWrap { items: repos })
    }

    /// Atomically writes only `playbooks.toml`.
    pub fn save_playbooks(&self, playbooks: &[Playbook]) -> Result<(), String> {
        toml_store::write_toml_atomic(&self.playbooks_path(), &VecWrap { items: playbooks })
    }

    /// Atomically writes only `missions.toml`.
    pub fn save_missions(&self, missions: &[Mission]) -> Result<(), String> {
        toml_store::write_toml_atomic(&self.missions_index_path(), &VecWrap { items: missions })
    }

    /// Removes all persisted ShipDeck TOML stores, mission briefs, backups, lockfiles,
    /// and corrupt/temp artifacts inside `root_dir`, leaving unrelated files untouched.
    pub fn clear_all_data(&self) -> Result<(), String> {
        if !self.root_dir.exists() {
            return Ok(());
        }

        for path in self.store_paths() {
            remove_file_if_exists(&path)?;
        }
        for legacy in LEGACY_STORE_FILENAMES {
            remove_file_if_exists(&self.root_dir.join(legacy))?;
        }
        remove_file_if_exists(&self.missions_lock_path())?;
        remove_dir_if_exists(&self.root_dir.join("missions"))?;
        remove_dir_if_exists(&self.report_inbox_dir())?;
        remove_dir_if_exists(&self.root_dir.join(reference_images::DIR_NAME))?;
        remove_dir_if_exists(&self.backups_dir())?;

        let entries = fs::read_dir(&self.root_dir)
            .map_err(|e| format!("Failed to scan {}: {e}", self.root_dir.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| {
                format!("Failed to inspect entry in {}: {e}", self.root_dir.display())
            })?;
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if is_store_artifact_name(&name) {
                remove_file_if_exists(&entry.path())?;
            }
        }

        Ok(())
    }
}

fn is_store_artifact_name(name: &str) -> bool {
    STORE_FILENAMES
        .iter()
        .chain(LEGACY_STORE_FILENAMES.iter())
        .any(|store| {
            name.strip_prefix(store)
                .is_some_and(|rest| rest.starts_with(".bak."))
                || name
                    .strip_prefix('.')
                    .and_then(|rest| rest.strip_prefix(store))
                    .is_some_and(|rest| rest.starts_with('.') && rest.ends_with(".tmp"))
        })
}

fn remove_file_if_exists(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("Failed to remove {}: {err}", path.display())),
    }
}

fn remove_dir_if_exists(path: &Path) -> Result<(), String> {
    match fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("Failed to remove directory {}: {err}", path.display())),
    }
}

fn prune_old_daily_backups(backups_root: &Path, max_backups: usize) {
    let Ok(entries) = fs::read_dir(backups_root) else {
        return;
    };
    let mut dated: Vec<(Date, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|entry| {
            let name = entry.file_name();
            let date = Date::strptime("%Y-%m-%d", name.to_str()?).ok()?;
            Some((date, entry.path()))
        })
        .collect();

    if dated.len() <= max_backups {
        return;
    }

    dated.sort_by_key(|(date, _)| *date);
    let excess = dated.len() - max_backups;
    for (_, path) in &dated[..excess] {
        let _ = fs::remove_dir_all(path);
    }
}

#[derive(Serialize)]
struct VecWrap<'a, T> {
    items: &'a [T],
}

#[derive(Deserialize)]
#[serde(default)]
struct VecWrapOwned<T> {
    items: Vec<T>,
}

impl<T> Default for VecWrapOwned<T> {
    fn default() -> Self {
        Self { items: Vec::new() }
    }
}

fn load_part<T: serde::de::DeserializeOwned>(
    path: &Path,
    warnings: &mut Vec<String>,
) -> Result<Option<T>, String> {
    let (val, warn) = toml_store::load_toml_safe::<T>(path)?;
    if let Some(w) = warn {
        warnings.push(w);
    }
    Ok(val)
}

fn load_vec_part<T: serde::de::DeserializeOwned>(
    path: &Path,
    warnings: &mut Vec<String>,
) -> Result<Option<Vec<T>>, String> {
    let (val, warn) = toml_store::load_toml_safe::<VecWrapOwned<T>>(path)?;
    if let Some(w) = warn {
        warnings.push(w);
    }
    Ok(val.map(|w| w.items))
}
