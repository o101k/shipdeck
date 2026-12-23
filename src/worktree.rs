//! 100%-local git worktree helpers.
//!
//! These helpers shell out to the local `git` binary only — no GitHub API, no `gh` CLI —
//! so a Mission can be pointed at a fresh checkout that hard-matches `origin/<branch>`.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::repo_inspect::{inspect_git_workspace, paths_match};

/// Result of preparing an `origin`-tracking worktree for a mission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeCheckoutOutcome {
    /// Main repository checkout root (the mission's attached repo root).
    pub main_repo_root: PathBuf,
    /// Linked worktree that now hard-matches `origin/<branch>`.
    pub worktree_path: PathBuf,
    /// Local branch checked out in the worktree.
    pub branch: String,
    /// `true` when an existing linked worktree was reused instead of created.
    pub reused_existing: bool,
}

/// Snapshot of local git health for a worktree (no network, no `gh`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WorktreeHealth {
    /// Number of dirty entries (modified, staged, or untracked files) from `git status --porcelain`.
    pub dirty_count: usize,
    /// Commits ahead of upstream (if an upstream tracking branch exists).
    pub ahead: usize,
    /// Commits behind upstream (if an upstream tracking branch exists).
    pub behind: usize,
    /// Lines added vs base_branch (if base_branch is provided and resolvable).
    pub diff_added: usize,
    /// Lines deleted vs base_branch (if base_branch is provided and resolvable).
    pub diff_deleted: usize,
}

impl WorktreeHealth {
    /// Returns `true` when there are no modified, staged, or untracked entries.
    pub fn is_clean(&self) -> bool {
        self.dirty_count == 0
    }
}

/// Trims whitespace and strips an optional `refs/remotes/origin/` or `origin/` prefix.
pub fn normalize_origin_branch(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let trimmed = trimmed
        .strip_prefix("refs/remotes/origin/")
        .or_else(|| trimmed.strip_prefix("origin/"))
        .unwrap_or(trimmed)
        .trim();

    if trimmed.is_empty() {
        return Err("Enter an origin branch name".to_string());
    }
    if trimmed == "HEAD" {
        return Err("'HEAD' is not a valid branch name".to_string());
    }
    if trimmed.starts_with('-') {
        return Err(format!("Branch '{trimmed}' must not start with '-'"));
    }
    if trimmed.chars().any(char::is_whitespace) {
        return Err(format!("Branch '{trimmed}' must not contain whitespace"));
    }
    if trimmed.contains("..") {
        return Err(format!("Branch '{trimmed}' must not contain '..'"));
    }

    Ok(trimmed.to_string())
}

/// Trims whitespace and validates a local git branch name before creating a worktree.
pub fn normalize_new_branch_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Enter a branch name".to_string());
    }
    if trimmed == "HEAD" {
        return Err("'HEAD' is not a valid branch name".to_string());
    }
    if trimmed == "@" {
        return Err("'@' is not a valid branch name".to_string());
    }
    if trimmed.starts_with('-') {
        return Err(format!("Branch '{trimmed}' must not start with '-'"));
    }
    if trimmed.starts_with('/') || trimmed.ends_with('/') || trimmed.contains("//") {
        return Err(format!(
            "Branch '{trimmed}' must not start or end with '/' or contain '//'"
        ));
    }
    if trimmed.ends_with('.') {
        return Err(format!("Branch '{trimmed}' must not end with '.'"));
    }
    if trimmed.ends_with(".lock") || trimmed.split('/').any(|segment| segment.ends_with(".lock")) {
        return Err(format!("Branch '{trimmed}' must not end with '.lock'"));
    }
    if trimmed
        .chars()
        .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return Err(format!(
            "Branch '{trimmed}' must not contain whitespace or control characters"
        ));
    }
    if trimmed.contains("..") || trimmed.contains("@{") {
        return Err(format!(
            "Branch '{trimmed}' contains a forbidden git ref sequence"
        ));
    }
    if let Some(bad) = trimmed
        .chars()
        .find(|ch| matches!(ch, '~' | '^' | ':' | '?' | '*' | '[' | '\\'))
    {
        return Err(format!("Branch '{trimmed}' must not contain '{bad}'"));
    }

    Ok(trimmed.to_string())
}

