//! The comment threads in the Overview's Conversation. A review comment on code shows the
//! file, the lines and the code above its text, as GitHub does, with its replies under it.
//! A resolved thread is folded to one line.

use gpui_kit::component::diff::{Diff, DiffHunkSeparator};
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::theme::*;
use crate::app::Workspace;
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
        col = col
            .children(self.render_comment_code(p, rec, &t.root, &root, window, cx))
            .child(self.render_comment_text(p, rec, &t.root, &root, cx));
        if !t.replies.is_empty() {
            let mut replies = v_flex().gap_3().pl_3().border_l_2().border_color(p.border);
            // A reply always has an id: it's how it names the comment it answers.
            for r in &t.replies {
                replies = replies.child(self.render_comment_text(p, rec, r, &tag(r, ix), cx));
            }
            col = col.child(replies);
        }
        col.into_any_element()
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
        let (k, id) = (key.to_string(), t.root.id.clone());
        h_flex()
            .id(sid(format!("thread-fold-{root}")))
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

    /// Who wrote a comment, where and when, and what it says.
    fn render_comment_text(
        &mut self,
        p: &Pal,
        rec: &PrRecord,
        cm: &PrComment,
        tag: &str,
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
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(p.fg).child(cm.author.clone()))
                    .when(by_author, |d| d.child(div().text_color(p.faint).child("(author)")))
                    .when(!meta.is_empty(), |d| d.child(div().text_color(p.muted).child(meta))),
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
        // An outdated comment's lines are gone from the diff, so there's nowhere to jump to.
        let place = div()
            .id(sid(format!("comment-place-{tag}")))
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
            div()
                .id(sid(format!("comment-code-{tag}")))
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
