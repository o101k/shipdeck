//! Generic "Open worktree in…" launchers.
//!
//! Supports built-in integrations for **Orca**, the **T3 Code** desktop app (`t3 app <path>`),
//! **Herdr** desktop app (`herdr-app ls` / `herdr-app do space.new`), and **Claude Desktop**
//! (`claude://code/new?folder=<path>`), plus arbitrary user-configured command templates with
//! `{{worktree_path}}`, `{{repo_root}}`, `{{branch}}`, `{{title}}`, and `{{repo_name}}`
//! placeholders.

mod orca;

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::model::{Mission, OpenTarget, OpenTargetKind, Playbook, RepoProfile};
use crate::repo_inspect::{GitWorkspaceInfo, paths_match};

/// Resolved checkout context for launching an external app on a mission's workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeLaunchContext {
    /// Active checkout directory (the linked worktree path, or the main repo root if on main).
    pub target_path: PathBuf,
    /// Main repository checkout root (parent repo for worktrees, or `target_path` itself).
    pub main_repo_root: PathBuf,
    /// Human-friendly repository name (used for Herdr space labels and `{{repo_name}}`).
    pub repo_name: String,
    /// Checked-out branch name (may be empty if detached or non-git).
    pub branch: String,
    /// Mission display title (used for `{{title}}` and fallback labels).
    pub mission_title: String,
    /// `true` when `target_path` is a linked git worktree distinct from `main_repo_root`.
    pub is_linked_worktree: bool,
}

impl WorktreeLaunchContext {
    /// Builds a launch context from a mission if it has a selected worktree or attached repo path.
    pub fn from_mission(
        mission: &Mission,
        repos: &[RepoProfile],
        playbooks: &[Playbook],
    ) -> Option<Self> {
        Self::from_mission_with_git(mission, repos, playbooks, None)
    }

    /// Builds a launch context using live `GitWorkspaceInfo` when available so the displayed
    /// branch always reflects the selected worktree branch (or the main repo's current checkout
    /// branch) rather than a stale `mission.branch` field.
    pub fn from_mission_with_git(
        mission: &Mission,
        repos: &[RepoProfile],
        playbooks: &[Playbook],
        git_info: Option<&GitWorkspaceInfo>,
    ) -> Option<Self> {
        let (target_path, main_repo_root, is_linked_worktree) = match (
            mission.worktree_path.as_ref(),
            mission.attached_repo_path.as_ref(),
        ) {
            (Some(wt), Some(root)) => (wt.clone(), root.clone(), !paths_match(wt, root)),
            (Some(wt), None) => (wt.clone(), wt.clone(), false),
            (None, Some(root)) => (root.clone(), root.clone(), false),
            (None, None) => return None,
        };

        let live_branch = git_info
            .and_then(|info| {
                let idx = info.selected_checkout_index(mission)?;
                info.worktrees.get(idx).map(|wt| wt.branch_label())
            })
            .filter(|b| !b.trim().is_empty());

        let branch = live_branch.unwrap_or_else(|| mission.branch.trim().to_string());

        let repo_name = mission
            .attached_repo_display_name()
            .map(str::to_string)
            .or_else(|| {
                mission
                    .resolve_repo(repos)
                    .map(|r| r.name.trim())
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            })
            .or_else(|| {
                main_repo_root
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            })
            .unwrap_or_default();

        let mission_title = mission.display_label(playbooks, "Task");

        Some(Self {
            target_path,
            main_repo_root,
            repo_name,
            branch,
            mission_title,
            is_linked_worktree,
        })
    }

    /// Selected worktree branch name, or the main repo's current checkout branch
    /// (falling back to the checkout directory name only for non-git folders).
    pub fn worktree_label(&self) -> String {
        if !self.branch.is_empty() {
            self.branch.clone()
        } else if let Some(name) = self
            .target_path
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            name.to_string()
        } else {
            self.mission_title.clone()
        }
    }
}

/// Result of running an `OpenTarget` launcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchOutcome {
    pub target_label: String,
    pub message: String,
}

/// Returns `true` when the backing CLI/binary for `target` is installed on this machine.
///
/// For `CustomCommand` targets whose program contains a `{{...}}` template placeholder,
/// returns `true` since the executable path is only known at launch time.
pub fn is_open_target_available(target: &OpenTarget) -> bool {
    match &target.kind {
        OpenTargetKind::Orca => orca::launcher().is_some(),
        OpenTargetKind::T3Code => t3_command().is_some(),
        OpenTargetKind::Herdr => resolve_herdr_app_binary().is_some(),
        OpenTargetKind::ClaudeDesktop => is_claude_desktop_available(),
        OpenTargetKind::CustomCommand { program, .. } => {
            let trimmed = program.trim();
            if trimmed.is_empty() {
                return false;
            }
            if trimmed.contains("{{") {
                return true;
            }
            resolve_cli_binary(trimmed).is_some()
        }
    }
}

