//! The composer: what opens under lines you pick in a diff. It turns them into a review
//! comment (kept in the PR's draft until you submit your review) or a question for the
//! review session.

use gpui_kit::component::diff::{DiffLinePosition, DiffLineRange, DiffSide, DiffState};
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::*;

use super::*;

/// Which diff the lines were picked in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComposerPlace {
    Files,
    /// A walkthrough item's snippet; holds the item's id.
    Item(String),
}

/// What was selected in a diff when a press began; see `Workspace::remember_pick`.
pub struct LinePick {
    pub state: EntityId,
    pub lines: Option<DiffLineRange>,
    pub text: String,
    /// Presses since it was noted.
    pub presses: u8,
}

/// A press on a row's +, which a drag over rows turns into a pick of every row it
/// crosses, as on GitHub.
pub struct PlusDrag {
    pub state: Entity<DiffState>,
    pub from: DiffLinePosition,
    /// The row the drag is over, once it has left `from`.
    pub to: Option<DiffLinePosition>,
}

#[derive(Clone)]
pub struct Composer {
    pub key: String,
    pub place: ComposerPlace,
    pub lines: LineRef,
    pub input: Entity<TextareaState>,
    /// The draft comment being edited, if any.
    pub editing: Option<String>,
    /// Why these lines can't take a review comment; asking the session still works.
    pub blocked: Option<String>,
    /// Your own PR: it has no Review tab, so the composer only asks.
    pub own: bool,
}

impl Composer {
    pub fn is_at(&self, key: &str, place: &ComposerPlace) -> bool {
        self.key == key && &self.place == place
    }

    /// Whether Enter adds (or updates) the review comment. Otherwise it asks the session.
    pub fn enter_adds(&self) -> bool {
        self.editing.is_some() || (self.blocked.is_none() && !self.own)
    }
}

impl Workspace {
    /// Notes what's selected in a diff, as a press starts and as one ends. A press on +
    /// clears the selection before + reports its line, and then reports only that line,
    /// so + uses what was noted. A note serves only the first press after it: by the
    /// second, the selection it describes is gone.
    pub fn remember_pick(&mut self, state: &Entity<DiffState>, released: bool, cx: &mut Context<Self>) {
        let s = state.read(cx);
        let (lines, text) = (s.selected_lines(), s.selected_text(cx));
        if lines.is_some() || !text.trim().is_empty() {
            let presses = if released { 0 } else { 1 };
            self.line_pick = Some(LinePick { state: state.entity_id(), lines, text, presses });
        } else if !released && let Some(p) = self.line_pick.as_mut().filter(|p| p.state == state.entity_id()) {
            p.presses += 1;
            if p.presses > 1 {
                self.line_pick = None;
            }
        }
    }

    /// Notes the diff row under the pointer. A pointer that leaves the rows keeps the last
    /// one, so a drag that ends past the code still knows where it ended.
    /// During a drag that began on +, it also picks every row from there to this one.
    pub fn hover_row(&mut self, state: &Entity<DiffState>, at: Option<&DiffLinePosition>, cx: &mut Context<Self>) {
        let Some(at) = at else {
            self.rows_hovered = self.rows_hovered.saturating_sub(1);
            return;
        };
        self.rows_hovered += 1;
        self.hover_row = Some((state.entity_id(), at.clone()));
        let Some(d) = self.plus_drag.as_mut().filter(|d| d.state == *state && d.from.path() == at.path()) else {
            return;
        };
        if d.to.as_ref() == Some(at) || (d.to.is_none() && d.from == *at) {
            return;
        }
        d.to = Some(at.clone());
        let rows =
            DiffLineRange::new(d.from.path().clone(), d.from.side(), d.from.line(), at.line()).with_end_side(at.side());
        state.update(cx, |s, cx| s.set_selected_lines(Some(rows), cx));
    }

    /// A press in a diff, seen before anything in it: notes the row it began on and what
    /// was selected. It may be a press on a row's +; see `diff_press_taken`.
    pub fn diff_pressed(&mut self, state: &Entity<DiffState>, y: Pixels, cx: &mut Context<Self>) {
        let id = state.entity_id();
        self.row_drag = self.hover_row.clone().filter(|(s, _)| *s == id).map(|(s, row)| (s, row, y));
        self.plus_drag = self.row_drag.as_ref().filter(|_| self.rows_hovered > 0).map(|(_, row, _)| PlusDrag {
            state: state.clone(),
            from: row.clone(),
            to: None,
        });
        self.remember_pick(state, false, cx);
    }

