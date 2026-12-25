use std::sync::{Arc, Mutex};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationOptions, NSCellImagePosition, NSFont,
    NSFontWeightRegular, NSImage, NSMenu, NSMenuItem, NSRunningApplication, NSStatusBar,
    NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};

use super::{
    FocusMenuBar, FocusMenuBarIcon, FocusMenuBarPresentation, FocusMenuBarSnapshot,
    MenuBarCommand,
};

struct FocusMenuTargetIvars {
    commands: Arc<Mutex<Vec<MenuBarCommand>>>,
    egui_ctx: egui::Context,
}

define_class!(
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[name = "ShipDeckFocusMenuTarget"]
    #[ivars = FocusMenuTargetIvars]
    struct FocusMenuTarget;

    unsafe impl NSObjectProtocol for FocusMenuTarget {}

    impl FocusMenuTarget {
        #[unsafe(method(checkForUpdates:))]
        fn check_for_updates(&self, _sender: Option<&AnyObject>) {
            self.show_app();
            self.push_command(MenuBarCommand::CheckForUpdates);
        }

        #[unsafe(method(toggleFocus:))]
        fn toggle_focus(&self, _sender: Option<&AnyObject>) {
            self.push_command(MenuBarCommand::TogglePauseResume);
        }

        #[unsafe(method(resetFocus:))]
        fn reset_focus(&self, _sender: Option<&AnyObject>) {
            self.push_command(MenuBarCommand::Reset);
        }

        #[unsafe(method(openShipDeck:))]
        fn open_ship_deck(&self, _sender: Option<&AnyObject>) {
            self.show_app();
        }
    }
);

impl FocusMenuTarget {
    fn show_app(&self) {
        activate_shipdeck_windows(self.mtm());
        self.push_command(MenuBarCommand::ShowApp);
    }

    fn new(
        mtm: MainThreadMarker,
        commands: Arc<Mutex<Vec<MenuBarCommand>>>,
        egui_ctx: egui::Context,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(FocusMenuTargetIvars { commands, egui_ctx });
        // SAFETY: `this` has initialized ivars and calls `NSObject`'s designated initializer.
        unsafe { msg_send![super(this), init] }
    }

    fn push_command(&self, cmd: MenuBarCommand) {
        if let Ok(mut queue) = self.ivars().commands.lock() {
            queue.push(cmd);
        }
        self.ivars().egui_ctx.request_repaint();
    }
}

pub(crate) fn activate_shipdeck_windows(mtm: MainThreadMarker) {
    let app = NSApplication::sharedApplication(mtm);
    app.unhide(None);
    let _ = NSRunningApplication::currentApplication()
        .activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows);

    let windows = app.windows();
    for window in windows.iter() {
        if window.isMiniaturized() {
            window.deminiaturize(None);
        }
        // Skip internal AppKit windows such as `NSStatusBarWindow`.
        if window.canBecomeMainWindow() {
            window.makeKeyAndOrderFront(None);
        }
    }
}

fn build_menu_item(
    mtm: MainThreadMarker,
    title: &str,
    action: Option<Sel>,
    target: Option<&FocusMenuTarget>,
    enabled: bool,
) -> Retained<NSMenuItem> {
    let empty_key = NSString::from_str("");
    let ns_title = NSString::from_str(title);
    // SAFETY: Any provided `action` is a valid selector implemented by `FocusMenuTarget`.
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &ns_title,
            action,
            &empty_key,
        )
    };
    if let Some(target) = target {
        // SAFETY: The menu owner retains the target until its items are removed.
        unsafe { item.setTarget(Some(target)) };
    }
    item.setEnabled(enabled);
    item
}

// The application menu outlives individual Focus Sprint status items.
struct UpdateMenuItem {
    menu: Retained<NSMenu>,
    item: Retained<NSMenuItem>,
    _target: Retained<FocusMenuTarget>,
}

impl UpdateMenuItem {
    fn install(commands: Arc<Mutex<Vec<MenuBarCommand>>>, ctx: egui::Context) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let main = NSApplication::sharedApplication(mtm).mainMenu()?;
        if main.numberOfItems() == 0 {
            return None;
        }
        let menu = main.itemAtIndex(0)?.submenu()?;
        let about = (0..menu.numberOfItems()).find(|&i| {
            menu.itemAtIndex(i).and_then(|item| item.action())
                == Some(sel!(orderFrontStandardAboutPanel:))
        })?;
        let target = FocusMenuTarget::new(mtm, commands, ctx);
        let item = build_menu_item(
            mtm,
            "Check for Updates…",
            Some(sel!(checkForUpdates:)),
            Some(&target),
            true,
        );
        menu.insertItem_atIndex(&item, about + 1);
        Some(Self { menu, item, _target: target })
    }
}

impl Drop for UpdateMenuItem {
    fn drop(&mut self) {
        self.menu.removeItem(&self.item);
        // SAFETY: Clear the unretained target before releasing it.
        unsafe { self.item.setTarget(None) };
    }
}

struct ActiveStatusItem {
    status_item: Retained<NSStatusItem>,
    _menu: Retained<NSMenu>,
    header_item: Retained<NSMenuItem>,
    primary_item: Retained<NSMenuItem>,
    reset_item: Retained<NSMenuItem>,
    current_icon: Option<FocusMenuBarIcon>,
    has_icon: bool,
    // Keep `_target` last so menu items are released before the unretained target.
    _target: Retained<FocusMenuTarget>,
}

