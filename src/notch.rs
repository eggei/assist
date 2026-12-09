//! The notch indicator: a black pill around the MacBook notch that shows how many PRs wait
//! for your review (left of the notch) and how many of yours are open (right of it). On a
//! display without a notch it sits at the top center of the menu bar. A dot pulses on it while
//! assist checks for PRs. Settings turns it off.
//!
//! Hovering it opens a peek below the notch: both lists, a few PRs each, and when PRs were
//! last checked. Clicking a PR there brings assist forward with that PR in view; clicking a
//! side of the pill brings it forward on that list (see [`crate::main_window::bring_forward`]).
//!
//! gpui's pop-up window already floats above the menu bar on every Space, full-screen ones
//! included. AppKit does the rest: it drops the title bar style, so the window may cover
//! the menu bar, finds the notch, and keeps the pill up while assist is hidden.

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

#[cfg(target_os = "macos")]
use gpui_kit::component::{h_flex, v_flex};
#[cfg(target_os = "macos")]
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::Workspace;

/// Width of each side of the pill, next to the notch, in points.
const WING: f64 = 76.;
/// The pill's height on a display without a notch whose menu bar hides itself.
const FALLBACK_HEIGHT: f64 = 24.;

/// The peek's width; it's centered on the notch.
const PEEK_W: f64 = 440.;
/// Heights of the peek's parts, in points. The window is sized from them, so each part is
/// drawn exactly this tall.
const HEAD_H: f64 = 26.;
const ROW_H: f64 = 40.;
const MORE_H: f64 = 22.;
const EMPTY_H: f64 = 26.;
const FOOT_H: f64 = 28.;
const PAD_B: f64 = 6.;
/// The most PRs a section of the peek lists; the rest are counted under them.
const MAX_ROWS: usize = 5;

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

/// How tall one section of the peek is with `n` PRs in it: a header, then the PRs (or a line
/// saying there are none), and a line counting those that don't fit.
fn section_height(n: usize) -> f64 {
    let rows = if n == 0 { EMPTY_H } else { n.min(MAX_ROWS) as f64 * ROW_H };
    let more = if n > MAX_ROWS { MORE_H } else { 0. };
    HEAD_H + rows + more
}

/// The window while the peek is open: the pill on top, both sections and the footer under
/// it, centered on the notch.
pub fn peek_frame(spot: Spot, to_review: usize, mine: usize) -> Rect {
    let w = PEEK_W.max(spot.frame.w);
    let h = spot.frame.h + section_height(to_review) + section_height(mine) + FOOT_H + PAD_B;
    let mid = spot.frame.x + spot.frame.w / 2.;
    Rect { x: mid - w / 2., y: spot.frame.max_y() - h, w, h }
}

/// Opens the indicator. It follows `workspace` until assist quits; clicks bring `main` forward.
#[cfg(target_os = "macos")]
pub fn open(workspace: Entity<Workspace>, main: AnyWindowHandle, cx: &mut App) {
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
    if let Err(e) = cx.open_window(options, |window, cx| cx.new(|cx| Notch::new(workspace, main, window, cx))) {
        log::error!("opening the notch indicator: {e:#}");
    }
}

#[cfg(not(target_os = "macos"))]
pub fn open(_workspace: Entity<Workspace>, _main: AnyWindowHandle, _cx: &mut App) {}

/// The AppKit window behind a gpui window.
#[cfg(target_os = "macos")]
pub use mac::ns_window;

/// Where the window was last put.
#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Placed {
    frame: Rect,
    /// The notch's width, and the pill's height.
    gap: f64,
    pill_h: f64,
    /// The peek is open.
    open: bool,
    show: bool,
}

/// How a line of the peek is colored.
#[cfg(target_os = "macos")]
#[derive(Clone, Copy)]
enum Tone {
    Quiet,
    News,
    Good,
    Bad,
}

