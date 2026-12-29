use super::{AppData, DirtyStores, StorageManager, VecWrapOwned, reconcile, toml_store};
use crate::{model::Mission, report_cli};
use std::{fs, path::PathBuf};
use uuid::Uuid;

#[derive(Default)]
pub(crate) struct Inbox {
    pub(crate) added: usize,
    pub(crate) skipped: usize,
    accepted: Vec<(PathBuf, String)>,
}

impl Inbox {
    /// Never consume an inbox entry before the matching store commit.
    pub(crate) fn acknowledge(self) {
        for (path, original) in self.accepted {
            if fs::symlink_metadata(&path)
                .is_ok_and(|m| m.is_file() && m.len() == original.len() as u64)
                && fs::read_to_string(&path).is_ok_and(|s| s == original)
            {
                let _ = fs::remove_file(path);
            }
        }
    }
}

impl StorageManager {
    pub(crate) fn save_recovery_copy(&self, data: &AppData) -> Result<String, String> {
        let name = format!("conflict-{}.toml", Uuid::new_v4());
        toml_store::write_toml_atomic(&self.root_dir.join(&name), data)?;
        Ok(name)
    }

    pub(crate) fn snapshot(&self) -> Result<AppData, String> {
        use toml_store::read_strict;
        let mut data = AppData {
            settings: read_strict(&self.settings_path())?,
            repos: read_strict::<VecWrapOwned<_>>(&self.repos_path())?.items,
            playbooks: read_strict::<VecWrapOwned<_>>(&self.playbooks_path())?.items,
            missions: read_strict::<VecWrapOwned<_>>(&self.missions_index_path())?.items,
        };
        data.settings.ensure_builtin_open_targets();
        Ok(data)
    }

    /// Lock, reload, reconcile and save. No GUI state or notification changes
    /// until this succeeds. The lock is shared with MCP and the report CLI.
    pub(crate) fn sync_gui(
        &self,
        base: &AppData,
        local: &AppData,
        viewing: Option<Uuid>,
    ) -> Result<AppData, String> {
        self.with_missions_lock(|| {
            let disk = self.snapshot()?;
            let mut merged = reconcile::reconcile(base, local, &disk)?;
            let inbox = self.stage_inbox(&mut merged.missions);
            for m in &mut merged.missions {
                let previous = local.missions.iter().find(|old| old.id == m.id);
                if m.reports
                    .iter()
                    .any(|r| previous.is_none_or(|p| !p.reports.iter().any(|old| old.id == r.id)))
                {
                    m.has_unread_reports = viewing != Some(m.id);
                }
            }
            self.save_dirty(&merged, DirtyStores::diff(&merged, &disk))?;
            inbox.acknowledge();
            Ok(merged)
        })
    }

    pub(crate) fn stage_inbox(&self, missions: &mut [Mission]) -> Inbox {
        let mut batch = Inbox::default();
        let dir = self.report_inbox_dir();
        if !fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
            return batch;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            return batch;
        };
        let mut files: Vec<_> = entries
            .flatten()
            .filter(|e| {
                e.path()
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("toml"))
            })
            .collect();
        files.sort_by_key(|e| e.file_name());
        for entry in files {
            batch.skipped += 1;
            if !entry
                .metadata()
                .is_ok_and(|m| m.is_file() && m.len() <= 1024 * 1024)
            {
                continue;
            }
            let path = entry.path();
            let Ok(raw) = fs::read_to_string(&path) else {
                continue;
            };
            let Ok((target, report)) = report_cli::parse_inbox_report_toml(&raw) else {
                continue;
            };
            let Ok((_, added)) = report_cli::attach_report_in_memory(missions, &target, report)
            else {
                continue;
            };
            batch.accepted.push((path, raw));
            batch.skipped -= 1;
            batch.added += usize::from(added);
        }
        batch
    }
}