/// Runs the selected `OpenTarget` against `ctx`.
///
/// Intended to be invoked on a background thread so UI frames stay responsive.
pub fn launch_open_target(
    target: &OpenTarget,
    ctx: &WorktreeLaunchContext,
) -> Result<LaunchOutcome, String> {
    if !ctx.target_path.exists() {
        return Err(format!(
            "Target path does not exist on disk: {}",
            ctx.target_path.display()
        ));
    }

    let label = if target.label.trim().is_empty() {
        "target".to_string()
    } else {
        target.label.trim().to_string()
    };

    match &target.kind {
        OpenTargetKind::Orca => orca::launch(&label, ctx),
        OpenTargetKind::T3Code => launch_t3_code(&label, ctx),
        OpenTargetKind::Herdr => launch_herdr(&label, ctx),
        OpenTargetKind::ClaudeDesktop => launch_claude_desktop(&label, ctx),
        OpenTargetKind::CustomCommand { program, args } => {
            launch_custom_command(&label, program, args, ctx)
        }
    }
}

/// Formats a portable shell `cd` command for the target checkout directory.
pub fn shell_cd_command(path: &Path) -> String {
    let raw = path.display().to_string();
    #[cfg(windows)]
    {
        let escaped = raw.replace('"', "`\"");
        format!("cd \"{escaped}\"")
    }
    #[cfg(not(windows))]
    {
        let escaped = raw.replace('\'', "'\\''");
        format!("cd '{escaped}'")
    }
}

/// Replaces supported `{{...}}` placeholders in a custom command template token.
pub fn expand_template(template: &str, ctx: &WorktreeLaunchContext) -> String {
    let wt = ctx.target_path.display().to_string();
    let root = ctx.main_repo_root.display().to_string();
    template
        .replace("{{worktree_path}}", &wt)
        .replace("{{repo_root}}", &root)
        .replace("{{branch}}", &ctx.branch)
        .replace("{{title}}", &ctx.mission_title)
        .replace("{{repo_name}}", &ctx.repo_name)
}

/// Splits a user-entered argument template string into tokens, respecting single and double quotes.
pub fn parse_args_template(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escape = false;
    let mut has_token = false;

    for ch in raw.chars() {
        if escape {
            current.push(ch);
            escape = false;
            has_token = true;
            continue;
        }
        if ch == '\\' && !in_single {
            escape = true;
            has_token = true;
            continue;
        }
        if ch == '\'' && !in_double {
            in_single = !in_single;
            has_token = true;
            continue;
        }
        if ch == '"' && !in_single {
            in_double = !in_double;
            has_token = true;
            continue;
        }
        if ch.is_whitespace() && !in_single && !in_double {
            if has_token {
                out.push(std::mem::take(&mut current));
                has_token = false;
            }
        } else {
            current.push(ch);
            has_token = true;
        }
    }
    if escape {
        current.push('\\');
    }
    if has_token {
        out.push(current);
    }
    out
}

/// Builds the concrete `(program, args)` to execute for a `CustomCommand` target.
pub fn build_custom_command_spec(
    program: &str,
    args: &[String],
    ctx: &WorktreeLaunchContext,
) -> Result<(String, Vec<String>), String> {
    let trimmed_program = program.trim();
    if trimmed_program.is_empty() {
        return Err("Custom target command is empty.".to_string());
    }

    let expanded_program = expand_template(trimmed_program, ctx);
    let mut expanded_args: Vec<String> = args
        .iter()
        .map(|arg| expand_template(arg, ctx))
        .filter(|arg| !arg.is_empty())
        .collect();

    if expanded_args.is_empty() && !trimmed_program.contains("{{worktree_path}}") {
        expanded_args.push(ctx.target_path.display().to_string());
    }

    Ok((expanded_program, expanded_args))
}

// MCP onboarding only needs evidence of the apps. Never execute a probe or
// infer installation from a saved profile or an ambiguous "t3" command.
pub(crate) fn mcp_guide_apps() -> (bool, bool) {
    let mut orca = orca::launcher().is_some();
    let mut t3 = packaged_t3_command().is_some();
    #[cfg(target_os = "linux")]
    {
        t3 |= resolve_cli_binary("t3code-desktop")
            .is_some_and(|p| p.is_absolute() && is_executable(&p));
        for root in ["/opt", "/usr/lib"] {
            let (o, t) = electron_apps(Path::new(root));
            orca |= o;
            t3 |= t;
        }
    }
    #[cfg(windows)]
    for root in directories::BaseDirs::new()
        .map(|d| d.data_local_dir().join("Programs"))
        .into_iter()
        .chain(std::env::var_os("ProgramFiles").map(PathBuf::from))
    {
        let (o, t) = electron_apps(&root);
        orca |= o;
        t3 |= t;
    }
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::NSWorkspace;
        use objc2_foundation::{NSBundle, NSString};
        // Launch Services knows about renamed and per-user app bundles, even
        // when no CLI has been linked or the bundled CLI has moved.
        let installed = |id: &str| {
            let id = NSString::from_str(id);
            NSWorkspace::sharedWorkspace()
                .URLForApplicationWithBundleIdentifier(&id)
                .and_then(|url| NSBundle::bundleWithURL(&url))
                .and_then(|bundle| bundle.executableURL())
                .and_then(|url| url.to_file_path())
                .is_some_and(|path| is_executable(&path))
        };
        orca |= installed("com.stablyai.orca");
        t3 |= installed("com.t3tools.t3code");
    }
    (orca, t3)
}

