//! The Review tab: your comments (on lines, on files, and replies), a final comment, and
//! the buttons that submit them to GitHub as one review, the way GitHub's "Finish your
//! review" does. The comments sit on your pending review on GitHub meanwhile.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::theme::*;
use crate::app::{ComposerPlace, Workspace, shortcuts};
use crate::model::*;
use crate::shortcuts::Shortcut;

impl Workspace {
    pub(super) fn render_review(
        &mut self,
        p: &Pal,
        rec: &PrRecord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let key = rec.info.key();
        // Its key context lets the Approve shortcut work in its text boxes.
        let mut col =
            v_flex().id("review-tab").key_context(shortcuts::REVIEW_TAB).size_full().overflow_y_scroll().p_4().gap_6();
        if rec.info.source != SourceKind::Gh {
            return col.child(
                div()
                    .text_color(p.muted)
                    .child("This PR comes from a branch, not GitHub, so there is no review to submit."),
            );
        }

        let standing = rec.info.remote_status();
        col = col.child(h_flex().gap_2().child(heading(p, "Your review")).when_some(standing, |d, s| {
            let color = match s {
                "approved" | "you approved" => p.green,
                "changes requested" | "you requested changes" => p.red,
                _ => p.muted,
            };
            d.child(state(format!("now: {s}"), color))
        }));

        // Comments.
        let draft = rec.draft.clone();
        let mut comments = v_flex().gap_2().child(
            h_flex()
                .gap_2()
                .child(heading(p, "Comments"))
                .child(div().text_xs().text_color(p.faint).child(draft.comments.len().to_string())),
        );
        if draft.comments.is_empty() {
            comments = comments.child(div().text_xs().text_color(p.muted).child(
                "None yet. In Files or a walkthrough snippet, drag over line numbers (or select code) and press + to add \
                 one, or press Comment on a file's header.",
            ));
        }
        let mono = cx.theme().mono_font_family.clone();
        for c in &draft.comments {
            let line = c.lines.start.max(1);
            let (k_jump, path) = (key.clone(), c.lines.path.clone());
            let (k_edit, id_edit, path_e) = (key.clone(), c.id.clone(), c.lines.path.clone());
            let (badge, why) = super::comments::sync_state(p, c);
            let (k_rm, id_rm) = (key.clone(), c.id.clone());
            let stale = !c.head_sha.is_empty() && c.head_sha != rec.info.head_sha;
            let code: String = c.lines.code.lines().take(8).collect::<Vec<_>>().join("\n");
            comments = comments.child(
                v_flex()
                    .id(sid(format!("rv-{}", c.id)))
                    .gap_1()
                    .p_2()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.panel)
                    .child(
                        h_flex()
                            .gap_2()
                            .text_xs()
                            .child(
                                div()
                                    .id(sid(format!("rv-jump-{}", c.id)))
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .cursor_pointer()
                                    .font_family(mono.clone())
                                    .text_color(p.muted)
                                    .hover(|s| s.text_color(p.fg).underline())
                                    .child(format!("{} ↗", c.place()))
                                    .on_click(
                                        cx.listener(move |this, _, _, cx| this.jump_to(&k_jump, &path, line, cx)),
                                    ),
                            )
                            .when(stale, |d| d.child(state("written on an older commit", p.yellow)))
                            .child(badge)
                            // A reply isn't on the diff's lines, so here it's only removed.
                            .when(c.reply_to.is_none(), |d| {
                                d.child(
                                    Button::new(sid(format!("rv-edit-{}", c.id)))
                                        .label("Edit")
                                        .xsmall()
                                        .ghost()
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.jump_to(&k_edit, &path_e, line, cx);
                                            this.edit_draft_comment(
                                                &k_edit,
                                                &id_edit,
                                                ComposerPlace::Files,
                                                window,
                                                cx,
                                            );
                                        })),
                                )
                            })
                            .child(
                                Button::new(sid(format!("rv-rm-{}", c.id))).label("Remove").xsmall().ghost().on_click(
                                    cx.listener(move |this, _, window, cx| {
                                        this.remove_draft_comment(&k_rm, &id_rm, window, cx)
                                    }),
                                ),
                            ),
                    )
                    .when(!code.trim().is_empty(), |d| {
                        d.child(
                            div()
                                .px_2()
                                .py_1()
                                .rounded(px(4.))
                                .bg(p.elevated)
                                .text_xs()
                                .font_family(mono.clone())
                                .text_color(p.muted)
                                .child(sel(format!("rv-code-{}", c.id), code)),
                        )
                    })
                    .child(TextView::markdown(sid(format!("rv-body-{}", c.id)), c.body.clone()).selectable(true))
                    .when_some(why, |d, w| d.child(w)),
            );
        }
        if draft.comments.iter().any(|c| !c.head_sha.is_empty() && c.head_sha != rec.info.head_sha) {
            comments =
                comments.child(div().text_xs().text_color(p.yellow).child(
                    "New commits arrived after some comments were written, so GitHub may show them as outdated.",
                ));
        }
        comments = comments.child(self.render_pending_note(p, &key, cx));
        col = col.child(comments);

        // The final comment and the verdict.
        let input = self.review_input(&key, window, cx);
        let mut verdict = v_flex().gap_2().child(heading(p, "Final comment")).child(Textarea::new(&input));

        let own = self.is_own_pr(&key);
        let submitting = self.submitting.get(&key).copied();
        let mut buttons = h_flex().gap_2();
        let mut reasons: Vec<&'static str> = Vec::new();
        for event in ReviewEvent::ALL {
            let refusal = event.refusal(&draft, own);
            if let Some(r) = refusal
                && !reasons.contains(&r)
            {
                reasons.push(r);
            }
            let k = key.clone();
            let label = if submitting == Some(event) { "Submitting…" } else { event.label() };
            let mut b = Button::new(sid(format!("submit-{}", event.api())))
                .label(label)
                .small()
                .disabled(refusal.is_some() || submitting.is_some())
                .on_click(cx.listener(move |this, _, _, cx| this.submit_review(&k, event, cx)));
            b = match event {
                ReviewEvent::Approve => match self.shortcut(Shortcut::Approve) {
                    Some(c) => b
                        .primary()
                        .tooltip(format!("Approve ({} anywhere in this tab, then ↵ to confirm)", c.symbols()))
                        .child(keycap(c.symbols())),
                    None => b.primary(),
                },
                ReviewEvent::RequestChanges => b.danger(),
                ReviewEvent::Comment => b.ghost(),
            };
            buttons = buttons.child(b);
        }
        verdict = verdict.child(buttons);
        for r in reasons {
            verdict = verdict.child(div().text_xs().text_color(p.muted).child(r));
        }
        if let Some(err) = self.submit_errors.get(&key) {
            verdict = verdict.child(div().text_xs().text_color(p.red).child(sel("submit-error", err.clone())));
        }
        verdict = verdict.child(
            div()
                .text_xs()
                .text_color(p.muted)
                .child("Everything above goes out as one GitHub review: your pending review there."),
        );
        col.child(verdict)
    }

    /// Where the comments stand with GitHub: on your pending review (where you can finish it
    /// too), going up, or why they didn't, with a button to try again.
    fn render_pending_note(&self, p: &Pal, key: &str, cx: &mut Context<Self>) -> Div {
        let note = |text: &'static str, color| div().text_xs().text_color(color).child(text);
        let mut d = v_flex().gap_1();
        if self.pending.syncing(key) {
            return d.child(note("Saving to your pending review on GitHub…", p.muted));
        }
        let Some(rec) = self.rec(key) else { return d };
        let err = self.pending.error(key);
        let refused = rec.draft.comments.iter().any(|c| !c.error.is_empty());
        if let Some(e) = err {
            d = d.child(
                div()
                    .text_xs()
                    .text_color(p.red)
                    .child(format!("Couldn't reach your pending review: {}", short(e, 300))),
            );
        }
        if err.is_some() || refused || rec.draft.needs_push() {
            let k = key.to_string();
            d = d.child(
                h_flex().child(
                    Button::new("pending-retry")
                        .label("Save to GitHub")
                        .xsmall()
                        .ghost()
                        .tooltip("Puts these comments on your pending review on GitHub again")
                        .on_click(cx.listener(move |this, _, _, cx| this.sync_draft(&k, true, cx))),
                ),
            );
        } else if !rec.draft.comments.is_empty() {
            d = d.child(note(
                "These are on your pending review on GitHub, shown there as Pending and only to you. You can finish the \
                 review here or on github.com.",
                p.muted,
            ));
        }
        d
    }

    /// The question the Approve shortcut asks before approving: which PR, and what goes out
    /// with the approval. Enter approves and Esc cancels (`Workspace::intercept_key`), as do
    /// its buttons; a click outside it cancels.
    pub(super) fn render_approve_confirm(&self, p: &Pal, cx: &mut Context<Self>) -> Option<AnyElement> {
        let key = self.approve_confirm.as_ref()?;
        let rec = self.rec(key)?;
        let what = match rec.info.number {
            Some(n) => format!("Approve #{n}?"),
            None => "Approve this PR?".to_string(),
        };
        let with = match (rec.draft.body.trim().is_empty(), rec.draft.comments.len()) {
            (true, 0) => "Sends your approval to GitHub.".to_string(),
            (false, 0) => "Sends your approval to GitHub with your final comment.".to_string(),
            (no_body, n) => format!(
                "Sends your approval to GitHub with {}{n} comment{}.",
                if no_body { "" } else { "your final comment and " },
                if n == 1 { "" } else { "s" }
            ),
        };
        let card = v_flex()
            .id("approve-confirm")
            .debug_selector(|| "approve-confirm".into())
            .w(px(380.))
            .p_4()
            .gap_3()
            .rounded_lg()
            .border_1()
            .border_color(p.border)
            .bg(p.elevated)
            .shadow_lg()
            // Clicks inside don't reach the backdrop, which cancels.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                v_flex()
                    .gap_1()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(what))
                    .child(div().text_color(p.muted).truncate().child(rec.info.title.clone())),
            )
            .child(div().text_xs().text_color(p.muted).child(with))
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("approve-confirm-cancel")
                            .label("Cancel")
                            .small()
                            .ghost()
                            .child(fixed_keycap("escape"))
                            .on_click(cx.listener(|this, _, _, cx| this.cancel_approve(cx))),
                    )
                    .child(
                        Button::new("approve-confirm-ok")
                            .label("Approve")
                            .small()
                            .primary()
                            .child(fixed_keycap("enter"))
                            .on_click(cx.listener(|this, _, _, cx| this.confirm_approve(cx))),
                    ),
            );
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .bg(gpui_kit::black().opacity(0.25))
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.cancel_approve(cx)))
                .child(card)
                .into_any_element(),
        )
    }
}
