use std::fs;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use crate::model::{
    AppSettings, DailyStats, Mission, OrchestrationTemplate, RepoProfile, SubagentBlueprint,
};
use crate::presets;

pub mod mission_writer;
pub mod toml_store;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AppData {
    pub settings: AppSettings,
    pub stats: DailyStats,
    pub repos: Vec<RepoProfile>,
    pub templates: Vec<OrchestrationTemplate>,
    pub blueprints: Vec<SubagentBlueprint>,
    pub missions: Vec<Mission>,
}

#[derive(Debug, Clone)]
pub struct StorageManager {
    root_dir: PathBuf,
}

impl StorageManager {
    /// Creates a `StorageManager` using platform-standard directories via `directories::ProjectDirs`.
    pub fn new() -> Result<Self, String> {
        let dirs = ProjectDirs::from("dev", "o101k", "SquadDeck")
            .ok_or_else(|| "Unable to resolve platform config/data directory".to_string())?;
        Ok(Self {
            root_dir: dirs.data_local_dir().to_path_buf(),
        })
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

    pub fn settings_path(&self) -> PathBuf {
        self.root_dir.join("settings.toml")
    }

    pub fn stats_path(&self) -> PathBuf {
        self.root_dir.join("stats.toml")
    }

    pub fn repos_path(&self) -> PathBuf {
        self.root_dir.join("repos.toml")
    }

    pub fn templates_path(&self) -> PathBuf {
        self.root_dir.join("templates.toml")
    }

    pub fn blueprints_path(&self) -> PathBuf {
        self.root_dir.join("blueprints.toml")
    }

    pub fn missions_index_path(&self) -> PathBuf {
        self.root_dir.join("missions.toml")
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

        let existing_any = [
            self.settings_path(),
            self.stats_path(),
            self.repos_path(),
            self.templates_path(),
            self.blueprints_path(),
            self.missions_index_path(),
        ]
        .iter()
        .any(|p| p.exists());

        if !existing_any {
            let seeded = presets::seed_initial_data();
            self.save_all(&seeded)?;
            return Ok((seeded, Vec::new()));
        }

        let mut warnings = Vec::new();
        let seed_defaults = presets::seed_initial_data();

        let settings = load_part(&self.settings_path(), &mut warnings)?
            .unwrap_or_else(|| seed_defaults.settings.clone());
        let stats = load_part(&self.stats_path(), &mut warnings)?
            .unwrap_or_else(|| seed_defaults.stats.clone());
        let repos = load_vec_part(&self.repos_path(), &mut warnings)?
            .unwrap_or_else(|| seed_defaults.repos.clone());
        let templates = load_vec_part(&self.templates_path(), &mut warnings)?
            .unwrap_or_else(|| seed_defaults.templates.clone());
        let blueprints = load_vec_part(&self.blueprints_path(), &mut warnings)?
            .unwrap_or_else(|| seed_defaults.blueprints.clone());
        let missions = load_vec_part(&self.missions_index_path(), &mut warnings)?
            .unwrap_or_default();

        Ok((
            AppData {
                settings,
                stats,
                repos,
                templates,
                blueprints,
                missions,
            },
            warnings,
        ))
    }

    /// Saves all TOML files atomically.
    pub fn save_all(&self, data: &AppData) -> Result<(), String> {
        toml_store::write_toml_atomic(&self.settings_path(), &data.settings)?;
        toml_store::write_toml_atomic(&self.stats_path(), &data.stats)?;
        toml_store::write_toml_atomic(
            &self.repos_path(),
            &VecWrap {
                items: &data.repos,
            },
        )?;
        toml_store::write_toml_atomic(
            &self.templates_path(),
            &VecWrap {
                items: &data.templates,
            },
        )?;
        toml_store::write_toml_atomic(
            &self.blueprints_path(),
            &VecWrap {
                items: &data.blueprints,
            },
        )?;
        toml_store::write_toml_atomic(
            &self.missions_index_path(),
            &VecWrap {
                items: &data.missions,
            },
        )?;
        Ok(())
    }

    /// Directory holding the background MCP server's state file and logs.
    pub fn mcp_dir(&self) -> PathBuf {
        self.root_dir.join("mcp")
    }

    /// Re-reads only `missions.toml` + `stats.toml` (used to pick up changes made by the MCP server).
    pub fn load_missions_and_stats(&self) -> Result<(Vec<Mission>, DailyStats), String> {
        let mut warnings = Vec::new();
        let missions = load_vec_part(&self.missions_index_path(), &mut warnings)?
            .unwrap_or_default();
        let stats = load_part(&self.stats_path(), &mut warnings)?.unwrap_or_default();
        if let Some(w) = warnings.into_iter().next() {
            return Err(w);
        }
        Ok((missions, stats))
    }

    /// Atomically writes only `missions.toml`.
    pub fn save_missions(&self, missions: &[Mission]) -> Result<(), String> {
        toml_store::write_toml_atomic(&self.missions_index_path(), &VecWrap { items: missions })
    }

    /// Atomically writes only `stats.toml`.
    pub fn save_stats(&self, stats: &DailyStats) -> Result<(), String> {
        toml_store::write_toml_atomic(&self.stats_path(), stats)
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
