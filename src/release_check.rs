//! Check release metadata only. Downloading requires an explicit user action.
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, SystemTime};

use semver::Version;
use serde::Deserialize;

use crate::release_install::Asset;
use crate::updater::{CURRENT_GIT_SHA, CURRENT_VERSION};

const LATEST: &str = "https://api.github.com/repos/o101k/shipdeck/releases/latest";
const INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Release {
    pub tag: String,
    pub asset: Option<Asset>,
}

type CheckResult = Result<Option<Release>, &'static str>;

fn parse_release(bytes: &[u8], current: &str, base: &str, sha: &str) -> CheckResult {
    #[derive(Deserialize)]
    struct Response {
        tag_name: String,
        draft: bool,
        prerelease: bool,
        target_commitish: Option<String>,
        #[serde(default)]
        assets: Vec<Asset>,
    }

    let release: Response = serde_json::from_slice(bytes).map_err(|_| "Invalid GitHub response")?;
    let tag = release.tag_name;
    let version = Version::parse(tag.strip_prefix('v').unwrap_or(&tag))
        .map_err(|_| "Unrecognized release version")?;
    if release.draft || release.prerelease || !version.pre.is_empty() {
        return Err("No stable release found");
    }
    let installed = Version::parse(current).map_err(|_| "Unrecognized app version")?;
    // A shallow checkout can lack tags even when built at the release commit.
    if release
        .target_commitish
        .as_deref()
        .is_some_and(|target| sha.len() >= 7 && target.len() == 40 && target.starts_with(sha))
    {
        return Ok(None);
    }
    let included = base.strip_prefix('v').and_then(|s| Version::parse(s).ok());
    let newer = version.cmp_precedence(&installed).is_gt()
        && included.is_none_or(|v| version.cmp_precedence(&v).is_gt());
    Ok(newer.then(|| Release {
        asset: release.assets.into_iter().find(|asset| asset.matches(&tag)),
        tag,
    }))
}

fn fetch_release() -> CheckResult {
    let mut response = ureq::get(LATEST)
        .header(
            "User-Agent",
            concat!("ShipDeck/", env!("CARGO_PKG_VERSION")),
        )
        .header("Accept", "application/vnd.github+json")
        .config()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .call()
        .map_err(|err| match err {
            ureq::Error::StatusCode(403 | 429) => "GitHub refused the request. Try again later.",
            ureq::Error::StatusCode(404) => "No public release found",
            _ => "Could not reach GitHub",
        })?;
    let bytes = response
        .body_mut()
        .with_config()
        .limit(1024 * 1024)
        .read_to_vec()
        .map_err(|_| "Could not read the GitHub response")?;
    parse_release(
        &bytes,
        CURRENT_VERSION,
        env!("SHIPDECK_RELEASE_BASE"),
        CURRENT_GIT_SHA,
    )
}

#[derive(Default)]
pub(crate) struct ReleaseChecker {
    next_check: Option<SystemTime>,
    pending: Option<Receiver<CheckResult>>,
    manual: bool,
    available: Option<Release>,
}

impl ReleaseChecker {
    pub fn available(&self) -> Option<&Release> {
        self.available.as_ref()
    }

    pub fn request(&mut self, ctx: &egui::Context) {
        // A manual request can join a background check already in progress.
        self.manual = true;
        ctx.request_repaint();
    }

    pub fn checking_manually(&self) -> bool {
        self.manual
    }

    pub fn tick(&mut self, ctx: &egui::Context) -> Option<Result<String, String>> {
        self.tick_with(ctx, SystemTime::now(), fetch_release)
    }

