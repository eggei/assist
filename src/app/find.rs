//! The find bar (Cmd+F): one at a time, over the PR in the middle or the review session chat.
//!
//! Each pane hands the texts it draws to [`Finder::text`] as it renders, in reading order, and
//! gets back the matches to highlight in them. At the end of the pane's frame
//! [`Workspace::find_frame_done`] searches again if those texts changed. The search itself is
//! in `crate::find`.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::text::TextViewState;
use gpui_kit::*;

use crate::find::{Search, Segments};

actions!(assist, [Find, FindNext, FindPrevious, CloseFind]);

/// The key context of the workspace's root, where the find bar's Escape is bound.
pub const CONTEXT: &str = "Workspace";

pub fn key_bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("cmd-f", Find, None),
        KeyBinding::new("cmd-g", FindNext, None),
        KeyBinding::new("cmd-shift-g", FindPrevious, None),
        KeyBinding::new("escape", CloseFind, Some(CONTEXT)),
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    /// The PR in the middle.
    Main,
    /// The review session chat on the right.
    Chat,
}

/// A Markdown view whose matches can be highlighted, and the highlights it was last given.
pub struct MdView {
    pub state: Entity<TextViewState>,
    /// The text it was made from (before PR numbers became links).
    pub text: String,
    /// The pane it's drawn in.
    pub pane: Pane,
    pub applied: Vec<(Range<usize>, bool)>,
}

pub struct Finder {
    pub input: Entity<InputState>,
    /// The pane the bar is open over.
    pub open: Option<Pane>,
    /// The pane last clicked in; Cmd+F opens over it unless the chat box has focus.
    pub last_pane: Pane,
    search: Search,
    segs: Segments,
    /// The current match should be scrolled into view when it is next drawn.
    reveal: bool,
    /// Markdown views by element id, kept while they are drawn.
    pub md: HashMap<SharedString, MdView>,
    pub md_used: HashSet<SharedString>,
    pub overview_scroll: ScrollHandle,
    /// The walkthrough's scroll position: find scrolls matches into view with it, and handling
    /// an item uses it to bring up the next open one.
    pub walk_scroll: ScrollHandle,
}

impl Finder {
    pub fn is_open(&self, pane: Pane) -> bool {
        self.open == Some(pane)
    }

    /// Notes a text `pane` draws under `key` and returns the matches in it, each with whether
    /// it is the current one. Nothing while the bar isn't open over `pane`.
    pub fn text(&mut self, pane: Pane, key: &str, text: &str) -> Vec<(Range<usize>, bool)> {
        if !self.is_open(pane) {
            return Vec::new();
        }
        self.segs.push(key, text);
        self.search.in_key(key)
    }

    /// The current match's range when it is in the text under `key` and waits to be
    /// scrolled into view. Taking it means the caller scrolls to it.
    pub fn take_reveal(&mut self, pane: Pane, key: &str) -> Option<Range<usize>> {
        if !self.is_open(pane) || !self.reveal {
            return None;
        }
        let hit = self.search.current().filter(|h| h.key == key)?;
        let range = hit.range.clone();
        self.reveal = false;
        Some(range)
    }

    pub fn label(&self) -> Option<String> {
        self.search.label()
    }

    pub fn has_results(&self) -> bool {
        self.search.current().is_some()
    }
}

