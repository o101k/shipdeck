//! A user-initiated download staged on the same filesystem as the running app.
#[cfg(not(target_os = "macos"))]
use std::fs;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
#[cfg(any(target_os = "linux", target_os = "macos"))]
use std::process::Command;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use aws_lc_rs::digest;
use serde::Deserialize;

use crate::release_check::Release;
use crate::updater::BinaryFingerprint;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub(crate) struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

impl Asset {
    pub fn matches(&self, tag: &str) -> bool {
        let suffix = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            "macos-arm64.zip"
        } else if cfg!(all(
            target_os = "linux",
            target_arch = "x86_64",
            target_env = "gnu"
        )) {
            "linux-x86_64.tar.gz"
        } else {
            return false;
        };
        self.name == format!("shipdeck-{tag}-{suffix}")
            && (1..=128 * 1024 * 1024).contains(&self.size)
            && self
                .digest
                .as_deref()
                .and_then(|d| d.strip_prefix("sha256:"))
                .is_some_and(|hex| hex.len() == 64 && hex.bytes().all(|c| c.is_ascii_hexdigit()))
    }

    fn download(&self, tag: &str, archive: &Path, progress: impl FnMut(u8)) -> io::Result<()> {
        let url = format!(
            "https://github.com/o101k/shipdeck/releases/download/{tag}/{}",
            self.name
        );
        let mut response = ureq::get(&url)
            .header("User-Agent", "ShipDeck")
            .config()
            .https_only(true)
            .timeout_global(Some(Duration::from_secs(300)))
            .build()
            .call()
            .map_err(|_| io::Error::other("Could not download the release from GitHub"))?;
        self.copy_verified(
            response.body_mut().as_reader(),
            File::create_new(archive)?,
            progress,
        )
    }

    fn copy_verified(
        &self,
        mut input: impl Read,
        mut output: impl Write,
        mut progress: impl FnMut(u8),
    ) -> io::Result<()> {
        let mut hash = digest::Context::new(&digest::SHA256);
        let mut buffer = [0; 64 * 1024];
        let mut total = 0;
        let mut last = 0;
        loop {
            let n = input.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            total += n as u64;
            if total > self.size {
                return Err(io::Error::other("Release exceeds its expected size"));
            }
            output.write_all(&buffer[..n])?;
            hash.update(&buffer[..n]);
            let percent = (total * 100 / self.size) as u8;
            if percent != last {
                progress(percent);
                last = percent;
            }
        }
        output.flush()?;
        let hex: String = hash
            .finish()
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if total != self.size
            || !self
                .digest
                .as_deref()
                .is_some_and(|d| d.eq_ignore_ascii_case(&format!("sha256:{hex}")))
        {
            return Err(io::Error::other("Release download failed verification"));
        }
        Ok(())
    }
}

#[derive(Clone)]
struct Target {
    path: PathBuf,
    exe: PathBuf,
    original: BinaryFingerprint,
}

impl Target {
    fn current() -> Option<Self> {
        let exe = std::env::current_exe().ok()?;
        let path = if cfg!(target_os = "macos") {
            let bundle = crate::updater::app_bundle_root_from_exe(&exe)?;
            if bundle.join(crate::updater::BUNDLE_EXE_REL_PATH) != exe
                || bundle.iter().any(|part| part == "AppTranslocation")
            {
                return None;
            }
            crate::updater::UpdateManifest::load_from_bundle(&bundle)?;
            bundle
        } else if cfg!(target_os = "linux")
            && !cfg!(debug_assertions)
            && exe.file_name()? == "shipdeck"
            && !exe.ends_with("target/release/shipdeck")
        {
            exe.clone()
        } else {
            return None;
        };
        // Staging and atomic replacement both require a writable parent.
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        {
            use rustix::fs::{Access, access};
            access(path.parent()?, Access::WRITE_OK | Access::EXEC_OK).ok()?;
        }
        Some(Self {
            path,
            original: BinaryFingerprint::of(&exe)?,
            exe,
        })
    }

    fn install(
        &self,
        tag: &str,
        asset: &Asset,
        mut notify: impl FnMut(Progress),
    ) -> io::Result<()> {
        let parent = self
            .path
            .parent()
            .ok_or_else(|| io::Error::other("Missing install directory"))?;
        let mut staging = tempfile::Builder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            staging.permissions(std::fs::Permissions::from_mode(0o700));
        }
        let stage = staging.prefix(".shipdeck-").tempdir_in(parent)?;
        let archive = stage.path().join(&asset.name);
        asset.download(tag, &archive, |percent| {
            notify(Progress::Downloading(percent))
        })?;
        notify(Progress::Installing);
        let ready = unpack(&archive, tag, stage.path())?;
        self.replace(&ready)
    }

    fn replace(&self, ready: &Path) -> io::Result<()> {
        if BinaryFingerprint::of(&self.exe) != Some(self.original) {
            return Err(io::Error::other(
                "ShipDeck changed during the download. Restart and try again.",
            ));
        }
        // A failed swap leaves the running installation intact. On macOS the
        // old bundle moves into the private staging directory for cleanup.
        #[cfg(target_os = "macos")]
        {
            use rustix::fs::{CWD, RenameFlags, renameat_with};
            renameat_with(CWD, ready, CWD, &self.path, RenameFlags::EXCHANGE)?;
            Ok(())
        }
        #[cfg(not(target_os = "macos"))]
        fs::rename(ready, &self.path)
    }
}

