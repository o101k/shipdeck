//! A local snapshot, taken on entry or on Refresh. Checkout changes stay in Tasks.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use egui::{RichText, ScrollArea, Ui};
use uuid::Uuid;

use super::find_in_page::{FindAxis, searchable_scroll_area};
use super::theme::{ThemeTokens, semibold_family};
use super::widgets::{
    ButtonTone, StyledButton, badge_pill, claim_form_entry_focus, enhance_standard_focus,
    section_card,
};
use crate::model::is_mission_group_done;
use crate::storage::AppData;

const MAX_PATHS: usize = 128;
const SCAN_BUDGET: Duration = Duration::from_secs(15);

struct TaskLink {
    id: Uuid,
    title: String,
    branch: String,
    pr: String,
}

#[derive(Default)]
struct Folder {
    name: String,
    tasks: Vec<TaskLink>,
}

// Keep labels and IDs only. Never clone a task's requirements, reports or screenshots.
fn folders(data: &AppData) -> BTreeMap<PathBuf, Folder> {
    let mut paths = BTreeMap::<PathBuf, Folder>::new();
    for repo in &data.repos {
        if let Some(path) = &repo.local_path {
            paths.entry(path.clone()).or_default().name = repo.name.clone();
        }
    }
    let mut groups = BTreeMap::new();
    for pass in &data.missions {
        groups
            .entry(pass.group_key())
            .or_insert_with(Vec::new)
            .push(pass);
    }
    for passes in groups.values() {
        if is_mission_group_done(passes.iter().copied()) {
            continue;
        }
        let Some(task) = passes
            .iter()
            .max_by_key(|m| (m.effective_pass_number(), m.created_at))
        else {
            continue;
        };
        let repo = task.resolve_repo(&data.repos);
        let Some(path) = task.effective_working_dir(repo) else {
            continue;
        };
        let name = repo
            .map(|r| r.name.as_str())
            .filter(|s| !s.is_empty())
            .or_else(|| task.attached_repo_display_name())
            .unwrap_or_default();
        if let Some(root) = &task.attached_repo_path {
            let folder = paths.entry(root.to_owned()).or_default();
            if folder.name.is_empty() {
                folder.name = name.to_owned();
            }
        }
        let folder = paths.entry(path.to_owned()).or_default();
        if folder.name.is_empty() {
            folder.name = name.to_owned();
        }
        folder.tasks.push(TaskLink {
            id: task.id,
            title: format!(
                "Open {} · Pass {}",
                task.display_label(&data.playbooks, "Task"),
                task.effective_pass_number()
            ),
            branch: task.branch.clone(),
            pr: task.pr_ref.clone(),
        });
    }
    paths.retain(|path, _| !path.as_os_str().is_empty());
    paths
}

struct Checkout {
    name: String,
    branch: String,
    path: PathBuf,
    status: &'static str,
    tasks: Vec<TaskLink>,
    search: String,
}

#[derive(Default)]
struct Snapshot {
    rows: Vec<Checkout>,
    limited: bool,
}

// Unlike the per-task inspection this needs neither a diff nor upstream history. Avoid
// optional index writes, interactive authentication, lazy fetches and fsmonitor hooks.
fn git(path: &Path, args: &[&str], deadline: Instant) -> Result<Vec<u8>, &'static str> {
    const LIMIT: u64 = 512 * 1024;
    let stop = deadline.min(Instant::now() + Duration::from_secs(3));
    if Instant::now() >= stop {
        return Err("Timed out");
    }
    let mut child = Command::new("git")
        .args([
            "--no-optional-locks",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
            "-C",
        ])
        .arg(path)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env_remove("GIT_DIR")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_CONFIG")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| "Git unavailable")?;
    let pipe = child.stdout.take().unwrap();
    // Drain the pipe concurrently so a full buffer cannot block the timeout.
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        pipe.take(LIMIT + 1).read_to_end(&mut bytes).map(|_| bytes)
    });
    while Instant::now() < stop {
        if reader.is_finished()
            && let Ok(Some(status)) = child.try_wait()
        {
            let bytes = reader
                .join()
                .ok()
                .and_then(Result::ok)
                .ok_or("Read failed")?;
            if bytes.len() > LIMIT as usize {
                return Err("Output too large");
            }
            return status.success().then_some(bytes).ok_or("Git check failed");
        }
        std::thread::sleep(Duration::from_millis(3));
    }
    let _ = child.kill();
    let _ = child.wait();
    Err("Timed out")
}

