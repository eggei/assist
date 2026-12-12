//! The toolbar over text highlighted in the Overview: "Ask" quotes it in the review
//! session's box, "Comment" turns it into a review comment.
//!
//! The window's text selection doesn't say where on screen it is, so the toolbar goes
//! above where the drag that made it began or ended, whichever is higher.

use gpui_kit::base::TextSelection;
use gpui_kit::component::diff::{DiffLineRange, DiffSide};
use gpui_kit::*;

use super::*;
use crate::shortcuts as keys;

/// The toolbar, for one PR's Overview.
#[derive(Clone, Debug)]
pub struct SelectionBar {
    pub key: String,
    /// The top of the drag, in window coordinates: the toolbar sits just above it.
    pub at: Point<Pixels>,
    pub text: String,
    /// Whether "Comment" is offered: only on someone else's GitHub PR, which takes reviews.
    pub can_comment: bool,
}

impl Workspace {
    /// A press in the Overview: where a drag may begin.
    pub fn overview_pressed(&mut self, at: Point<Pixels>) {
        self.overview_press = Some(at);
    }

    /// A release in the Overview: once the window has finished the selection, show the
    /// toolbar over it, or hide it when nothing is selected.
    pub fn overview_released(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let from = self.overview_press.take().unwrap_or(at);
        let top = if from.y <= at.y { from } else { at };
        cx.defer_in(window, move |this, window, cx| {
            let text = TextSelection::selected_text(window, cx);
            this.selection_bar = this
                .selected
                .clone()
                .filter(|_| this.tab == Tab::Overview && !text.trim().is_empty())
                .map(|key| SelectionBar { can_comment: this.can_comment_on(&key), key, at: top, text });
            cx.notify();
        });
    }

    fn can_comment_on(&self, key: &str) -> bool {
        self.rec(key).is_some_and(|r| r.info.source == SourceKind::Gh && !Workspace::is_mine(r))
    }

    /// The toolbar to draw, if any. It goes away with its selection, and when the Overview
    /// it belongs to isn't shown.
    pub fn selection_bar_shown(&mut self, window: &mut Window, cx: &mut App) -> Option<SelectionBar> {
        let shown = self.selection_bar.as_ref().is_some_and(|b| {
            self.selected.as_deref() == Some(b.key.as_str())
                && self.tab == Tab::Overview
                && !self.show_settings
                && !self.show_prompts
                && TextSelection::has_selection(window, cx)
        });
        if !shown {
            self.selection_bar = None;
        }
        self.selection_bar.clone()
    }

    /// The Overview scrolled: the toolbar would no longer sit over its text.
    pub fn hide_selection_bar(&mut self, cx: &mut Context<Self>) {
        if self.selection_bar.take().is_some() {
            cx.notify();
        }
    }