/// Turns a branch name into a portable single-directory name for a worktree path.
pub fn sanitize_branch_dir_name(branch: &str) -> String {
    let mut out = String::with_capacity(branch.len());
    let mut prev_dash = false;
    for ch in branch.chars() {
        let mapped = if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
            ch
        } else {
            '-'
        };
        if mapped == '-' {
            if !prev_dash {
                out.push('-');
                prev_dash = true;
            }
        } else {
            out.push(mapped);
            prev_dash = false;
        }
    }

    let trimmed = out.trim_matches(['-', '.']);
    if trimmed.is_empty() {
        "worktree".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Places worktrees in `<main_repo_parent>/<repo_dir_name>-worktrees/<sanitized_branch>`.
pub fn default_worktree_path(main_repo_root: &Path, branch: &str) -> PathBuf {
    let repo_dir_name = main_repo_root
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or("repo");
    let parent = main_repo_root.parent().unwrap_or(main_repo_root);
    parent
        .join(format!("{repo_dir_name}-worktrees"))
        .join(sanitize_branch_dir_name(branch))
}

/// Fetches `origin` and lists remote branch names (without the `origin/` prefix).
pub fn fetch_and_list_origin_branches(main_repo_root: &Path) -> Result<Vec<String>, String> {
    run_git(main_repo_root, &["fetch", "origin", "--prune"])?;
    let raw = run_git(
        main_repo_root,
        &[
            "for-each-ref",
            "--format=%(refname:short)",
            "refs/remotes/origin",
        ],
    )?;

    let mut branches: Vec<String> = raw
        .lines()
        .filter_map(|line| {
            let name = line.trim().strip_prefix("origin/")?.trim();
            if name.is_empty() || name == "HEAD" {
                None
            } else {
                Some(name.to_string())
            }
        })
        .collect();
    branches.sort();
    branches.dedup();
    Ok(branches)
}

/// Creates or fast-forwards a linked worktree without discarding local work.
///
/// Safety: the main checkout is never mutated. If the main repo currently has the branch
/// checked out, this returns an error asking the user to switch branches first.
pub fn create_or_sync_origin_worktree(
    main_repo_root: &Path,
    raw_branch: &str,
) -> Result<WorktreeCheckoutOutcome, String> {
    let branch = normalize_origin_branch(raw_branch)?;
    let remote_ref = format!("refs/remotes/origin/{branch}");

    run_git(main_repo_root, &["fetch", "origin", "--prune"])?;
    if run_git(main_repo_root, &["rev-parse", "--verify", &remote_ref]).is_err() {
        return Err(format!(
            "Branch '{branch}' was not found on origin after fetching."
        ));
    }

    let info = inspect_git_workspace(main_repo_root)?;
    if info
        .worktrees
        .iter()
        .any(|wt| wt.is_main && wt.branch.as_deref() == Some(branch.as_str()))
    {
        return Err(format!(
            "Branch '{branch}' is currently checked out in the main repository; switch the main repo to another branch first."
        ));
    }

    // A local branch can have commits even without a linked checkout.
    let local_ref = format!("refs/heads/{branch}");
    if run_git(main_repo_root, &["rev-parse", "--verify", &local_ref]).is_ok()
        && run_git(main_repo_root, &["merge-base", "--is-ancestor", &local_ref, &remote_ref]).is_err()
    {
        return Err(format!(
            "Branch '{branch}' has local commits outside origin/{branch}. Use New Branch to attach it or Sync origin to reset an existing worktree."
        ));
    }

    if let Some(existing) = info
        .worktrees
        .iter()
        .find(|wt| !wt.is_main && wt.branch.as_deref() == Some(branch.as_str()))
    {
        let worktree_path = existing.path.clone();
        if is_worktree_dirty(&worktree_path)? > 0 {
            return Err(format!(
                "Worktree '{branch}' has local changes. Save them first or select it and use Sync origin to discard them."
            ));
        }
        run_git(
            &worktree_path,
            &["merge", "--ff-only", "--no-overwrite-ignore", &remote_ref],
        )?;
        return Ok(WorktreeCheckoutOutcome {
            main_repo_root: main_repo_root.to_path_buf(),
            worktree_path,
            branch,
            reused_existing: true,
        });
    }

    let worktree_path = default_worktree_path(main_repo_root, &branch);
    if let Some(parent) = worktree_path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| {
            format!(
                "Could not create worktree parent folder {}: {err}",
                parent.display()
            )
        })?;
    }

    run_git_path_arg(
        main_repo_root,
        &["worktree", "add", "--track", "-B", &branch],
        &worktree_path,
        &[&remote_ref],
    )?;

    Ok(WorktreeCheckoutOutcome {
        main_repo_root: main_repo_root.to_path_buf(),
        worktree_path,
        branch,
        reused_existing: false,
    })
}