// Even a read-only status can invoke a configured clean/process command (including LFS).
// Disable those commands. Fail closed if Git actually needs one for a comparison.
fn status(path: &Path, deadline: Instant) -> Result<&'static str, &'static str> {
    if !path.join(".git").exists() {
        return Err("Missing checkout");
    }
    let keys = git(path, &["config", "--list", "--name-only", "-z"], deadline)?;
    let keys = std::str::from_utf8(&keys).map_err(|_| "Unreadable Git config")?;
    let mut options = Vec::new();
    for key in keys.split('\0').filter(|key| key.starts_with("filter.")) {
        if let Some((driver, "clean" | "process")) = key.rsplit_once('.') {
            if driver.contains('=') {
                return Err("Unsupported filter");
            }
            options.push(format!("{key}="));
            options.push(format!("{driver}.required=true"));
        }
    }
    let mut args: Vec<_> = options
        .iter()
        .flat_map(|key| ["-c", key.as_str()])
        .collect();
    args.extend([
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=normal",
        "--ignore-submodules=dirty",
    ]);
    let bytes = git(path, &args, deadline)?;
    Ok(if bytes.is_empty() { "Clean" } else { "Changes" })
}

fn scan(paths: BTreeMap<PathBuf, Folder>) -> Snapshot {
    let deadline = Instant::now() + SCAN_BUDGET;
    let mut rows = BTreeMap::<PathBuf, Checkout>::new();
    let mut limited = paths.len() > MAX_PATHS;
    // Resolve aliases once, off the UI thread, including macOS /tmp and /private/tmp.
    let mut known = BTreeMap::<PathBuf, Folder>::new();
    for (path, folder) in paths.into_iter().take(MAX_PATHS) {
        let key = path.canonicalize().unwrap_or(path);
        let entry = known.entry(key).or_default();
        if entry.name.is_empty() {
            entry.name = folder.name;
        }
        entry.tasks.extend(folder.tasks);
    }
    for (root, folder) in &known {
        if rows.contains_key(root) {
            continue;
        }
        if rows.len() >= MAX_PATHS || Instant::now() >= deadline {
            limited = true;
            break;
        }
        let result = match root.try_exists() {
            Ok(false) => Err("Missing folder"),
            Err(_) => Err("Unavailable"),
            Ok(true) if !root.join(".git").exists() => Err("No Git checkout"),
            Ok(true) => git(root, &["worktree", "list", "--porcelain", "-z"], deadline)
                .and_then(|bytes| String::from_utf8(bytes).map_err(|_| "Unreadable paths")),
        };
        if let Ok(list) = &result {
            for record in list.split("\0\0") {
                let mut fields = record.split('\0');
                let Some(raw) = fields.next().and_then(|s| s.strip_prefix("worktree ")) else {
                    continue;
                };
                if rows.len() >= MAX_PATHS || Instant::now() >= deadline {
                    limited = true;
                    break;
                }
                let path = PathBuf::from(raw);
                let path = path.canonicalize().unwrap_or(path);
                if rows.get(&path).is_some_and(|row| !row.branch.is_empty()) {
                    continue;
                }
                let branch = fields
                    .clone()
                    .find_map(|s| s.strip_prefix("branch refs/heads/"))
                    .unwrap_or("detached HEAD");
                let health = if fields.clone().any(|s| s.starts_with("prunable")) {
                    "Missing checkout"
                } else if fields.clone().any(|s| s == "bare") {
                    "Bare repo"
                } else {
                    status(&path, deadline).unwrap_or_else(|reason| reason)
                };
                rows.insert(
                    path.clone(),
                    Checkout {
                        name: folder.name.clone(),
                        branch: branch.into(),
                        path,
                        status: health,
                        tasks: Vec::new(),
                        search: String::new(),
                    },
                );
            }
        }
        if rows.len() < MAX_PATHS {
            rows.entry(root.clone()).or_insert_with(|| Checkout {
                name: folder.name.clone(),
                branch: String::new(),
                path: root.clone(),
                status: result.err().unwrap_or("Unlisted checkout"),
                tasks: Vec::new(),
                search: String::new(),
            });
        }
    }
    let mut rows: Vec<_> = rows.into_values().collect();
    for row in &mut rows {
        if let Some(folder) = known.remove(&row.path) {
            row.tasks = folder.tasks;
            row.tasks.sort_by(|a, b| a.title.cmp(&b.title));
        }
        if row.name.trim().is_empty() {
            row.name = row
                .path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
        }
        let mut text = format!(
            "{} {} {} {}",
            row.name,
            row.branch,
            row.path.display(),
            row.status
        );
        for task in &row.tasks {
            let _ = write!(text, " {} {} {}", task.title, task.branch, task.pr);
        }
        row.search = text.to_lowercase();
    }
    rows.sort_by(|a, b| (&a.name, &a.path).cmp(&(&b.name, &b.path)));
    Snapshot { rows, limited }
}

