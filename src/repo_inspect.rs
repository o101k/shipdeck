use std::ffi::OsStr;
use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::model::{Mission, RepoCommands, RepoProfile};

/// A detected git checkout (either the main working tree or a linked `git worktree`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedWorktree {
    /// Path to the checkout working directory on disk.
    pub path: PathBuf,
    /// Checked-out branch name (e.g. `feat/attach-local-repo`), or `None` if HEAD is detached.
    pub branch: Option<String>,
    /// Short commit SHA (7 chars) when HEAD is detached, if readable.
    pub detached_head: Option<String>,
    /// `true` for the main repository checkout; `false` for a linked `git worktree`.
    pub is_main: bool,
    /// `true` when this checkout matches the folder the user attached.
    pub is_attached_folder: bool,
    /// Worktree admin entry name under `.git/worktrees/<name>` for linked worktrees.
    pub worktree_name: Option<String>,
}

impl DetectedWorktree {
    /// Human-readable branch or detached HEAD label (e.g. `feat/auth` or `detached @ b2a7efc`).
    pub fn branch_label(&self) -> String {
        if let Some(branch) = &self.branch {
            branch.clone()
        } else if let Some(sha) = &self.detached_head {
            format!("detached @ {sha}")
        } else {
            "detached HEAD".to_string()
        }
    }

    /// Raw branch name or short detached SHA suitable for persisting in `Mission.branch`.
    pub fn mission_branch_value(&self) -> String {
        if let Some(branch) = &self.branch {
            branch.clone()
        } else if let Some(sha) = &self.detached_head {
            sha.clone()
        } else {
            String::new()
        }
    }

    /// Returns `true` if HEAD is detached (not on a named branch).
    pub fn is_detached(&self) -> bool {
        self.branch.is_none()
    }
}

/// Complete read-only git workspace inspection for an attached local folder.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GitWorkspaceInfo {
    /// Human-friendly repository or folder name (prefers main repo root name for worktrees).
    pub repo_name: String,
    /// `true` when the attached folder resides inside a git repository.
    pub is_git_repo: bool,
    /// Main repository checkout root directory (when inside a non-bare git repo).
    pub main_repo_root: Option<PathBuf>,
    /// Detected default base branch (e.g. `main` or `master`).
    pub default_base_branch: Option<String>,
    /// All existing checkouts on disk (main checkout first, then linked worktrees sorted stably).
    pub worktrees: Vec<DetectedWorktree>,
    /// Index into `worktrees` matching the exact folder the user attached, if any.
    pub attached_checkout_idx: Option<usize>,
    /// Read-only inspection of the attached checkout (`AGENTS.md`, stack, commands, CI workflows).
    pub repo_inspection: RepoInspection,
}

impl GitWorkspaceInfo {
    /// Returns the checkout matching the attached folder, falling back to the first detected checkout.
    pub fn default_checkout(&self) -> Option<&DetectedWorktree> {
        self.attached_checkout_idx
            .and_then(|idx| self.worktrees.get(idx))
            .or_else(|| self.worktrees.first())
    }

    /// Attaches this inspected workspace to `mission`, selecting `selected_checkout_idx`
    /// (or the default checkout matching the attached folder) when git checkouts exist.
    pub fn apply_to_mission(
        &self,
        mission: &mut Mission,
        attached_input_path: &Path,
        selected_checkout_idx: Option<usize>,
    ) {
        let root_path = self
            .main_repo_root
            .clone()
            .unwrap_or_else(|| lexical_normalize(attached_input_path));
        mission.attached_repo_path = Some(root_path);
        mission.attached_repo_name = self.repo_name.clone();

        let checkout = selected_checkout_idx
            .and_then(|idx| self.worktrees.get(idx))
            .or_else(|| self.default_checkout());

        if let Some(wt) = checkout {
            self.apply_checkout_to_mission(mission, wt);
        } else {
            mission.worktree_path = None;
            mission.branch.clear();
            mission.base_branch.clear();
            mission.attached_is_detached = false;
            mission.attached_agents_files = self.repo_inspection.agents_files.clone();
            mission.attached_tech_stack = self.repo_inspection.tech_stack.clone();
            mission.attached_ci_workflows = self.repo_inspection.ci_workflows.clone();
        }
    }

