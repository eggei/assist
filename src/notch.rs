//! The notch indicator: a black pill around the MacBook notch that shows how many PRs wait
//! for your review (left of the notch) and how many of yours are open (right of it). On a
//! display without a notch it sits at the top center of the menu bar. Clicking a side brings
//! assist forward on that list. Settings turns it off.
//!
//! gpui's pop-up window already floats above the menu bar on every Space, full-screen ones
//! included. AppKit does the rest: it drops the title bar style, so the window may cover
//! the menu bar, and finds the notch.

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

#[cfg(target_os = "macos")]
use gpui_kit::component::h_flex;
use gpui_kit::*;

use crate::app::Workspace;

/// Width of each side of the pill, next to the notch, in points.
const WING: f64 = 76.;
/// The pill's height on a display without a notch whose menu bar hides itself.
const FALLBACK_HEIGHT: f64 = 24.;

/// A rectangle in AppKit's screen coordinates: points, origin at the bottom left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    fn max_x(&self) -> f64 {
        self.x + self.w
    }

    fn max_y(&self) -> f64 {
        self.y + self.h
    }
}

/// What a screen tells about its top edge.
#[derive(Clone, Copy, Debug)]
pub struct ScreenTop {
    pub frame: Rect,
    /// The frame without the menu bar and the Dock.
    pub visible: Rect,
    /// The menu bar areas left and right of the notch. None on a screen without one.
    pub beside_notch: Option<(Rect, Rect)>,
}

/// Where the pill goes, and how wide a gap it leaves in its middle for the notch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub frame: Rect,
    pub gap: f64,
}

/// Around the notch when the screen has one, else across the menu bar at the top center.
pub fn spot(screen: &ScreenTop) -> Spot {
    let top = screen.frame.max_y();
    if let Some((left, right)) = screen.beside_notch {
        let gap = (right.x - left.max_x()).max(0.);
        let h = left.h.max(right.h);
        return Spot { frame: Rect { x: left.max_x() - WING, y: top - h, w: gap + 2. * WING, h }, gap };
    }
    let menu_bar = top - screen.visible.max_y();
    let h = if menu_bar > 0. { menu_bar } else { FALLBACK_HEIGHT };
    let mid = screen.frame.x + screen.frame.w / 2.;
    Spot { frame: Rect { x: mid - WING, y: top - h, w: 2. * WING, h }, gap: 0. }
}

/// Opens the indicator. It follows `workspace` until assist quits.
#[cfg(target_os = "macos")]
pub fn open(workspace: Entity<Workspace>, cx: &mut App) {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(0.), px(0.)),
            size(px(2. * WING as f32), px(FALLBACK_HEIGHT as f32)),
        ))),
        titlebar: None,
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    };
    if let Err(e) = cx.open_window(options, |window, cx| cx.new(|cx| Notch::new(workspace, window, cx))) {
        log::error!("opening the notch indicator: {e:#}");
    }
}

#[cfg(not(target_os = "macos"))]
pub fn open(_workspace: Entity<Workspace>, _cx: &mut App) {}

#[cfg(target_os = "macos")]
pub struct Notch {
    workspace: Entity<Workspace>,
    window: Option<objc2::rc::Retained<objc2_app_kit::NSWindow>>,
    /// Where the window was last put, and whether it shows.
    placed: Option<(Spot, bool)>,
}

#[cfg(target_os = "macos")]
impl Notch {
    /// How often the pill checks it still sits on the notch: displays come and go.
    const RECHECK: std::time::Duration = std::time::Duration::from_secs(2);

    fn new(workspace: Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&workspace, |this, _, cx| {
            this.place(cx);
            cx.notify();
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                if this.update(cx, |this, cx| this.place(cx)).is_err() {
                    break;
                }
                cx.background_executor().timer(Self::RECHECK).await;
            }
        })
        .detach();
        Self { workspace, window: mac::ns_window(window), placed: None }
    }

    /// Moves the window onto the notch and shows it, or hides it, when that changed. AppKit
    /// runs after this update, so gpui hears about the new size.
    fn place(&mut self, cx: &mut Context<Self>) {
        let Some(ns) = self.window.clone() else { return };
        let Some(screen) = mac::screen_top() else { return };
        let target = (spot(&screen), self.workspace.read(cx).cfg.show_notch);
        if self.placed == Some(target) {
            return;
        }
        if self.placed.map(|(s, _)| s.gap) != Some(target.0.gap) {
            cx.notify();
        }
        self.placed = Some(target);
        cx.defer(move |_| mac::apply(&ns, target.0.frame, target.1));
    }

    fn side(
        &self,
        id: &'static str,
        count: usize,
        label: &'static str,
        lit: Hsla,
        mode: crate::app::ListMode,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let dim = hsla(0., 0., 1., 0.5);
        h_flex()
            .id(id)
            .debug_selector(move || id.into())
            .w(px(WING as f32))
            .h_full()
            .justify_center()
            .items_center()
            .gap(px(4.))
            .cursor_pointer()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if count > 0 { lit } else { dim })
                    .child(count.to_string()),
            )
            .child(div().text_xs().text_color(dim).child(label))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.workspace.update(cx, |ws, cx| ws.set_list_mode(mode, cx));
                cx.activate(true);
            }))
    }
}

