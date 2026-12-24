//! Register before winit finishes launching. Notification callbacks may run
//! on a background queue, including before the first egui context exists.
use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, define_class, msg_send};
use objc2_foundation::{NSBundle, NSError, NSString};
use objc2_user_notifications::*;

use super::{Destination, concise};

static CLICKS: Mutex<VecDeque<Destination>> = Mutex::new(VecDeque::new());
static CONTEXT: OnceLock<egui::Context> = OnceLock::new();

define_class!(
    #[unsafe(super = NSObject)]
    #[name = "ShipDeckNotificationDelegate"]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn present(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            completion: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            completion
                .call((UNNotificationPresentationOptions::Banner
                    | UNNotificationPresentationOptions::List,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn respond(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            completion: &DynBlock<dyn Fn()>,
        ) {
            // SAFETY: this immutable framework constant is available on macOS 13+.
            if *response.actionIdentifier() == *unsafe { UNNotificationDefaultActionIdentifier }
                && let Some(target) =
                    Destination::parse(&response.notification().request().identifier().to_string())
            {
                CLICKS
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push_back(target);
                if let Some(ctx) = CONTEXT.get() {
                    ctx.request_repaint();
                }
            }
            completion.call(());
        }
    }
);

fn bundled() -> bool {
    NSBundle::mainBundle()
        .bundleIdentifier()
        .is_some_and(|id| id.to_string() == "dev.o101k.shipdeck")
}

/// Hold the returned object throughout run_native. The center's delegate is weak.
#[must_use]
pub fn install() -> Option<impl Sized> {
    // Asking for the center outside an application bundle can raise an exception.
    if !bundled() {
        return None;
    }
    // SAFETY: Delegate has no ivars and inherits NSObject's init.
    let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(), init] };
    UNUserNotificationCenter::currentNotificationCenter()
        .setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    Some(delegate)
}

pub fn attach(ctx: egui::Context) {
    let _ = CONTEXT.set(ctx);
}

pub(super) fn next_click() -> Option<Destination> {
    let target = CLICKS.lock().unwrap_or_else(|e| e.into_inner()).pop_front()?;
    if let Some(mtm) = objc2::MainThreadMarker::new() {
        crate::menu_bar::macos::activate_shipdeck_windows(mtm);
    }
    Some(target)
}

pub(super) fn post(title: &str, body: &str, destination: Destination) {
    if !bundled() {
        return;
    }
    let title = concise(title, 64);
    let body = concise(body, 150);
    let identifier = destination.identifier();
    // macOS prompts only on the first request. Recheck on each event so
    // changing permission in System Settings takes effect without restarting.
    let authorized = RcBlock::new(move |granted: Bool, error: *mut NSError| {
        if !error.is_null() {
            eprintln!("ShipDeck notification authorization failed");
            return;
        }
        if !granted.as_bool() {
            return;
        }
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(&title));
        content.setBody(&NSString::from_str(&body));
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            &NSString::from_str(&identifier),
            &content,
            None,
        );
        let submitted = RcBlock::new(|error: *mut NSError| {
            if !error.is_null() {
                eprintln!("ShipDeck notification submission failed");
            }
        });
        UNUserNotificationCenter::currentNotificationCenter()
            .addNotificationRequest_withCompletionHandler(&request, Some(&submitted));
    });
    UNUserNotificationCenter::currentNotificationCenter()
        .requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert,
            &authorized,
        );
}