#[cfg(any(target_os = "linux", windows, test))]
fn electron_apps(root: &Path) -> (bool, bool) {
    let installed = |folders: &[&str], names: &[&str]| {
        folders.iter().any(|folder| {
            let app = root.join(folder);
            app.join("resources/app.asar").is_file()
                && names.iter().any(|name| {
                    is_executable(&app.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)))
                })
        })
    };
    (
        installed(&["Orca", "orca-ide", "orca"], &["Orca", "orca-ide", "orca"]),
        installed(
            &["T3 Code", "t3code", "t3-code"],
            &["T3 Code", "t3code", "t3-code", "t3code-desktop"],
        ),
    )
}

// Keep the menu and both launch actions on the same resolution path.
fn t3_command() -> Option<Command> {
    if let Some(bin) = resolve_cli_binary("t3").filter(|path| is_executable(path)) {
        return Some(Command::new(bin));
    }

    packaged_t3_command()
}

fn packaged_t3_command() -> Option<Command> {
    // Packaged T3 writes its own launcher even without an optional link on PATH.
    #[cfg(unix)]
    if let Some(home) = std::env::var("T3CODE_HOME")
        .ok()
        .map(|s| PathBuf::from(s.trim()))
        .filter(|p| p.is_absolute())
        .or_else(|| directories::BaseDirs::new().map(|d| d.home_dir().join(".t3")))
        && let Some(command) = t3_shim(&home)
    {
        return Some(command);
    }

    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::{NSRunningApplication, NSWorkspace};
        use objc2_foundation::{NSBundle, NSString};

        // The product name changes across releases (Alpha, Beta, ...).
        let id = NSString::from_str("com.t3tools.t3code");
        let running = NSRunningApplication::runningApplicationsWithBundleIdentifier(&id);
        t3_desktop_command(
            running
                .iter()
                .filter_map(|app| app.executableURL()?.to_file_path()),
            || {
                let url =
                    NSWorkspace::sharedWorkspace().URLForApplicationWithBundleIdentifier(&id)?;
                NSBundle::bundleWithURL(&url)?
                    .executableURL()?
                    .to_file_path()
            },
        )
    }
    #[cfg(not(target_os = "macos"))]
    None
}

#[cfg(unix)]
fn t3_shim(home: &Path) -> Option<Command> {
    let bin = home.join("bin/t3");
    is_executable(&bin).then(|| Command::new(bin))
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(any(target_os = "macos", all(test, unix)))]
fn t3_desktop_command(
    mut running: impl Iterator<Item = PathBuf>,
    installed: impl FnOnce() -> Option<PathBuf>,
) -> Option<Command> {
    running
        .find_map(t3_bundle_command)
        .or_else(|| installed().and_then(t3_bundle_command))
}

#[cfg(any(target_os = "macos", all(test, unix)))]
fn t3_bundle_command(executable: PathBuf) -> Option<Command> {
    // Mirror T3's DesktopCliShim. Opening a folder with Finder doesn't create a thread.
    let archive = executable.parent()?.parent()?.join("Resources/app.asar");
    if !is_executable(&executable) || !archive.is_file() {
        return None;
    }
    let mut command = Command::new(executable);
    command
        .env("ELECTRON_RUN_AS_NODE", "1")
        .arg(archive.join("apps/server/dist/bin.mjs"));
    Some(command)
}

fn run_t3_app(mut command: Command, path: &Path) -> Result<String, String> {
    run_command(command.arg("app").arg(path))
}

fn launch_t3_code(label: &str, ctx: &WorktreeLaunchContext) -> Result<LaunchOutcome, String> {
    let command = t3_command().ok_or_else(|| {
        "Could not find T3 Code. Start the desktop app or install the 't3' CLI.".to_string()
    })?;

    // `t3 app <path>` registers the directory if needed, focuses the running T3 Code
    // desktop app, and opens a fresh empty thread scoped to that path without sending a message.
    run_t3_app(command, &ctx.target_path).map_err(|err| {
        format!(
            "T3 Code failed to open {} (is the T3 Code desktop app running?): {err}",
            ctx.worktree_label()
        )
    })?;

    Ok(LaunchOutcome {
        target_label: label.to_string(),
        message: format!("Opened {} as a new thread in {label}", ctx.worktree_label()),
    })
}

/// Builds the `claude://code/new?folder=<path>` deep link for launching a new Claude Code
/// chat scoped to `folder` in the Claude Desktop app.
pub fn build_claude_desktop_code_url(folder: &Path) -> String {
    let encoded = percent_encode_query_component(&folder.to_string_lossy());
    format!("claude://code/new?folder={encoded}")
}