/// Creates a linked worktree for a local branch, attaching an existing unattached local branch
/// or branching off `base_ref` (trying `<base_ref>`, then `origin/<base_ref>`, else `HEAD`).
///
/// Safety: the main checkout is never mutated, and branches already checked out in the main
/// repository or another linked worktree are refused.
pub fn create_new_branch_worktree(
    main_repo_root: &Path,
    raw_branch: &str,
    base_ref: Option<&str>,
) -> Result<WorktreeCheckoutOutcome, String> {
    let branch = normalize_new_branch_name(raw_branch)?;

    let info = inspect_git_workspace(main_repo_root)?;
    if !info.is_git_repo {
        return Err(format!(
            "Directory is not a git repository: {}",
            main_repo_root.display()
        ));
    }
    if info
        .worktrees
        .iter()
        .any(|wt| wt.is_main && wt.branch.as_deref() == Some(branch.as_str()))
    {
        return Err(format!(
            "Branch '{branch}' is currently checked out in the main repository; switch the main repo to another branch first."
        ));
    }
    if let Some(existing) = info
        .worktrees
        .iter()
        .find(|wt| !wt.is_main && wt.branch.as_deref() == Some(branch.as_str()))
    {
        return Err(format!(
            "Branch '{branch}' is already checked out in linked worktree {}.",
            existing.path.display()
        ));
    }

    let worktree_path = default_worktree_path(main_repo_root, &branch);
    if let Some(parent) = worktree_path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| {
            format!(
                "Could not create worktree parent folder {}: {err}",
                parent.display()
            )
        })?;
    }

    let local_ref = format!("refs/heads/{branch}");
    if run_git(main_repo_root, &["rev-parse", "--verify", &local_ref]).is_ok() {
        run_git_path_arg(
            main_repo_root,
            &["worktree", "add"],
            &worktree_path,
            &[&branch],
        )?;
    } else {
        let resolved_base = base_ref
            .and_then(|candidate| resolve_ref_commit(main_repo_root, candidate))
            .unwrap_or_else(|| "HEAD".to_string());
        run_git_path_arg(
            main_repo_root,
            &["worktree", "add", "--no-track", "-b", &branch],
            &worktree_path,
            &[&resolved_base],
        )?;
    }

    Ok(WorktreeCheckoutOutcome {
        main_repo_root: main_repo_root.to_path_buf(),
        worktree_path,
        branch,
        reused_existing: false,
    })
}

/// Returns the number of modified, staged, or untracked entries in `worktree_path`.
pub fn is_worktree_dirty(worktree_path: &Path) -> Result<usize, String> {
    let raw = run_git(worktree_path, &["status", "--porcelain"])?;
    Ok(raw.lines().filter(|line| !line.trim().is_empty()).count())
}

/// Inspects lightweight local git health for `worktree_path` without hitting the network.
pub fn inspect_worktree_health(
    worktree_path: &Path,
    base_branch: Option<&str>,
) -> Result<WorktreeHealth, String> {
    let dirty_count = is_worktree_dirty(worktree_path)?;
    let (behind, ahead) = upstream_behind_ahead(worktree_path);
    let (diff_added, diff_deleted) = base_branch
        .map(str::trim)
        .filter(|base| !base.is_empty())
        .map(|base| diff_stat_against_base(worktree_path, base))
        .unwrap_or((0, 0));

    Ok(WorktreeHealth {
        dirty_count,
        ahead,
        behind,
        diff_added,
        diff_deleted,
    })
}

/// Fetches `origin` and hard-resets an existing linked worktree onto `origin/<branch>`.
pub fn sync_worktree_to_origin(
    main_repo_root: &Path,
    worktree_path: &Path,
    raw_branch: &str,
) -> Result<(), String> {
    if paths_match(main_repo_root, worktree_path) {
        return Err(
            "Refusing to sync the main repository checkout; only linked worktrees are synced."
                .to_string(),
        );
    }

    let branch = normalize_origin_branch(raw_branch)?;
    let remote_ref = format!("refs/remotes/origin/{branch}");

    run_git(main_repo_root, &["fetch", "origin", "--prune"])?;
    if run_git(main_repo_root, &["rev-parse", "--verify", &remote_ref]).is_err() {
        return Err(format!(
            "Branch '{branch}' was not found on origin after fetching."
        ));
    }

    // The user may have switched branches or replaced a checkout since opening the modal.
    let current = inspect_git_workspace(worktree_path)?;
    if !current.main_repo_root.as_deref().is_some_and(|root| paths_match(root, main_repo_root))
        || !current.worktrees.iter().any(|wt| {
            !wt.is_main && paths_match(&wt.path, worktree_path)
                && wt.branch.as_deref() == Some(&branch)
        })
    {
        return Err("The selected worktree changed. Refresh the checkout list and try again.".into());
    }
    hard_match_worktree(worktree_path, &branch)
}

/// Force-removes a linked worktree, discarding uncommitted and untracked changes.
///
/// Safety: refuses to remove the main repository checkout.
pub fn force_remove_worktree(main_repo_root: &Path, worktree_path: &Path) -> Result<(), String> {
    if paths_match(main_repo_root, worktree_path) {
        return Err(
            "Refusing to remove the main repository checkout; only linked worktrees can be removed."
                .to_string(),
        );
    }

    let remove = run_git_path_arg(
        main_repo_root,
        &["worktree", "remove", "--force", "--force"],
        worktree_path,
        &[],
    );

    match remove {
        Ok(_) => Ok(()),
        Err(err) => {
            if !worktree_path.exists() {
                run_git(main_repo_root, &["worktree", "prune"])?;
                Ok(())
            } else {
                Err(err)
            }
        }
    }
}