    /// The press reached the diff's wrapper after its rows had their turn. Within a row
    /// only + keeps a press to itself, so a press that gets here was not on +.
    pub fn diff_press_taken(&mut self) {
        self.plus_drag = None;
    }

    /// A release in a diff. The diff view's text selection keeps to the side it began on,
    /// so a drag from a deleted line into added ones (or back) selects only one line of
    /// text. Such a drag picks every row it crossed instead, as a drag over line numbers does.
    ///
    /// A drag that began on + picks the rows it crossed. Released on another row, it opens
    /// the composer on them; released back on its own +, the click that follows does.
    #[allow(clippy::too_many_arguments)]
    pub fn diff_released(
        &mut self,
        key: &str,
        place: &ComposerPlace,
        state: &Entity<DiffState>,
        y: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = state.entity_id();
        if let Some(d) = self.plus_drag.take().filter(|d| d.state == *state)
            && let Some(to) = d.to
        {
            self.row_drag = None;
            self.remember_pick(state, true, cx);
            if to != d.from {
                let pressed = DiffLineRange::new(to.path().clone(), to.side(), to.line(), to.line());
                self.open_composer(key, place.clone(), state, &pressed, window, cx);
            }
            return;
        }
        let from = self.row_drag.take().filter(|(s, ..)| *s == id);
        let to = self.hover_row.clone().filter(|(s, _)| *s == id).map(|(_, row)| row);
        if let (Some((_, from, from_y)), Some(to)) = (from, to)
            && from.side() != to.side()
            && from.path() == to.path()
            && state.read(cx).selected_lines().is_none()
            && !state.read(cx).selected_text(cx).is_empty()
        {
            let (a, b) = if y >= from_y { (from, to) } else { (to, from) };
            let rows = DiffLineRange::new(a.path().clone(), a.side(), a.line(), b.line()).with_end_side(b.side());
            state.update(cx, |s, cx| s.set_selected_lines(Some(rows), cx));
        }
        self.remember_pick(state, true, cx);
    }

    /// Opens the composer for lines picked in `state`'s diff, where + was pressed on
    /// `pressed`. The lines are the selection + belongs to: lines picked by dragging over
    /// line numbers, or every line a text selection spans.
    pub fn open_composer(
        &mut self,
        key: &str,
        place: ComposerPlace,
        state: &Entity<DiffState>,
        pressed: &DiffLineRange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pick = self.line_pick.take().filter(|p| p.state == state.entity_id());
        let (picked, text) = match pick {
            Some(p) => (p.lines, p.text),
            None => (state.read(cx).selected_lines(), state.read(cx).selected_text(cx)),
        };
        let Some(d) = self.diffs.get(key) else { return };
        let Some(lines) = picked_lines(&d.files, pressed, picked.as_ref(), &text) else { return };
        self.show_composer(key, place, lines, String::new(), None, true, window, cx);
    }

    /// Opens the composer under a file's header in Files, for a comment on the whole file.
    pub fn open_file_composer(&mut self, key: &str, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let lines = LineRef::file(path);
        self.show_composer(key, ComposerPlace::Files, lines, String::new(), None, true, window, cx);
    }

    /// Opens the composer on a draft comment so you can change what it says.
    pub fn edit_draft_comment(
        &mut self,
        key: &str,
        id: &str,
        place: ComposerPlace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(c) = self.rec(key).and_then(|r| r.draft.comments.iter().find(|c| c.id == id)).cloned() else {
            return;
        };
        self.show_composer(key, place, c.lines, c.body, Some(c.id), true, window, cx);
    }

