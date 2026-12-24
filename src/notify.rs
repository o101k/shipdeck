//! Native desktop notifications with a no-op implementation for headless tests.

use uuid::Uuid;

#[cfg(target_os = "macos")]
pub mod macos;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Destination {
    App,
    Task(Uuid),
    Report(Uuid, Uuid),
}

#[cfg(any(test, target_os = "macos"))]
impl Destination {
    // The OS persists the request identifier across process restarts.
    fn identifier(self) -> String {
        match self {
            Self::App => format!("app:{}", Uuid::new_v4()),
            Self::Task(id) => format!("task:{id}:{}", Uuid::new_v4()),
            Self::Report(id, report) => format!("report:{id}:{report}"),
        }
    }

    fn parse(value: &str) -> Option<Self> {
        let (kind, ids) = value.split_once(':')?;
        let (first, second) = ids.split_once(':').unwrap_or((ids, ""));
        let id = Uuid::parse_str(first).ok()?;
        match kind {
            "app" if ids == first => Some(Self::App),
            "task" => Uuid::parse_str(second).ok().map(|_| Self::Task(id)),
            "report" => Some(Self::Report(id, Uuid::parse_str(second).ok()?)),
            _ => None,
        }
    }
}

/// Platform abstraction for delivering transient OS desktop notifications.
pub trait DesktopNotifier: Send {
    fn notify(&self, title: &str, body: &str);
    fn notify_to(&self, title: &str, body: &str, _destination: Destination) {
        self.notify(title, body);
    }
    fn next_click(&mut self) -> Option<Destination> {
        None
    }
}

/// No-op notifier used in headless tests and unsupported platforms.
#[derive(Default)]
pub struct NoopDesktopNotifier;

impl DesktopNotifier for NoopDesktopNotifier {
    fn notify(&self, _title: &str, _body: &str) {}
}

/// Best-effort native desktop notifier that dispatches notifications off the UI thread.
#[derive(Default)]
pub struct PlatformDesktopNotifier;

impl DesktopNotifier for PlatformDesktopNotifier {
    fn notify(&self, title: &str, body: &str) {
        self.notify_to(title, body, Destination::App);
    }

    fn next_click(&mut self) -> Option<Destination> {
        #[cfg(target_os = "macos")]
        return macos::next_click();
        #[cfg(not(target_os = "macos"))]
        None
    }

    fn notify_to(&self, title: &str, body: &str, _destination: Destination) {
        #[cfg(target_os = "macos")]
        macos::post(title, body, _destination);
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let title = sanitize_single_line(title);
            let body = sanitize_single_line(body);
            let _ = std::thread::Builder::new()
                .name("shipdeck-notify".into())
                .spawn(move || {
                    let _ = std::process::Command::new("notify-send")
                        .args(["--app-name=ShipDeck", "--", &title, &body])
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .status();
                });
        }
        #[cfg(not(unix))]
        {
            let (_, _) = (title, body);
        }
    }
}

/// Creates the native desktop notifier for the current platform.
pub fn create_platform_notifier() -> Box<dyn DesktopNotifier> {
    Box::new(PlatformDesktopNotifier)
}

/// Strips control characters and collapses newlines/tabs into single spaces.
fn sanitize_single_line(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_space = false;
    for ch in input.chars() {
        match ch {
            '\n' | '\r' | '\t' => {
                if !prev_space && !out.is_empty() {
                    out.push(' ');
                    prev_space = true;
                }
            }
            c if c.is_control() => {}
            c => {
                out.push(c);
                prev_space = c == ' ';
            }
        }
    }
    out.trim().to_string()
}

pub(crate) struct ReportNotice {
    pub mission: Uuid,
    report: Uuid,
    body: String,
}

impl ReportNotice {
    pub fn new(
        mission: &crate::model::Mission,
        title: String,
        report: &crate::model::AgentReport,
    ) -> Self {
        let verdict = report.verdict.label();
        #[cfg(target_os = "macos")]
        let body = format!(
            "{verdict} · Pass {} · {} — {}",
            mission.effective_pass_number(),
            concise(&report.agent, 24),
            concise(&title, 75)
        );
        #[cfg(not(target_os = "macos"))]
        let body = format!("{title} — {verdict}");
        Self {
            mission: mission.id,
            report: report.id,
            body,
        }
    }

    pub fn send(self, notifier: &dyn DesktopNotifier) {
        notifier.notify_to(
            "Agent Report Ready",
            &self.body,
            Destination::Report(self.mission, self.report),
        );
    }
}

#[cfg(any(test, target_os = "macos"))]
fn concise(input: &str, limit: usize) -> String {
    let line = sanitize_single_line(input);
    let mut chars = line.chars();
    let mut out: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_ids_survive_relaunch() {
        let id = Uuid::new_v4();
        for target in [
            Destination::App,
            Destination::Task(id),
            Destination::Report(id, Uuid::new_v4()),
        ] {
            assert_eq!(Destination::parse(&target.identifier()), Some(target));
        }
        assert_eq!(Destination::parse(&format!("report:{id}:bad")), None);
        assert_eq!(Destination::parse("other"), None);
        assert_eq!(concise("🚀\nTask\x00", 3), "🚀 T…");
    }
}