fn upstream_behind_ahead(worktree_path: &Path) -> (usize, usize) {
    let Ok(raw) = run_git(
        worktree_path,
        &["rev-list", "--left-right", "--count", "@{u}...HEAD"],
    ) else {
        return (0, 0);
    };
    let mut parts = raw.split_whitespace();
    let behind = parts
        .next()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    let ahead = parts
        .next()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    (behind, ahead)
}

fn resolve_ref_commit(dir: &Path, raw_ref: &str) -> Option<String> {
    let trimmed = raw_ref.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return None;
    }

    let direct = format!("{trimmed}^{{commit}}");
    if run_git(dir, &["rev-parse", "--verify", &direct]).is_ok() {
        return Some(trimmed.to_string());
    }

    if !trimmed.starts_with("origin/") && !trimmed.starts_with("refs/") {
        let origin_ref = format!("origin/{trimmed}");
        let origin_commit = format!("{origin_ref}^{{commit}}");
        if run_git(dir, &["rev-parse", "--verify", &origin_commit]).is_ok() {
            return Some(origin_ref);
        }
    }

    None
}

fn diff_stat_against_base(worktree_path: &Path, base_branch: &str) -> (usize, usize) {
    let Some(resolved_base) = resolve_ref_commit(worktree_path, base_branch) else {
        return (0, 0);
    };
    let Ok(merge_base) = run_git(worktree_path, &["merge-base", &resolved_base, "HEAD"]) else {
        return (0, 0);
    };
    if merge_base.is_empty() {
        return (0, 0);
    }
    let Ok(raw) = run_git(worktree_path, &["diff", "--numstat", &merge_base, "--"]) else {
        return (0, 0);
    };
    parse_numstat_totals(&raw)
}

fn parse_numstat_totals(raw: &str) -> (usize, usize) {
    let mut added = 0usize;
    let mut deleted = 0usize;
    for line in raw.lines() {
        let mut parts = line.split('\t');
        let Some(add_str) = parts.next() else {
            continue;
        };
        let Some(del_str) = parts.next() else {
            continue;
        };
        if let Ok(a) = add_str.trim().parse::<usize>() {
            added = added.saturating_add(a);
        }
        if let Ok(d) = del_str.trim().parse::<usize>() {
            deleted = deleted.saturating_add(d);
        }
    }
    (added, deleted)
}

fn hard_match_worktree(worktree_path: &Path, branch: &str) -> Result<(), String> {
    let origin_arg = format!("refs/remotes/origin/{branch}");
    run_git(worktree_path, &["reset", "--hard", &origin_arg])?;
    run_git(worktree_path, &["clean", "-fd"])?;
    Ok(())
}

fn run_git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .map_err(|err| format!("Failed to run git: {err}"))?;
    finish_git_output(output, args)
}

/// Runs git with `path` inserted as a single OS-string argument between `leading` and `trailing`.
fn run_git_path_arg(
    dir: &Path,
    leading: &[&str],
    path: &Path,
    trailing: &[&str],
) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(leading)
        .arg(path)
        .args(trailing)
        .output()
        .map_err(|err| format!("Failed to run git: {err}"))?;
    finish_git_output(output, leading)
}

