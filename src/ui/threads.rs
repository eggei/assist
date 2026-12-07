//! The comments in the Overview's Conversation. A review comment on code shows the file,
//! the lines and the code above its text, as GitHub does.

use gpui_kit::component::diff::{Diff, DiffHunkSeparator};
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::theme::*;
use crate::app::Workspace;
use crate::model::*;
use crate::source::PrComment;

impl Workspace {
    /// One comment: the code it's on (if it's on code), who wrote it and when, and its text.
    pub(super) fn render_comment(
        &mut self,
        p: &Pal,
        rec: &PrRecord,
        cm: &PrComment,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        v_flex()
            .gap_2()
            .children(self.render_comment_code(p, rec, cm, ix, window, cx))
            .child(self.render_comment_text(p, rec, cm, ix, cx))
            .into_any_element()
    }

    /// Who wrote a comment, where and when, and what it says.
    fn render_comment_text(
        &mut self,
        p: &Pal,
        rec: &PrRecord,
        cm: &PrComment,
        ix: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let body = (!cm.body.is_empty()).then(|| self.markdown_body(p, sid(format!("comment-{ix}")), &cm.body, cx));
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
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let code = cm.code.clone()?;
        let key = rec.info.key();
        let mono = cx.theme().mono_font_family.clone();
        let (k_jump, path, line) = (key.clone(), code.path.clone(), code.start.max(1));
        // An outdated comment's lines are gone from the diff, so there's nowhere to jump to.
        let place = div()
            .id(sid(format!("comment-place-{ix}")))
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
                .id(sid(format!("comment-code-{ix}")))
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
