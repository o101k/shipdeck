use std::fs;
use std::path::Path;

use crate::model::{RepoCommands, RepoProfile};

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
