//! The main window on macOS. Closing it hides assist, as Cmd+H does, instead of quitting:
//! it keeps checking PRs and the notch stays up. The Dock icon, Cmd+Tab and the notch bring
//! it back; Cmd+Q quits. Elsewhere closing the window quits, as before.

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use gpui_kit::*;

/// Closing `main` hides assist instead of closing the window.
#[cfg(target_os = "macos")]
pub fn keep_running_when_closed(main: AnyWindowHandle, cx: &mut App) {
    let _ = main.update(cx, |_, window, cx| {
        window.on_window_should_close(cx, |_, cx| {
            cx.hide();
            false
        });
    });
}

#[cfg(not(target_os = "macos"))]
pub fn keep_running_when_closed(_main: AnyWindowHandle, _cx: &mut App) {}

/// Brings `main` in front of every other app's windows: assist unhidden, the window out of
/// the Dock if it was minimized, and focused.
#[cfg(target_os = "macos")]
pub fn bring_forward(main: AnyWindowHandle, cx: &mut App) {
    // AppKit tells gpui about the window as it raises it, so this runs after gpui's update.
    cx.spawn(async move |cx| {
        let ns = cx.update(|cx| main.update(cx, |_, window, _| crate::notch::ns_window(window)).ok().flatten());
        if let Some(ns) = ns {
            mac::raise(&ns);
        }
    })
    .detach();
}

#[cfg(not(target_os = "macos"))]
pub fn bring_forward(_main: AnyWindowHandle, _cx: &mut App) {}

#[cfg(target_os = "macos")]
mod mac {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSWindow};

    /// Unhides assist, restores the window if it's minimized and puts it in front. The
    /// notch is a panel that never activates assist, so this does it.
    pub fn raise(window: &NSWindow) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let app = NSApplication::sharedApplication(mtm);
        app.unhide(None);
        if window.isMiniaturized() {
            window.deminiaturize(None);
        }
        // `activate` is macOS 14 and later; this one works everywhere.
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
        window.makeKeyAndOrderFront(None);
        // In front even if macOS declines to activate assist.
        window.orderFrontRegardless();
    }
}