    /// Opens the composer. What you type in it is kept with the PR until you add it, ask
    /// with it or close it, so a restart reopens it as you left it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn show_composer(
        &mut self,
        key: &str,
        place: ComposerPlace,
        lines: LineRef,
        body: String,
        editing: Option<String>,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let blocked = self.comment_blocked(key, &lines);
        let own = self.is_own_pr(key);
        let placeholder = if blocked.is_some() || own {
            "Ask the review session about these lines…"
        } else {
            "Leave a review comment, or ask the review session about these lines…"
        };
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 12)
                .submit_on_enter(true)
                .placeholder(placeholder)
                .default_value(body.clone())
        });
        if focus {
            input.update(cx, |s, cx| s.focus(window, cx));
        }
        let k = key.to_string();
        let sub = cx.subscribe_in(&input, window, move |this, input, ev: &InputEvent, window, cx| {
            if sends(ev) {
                this.composer_enter(window, cx);
            }
            if let InputEvent::Change = ev {
                let text = input.read(cx).value().to_string();
                this.note_unsent(
                    &k,
                    |u| {
                        if let Some(c) = u.composer.as_mut() {
                            c.body = text;
                        }
                    },
                    cx,
                );
            }
        });
        self.subs.push(sub);
        let unsent = UnsentComposer {
            item: match &place {
                ComposerPlace::Files => None,
                ComposerPlace::Item(id) => Some(id.clone()),
            },
            lines: lines.clone(),
            body,
            editing: editing.clone(),
        };
        self.note_unsent(key, |u| u.composer = Some(unsent), cx);
        self.composer = Some(Composer { key: key.to_string(), place, lines, input, editing, blocked, own });
        cx.notify();
    }

    /// Why a review comment can't go on these lines, if it can't.
    fn comment_blocked(&self, key: &str, lines: &LineRef) -> Option<String> {
        let rec = self.rec(key)?;
        if rec.info.source != SourceKind::Gh {
            return Some("Review comments need a GitHub PR; this is a branch.".into());
        }
        if lines.is_file() {
            return None;
        }
        let files = &self.diffs.get(key)?.files;
        if !diff::in_one_hunk(files, &lines.path, lines.modified, lines.start, lines.end) {
            return Some("GitHub takes a comment only on lines of one hunk of the diff. Pick fewer lines.".into());
        }
        None
    }

    /// Closes the composer and clears the line selection it came from.
    pub fn close_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.composer.take() else { return };
        // Closed on purpose (added, asked or ×), so there's nothing left to bring back.
        self.note_unsent(&c.key, |u| u.composer = None, cx);
        self.clear_line_selection(&c.key, cx);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn clear_line_selection(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(d) = self.diffs.get(key) {
            d.state.update(cx, |s, cx| s.set_selected_lines(None, cx));
        }
        let prefix = format!("{key}|");
        for (_, s) in self.snippets.iter().filter(|(k, _)| k.starts_with(&prefix)) {
            s.update(cx, |s, cx| s.set_selected_lines(None, cx));
        }
    }

    /// Enter in the composer does what its first button does: adds (or updates) the review
    /// comment, or asks the session when these lines can't take a comment.
    fn composer_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.composer.as_ref() else { return };
        if c.enter_adds() {
            self.composer_add_comment(window, cx);
        } else {
            self.composer_ask(window, cx);
        }
    }

    /// Puts the composer's text in the PR's draft review as a line comment.
    pub fn composer_add_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.composer.as_ref() else { return };
        if c.blocked.is_some() || (c.own && c.editing.is_none()) {
            return;
        }
        let body = c.input.read(cx).value().trim().to_string();
        if body.is_empty() {
            return;
        }
        let (key, lines, editing) = (c.key.clone(), c.lines.clone(), c.editing.clone());
        let item = match &c.place {
            ComposerPlace::Files => None,
            ComposerPlace::Item(id) => Some(id.clone()),
        };
        let Some(rec) = self.rec_mut(&key) else { return };
        match editing.and_then(|id| rec.draft.comments.iter_mut().find(|d| d.id == id)) {
            Some(d) => d.body = body,
            None => {
                let head_sha = rec.info.head_sha.clone();
                rec.draft.comments.push(DraftComment::new(lines, body, head_sha, item));
            }
        }
        rec.kept = true;
        self.save(&key);
        self.close_composer(window, cx);
        self.sync_draft(&key, true, cx);
    }

    /// Sends the composer's text to the review session as a question about its lines.
    pub fn composer_ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.composer.as_ref() else { return };
        let text = c.input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        let (key, lines) = (c.key.clone(), c.lines.clone());
        self.close_composer(window, cx);
        self.send(&key, text, Asked::Lines(lines), cx);
    }

    /// Takes the composer's text and lines to Claude Code in the terminal instead.
    pub fn composer_ask_in_claude_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.composer.as_ref() else { return };
        let text = c.input.read(cx).value().to_string();
        let (key, lines) = (c.key.clone(), c.lines.clone());
        self.close_composer(window, cx);
        self.ask_in_claude_code(&key, text, Asked::Lines(lines), cx);
    }

    pub fn remove_draft_comment(&mut self, key: &str, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rec) = self.rec_mut(key) else { return };
        rec.draft.remove(id);
        self.save(key);
        self.sync_draft(key, true, cx);
        if self.composer.as_ref().is_some_and(|c| c.editing.as_deref() == Some(id)) {
            self.close_composer(window, cx);
        }
        cx.notify();
    }
}