    /// Updates `mission` to target a specific detected checkout (`main` or a linked `worktree`)
    /// from this workspace, refreshing detected repo metadata from that checkout's directory.
    pub fn apply_checkout_to_mission(&self, mission: &mut Mission, checkout: &DetectedWorktree) {
        if mission.attached_repo_path.is_none() {
            mission.attached_repo_path = self
                .main_repo_root
                .clone()
                .or_else(|| Some(checkout.path.clone()));
        }
        if mission.attached_repo_name.trim().is_empty() {
            mission.attached_repo_name = self.repo_name.clone();
        }

        mission.worktree_path = if checkout.is_main {
            None
        } else {
            Some(checkout.path.clone())
        };
        mission.branch = checkout.mission_branch_value();
        mission.attached_is_detached = checkout.is_detached();

        if let Some(default_base) = &self.default_base_branch {
            if !default_base.is_empty() && default_base != &mission.branch {
                mission.base_branch = default_base.clone();
            } else {
                mission.base_branch.clear();
            }
        } else {
            mission.base_branch.clear();
        }

        let inspected = inspect_local_repo(&checkout.path)
            .unwrap_or_else(|_| self.repo_inspection.clone());
        mission.attached_agents_files = inspected.agents_files;
        mission.attached_tech_stack = inspected.tech_stack;
        mission.attached_ci_workflows = inspected.ci_workflows;
    }

    /// Returns the index in `self.worktrees` currently selected on `mission`, if any.
    pub fn selected_checkout_index(&self, mission: &Mission) -> Option<usize> {
        if let Some(wt_path) = &mission.worktree_path {
            if let Some(idx) = self
                .worktrees
                .iter()
                .position(|w| !w.is_main && paths_match(&w.path, wt_path))
            {
                return Some(idx);
            }
            return self
                .worktrees
                .iter()
                .position(|w| paths_match(&w.path, wt_path));
        }
        if let Some(attached) = &mission.attached_repo_path {
            if let Some(idx) = self
                .worktrees
                .iter()
                .position(|w| w.is_main && paths_match(&w.path, attached))
            {
                return Some(idx);
            }
            if let Some(idx) = self.worktrees.iter().position(|w| w.is_main) {
                return Some(idx);
            }
            return self
                .worktrees
                .iter()
                .position(|w| paths_match(&w.path, attached));
        }
        None
    }
}

/// Read-only inspection summary of a local repository directory.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RepoInspection {
    pub repo_name: Option<String>,
    pub default_base_branch: Option<String>,
    pub has_agents_md: bool,
    pub agents_files: Vec<String>,
    pub tech_stack: Vec<String>,
    pub commands: RepoCommands,
    pub ci_workflows: Vec<String>,
}

impl RepoInspection {
    /// Applies detected defaults to `repo` without overwriting fields the user already configured.
    /// Returns a human-readable summary of what was detected.
    pub fn apply_to_repo(&self, repo: &mut RepoProfile) -> Vec<String> {
        let mut applied = Vec::new();

        if repo.name.trim().is_empty()
            && let Some(name) = &self.repo_name
        {
            repo.name = name.clone();
            if repo.slug.trim().is_empty() || repo.slug.starts_with("new-repo-") {
                repo.slug = slugify(name);
            }
            applied.push(format!("name `{name}`"));
        }

        if repo.default_base_branch.trim().is_empty()
            && let Some(branch) = &self.default_base_branch
        {
            repo.default_base_branch = branch.clone();
            applied.push(format!("base branch `{branch}`"));
        }

        if self.has_agents_md && !repo.has_agents_md {
            repo.has_agents_md = true;
            applied.push(format!("detected {}", self.agents_files.join(", ")));
        }

        let mut added_stack = 0usize;
        for tag in &self.tech_stack {
            if !repo
                .tech_stack
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(tag))
            {
                repo.tech_stack.push(tag.clone());
                added_stack += 1;
            }
        }
        if added_stack > 0 {
            applied.push(format!("{added_stack} stack tag(s)"));
        }

