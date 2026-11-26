use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GitStatus {
    pub branch: Option<String>,
    pub is_detached: bool,
    pub is_worktree: bool,
    pub dirty_files: Option<usize>,
    pub ahead_behind: Option<(usize, usize)>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeInfo {
    pub path: PathBuf,
    pub head: Option<String>,
    pub branch: Option<String>,
    pub is_detached: bool,
    pub is_bare: bool,
    pub is_main: bool,
    pub is_prunable: bool,
}

impl WorktreeInfo {
    /// Short branch name or detached short SHA for display in UI chips.
    pub fn branch_or_head(&self) -> String {
        if let Some(b) = &self.branch
            && !b.is_empty()
        {
            return b.clone();
        }
        if let Some(h) = &self.head {
            let short = if h.len() >= 8 { &h[..8] } else { h.as_str() };
            return format!("detached@{short}");
        }
        self.folder_name()
    }

    /// Last path component of the worktree directory.
    pub fn folder_name(&self) -> String {
        self.path
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_string)
            .unwrap_or_else(|| self.path.display().to_string())
    }
}

/// Pure-Rust `.git/HEAD` reader supporting standard `.git/HEAD` directories as well as
/// git worktrees and submodules where `.git` is a file containing `gitdir: <path>`.
///
/// Returns `(branch_or_short_hash, is_detached)`.
pub fn read_head_branch(repo_path: &Path) -> Result<(String, bool), String> {
    let (branch, is_detached, _) = read_head_branch_with_kind(repo_path)?;
    Ok((branch, is_detached))
}

fn read_head_branch_with_kind(repo_path: &Path) -> Result<(String, bool, bool), String> {
    let git_entry = repo_path.join(".git");
    if !git_entry.exists() {
        return Err(format!("No .git entry found at {}", repo_path.display()));
    }

    let (git_dir, is_worktree) = if git_entry.is_dir() {
        (git_entry, false)
    } else if git_entry.is_file() {
        let content = fs::read_to_string(&git_entry)
            .map_err(|e| format!("Failed to read .git file: {e}"))?;
        let gitdir_line = content
            .lines()
            .find_map(|line| {
                let trimmed = line.trim();
                trimmed.strip_prefix("gitdir:").map(str::trim)
            })
            .ok_or_else(|| "Invalid .git file: missing gitdir directive".to_string())?;
        let candidate = PathBuf::from(gitdir_line);
        let resolved = if candidate.is_absolute() {
            candidate
        } else {
            repo_path.join(candidate)
        };
        (resolved, true)
    } else {
        return Err("Unsupported .git entry type".to_string());
    };

    let head_path = git_dir.join("HEAD");
    let head_raw = fs::read_to_string(&head_path)
        .map_err(|e| format!("Failed to read {}: {e}", head_path.display()))?;
    let (branch, is_detached) = parse_head_content(&head_raw)?;
    Ok((branch, is_detached, is_worktree))
}

pub fn parse_head_content(head_raw: &str) -> Result<(String, bool), String> {
    let trimmed = head_raw.trim();
    if trimmed.is_empty() {
        return Err("HEAD file is empty".to_string());
    }

    if let Some(rest) = trimmed.strip_prefix("ref:") {
        let ref_path = rest.trim();
        let branch = ref_path
            .strip_prefix("refs/heads/")
            .unwrap_or(ref_path)
            .to_string();
        return Ok((branch, false));
    }

    let short = if trimmed.len() >= 8 {
        trimmed[..8].to_string()
    } else {
        trimmed.to_string()
    };
    Ok((short, true))
}

/// Probes repository branch, dirty count, and ahead/behind counts cleanly without panicking.
/// Gracefully degrades if `git` binary is unavailable or `path` is not a git repo.
pub fn probe_repo(path: &Path) -> GitStatus {
    if !path.exists() {
        return GitStatus {
            error: Some(format!("Path does not exist: {}", path.display())),
            ..Default::default()
        };
    }

    let mut status = GitStatus::default();
    match read_head_branch_with_kind(path) {
        Ok((branch, is_detached, is_worktree)) => {
            status.branch = Some(branch);
            status.is_detached = is_detached;
            status.is_worktree = is_worktree;
        }
        Err(err) => {
            status.error = Some(err);
            return status;
        }
    }

    match Command::new("git")
        .args(["status", "--porcelain=v1", "-b"])
        .current_dir(path)
        .output()
    {
        Ok(output) if output.status.success() => {
            let stdout = String::from_utf8_lossy(&output.stdout);
            let (dirty, ahead_behind, branch_from_status) = parse_porcelain_status(&stdout);
            status.dirty_files = Some(dirty);
            status.ahead_behind = ahead_behind;
            if status.branch.is_none() {
                status.branch = branch_from_status;
            }
        }
        Ok(output) => {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            if !stderr.is_empty() {
                status.error = Some(stderr);
            }
        }
        Err(err) => {
            // `git` CLI unavailable; keep the pure-Rust `.git/HEAD` result intact.
            status.error = Some(format!("git CLI unavailable: {err}"));
        }
    }

    status
}