    fn tick_with(
        &mut self,
        ctx: &egui::Context,
        now: SystemTime,
        fetch: fn() -> CheckResult,
    ) -> Option<Result<String, String>> {
        // Count time asleep and limit the delay if the wall clock moved backwards.
        let next = self.next_check.get_or_insert(now);
        *next = (*next).min(now + INTERVAL);
        if self.pending.is_none() && (self.manual || now >= *next) {
            *next = now + INTERVAL;
            ctx.request_repaint_after(INTERVAL);
            return self.start(ctx, fetch);
        }
        // egui consumes repaint requests on every frame, including the worker's wake.
        let delay = next.duration_since(now).unwrap_or_default();
        if let Some(rx) = &self.pending {
            let result = match rx.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => {
                    // The worker will wake us. Avoid spinning if we woke up overdue.
                    ctx.request_repaint_after(delay.max(Duration::from_secs(1)));
                    return None;
                }
                Err(TryRecvError::Disconnected) => Err("The update check stopped unexpectedly"),
            };
            self.pending = None;
            ctx.request_repaint_after(delay);
            return self.finish(result);
        }
        ctx.request_repaint_after(delay);
        None
    }

    fn start(
        &mut self,
        ctx: &egui::Context,
        fetch: fn() -> CheckResult,
    ) -> Option<Result<String, String>> {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        let worker = std::thread::Builder::new()
            .name("github-release".into())
            .spawn(move || {
                let _ = tx.send(fetch());
                ctx.request_repaint();
            });
        if worker.is_err() {
            return self.finish(Err("Could not start the update check"));
        }
        self.pending = Some(rx);
        None
    }

    fn finish(&mut self, result: CheckResult) -> Option<Result<String, String>> {
        let manual = std::mem::take(&mut self.manual);
        match result {
            Ok(latest) => {
                let changed = self.available != latest;
                self.available = latest;
                match self.available() {
                    Some(release) if manual || changed => Some(Ok(format!(
                        "ShipDeck {} is available on GitHub",
                        release.tag
                    ))),
                    None if manual => Some(Ok("ShipDeck is up to date".into())),
                    _ => None,
                }
            }
            Err(reason) => manual.then(|| Err(format!("Update check failed: {reason}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_stable_tags_by_semver_precedence() {
        let bytes = br#"{"tag_name":"v0.3.10","draft":false,"prerelease":false}"#;
        assert_eq!(
            parse_release(bytes, "0.3.9", "", "unknown")
                .unwrap()
                .unwrap()
                .tag,
            "v0.3.10"
        );
        for current in ["0.3.10", "0.3.10+build.1", "0.4.0"] {
            assert_eq!(parse_release(bytes, current, "v0.1.0", "unknown"), Ok(None));
        }
        assert!(
            parse_release(bytes, "0.3.10-rc.1", "", "")
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn source_builds_ignore_releases_they_already_include() {
        let bytes = br#"{"tag_name":"v0.3.15","draft":false,"prerelease":false,
            "target_commitish":"d5a29a388f6087b3238b04984bab94cbedd01f63"}"#;
        assert_eq!(
            parse_release(bytes, "0.1.0", "v0.3.15", "abcdef0"),
            Ok(None)
        );
        assert_eq!(parse_release(bytes, "0.1.0", "", "d5a29a3"), Ok(None));
        assert_eq!(
            parse_release(bytes, "0.1.0", "v0.3.14", "abcdef0")
                .unwrap()
                .unwrap()
                .tag,
            "v0.3.15"
        );
    }

    #[test]
    fn invalid_or_unpublished_releases_are_not_updates() {
        for response in [
            r#"{"message":"Not Found"}"#,
            r#"{"tag_name":"v1.0.0","draft":true,"prerelease":false}"#,
            r#"{"tag_name":"v1.0.0","draft":false,"prerelease":true}"#,
            r#"{"tag_name":"v1.0.0-beta","draft":false,"prerelease":false}"#,
            r#"{"tag_name":"../bad","draft":false,"prerelease":false}"#,
        ] {
            assert!(parse_release(response.as_bytes(), "0.1.0", "", "").is_err());
        }
    }

    #[test]
    fn scheduled_checks_join_manual_requests_and_respect_interval() {
        let ctx = egui::Context::default();
        let now = SystemTime::UNIX_EPOCH + INTERVAL;
        let mut checker = ReleaseChecker::default();
        let current = || Ok(None);
        assert!(checker.tick_with(&ctx, now, current).is_none());
        assert_eq!(checker.next_check, Some(now + INTERVAL));
        // Replace the pending result with a controlled channel to avoid timing assumptions.
        let (tx, rx) = mpsc::channel();
        checker.pending = Some(rx);
        checker.request(&ctx);
        assert!(checker.tick_with(&ctx, now, current).is_none());
        tx.send(Ok(None)).unwrap();
        assert!(
            checker
                .tick_with(&ctx, now, current)
                .unwrap()
                .unwrap()
                .contains("up to date")
        );
        assert!(!checker.checking_manually());
        checker.tick_with(&ctx, now + INTERVAL - Duration::from_secs(1), current);
        assert!(checker.pending.is_none());
        checker.tick_with(&ctx, now + INTERVAL, current);
        assert!(checker.pending.is_some());
    }

    #[test]
    fn rearm_after_completion_and_idle_frames_then_check_after_sleep() {
        let ctx = egui::Context::default();
        let (wake_tx, wakes) = mpsc::channel();
        ctx.set_repaint_observer(move |info| {
            let _ = wake_tx.send(info.delay);
        });
        let now = SystemTime::UNIX_EPOCH + INTERVAL;
        let (tx, rx) = mpsc::channel();
        let mut checker = ReleaseChecker {
            next_check: Some(now + INTERVAL),
            pending: Some(rx),
            ..Default::default()
        };
        tx.send(Ok(None)).unwrap();
        for seconds in [1, 120] {
            let elapsed = Duration::from_secs(seconds);
            checker.tick_with(&ctx, now + elapsed, || Ok(None));
            assert_eq!(wakes.try_recv().unwrap(), INTERVAL - elapsed);
            assert!(checker.pending.is_none());
        }
        checker.tick_with(&ctx, now - Duration::from_secs(60), || Ok(None));
        assert_eq!(wakes.try_recv().unwrap(), INTERVAL);
        checker.tick_with(&ctx, now + INTERVAL * 2, || Ok(None));
        assert!(checker.pending.is_some());
    }

    #[test]
    fn automatic_checks_are_quiet_unless_a_new_version_appears() {
        let mut checker = ReleaseChecker::default();
        let latest = Ok(Some(Release {
            tag: "v1.0.0".into(),
            asset: None,
        }));
        assert!(checker.finish(Ok(None)).is_none());
        assert!(checker.finish(latest.clone()).unwrap().is_ok());
        assert!(checker.finish(latest.clone()).is_none());
        assert!(checker.finish(Err("offline")).is_none());
        checker.request(&egui::Context::default());
        assert!(checker.finish(Err("offline")).unwrap().is_err());
        assert_eq!(checker.available().unwrap().tag, "v1.0.0");
        checker.request(&egui::Context::default());
        assert!(checker.finish(latest).unwrap().is_ok());
        checker.finish(Ok(None));
        assert_eq!(checker.available(), None);
    }
}