        let mut added_cmds = 0usize;
        if repo.commands.test.trim().is_empty() && !self.commands.test.is_empty() {
            repo.commands.test = self.commands.test.clone();
            added_cmds += 1;
        }
        if repo.commands.lint.trim().is_empty() && !self.commands.lint.is_empty() {
            repo.commands.lint = self.commands.lint.clone();
            added_cmds += 1;
        }
        if repo.commands.typecheck.trim().is_empty() && !self.commands.typecheck.is_empty() {
            repo.commands.typecheck = self.commands.typecheck.clone();
            added_cmds += 1;
        }
        if repo.commands.build.trim().is_empty() && !self.commands.build.is_empty() {
            repo.commands.build = self.commands.build.clone();
            added_cmds += 1;
        }
        if added_cmds > 0 {
            applied.push(format!("{added_cmds} command(s)"));
        }

        if repo.verification_notes.trim().is_empty() && !self.ci_workflows.is_empty() {
            repo.verification_notes = format!(
                "Match CI checks defined in {}.",
                self.ci_workflows.join(", ")
            );
            applied.push(format!("{} CI workflow(s)", self.ci_workflows.len()));
        }

        applied
    }
}

/// Inspects a local repository directory read-only (no subprocesses) to detect stack,
/// default branch, `AGENTS.md`/`CLAUDE.md`, CI workflows, and standard verification commands.
pub fn inspect_local_repo(dir: &Path) -> Result<RepoInspection, String> {
    if !dir.is_dir() {
        return Err(format!("Directory does not exist: {}", dir.display()));
    }

    let mut info = RepoInspection {
        repo_name: dir
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        default_base_branch: detect_git_default_branch(dir),
        ..Default::default()
    };

    // Detect existing agent instruction files
    for rel in [
        "AGENTS.md",
        "CLAUDE.md",
        ".github/copilot-instructions.md",
    ] {
        if dir.join(rel).is_file() {
            info.has_agents_md = true;
            info.agents_files.push(rel.to_string());
        }
    }
    if dir.join(".cursor/rules").is_dir() {
        info.has_agents_md = true;
        info.agents_files.push(".cursor/rules/".to_string());
    }

    // Detect Rust (Cargo.toml)
    if dir.join("Cargo.toml").is_file() {
        push_unique(&mut info.tech_stack, "Rust");
        set_if_empty(&mut info.commands.test, "cargo test");
        set_if_empty(&mut info.commands.lint, "cargo clippy --all-targets -- -D warnings");
        set_if_empty(&mut info.commands.build, "cargo check --all-targets");
    }

    // Detect JS/TS (package.json)
    if let Ok(pkg_raw) = fs::read_to_string(dir.join("package.json")) {
        if dir.join("tsconfig.json").is_file() || pkg_raw.contains("\"typescript\"") {
            push_unique(&mut info.tech_stack, "TypeScript");
        } else {
            push_unique(&mut info.tech_stack, "JavaScript");
        }
        if pkg_raw.contains("\"react\"") {
            push_unique(&mut info.tech_stack, "React");
        }
        if pkg_raw.contains("\"next\"") {
            push_unique(&mut info.tech_stack, "Next.js");
        }
        if pkg_raw.contains("\"vue\"") {
            push_unique(&mut info.tech_stack, "Vue");
        }
        if pkg_raw.contains("\"svelte\"") {
            push_unique(&mut info.tech_stack, "Svelte");
        }

        let pm = if dir.join("pnpm-lock.yaml").is_file() {
            "pnpm"
        } else if dir.join("yarn.lock").is_file() {
            "yarn"
        } else if dir.join("bun.lockb").is_file() || dir.join("bun.lock").is_file() {
            "bun"
        } else {
            "npm"
        };
        let run = if pm == "npm" { "npm run" } else { pm };

        if has_package_script(&pkg_raw, "test") {
            let cmd = if pm == "npm" {
                "npm test".to_string()
            } else {
                format!("{pm} test")
            };
            set_if_empty(&mut info.commands.test, &cmd);
        }
        if has_package_script(&pkg_raw, "lint") {
            set_if_empty(&mut info.commands.lint, &format!("{run} lint"));
        }
        if has_package_script(&pkg_raw, "typecheck") {
            set_if_empty(&mut info.commands.typecheck, &format!("{run} typecheck"));
        }
        if has_package_script(&pkg_raw, "build") {
            set_if_empty(&mut info.commands.build, &format!("{run} build"));
        }
    }

    // Detect Python
    if dir.join("pyproject.toml").is_file() || dir.join("requirements.txt").is_file() {
        push_unique(&mut info.tech_stack, "Python");
        if dir.join("pyproject.toml").is_file() {
            set_if_empty(&mut info.commands.test, "pytest");
        }
    }

    // Detect Go
    if dir.join("go.mod").is_file() {
        push_unique(&mut info.tech_stack, "Go");
        set_if_empty(&mut info.commands.test, "go test ./...");
        set_if_empty(&mut info.commands.build, "go build ./...");
    }

    // Detect Ruby / Swift / Java / Docker
    if dir.join("Gemfile").is_file() {
        push_unique(&mut info.tech_stack, "Ruby");
    }
    if dir.join("Package.swift").is_file() {
        push_unique(&mut info.tech_stack, "Swift");
    }
    if dir.join("pom.xml").is_file()
        || dir.join("build.gradle").is_file()
        || dir.join("build.gradle.kts").is_file()
    {
        push_unique(&mut info.tech_stack, "JVM");
    }
    if dir.join("Dockerfile").is_file() {
        push_unique(&mut info.tech_stack, "Docker");
    }

    // Detect GitHub Actions workflows
    let workflows_dir = dir.join(".github/workflows");
    if let Ok(entries) = fs::read_dir(&workflows_dir) {
        let mut names: Vec<String> = entries
            .filter_map(Result::ok)
            .filter_map(|e| {
                let name = e.file_name().to_str()?.to_string();
                if name.ends_with(".yml") || name.ends_with(".yaml") {
                    Some(format!(".github/workflows/{name}"))
                } else {
                    None
                }
            })
            .collect();
        names.sort();
        info.ci_workflows = names;
    }

    Ok(info)
}

