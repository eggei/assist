//! The Files tab's pinned file header. The header of the file being read stays at the top
//! of the diff; when the next file's header reaches the top, it pushes the pinned one out
//! and takes its place, as on GitHub.
//!
//! The diff component keeps its list and scroll position to itself, so each header it draws
//! reports where it landed ([`probe`]), and [`Tracker`] works out the file at the top from
//! those. A file taller than the view has no header on screen while it fills it; the tracker
//! then keeps the file it last had at the top, carried over from the frames before.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::component::diff::DiffFile;
use gpui_kit::*;

/// The header to pin: its file's index among the diff's files, and how far up the next
/// file's header pushes it (0 or less).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Pin {
    pub file: usize,
    pub offset: f32,
}

/// The file whose section spans the top edge of the view. `tops` are the headers drawn this
/// frame, as (file index, top edge relative to the view's top), in file order. None when no
/// header was drawn: the view is inside one file's lines, and which one isn't known from here.
fn top_file(tops: &[(usize, f32)]) -> Option<usize> {
    let &(first, _) = tops.first()?;
    Some(match tops.iter().rev().find(|&&(_, top)| top < 0.) {
        Some(&(file, _)) => file,
        // Every header drawn is at or below the top edge: the file before the first of them
        // fills the top. Before the first file there is nothing; its header is in place.
        None => first.saturating_sub(1),
    })
}

/// Which file's header to pin, and how far the next header pushes it up, from the headers
/// drawn this frame (see [`top_file`]). `known` is the file at the top when no header was
/// drawn. `height` is the pinned header's height. Its bottom meets the next header's top
/// border, as two headers in the diff do. None when the file's own header is in place, or
/// the next one has pushed it out.
pub(crate) fn pinned(tops: &[(usize, f32)], known: Option<usize>, height: f32) -> Option<Pin> {
    let file = top_file(tops).or(known)?;
    if tops.iter().any(|&(f, top)| f == file && top >= 0.) {
        return None;
    }
    let offset = tops.iter().find(|&&(f, _)| f > file).map_or(0., |&(_, top)| (top - BORDER - height).min(0.));
    (offset > -height).then_some(Pin { file, offset })
}

/// What the pinned header needs to remember between frames.
#[derive(Default)]
pub(crate) struct Tracker {
    /// Headers drawn so far this frame: (file index, the window y of their top edge).
    seen: Vec<(usize, f32)>,
    /// The headers drawn in the last frame, relative to the view's top.
    last: Vec<(usize, f32)>,
    /// The file at the top, as worked out in the frames so far. None when it isn't known.
    top: Option<usize>,
    /// The scrollbar is being dragged, which can jump past files between two frames.
    scrubbing: bool,
    /// What the last frame pinned.
    shown: Option<Pin>,
    /// The window x of the view's right edge, where its scrollbar is.
    right: f32,
}

/// gpui-kit's scrollbar, along the right edge of the diff.
const SCROLLBAR_WIDTH: f32 = 16.;

impl Tracker {
    /// A header was drawn with its top edge at window y `top`.
    pub fn saw(&mut self, file: usize, top: f32) {
        self.seen.push((file, top));
    }

    /// The headers seen this frame, relative to `view_top`, in file order. Clears them for
    /// the next frame.
    pub fn take_seen(&mut self, view_top: f32) -> Vec<(usize, f32)> {
        let mut tops: Vec<(usize, f32)> = self.seen.drain(..).map(|(f, top)| (f, top - view_top)).collect();
        tops.sort_by_key(|&(f, _)| f);
        tops.dedup_by_key(|&mut (f, _)| f);
        tops
    }

    /// Works out this frame's pinned header from the headers drawn in it (see [`pinned`]).
    /// `view_height` is the height of the diff's view.
    pub fn frame(&mut self, tops: Vec<(usize, f32)>, height: f32, view_height: f32) -> Option<Pin> {
        if !tops.is_empty() {
            self.top = top_file(&tops);
        } else if self.scrubbing {
            self.top = None;
        } else if let Some(&(file, _)) = self.last.iter().rev().find(|&&(_, top)| top < view_height / 2.) {
            // Every header left the view since the last frame. Scrolling moves only a little
            // each frame, so one in the top half left over the top edge, and its file is the
            // one at the top now. Ones in the bottom half went down past the bottom, which
            // leaves the top where it was.
            self.top = Some(file);
        }
        self.shown = pinned(&tops, self.top, height);
        self.last = tops;
        self.shown
    }

    /// What the last frame pinned, to draw in the next one.
    pub fn shown(&self) -> Option<Pin> {
        self.shown
    }

    /// The view moved somewhere that can't be followed from frame to frame (Page Down, End):
    /// nothing is pinned until a header is drawn again.
    pub fn lost(&mut self) {
        self.top = None;
        self.last.clear();
    }

    /// The view was scrolled to show a line of `file` at the top.
    pub fn jumped_to(&mut self, file: usize) {
        self.top = Some(file);
        self.last.clear();
    }