/// A PR as the peek lists it.
#[cfg(target_os = "macos")]
struct Row {
    key: String,
    title: String,
    /// The repo and the PR's number.
    place: String,
    /// Who wrote it and where it stands.
    note: String,
    tone: Tone,
}

#[cfg(target_os = "macos")]
impl Row {
    fn new(r: &crate::model::PrRecord, note: String, tone: Tone) -> Self {
        let repo = r.info.repo_name.rsplit('/').next().unwrap_or(&r.info.repo_name);
        Row { key: r.info.key(), title: r.info.title.clone(), place: format!("{repo} {}", r.info.label()), note, tone }
    }

    /// Someone else's PR: who wrote it and where your review stands.
    fn to_review(r: &crate::model::PrRecord) -> Self {
        use crate::model::ReviewStatus;
        let (state, tone) = if r.has_new_comments() {
            ("new comments".to_string(), Tone::News)
        } else {
            match r.status {
                ReviewStatus::Queued => ("queued".into(), Tone::Quiet),
                ReviewStatus::Reviewing => ("reviewing…".into(), Tone::Quiet),
                ReviewStatus::Failed => ("review failed".into(), Tone::Bad),
                ReviewStatus::NotReviewed => ("not reviewed".into(), Tone::Quiet),
                ReviewStatus::Reviewed => match r.open_items() {
                    0 => ("all items handled".into(), Tone::Quiet),
                    n => (format!("{n} to look at"), Tone::News),
                },
            }
        };
        Self::new(r, format!("{} · {state}", r.info.author), tone)
    }

    /// Your own PR: where it stands on GitHub, and CI.
    fn mine(r: &crate::model::PrRecord) -> Self {
        use crate::model::{Ci, OwnState};
        let state = r.own_state();
        let ci = r.info.own.as_ref().and_then(|o| o.ci);
        let mut parts: Vec<&str> = Vec::new();
        if r.info.is_draft {
            parts.push("draft");
        }
        parts.extend(state.map(OwnState::describe));
        parts.extend(ci.map(Ci::describe));
        let tone = match (state, ci) {
            (Some(OwnState::ChangesRequested), _) | (_, Some(Ci::Failing)) => Tone::Bad,
            (Some(OwnState::NewComments), _) => Tone::News,
            (Some(OwnState::Approved), _) => Tone::Good,
            _ => Tone::Quiet,
        };
        Self::new(r, parts.join(" · "), tone)
    }
}

/// What the peek shows, read from the workspace.
#[cfg(target_os = "macos")]
struct Peek {
    to_review: Vec<Row>,
    mine: Vec<Row>,
    refresh: String,
    polling: bool,
}

#[cfg(target_os = "macos")]
impl Peek {
    fn read(ws: &Workspace) -> Self {
        let prs = ws.notch_prs();
        Peek {
            to_review: prs.to_review.iter().map(|r| Row::to_review(r)).collect(),
            mine: prs.mine.iter().map(|r| Row::mine(r)).collect(),
            refresh: ws.refresh_text(),
            polling: ws.polling,
        }
    }
}

#[cfg(target_os = "macos")]
pub struct Notch {
    workspace: Entity<Workspace>,
    main: AnyWindowHandle,
    window: Option<objc2::rc::Retained<objc2_app_kit::NSWindow>>,
    placed: Option<Placed>,
    /// The pointer is over the window.
    hovered: bool,
    /// The peek is open, or opens at the next placing.
    open: bool,
}

#[cfg(target_os = "macos")]
impl Notch {
    /// How often the pill checks it still sits on the notch: displays come and go.
    const RECHECK: std::time::Duration = std::time::Duration::from_secs(2);
    /// How long the pointer rests on the pill before the peek opens, so passing over it on
    /// the way to the menu bar doesn't.
    const OPEN_DELAY: std::time::Duration = std::time::Duration::from_millis(150);
    /// How long the pointer may stray before the peek closes.
    const CLOSE_DELAY: std::time::Duration = std::time::Duration::from_millis(250);