#[cfg(target_os = "macos")]
impl Render for Notch {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use crate::app::ListMode;
        let counts = self.workspace.read(cx).notch_counts();
        let gap = self.placed.map_or(0., |(s, _)| s.gap);
        let amber = hsla(40. / 360., 0.95, 0.6, 1.);
        h_flex()
            .size_full()
            .bg(black())
            .rounded_bl(px(12.))
            .rounded_br(px(12.))
            .text_color(white())
            .child(self.side("notch-review", counts.to_review, "review", amber, ListMode::Asks, cx))
            .child(div().w(px(gap as f32)).flex_none())
            .child(self.side("notch-mine", counts.mine, "mine", white(), ListMode::Mine, cx))
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use objc2::MainThreadMarker;
    use objc2::rc::Retained;
    use objc2_app_kit::{NSScreen, NSView, NSWindow, NSWindowStyleMask};
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    use super::{Rect, ScreenTop};

    fn rect(r: NSRect) -> Rect {
        Rect { x: r.origin.x, y: r.origin.y, w: r.size.width, h: r.size.height }
    }

    /// The AppKit window behind a gpui window.
    pub fn ns_window(window: &gpui_kit::Window) -> Option<Retained<NSWindow>> {
        let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw() else {
            return None;
        };
        // SAFETY: gpui's AppKit handle points at its live NSView, and we're on the main thread.
        let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
        view.window()
    }

    /// The screen with the notch, else the one with the menu bar.
    pub fn screen_top() -> Option<ScreenTop> {
        let mtm = MainThreadMarker::new()?;
        let screens = NSScreen::screens(mtm);
        let notched = screens.iter().find(|s| s.safeAreaInsets().top > 0.);
        let screen = notched.or_else(|| screens.firstObject())?;
        let beside_notch = (screen.safeAreaInsets().top > 0.)
            .then(|| (rect(screen.auxiliaryTopLeftArea()), rect(screen.auxiliaryTopRightArea())))
            .filter(|(l, r)| l.w > 0. && r.w > 0.);
        Some(ScreenTop { frame: rect(screen.frame()), visible: rect(screen.visibleFrame()), beside_notch })
    }

    /// Puts the window at `frame` and shows it, or hides it. A borderless window may cover
    /// the menu bar; one with a title bar style is pushed below it.
    pub fn apply(window: &NSWindow, frame: Rect, show: bool) {
        if !show {
            window.orderOut(None);
            return;
        }
        if window.styleMask() != NSWindowStyleMask::Borderless {
            window.setStyleMask(NSWindowStyleMask::Borderless);
            window.setHasShadow(false);
        }
        let frame = NSRect::new(NSPoint::new(frame.x, frame.y), NSSize::new(frame.w, frame.h));
        window.setFrame_display(frame, true);
        window.orderFrontRegardless();
    }
}

#[cfg(test)]
mod tests {
    use super::{FALLBACK_HEIGHT, Rect, ScreenTop, WING, spot};

    const SCREEN: Rect = Rect { x: 0., y: 0., w: 1512., h: 982. };

    #[test]
    fn the_pill_wraps_the_notch() {
        let left = Rect { x: 0., y: 950., w: 662., h: 32. };
        let right = Rect { x: 850., y: 950., w: 662., h: 32. };
        let visible = Rect { h: 950., ..SCREEN };
        let s = spot(&ScreenTop { frame: SCREEN, visible, beside_notch: Some((left, right)) });
        assert_eq!(s.gap, 188.);
        assert_eq!(s.frame, Rect { x: 662. - WING, y: 950., w: 188. + 2. * WING, h: 32. });
    }

    #[test]
    fn without_a_notch_the_pill_sits_on_the_menu_bar_at_the_top_center() {
        let screen = Rect { x: 1512., y: 0., w: 1920., h: 1080. };
        let visible = Rect { h: 1055., ..screen };
        let s = spot(&ScreenTop { frame: screen, visible, beside_notch: None });
        assert_eq!(s.gap, 0.);
        assert_eq!(s.frame, Rect { x: 1512. + 960. - WING, y: 1055., w: 2. * WING, h: 25. });

        // The menu bar hides itself: the pill keeps a usable height.
        let s = spot(&ScreenTop { frame: screen, visible: screen, beside_notch: None });
        assert_eq!(s.frame.h, FALLBACK_HEIGHT);
    }
}