/// The lines + stands for: the picked range when + was pressed inside it, else the lines
/// a text selection spans around the pressed line, else the pressed line alone.
fn picked_lines(
    files: &[diff::FilePatch],
    pressed: &DiffLineRange,
    picked: Option<&DiffLineRange>,
    text: &str,
) -> Option<LineRef> {
    let path = pressed.path().to_string();
    let modified = pressed.side() == DiffSide::Modified;
    let line = pressed.start();
    let side_of = |s: DiffSide| s == DiffSide::Modified;
    let from_pick = picked.filter(|r| r.path() == pressed.path()).and_then(|r| {
        let span = diff::span_on_side(
            files,
            &path,
            (side_of(r.side()), r.start()),
            (side_of(r.end_side()), r.end()),
            modified,
        )?;
        (span.0 <= line && line <= span.1).then_some(span)
    });
    let (start, end) =
        from_pick.or_else(|| diff::selection_lines(files, &path, modified, line, text)).unwrap_or((line, line));
    let code = diff::lines_text(files, &path, modified, start, end);
    Some(LineRef { path, start, end, modified, code })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::component::diff::{DiffFile, DiffLineRange, DiffSide, DiffState};
    use gpui_kit::{AppContext as _, Entity, Focusable as _, TestAppContext, VisualTestContext};

    use crate::app::{ComposerPlace, LinePick, LoadedDiff, Tab, Workspace};
    use crate::diff;
    use crate::model::*;

    const PATCH: &str = "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -10,3 +10,4 @@\n fn a() {\n-    old();\n+    new();\n+    more();\n }\n@@ -40,1 +41,1 @@\n-x\n+y\n";

    fn draw(cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
    }

    /// Picks lines in Files, writes a comment, edits it, sees it in the Review tab and
    /// removes it, all through the real workspace (with an empty, throwaway home).
    #[gpui::test]
    fn picked_lines_become_draft_comments_you_can_change_and_remove(cx: &mut TestAppContext) {
        let home = std::env::temp_dir().join(format!("assist-composer-test-{}", std::process::id()));
        // SAFETY: the only test that touches ASSIST_HOME, set before anything reads it.
        unsafe { std::env::set_var("ASSIST_HOME", &home) };
        cx.update(gpui_kit::init);
        let slot: Rc<RefCell<Option<Entity<Workspace>>>> = Rc::default();
        let s2 = slot.clone();
        let window = cx.add_window(move |window, cx| {
            let ws = cx.new(|cx| Workspace::new(window, cx));
            *s2.borrow_mut() = Some(ws.clone());
            gpui_kit::base::Root::new(ws, window, cx)
        });
        let ws = slot.borrow().clone().unwrap();
        let cx = &mut VisualTestContext::from_window(window.into(), cx);

        let key = crate::actions::tests::info(7).key();
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                ws.prs.insert(key.clone(), PrRecord::new(crate::actions::tests::info(7)));
                let state = cx.new(|cx| DiffState::new(DiffFile::parse(PATCH).unwrap(), cx));
                ws.diffs.insert(key.clone(), LoadedDiff { sha: "a".repeat(40), files: diff::parse(PATCH), state });
                ws.selected = Some(key.clone());
                ws.tab = Tab::Files;
                // A text selection from line 11 into line 12, + pressed on line 12.
                let state = ws.diffs[&key].state.clone();
                ws.line_pick =
                    Some(LinePick { state: state.entity_id(), lines: None, text: "new();\n    mo".into(), presses: 1 });
                let range = DiffLineRange::new("src/a.rs", DiffSide::Modified, 12, 12);
                ws.open_composer(&key, ComposerPlace::Files, &state, &range, window, cx);
            })
        });
        draw(cx);
        let lines = ws.read_with(cx, |ws, _| ws.composer.as_ref().map(|c| (c.lines.clone(), c.blocked.clone())));
        let (lines, blocked) = lines.expect("the composer opens");
        assert_eq!((lines.start, lines.end, lines.modified), (11, 12, true));
        assert_eq!(lines.code, "    new();\n    more();");
        assert_eq!(blocked, None);

        // Typed into the composer, which has focus.
        cx.simulate_input("Why call both?");

        // Not added yet: it's kept with the PR, on disk, and comes back after a restart
        // (here, the composer dropped from memory and the PR drawn again).
        cx.update(|_, cx| ws.update(cx, |ws, _| ws.save_unsent()));
        let saved = std::fs::read_to_string(home.join("prs").join(format!("{key}.json"))).unwrap();
        let saved: PrRecord = serde_json::from_str(&saved).unwrap();
        let unsent = saved.unsent.composer.expect("the open composer is saved");
        assert_eq!((unsent.body.as_str(), unsent.lines.start, unsent.lines.end), ("Why call both?", 11, 12));
        cx.update(|_, cx| ws.update(cx, |ws, _| ws.composer = None));
        draw(cx);
        let back = ws.read_with(cx, |ws, cx| ws.composer.as_ref().map(|c| c.input.read(cx).value().to_string()));
        assert_eq!(back.as_deref(), Some("Why call both?"));
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                let input = ws.composer.as_ref().unwrap().input.clone();
                input.update(cx, |s, cx| s.focus(window, cx));
            })
        });

        cx.update(|window, cx| ws.update(cx, |ws, cx| ws.composer_add_comment(window, cx)));
        draw(cx);
        let (comments, open) =
            ws.read_with(cx, |ws, _| (ws.rec(&key).unwrap().draft.comments.clone(), ws.composer.is_some()));
        assert!(!open, "adding closes the composer");
        assert_eq!(ws.read_with(cx, |ws, _| ws.rec(&key).unwrap().unsent.composer.clone()), None);
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0].body, "Why call both?");
        assert_eq!((comments[0].lines.start, comments[0].lines.end), (11, 12));
        assert!(home.join("prs").join(format!("{key}.json")).exists(), "the draft is saved");

        // Edit it: same comment, new words.
        let id = comments[0].id.clone();
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                ws.edit_draft_comment(&key, &id, ComposerPlace::Files, window, cx);
                let input = ws.composer.as_ref().unwrap().input.clone();
                input.update(cx, |s, cx| s.set_value("Is `old()` still needed?", window, cx));
                ws.composer_add_comment(window, cx);
            })
        });
        let comments = ws.read_with(cx, |ws, _| ws.rec(&key).unwrap().draft.comments.clone());
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0].body, "Is `old()` still needed?");

        // The Review tab lists it; a bare request for changes is refused, a comment is not.
        cx.update(|_, cx| ws.update(cx, |ws, _| ws.tab = Tab::Review));
        draw(cx);
        let draft = ws.read_with(cx, |ws, _| ws.rec(&key).unwrap().draft.clone());
        assert!(ReviewEvent::RequestChanges.refusal(&draft, false).is_some());
        assert_eq!(ReviewEvent::Comment.refusal(&draft, false), None);

        // Lines across two hunks can be asked about but not commented on.
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                ws.tab = Tab::Files;
                let state = ws.diffs[&key].state.clone();
                let picked = DiffLineRange::new("src/a.rs", DiffSide::Modified, 12, 41);
                ws.line_pick =
                    Some(LinePick { state: state.entity_id(), lines: Some(picked), text: String::new(), presses: 1 });
                let range = DiffLineRange::new("src/a.rs", DiffSide::Modified, 41, 41);
                ws.open_composer(&key, ComposerPlace::Files, &state, &range, window, cx);
            })
        });
        draw(cx);
        assert!(ws.read_with(cx, |ws, _| ws.composer.as_ref().unwrap().blocked.is_some()));
        cx.update(|window, cx| ws.update(cx, |ws, cx| ws.close_composer(window, cx)));

        // Removing it leaves nothing to submit.
        cx.update(|window, cx| ws.update(cx, |ws, cx| ws.remove_draft_comment(&key, &id, window, cx)));
        draw(cx);
        assert!(ws.read_with(cx, |ws, _| ws.rec(&key).unwrap().draft.comments.is_empty()));
        let _ = std::fs::remove_dir_all(&home);
    }

    /// In the chat box and the composer, Shift+Enter starts a new line and Enter sends.
    #[gpui::test]
    fn enter_sends_and_shift_enter_starts_a_new_line(cx: &mut TestAppContext) {
        let home = std::env::temp_dir().join(format!("assist-composer-test-{}", std::process::id()));
        // SAFETY: every test that sets ASSIST_HOME sets it to this same folder.
        unsafe { std::env::set_var("ASSIST_HOME", &home) };
        cx.update(gpui_kit::init);
        let slot: Rc<RefCell<Option<Entity<Workspace>>>> = Rc::default();
        let s2 = slot.clone();
        let window = cx.add_window(move |window, cx| {
            let ws = cx.new(|cx| Workspace::new(window, cx));
            *s2.borrow_mut() = Some(ws.clone());
            gpui_kit::base::Root::new(ws, window, cx)
        });
        let ws = slot.borrow().clone().unwrap();
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        let key = crate::actions::tests::info(17).key();
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                ws.prs.insert(key.clone(), PrRecord::new(crate::actions::tests::info(17)));
                let state = cx.new(|cx| DiffState::new(DiffFile::parse(PATCH).unwrap(), cx));
                ws.diffs.insert(key.clone(), LoadedDiff { sha: "a".repeat(40), files: diff::parse(PATCH), state });
                ws.selected = Some(key.clone());
                ws.tab = Tab::Files;
                let focus = ws.chat_input.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
            })
        });
        draw(cx);
        cx.simulate_input("first");
        cx.simulate_keystrokes("shift-enter");
        cx.simulate_input("second");
        let typed = ws.read_with(cx, |ws, cx| ws.chat_input.read(cx).value().to_string());
        assert_eq!(typed, "first\nsecond");
        cx.simulate_keystrokes("enter");
        draw(cx);
        let (left, chat) =
            ws.read_with(cx, |ws, cx| (ws.chat_input.read(cx).value().to_string(), ws.rec(&key).unwrap().chat.len()));
        assert_eq!(left, "", "Enter sent it");
        // Not reviewed, so the session answers with a note instead of running.
        assert_eq!(chat, 1);

        // The composer: Enter adds the review comment.
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                let state = ws.diffs[&key].state.clone();
                let range = DiffLineRange::new("src/a.rs", DiffSide::Modified, 12, 12);
                ws.open_composer(&key, ComposerPlace::Files, &state, &range, window, cx);
            })
        });
        draw(cx);
        cx.simulate_input("Why?");
        cx.simulate_keystrokes("shift-enter");
        cx.simulate_input("Really.");
        cx.simulate_keystrokes("enter");
        draw(cx);
        let comments = ws.read_with(cx, |ws, _| ws.rec(&key).unwrap().draft.comments.clone());
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0].body, "Why?\nReally.");
        assert!(ws.read_with(cx, |ws, _| ws.composer.is_none()));
        cx.update(|window, cx| ws.update(cx, |ws, cx| ws.remove_draft_comment(&key, &comments[0].id, window, cx)));
    }
}

