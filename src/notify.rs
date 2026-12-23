//! Native desktop notifications with a no-op implementation for headless tests.

/// Platform abstraction for delivering transient OS desktop notifications.
pub trait DesktopNotifier: Send {
    fn notify(&self, title: &str, body: &str);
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
        #[cfg(target_os = "macos")]
        {
            let script = format_macos_osascript(title, body);
            let _ = std::thread::Builder::new()
                .name("shipdeck-notify".into())
                .spawn(move || {
                    let _ = std::process::Command::new("osascript")
                        .args(["-e", &script])
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .status();
                });
        }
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

/// Escapes a sanitized single-line string for inclusion inside AppleScript double quotes.
fn escape_applescript_string(input: &str) -> String {
    let sanitized = sanitize_single_line(input);
    let mut out = String::with_capacity(sanitized.len());
    for ch in sanitized.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            c => out.push(c),
        }
    }
    out
}

/// Formats a macOS `osascript` notification command with safely escaped title and body.
pub fn format_macos_osascript(title: &str, body: &str) -> String {
    let escaped_title = escape_applescript_string(title);
    let escaped_body = escape_applescript_string(body);
    format!("display notification \"{escaped_body}\" with title \"{escaped_title}\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_macos_osascript_basic() {
        assert_eq!(
            format_macos_osascript("ShipDeck", "Report received for Auth fix"),
            "display notification \"Report received for Auth fix\" with title \"ShipDeck\""
        );
    }

    #[test]
    fn format_macos_osascript_escapes_quotes_and_backslashes() {
        assert_eq!(
            format_macos_osascript(r#"Ship"Deck\1"#, r#"Say "hello" \ C:\temp\file"#),
            r#"display notification "Say \"hello\" \\ C:\\temp\\file" with title "Ship\"Deck\\1""#
        );
    }

    #[test]
    fn format_macos_osascript_strips_newlines_and_control_chars() {
        let script = format_macos_osascript(
            "ShipDeck\x00\x07\nAlert",
            "Line 1\r\nLine 2\t\x1b[31mDone\n",
        );
        assert!(!script.contains('\n'));
        assert!(!script.contains('\r'));
        assert!(!script.contains('\t'));
        assert!(!script.chars().any(char::is_control));
        assert_eq!(
            script,
            "display notification \"Line 1 Line 2 [31mDone\" with title \"ShipDeck Alert\""
        );
    }

    #[test]
    fn noop_notifier_is_safe_in_tests() {
        let notifier = NoopDesktopNotifier;
        notifier.notify("Title", "Body");
    }
}
