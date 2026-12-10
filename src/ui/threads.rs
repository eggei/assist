//! The comment threads in the Overview's Conversation. A review comment on code shows the
//! file, the lines and the code above its text, as GitHub does, with its replies under it.
//! A resolved thread is folded to one line.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{Diff, DiffHunkSeparator};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::avatars::AVATAR;
use super::theme::*;
use crate::app::{ComposerPlace, FIX_EFFORT, ReplyBox, Workspace};
use crate::model::*;
use crate::source::{PrComment, Thread};

/// A name for a comment's elements: its GitHub id, or its place in the list without one.
fn tag(cm: &PrComment, ix: usize) -> String {
    if cm.id.is_empty() { format!("n{ix}") } else { cm.id.clone() }
}

impl Workspace {
    /// One thread: its first comment with the code it's on, then the replies, indented.
    /// `ix` is its place in the list.
    pub(super) fn render_thread(
        &mut self,
        p: &Pal,
        rec: &PrRecord,
        t: &Thread,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = rec.info.key();
        let root = tag(&t.root, ix);
        let folded = t.resolved && !self.thread_unfolded(&key, &t.root.id);
        if folded {
            return self.render_folded_thread(p, &key, t, &root, cx);
        }
        let mut col = v_flex().gap_2();
        if t.resolved {
            col = col.child(self.fold_toggle(p, &key, t, &root, "▾", None, cx));
        }
        let reply_box = self.reply_box(&key, &t.root.id);
        // A bare approval has nothing to answer; a comment without an id can't be found again.
        let can_reply =
            reply_box.is_none() && !t.root.id.is_empty() && (t.root.code.is_some() || !t.root.body.is_empty());
        let mut actions = Vec::new();
        if can_reply {
            let (k, id, name) = (key.clone(), t.root.id.clone(), format!("reply-{root}"));
            actions.push(
                div()
                    .debug_selector(move || name)
                    .child(
                        Button::new(sid(format!("reply-{root}")))
                            .label("Reply")
                            .xsmall()
                            .ghost()
                            .tooltip(if t.root.code.is_some() {
                                "Reply in this thread on GitHub"
                            } else {
                                "Reply on the PR's conversation, quoting this comment"
                            })
                            .on_click(cx.listener(move |this, _, window, cx| this.open_reply(&k, &id, window, cx))),
                    )
                    .into_any_element(),
            );
        }
        // Your own PR only: hand the thread to Claude Code to fix, as Fix with Opus does for CI.
        if Workspace::can_fix_thread(rec, t) && !t.root.id.is_empty() {
            let (k, id, name) = (key.clone(), t.root.id.clone(), format!("fix-thread-{root}"));
            actions.push(
                div()
                    .debug_selector(move || name)
                    .child(
                        Button::new(sid(format!("fix-thread-{root}")))
                            .label("Fix in Claude Code")
                            .xsmall()
                            .ghost()
                            .tooltip(format!(
                                "Opens this PR's session in Claude Code on Opus ({FIX_EFFORT} effort) with this \
                                 thread. It makes the fix, commits and pushes it, and drafts a reply for you."
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| this.fix_thread(&k, &id, cx))),
                    )
                    .into_any_element(),
            );
        }
        col = col
            .children(self.render_comment_code(p, rec, &t.root, &root, window, cx))
            .child(self.render_comment_text(p, rec, &t.root, &root, actions, cx));
        if !t.replies.is_empty() {
            let mut replies = v_flex().gap_3().pl_3().border_l_2().border_color(p.border);
            // A reply always has an id: it's how it names the comment it answers.
            for r in &t.replies {
                replies = replies.child(self.render_comment_text(p, rec, r, &tag(r, ix), Vec::new(), cx));
            }
            col = col.child(replies);
        }
        // Your replies on your pending review, until it's submitted.
        let ws = cx.entity().downgrade();
        let pending: Vec<AnyElement> = rec
            .draft
            .replies_to(&t.root.id)
            .map(|c| super::comments::draft_card(p, &ws, &key, c, ComposerPlace::Files, false))
            .collect();
        if !pending.is_empty() {
            col = col.child(v_flex().pl_3().children(pending));
        }
        if let Some(b) = reply_box {
            col = col.child(self.render_reply_box(p, &key, t, &root, b, cx));
        }
        col.into_any_element()
    }