fn percent_encode_query_component(raw: &str) -> String {
    use std::fmt::Write as _;

    let mut out = String::with_capacity(raw.len());
    for &byte in raw.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// Returns `true` when the Claude Desktop app (or `claude://` URL handler) appears to be
/// installed on this machine.
pub fn is_claude_desktop_available() -> bool {
    #[cfg(target_os = "macos")]
    {
        if Path::new("/Applications/Claude.app").is_dir() {
            return true;
        }
        if let Some(base_dirs) = directories::BaseDirs::new()
            && base_dirs.home_dir().join("Applications/Claude.app").is_dir()
        {
            return true;
        }
        false
    }

    #[cfg(target_os = "windows")]
    {
        if resolve_cli_binary("claude-desktop").is_some() {
            return true;
        }
        if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
            let base = PathBuf::from(local_app_data);
            for rel in [
                "AnthropicClaude\\claude.exe",
                "AnthropicClaude\\Claude.exe",
                "Programs\\claude-desktop\\Claude.exe",
                "Programs\\Claude\\Claude.exe",
            ] {
                if base.join(rel).is_file() {
                    return true;
                }
            }
        }
        if let Some(program_files) = std::env::var_os("PROGRAMFILES")
            && PathBuf::from(program_files)
                .join("Claude\\Claude.exe")
                .is_file()
        {
            return true;
        }
        false
    }

    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        if resolve_cli_binary("claude-desktop").is_some() {
            return true;
        }
        if let Some(xdg_mime) = resolve_cli_binary("xdg-mime")
            && let Ok(output) = Command::new(xdg_mime)
                .args(["query", "default", "x-scheme-handler/claude"])
                .stdin(Stdio::null())
                .output()
            && output.status.success()
            && !String::from_utf8_lossy(&output.stdout).trim().is_empty()
        {
            return true;
        }
        false
    }
}

fn open_external_url(url: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        run_cli_command(Path::new("open"), &[OsStr::new(url)]).map(|_| ())
    }

    #[cfg(target_os = "windows")]
    {
        Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|err| format!("Failed to open URL via rundll32: {err}"))
    }

    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let opener = resolve_cli_binary("xdg-open").ok_or_else(|| {
            "Could not find 'xdg-open' to open Claude Desktop deep links.".to_string()
        })?;
        Command::new(opener)
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|err| format!("Failed to open URL via xdg-open: {err}"))
    }
}

fn launch_claude_desktop(
    label: &str,
    ctx: &WorktreeLaunchContext,
) -> Result<LaunchOutcome, String> {
    if !is_claude_desktop_available() {
        return Err(
            "Could not find the Claude Desktop app. Install Claude Desktop first.".to_string(),
        );
    }

    let url = build_claude_desktop_code_url(&ctx.target_path);
    open_external_url(&url).map_err(|err| {
        format!(
            "Claude Desktop failed to open {}: {err}",
            ctx.worktree_label()
        )
    })?;

    Ok(LaunchOutcome {
        target_label: label.to_string(),
        message: format!("Opened {} as a new chat in {label}", ctx.worktree_label()),
    })
}

fn launch_herdr(label: &str, ctx: &WorktreeLaunchContext) -> Result<LaunchOutcome, String> {
    let bin = resolve_herdr_app_binary().ok_or_else(|| {
        "Could not find the Herdr desktop app ('herdr-app' or /Applications/Herdr.app). Install the Herdr app first."
            .to_string()
    })?;

    let list_output = run_cli_command(&bin, &[OsStr::new("ls")]).map_err(|err| {
        format!("Could not reach the Herdr desktop app (is Herdr running?): {err}")
    })?;

    let parent_space_exists = herdr_workspace_list_contains_path(&list_output, &ctx.main_repo_root);
    let target_space_exists = herdr_workspace_list_contains_path(&list_output, &ctx.target_path);
    let wt_label = ctx.worktree_label();

    if ctx.is_linked_worktree {
        // Ensure the parent repository space exists so Herdr nests the worktree under it.
        if !parent_space_exists {
            create_herdr_app_space(&bin, &ctx.main_repo_root, None, false)?;
        }

        if !target_space_exists {
            create_herdr_app_space(&bin, &ctx.target_path, Some(&wt_label), true)?;
        }

        focus_herdr_desktop_app_best_effort();

        let note = if !parent_space_exists {
            " (opened repo space)"
        } else if target_space_exists {
            " (already open)"
        } else {
            ""
        };
        Ok(LaunchOutcome {
            target_label: label.to_string(),
            message: format!("Opened worktree '{wt_label}' in {label}{note}"),
        })
    } else {
        if !parent_space_exists {
            create_herdr_app_space(&bin, &ctx.main_repo_root, None, true)?;
        }
        focus_herdr_desktop_app_best_effort();
        let note = if parent_space_exists {
            " (already open)"
        } else {
            ""
        };
        Ok(LaunchOutcome {
            target_label: label.to_string(),
            message: format!("Opened space '{wt_label}' in {label}{note}"),
        })
    }
}

/// Formats the JSON payload for `herdr-app do space.new <json>`.
pub fn format_herdr_space_new_json(folder: &Path, name: Option<&str>, focus: bool) -> String {
    let mut parts = vec![format!(
        "\"folder\":\"{}\"",
        json_escape(&folder.display().to_string())
    )];
    if let Some(n) = name.map(str::trim).filter(|s| !s.is_empty()) {
        parts.push(format!("\"name\":\"{}\"", json_escape(n)));
    }
    parts.push(format!("\"focus\":{focus}"));
    format!("{{{}}}", parts.join(","))
}