impl ActiveStatusItem {
    fn new(
        mtm: MainThreadMarker,
        commands: Arc<Mutex<Vec<MenuBarCommand>>>,
        egui_ctx: egui::Context,
    ) -> Self {
        let status_item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        if let Some(button) = status_item.button(mtm) {
            let font_size = NSFont::menuBarFontOfSize(0.0).pointSize();
            // SAFETY: `NSFontWeightRegular` is an immutable AppKit constant.
            let weight = unsafe { NSFontWeightRegular };
            let font = NSFont::monospacedDigitSystemFontOfSize_weight(font_size, weight);
            button.setFont(Some(&font));
            button.setImagePosition(NSCellImagePosition::ImageLeading);
        }

        let target = FocusMenuTarget::new(mtm, commands, egui_ctx);
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("Focus Sprint"));
        menu.setAutoenablesItems(false);

        let header_item = build_menu_item(mtm, "Focus Sprint", None, None, false);
        let primary_item = build_menu_item(
            mtm,
            "Pause",
            Some(sel!(toggleFocus:)),
            Some(&target),
            true,
        );
        let reset_item = build_menu_item(
            mtm,
            "Reset & Hide",
            Some(sel!(resetFocus:)),
            Some(&target),
            true,
        );
        let open_item = build_menu_item(
            mtm,
            "Open ShipDeck",
            Some(sel!(openShipDeck:)),
            Some(&target),
            true,
        );

        menu.addItem(&header_item);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        menu.addItem(&primary_item);
        menu.addItem(&reset_item);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        menu.addItem(&open_item);

        status_item.setMenu(Some(&menu));

        Self {
            status_item,
            _menu: menu,
            header_item,
            primary_item,
            reset_item,
            current_icon: None,
            has_icon: false,
            _target: target,
        }
    }

    fn apply_presentation(
        &mut self,
        mtm: MainThreadMarker,
        presentation: &FocusMenuBarPresentation,
    ) {
        if let Some(button) = self.status_item.button(mtm) {
            if self.current_icon != Some(presentation.icon) {
                let symbol_name = NSString::from_str(presentation.icon.sf_symbol_name());
                let acc_desc = NSString::from_str("ShipDeck Focus Timer");
                if let Some(img) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
                    &symbol_name,
                    Some(&acc_desc),
                ) {
                    img.setTemplate(true);
                    button.setImage(Some(&img));
                    self.has_icon = true;
                } else {
                    button.setImage(None);
                    self.has_icon = false;
                }
                self.current_icon = Some(presentation.icon);
            }

            let title = NSString::from_str(presentation.button_title(self.has_icon));
            button.setTitle(&title);
            let tooltip = NSString::from_str(&presentation.tooltip);
            button.setToolTip(Some(&tooltip));
        }

        self.header_item
            .setTitle(&NSString::from_str(&presentation.menu_header));
        self.primary_item
            .setTitle(&NSString::from_str(&presentation.primary_action_label));
        self.reset_item
            .setTitle(&NSString::from_str(&presentation.reset_action_label));
    }
}

/// Native macOS AppKit `NSStatusBar` integration for the Focus Sprint timer.
pub struct MacFocusMenuBar {
    egui_ctx: egui::Context,
    commands: Arc<Mutex<Vec<MenuBarCommand>>>,
    update_item: Option<UpdateMenuItem>,
    active: Option<ActiveStatusItem>,
    last_snapshot: Option<FocusMenuBarSnapshot>,
    app_nap_activity: Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
}

impl MacFocusMenuBar {
    pub fn new(egui_ctx: egui::Context) -> Self {
        let commands = Arc::new(Mutex::new(Vec::new()));
        Self {
            update_item: UpdateMenuItem::install(Arc::clone(&commands), egui_ctx.clone()),
            egui_ctx,
            commands,
            active: None,
            last_snapshot: None,
            app_nap_activity: None,
        }
    }

    fn set_app_nap_disabled(&mut self, disable: bool) {
        if disable {
            if self.app_nap_activity.is_none() {
                let reason = NSString::from_str("ShipDeck Focus Sprint countdown active");
                let token = NSProcessInfo::processInfo().beginActivityWithOptions_reason(
                    NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
                    &reason,
                );
                self.app_nap_activity = Some(token);
            }
        } else if let Some(activity) = self.app_nap_activity.take() {
            // SAFETY: `activity` was returned by `beginActivityWithOptions_reason`.
            unsafe { NSProcessInfo::processInfo().endActivity(&activity) };
        }
    }

    fn remove_status_item(&mut self) {
        if let Some(active) = self.active.take() {
            active.status_item.setMenu(None);
            NSStatusBar::systemStatusBar().removeStatusItem(&active.status_item);
        }
    }
}

impl FocusMenuBar for MacFocusMenuBar {
    fn sync(&mut self, snapshot: FocusMenuBarSnapshot) {
        if self.last_snapshot == Some(snapshot) {
            return;
        }
        self.last_snapshot = Some(snapshot);
        self.set_app_nap_disabled(matches!(snapshot, FocusMenuBarSnapshot::Running { .. }));

        let Some(presentation) = FocusMenuBarPresentation::from_snapshot(snapshot) else {
            self.remove_status_item();
            return;
        };

        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };

        let commands = Arc::clone(&self.commands);
        let egui_ctx = self.egui_ctx.clone();
        let active = self
            .active
            .get_or_insert_with(|| ActiveStatusItem::new(mtm, commands, egui_ctx));
        active.apply_presentation(mtm, &presentation);
    }

    fn drain_commands(&mut self) -> Vec<MenuBarCommand> {
        self.commands
            .lock()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default()
    }

    fn clear(&mut self) {
        self.update_item = None;
        self.last_snapshot = Some(FocusMenuBarSnapshot::Hidden);
        self.set_app_nap_disabled(false);
        self.remove_status_item();
    }
}

impl Drop for MacFocusMenuBar {
    fn drop(&mut self) {
        self.clear();
    }
}