/// Inspects a local directory read-only (no subprocesses) to detect whether it is a git repo,
/// its main checkout, any linked git worktrees, current branch / detached HEAD, default base
/// branch, and repository metadata (`AGENTS.md`, stack, commands, CI workflows).
pub fn inspect_git_workspace(dir: &Path) -> Result<GitWorkspaceInfo, String> {
    if !dir.is_dir() {
        return Err(format!("Directory does not exist: {}", dir.display()));
    }

    let normalized_input = lexical_normalize(dir);
    let fallback_name = dir_display_name(&normalized_input);

    let Some(checkout_root) = find_git_checkout_root(&normalized_input) else {
        let repo_inspection = inspect_local_repo(&normalized_input)?;
        return Ok(GitWorkspaceInfo {
            repo_name: repo_inspection.repo_name.clone().unwrap_or(fallback_name),
            is_git_repo: false,
            main_repo_root: None,
            default_base_branch: None,
            worktrees: Vec::new(),
            attached_checkout_idx: None,
            repo_inspection,
        });
    };

    let Some(git_dir) = resolve_git_dir(&checkout_root) else {
        let repo_inspection = inspect_local_repo(&checkout_root)?;
        return Ok(GitWorkspaceInfo {
            repo_name: repo_inspection.repo_name.clone().unwrap_or(fallback_name),
            is_git_repo: false,
            main_repo_root: None,
            default_base_branch: None,
            worktrees: Vec::new(),
            attached_checkout_idx: None,
            repo_inspection,
        });
    };

    let common_git_dir = resolve_common_git_dir(&git_dir);
    let main_repo_root = if common_git_dir.file_name() == Some(OsStr::new(".git")) {
        common_git_dir
            .parent()
            .filter(|p| p.is_dir())
            .map(lexical_normalize)
    } else {
        None
    };

    let repo_name = main_repo_root
        .as_deref()
        .map(dir_display_name)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| dir_display_name(&checkout_root));

    let default_base_branch = detect_default_base_branch_from_common(&common_git_dir);

    let mut worktrees = Vec::new();

    if let Some(main_root) = &main_repo_root {
        let (branch, detached_head) = parse_git_head(&common_git_dir);
        worktrees.push(DetectedWorktree {
            path: main_root.clone(),
            branch,
            detached_head,
            is_main: true,
            is_attached_folder: paths_match(main_root, &checkout_root),
            worktree_name: None,
        });
    }

    let mut linked = Vec::new();
    let wt_admin_root = common_git_dir.join("worktrees");
    if let Ok(entries) = fs::read_dir(&wt_admin_root) {
        for entry in entries.filter_map(Result::ok) {
            let wt_admin_dir = entry.path();
            if !wt_admin_dir.is_dir() {
                continue;
            }
            let Ok(raw_gitdir) = fs::read_to_string(wt_admin_dir.join("gitdir")) else {
                continue;
            };
            let trimmed = raw_gitdir.trim();
            if trimmed.is_empty() {
                continue;
            }
            let gitfile_path = resolve_relative_path(&wt_admin_dir, Path::new(trimmed));
            let Some(wt_root) = gitfile_path.parent().map(lexical_normalize) else {
                continue;
            };
            if !wt_root.is_dir() {
                continue;
            }
            if main_repo_root
                .as_ref()
                .is_some_and(|main_root| paths_match(main_root, &wt_root))
            {
                continue;
            }
            if linked
                .iter()
                .any(|existing: &DetectedWorktree| paths_match(&existing.path, &wt_root))
            {
                continue;
            }
            let (branch, detached_head) = parse_git_head(&wt_admin_dir);
            let worktree_name = entry
                .file_name()
                .to_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            linked.push(DetectedWorktree {
                is_attached_folder: paths_match(&wt_root, &checkout_root),
                path: wt_root,
                branch,
                detached_head,
                is_main: false,
                worktree_name,
            });
        }
    }

    linked.sort_by(|a, b| {
        a.branch_label()
            .to_ascii_lowercase()
            .cmp(&b.branch_label().to_ascii_lowercase())
            .then_with(|| a.path.cmp(&b.path))
    });
    worktrees.extend(linked);

    // Ensure the attached checkout is represented even in unusual layouts (e.g. submodule/bare).
    if !worktrees.iter().any(|w| w.is_attached_folder) {
        let (branch, detached_head) = parse_git_head(&git_dir);
        worktrees.push(DetectedWorktree {
            path: checkout_root.clone(),
            branch,
            detached_head,
            is_main: main_repo_root.is_none(),
            is_attached_folder: true,
            worktree_name: None,
        });
    }

    let attached_checkout_idx = worktrees
        .iter()
        .position(|w| w.is_attached_folder)
        .or_else(|| (!worktrees.is_empty()).then_some(0));

    let repo_inspection = inspect_local_repo(&checkout_root).unwrap_or_default();

    Ok(GitWorkspaceInfo {
        repo_name,
        is_git_repo: true,
        main_repo_root,
        default_base_branch,
        worktrees,
        attached_checkout_idx,
        repo_inspection,
    })
}