fn json_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

fn create_herdr_app_space(
    bin: &Path,
    folder: &Path,
    name: Option<&str>,
    focus: bool,
) -> Result<(), String> {
    let payload = format_herdr_space_new_json(folder, name, focus);
    run_cli_command(
        bin,
        &[
            OsStr::new("do"),
            OsStr::new("space.new"),
            OsStr::new(&payload),
        ],
    )
    .map(|_| ())
    .map_err(|err| format!("Herdr failed to open space for {}: {err}", folder.display()))
}

/// Resolves the Herdr **desktop app** binary (`herdr-app` or macOS `Herdr.app`),
/// intentionally distinct from the `herdr` TUI binary.
pub fn resolve_herdr_app_binary() -> Option<PathBuf> {
    if let Some(bin) = resolve_cli_binary("herdr-app") {
        return Some(bin);
    }

    #[cfg(target_os = "macos")]
    {
        let mut macos_candidates = vec![
            PathBuf::from("/Applications/Herdr.app/Contents/MacOS/Herdr"),
            PathBuf::from("/Applications/Herdr.app/Contents/MacOS/herdr-app"),
        ];
        if let Some(base_dirs) = directories::BaseDirs::new() {
            let home = base_dirs.home_dir();
            macos_candidates.push(home.join("Applications/Herdr.app/Contents/MacOS/Herdr"));
            macos_candidates.push(home.join("Applications/Herdr.app/Contents/MacOS/herdr-app"));
        }
        for candidate in macos_candidates {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}

fn focus_herdr_desktop_app_best_effort() {
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open")
            .args(["-a", "Herdr"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

/// Checks whether `herdr workspace list` output already references `repo_root`.
pub fn herdr_workspace_list_contains_path(list_output: &str, repo_root: &Path) -> bool {
    if list_output.trim().is_empty() {
        return false;
    }

    let mut candidates = vec![repo_root.to_path_buf()];
    if let Ok(canon) = std::fs::canonicalize(repo_root)
        && !candidates.iter().any(|p| p == &canon)
    {
        candidates.push(canon);
    }

    let normalized_output = list_output.replace("\\\\", "\\").replace('\\', "/");

    for candidate in candidates {
        let norm_cand = candidate
            .to_string_lossy()
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_string();
        if norm_cand.is_empty() {
            continue;
        }

        // Check both full path and tilde-collapsed `~/...` variant (common in CLI table output).
        if path_appears_in_output(&normalized_output, &norm_cand) {
            return true;
        }
        if let Some(tilde_cand) = collapse_home_prefix(&norm_cand)
            && path_appears_in_output(&normalized_output, &tilde_cand)
        {
            return true;
        }
    }

    false
}

fn path_appears_in_output(haystack: &str, needle: &str) -> bool {
    let mut start = 0;
    while let Some(rel_idx) = haystack[start..].find(needle) {
        let abs_start = start + rel_idx;
        let abs_end = abs_start + needle.len();
        let before_ok = abs_start == 0
            || haystack[..abs_start]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_whitespace() || matches!(c, '"' | '\'' | ':' | '=' | ','));
        let after_ok = abs_end == haystack.len()
            || haystack[abs_end..]
                .chars()
                .next()
                .is_some_and(|c| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | '}' | ']' | '/'));
        if before_ok && after_ok {
            // Avoid matching a child directory like `/repo/sub` when checking `/repo`.
            if haystack[abs_end..].starts_with('/') {
                let next_after_slash = haystack[abs_end + 1..].chars().next();
                if next_after_slash.is_none_or(|c| {
                    c.is_whitespace() || matches!(c, '"' | '\'' | ',' | '}' | ']')
                }) {
                    return true;
                }
            } else {
                return true;
            }
        }
        start = abs_end;
    }
    false
}

fn collapse_home_prefix(norm_path: &str) -> Option<String> {
    let base_dirs = directories::BaseDirs::new()?;
    let norm_home = base_dirs
        .home_dir()
        .to_string_lossy()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_string();
    if norm_home.is_empty() {
        return None;
    }
    norm_path
        .strip_prefix(&norm_home)
        .filter(|rest| rest.is_empty() || rest.starts_with('/'))
        .map(|rest| format!("~{rest}"))
}

fn launch_custom_command(
    label: &str,
    program: &str,
    args: &[String],
    ctx: &WorktreeLaunchContext,
) -> Result<LaunchOutcome, String> {
    let (expanded_program, expanded_args) = build_custom_command_spec(program, args, ctx)?;
    let resolved_bin = resolve_cli_binary(&expanded_program)
        .unwrap_or_else(|| PathBuf::from(&expanded_program));

    Command::new(&resolved_bin)
        .args(&expanded_args)
        .current_dir(&ctx.target_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("Failed to launch '{expanded_program}': {err}"))?;

    Ok(LaunchOutcome {
        target_label: label.to_string(),
        message: format!("Opened {} in {label}", ctx.worktree_label()),
    })
}

fn run_cli_command(bin: &Path, args: &[&OsStr]) -> Result<String, String> {
    run_command(Command::new(bin).args(args))
}

fn run_command(command: &mut Command) -> Result<String, String> {
    let output = command.stdin(Stdio::null()).output().map_err(|err| {
        format!(
            "Failed to run '{}': {err}",
            Path::new(command.get_program()).display()
        )
    })?;

    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let detail = if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            format!("exited with {}", output.status)
        };
        Err(detail)
    }
}

/// Resolves a CLI binary on `PATH`, falling back to common user install directories
/// (helpful when ShipDeck is launched from macOS Finder/Dock or a desktop launcher
/// with a minimal `PATH`).
pub fn resolve_cli_binary(name: &str) -> Option<PathBuf> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }

    let as_path = Path::new(trimmed);
    if as_path.components().count() > 1 {
        return as_path.is_file().then(|| as_path.to_path_buf());
    }

    let candidate_names: Vec<String> = {
        #[cfg(windows)]
        {
            if trimmed.contains('.') {
                vec![trimmed.to_string()]
            } else {
                vec![
                    format!("{trimmed}.exe"),
                    format!("{trimmed}.cmd"),
                    format!("{trimmed}.bat"),
                    trimmed.to_string(),
                ]
            }
        }
        #[cfg(not(windows))]
        {
            vec![trimmed.to_string()]
        }
    };

    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            for cand in &candidate_names {
                let full = dir.join(cand);
                if full.is_file() {
                    return Some(full);
                }
            }
        }
    }

    let mut fallback_dirs: Vec<PathBuf> = Vec::new();
    if let Some(base_dirs) = directories::BaseDirs::new() {
        let home = base_dirs.home_dir();
        fallback_dirs.push(home.join(".local/bin"));
        fallback_dirs.push(home.join(".cargo/bin"));
        fallback_dirs.push(home.join("bin"));
    }
    #[cfg(not(windows))]
    {
        fallback_dirs.push(PathBuf::from("/opt/homebrew/bin"));
        fallback_dirs.push(PathBuf::from("/usr/local/bin"));
    }

    for dir in fallback_dirs {
        for cand in &candidate_names {
            let full = dir.join(cand);
            if full.is_file() {
                return Some(full);
            }
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Mission, Playbook, RepoProfile};

    #[test]
    fn guide_detection_requires_an_installed_app_not_an_unrelated_command() {
        use std::fs;
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        assert_eq!(electron_apps(root), (false, false));
        let executable = |name: &str| {
            let path = root.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
            fs::write(&path, "fixture").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
            }
        };
        executable("orca");
        executable("t3");
        fs::create_dir_all(root.join("Orca/resources")).unwrap();
        fs::create_dir_all(root.join("T3 Code/resources")).unwrap();
        executable("Orca/Orca");
        fs::write(root.join("T3 Code/resources/app.asar"), "fixture").unwrap();
        assert_eq!(electron_apps(root), (false, false));
        fs::write(root.join("Orca/resources/app.asar"), "fixture").unwrap();
        assert_eq!(electron_apps(root), (true, false));
        executable("T3 Code/T3 Code");
        assert_eq!(electron_apps(root), (true, true));
    }

    fn sample_context() -> WorktreeLaunchContext {
        WorktreeLaunchContext {
            target_path: PathBuf::from("/work/shipdeck-worktrees/feat-open-in"),
            main_repo_root: PathBuf::from("/work/shipdeck"),
            repo_name: "shipdeck".to_string(),
            branch: "feat/open-in".to_string(),
            mission_title: "Add Open In launcher".to_string(),
            is_linked_worktree: true,
        }
    }

    #[test]
    fn context_from_mission_returns_none_without_attached_paths() {
        let mission = Mission::default();
        assert!(WorktreeLaunchContext::from_mission(&mission, &[], &[]).is_none());
    }

    #[test]
    fn context_from_mission_distinguishes_linked_worktree_from_main_checkout() {
        let mut mission = Mission {
            title: "Review PR".to_string(),
            attached_repo_path: Some(PathBuf::from("/work/shipdeck")),
            attached_repo_name: "shipdeck".to_string(),
            branch: "main".to_string(),
            ..Mission::default()
        };

        let main_ctx =
            WorktreeLaunchContext::from_mission(&mission, &[], &[]).expect("main checkout ctx");
        assert!(!main_ctx.is_linked_worktree);
        assert_eq!(main_ctx.target_path, PathBuf::from("/work/shipdeck"));
        assert_eq!(main_ctx.main_repo_root, PathBuf::from("/work/shipdeck"));

        mission.worktree_path = Some(PathBuf::from("/work/shipdeck-worktrees/feat-x"));
        mission.branch = "feat/x".to_string();

        let wt_ctx = WorktreeLaunchContext::from_mission(
            &mission,
            &[RepoProfile::default()],
            &[Playbook::default()],
        )
        .expect("linked worktree ctx");
        assert!(wt_ctx.is_linked_worktree);
        assert_eq!(
            wt_ctx.target_path,
            PathBuf::from("/work/shipdeck-worktrees/feat-x")
        );
        assert_eq!(wt_ctx.main_repo_root, PathBuf::from("/work/shipdeck"));
        assert_eq!(wt_ctx.worktree_label(), "feat/x");
    }

    #[test]
    fn expand_template_replaces_all_placeholders() {
        let ctx = sample_context();
        let expanded = expand_template(
            "--cwd={{worktree_path}} --root={{repo_root}} --branch={{branch}} --title={{title}} --repo={{repo_name}}",
            &ctx,
        );
        assert_eq!(
            expanded,
            "--cwd=/work/shipdeck-worktrees/feat-open-in --root=/work/shipdeck --branch=feat/open-in --title=Add Open In launcher --repo=shipdeck"
        );
    }

    #[test]
    fn parse_args_template_handles_quotes_and_spaces() {
        let parsed = parse_args_template(r#"--title "My Feature" -w '{{worktree_path}}' plain"#);
        assert_eq!(
            parsed,
            vec!["--title", "My Feature", "-w", "{{worktree_path}}", "plain"]
        );
    }

    #[test]
    fn build_custom_command_spec_appends_target_path_when_args_empty() {
        let ctx = sample_context();
        let (prog, args) = build_custom_command_spec("cursor", &[], &ctx).expect("spec");
        assert_eq!(prog, "cursor");
        assert_eq!(args, vec!["/work/shipdeck-worktrees/feat-open-in"]);

        let (prog2, args2) = build_custom_command_spec(
            "zed",
            &["-n".to_string(), "{{worktree_path}}".to_string()],
            &ctx,
        )
        .expect("spec2");
        assert_eq!(prog2, "zed");
        assert_eq!(args2, vec!["-n", "/work/shipdeck-worktrees/feat-open-in"]);
    }

    #[test]
    fn herdr_workspace_list_matches_exact_path_without_false_prefix_match() {
        let repo = Path::new("/work/shipdeck");
        let list_with_repo = r#"[{"workspace_id":"ws-1","cwd":"/work/shipdeck"}]"#;
        assert!(herdr_workspace_list_contains_path(list_with_repo, repo));

        let list_with_trailing_slash = "ws-1  shipdeck  /work/shipdeck/\n";
        assert!(herdr_workspace_list_contains_path(
            list_with_trailing_slash,
            repo
        ));

        let list_with_similar_prefix = r#"[{"workspace_id":"ws-2","cwd":"/work/shipdeck-worktrees/feat-x"}]"#;
        assert!(!herdr_workspace_list_contains_path(
            list_with_similar_prefix,
            repo
        ));

        let list_with_subdir = r#"[{"workspace_id":"ws-3","cwd":"/work/shipdeck/sub"}]"#;
        assert!(!herdr_workspace_list_contains_path(list_with_subdir, repo));
    }

    #[test]
    fn app_settings_open_targets_round_trip_and_default_backfill() {
        use crate::model::{AppSettings, OpenTarget, OpenTargetKind};

        // Older settings.toml without `open_targets` should backfill all built-ins.
        let legacy_toml = "auto_copy_on_dispatch = true\n";
        let loaded: AppSettings = toml::from_str(legacy_toml).expect("parse legacy settings");
        assert_eq!(loaded.open_targets.len(), 4);
        assert_eq!(loaded.open_targets[0].kind, OpenTargetKind::T3Code);
        assert_eq!(loaded.open_targets[1].kind, OpenTargetKind::Herdr);
        assert_eq!(loaded.open_targets[2].kind, OpenTargetKind::ClaudeDesktop);

        // Existing settings.toml that predates Claude Desktop should backfill it without disturbing existing targets.
        let mut partial = AppSettings {
            open_targets: vec![
                OpenTarget {
                    id: "t3code".to_string(),
                    label: "T3 Code".to_string(),
                    kind: OpenTargetKind::T3Code,
                    enabled: false,
                },
                OpenTarget {
                    id: "herdr".to_string(),
                    label: "Herdr".to_string(),
                    kind: OpenTargetKind::Herdr,
                    enabled: true,
                },
            ],
            ..AppSettings::default()
        };
        partial.ensure_builtin_open_targets();
        assert_eq!(partial.open_targets.len(), 4);
        assert!(!partial.open_targets[0].enabled);
        assert_eq!(partial.open_targets[2].kind, OpenTargetKind::ClaudeDesktop);
        assert!(partial.open_targets[2].enabled);
        assert_eq!(partial.open_targets[3].kind, OpenTargetKind::Orca);
        assert!(partial.open_targets[3].enabled);

        // Adding a custom launcher round-trips cleanly through TOML.
        let mut updated = loaded;
        updated.open_targets.push(OpenTarget {
            id: "custom-cursor".to_string(),
            label: "Cursor".to_string(),
            kind: OpenTargetKind::CustomCommand {
                program: "cursor".to_string(),
                args: vec!["{{worktree_path}}".to_string()],
            },
            enabled: true,
        });
        let serialized = toml::to_string(&updated).expect("serialize settings");
        let reloaded: AppSettings = toml::from_str(&serialized).expect("reload settings");
        assert_eq!(reloaded.open_targets, updated.open_targets);
    }

    #[cfg(unix)]
    #[test]
    fn t3_desktop_launcher_preserves_worktree_and_prefers_running_bundle() {
        use std::fs;
        use std::os::unix::fs::PermissionsExt;

        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let home = root.join(".t3");
        let shim = home.join("bin/t3");
        fs::create_dir_all(shim.parent().unwrap()).unwrap();
        fs::write(&shim, "#!/bin/sh\nprintf '%s\\n' \"$@\"\n").unwrap();
        assert!(t3_shim(&home).is_none());
        fs::set_permissions(&shim, fs::Permissions::from_mode(0o755)).unwrap();
        let command = t3_shim(&home).unwrap();
        assert_eq!(command.get_program(), shim);
        assert_eq!(
            run_t3_app(command, Path::new("/work/a b")).unwrap(),
            "app\n/work/a b\n"
        );

        let bundle = |location: &str| {
            let contents = root.join(location).join("Contents");
            let exe = contents.join("MacOS/T3 Code (Beta)");
            fs::create_dir_all(exe.parent().unwrap()).unwrap();
            fs::write(
                &exe,
                r#"#!/bin/sh
printf '%s\n' "$ELECTRON_RUN_AS_NODE" "$@"
"#,
            )
            .unwrap();
            fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
            assert!(t3_bundle_command(exe.clone()).is_none());
            fs::create_dir_all(contents.join("Resources")).unwrap();
            fs::write(contents.join("Resources/app.asar"), []).unwrap();
            exe
        };
        let installed = bundle("Applications/T3 Code (Beta).app");
        let running = bundle("Downloads/Renamed.app");
        assert!(t3_desktop_command(std::iter::empty(), || None).is_none());
        let fallback = t3_desktop_command([root.join("missing")].into_iter(), || {
            Some(installed.clone())
        })
        .unwrap();
        assert_eq!(fallback.get_program(), installed);
        let command =
            t3_desktop_command([running.clone()].into_iter(), || panic!("already running"))
                .unwrap();
        assert_eq!(command.get_program(), running);
        let output = run_t3_app(command, Path::new("/work/a b")).unwrap();
        let archive = root.join("Downloads/Renamed.app/Contents/Resources/app.asar");
        assert_eq!(
            output,
            format!(
                "1\n{}/apps/server/dist/bin.mjs\napp\n/work/a b\n",
                archive.display()
            )
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn is_open_target_available_checks_binary_existence() {
        use crate::model::{OpenTarget, OpenTargetKind};

        let missing = OpenTarget {
            id: "missing".to_string(),
            label: "Missing".to_string(),
            kind: OpenTargetKind::CustomCommand {
                program: "shipdeck-nonexistent-binary-9f8e7d6c".to_string(),
                args: Vec::new(),
            },
            enabled: true,
        };
        assert!(!is_open_target_available(&missing));

        let templated = OpenTarget {
            id: "templated".to_string(),
            label: "Templated".to_string(),
            kind: OpenTargetKind::CustomCommand {
                program: "{{repo_root}}/scripts/open.sh".to_string(),
                args: Vec::new(),
            },
            enabled: true,
        };
        assert!(is_open_target_available(&templated));

        let temp_dir = std::env::temp_dir().join(format!(
            "shipdeck-open-in-test-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&temp_dir).expect("create temp dir");
        let fake_bin = temp_dir.join("fake-editor");
        std::fs::write(&fake_bin, "#!/bin/sh\n").expect("write fake bin");

        let present = OpenTarget {
            id: "present".to_string(),
            label: "Fake Editor".to_string(),
            kind: OpenTargetKind::CustomCommand {
                program: fake_bin.display().to_string(),
                args: Vec::new(),
            },
            enabled: true,
        };
        assert!(is_open_target_available(&present));

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn format_herdr_space_new_json_escapes_paths_and_optional_name() {
        let payload = format_herdr_space_new_json(
            Path::new("/Users/me/code/my \"repo\""),
            Some("feat/open-in"),
            true,
        );
        assert_eq!(
            payload,
            r#"{"folder":"/Users/me/code/my \"repo\"","name":"feat/open-in","focus":true}"#
        );

        let unnamed = format_herdr_space_new_json(Path::new("/work/shipdeck"), None, false);
        assert_eq!(unnamed, r#"{"folder":"/work/shipdeck","focus":false}"#);
    }

    #[test]
    fn build_claude_desktop_code_url_percent_encodes_folder_paths() {
        assert_eq!(
            build_claude_desktop_code_url(Path::new("/Users/me/my repo/worktree-1")),
            "claude://code/new?folder=%2FUsers%2Fme%2Fmy%20repo%2Fworktree-1"
        );
        assert_eq!(
            build_claude_desktop_code_url(Path::new(r"C:\Users\me\repo&branch#1")),
            "claude://code/new?folder=C%3A%5CUsers%5Cme%5Crepo%26branch%231"
        );
    }
}