#[cfg(test)]
mod picking {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::component::diff::{DiffFile, DiffState};
    use gpui_kit::{
        AppContext as _, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px, size,
    };

    use crate::app::{LoadedDiff, Tab, Workspace};
    use crate::diff;
    use crate::model::*;

    const PATCH: &str = "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -10,3 +10,5 @@\n fn a() {\n-    old();\n+    new_call();\n+    more_work();\n+    last_step();\n }\n";

    // Where the Files view draws things in a 1400x900 window (found with gpui-base's
    // test snapshots). Unified rows, top to bottom: 10, old 11, new 11, new 12, new 13, 14.
    const NEW_NUMBERS_X: f32 = 618.;
    const OLD_NUMBERS_X: f32 = 584.;
    const PLUS_X: f32 = 648.;
    const CODE_X: f32 = 665.;
    fn row_y(row: usize) -> f32 {
        230.5 + 21. * row as f32 + 10.
    }

    struct Stage {
        ws: Entity<Workspace>,
        cx: VisualTestContext,
    }

    impl Stage {
        fn new(cx: &mut TestAppContext) -> Self {
            let home = std::env::temp_dir().join(format!("assist-composer-test-{}", std::process::id()));
            // SAFETY: every test that sets ASSIST_HOME sets it to this same folder.
            unsafe { std::env::set_var("ASSIST_HOME", &home) };
            cx.update(gpui_kit::init);
            let slot: Rc<RefCell<Option<Entity<Workspace>>>> = Rc::default();
            let s2 = slot.clone();
            let window = cx.add_window(move |window, cx| {
                window.resize(size(px(1400.), px(900.)));
                let ws = cx.new(|cx| Workspace::new(window, cx));
                *s2.borrow_mut() = Some(ws.clone());
                gpui_kit::base::Root::new(ws, window, cx)
            });
            let ws = slot.borrow().clone().unwrap();
            let mut cx = VisualTestContext::from_window(window.into(), cx);
            let key = crate::actions::tests::info(8).key();
            cx.update(|_, cx| {
                ws.update(cx, |ws, cx| {
                    ws.prs.insert(key.clone(), PrRecord::new(crate::actions::tests::info(8)));
                    let state = cx.new(|cx| DiffState::new(DiffFile::parse(PATCH).unwrap(), cx));
                    ws.diffs.insert(key.clone(), LoadedDiff { sha: "a".repeat(40), files: diff::parse(PATCH), state });
                    ws.selected = Some(key);
                    ws.tab = Tab::Files;
                })
            });
            let mut stage = Stage { ws, cx };
            stage.draw();
            stage
        }