    /// The box under a thread to reply in: Enter posts, × closes it.
    fn render_reply_box(
        &self,
        p: &Pal,
        key: &str,
        t: &Thread,
        root: &str,
        b: ReplyBox,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (k, id) = (key.to_string(), t.root.id.clone());
        let note = if b.posting {
            Some(div().text_color(p.muted).child("Posting…"))
        } else if let Some(e) = &b.error {
            Some(div().text_color(p.red).child(format!("Not posted: {}", short(e, 300))))
        } else if t.root.code.is_none() {
            Some(
                div()
                    .text_color(p.faint)
                    .child("GitHub has no replies here: this goes on the conversation, quoting the comment."),
            )
        } else {
            None
        };
        v_flex()
            .gap_1()
            .pl_3()
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().child(Textarea::new(&b.input).small().disabled(b.posting)))
                    .child(
                        Button::new(sid(format!("reply-close-{root}")))
                            .label("×")
                            .xsmall()
                            .ghost()
                            .tooltip("Close")
                            .disabled(b.posting)
                            .on_click(cx.listener(move |this, _, _, cx| this.close_reply(&k, &id, cx))),
                    ),
            )
            .when_some(note, |d, n| d.child(n.text_xs()))
            .into_any_element()
    }

    /// A resolved thread as one line: where it is, who started it and how it begins.
    fn render_folded_thread(&self, p: &Pal, key: &str, t: &Thread, root: &str, cx: &mut Context<Self>) -> AnyElement {
        let place = t.root.code.as_ref().map(|c| c.place()).unwrap_or_else(|| t.root.place.clone());
        let first = t.root.body.lines().find(|l| !l.trim().is_empty()).unwrap_or_default();
        let replies = match t.replies.len() {
            0 => String::new(),
            1 => " · 1 reply".to_string(),
            n => format!(" · {n} replies"),
        };
        let summary = format!("{place} · {}: {}{replies}", t.root.author, short(first, 120));
        self.fold_toggle(p, key, t, root, "▸", Some(summary), cx).into_any_element()
    }

    /// The line that folds or unfolds a resolved thread.
    #[allow(clippy::too_many_arguments)]
    fn fold_toggle(
        &self,
        p: &Pal,
        key: &str,
        t: &Thread,
        root: &str,
        arrow: &'static str,
        summary: Option<String>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (k, id, name) = (key.to_string(), t.root.id.clone(), format!("thread-fold-{root}"));
        h_flex()
            .id(sid(format!("thread-fold-{root}")))
            .debug_selector(move || name)
            .gap_2()
            .px_1()
            .rounded(px(4.))
            .text_xs()
            .cursor_pointer()
            .hover(|s| s.bg(p.hover))
            .child(div().text_color(p.muted).child(arrow))
            .child(state("resolved", p.muted))
            .when_some(summary, |d, s| d.child(div().flex_1().min_w_0().truncate().text_color(p.faint).child(s)))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_thread(&k, &id, cx)))
    }

    /// Who wrote a comment, where and when, and what it says. `actions` go at the end of
    /// the line that says who.
    fn render_comment_text(
        &mut self,
        p: &Pal,
        rec: &PrRecord,
        cm: &PrComment,
        tag: &str,
        actions: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> Div {
        let body = (!cm.body.is_empty()).then(|| self.markdown_body(p, sid(format!("comment-{tag}")), &cm.body, cx));
        let when = cm.at.map(|t| t.with_timezone(&chrono::Local).format("%b %d %H:%M").to_string());
        // A comment on code says where above its code, so only the others say it here.
        let place = cm.code.is_none().then(|| cm.place.clone());
        let meta = place.into_iter().chain(when).collect::<Vec<_>>().join(" · ");
        // Color means state, so the PR's author is marked with a word instead.
        let by_author = cm.author.eq_ignore_ascii_case(&rec.info.author);
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .gap_1()
                    .text_xs()
                    .child(div().flex_none().mr_0p5().child(self.avatar(p, &cm.author, true, AVATAR)))
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(p.fg).child(cm.author.clone()))
                    .when(by_author, |d| d.child(div().text_color(p.faint).child("(author)")))
                    .when(!meta.is_empty(), |d| d.child(div().text_color(p.muted).child(meta)))
                    .when(!actions.is_empty(), |d| d.child(div().flex_1()).children(actions)),
            )
            .when_some(body, |d, b| d.child(b))
    }

    /// Where a review comment is (path and lines, and whether the code has changed since)
    /// and the code it was written on. None for a comment that isn't on code.
    fn render_comment_code(
        &mut self,
        p: &Pal,
        rec: &PrRecord,
        cm: &PrComment,
        tag: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let code = cm.code.clone()?;
        let key = rec.info.key();
        let mono = cx.theme().mono_font_family.clone();
        let (k_jump, path, line) = (key.clone(), code.path.clone(), code.start.max(1));
        let name = format!("comment-place-{tag}");
        // An outdated comment's lines are gone from the diff, so there's nowhere to jump to.
        let place = div()
            .id(sid(format!("comment-place-{tag}")))
            .debug_selector(move || name)
            .min_w_0()
            .truncate()
            .font_family(mono)
            .text_color(p.muted)
            .when(code.outdated, |d| d.child(code.place()))
            .when(!code.outdated, |d| {
                d.cursor_pointer()
                    .hover(|s| s.text_color(p.fg).underline())
                    .tooltip(|window, cx| gpui_kit::component::tooltip::Tooltip::new("Jump to file").build(window, cx))
                    .child(format!("{} ↗", code.place()))
                    .on_click(cx.listener(move |this, _, _, cx| this.jump_to(&k_jump, &path, line, cx)))
            });
        let snippet = self.comment_snippet(&key, cm, cx).map(|(state, lines)| {
            let rem = window.rem_size();
            let row = rem * (f32::from(cx.theme().mono_font_size) / 16.) * 1.6;
            let name = format!("comment-code-{tag}");
            div()
                .id(sid(format!("comment-code-{tag}")))
                .debug_selector(move || name)
                .w_full()
                .h(row * (lines + 1) as f32 + px(2.))
                .rounded(px(4.))
                .border_1()
                .border_color(p.border)
                .overflow_hidden()
                .child(Diff::new(&state).header_visible(false).hunk_separator(DiffHunkSeparator::Simple))
        });
        Some(
            v_flex()
                .gap_1()
                .child(
                    h_flex()
                        .gap_2()
                        .text_xs()
                        .child(place)
                        .when(code.outdated, |d| d.child(state("outdated", p.yellow))),
                )
                .children(snippet)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashSet;
    use std::rc::Rc;
    use std::time::Instant;

    use gpui_kit::{AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext, px, size};

    use crate::app::{Tab, Workspace};
    use crate::model::*;
    use crate::source::{CodeRef, Conversation, PrComment};

    fn texts(cx: &mut VisualTestContext) -> Vec<(String, f32, f32)> {
        cx.update(|w, _| {
            gpui_kit::base::test_support::texts(w)
                .iter()
                .filter(|t| t.visible())
                .map(|t| (t.text().to_string(), f32::from(t.bounds().origin.x), f32::from(t.bounds().origin.y)))
                .collect()
        })
    }

    fn draw(cx: &mut VisualTestContext) {
        for _ in 0..3 {
            cx.update(|w, cx| {
                let _ = w.draw(cx);
            });
            cx.run_until_parked();
        }
    }

    fn at(hour: i64) -> Option<chrono::DateTime<chrono::Utc>> {
        chrono::DateTime::from_timestamp(1_800_000_000 + hour * 3600, 0)
    }

    fn on_code(id: &str, author: &str, body: &str, path: &str, hour: i64) -> PrComment {
        PrComment {
            id: id.into(),
            author: author.into(),
            place: format!("on {path}:3"),
            body: body.into(),
            at: at(hour),
            code: Some(CodeRef {
                path: path.into(),
                start: 3,
                end: 3,
                outdated: false,
                hunk: "@@ -1,3 +1,3 @@\n a\n-b\n+let lock = Mutex::new(());\n d".into(),
            }),
            ..Default::default()
        }
    }

    #[gpui::test]
    fn threads_show_their_code_and_replies_and_fold_when_resolved(cx: &mut TestAppContext) {
        let home = std::env::temp_dir().join(format!("assist-composer-test-{}", std::process::id()));
        // SAFETY: every test that sets ASSIST_HOME sets it to this same folder.
        unsafe { std::env::set_var("ASSIST_HOME", &home) };
        std::fs::create_dir_all(&home).unwrap();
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
        let info = crate::actions::tests::info(9);
        let key = info.key();
        let conversation_comment = PrComment {
            id: "IC_1".into(),
            author: "bob".into(),
            place: "commented".into(),
            body: "LGTM overall".into(),
            at: at(0),
            ..Default::default()
        };
        let comments = vec![
            conversation_comment,
            on_code("1", "ann", "Why a lock here?", "src/a.rs", 1),
            on_code("5", "ann", "Typo here", "src/b.rs", 2),
            PrComment { in_reply_to: Some("1".into()), ..on_code("2", "someone", "Two writers.", "src/a.rs", 3) },
        ];
        cx.update(|_, cx| {
            ws.update(cx, |ws, _| {
                ws.prs.insert(key.clone(), PrRecord::new(info));
                let conv = Conversation { comments, resolved: HashSet::from(["5".to_string()]), ..Default::default() };
                ws.conversations.insert(key.clone(), (Instant::now(), Ok(conv)));
                ws.selected = Some(key.clone());
                ws.tab = Tab::Overview;
            })
        });
        draw(&mut cx);

        let t = texts(&mut cx);
        let y_of = |t: &[(String, f32, f32)], s: &str| t.iter().find(|(x, _, _)| x == s).map(|(_, _, y)| *y);
        let top = |cx: &mut VisualTestContext, name: &'static str| cx.debug_bounds(name).map(|b| f32::from(b.origin.y));
        let (question, answer) = (y_of(&t, "Why a lock here?").unwrap(), y_of(&t, "Two writers.").unwrap());
        let (place, code) = (top(&mut cx, "comment-place-1").unwrap(), top(&mut cx, "comment-code-1").unwrap());
        assert!(place < code && code < question, "the path and lines, then the code, then the comment");
        assert!(top(&mut cx, "comment-code-2").is_none(), "a reply doesn't repeat the code");
        assert!(question < answer, "the reply is under the comment it answers");
        assert!(answer < y_of(&t, "LGTM overall").unwrap(), "the thread with the newest reply comes first");
        assert!(y_of(&t, "Typo here").is_none(), "a resolved thread is folded");
        assert!(top(&mut cx, "thread-fold-5").is_some());

        // Reply opens a box under the thread.
        assert!(top(&mut cx, "reply-2").is_none(), "replies go to the thread, not to a reply");
        let reply = cx.debug_bounds("reply-1").expect("a Reply button");
        cx.simulate_click(reply.center(), Modifiers::default());
        draw(&mut cx);
        assert!(ws.read_with(&cx, |ws, _| ws.reply_box(&key, "1").is_some()));
        assert!(top(&mut cx, "reply-1").is_none(), "the box is open");
        // It has the cursor, and Shift+Enter starts a new line there (Enter would post it).
        cx.simulate_input("first");
        cx.simulate_keystrokes("shift-enter");
        cx.simulate_input("second");
        let typed = ws.read_with(&cx, |ws, cx| ws.reply_box(&key, "1").unwrap().input.read(cx).value().to_string());
        assert_eq!(typed, "first\nsecond");

        // A click on the folded line opens the resolved thread.
        let fold = cx.debug_bounds("thread-fold-5").unwrap();
        cx.simulate_click(fold.center(), Modifiers::default());
        draw(&mut cx);
        assert!(y_of(&texts(&mut cx), "Typo here").is_some());

        // Fix in Claude Code shows on your own PR only, on each thread.
        assert!(top(&mut cx, "fix-thread-1").is_none(), "not on someone else's PR");
        cx.update(|_, cx| {
            ws.update(cx, |ws, _| ws.prs.get_mut(&key).unwrap().info.own = Some(OwnStatus::default()));
        });
        draw(&mut cx);
        for root in ["fix-thread-1", "fix-thread-5", "fix-thread-IC_1"] {
            assert!(top(&mut cx, root).is_some(), "{root} on your own PR");
        }
        assert!(top(&mut cx, "fix-thread-2").is_none(), "a reply is fixed with its thread");
    }
}
