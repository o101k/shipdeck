use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const CURRENT_GIT_SHA: &str = env!("SHIPDECK_GIT_SHA");
pub const DEFAULT_SOURCE_DIR: &str = env!("CARGO_MANIFEST_DIR");
pub const UPDATE_SOURCE_ENV_VAR: &str = "SHIPDECK_UPDATE_SOURCE";
pub const MANIFEST_REL_PATH: &str = "Contents/Resources/update-manifest.toml";
pub const BUNDLE_EXE_REL_PATH: &str = "Contents/MacOS/shipdeck";
const DEFAULT_POLL_INTERVAL: Duration = Duration::from_secs(2);

pub fn format_version_string() -> String {
    if CURRENT_GIT_SHA.is_empty() || CURRENT_GIT_SHA == "unknown" {
        format!("shipdeck {CURRENT_VERSION}")
    } else {
        format!("shipdeck {CURRENT_VERSION} ({CURRENT_GIT_SHA})")
    }
}

pub fn format_build_info_toml() -> String {
    format!(
        "version = {:?}\ngit_sha = {:?}\n",
        CURRENT_VERSION, CURRENT_GIT_SHA
    )
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateManifest {
    pub version: String,
    #[serde(default)]
    pub git_sha: String,
    #[serde(default)]
    pub built_at: u64,
}

impl UpdateManifest {
    pub fn current_default() -> Self {
        Self {
            version: CURRENT_VERSION.to_string(),
            git_sha: CURRENT_GIT_SHA.to_string(),
            built_at: 0,
        }
    }

    pub fn load_from_bundle(bundle_path: &Path) -> Option<Self> {
        let raw = std::fs::read_to_string(bundle_path.join(MANIFEST_REL_PATH)).ok()?;
        toml::from_str(&raw).ok()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BinaryFingerprint {
    pub len: u64,
    pub modified: Option<SystemTime>,
    pub inode: Option<u64>,
}

impl BinaryFingerprint {
    pub fn of(path: &Path) -> Option<Self> {
        let meta = std::fs::metadata(path).ok()?;
        #[cfg(unix)]
        let inode = {
            use std::os::unix::fs::MetadataExt;
            Some(meta.ino())
        };
        #[cfg(not(unix))]
        let inode = None;

        Some(Self {
            len: meta.len(),
            modified: meta.modified().ok(),
            inode,
        })
    }

    pub fn is_newer_than(&self, other: &Self) -> bool {
        match (self.modified, other.modified) {
            (Some(a), Some(b)) => a
                .duration_since(b)
                .is_ok_and(|delta| delta >= Duration::from_secs(1)),
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateReason {
    NewVersion,
    NewCommit,
    NewBinary,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateStrategy {
    ReplaceAppBundle {
        source_bundle: PathBuf,
        target_bundle: PathBuf,
    },
    RelaunchAppBundle {
        bundle_path: PathBuf,
    },
    RelaunchBinary {
        binary_path: PathBuf,
        args: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateCandidate {
    pub new_version: String,
    pub new_git_sha: String,
    pub current_version: String,
    pub current_git_sha: String,
    pub reason: UpdateReason,
    pub strategy: UpdateStrategy,
}

impl UpdateCandidate {
    pub fn button_label(&self) -> String {
        match self.reason {
            UpdateReason::NewVersion => format!("Update v{}", self.new_version),
            UpdateReason::NewCommit => {
                let sha = short_sha(&self.new_git_sha);
                if sha.is_empty() {
                    "Update ready".to_string()
                } else {
                    format!("Update ({sha})")
                }
            }
            UpdateReason::NewBinary => "Update ready".to_string(),
        }
    }

    pub fn hover_summary(&self) -> String {
        let cur = format_build_tag(&self.current_version, &self.current_git_sha);
        let next = format_build_tag(&self.new_version, &self.new_git_sha);
        let action = match &self.strategy {
            UpdateStrategy::ReplaceAppBundle {
                source_bundle,
                target_bundle,
            } => format!(
                "Click to install {} over {} and restart.",
                source_bundle.display(),
                target_bundle.display()
            ),
            UpdateStrategy::RelaunchAppBundle { bundle_path } => {
                format!("Click to restart {}.", bundle_path.display())
            }
            UpdateStrategy::RelaunchBinary { binary_path, .. } => {
                format!("Click to restart {}.", binary_path.display())
            }
        };

        match self.reason {
            UpdateReason::NewVersion => format!("New version detected: {cur} -> {next}\n{action}"),
            UpdateReason::NewCommit => format!("New build detected: {cur} -> {next}\n{action}"),
            UpdateReason::NewBinary => format!("Rebuilt binary detected ({next})\n{action}"),
        }
    }

    pub fn toast_message(&self) -> String {
        match self.reason {
            UpdateReason::NewVersion => {
                format!("Update v{} ready — click Update to restart", self.new_version)
            }
            UpdateReason::NewCommit => {
                let sha = short_sha(&self.new_git_sha);
                if sha.is_empty() {
                    "New build ready — click Update to restart".to_string()
                } else {
                    format!("New build ({sha}) ready — click Update to restart")
                }
            }
            UpdateReason::NewBinary => "New build ready — click Update to restart".to_string(),
        }
    }
}

pub struct UpdateMonitor {
    running_exe: Option<PathBuf>,
    running_bundle: Option<PathBuf>,
    staged_bundle: Option<PathBuf>,
    startup_fingerprint: Option<BinaryFingerprint>,
    startup_manifest: UpdateManifest,
    launch_args: Vec<String>,
    last_poll: Instant,
    poll_interval: Duration,
    available: Option<UpdateCandidate>,
    notified: bool,
    enabled: bool,
}

impl UpdateMonitor {
    pub fn for_current_process() -> Self {
        let running_exe = std::env::current_exe().ok();
        let running_bundle = running_exe
            .as_deref()
            .and_then(app_bundle_root_from_exe);
        let staged_bundle = running_bundle.as_ref().map(|_| default_staged_bundle_path());
        let startup_fingerprint = running_exe.as_deref().and_then(BinaryFingerprint::of);
        let startup_manifest = running_bundle
            .as_deref()
            .and_then(UpdateManifest::load_from_bundle)
            .unwrap_or_else(UpdateManifest::current_default);
        let launch_args = sanitized_relaunch_args(std::env::args().skip(1));

        Self {
            running_exe,
            running_bundle,
            staged_bundle,
            startup_fingerprint,
            startup_manifest,
            launch_args,
            last_poll: Instant::now() - DEFAULT_POLL_INTERVAL,
            poll_interval: DEFAULT_POLL_INTERVAL,
            available: None,
            notified: false,
            enabled: true,
        }
    }

    pub fn disabled() -> Self {
        Self {
            running_exe: None,
            running_bundle: None,
            staged_bundle: None,
            startup_fingerprint: None,
            startup_manifest: UpdateManifest::current_default(),
            launch_args: Vec::new(),
            last_poll: Instant::now(),
            poll_interval: DEFAULT_POLL_INTERVAL,
            available: None,
            notified: false,
            enabled: false,
        }
    }

    pub fn with_paths(
        running_exe: PathBuf,
        staged_bundle: Option<PathBuf>,
        startup_manifest: UpdateManifest,
        launch_args: Vec<String>,
    ) -> Self {
        let running_bundle = app_bundle_root_from_exe(&running_exe);
        let startup_fingerprint = BinaryFingerprint::of(&running_exe);
        Self {
            running_exe: Some(running_exe),
            running_bundle,
            staged_bundle,
            startup_fingerprint,
            startup_manifest,
            launch_args: sanitized_relaunch_args(launch_args),
            last_poll: Instant::now() - DEFAULT_POLL_INTERVAL,
            poll_interval: Duration::ZERO,
            available: None,
            notified: false,
            enabled: true,
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn available(&self) -> Option<&UpdateCandidate> {
        self.available.as_ref()
    }

    pub fn set_available(&mut self, candidate: Option<UpdateCandidate>) {
        self.available = candidate;
        if self.available.is_none() {
            self.notified = false;
        }
    }

    /// Polls for an updated binary or app bundle if the poll interval has elapsed.
    /// Returns a toast message once when an update is first discovered.
    pub fn poll_if_due(&mut self) -> Option<String> {
        if !self.enabled || self.last_poll.elapsed() < self.poll_interval {
            return None;
        }
        self.last_poll = Instant::now();
        self.check_now()
    }

    pub fn check_now(&mut self) -> Option<String> {
        if !self.enabled {
            return None;
        }
        let detected = self.detect_candidate();
        let newly_discovered = detected.is_some() && !self.notified;
        self.available = detected;
        if newly_discovered {
            self.notified = true;
            return self.available.as_ref().map(UpdateCandidate::toast_message);
        }
        if self.available.is_none() {
            self.notified = false;
        }
        None
    }

    fn detect_candidate(&self) -> Option<UpdateCandidate> {
        let running_exe = self.running_exe.as_deref()?;
        let startup_fp = self.startup_fingerprint?;

        // 1. Check if the running executable itself was replaced on disk (in-place or symlinked).
        if let Some(current_fp) = BinaryFingerprint::of(running_exe)
            && current_fp != startup_fp
        {
            let disk_manifest = self
                .running_bundle
                .as_deref()
                .and_then(UpdateManifest::load_from_bundle);
            let (new_version, new_git_sha) = match disk_manifest {
                Some(m) => (m.version, m.git_sha),
                None => (
                    self.startup_manifest.version.clone(),
                    self.startup_manifest.git_sha.clone(),
                ),
            };
            let reason = classify_reason(
                &self.startup_manifest.version,
                &self.startup_manifest.git_sha,
                &new_version,
                &new_git_sha,
            );
            let strategy = match &self.running_bundle {
                Some(bundle_path) => UpdateStrategy::RelaunchAppBundle {
                    bundle_path: bundle_path.clone(),
                },
                None => UpdateStrategy::RelaunchBinary {
                    binary_path: running_exe.to_path_buf(),
                    args: self.launch_args.clone(),
                },
            };
            return Some(UpdateCandidate {
                new_version,
                new_git_sha,
                current_version: self.startup_manifest.version.clone(),
                current_git_sha: self.startup_manifest.git_sha.clone(),
                reason,
                strategy,
            });
        }

        // 2. If running from an installed `.app` bundle, check the staged bundle in `<repo>/dist/ShipDeck.app`.
        let running_bundle = self.running_bundle.as_deref()?;
        let staged_bundle = self.staged_bundle.as_deref()?;
        if !staged_bundle.exists() || same_canonical_path(running_bundle, staged_bundle) {
            return None;
        }

        let staged_exe = staged_bundle.join(BUNDLE_EXE_REL_PATH);
        let staged_fp = BinaryFingerprint::of(&staged_exe)?;
        let staged_manifest = UpdateManifest::load_from_bundle(staged_bundle);

        let is_newer = match &staged_manifest {
            Some(m) if m.built_at > 0 && self.startup_manifest.built_at > 0 => {
                m.built_at > self.startup_manifest.built_at
                    || (m.built_at >= self.startup_manifest.built_at
                        && (m.version != self.startup_manifest.version
                            || (!m.git_sha.is_empty()
                                && m.git_sha != self.startup_manifest.git_sha)))
            }
            Some(m) => {
                staged_fp.is_newer_than(&startup_fp)
                    || (staged_fp != startup_fp
                        && (m.version != self.startup_manifest.version
                            || (!m.git_sha.is_empty()
                                && m.git_sha != self.startup_manifest.git_sha)))
            }
            None => staged_fp.is_newer_than(&startup_fp),
        };

        if !is_newer {
            return None;
        }

        let (new_version, new_git_sha) = match staged_manifest {
            Some(m) => (m.version, m.git_sha),
            None => (
                self.startup_manifest.version.clone(),
                self.startup_manifest.git_sha.clone(),
            ),
        };
        let reason = classify_reason(
            &self.startup_manifest.version,
            &self.startup_manifest.git_sha,
            &new_version,
            &new_git_sha,
        );

        Some(UpdateCandidate {
            new_version,
            new_git_sha,
            current_version: self.startup_manifest.version.clone(),
            current_git_sha: self.startup_manifest.git_sha.clone(),
            reason,
            strategy: UpdateStrategy::ReplaceAppBundle {
                source_bundle: staged_bundle.to_path_buf(),
                target_bundle: running_bundle.to_path_buf(),
            },
        })
    }
}

pub fn app_bundle_root_from_exe(exe_path: &Path) -> Option<PathBuf> {
    let macos_dir = exe_path.parent()?;
    if macos_dir.file_name()?.to_str()? != "MacOS" {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name()?.to_str()? != "Contents" {
        return None;
    }
    let bundle_dir = contents_dir.parent()?;
    if bundle_dir.extension()?.to_str()? != "app" {
        return None;
    }
    Some(bundle_dir.to_path_buf())
}

pub fn default_staged_bundle_path() -> PathBuf {
    let base = std::env::var_os(UPDATE_SOURCE_ENV_VAR)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_SOURCE_DIR));

    if base.extension().and_then(|e| e.to_str()) == Some("app") {
        base
    } else {
        base.join("dist").join("ShipDeck.app")
    }
}

/// Spawns a detached helper process that waits for this process to exit,
/// installs the updated app bundle if needed, and relaunches ShipDeck.
pub fn spawn_update_and_restart(candidate: &UpdateCandidate) -> Result<(), String> {
    let pid = std::process::id().to_string();

    #[cfg(unix)]
    {
        match &candidate.strategy {
            UpdateStrategy::ReplaceAppBundle {
                source_bundle,
                target_bundle,
            } => {
                if !source_bundle.exists() {
                    return Err(format!(
                        "Staged app bundle not found at {}",
                        source_bundle.display()
                    ));
                }
                let script = r#"
pid="$1"
src="$2"
dst="$3"
i=0
while kill -0 "$pid" 2>/dev/null && [ "$i" -lt 100 ]; do
    sleep 0.1
    i=$((i + 1))
done
tmp="${dst}.updating"
bak="${dst}.previous"
rm -rf "$tmp" "$bak"
if ditto "$src" "$tmp"; then
    if [ -e "$dst" ]; then
        mv "$dst" "$bak" || { rm -rf "$tmp"; exit 1; }
    fi
    if mv "$tmp" "$dst"; then
        rm -rf "$bak"
    else
        [ -e "$bak" ] && mv "$bak" "$dst"
        exit 1
    fi
else
    rm -rf "$tmp"
    exit 1
fi
open "$dst"
"#;
                Command::new("/bin/sh")
                    .arg("-c")
                    .arg(script)
                    .arg("shipdeck-updater")
                    .arg(&pid)
                    .arg(source_bundle)
                    .arg(target_bundle)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .map_err(|err| format!("Failed to launch updater helper: {err}"))?;
                Ok(())
            }
            UpdateStrategy::RelaunchAppBundle { bundle_path } => {
                if !bundle_path.exists() {
                    return Err(format!(
                        "App bundle not found at {}",
                        bundle_path.display()
                    ));
                }
                let script = r#"
pid="$1"
dst="$2"
shift 2
i=0
while kill -0 "$pid" 2>/dev/null && [ "$i" -lt 100 ]; do
    sleep 0.1
    i=$((i + 1))
done
if [ "$#" -gt 0 ]; then
    open "$dst" --args "$@"
else
    open "$dst"
fi
"#;
                Command::new("/bin/sh")
                    .arg("-c")
                    .arg(script)
                    .arg("shipdeck-updater")
                    .arg(&pid)
                    .arg(bundle_path)
                    .args(sanitized_relaunch_args(std::env::args().skip(1)))
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .map_err(|err| format!("Failed to launch restart helper: {err}"))?;
                Ok(())
            }
            UpdateStrategy::RelaunchBinary { binary_path, args } => {
                if !binary_path.exists() {
                    return Err(format!("Binary not found at {}", binary_path.display()));
                }
                let script = r#"
pid="$1"
bin="$2"
shift 2
i=0
while kill -0 "$pid" 2>/dev/null && [ "$i" -lt 100 ]; do
    sleep 0.1
    i=$((i + 1))
done
exec "$bin" "$@"
"#;
                let mut cmd = Command::new("/bin/sh");
                cmd.arg("-c")
                    .arg(script)
                    .arg("shipdeck-updater")
                    .arg(&pid)
                    .arg(binary_path);
                for arg in args {
                    cmd.arg(arg);
                }
                cmd.stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .map_err(|err| format!("Failed to launch restart helper: {err}"))?;
                Ok(())
            }
        }
    }

    #[cfg(not(unix))]
    {
        let _ = pid;
        match &candidate.strategy {
            UpdateStrategy::RelaunchBinary { binary_path, args } => {
                Command::new(binary_path)
                    .args(args)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .map_err(|err| format!("Failed to relaunch binary: {err}"))?;
                Ok(())
            }
            UpdateStrategy::ReplaceAppBundle { .. } | UpdateStrategy::RelaunchAppBundle { .. } => {
                Err("App bundle updates are only supported on macOS".to_string())
            }
        }
    }
}

fn classify_reason(
    current_version: &str,
    current_sha: &str,
    new_version: &str,
    new_git_sha: &str,
) -> UpdateReason {
    if !new_version.is_empty() && new_version != current_version {
        UpdateReason::NewVersion
    } else if !new_git_sha.is_empty()
        && new_git_sha != "unknown"
        && new_git_sha != current_sha
    {
        UpdateReason::NewCommit
    } else {
        UpdateReason::NewBinary
    }
}

fn short_sha(sha: &str) -> &str {
    if sha == "unknown" {
        ""
    } else {
        sha.get(..7).unwrap_or(sha)
    }
}

fn format_build_tag(version: &str, sha: &str) -> String {
    let short = short_sha(sha);
    if short.is_empty() {
        format!("v{version}")
    } else {
        format!("v{version} ({short})")
    }
}

fn same_canonical_path(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => a == b,
    }
}

fn sanitized_relaunch_args(args: impl IntoIterator<Item = String>) -> Vec<String> {
    args.into_iter()
        .filter(|arg| arg != "--fresh" && !arg.starts_with("-psn_"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use uuid::Uuid;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "shipdeck_updater_test_{label}_{}",
                Uuid::new_v4()
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn create_fake_bundle(root: &Path, name: &str, exe_bytes: &[u8], manifest: Option<&UpdateManifest>) -> PathBuf {
        let bundle = root.join(name);
        let macos = bundle.join("Contents/MacOS");
        let resources = bundle.join("Contents/Resources");
        fs::create_dir_all(&macos).unwrap();
        fs::create_dir_all(&resources).unwrap();
        fs::write(macos.join("shipdeck"), exe_bytes).unwrap();
        if let Some(m) = manifest {
            fs::write(
                resources.join("update-manifest.toml"),
                toml::to_string_pretty(m).unwrap(),
            )
            .unwrap();
        }
        bundle
    }

    #[test]
    fn detects_app_bundle_root_from_exe_path() {
        let exe = Path::new("/Applications/ShipDeck.app/Contents/MacOS/shipdeck");
        assert_eq!(
            app_bundle_root_from_exe(exe),
            Some(PathBuf::from("/Applications/ShipDeck.app"))
        );

        let raw = Path::new("/Users/dev/shipdeck/target/release/shipdeck");
        assert_eq!(app_bundle_root_from_exe(raw), None);
    }

    #[test]
    fn detects_staged_app_bundle_with_newer_version() {
        let tmp = TempDir::new("staged_version");
        let installed_manifest = UpdateManifest {
            version: "0.1.0".to_string(),
            git_sha: "aaaa111".to_string(),
            built_at: 1000,
        };
        let installed = create_fake_bundle(
            tmp.path(),
            "Installed.app",
            b"old-binary",
            Some(&installed_manifest),
        );
        let staged = create_fake_bundle(
            tmp.path(),
            "Staged.app",
            b"new-binary-longer",
            Some(&UpdateManifest {
                version: "0.2.0".to_string(),
                git_sha: "bbbb222".to_string(),
                built_at: 2000,
            }),
        );

        let mut monitor = UpdateMonitor::with_paths(
            installed.join(BUNDLE_EXE_REL_PATH),
            Some(staged.clone()),
            installed_manifest,
            vec![],
        );

        let toast = monitor.check_now().expect("should emit toast on first detection");
        assert!(toast.contains("0.2.0"));

        let candidate = monitor.available().expect("update candidate should be set");
        assert_eq!(candidate.reason, UpdateReason::NewVersion);
        assert_eq!(candidate.button_label(), "Update v0.2.0");
        assert_eq!(
            candidate.strategy,
            UpdateStrategy::ReplaceAppBundle {
                source_bundle: staged,
                target_bundle: installed,
            }
        );

        // Subsequent checks do not re-emit the toast.
        assert!(monitor.check_now().is_none());
    }

    #[test]
    fn detects_staged_app_bundle_with_same_version_newer_commit() {
        let tmp = TempDir::new("staged_commit");
        let installed_manifest = UpdateManifest {
            version: "0.1.0".to_string(),
            git_sha: "aaaa111".to_string(),
            built_at: 1000,
        };
        let installed = create_fake_bundle(
            tmp.path(),
            "Installed.app",
            b"old-binary",
            Some(&installed_manifest),
        );
        let staged = create_fake_bundle(
            tmp.path(),
            "Staged.app",
            b"new-binary",
            Some(&UpdateManifest {
                version: "0.1.0".to_string(),
                git_sha: "cccc333".to_string(),
                built_at: 1500,
            }),
        );

        let mut monitor = UpdateMonitor::with_paths(
            installed.join(BUNDLE_EXE_REL_PATH),
            Some(staged),
            installed_manifest,
            vec![],
        );

        assert!(monitor.check_now().is_some());
        let candidate = monitor.available().unwrap();
        assert_eq!(candidate.reason, UpdateReason::NewCommit);
        assert_eq!(candidate.button_label(), "Update (cccc333)");
    }

    #[test]
    fn ignores_staged_bundle_when_same_or_older() {
        let tmp = TempDir::new("staged_older");
        let installed_manifest = UpdateManifest {
            version: "0.1.0".to_string(),
            git_sha: "aaaa111".to_string(),
            built_at: 2000,
        };
        let installed = create_fake_bundle(
            tmp.path(),
            "Installed.app",
            b"same-binary",
            Some(&installed_manifest),
        );
        let staged = create_fake_bundle(
            tmp.path(),
            "Staged.app",
            b"same-binary",
            Some(&UpdateManifest {
                version: "0.1.0".to_string(),
                git_sha: "aaaa111".to_string(),
                built_at: 2000,
            }),
        );

        let mut monitor = UpdateMonitor::with_paths(
            installed.join(BUNDLE_EXE_REL_PATH),
            Some(staged),
            installed_manifest,
            vec![],
        );

        assert!(monitor.check_now().is_none());
        assert!(monitor.available().is_none());
    }

    #[test]
    fn detects_in_place_binary_replacement_for_standalone_exe() {
        let tmp = TempDir::new("standalone_replace");
        let bin = tmp.path().join("shipdeck");
        fs::write(&bin, b"v1").unwrap();

        let mut monitor = UpdateMonitor::with_paths(
            bin.clone(),
            None,
            UpdateManifest::current_default(),
            vec!["--data-dir".into(), "/tmp/sd".into(), "--fresh".into()],
        );
        assert!(monitor.check_now().is_none());

        fs::write(&bin, b"v2-rebuilt-binary").unwrap();
        assert!(monitor.check_now().is_some());
        let candidate = monitor.available().unwrap();
        assert_eq!(candidate.reason, UpdateReason::NewBinary);
        assert_eq!(
            candidate.strategy,
            UpdateStrategy::RelaunchBinary {
                binary_path: bin,
                args: vec!["--data-dir".into(), "/tmp/sd".into()],
            }
        );
    }
}
