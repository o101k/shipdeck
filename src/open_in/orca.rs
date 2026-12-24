use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use super::{LaunchOutcome, WorktreeLaunchContext, is_executable, resolve_cli_binary, run_command};
use crate::repo_inspect::{inspect_git_workspace, paths_match};

// Orca supplies ORCA_CLI_COMMAND to its own terminals. Elsewhere look for the
// installed CLI or the same private launcher the desktop app uses.
pub(super) fn launcher() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("ORCA_CLI_COMMAND")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && is_executable(p))
    {
        return Some(path);
    }

    // On Linux, bare "orca" is GNOME's screen reader.
    let name = if cfg!(target_os = "linux") {
        "orca-ide"
    } else if cfg!(windows) {
        "orca.exe"
    } else {
        "orca"
    };
    if let Some(path) = resolve_cli_binary(name).filter(|p| is_executable(p)) {
        return Some(path);
    }
    orca_desktop_launcher()
}

#[cfg(target_os = "linux")]
fn orca_desktop_launcher() -> Option<PathBuf> {
    let profile = std::env::var_os("ORCA_USER_DATA_PATH")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| directories::BaseDirs::new().map(|d| d.config_dir().join("orca")));
    profile
        .into_iter()
        .map(|dir| dir.join("linux-orca-cli-shim/orca"))
        .chain(
            ["/opt/Orca", "/opt/orca-ide", "/opt/orca"]
                .map(|dir| Path::new(dir).join("resources/bin/orca-ide")),
        )
        .find(|p| is_executable(p))
}

#[cfg(windows)]
fn orca_desktop_launcher() -> Option<PathBuf> {
    directories::BaseDirs::new()
        .map(|d| {
            d.data_local_dir()
                .join("Programs/orca/resources/bin/orca.exe")
        })
        .filter(|p| is_executable(p))
}

