//! The Review tab: your line comments, a final comment, and the buttons that submit them
//! to GitHub as one review, the way GitHub's "Finish your review" does.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::theme::*;
use crate::app::{ComposerPlace, Workspace};
use crate::model::*;

impl Workspace {
    pub(super) fn render_review(
        &mut self,
        p: &Pal,
        rec: &PrRecord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let key = rec.info.key();
        let mut col = v_flex().id("review-tab").size_full().overflow_y_scroll().p_4().gap_3();
        if rec.info.source != SourceKind::Gh {
            return col.child(
                div()
                    .text_color(p.muted)
                    .child("This PR comes from a branch, not GitHub, so there is no review to submit."),
            );
        }

        let standing = rec.info.remote_status();
        col =
            col.child(h_flex().gap_2().child(div().font_weight(FontWeight::SEMIBOLD).child("Your review")).when_some(
                standing,
                |d, s| {
                    let color = match s {
                        "approved" | "you approved" => p.green,
                        "changes requested" | "you requested changes" => p.red,
                        _ => p.muted,
                    };
                    d.child(chip(format!("now: {s}"), color))
                },
            ));

        // Line comments.
        let draft = rec.draft.clone();
        col = col.child(section_label(p, format!("LINE COMMENTS · {}", draft.comments.len())));
        if draft.comments.is_empty() {
            col = col.child(div().text_xs().text_color(p.muted).child(
                "None yet. In Files or a walkthrough snippet, drag over line numbers (or select code) and press + to add one.",
            ));
        }
        let mono = cx.theme().mono_font_family.clone();
        for c in &draft.comments {
            let (k_jump, path, line) = (key.clone(), c.lines.path.clone(), c.lines.start);
            let (k_edit, id_edit, path_e, line_e) = (key.clone(), c.id.clone(), c.lines.path.clone(), c.lines.start);
            let (k_rm, id_rm) = (key.clone(), c.id.clone());
            let stale = !c.head_sha.is_empty() && c.head_sha != rec.info.head_sha;
            let code: String = c.lines.code.lines().take(8).collect::<Vec<_>>().join("\n");
            col = col.child(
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
                                    .text_color(p.accent)
                                    .hover(|s| s.underline())
                                    .child(format!("{}  ↗", c.lines.place()))
                                    .on_click(
                                        cx.listener(move |this, _, _, cx| this.jump_to(&k_jump, &path, line, cx)),
                                    ),
                            )
                            .when(stale, |d| d.child(chip("written on an older commit", p.yellow)))
                            .child(
                                Button::new(sid(format!("rv-edit-{}", c.id))).label("Edit").xsmall().ghost().on_click(
                                    cx.listener(move |this, _, window, cx| {
                                        this.jump_to(&k_edit, &path_e, line_e, cx);
                                        this.edit_draft_comment(&k_edit, &id_edit, ComposerPlace::Files, window, cx);
                                    }),
                                ),
                            )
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
                    .child(TextView::markdown(sid(format!("rv-body-{}", c.id)), c.body.clone()).selectable(true)),
            );
        }
        if draft.comments.iter().any(|c| !c.head_sha.is_empty() && c.head_sha != rec.info.head_sha) {
            col = col.child(div().text_xs().text_color(p.yellow).child(
                "New commits arrived after some comments were written. They go out on the commit they were written on, so GitHub may show them as outdated.",
            ));
        }

        // The final comment and the verdict.
        let input = self.review_input(&key, window, cx);
        col = col.child(section_label(p, "FINAL COMMENT".into())).child(Textarea::new(&input));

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
                ReviewEvent::Approve => b.primary(),
                ReviewEvent::RequestChanges => b.danger(),
                ReviewEvent::Comment => b.ghost(),
            };
            buttons = buttons.child(b);
        }
        col = col.child(buttons);
        for r in reasons {
            col = col.child(div().text_xs().text_color(p.muted).child(r));
        }
        if let Some(err) = self.submit_errors.get(&key) {
            col = col.child(div().text_xs().text_color(p.red).child(sel("submit-error", err.clone())));
        }
        col.child(div().text_xs().text_color(p.muted).child(format!(
            "Everything above goes out as one GitHub review on commit {}.",
            short_sha(&Self::review_commit(rec))
        )))
    }
}

fn section_label(p: &Pal, text: String) -> impl IntoElement {
    div().pt_2().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(p.muted).child(text)
}

fn short_sha(sha: &str) -> &str {
    &sha[..sha.len().min(7)]
}