fn find_git_checkout_root(dir: &Path) -> Option<PathBuf> {
    for ancestor in dir.ancestors() {
        let git_entry = ancestor.join(".git");
        if git_entry.is_dir() || git_entry.is_file() {
            return Some(lexical_normalize(ancestor));
        }
    }
    None
}

fn resolve_git_dir(checkout_root: &Path) -> Option<PathBuf> {
    let git_entry = checkout_root.join(".git");
    if git_entry.is_dir() {
        Some(lexical_normalize(&git_entry))
    } else if git_entry.is_file() {
        let raw = fs::read_to_string(&git_entry).ok()?;
        let rel = raw.trim().strip_prefix("gitdir:")?.trim();
        if rel.is_empty() {
            return None;
        }
        Some(resolve_relative_path(checkout_root, Path::new(rel)))
    } else {
        None
    }
}

fn resolve_common_git_dir(git_dir: &Path) -> PathBuf {
    if let Ok(commondir) = fs::read_to_string(git_dir.join("commondir")) {
        let trimmed = commondir.trim();
        if !trimmed.is_empty() {
            return resolve_relative_path(git_dir, Path::new(trimmed));
        }
    }
    lexical_normalize(git_dir)
}

fn parse_git_head(git_dir: &Path) -> (Option<String>, Option<String>) {
    let Ok(raw) = fs::read_to_string(git_dir.join("HEAD")) else {
        return (None, None);
    };
    let trimmed = raw.trim();
    if let Some(branch) = trimmed
        .strip_prefix("ref: refs/heads/")
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return (Some(branch.to_string()), None);
    }
    if let Some(other_ref) = trimmed
        .strip_prefix("ref: ")
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return (Some(other_ref.to_string()), None);
    }
    if trimmed.len() >= 7 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return (None, Some(trimmed[..7].to_string()));
    }
    (None, None)
}