#[derive(Default)]
pub struct WorktreesState {
    snapshot: Option<Snapshot>,
    worker: Option<Receiver<Snapshot>>,
    filter: String,
    revision: u64,
    failed: bool,
    reopen: bool,
    copied: Option<(PathBuf, Instant)>,
}

impl WorktreesState {
    pub(crate) fn find_revision(&self) -> u64 {
        self.revision
    }

    pub(crate) fn on_open(&mut self) {
        self.snapshot = None;
        self.copied = None;
        self.failed = false;
        self.reopen = self.worker.is_some();
        self.revision = self.revision.wrapping_add(1);
    }

    fn update(&mut self, ctx: &egui::Context, data: &AppData) {
        if let Some(rx) = &self.worker {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => return,
                result if !self.reopen => {
                    self.failed = result.is_err();
                    self.snapshot = result.ok();
                    self.revision = self.revision.wrapping_add(1);
                }
                _ => {}
            }
            self.worker = None;
            self.reopen = false;
        }
        if self.snapshot.is_none() && !self.failed {
            let input = folders(data);
            let (tx, rx) = mpsc::channel();
            self.worker = Some(rx);
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(scan(input));
                ctx.request_repaint();
            });
        }
    }
}

pub fn render_worktrees(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    state: &mut WorktreesState,
    data: &AppData,
) -> Option<Uuid> {
    state.update(ui.ctx(), data);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Worktrees")
                .size(20.0)
                .family(semibold_family())
                .color(tokens.text_primary),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add_enabled(
                    state.worker.is_none(),
                    StyledButton::new(tokens, "Refresh", ButtonTone::Secondary),
                )
                .clicked()
            {
                state.on_open();
                state.update(ui.ctx(), data);
            }
        });
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let label = ui.label("Filter");
        let response = ui
            .add(
                egui::TextEdit::singleline(&mut state.filter)
                    .hint_text("Repo, branch, path, task or status")
                    .desired_width((ui.available_width() - 64.0).max(50.0)),
            )
            .labelled_by(label.id);
        enhance_standard_focus(ui, &response, 6, tokens);
        claim_form_entry_focus(ui, &response);
        let clear = !state.filter.is_empty()
            && ui
                .add(StyledButton::new(tokens, "Clear", ButtonTone::Ghost))
                .clicked();
        if clear {
            state.filter.clear();
            response.request_focus();
        }
        if clear || response.changed() {
            state.revision = state.revision.wrapping_add(1);
        }
    });
    ui.add_space(5.0);
    if state.failed {
        ui.colored_label(tokens.accent_coral, "Scan stopped. Refresh to try again.");
        return None;
    }
    let Some(snapshot) = &state.snapshot else {
        ui.label("Checking local worktrees…");
        return None;
    };
    if snapshot.limited {
        ui.colored_label(
            tokens.accent_amber,
            "Partial snapshot. Reached 128 paths or the 15-second scan limit.",
        );
    }
    if snapshot.rows.is_empty() {
        ui.label("Attach a local folder in Repos or in an active task to see its checkouts.");
        return None;
    }
    ui.label(
        RichText::new("Local snapshot · Latest active passes · Excludes edits inside submodules")
            .size(12.0)
            .color(tokens.text_secondary),
    );
    ui.add_space(4.0);
    let query = state.filter.to_lowercase();
    let mut selected = None;
    searchable_scroll_area(
        ScrollArea::vertical()
            .id_salt("worktrees")
            .auto_shrink([false, false]),
        ui,
        "worktrees",
        FindAxis::Vertical,
        |ui| {
            let mut matches = 0;
            for row in &snapshot.rows {
                if !query.split_whitespace().all(|q| row.search.contains(q)) {
                    continue;
                }
                matches += 1;
                ui.push_id(&row.path, |ui| {
                    section_card(ui, tokens, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            let color = match row.status {
                                "Clean" => tokens.accent_mint,
                                "Changes" => tokens.accent_amber,
                                _ => tokens.accent_coral,
                            };
                            badge_pill(ui, row.status, color);
                            ui.add(egui::Label::new(RichText::new(&row.name).strong()).truncate());
                            if !row.branch.is_empty() {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&row.branch).color(tokens.accent_sky),
                                    )
                                    .truncate(),
                                );
                            }
                        });
                        ui.horizontal(|ui| {
                            let copied = state.copied.as_ref().is_some_and(|(path, until)| {
                                *path == row.path && *until > Instant::now()
                            });
                            let label = if copied { "Copied" } else { "Copy path" };
                            if ui
                                .add(StyledButton::new(tokens, label, ButtonTone::Secondary))
                                .clicked()
                            {
                                ui.ctx().copy_text(row.path.display().to_string());
                                let delay = Duration::from_millis(1400);
                                state.copied = Some((row.path.clone(), Instant::now() + delay));
                                ui.ctx().request_repaint_after(delay);
                            }
                            ui.add(
                                egui::Label::new(
                                    RichText::new(row.path.display().to_string())
                                        .monospace()
                                        .color(tokens.text_secondary),
                                )
                                .truncate(),
                            );
                        });
                        for task in &row.tasks {
                            if ui.link(&task.title).clicked() {
                                selected = Some(task.id);
                            }
                            if !row.branch.is_empty()
                                && !task.branch.is_empty()
                                && task.branch != row.branch
                                && row.branch != "detached HEAD"
                            {
                                ui.colored_label(
                                    tokens.accent_amber,
                                    format!("Task expects {}", task.branch),
                                );
                            }
                        }
                    })
                });
                ui.add_space(6.0);
            }
            if matches == 0 {
                ui.label("No matching worktrees.");
            }
        },
    );
    selected
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Mission, RepoProfile};
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn shared_checkouts_link_only_the_latest_active_pass_per_task() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("missing");
        let repo = RepoProfile {
            name: "Project".into(),
            local_path: Some(folder.path().into()),
            ..Default::default()
        };
        let first = Mission {
            repo_id: Some(repo.id),
            ..Default::default()
        };
        let latest = Mission {
            series_id: Some(first.id),
            pass_number: 2,
            worktree_path: Some(path.clone()),
            ..Default::default()
        };
        let other = Mission {
            worktree_path: Some(path.clone()),
            ..Default::default()
        };
        let done = Mission {
            worktree_path: Some(path.clone()),
            mission_done: Some(true),
            ..Default::default()
        };
        let ids = [latest.id, other.id];
        let data = AppData {
            repos: vec![repo],
            missions: vec![latest, first, done, other],
            ..Default::default()
        };
        let snapshot = scan(folders(&data));
        assert_eq!(snapshot.rows.len(), 2);
        let missing = snapshot.rows.iter().find(|r| r.path == path).unwrap();
        assert_eq!(missing.status, "Missing folder");
        assert_eq!(missing.tasks.len(), 2);
        assert!(missing.tasks.iter().all(|t| ids.contains(&t.id)));
        let main = snapshot.rows.iter().find(|r| r.name == "Project").unwrap();
        assert_eq!(main.status, "No Git checkout");
        assert!(main.tasks.is_empty());
    }

    #[test]
    fn real_git_detects_linked_changes_and_preserves_local_work() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let main = root.join("project");
        let linked = root.join("topic branch");
        std::fs::create_dir(&main).unwrap();
        let run = |args: &[&str]| {
            let output = Command::new("git")
                .current_dir(&main)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("HOME", &root)
                .args([
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.invalid",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        };
        run(&["init", "--initial-branch=main"]);
        std::fs::write(main.join(".gitattributes"), "*.dat filter=example").unwrap();
        std::fs::write(main.join("file.dat"), "initial").unwrap();
        run(&["add", "."]);
        run(&["commit", "-m", "fixture"]);
        run(&["worktree", "add", "-b", "feature", "../topic branch"]);
        std::fs::write(linked.join("unsaved.txt"), "keep").unwrap();
        let data = AppData {
            repos: vec![RepoProfile {
                local_path: Some(main.clone()),
                ..Default::default()
            }],
            missions: vec![Mission {
                attached_repo_path: Some(main.clone()),
                worktree_path: Some(linked.clone()),
                ..Default::default()
            }],
            ..Default::default()
        };
        let snapshot = scan(folders(&data));
        assert_eq!(snapshot.rows.len(), 2);
        let row = |branch: &str| snapshot.rows.iter().find(|r| r.branch == branch).unwrap();
        assert_eq!(row("main").status, "Clean");
        assert_eq!(row("feature").status, "Changes");
        assert_eq!(row("feature").tasks[0].id, data.missions[0].id);
        assert_eq!(
            std::fs::read_to_string(linked.join("unsaved.txt")).unwrap(),
            "keep"
        );
        run(&["config", "filter.example.clean", "touch executed && cat"]);
        std::fs::write(linked.join("file.dat"), "changed").unwrap();
        let _ = scan(folders(&data));
        assert!(!linked.join("executed").exists());
        std::fs::rename(&linked, root.join("moved")).unwrap();
        let snapshot = scan(folders(&data));
        assert!(
            snapshot
                .rows
                .iter()
                .any(|r| r.path == linked && r.status == "Missing checkout")
        );
    }

    #[test]
    fn narrow_view_filters_and_opens_the_correct_pass() {
        let root = tempfile::tempdir().unwrap();
        let task = Mission {
            title: "API review".into(),
            pass_number: 3,
            pr_ref: "AB-123".into(),
            worktree_path: Some(root.path().join("topic")),
            ..Default::default()
        };
        let id = task.id;
        let path = task.worktree_path.as_ref().unwrap().display().to_string();
        let data = AppData {
            missions: vec![task],
            ..Default::default()
        };
        let state = WorktreesState {
            snapshot: Some(scan(folders(&data))),
            filter: "ab-123 Review".into(),
            ..Default::default()
        };
        let mut fonts = false;
        let mut h = Harness::builder()
            .with_size(egui::vec2(330.0, 450.0))
            .with_accessibility_check(true)
            .build_ui_state(
                move |ui, (view, selected)| {
                    if !fonts {
                        crate::ui::theme::install_fonts(ui.ctx());
                        fonts = true;
                    }
                    if let Some(id) = render_worktrees(ui, &ThemeTokens::dark(), view, &data) {
                        *selected = Some(id);
                    }
                },
                (state, None),
            );
        h.run();
        h.get_by_label("Copy path").click();
        let mut copied = false;
        for _ in 0..4 {
            h.step();
            copied |= h.output().platform_output.commands.iter().any(
                |command| matches!(command, egui::OutputCommand::CopyText(text) if text == &path),
            );
        }
        assert!(copied);
        h.get_by_label("Open API review · Pass 3").click();
        h.run();
        assert_eq!(h.state().1, Some(id));
        h.state_mut().0.filter = "no match".into();
        h.run();
        assert!(h.query_by_label("No matching worktrees.").is_some());
        h.get_by_label("Clear").click();
        h.run();
        assert!(h.query_by_label("Open API review · Pass 3").is_some());
    }
}