#[cfg(target_os = "macos")]
fn orca_desktop_launcher() -> Option<PathBuf> {
    use objc2_app_kit::{NSRunningApplication, NSWorkspace};
    use objc2_foundation::NSString;

    let id = NSString::from_str("com.stablyai.orca");
    let launcher = |bundle: PathBuf| {
        let path = bundle.join("Contents/Resources/bin/orca");
        is_executable(&path).then_some(path)
    };
    NSRunningApplication::runningApplicationsWithBundleIdentifier(&id)
        .iter()
        .find_map(|app| launcher(app.bundleURL()?.to_file_path()?))
        .or_else(|| {
            let url = NSWorkspace::sharedWorkspace().URLForApplicationWithBundleIdentifier(&id)?;
            launcher(url.to_file_path()?)
        })
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn orca_desktop_launcher() -> Option<PathBuf> {
    None
}

struct Orca(PathBuf);

impl Orca {
    fn call(&self, args: &[&str]) -> Result<Value, String> {
        let mut cmd = Command::new(&self.0);
        cmd.args(args).arg("--json");
        // Override inherited pairing for commands that support remote targets.
        if args[0] != "window" {
            cmd.args(["--environment", "local"]);
        }
        let output = run_command(&mut cmd)?;
        let mut response: Value = serde_json::from_str(&output)
            .map_err(|err| format!("Invalid Orca {} response: {err}", args[0]))?;
        response
            .get_mut("result")
            .map(Value::take)
            .ok_or_else(|| format!("Missing result from Orca {}", args[0]))
    }

    fn repo_id(&self, root: &Path) -> Result<String, String> {
        let listed = self.call(&["repo", "list"])?;
        let repos = listed["repos"]
            .as_array()
            .ok_or("Invalid Orca repository list")?;
        let mut matches = repos.iter().filter(|repo| local_repo_at(repo, root));
        let added;
        let repo = match matches.next() {
            Some(repo) if matches.next().is_none() => repo,
            Some(_) => return Err("Multiple local Orca projects match this repository".into()),
            None => {
                added = self.call(&["repo", "add", "--kind", "git", "--path", path_arg(root)?])?;
                &added["repo"]
            }
        };
        if !local_repo_at(repo, root) || repo["kind"] == "folder" || !repo["hiddenAt"].is_null() {
            return Err("Orca needs a visible local Git project for this checkout".into());
        }
        Ok(field(repo, "id")?.to_owned())
    }

    fn select(&self, root: &Path, checkout: &Path) -> Result<(), String> {
        // Plain open may restore a closed main window. Leave a live desktop
        // alone, including when a detached workspace owns the selection.
        let mut status = self.call(&["status"])?;
        if status["app"]["desktopWindowStatus"] != "available" {
            status = self.call(&["open"])?;
        }
        // The renderer can be up before the worktree catalog is ready.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while status["runtime"]["state"] == "graph_not_ready" {
            if std::time::Instant::now() >= deadline {
                return Err("Orca's workspace catalog is still loading".into());
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
            status = self.call(&["status"])?;
        }
        let checkout_arg = path_arg(checkout)?;
        let repo = self.repo_id(root)?;
        // Unlike the visibility-filtered list, show resolves externally created
        // Git worktrees and can refresh a stale catalog on an exact ID miss.
        let selector = format!("id:{repo}::{checkout_arg}");
        let shown = self.call(&["worktree", "show", "--worktree", &selector])?;
        let wt = &shown["worktree"];
        let id = field(wt, "id")?;
        if wt["repoId"] != repo
            || wt["hostId"] != "local"
            || wt["isArchived"] == true
            || !paths_match(Path::new(field(wt, "path")?), checkout)
        {
            return Err("Orca did not resolve the selected local Git worktree".into());
        }
        let target = match wt["identity"]["key"].as_str() {
            Some(key) if wt["identity"]["executionHostId"] == "local" => format!("identity:{key}"),
            Some(_) => return Err("Orca returned a conflicting worktree host".into()),
            None => format!("id:{id}"),
        };
        let activated = self.call(&["worktree", "activate", "--worktree", &target])?;
        if activated["hostWindow"] != "requested" || activated["worktreeId"] != id {
            return Err("Orca could not request selection in an existing desktop window".into());
        }

        // Match Orca's workspaceIdentityOf and default ownership. Focusing
        // "main" unconditionally could reopen it when only a pop-out is live.
        let listed = self.call(&["window", "list"])?;
        let owners = listed["ownerByWorkspace"]
            .as_object()
            .ok_or("Missing Orca window ownership")?;
        let owner = owners
            .get(&format!("local|{id}"))
            .map_or(Ok("main"), |v| v.as_str().ok_or("Invalid Orca window key"))?;
        if !listed["windows"].as_array().is_some_and(|windows| {
            windows
                .iter()
                .any(|w| w["live"] == true && w["windowKey"] == owner)
        }) {
            return Err("The Orca window for this worktree is no longer open".into());
        }
        if self.call(&["window", "focus", owner])?["focused"] != true {
            return Err("Orca could not focus the selected window".into());
        }
        Ok(())
    }
}

fn field<'a>(row: &'a Value, key: &str) -> Result<&'a str, String> {
    row[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("Missing Orca {key}"))
}

fn local_repo_at(repo: &Value, root: &Path) -> bool {
    (repo["executionHostId"].is_null() || repo["executionHostId"] == "local")
        && repo["connectionId"].is_null()
        && repo["path"]
            .as_str()
            .is_some_and(|p| paths_match(Path::new(p), root))
}

fn path_arg(path: &Path) -> Result<&str, String> {
    let text = path.to_str().ok_or("Orca requires UTF-8 paths")?;
    // Windows canonicalize returns extended paths, unlike Git's checkout IDs.
    #[cfg(windows)]
    let text = text.strip_prefix(r"\\?\").unwrap_or(text);
    Ok(text)
}

pub(super) fn launch(label: &str, ctx: &WorktreeLaunchContext) -> Result<LaunchOutcome, String> {
    let orca = Orca(launcher().ok_or("Could not find the Orca CLI or desktop launcher.")?);
    let checkout = ctx
        .target_path
        .canonicalize()
        .map_err(|err| err.to_string())?;
    let git = inspect_git_workspace(&checkout)?;
    let root = git
        .main_repo_root
        .filter(|root| {
            paths_match(root, &ctx.main_repo_root)
                && git
                    .worktrees
                    .iter()
                    .any(|wt| paths_match(&wt.path, &checkout))
        })
        .ok_or("Select an existing Git checkout of the attached repository")?;
    let root = root.canonicalize().map_err(|err| err.to_string())?;
    orca.select(&root, &checkout)
        .map_err(|err| format!("Orca could not open {}: {err}", ctx.worktree_label()))?;
    Ok(LaunchOutcome {
        target_label: label.to_string(),
        message: format!("Asked {label} to select {}", ctx.worktree_label()),
    })
}