    fn new(workspace: Entity<Workspace>, main: AnyWindowHandle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&workspace, |this, _, cx| {
            this.place(cx);
            cx.notify();
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                if this.update(cx, |this, cx| this.recheck(cx)).is_err() {
                    break;
                }
                cx.background_executor().timer(Self::RECHECK).await;
            }
        })
        .detach();
        Self { workspace, main, window: mac::ns_window(window), placed: None, hovered: false, open: false }
    }

    /// Moves the window onto the notch, sized for the peek when it's open, and shows it, or
    /// hides it, when that changed.
    fn place(&mut self, cx: &mut Context<Self>) {
        let Some(ns) = self.window.clone() else { return };
        let Some(screen) = mac::screen_top() else { return };
        let ws = self.workspace.read(cx);
        let show = ws.cfg.show_notch;
        let at = spot(&screen);
        let open = self.open && show;
        let frame = if open {
            let prs = ws.notch_prs();
            peek_frame(at, prs.to_review.len(), prs.mine.len())
        } else {
            at.frame
        };
        let target = Placed { frame, gap: at.gap, pill_h: at.frame.h, open, show };
        if self.placed == Some(target) {
            return;
        }
        self.placed = Some(target);
        cx.notify();
        // AppKit tells gpui the new size while it resizes, and gpui drops that news when it
        // comes during one of its updates (this one, or a deferred call): the window would
        // keep drawing at its old size, the pill off to the left and the peek cut off. A task
        // runs after the update.
        cx.spawn(async move |_, _| mac::apply(&ns, frame, show)).detach();
    }

    /// The pointer came or went: the peek follows after a moment.
    fn hover(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if self.hovered == hovered {
            return;
        }
        self.hovered = hovered;
        let delay = if hovered { Self::OPEN_DELAY } else { Self::CLOSE_DELAY };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |this, cx| {
                // AppKit may say the pointer left while the window grows under it.
                if this.hovered == hovered && this.open != hovered && !(this.open && this.pointer_inside()) {
                    this.open = hovered;
                    this.place(cx);
                }
            });
        })
        .detach();
    }

    /// Whether the pointer is over the window, as AppKit sees it now.
    fn pointer_inside(&self) -> bool {
        self.placed.is_some_and(|p| mac::pointer_in(p.frame))
    }

    /// Follows the displays, and closes a peek the pointer left without gpui hearing of it.
    fn recheck(&mut self, cx: &mut Context<Self>) {
        if self.open && !self.pointer_inside() {
            self.hovered = false;
            self.open = false;
        }
        self.place(cx);
    }

    /// Closes the peek and brings assist forward, after a click picked what it shows.
    fn go(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        self.place(cx);
        crate::main_window::bring_forward(self.main, cx);
    }

    fn side(
        &self,
        id: &'static str,
        count: usize,
        label: &'static str,
        mode: crate::app::ListMode,
        checking: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // Waiting reviews stand out; your own PRs don't need to.
        let lit = if mode == crate::app::ListMode::Asks { hsla(40. / 360., 0.95, 0.6, 1.) } else { white() };
        h_flex()
            .id(id)
            .debug_selector(move || id.into())
            .relative()
            .w(px(WING as f32))
            .h_full()
            .flex_none()
            .justify_center()
            .items_center()
            .gap(px(4.))
            .cursor_pointer()
            .when(checking, |d| {
                d.child(
                    div().absolute().left(px(8.)).size(px(5.)).rounded_full().bg(white()).with_animation(
                        "notch-checking",
                        Animation::new(std::time::Duration::from_millis(1200))
                            .repeat()
                            .with_easing(pulsating_between(0.25, 0.9)),
                        |d, t| d.opacity(t),
                    ),
                )
            })
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if count > 0 { lit } else { dim() })
                    .child(count.to_string()),
            )
            .child(div().text_xs().text_color(dim()).child(label))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.workspace.update(cx, |ws, cx| ws.set_list_mode(mode, cx));
                this.go(cx);
            }))
    }

    /// One list in the peek: a header, its first few PRs, and how many more there are.
    fn section(
        &self,
        title: &'static str,
        empty: &'static str,
        rows: Vec<Row>,
        mode: crate::app::ListMode,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let more = rows.len().saturating_sub(MAX_ROWS);
        let head = h_flex()
            .h(px(HEAD_H as f32))
            .px(px(10.))
            .items_end()
            .pb(px(4.))
            .gap(px(6.))
            .text_xs()
            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(hsla(0., 0., 1., 0.75)).child(title))
            .child(div().text_color(dim()).child(rows.len().to_string()));
        v_flex()
            .flex_none()
            .child(head)
            .when(rows.is_empty(), |d| {
                d.child(h_flex().h(px(EMPTY_H as f32)).px(px(10.)).text_xs().text_color(dim()).child(empty))
            })
            .children(rows.into_iter().take(MAX_ROWS).map(|row| self.row(row, cx)))
            .when(more > 0, |d| {
                d.child(
                    h_flex()
                        .id(title)
                        .h(px(MORE_H as f32))
                        .px(px(10.))
                        .text_xs()
                        .text_color(dim())
                        .cursor_pointer()
                        .hover(|s| s.text_color(white()))
                        .child(format!("{more} more in assist"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.workspace.update(cx, |ws, cx| ws.set_list_mode(mode, cx));
                            this.go(cx);
                        })),
                )
            })
            .into_any_element()
    }

    fn row(&self, row: Row, cx: &mut Context<Self>) -> AnyElement {
        let tone = match row.tone {
            Tone::Quiet => dim(),
            Tone::News => white(),
            Tone::Good => hsla(140. / 360., 0.6, 0.6, 1.),
            Tone::Bad => hsla(0., 0.85, 0.66, 1.),
        };
        let selector = format!("notch-row-{}", row.key);
        let key = row.key;
        v_flex()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector)
            .h(px(ROW_H as f32))
            .flex_none()
            .px(px(10.))
            .justify_center()
            .rounded(px(8.))
            .cursor_pointer()
            .hover(|s| s.bg(hsla(0., 0., 1., 0.1)))
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .text_color(hsla(0., 0., 1., 0.92))
                            .child(row.title),
                    )
                    .child(div().flex_none().text_xs().text_color(dim()).child(row.place)),
            )
            .child(div().truncate().text_xs().text_color(tone).child(row.note))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.workspace.update(cx, |ws, cx| ws.show_from_notch(&key, cx));
                this.go(cx);
            }))
            .into_any_element()
    }
}