/// Parses `git worktree list --porcelain` output into structured `WorktreeInfo` entries.
/// The first entry emitted by git is the main worktree (`is_main = true`).
pub fn parse_worktree_list_porcelain(stdout: &str) -> Vec<WorktreeInfo> {
    let mut entries = Vec::new();
    let mut current: Option<WorktreeInfo> = None;

    for raw_line in stdout.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() {
            if let Some(wt) = current.take() {
                entries.push(wt);
            }
            continue;
        }

        if let Some(path_str) = line.strip_prefix("worktree ") {
            if let Some(wt) = current.take() {
                entries.push(wt);
            }
            current = Some(WorktreeInfo {
                path: PathBuf::from(path_str.trim()),
                head: None,
                branch: None,
                is_detached: false,
                is_bare: false,
                is_main: entries.is_empty(),
                is_prunable: false,
            });
        } else if let Some(wt) = current.as_mut() {
            if let Some(sha) = line.strip_prefix("HEAD ") {
                wt.head = Some(sha.trim().to_string());
            } else if let Some(ref_name) = line.strip_prefix("branch ") {
                let trimmed = ref_name.trim();
                let branch = trimmed
                    .strip_prefix("refs/heads/")
                    .unwrap_or(trimmed)
                    .to_string();
                wt.branch = Some(branch);
            } else if line == "detached" {
                wt.is_detached = true;
            } else if line == "bare" {
                wt.is_bare = true;
            } else if line == "prunable" || line.starts_with("prunable ") {
                wt.is_prunable = true;
            }
        }
    }

    if let Some(wt) = current.take() {
        entries.push(wt);
    }

    entries
}

/// Lists git worktrees for `repo_path` via `git worktree list --porcelain`.
/// Excludes bare/prunable entries and orders linked worktrees first, with the main checkout last.
pub fn list_worktrees(repo_path: &Path) -> Result<Vec<WorktreeInfo>, String> {
    if !repo_path.exists() {
        return Err(format!("Path does not exist: {}", repo_path.display()));
    }

    let output = Command::new("git")
        .args(["worktree", "list", "--porcelain"])
        .current_dir(repo_path)
        .output()
        .map_err(|e| format!("git CLI unavailable: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "git worktree list failed".to_string()
        } else {
            stderr
        });
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut all: Vec<WorktreeInfo> = parse_worktree_list_porcelain(&stdout)
        .into_iter()
        .filter(|wt| !wt.is_bare && !wt.is_prunable)
        .collect();

    // Linked worktrees first (most PRs are in worktrees), main checkout at the end.
    all.sort_by_key(|wt| wt.is_main);
    Ok(all)
}

fn parse_porcelain_status(stdout: &str) -> (usize, Option<(usize, usize)>, Option<String>) {
    let mut dirty = 0usize;
    let mut ahead_behind = None;
    let mut branch = None;

    for line in stdout.lines() {
        if let Some(header) = line.strip_prefix("## ") {
            if let Some(parsed_ab) = parse_ahead_behind(header) {
                ahead_behind = Some(parsed_ab);
            }
            if !header.starts_with("HEAD (no branch)") && !header.starts_with("No commits yet on ")
            {
                let b = header
                    .split("...")
                    .next()
                    .unwrap_or(header)
                    .split(" [")
                    .next()
                    .unwrap_or(header)
                    .trim();
                if !b.is_empty() {
                    branch = Some(b.to_string());
                }
            }
        } else if !line.trim().is_empty() {
            dirty += 1;
        }
    }

    (dirty, ahead_behind, branch)
}

fn parse_ahead_behind(header: &str) -> Option<(usize, usize)> {
    let start = header.find('[')?;
    let end = header[start..].find(']')? + start;
    let bracketed = &header[start + 1..end];

    let mut ahead = 0usize;
    let mut behind = 0usize;
    let mut found = false;

    for part in bracketed.split(',') {
        let trimmed = part.trim();
        if let Some(num) = trimmed.strip_prefix("ahead ")
            && let Ok(v) = num.trim().parse::<usize>()
        {
            ahead = v;
            found = true;
        } else if let Some(num) = trimmed.strip_prefix("behind ")
            && let Ok(v) = num.trim().parse::<usize>()
        {
            behind = v;
            found = true;
        }
    }

    found.then_some((ahead, behind))
}