fn finish_git_output(output: std::process::Output, args: &[&str]) -> Result<String, String> {
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).trim().to_string());
    }

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let detail = if stderr.is_empty() { stdout } else { stderr };
    if detail.is_empty() {
        Err(format!("git {} failed", args.join(" ")))
    } else {
        Err(format!("git {} failed: {detail}", args.join(" ")))
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use uuid::Uuid;

    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(prefix: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("shipdeck_wt_{prefix}_{}", Uuid::new_v4()));
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("GIT_AUTHOR_NAME", "ShipDeck Test")
            .env("GIT_AUTHOR_EMAIL", "shipdeck-test@example.com")
            .env("GIT_COMMITTER_NAME", "ShipDeck Test")
            .env("GIT_COMMITTER_EMAIL", "shipdeck-test@example.com")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .output()
            .expect("run git");
        assert!(
            output.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    struct Fixture {
        _tmp: TempDir,
        seed: PathBuf,
        main: PathBuf,
    }

    impl Fixture {
        fn new(prefix: &str) -> Self {
            let tmp = TempDir::new(prefix);
            let origin = tmp.path().join("origin.git");
            let seed = tmp.path().join("seed");
            std::fs::create_dir_all(&seed).expect("create seed dir");

            git(
                tmp.path(),
                &["init", "--bare", "--initial-branch=main", "origin.git"],
            );
            git(&seed, &["init", "--initial-branch=main"]);
            std::fs::write(seed.join("app.txt"), "v1\n").expect("write app.txt");
            git(&seed, &["add", "."]);
            git(&seed, &["commit", "-m", "initial"]);
            git(
                &seed,
                &["remote", "add", "origin", origin.to_str().expect("origin path")],
            );
            git(&seed, &["push", "origin", "main"]);

            let main = tmp.path().join("main");
            git(
                tmp.path(),
                &[
                    "clone",
                    origin.to_str().expect("origin path"),
                    main.to_str().expect("main path"),
                ],
            );

            Self {
                _tmp: tmp,
                seed,
                main,
            }
        }

        /// Commits and pushes `branch` from the seed clone so `origin` moves ahead.
        fn push_branch(&self, branch: &str, contents: &str) {
            git(&self.seed, &["switch", "-C", branch]);
            std::fs::write(self.seed.join("app.txt"), contents).expect("write branch file");
            git(&self.seed, &["add", "."]);
            git(&self.seed, &["commit", "-m", "branch update"]);
            git(&self.seed, &["push", "origin", branch]);
        }

        fn origin_head(&self, branch: &str) -> String {
            git(&self.main, &["rev-parse", &format!("origin/{branch}")])
        }

        fn worktree_head(&self, worktree: &Path) -> String {
            git(worktree, &["rev-parse", "HEAD"])
        }
    }

    #[test]
    fn normalizes_and_sanitizes_branch_names() {
        assert_eq!(
            normalize_origin_branch(" origin/feat/x ").expect("normalize"),
            "feat/x"
        );
        assert_eq!(
            normalize_origin_branch("refs/remotes/origin/main").expect("normalize"),
            "main"
        );
        assert!(normalize_origin_branch("   ").is_err());
        assert!(normalize_origin_branch("HEAD").is_err());
        assert!(normalize_origin_branch("bad..name").is_err());
        assert!(normalize_origin_branch("bad name").is_err());
        assert!(normalize_origin_branch("-danger").is_err());

        assert_eq!(sanitize_branch_dir_name("feat/my-pr"), "feat-my-pr");
        assert_eq!(sanitize_branch_dir_name("..--a__b.."), "a__b");
        assert_eq!(sanitize_branch_dir_name("a--b"), "a-b");
        assert_eq!(sanitize_branch_dir_name("///"), "worktree");
        assert_eq!(sanitize_branch_dir_name(""), "worktree");
    }

    #[test]
    fn default_worktree_path_uses_sibling_worktrees_folder() {
        let root = Path::new("/tmp/example/repo");
        assert_eq!(
            default_worktree_path(root, "feat/x"),
            Path::new("/tmp/example")
                .join("repo-worktrees")
                .join("feat-x")
        );
    }

    #[test]
    fn fetches_and_lists_origin_branches() {
        let fx = Fixture::new("list");
        fx.push_branch("feat/listed", "v2\n");

        let branches = fetch_and_list_origin_branches(&fx.main).expect("list branches");
        assert!(branches.iter().any(|branch| branch == "main"));
        assert!(branches.iter().any(|branch| branch == "feat/listed"));
        assert!(!branches.iter().any(|branch| branch == "HEAD"));
        assert!(branches.windows(2).all(|pair| pair[0] <= pair[1]));
    }

    #[test]
    fn create_and_match_preserves_dirty_worktrees_and_fast_forwards_clean_ones() {
        let fx = Fixture::new("create");
        fx.push_branch("feat/checkout", "v2\n");

        let outcome =
            create_or_sync_origin_worktree(&fx.main, "feat/checkout").expect("create worktree");
        assert_eq!(outcome.branch, "feat/checkout");
        assert!(!outcome.reused_existing);
        assert_eq!(outcome.main_repo_root, fx.main);
        assert_eq!(
            outcome.worktree_path,
            default_worktree_path(&fx.main, "feat/checkout")
        );
        assert_eq!(
            git(
                &outcome.worktree_path,
                &["rev-parse", "--abbrev-ref", "HEAD"]
            ),
            "feat/checkout"
        );
        assert_eq!(
            git(&outcome.worktree_path, &["rev-parse", "--abbrev-ref", "@{u}"]),
            "origin/feat/checkout"
        );
        assert_eq!(
            fx.worktree_head(&outcome.worktree_path),
            fx.origin_head("feat/checkout")
        );

        std::fs::write(outcome.worktree_path.join("app.txt"), "dirty\n").expect("dirty edit");
        std::fs::write(outcome.worktree_path.join("untracked.txt"), "temp\n")
            .expect("untracked file");
        fx.push_branch("feat/checkout", "v3\n");

        let refused = create_or_sync_origin_worktree(&fx.main, "origin/feat/checkout")
            .expect_err("refuse to erase local work");
        assert!(refused.contains("local changes"));
        assert_eq!(std::fs::read_to_string(outcome.worktree_path.join("app.txt")).unwrap(), "dirty\n");
        assert!(outcome.worktree_path.join("untracked.txt").exists());
        git(&outcome.worktree_path, &["stash", "push", "--include-untracked"]);

        let reused = create_or_sync_origin_worktree(&fx.main, "origin/feat/checkout")
            .expect("reuse worktree");
        assert!(reused.reused_existing);
        assert!(paths_match(&reused.worktree_path, &outcome.worktree_path));
        assert_eq!(
            fx.worktree_head(&reused.worktree_path),
            fx.origin_head("feat/checkout")
        );
        assert_eq!(
            std::fs::read_to_string(reused.worktree_path.join("app.txt")).expect("read app.txt"),
            "v3\n"
        );
        assert!(!reused.worktree_path.join("untracked.txt").exists());
    }

    #[test]
    fn create_and_match_preserves_unpushed_commits_and_sync_checks_branch() {
        let fx = Fixture::new("ahead");
        fx.push_branch("feat/local", "v2\n");
        let wt = create_or_sync_origin_worktree(&fx.main, "feat/local").unwrap().worktree_path;
        git(&wt, &["commit", "--allow-empty", "-m", "local work"]);
        let local_head = fx.worktree_head(&wt);
        assert!(create_or_sync_origin_worktree(&fx.main, "feat/local").is_err());
        assert_eq!(fx.worktree_head(&wt), local_head);

        git(&wt, &["switch", "-c", "other"]);
        std::fs::write(wt.join("notes"), "keep").unwrap();
        assert!(sync_worktree_to_origin(&fx.main, &wt, "feat/local").is_err());
        assert!(wt.join("notes").exists());
        assert!(create_or_sync_origin_worktree(&fx.main, "feat/local").is_err());
        assert_eq!(git(&fx.main, &["rev-parse", "feat/local"]), local_head);
    }

    #[test]
    fn rejects_missing_origin_branch_and_main_checkout_branch() {
        let fx = Fixture::new("errors");

        let missing =
            create_or_sync_origin_worktree(&fx.main, "feat/missing").expect_err("missing branch");
        assert!(missing.contains("was not found on origin"));

        let main_branch =
            create_or_sync_origin_worktree(&fx.main, "main").expect_err("main checkout branch");
        assert!(main_branch.contains("main repository"));
    }

    #[test]
    fn sync_resets_worktree_to_latest_origin() {
        let fx = Fixture::new("sync");
        fx.push_branch("feat/sync", "v2\n");
        let outcome =
            create_or_sync_origin_worktree(&fx.main, "feat/sync").expect("create worktree");

        std::fs::write(outcome.worktree_path.join("app.txt"), "dirty\n").expect("dirty edit");
        std::fs::write(outcome.worktree_path.join("scratch.txt"), "x\n").expect("untracked file");
        fx.push_branch("feat/sync", "v3\n");

        sync_worktree_to_origin(&fx.main, &outcome.worktree_path, "feat/sync").expect("sync");
        assert_eq!(
            fx.worktree_head(&outcome.worktree_path),
            fx.origin_head("feat/sync")
        );
        assert_eq!(
            std::fs::read_to_string(outcome.worktree_path.join("app.txt")).expect("read app.txt"),
            "v3\n"
        );
        assert!(!outcome.worktree_path.join("scratch.txt").exists());

        assert!(sync_worktree_to_origin(&fx.main, &fx.main, "main").is_err());
    }

    #[test]
    fn force_removes_dirty_worktree_but_never_main_repo() {
        let fx = Fixture::new("remove");
        fx.push_branch("feat/remove", "v2\n");
        let outcome =
            create_or_sync_origin_worktree(&fx.main, "feat/remove").expect("create worktree");

        std::fs::write(outcome.worktree_path.join("app.txt"), "dirty\n").expect("dirty edit");
        std::fs::write(outcome.worktree_path.join("scratch.txt"), "x\n").expect("untracked file");

        force_remove_worktree(&fx.main, &outcome.worktree_path).expect("force remove");
        assert!(!outcome.worktree_path.exists());

        let refused = force_remove_worktree(&fx.main, &fx.main).expect_err("refuse main repo");
        assert!(refused.contains("main repository"));
        assert!(fx.main.exists());
    }

    #[test]
    fn validates_new_branch_names() {
        assert_eq!(
            normalize_new_branch_name("  feat/worktree-health  ").expect("valid branch"),
            "feat/worktree-health"
        );
        assert_eq!(
            normalize_new_branch_name("release/v1.2_3").expect("valid branch"),
            "release/v1.2_3"
        );

        let invalid = [
            "",
            "   ",
            "HEAD",
            "@",
            "-leading-dash",
            "has space",
            "has\ttab",
            "bad..range",
            "bad@{ref}",
            "tilde~1",
            "caret^2",
            "colon:bad",
            "question?bad",
            "star*bad",
            "bracket[bad",
            r"back\slash",
            "trailing/",
            "/leading",
            "double//slash",
            "trailing.",
            "branch.lock",
            "dir.lock/branch",
        ];
        for candidate in invalid {
            assert!(
                normalize_new_branch_name(candidate).is_err(),
                "expected '{candidate}' to be rejected"
            );
        }
    }

    #[test]
    fn detects_dirty_worktree_entries() {
        let fx = Fixture::new("dirty");
        assert_eq!(is_worktree_dirty(&fx.main).expect("clean check"), 0);

        std::fs::write(fx.main.join("app.txt"), "edited\n").expect("edit tracked");
        assert_eq!(is_worktree_dirty(&fx.main).expect("modified check"), 1);

        std::fs::write(fx.main.join("untracked.txt"), "new\n").expect("write untracked");
        assert_eq!(is_worktree_dirty(&fx.main).expect("dirty count"), 2);

        let non_repo = TempDir::new("not_git");
        assert!(is_worktree_dirty(non_repo.path()).is_err());
    }

    #[test]
    fn inspects_worktree_health_clean_dirty_ahead_behind_and_base_diff() {
        let fx = Fixture::new("health");
        fx.push_branch("feat/health", "line1\nline2\nline3\n");

        let outcome =
            create_or_sync_origin_worktree(&fx.main, "feat/health").expect("create worktree");
        let wt = &outcome.worktree_path;

        // Clean tracking branch: 0 dirty, 0 ahead, 0 behind, diff vs main is +3/-1 ("v1" -> 3 lines).
        let initial = inspect_worktree_health(wt, Some("main")).expect("initial health");
        assert!(initial.is_clean());
        assert_eq!(initial.dirty_count, 0);
        assert_eq!(initial.ahead, 0);
        assert_eq!(initial.behind, 0);
        assert_eq!(initial.diff_added, 3);
        assert_eq!(initial.diff_deleted, 1);

        // Advance `main` on origin and locally so `main` diverges from `feat/health`.
        git(&fx.seed, &["switch", "main"]);
        std::fs::write(fx.seed.join("main_only.txt"), "main-only-line\n").expect("write main");
        git(&fx.seed, &["add", "main_only.txt"]);
        git(&fx.seed, &["commit", "-m", "advance main"]);
        git(&fx.seed, &["push", "origin", "main"]);
        git(&fx.main, &["pull", "--ff-only", "origin", "main"]);

        // Make 2 local commits on the worktree branch (ahead = 2).
        std::fs::write(wt.join("app.txt"), "line1\nline2\nline3\nline4\n").expect("commit 1");
        git(wt, &["add", "app.txt"]);
        git(wt, &["commit", "-m", "local 1"]);

        std::fs::write(wt.join("extra.txt"), "a\nb\n").expect("commit 2");
        git(wt, &["add", "extra.txt"]);
        git(wt, &["commit", "-m", "local 2"]);

        // Push 1 independent commit to origin/feat/health and fetch so worktree is also behind = 1.
        git(&fx.seed, &["switch", "feat/health"]);
        std::fs::write(fx.seed.join("remote.txt"), "remote-edit\n").expect("write remote");
        git(&fx.seed, &["add", "remote.txt"]);
        git(&fx.seed, &["commit", "-m", "remote update"]);
        git(&fx.seed, &["push", "origin", "feat/health"]);
        git(&fx.main, &["fetch", "origin"]);

        // Add an uncommitted tracked edit (+1 line in extra.txt) and an untracked file.
        std::fs::write(wt.join("extra.txt"), "a\nb\nc\n").expect("uncommitted edit");
        std::fs::write(wt.join("scratch.txt"), "untracked\n").expect("untracked");

        let health = inspect_worktree_health(wt, Some("main")).expect("full health");
        assert!(!health.is_clean());
        assert_eq!(health.dirty_count, 2);
        assert_eq!(health.ahead, 2);
        assert_eq!(health.behind, 1);
        // Against merge-base (`app.txt` = "v1\n"):
        // `app.txt` has 4 added / 1 deleted, `extra.txt` has 3 added / 0 deleted => +7 / -1.
        assert_eq!(health.diff_added, 7);
        assert_eq!(health.diff_deleted, 1);

        // Missing base branch falls back cleanly to 0/0 without failing.
        let missing_base =
            inspect_worktree_health(wt, Some("does-not-exist")).expect("missing base");
        assert_eq!(missing_base.diff_added, 0);
        assert_eq!(missing_base.diff_deleted, 0);

        // No base branch also reports 0/0 diff stats.
        let no_base = inspect_worktree_health(wt, None).expect("no base");
        assert_eq!(no_base.diff_added, 0);
        assert_eq!(no_base.diff_deleted, 0);
    }

    #[test]
    fn inspects_worktree_health_without_upstream_and_with_origin_only_base() {
        let fx = Fixture::new("health_origin_base");
        fx.push_branch("release/base", "base1\nbase2\n");
        git(&fx.main, &["fetch", "origin"]);

        // Create a local branch off origin/release/base (no local `release/base`, no upstream).
        let outcome =
            create_new_branch_worktree(&fx.main, "feat/no-upstream", Some("release/base"))
                .expect("create branch worktree");
        let wt = &outcome.worktree_path;

        std::fs::write(wt.join("app.txt"), "base1\nchanged\nadded\n").expect("edit");

        let health =
            inspect_worktree_health(wt, Some("release/base")).expect("origin-only base health");
        assert_eq!(health.dirty_count, 1);
        assert_eq!(health.ahead, 0);
        assert_eq!(health.behind, 0);
        assert_eq!(health.diff_added, 2);
        assert_eq!(health.diff_deleted, 1);

        // Binary entries in numstat (`-\t-\tfile`) are ignored cleanly.
        assert_eq!(
            parse_numstat_totals("-\t-\tlogo.png\n4\t2\tsrc/lib.rs\n"),
            (4, 2)
        );
    }

    #[test]
    fn creates_new_branch_worktree_and_enforces_safety() {
        let fx = Fixture::new("new_branch");
        let main_head_before = fx.worktree_head(&fx.main);
        let main_branch_before = git(&fx.main, &["rev-parse", "--abbrev-ref", "HEAD"]);

        // 1. Create a brand-new branch off local `main`.
        let created = create_new_branch_worktree(&fx.main, "feat/local-new", Some("main"))
            .expect("create new branch worktree");
        assert_eq!(created.branch, "feat/local-new");
        assert!(!created.reused_existing);
        assert_eq!(created.main_repo_root, fx.main);
        assert_eq!(
            created.worktree_path,
            default_worktree_path(&fx.main, "feat/local-new")
        );
        assert_eq!(
            git(
                &created.worktree_path,
                &["rev-parse", "--abbrev-ref", "HEAD"]
            ),
            "feat/local-new"
        );
        assert_eq!(fx.worktree_head(&created.worktree_path), main_head_before);
        // Main repo must remain completely untouched.
        assert_eq!(fx.worktree_head(&fx.main), main_head_before);
        assert_eq!(
            git(&fx.main, &["rev-parse", "--abbrev-ref", "HEAD"]),
            main_branch_before
        );

        // 2. Refuses if branch is already checked out in the main repository.
        let main_err = create_new_branch_worktree(&fx.main, "main", None)
            .expect_err("refuse main checkout branch");
        assert!(main_err.contains("main repository"));

        // 3. Refuses if branch is already checked out in another linked worktree.
        let dup_err = create_new_branch_worktree(&fx.main, "feat/local-new", Some("main"))
            .expect_err("refuse already-checked-out linked branch");
        assert!(dup_err.contains("linked worktree"));

        // 4. Creates a branch off an origin-only base ref without auto-tracking origin/<base>.
        fx.push_branch("feat/remote-base", "remote-base-v2\n");
        git(&fx.main, &["fetch", "origin"]);
        let from_origin =
            create_new_branch_worktree(&fx.main, "feat/off-remote", Some("feat/remote-base"))
                .expect("create from origin base");
        assert_eq!(
            fx.worktree_head(&from_origin.worktree_path),
            fx.origin_head("feat/remote-base")
        );
        assert!(
            run_git(
                &from_origin.worktree_path,
                &["rev-parse", "--abbrev-ref", "@{u}"]
            )
            .is_err(),
            "new branch off origin/<base> should not track origin/<base>"
        );

        // 5. Attaches an existing unattached local branch, preserving its commit.
        git(
            &fx.main,
            &["branch", "feat/existing-local", "origin/feat/remote-base"],
        );
        let existing_sha = git(&fx.main, &["rev-parse", "refs/heads/feat/existing-local"]);
        let attached = create_new_branch_worktree(&fx.main, "feat/existing-local", Some("main"))
            .expect("attach existing unattached local branch");
        assert_eq!(attached.branch, "feat/existing-local");
        assert!(!attached.reused_existing);
        assert_eq!(fx.worktree_head(&attached.worktree_path), existing_sha);
        assert_eq!(
            git(
                &attached.worktree_path,
                &["rev-parse", "--abbrev-ref", "HEAD"]
            ),
            "feat/existing-local"
        );
    }
}
