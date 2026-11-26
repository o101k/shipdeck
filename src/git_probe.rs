use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GitStatus {
    pub branch: Option<String>,
    pub is_detached: bool,
    pub dirty_files: Option<usize>,
    pub ahead_behind: Option<(usize, usize)>,
    pub error: Option<String>,
}

/// Pure-Rust `.git/HEAD` reader supporting standard `.git/HEAD` directories as well as
/// git worktrees and submodules where `.git` is a file containing `gitdir: <path>`.
///
/// Returns `(branch_or_short_hash, is_detached)`.
pub fn read_head_branch(repo_path: &Path) -> Result<(String, bool), String> {
    let git_entry = repo_path.join(".git");
    if !git_entry.exists() {
        return Err(format!("No .git entry found at {}", repo_path.display()));
    }

    let git_dir = if git_entry.is_dir() {
        git_entry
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
        if candidate.is_absolute() {
            candidate
        } else {
            repo_path.join(candidate)
        }
    } else {
        return Err("Unsupported .git entry type".to_string());
    };

    let head_path = git_dir.join("HEAD");
    let head_raw = fs::read_to_string(&head_path)
        .map_err(|e| format!("Failed to read {}: {e}", head_path.display()))?;
    parse_head_content(&head_raw)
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
    match read_head_branch(path) {
        Ok((branch, is_detached)) => {
            status.branch = Some(branch);
            status.is_detached = is_detached;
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