#[cfg(target_os = "macos")]
fn unpack(archive: &Path, tag: &str, dir: &Path) -> io::Result<PathBuf> {
    use crate::updater::{BUNDLE_EXE_REL_PATH, UpdateManifest};
    let bundle = dir.join("ShipDeck.app");
    if !Command::new("/usr/bin/ditto")
        .args(["-x", "-k"])
        .arg(archive)
        .arg(dir)
        .status()?
        .success()
        || !bundle.symlink_metadata()?.is_dir()
        || !bundle
            .join(BUNDLE_EXE_REL_PATH)
            .symlink_metadata()?
            .is_file()
        || !UpdateManifest::load_from_bundle(&bundle)
            .is_some_and(|m| m.version == tag.trim_start_matches('v'))
        || !Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict"])
            .arg(&bundle)
            .status()?
            .success()
    {
        return Err(io::Error::other("Invalid ShipDeck app bundle"));
    }
    Ok(bundle)
}

#[cfg(target_os = "linux")]
fn unpack(archive: &Path, tag: &str, dir: &Path) -> io::Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let binary = dir.join("shipdeck");
    let status = Command::new("tar")
        .arg("-xOzf")
        .arg(archive)
        .arg(format!("shipdeck-{tag}-linux-x86_64/shipdeck"))
        .stdout(File::create_new(&binary)?)
        .status()?;
    if !status.success() {
        return Err(io::Error::other(
            "Could not extract the ShipDeck executable",
        ));
    }
    let mut magic = [0; 4];
    File::open(&binary)?.read_exact(&mut magic)?;
    if &magic != b"\x7fELF" {
        return Err(io::Error::other("Invalid ShipDeck executable"));
    }
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o755))?;
    Ok(binary)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn unpack(_: &Path, _: &str, _: &Path) -> io::Result<PathBuf> {
    Err(io::Error::other("No compatible release"))
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Progress {
    Downloading(u8),
    Installing,
    Installed,
}

pub(crate) struct Installer {
    target: Option<Target>,
    events: Option<Receiver<io::Result<Progress>>>,
    pub progress: Option<Progress>,
}

impl Installer {
    pub fn new() -> Self {
        Self {
            target: Target::current(),
            events: None,
            progress: None,
        }
    }

    pub fn supports(&self, release: &Release) -> bool {
        self.target.is_some() && release.asset.is_some()
    }

    pub fn busy(&self) -> bool {
        self.events.is_some()
    }

    pub fn start(&mut self, release: &Release, ctx: &egui::Context) -> io::Result<()> {
        let (Some(target), Some(asset), None) =
            (self.target.clone(), release.asset.clone(), self.progress)
        else {
            return Ok(());
        };
        let tag = release.tag.clone();
        let (tx, rx) = mpsc::channel();
        let wake = ctx.clone();
        std::thread::Builder::new()
            .name("shipdeck-install".into())
            .spawn(move || {
                let result = target.install(&tag, &asset, |progress| {
                    let _ = tx.send(Ok(progress));
                    wake.request_repaint();
                });
                let _ = tx.send(result.map(|_| Progress::Installed));
                wake.request_repaint();
            })?;
        self.events = Some(rx);
        self.progress = Some(Progress::Downloading(0));
        ctx.request_repaint();
        Ok(())
    }

    pub fn poll(&mut self) -> Option<Result<(), String>> {
        let events = self.events.as_ref()?;
        loop {
            let event = match events.try_recv() {
                Ok(event) => event,
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    Err(io::Error::other("Update worker stopped unexpectedly"))
                }
            };
            match event {
                Ok(Progress::Installed) => {
                    self.progress = Some(Progress::Installed);
                    self.events = None;
                    return Some(Ok(()));
                }
                Ok(progress) => self.progress = Some(progress),
                Err(error) => {
                    self.progress = None;
                    self.events = None;
                    if matches!(
                        error.kind(),
                        io::ErrorKind::PermissionDenied
                            | io::ErrorKind::ReadOnlyFilesystem
                            | io::ErrorKind::NotFound
                            | io::ErrorKind::Unsupported
                    ) {
                        self.target = None;
                        return Some(Err(
                            "Can't install here. View the release on GitHub to download manually."
                                .into(),
                        ));
                    }
                    return Some(Err(error.to_string()));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset() -> Asset {
        Asset {
            name: if cfg!(target_os = "macos") {
                "shipdeck-v1.0.0-macos-arm64.zip"
            } else {
                "shipdeck-v1.0.0-linux-x86_64.tar.gz"
            }
            .into(),
            size: 3,
            digest: Some(
                "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(),
            ),
        }
    }

    #[test]
    fn only_offers_an_exact_platform_asset_with_size_and_checksum() {
        let mut asset = asset();
        assert_eq!(
            asset.matches("v1.0.0"),
            cfg!(any(
                all(target_os = "macos", target_arch = "aarch64"),
                all(
                    target_os = "linux",
                    target_arch = "x86_64",
                    target_env = "gnu"
                ),
            ))
        );
        assert!(!asset.matches("v1.0.1"));
        asset.size = 0;
        assert!(!asset.matches("v1.0.0"));
        asset.size = 3;
        asset.digest = None;
        assert!(!asset.matches("v1.0.0"));
    }

    #[test]
    fn progress_uses_real_bytes_and_rejects_incomplete_oversized_or_corrupt_data() {
        let asset = asset();
        let mut progress = Vec::new();
        let mut output = Vec::new();
        let input = (&b"a"[..]).chain(&b"bc"[..]);
        asset
            .copy_verified(input, &mut output, |p| progress.push(p))
            .unwrap();
        assert_eq!(progress, [33, 100]);
        assert_eq!(output, b"abc");
        for bytes in ["ab", "abcd", "xyz"] {
            assert!(
                asset
                    .copy_verified(bytes.as_bytes(), io::sink(), |_| {})
                    .is_err()
            );
        }
    }

    #[test]
    fn failed_install_clears_the_loader_and_allows_retry() {
        let (tx, events) = mpsc::channel();
        let mut installer = Installer {
            target: None,
            events: Some(events),
            progress: Some(Progress::Downloading(0)),
        };
        tx.send(Ok(Progress::Downloading(75))).unwrap();
        assert!(installer.poll().is_none());
        assert_eq!(installer.progress, Some(Progress::Downloading(75)));
        tx.send(Ok(Progress::Installing)).unwrap();
        assert!(installer.poll().is_none());
        assert_eq!(installer.progress, Some(Progress::Installing));
        tx.send(Err(io::Error::other("Bad archive"))).unwrap();
        assert_eq!(installer.poll(), Some(Err("Bad archive".into())));
        assert!(!installer.busy());
        assert_eq!(installer.progress, None);
    }

    #[test]
    fn losing_write_access_falls_back_to_the_release_link() {
        let (tx, events) = mpsc::channel();
        let exe = std::env::current_exe().unwrap();
        let mut installer = Installer {
            target: Some(Target {
                path: exe.clone(),
                original: BinaryFingerprint::of(&exe).unwrap(),
                exe,
            }),
            events: Some(events),
            progress: Some(Progress::Installing),
        };
        let release = Release {
            tag: "v1.0.0".into(),
            asset: Some(asset()),
        };
        assert!(installer.supports(&release));
        tx.send(Err(io::ErrorKind::PermissionDenied.into()))
            .unwrap();
        assert!(installer.poll().unwrap().is_err());
        assert!(!installer.supports(&release));
        assert_eq!(installer.progress, None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_archive_extracts_only_the_expected_release_binary() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let stage = dir.join("shipdeck-v1.0.0-linux-x86_64");
        fs::create_dir(&stage).unwrap();
        fs::write(stage.join("shipdeck"), b"\x7fELFtest").unwrap();
        fs::write(stage.join("README.md"), b"notes").unwrap();
        let archive = dir.join("package.tar.gz");
        assert!(
            Command::new("tar")
                .arg("-czf")
                .arg(&archive)
                .current_dir(dir)
                .arg(stage.file_name().unwrap())
                .status()
                .unwrap()
                .success()
        );
        let binary = unpack(&archive, "v1.0.0", dir).unwrap();
        assert_eq!(fs::read(&binary).unwrap(), b"\x7fELFtest");
        assert_ne!(
            fs::metadata(&binary).unwrap().permissions().mode() & 0o111,
            0
        );
        assert!(!dir.join("README.md").exists());
    }

    #[cfg(unix)]
    #[test]
    fn replace_is_atomic_and_does_not_overwrite_an_external_update() {
        use std::fs;
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("shipdeck");
        let ready = tmp.path().join("new");
        fs::write(&exe, b"original").unwrap();
        let mut target = Target {
            path: exe.clone(),
            original: BinaryFingerprint::of(&exe).unwrap(),
            exe: exe.clone(),
        };
        assert!(target.replace(&ready).is_err());
        assert_eq!(fs::read(&exe).unwrap(), b"original");
        fs::write(&ready, b"new").unwrap();
        fs::write(&exe, b"rebuilt externally").unwrap();
        assert!(target.replace(&ready).is_err());
        assert_eq!(fs::read(&exe).unwrap(), b"rebuilt externally");
        target.original = BinaryFingerprint::of(&exe).unwrap();
        target.replace(&ready).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"new");
    }
}
