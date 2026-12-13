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

/// Creates (or reuses) a linked worktree whose branch hard-matches `origin/<branch>`.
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

    if let Some(existing) = info
        .worktrees
        .iter()
        .find(|wt| !wt.is_main && wt.branch.as_deref() == Some(branch.as_str()))
    {
        let worktree_path = existing.path.clone();
        hard_match_worktree(&worktree_path, &branch)?;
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

    let origin_arg = format!("origin/{branch}");
    run_git_path_arg(
        main_repo_root,
        &["worktree", "add", "--track", "-B", &branch],
        &worktree_path,
        &[&origin_arg],
    )?;
    run_git(&worktree_path, &["switch", "-f", &branch])?;
    run_git(&worktree_path, &["reset", "--hard", &origin_arg])?;

    Ok(WorktreeCheckoutOutcome {
        main_repo_root: main_repo_root.to_path_buf(),
        worktree_path,
        branch,
        reused_existing: false,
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

fn hard_match_worktree(worktree_path: &Path, branch: &str) -> Result<(), String> {
    let origin_arg = format!("origin/{branch}");
    run_git(
        worktree_path,
        &["switch", "-f", "--track", "-C", branch, &origin_arg],
    )?;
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
    fn creates_and_reuses_origin_worktree_with_hard_match() {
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
}