fn detect_default_base_branch_from_common(common_git_dir: &Path) -> Option<String> {
    if let Ok(raw) = fs::read_to_string(common_git_dir.join("refs/remotes/origin/HEAD"))
        && let Some(branch) = raw
            .trim()
            .strip_prefix("ref: refs/remotes/origin/")
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        return Some(branch.to_string());
    }

    for candidate in ["main", "master"] {
        if common_git_dir
            .join("refs/remotes/origin")
            .join(candidate)
            .is_file()
            || common_git_dir.join("refs/heads").join(candidate).is_file()
        {
            return Some(candidate.to_string());
        }
    }

    if let Ok(packed) = fs::read_to_string(common_git_dir.join("packed-refs")) {
        for candidate in ["main", "master"] {
            let remote_ref = format!("refs/remotes/origin/{candidate}");
            let head_ref = format!("refs/heads/{candidate}");
            if packed.lines().any(|line| {
                let line = line.trim();
                !line.starts_with('#')
                    && !line.starts_with('^')
                    && (line.ends_with(&remote_ref) || line.ends_with(&head_ref))
            }) {
                return Some(candidate.to_string());
            }
        }
    }

    None
}

fn resolve_relative_path(base: &Path, candidate: &Path) -> PathBuf {
    if candidate.is_absolute() {
        lexical_normalize(candidate)
    } else {
        lexical_normalize(&base.join(candidate))
    }
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(
                    out.components().next_back(),
                    None | Some(Component::RootDir | Component::Prefix(_) | Component::ParentDir)
                ) {
                    out.pop();
                } else if out.as_os_str().is_empty() {
                    out.push(comp.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

pub(crate) fn paths_match(a: &Path, b: &Path) -> bool {
    if let (Ok(ca), Ok(cb)) = (fs::canonicalize(a), fs::canonicalize(b)) {
        return ca == cb;
    }
    lexical_normalize(a) == lexical_normalize(b)
}

fn dir_display_name(path: &Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| path.display().to_string())
}

fn detect_git_default_branch(dir: &Path) -> Option<String> {
    let git_entry = dir.join(".git");
    let git_dir = if git_entry.is_dir() {
        git_entry
    } else if git_entry.is_file() {
        let raw = fs::read_to_string(&git_entry).ok()?;
        let rel = raw.trim().strip_prefix("gitdir:")?.trim();
        let candidate = Path::new(rel);
        if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            dir.join(candidate)
        }
    } else {
        return None;
    };

    // Prefer refs/remotes/origin/HEAD if present
    let origin_head = git_dir.join("refs/remotes/origin/HEAD");
    if let Ok(raw) = fs::read_to_string(&origin_head)
        && let Some(branch) = raw
            .trim()
            .strip_prefix("ref: refs/remotes/origin/")
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        return Some(branch.to_string());
    }

    // Fallback to common gitdir (for worktrees) or local HEAD
    if let Ok(commondir) = fs::read_to_string(git_dir.join("commondir")) {
        let common_path = git_dir.join(commondir.trim());
        if let Ok(raw) = fs::read_to_string(common_path.join("refs/remotes/origin/HEAD"))
            && let Some(branch) = raw
                .trim()
                .strip_prefix("ref: refs/remotes/origin/")
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            return Some(branch.to_string());
        }
    }

    if let Ok(raw) = fs::read_to_string(git_dir.join("HEAD"))
        && let Some(branch) = raw
            .trim()
            .strip_prefix("ref: refs/heads/")
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        return Some(branch.to_string());
    }

    None
}

fn has_package_script(pkg_json: &str, script_name: &str) -> bool {
    let Some(scripts_pos) = pkg_json.find("\"scripts\"") else {
        return false;
    };
    let rest = &pkg_json[scripts_pos..];
    let Some(brace_start) = rest.find('{') else {
        return false;
    };
    let body = &rest[brace_start..];
    let end = body.find('}').unwrap_or(body.len());
    let scripts_block = &body[..end];
    let needle = format!("\"{script_name}\"");
    scripts_block.contains(&needle)
}

fn push_unique(list: &mut Vec<String>, item: &str) {
    if !list.iter().any(|existing| existing.eq_ignore_ascii_case(item)) {
        list.push(item.to_string());
    }
}

fn set_if_empty(target: &mut String, value: &str) {
    if target.trim().is_empty() {
        *target = value.to_string();
    }
}

fn slugify(input: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in input.trim().to_ascii_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "repo".to_string()
    } else {
        out
    }
}