    /// "Ask": quotes the highlighted text in the review session's box, as the Ask the
    /// review session shortcut does.
    pub fn selection_ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = self.selection_bar.take() else { return };
        TextSelection::clear(window, cx);
        self.quote_in_chat(Some(&bar.text), window, cx);
    }

    /// "Comment": a line comment when the text is code in the diff, otherwise the review's
    /// own comment, quoting it.
    pub fn selection_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = self.selection_bar.take() else { return };
        TextSelection::clear(window, cx);
        self.comment_on_text(&bar.key, &bar.text, window, cx);
    }

    pub fn comment_on_text(&mut self, key: &str, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let lines = self.diffs.get(key).and_then(|d| {
            let (path, start, end) = diff::locate_code(&d.files, text)?;
            let code = diff::lines_text(&d.files, &path, true, start, end);
            Some(LineRef { path, start, end, modified: true, code })
        });
        if let Some(lines) = lines {
            // Pick the lines in the diff, as a drag over their numbers would, and open the
            // composer under them.
            self.jump_to(key, &lines.path, lines.start, cx);
            if let Some(d) = self.diffs.get(key) {
                let range = DiffLineRange::new(lines.path.clone(), DiffSide::Modified, lines.start, lines.end);
                d.state.update(cx, |s, cx| s.set_selected_lines(Some(range), cx));
            }
            self.show_composer(key, ComposerPlace::Files, lines, String::new(), None, true, window, cx);
            return;
        }
        self.tab = Tab::Review;
        let input = self.review_input(key, window, cx);
        let body = keys::with_quote(&input.read(cx).value(), text);
        // set_value doesn't report a change, so the draft is updated here.
        input.update(cx, |s, cx| s.set_value(body.clone(), window, cx));
        if let Some(r) = self.rec_mut(key) {
            r.draft.body = body;
            r.kept = true;
        }
        self.save(key);
        shortcuts::cursor_to_end(&input, window, cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::component::diff::{DiffFile, DiffState};
    use gpui_kit::{
        AppContext as _, Entity, Focusable as _, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px,
        size,
    };

    use crate::app::{ComposerPlace, LoadedDiff, Tab, Workspace};
    use crate::diff;
    use crate::model::{PrRecord, Review};

    const PATCH: &str = "diff --git a/src/total.rs b/src/total.rs\n--- a/src/total.rs\n+++ b/src/total.rs\n@@ -1,2 +1,3 @@\n fn total(items: &[u32]) -> u32 {\n+    let sum = items.iter().sum::<u32>();\n     sum\n";

    fn stage(cx: &mut TestAppContext) -> (Entity<Workspace>, VisualTestContext) {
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
        (ws, VisualTestContext::from_window(window.into(), cx))
    }

    fn draw(cx: &mut VisualTestContext) {
        for _ in 0..2 {
            cx.update(|window, cx| {
                let _ = window.draw(cx);
            });
        }
    }

    /// A reviewed GitHub PR that isn't yours, with its diff loaded, on the Overview. The
    /// verdict is `verdict`.
    fn open_reviewed(ws: &Entity<Workspace>, cx: &mut VisualTestContext, n: u64, verdict: &str) -> String {
        let info = crate::actions::tests::info(n);
        let key = info.key();
        cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                let mut rec = PrRecord::new(info);
                rec.review = Some(Review {
                    head_sha: "a".repeat(40),
                    title: String::new(),
                    description: String::new(),
                    author_notes: vec![],
                    walkthrough: vec![],
                    agent_summary: String::new(),
                    overall: verdict.into(),
                    assist_session_id: String::new(),
                    cost_usd: 0.,
                    created_at: chrono::Utc::now(),
                    worktree: None,
                    ..Default::default()
                });
                ws.prs.insert(key.clone(), rec);
                let state = cx.new(|cx| DiffState::new(DiffFile::parse(PATCH).unwrap(), cx));
                ws.diffs.insert(key.clone(), LoadedDiff { sha: "a".repeat(40), files: diff::parse(PATCH), state });
                ws.selected = Some(key.clone());
                ws.tab = Tab::Overview;
            })
        });
        draw(cx);
        key
    }

    /// Drags across the verdict, as a reader highlighting it would.
    fn highlight_verdict(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
        let b = cx.debug_bounds("verdict-text").expect("the verdict is drawn");
        let (from, to) = (b.origin + point(px(2.), px(8.)), point(b.right() - px(2.), b.bottom() - px(4.)));
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::default());
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        draw(cx);
        let bar = ws.read_with(cx, |ws, _| ws.selection_bar.clone()).expect("the toolbar shows");
        assert!(bar.at.y <= from.y, "the toolbar goes above the drag");
    }

    #[gpui::test]
    fn highlighting_the_overview_offers_to_ask_about_it(cx: &mut TestAppContext) {
        let (ws, mut vcx) = stage(cx);
        let cx = &mut vcx;
        open_reviewed(&ws, cx, 41, "Ready to merge once the total handles overflow.");
        highlight_verdict(&ws, cx);
        assert!(cx.debug_bounds("selection-ask").is_some());
        assert!(cx.debug_bounds("selection-comment").is_some(), "someone else's GitHub PR takes comments");

        let ask = cx.debug_bounds("selection-ask").unwrap().center();
        cx.simulate_click(ask, Modifiers::default());
        draw(cx);
        let (chat, focused, bar) = cx.update(|window, cx| {
            let ws = ws.read(cx);
            let input = ws.chat_input.read(cx);
            (input.value().to_string(), input.focus_handle(cx).is_focused(window), ws.selection_bar.is_some())
        });
        assert!(chat.starts_with("> "), "quoted: {chat:?}");
        assert!(chat.contains("total handles overflow"), "{chat:?}");
        assert!(focused, "the session box takes the keys");
        assert!(!bar, "the toolbar goes with the selection");
        assert!(cx.debug_bounds("selection-ask").is_none());
    }

    #[gpui::test]
    fn the_toolbar_goes_away_when_the_selection_does(cx: &mut TestAppContext) {
        let (ws, mut vcx) = stage(cx);
        let cx = &mut vcx;
        open_reviewed(&ws, cx, 42, "Ready to merge once the total handles overflow.");
        highlight_verdict(&ws, cx);
        // A click elsewhere clears the selection.
        let b = cx.debug_bounds("verdict-text").unwrap();
        let below = point(b.left() + px(4.), b.bottom() + px(300.));
        cx.simulate_click(below, Modifiers::default());
        draw(cx);
        assert!(ws.read_with(cx, |ws, _| ws.selection_bar.is_none()));
        assert!(cx.debug_bounds("selection-ask").is_none());
    }

    #[gpui::test]
    fn commenting_on_code_opens_a_line_comment_and_on_prose_the_review_comment(cx: &mut TestAppContext) {
        let (ws, mut vcx) = stage(cx);
        let cx = &mut vcx;
        let key = open_reviewed(&ws, cx, 43, "Fine.");
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                // Code quoted in the Overview: the line it is in the diff.
                ws.comment_on_text(&key, "let sum = items.iter().sum::<u32>();", window, cx);
                assert!(ws.tab == Tab::Files);
                let c = ws.composer.as_ref().expect("the composer opens");
                assert_eq!(c.place, ComposerPlace::Files);
                assert_eq!((c.lines.path.as_str(), c.lines.start, c.lines.end), ("src/total.rs", 2, 2));
                ws.close_composer(window, cx);

                // Prose: a quote in the review's own comment, with the cursor after it.
                ws.tab = Tab::Overview;
                ws.comment_on_text(&key, "handles overflow", window, cx);
                assert!(ws.tab == Tab::Review);
                let input = ws.review_inputs[&key].clone();
                assert_eq!(input.read(cx).value(), "> handles overflow\n\n");
                assert!(input.read(cx).focus_handle(cx).is_focused(window));
                assert_eq!(ws.rec(&key).unwrap().draft.body, "> handles overflow\n\n");
            })
        });
    }
}