impl super::Workspace {
    pub(super) fn new_finder(window: &mut Window, cx: &mut Context<Self>) -> (Finder, Subscription) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Find"));
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, _, cx| match ev {
            InputEvent::Change => this.find_query_changed(cx),
            InputEvent::PressEnter { shift, .. } => this.find_step(!*shift, cx),
            _ => {}
        });
        let finder = Finder {
            input,
            open: None,
            last_pane: Pane::Main,
            search: Search::default(),
            segs: Segments::default(),
            reveal: false,
            md: HashMap::new(),
            md_used: HashSet::new(),
            overview_scroll: ScrollHandle::new(),
            walk_scroll: ScrollHandle::new(),
        };
        (finder, sub)
    }

    /// Opens the find bar over the pane in use, or focuses it if it is already there. Text
    /// selected on one line becomes the query.
    pub fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input_focused = self.finder.input.read(cx).focus_handle(cx).is_focused(window);
        let pane = match self.finder.open {
            Some(open) if input_focused => open,
            _ if self.chat_input.read(cx).focus_handle(cx).is_focused(window) => Pane::Chat,
            _ => self.finder.last_pane,
        };
        // Nothing to search in the middle without a PR.
        if pane == Pane::Main && (self.selected.is_none() || self.show_prompts || self.show_settings) {
            return;
        }
        let picked = self.selected_text_for_find(window, cx);
        if self.finder.open != Some(pane) {
            self.finder.search.clear();
            self.finder.segs.clear();
            self.finder.open = Some(pane);
        }
        self.finder.input.update(cx, |s, cx| {
            if let Some(text) = picked {
                s.set_value(text, window, cx);
            }
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        self.find_query_changed(cx);
    }

    /// Selected text that fits on one line, if any.
    fn selected_text_for_find(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        let mut text = gpui_kit::base::TextSelection::selected_text(window, cx);
        if text.trim().is_empty()
            && self.tab == super::Tab::Files
            && let Some(d) = self.selected.as_ref().and_then(|k| self.diffs.get(k))
        {
            text = d.state.read(cx).selected_text(cx);
        }
        let text = text.trim();
        (!text.is_empty() && !text.contains('\n') && text.chars().count() <= 200).then(|| text.to_string())
    }

    /// Closes the find bar and clears its highlights. True if it was open.
    pub fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.finder.open.take().is_none() {
            return false;
        }
        let refocus = self.finder.input.read(cx).focus_handle(cx).is_focused(window);
        self.finder.search.clear();
        self.finder.segs.clear();
        self.finder.reveal = false;
        for v in self.finder.md.values_mut() {
            if !v.applied.is_empty() {
                v.applied.clear();
                v.state.update(cx, |s, cx| s.clear_range_highlights(cx));
            }
        }
        if refocus {
            window.focus(&self.focus, cx);
        }
        cx.notify();
        true
    }

    /// Moves to the next or previous match and scrolls to it.
    pub fn find_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.finder.open.is_some() && self.finder.search.step(forward) {
            self.finder.reveal = true;
            cx.notify();
        }
    }

    fn find_query_changed(&mut self, cx: &mut Context<Self>) {
        if self.finder.open.is_none() {
            return;
        }
        let query = self.finder.input.read(cx).value().to_string();
        let f = &mut self.finder;
        if f.search.run(&query, f.segs.list()) {
            f.reveal = true;
        }
        cx.notify();
    }

    /// Ends `pane`'s frame: searches again when the texts it drew changed, and asks for
    /// another frame to show the new matches.
    pub fn find_frame_done(&mut self, pane: Pane, window: &mut Window) {
        let f = &mut self.finder;
        if !f.is_open(pane) {
            return;
        }
        if f.segs.finish() {
            let query = f.search.query().to_string();
            if f.search.run(&query, f.segs.list()) {
                f.reveal = true;
            }
            window.request_animation_frame();
        } else {
            // Drawn without the current match (or it was scrolled to): nothing left to do.
            f.reveal = false;
        }
    }

    /// Drops `pane`'s Markdown views that weren't drawn in its frame. Each pane draws on its
    /// own (see `parts`), so the other pane's views stay.
    pub fn prune_md_views(&mut self, pane: Pane) {
        let f = &mut self.finder;
        let used = &mut f.md_used;
        f.md.retain(|k, v| v.pane != pane || used.contains(k));
        used.retain(|k| f.md.get(k).is_some_and(|v| v.pane != pane));
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::component::diff::{DiffFile, DiffState};
    use gpui_kit::{AppContext as _, Entity, Focusable as _, TestAppContext, VisualTestContext, px, size};

    use super::{Pane, key_bindings};
    use crate::app::{LoadedDiff, Tab, Workspace};
    use crate::diff;
    use crate::model::*;

    const PATCH: &str = "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -10,3 +10,4 @@\n fn a() {\n-    old();\n+    new();\n+    more_new();\n }\n";

    fn msg(role: Role, text: &str) -> ChatMsg {
        ChatMsg::new(role, text, None)
    }

    fn draw(cx: &mut VisualTestContext) {
        for _ in 0..3 {
            cx.update(|window, cx| {
                let _ = window.draw(cx);
            });
        }
    }

    fn label(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
        ws.read_with(cx, |ws, _| ws.finder.label())
    }

    fn marked(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> usize {
        ws.read_with(cx, |ws, _| ws.finder.md.values().map(|v| v.applied.len()).sum())
    }

    /// Cmd+F over the chat and over the Files tab, through the real workspace: matches are
    /// counted in plain and Markdown messages and in the diff, Enter and Cmd+G move through
    /// them, and Esc closes the bar.
    #[gpui::test]
    fn find_in_the_chat_and_the_diff(cx: &mut TestAppContext) {
        let home = std::env::temp_dir().join(format!("assist-composer-test-{}", std::process::id()));
        // SAFETY: every test that sets ASSIST_HOME sets it to this same folder.
        unsafe { std::env::set_var("ASSIST_HOME", &home) };
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.bind_keys(key_bindings());
        });
        let slot: Rc<RefCell<Option<Entity<Workspace>>>> = Rc::default();
        let s2 = slot.clone();
        let window = cx.add_window(move |window, cx| {
            window.resize(size(px(1400.), px(900.)));
            let ws = cx.new(|cx| Workspace::new(window, cx));
            *s2.borrow_mut() = Some(ws.clone());
            gpui_kit::base::Root::new(ws, window, cx)
        });
        let ws = slot.borrow().clone().unwrap();
        let cx = &mut VisualTestContext::from_window(window.into(), cx);

        let key = crate::actions::tests::info(9).key();
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                let mut rec = PrRecord::new(crate::actions::tests::info(9));
                rec.chat = vec![
                    msg(Role::User, "Is the Widget safe?"),
                    msg(Role::Assistant, "The **widget** is fine; see `widget::new`."),
                ];
                ws.prs.insert(key.clone(), rec);
                let state = cx.new(|cx| DiffState::new(DiffFile::parse(PATCH).unwrap(), cx));
                ws.diffs.insert(key.clone(), LoadedDiff { sha: "a".repeat(40), files: diff::parse(PATCH), state });
                ws.selected = Some(key.clone());
                ws.tab = Tab::Files;
                // Typing in the chat box: Cmd+F searches the chat.
                let focus = ws.chat_input.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
            })
        });
        draw(cx);

        cx.simulate_keystrokes("cmd-f");
        draw(cx);
        assert_eq!(ws.read_with(cx, |ws, _| ws.finder.open), Some(Pane::Chat));
        cx.simulate_input("widget");
        draw(cx);
        assert_eq!(label(&ws, cx).as_deref(), Some("1 of 3"));
        cx.simulate_keystrokes("enter");
        draw(cx);
        assert_eq!(label(&ws, cx).as_deref(), Some("2 of 3"));
        cx.simulate_keystrokes("shift-enter shift-enter");
        draw(cx);
        assert_eq!(label(&ws, cx).as_deref(), Some("3 of 3"), "wraps backwards");
        // The Markdown message got highlights in its rendered text.
        assert_eq!(marked(&ws, cx), 2);
        cx.simulate_input("zzz");
        draw(cx);
        assert_eq!(label(&ws, cx).as_deref(), Some("No results"));

        cx.simulate_keystrokes("escape");
        draw(cx);
        assert_eq!(ws.read_with(cx, |ws, _| ws.finder.open), None);
        assert_eq!(marked(&ws, cx), 0, "closing clears the highlights");

        // Clicked in the middle last: Cmd+F searches the diff.
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                ws.finder.last_pane = Pane::Main;
                window.focus(&ws.focus, cx);
            })
        });
        cx.simulate_keystrokes("cmd-f");
        cx.simulate_keystrokes("cmd-a");
        cx.simulate_input("NEW");
        draw(cx);
        assert_eq!(ws.read_with(cx, |ws, _| ws.finder.open), Some(Pane::Main));
        assert_eq!(label(&ws, cx).as_deref(), Some("1 of 2"));
        cx.simulate_keystrokes("cmd-g");
        draw(cx);
        assert_eq!(label(&ws, cx).as_deref(), Some("2 of 2"));
        cx.simulate_keystrokes("cmd-shift-g cmd-shift-g");
        draw(cx);
        assert_eq!(label(&ws, cx).as_deref(), Some("2 of 2"));
    }
}