        fn draw(&mut self) {
            for _ in 0..2 {
                self.cx.update(|w, cx| {
                    let _ = w.draw(cx);
                });
            }
        }

        fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
            let m = Modifiers::default();
            self.cx.simulate_mouse_move(point(px(from.0), px(from.1)), None, m);
            self.cx.simulate_mouse_down(point(px(from.0), px(from.1)), MouseButton::Left, m);
            for k in 1..=6 {
                let t = k as f32 / 6.;
                let at = point(px(from.0 + (to.0 - from.0) * t), px(from.1 + (to.1 - from.1) * t));
                self.cx.simulate_mouse_move(at, Some(MouseButton::Left), m);
            }
            self.cx.simulate_mouse_up(point(px(to.0), px(to.1)), MouseButton::Left, m);
            self.draw();
        }

        /// Hovers a row, presses its +, drags to another row and lets go there; returns the
        /// composer's lines.
        fn plus_drag(&mut self, from: usize, to: usize) -> Option<(usize, usize, bool)> {
            let m = Modifiers::default();
            self.cx.simulate_mouse_move(point(px(CODE_X + 60.), px(row_y(from))), None, m);
            self.draw();
            self.cx.simulate_mouse_move(point(px(PLUS_X), px(row_y(from))), None, m);
            self.draw();
            self.cx.simulate_mouse_down(point(px(PLUS_X), px(row_y(from))), MouseButton::Left, m);
            for k in 1..=6 {
                let y = row_y(from) + (row_y(to) - row_y(from)) * k as f32 / 6.;
                self.cx.simulate_mouse_move(point(px(PLUS_X), px(y)), Some(MouseButton::Left), m);
                self.draw();
            }
            self.cx.simulate_mouse_up(point(px(PLUS_X), px(row_y(to))), MouseButton::Left, m);
            self.draw();
            let ws = self.ws.clone();
            let lines = ws.read_with(&self.cx, |ws, _| {
                ws.composer.as_ref().map(|c| (c.lines.start, c.lines.end, c.lines.modified))
            });
            self.cx.update(|w, cx| ws.update(cx, |ws, cx| ws.close_composer(w, cx)));
            self.draw();
            lines
        }