/// Text that says less.
#[cfg(target_os = "macos")]
fn dim() -> Hsla {
    hsla(0., 0., 1., 0.5)
}

#[cfg(target_os = "macos")]
impl Render for Notch {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use crate::app::ListMode;
        let peek = Peek::read(self.workspace.read(cx));
        let gap = self.placed.map_or(0., |p| p.gap);
        let pill_h = self.placed.map_or(FALLBACK_HEIGHT, |p| p.pill_h);
        // Drawn for the size the window has, not the one asked of AppKit, which lands a
        // moment later: no black block while the peek shrinks back into the pill.
        let open = window.viewport_size().height > px(pill_h as f32 + 1.);
        let pill = h_flex()
            .flex_none()
            .h(px(pill_h as f32))
            .w_full()
            .justify_center()
            .child(self.side("notch-review", peek.to_review.len(), "review", ListMode::Asks, peek.polling, cx))
            .child(div().w(px(gap as f32)).flex_none())
            .child(self.side("notch-mine", peek.mine.len(), "mine", ListMode::Mine, false, cx));
        let mut root = v_flex()
            .id("notch")
            .size_full()
            .overflow_hidden()
            .bg(black())
            .rounded_bl(px(if open { 18. } else { 12. }))
            .rounded_br(px(if open { 18. } else { 12. }))
            .text_color(white())
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| this.hover(*hovered, cx)))
            .child(pill);
        if open {
            let footer = h_flex()
                .h(px(FOOT_H as f32))
                .flex_none()
                .mx(px(10.))
                .border_t_1()
                .border_color(hsla(0., 0., 1., 0.12))
                .text_xs()
                .text_color(dim())
                .debug_selector(|| "notch-refresh".into())
                .child(peek.refresh);
            let review = self.section(
                "Waiting for your review",
                "Nothing waits for your review",
                peek.to_review,
                ListMode::Asks,
                cx,
            );
            let mine = self.section("Yours", "You have no open PRs", peek.mine, ListMode::Mine, cx);
            root = root
                .child(v_flex().flex_none().px(px(6.)).pb(px(PAD_B as f32)).child(review).child(mine).child(footer));
        }
        root
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use objc2::MainThreadMarker;
    use objc2::rc::Retained;
    use objc2_app_kit::{NSEvent, NSScreen, NSView, NSWindow, NSWindowStyleMask};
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

    /// Whether the pointer is in `frame`.
    pub fn pointer_in(frame: Rect) -> bool {
        let at = NSEvent::mouseLocation();
        (frame.x..=frame.max_x()).contains(&at.x) && (frame.y..=frame.max_y()).contains(&at.y)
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
    /// the menu bar; one with a title bar style is pushed below it. The pill stays up while
    /// assist is hidden, as it is after you close its window.
    pub fn apply(window: &NSWindow, frame: Rect, show: bool) {
        if !show {
            window.orderOut(None);
            return;
        }
        if window.styleMask() != NSWindowStyleMask::Borderless {
            window.setStyleMask(NSWindowStyleMask::Borderless);
            window.setHasShadow(false);
            window.setCanHide(false);
        }
        let frame = NSRect::new(NSPoint::new(frame.x, frame.y), NSSize::new(frame.w, frame.h));
        window.setFrame_display(frame, true);
        window.orderFrontRegardless();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        EMPTY_H, FALLBACK_HEIGHT, FOOT_H, HEAD_H, MAX_ROWS, MORE_H, PAD_B, PEEK_W, ROW_H, Rect, ScreenTop, Spot, WING,
        peek_frame, spot,
    };

    const SCREEN: Rect = Rect { x: 0., y: 0., w: 1512., h: 982. };

    fn notched() -> Spot {
        let left = Rect { x: 0., y: 950., w: 662., h: 32. };
        let right = Rect { x: 850., y: 950., w: 662., h: 32. };
        let visible = Rect { h: 950., ..SCREEN };
        spot(&ScreenTop { frame: SCREEN, visible, beside_notch: Some((left, right)) })
    }

    #[test]
    fn the_pill_wraps_the_notch() {
        let s = notched();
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

    #[test]
    fn the_peek_hangs_from_the_top_centered_on_the_notch() {
        let s = notched();
        let f = peek_frame(s, 2, 0);
        assert_eq!(f.max_y(), SCREEN.max_y(), "it starts at the top of the screen");
        assert_eq!(f.x + f.w / 2., 662. + 188. / 2., "centered on the notch");
        assert_eq!(f.w, PEEK_W);
        // The pill, two PRs to review, a line saying you have none open, and the footer.
        assert_eq!(f.h, 32. + (HEAD_H + 2. * ROW_H) + (HEAD_H + EMPTY_H) + FOOT_H + PAD_B);
    }

    #[test]
    fn a_long_list_shows_its_first_prs_and_counts_the_rest() {
        let s = notched();
        let five = peek_frame(s, MAX_ROWS, 1).h;
        let many = peek_frame(s, MAX_ROWS + 7, 1).h;
        assert_eq!(many - five, MORE_H, "only a line more, however many there are");
    }
}
