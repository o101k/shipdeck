#[cfg(target_os = "macos")]
pub(crate) mod macos;

/// Current Focus Sprint state synchronized to the OS menu bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusMenuBarSnapshot {
    Hidden,
    Running {
        remaining_secs: u64,
        default_minutes: u16,
    },
    Paused {
        remaining_secs: u64,
        default_minutes: u16,
    },
    Done {
        default_minutes: u16,
    },
}

/// Icon state shown next to the Focus Sprint countdown in the menu bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusMenuBarIcon {
    Timer,
    Paused,
    Done,
}

impl FocusMenuBarIcon {
    /// SF Symbol name for macOS menu bar rendering.
    pub fn sf_symbol_name(self) -> &'static str {
        match self {
            Self::Timer => "timer",
            Self::Paused => "pause.circle",
            Self::Done => "checkmark.circle",
        }
    }
}

/// Formatted labels and icon metadata derived from a [`FocusMenuBarSnapshot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusMenuBarPresentation {
    pub icon: FocusMenuBarIcon,
    pub compact_title: String,
    pub fallback_title: String,
    pub tooltip: String,
    pub menu_header: String,
    pub primary_action_label: String,
    pub reset_action_label: String,
}

impl FocusMenuBarPresentation {
    /// Derives menu bar presentation text and icon from the timer snapshot, or `None` when hidden.
    pub fn from_snapshot(snapshot: FocusMenuBarSnapshot) -> Option<Self> {
        match snapshot {
            FocusMenuBarSnapshot::Hidden => None,
            FocusMenuBarSnapshot::Running { remaining_secs, .. } => {
                let mm_ss = format_mm_ss(remaining_secs);
                Some(Self {
                    icon: FocusMenuBarIcon::Timer,
                    compact_title: format!(" {mm_ss}"),
                    fallback_title: format!("Focus {mm_ss}"),
                    tooltip: format!("ShipDeck Focus — {mm_ss} remaining"),
                    menu_header: format!("Focus Sprint — {mm_ss} left"),
                    primary_action_label: "Pause".to_string(),
                    reset_action_label: "Reset & Hide".to_string(),
                })
            }
            FocusMenuBarSnapshot::Paused { remaining_secs, .. } => {
                let mm_ss = format_mm_ss(remaining_secs);
                Some(Self {
                    icon: FocusMenuBarIcon::Paused,
                    compact_title: format!(" {mm_ss}"),
                    fallback_title: format!("Paused {mm_ss}"),
                    tooltip: format!("ShipDeck Focus — Paused ({mm_ss})"),
                    menu_header: format!("Focus Sprint — Paused ({mm_ss})"),
                    primary_action_label: "Resume".to_string(),
                    reset_action_label: "Reset & Hide".to_string(),
                })
            }
            FocusMenuBarSnapshot::Done { default_minutes } => Some(Self {
                icon: FocusMenuBarIcon::Done,
                compact_title: " Done".to_string(),
                fallback_title: "Focus Done".to_string(),
                tooltip: "ShipDeck Focus — Sprint complete".to_string(),
                menu_header: "Focus Sprint — Complete".to_string(),
                primary_action_label: format!("Start Again ({}m)", default_minutes.max(1)),
                reset_action_label: "Dismiss".to_string(),
            }),
        }
    }

    /// Returns the compact title when an icon is displayed, or the descriptive fallback title.
    pub fn button_title(&self, has_icon: bool) -> &str {
        if has_icon {
            &self.compact_title
        } else {
            &self.fallback_title
        }
    }
}

/// Formats seconds as zero-padded `MM:SS`.
pub fn format_mm_ss(total_secs: u64) -> String {
    format!("{:02}:{:02}", total_secs / 60, total_secs % 60)
}

/// User-triggered actions originating from the native OS menu bar item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuBarCommand {
    CheckForUpdates,
    TogglePauseResume,
    Reset,
    ShowApp,
}

/// Platform abstraction for synchronizing Focus Sprint state with a native status item.
pub trait FocusMenuBar {
    /// Updates the menu bar item to reflect the latest timer snapshot.
    fn sync(&mut self, snapshot: FocusMenuBarSnapshot);

    /// Drains any pending commands triggered by user interaction with the menu bar item.
    fn drain_commands(&mut self) -> Vec<MenuBarCommand>;

    /// Removes any active menu bar item and releases associated OS resources.
    fn clear(&mut self);
}

/// No-op menu bar implementation used in headless tests and unsupported platforms.
#[derive(Default)]
pub struct NoopFocusMenuBar;

impl FocusMenuBar for NoopFocusMenuBar {
    fn sync(&mut self, _snapshot: FocusMenuBarSnapshot) {}

    fn drain_commands(&mut self) -> Vec<MenuBarCommand> {
        Vec::new()
    }

    fn clear(&mut self) {}
}

/// Creates the native menu bar controller for the current platform.
pub fn create_platform_menu_bar(egui_ctx: egui::Context) -> Box<dyn FocusMenuBar> {
    #[cfg(target_os = "macos")]
    {
        Box::new(macos::MacFocusMenuBar::new(egui_ctx))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = egui_ctx;
        Box::new(NoopFocusMenuBar)
    }
}