        /// Hovers a row, presses its +, and returns the composer's lines.
        fn plus(&mut self, row: usize) -> Option<(usize, usize, bool)> {
            let y = row_y(row);
            self.cx.simulate_mouse_move(point(px(CODE_X + 60.), px(y)), None, Modifiers::default());
            self.draw();
            self.cx.simulate_click(point(px(PLUS_X), px(y)), Modifiers::default());
            self.draw();
            let ws = self.ws.clone();
            let lines = ws.read_with(&self.cx, |ws, _| {
                ws.composer.as_ref().map(|c| (c.lines.start, c.lines.end, c.lines.modified))
            });
            self.cx.update(|w, cx| ws.update(cx, |ws, cx| ws.close_composer(w, cx)));
            self.draw();
            lines
        }
    }

    #[gpui::test]
    fn plus_takes_every_line_dragged_over_in_the_line_numbers(cx: &mut TestAppContext) {
        let mut s = Stage::new(cx);
        // New lines 11 to 13, + at the end of the selection.
        s.drag((NEW_NUMBERS_X, row_y(2)), (NEW_NUMBERS_X, row_y(4)));
        assert_eq!(s.plus(4), Some((11, 13, true)));
        // The same, + on the first selected line.
        s.drag((NEW_NUMBERS_X, row_y(2)), (NEW_NUMBERS_X, row_y(4)));
        assert_eq!(s.plus(2), Some((11, 13, true)));
        // From the deleted line down to new line 12: new lines 11-12.
        s.drag((OLD_NUMBERS_X, row_y(1)), (NEW_NUMBERS_X, row_y(3)));
        assert_eq!(s.plus(3), Some((11, 12, true)));
        // With nothing selected, + takes its own line.
        assert_eq!(s.plus(3), Some((12, 12, true)));
    }

    #[gpui::test]
    fn plus_takes_every_line_a_text_selection_spans(cx: &mut TestAppContext) {
        let mut s = Stage::new(cx);
        s.drag((CODE_X, row_y(2)), (CODE_X + 55., row_y(4)));
        assert_eq!(s.plus(4), Some((11, 13, true)));
        // Starting on the deleted line: the added lines it reaches.
        s.drag((CODE_X, row_y(1)), (CODE_X + 55., row_y(3)));
        assert_eq!(s.plus(3), Some((11, 12, true)));
        // The same drag made upward.
        s.drag((CODE_X + 55., row_y(3)), (CODE_X, row_y(1)));
        assert_eq!(s.plus(3), Some((11, 12, true)));
        // From the context line above into the added ones.
        s.drag((CODE_X + 40., row_y(0)), (CODE_X + 55., row_y(2)));
        assert_eq!(s.plus(2), Some((10, 11, true)));
        // A click elsewhere drops the selection; + after it takes only its line.
        s.drag((CODE_X, row_y(2)), (CODE_X + 55., row_y(4)));
        s.cx.simulate_click(point(px(CODE_X + 30.), px(row_y(0))), Modifiers::default());
        s.draw();
        assert_eq!(s.plus(4), Some((13, 13, true)));
    }

    #[gpui::test]
    fn pressing_plus_and_dragging_takes_every_row_it_crosses(cx: &mut TestAppContext) {
        let mut s = Stage::new(cx);
        assert_eq!(s.plus_drag(2, 4), Some((11, 13, true)));
        // Upward.
        assert_eq!(s.plus_drag(4, 2), Some((11, 13, true)));
        // From the deleted line down to new line 12: new lines 11-12.
        assert_eq!(s.plus_drag(1, 3), Some((11, 12, true)));
        // A plain press on + still takes its own line.
        assert_eq!(s.plus(3), Some((12, 12, true)));
        // A drag over code is still a text selection, not a + drag.
        s.drag((CODE_X, row_y(2)), (CODE_X + 55., row_y(4)));
        assert_eq!(s.plus(4), Some((11, 13, true)));
    }
}