    /// The view was scrolled to show a line of the file at `path` at the top.
    pub fn jumped_to_path(&mut self, files: &[DiffFile], path: &str) {
        if let Some(file) = files.iter().position(|f| f.path().as_ref() == path) {
            self.jumped_to(file);
        }
    }

    /// A press at window x `x` in the diff: on the scrollbar, it starts a drag.
    pub fn pressed(&mut self, x: f32) {
        if x >= self.right - SCROLLBAR_WIDTH {
            self.scrub(true);
        }
    }

    /// A drag on the scrollbar began or ended.
    pub fn scrub(&mut self, on: bool) {
        self.scrubbing = on;
        if on {
            self.lost();
        }
    }
}

/// A file header's bar in the diff, in rems: `py_1` around the collapse button and the
/// header's content, both `size_5`. Below it is a 1px border, and every header but the first
/// has one above it too.
const BAR: f32 = 1.75;
/// From the top of the bar to its content, in rems.
const BAR_PADDING: f32 = 0.25;
/// The border below each header's bar, and above every header's but the first, in pixels.
const BORDER: f32 = 1.;

/// Reports where the header bar it is drawn in lands each frame. Put it in a `relative()`
/// box: the header's content.
pub(super) fn probe(tracker: &Rc<RefCell<Tracker>>, file: usize) -> impl IntoElement {
    let tracker = tracker.clone();
    canvas(
        move |bounds, window, _| {
            let top = bounds.origin.y - window.rem_size() * BAR_PADDING;
            tracker.borrow_mut().saw(file, f32::from(top));
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full()
}

/// Lays out over the whole diff view and draws `header`, the header pinned in the last frame,
/// at its top. The diff draws first, so by the time this places the header, every header
/// drawn this frame has reported where it is: the push follows the next header in the same
/// frame. When the file at the top changed, it draws nothing and asks for a frame that draws
/// the new one.
pub(super) struct Pinned {
    tracker: Rc<RefCell<Tracker>>,
    /// The file `header` shows, and the header: a bar like the diff's with a 1px border
    /// below. None draws nothing.
    header: Option<(usize, AnyElement)>,
}

impl Pinned {
    pub fn new(tracker: &Rc<RefCell<Tracker>>, header: Option<(usize, AnyElement)>) -> Self {
        Self { tracker: tracker.clone(), header }
    }
}

impl Element for Pinned {
    type RequestLayoutState = ();
    type PrepaintState = bool;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let children: Vec<LayoutId> = self.header.iter_mut().map(|(_, h)| h.request_layout(window, cx)).collect();
        let style = Style { size: size(relative(1.).into(), relative(1.).into()), ..Style::default() };
        (window.request_layout(style, children, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        // The pinned bar and the border below it.
        let height = f32::from(window.rem_size()) * BAR + BORDER;
        let pin = {
            let mut t = self.tracker.borrow_mut();
            t.right = f32::from(bounds.right());
            let tops = t.take_seen(f32::from(bounds.origin.y));
            t.frame(tops, height, f32::from(bounds.size.height))
        };
        let drawn = self.header.as_ref().map(|(f, _)| *f);
        if pin.map(|p| p.file) != drawn {
            window.request_animation_frame();
        }
        match (pin, self.header.as_mut()) {
            (Some(pin), Some((file, header))) if pin.file == *file => {
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    window.with_element_offset(point(px(0.), px(pin.offset)), |window| header.prepaint(window, cx));
                });
                true
            }
            _ => false,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        shown: &mut bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some((_, header)) = self.header.as_mut().filter(|_| *shown) {
            window.with_content_mask(Some(ContentMask { bounds }), |window| header.paint(window, cx));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Pin, Tracker, pinned};

    const H: f32 = 30.;

    #[test]
    fn nothing_is_pinned_at_the_top_of_the_diff() {
        assert_eq!(pinned(&[(0, 0.), (1, 400.)], None, H), None);
        // Pulled down past the top, as the bounce at the end does.
        assert_eq!(pinned(&[(0, 12.)], None, H), None);
    }

    #[test]
    fn the_header_of_the_file_at_the_top_is_pinned() {
        assert_eq!(pinned(&[(0, -1.), (1, 400.)], None, H), Some(Pin { file: 0, offset: 0. }));
        assert_eq!(pinned(&[(2, -250.), (3, 300.)], None, H), Some(Pin { file: 2, offset: 0. }));
    }

    #[test]
    fn a_file_whose_header_is_scrolled_away_is_pinned() {
        // Only the next file's header is drawn, lower down: the file before it is at the top.
        assert_eq!(pinned(&[(4, 200.)], None, H), Some(Pin { file: 3, offset: 0. }));
    }

    #[test]
    fn the_next_header_pushes_the_pinned_one_up() {
        // Its bottom meets the 1px border above the next header's bar.
        assert_eq!(pinned(&[(1, -300.), (2, 21.)], None, H), Some(Pin { file: 1, offset: -10. }));
        assert_eq!(pinned(&[(2, 2.)], None, H), Some(Pin { file: 1, offset: -29. }));
        // With the next header in place at the top, the pinned one is all the way out.
        assert_eq!(pinned(&[(2, 1.)], None, H), None);
        assert_eq!(pinned(&[(1, -300.), (2, 0.)], None, H), None);
    }

    #[test]
    fn once_the_next_header_passes_the_top_it_is_pinned() {
        assert_eq!(pinned(&[(1, -300.), (2, -1.), (3, 500.)], None, H), Some(Pin { file: 2, offset: 0. }));
    }

    #[test]
    fn collapsed_files_in_a_row_push_each_other() {
        // Collapsed files are a header each, one after another.
        assert_eq!(pinned(&[(5, -20.), (6, 16.), (7, 50.)], None, H), Some(Pin { file: 5, offset: -15. }));
    }

    #[test]
    fn inside_a_long_file_the_known_file_is_pinned() {
        assert_eq!(pinned(&[], Some(3), H), Some(Pin { file: 3, offset: 0. }));
        assert_eq!(pinned(&[], None, H), None);
        // A header on screen wins over what was known.
        assert_eq!(pinned(&[(1, 100.)], Some(3), H), Some(Pin { file: 0, offset: 0. }));
    }

    #[test]
    fn the_tracker_keeps_the_file_while_its_lines_fill_the_view() {
        let mut t = Tracker::default();
        assert_eq!(t.frame(vec![(2, -40.), (3, 300.)], H, 600.), Some(Pin { file: 2, offset: 0. }));
        // Header 3 scrolled up past the top edge, then nothing but its lines.
        assert_eq!(t.frame(vec![(3, -10.)], H, 600.), Some(Pin { file: 3, offset: 0. }));
        assert_eq!(t.frame(vec![], H, 600.), Some(Pin { file: 3, offset: 0. }));
        assert_eq!(t.frame(vec![], H, 600.), Some(Pin { file: 3, offset: 0. }));
    }

    #[test]
    fn a_header_that_leaves_over_the_top_between_frames_takes_the_top() {
        let mut t = Tracker::default();
        t.frame(vec![(2, -400.), (3, 5.)], H, 600.);
        // A fast scroll took header 3 out of the view in one frame.
        assert_eq!(t.frame(vec![], H, 600.), Some(Pin { file: 3, offset: 0. }));
    }

    #[test]
    fn a_header_that_leaves_past_the_bottom_leaves_the_top_alone() {
        let mut t = Tracker::default();
        t.frame(vec![(3, 590.)], H, 600.);
        assert_eq!(t.frame(vec![], H, 600.), Some(Pin { file: 2, offset: 0. }));
    }

    #[test]
    fn after_a_jump_nothing_is_pinned_until_a_header_shows() {
        let mut t = Tracker::default();
        t.frame(vec![(2, -40.)], H, 600.);
        t.lost();
        assert_eq!(t.frame(vec![], H, 600.), None);
        assert_eq!(t.frame(vec![(6, 300.)], H, 600.), Some(Pin { file: 5, offset: 0. }));
    }

    #[test]
    fn while_the_scrollbar_is_dragged_only_drawn_headers_count() {
        let mut t = Tracker::default();
        t.frame(vec![(2, -40.)], H, 600.);
        t.scrub(true);
        assert_eq!(t.frame(vec![(4, 100.)], H, 600.), Some(Pin { file: 3, offset: 0. }));
        assert_eq!(t.frame(vec![], H, 600.), None, "the drag may have jumped anywhere");
        t.scrub(false);
        assert_eq!(t.frame(vec![], H, 600.), None);
        assert_eq!(t.frame(vec![(9, -5.)], H, 600.), Some(Pin { file: 9, offset: 0. }));
        assert_eq!(t.frame(vec![], H, 600.), Some(Pin { file: 9, offset: 0. }));
    }

    #[test]
    fn only_a_press_on_the_scrollbar_starts_a_drag() {
        let mut t = Tracker { right: 800., ..Tracker::default() };
        t.frame(vec![(2, -40.)], H, 600.);
        t.pressed(700.);
        assert_eq!(t.frame(vec![], H, 600.), Some(Pin { file: 2, offset: 0. }), "a press in the code");
        t.pressed(795.);
        assert_eq!(t.frame(vec![], H, 600.), None);
    }

    #[test]
    fn a_jump_to_a_line_pins_its_file() {
        let mut t = Tracker::default();
        t.frame(vec![(1, 5.)], H, 600.);
        t.jumped_to(7);
        assert_eq!(t.frame(vec![], H, 600.), Some(Pin { file: 7, offset: 0. }));
    }

    #[test]
    fn seen_headers_are_made_relative_and_cleared() {
        let mut t = Tracker::default();
        t.saw(3, 140.);
        t.saw(2, 90.);
        t.saw(3, 140.);
        assert_eq!(t.take_seen(100.), vec![(2, -10.), (3, 40.)]);
        assert!(t.take_seen(100.).is_empty());
    }
}
