//! The top of the Overview on your own PR: where it stands, what changed since you last
//! looked, and what to do about it (babysit CI or fix it with Opus, merge). On a PR you reviewed, the
//! comments left since you last looked, and advice on them.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::theme::*;
use crate::app::{FIX_EFFORT, Workspace};
use crate::babysit::{Babysit, End, MAX_ATTEMPTS};
use crate::model::*;
use crate::source::MergeMethod;

impl Workspace {
    /// None unless the PR is yours, or you reviewed it and someone has commented since.
    pub(super) fn render_own_status(&mut self, p: &Pal, rec: &PrRecord, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Some(own_state) = rec.own_state() else { return self.render_reviewed_news(p, rec, cx) };
        let own = rec.info.own.clone()?;
        let key = rec.info.key();
        let attention = rec.attention();
        let news = !attention.is_empty();
        let state_color = match own_state {
            OwnState::Idle => p.muted,
            OwnState::WaitingForReview => p.yellow,
            OwnState::NewComments => p.blue,
            OwnState::ChangesRequested => p.red,
            OwnState::Approved => p.green,
        };
        let k_seen = key.clone();
        // A section like any other: a heading with the state words next to it, then what changed.
        let mut card = v_flex().gap_3().child(
            h_flex()
                .gap_2()
                .child(heading(p, if news { "What's new" } else { "Your PR" }))
                .child(state(own_state.describe(), state_color))
                .when_some(own.ci, |d, ci| d.child(state(ci.describe(), ci_color(p, ci))))
                .child(div().flex_1())
                .when(news, |d| {
                    d.child(
                        Button::new("own-seen")
                            .label("Got it")
                            .xsmall()
                            .ghost()
                            .tooltip("Mark what changed as seen. Opening another PR does this too.")
                            .on_click(cx.listener(move |this, _, _, cx| this.mark_seen(&k_seen, cx))),
                    )
                }),
        );

        for a in &attention {
            card = card.child(match a {
                Attention::CiFailed => self.render_fix_ci(p, rec, &own, true, cx),
                Attention::NewComments => self.render_new_comments(p, rec, cx),
                Attention::ReviewChanged { from, to } => line(
                    p,
                    state_color,
                    format!(
                        "Review status changed: {} → {}.",
                        decision_words(from.as_deref()),
                        decision_words(to.as_deref())
                    ),
                )
                .into_any_element(),
                Attention::CiPassed => self.render_merge(p, rec, true, cx),
            });
        }
        // What CI says stays actionable after you've seen it.
        if own.ci == Some(Ci::Failing) && !attention.contains(&Attention::CiFailed) {
            card = card.child(self.render_fix_ci(p, rec, &own, false, cx));
        }
        let babysat = rec.babysit.as_ref().is_some_and(Babysit::active);
        if own.ci == Some(Ci::Pending) && !babysat && rec.info.number.is_some() {
            card = card.child(
                h_flex()
                    .gap_3()
                    .child(div().flex_1().min_w_0().child(line(p, p.yellow, "CI is running.".to_string())))
                    .child(self.babysit_button(rec, false, cx)),
            );
        }
        if let Some(b) = &rec.babysit {
            card = card.child(self.render_babysit(p, rec, b, cx));
        }
        if own.ci == Some(Ci::Passing) && !attention.contains(&Attention::CiPassed) {
            card = card.child(self.render_merge(p, rec, false, cx));
        }
        Some(card.into_any_element())
    }

    /// Whether the block above the Overview shows a primary button. It does only for news
    /// on your own PR (CI failed, or CI passed and it can be merged) before any review:
    /// once there is a review, the Overview's walkthrough button is the primary one.
    pub(super) fn own_status_has_primary(rec: &PrRecord) -> bool {
        let Some(own) = rec.info.own.as_ref().filter(|_| rec.own_state().is_some() && rec.review.is_none()) else {
            return false;
        };
        let attention = rec.attention();
        attention.contains(&Attention::CiFailed)
            || (attention.contains(&Attention::CiPassed) && own.merge_block_text().is_none())
    }

    fn render_fix_ci(
        &self,
        p: &Pal,
        rec: &PrRecord,
        own: &OwnStatus,
        news: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = rec.info.key();
        let checks =
            if own.failed_checks.is_empty() { String::new() } else { format!(": {}", own.failed_checks.join(", ")) };
        let text = if news { format!("CI failed{checks}.") } else { format!("CI is failing{checks}.") };
        // While babysit runs, its own line says what happens next.
        let babysat = rec.babysit.as_ref().is_some_and(Babysit::active);
        h_flex()
            .gap_3()
            .child(div().flex_1().min_w_0().child(line(p, p.red, text)))
            .when(!babysat && rec.info.number.is_some(), |d| d.child(self.babysit_button(rec, news, cx)))
            .when(!babysat, |d| {
                d.child(tagged(
                    "fix-ci-button",
                    Button::new("fix-ci")
                        .label("Fix with Opus")
                        .small()
                        .map(|b| action_variant(b, news, rec))
                        .tooltip(format!(
                            "Opens this PR's session in Claude Code on Opus ({FIX_EFFORT} effort). It finds why CI \
                             fails, fixes it, pushes to the branch and watches CI until it's green."
                        ))
                        .on_click(cx.listener(move |this, _, _, cx| this.fix_ci(&key, cx))),
                ))
            })
            .into_any_element()
    }

    /// Babysit: Claude keeps CI green. Inside assist at the higher permission levels; in
    /// Claude Code in your terminal at the read-only one.
    fn babysit_button(&self, rec: &PrRecord, news: bool, cx: &mut Context<Self>) -> Div {
        let key = rec.info.key();
        let tooltip = if self.babysit_in_app() {
            format!(
                "Claude watches CI and fixes it when it fails: it commits a fix in a checkout of its own, assist \
                 pushes it to the branch (never with force), and it watches again, up to {MAX_ATTEMPTS} attempts, \
                 until CI is green. It runs on {} with the permissions you picked in Settings, and stops if you push \
                 yourself.",
                self.cfg.assist_label()
            )
        } else {
            format!(
                "Claude may only read inside assist (Settings, Claude's permissions), so it can't fix CI here. This \
                 opens Claude Code in your terminal on Opus ({FIX_EFFORT} effort) with the babysit prompt instead: it \
                 fixes what fails, pushes, and watches CI until it's green."
            )
        };
        tagged(
            "babysit-button",
            Button::new("babysit")
                .label("Babysit")
                .small()
                .when(news, |b| b.outline())
                .when(!news, |b| b.ghost())
                .tooltip(tooltip)
                .on_click(cx.listener(move |this, _, _, cx| this.start_babysit(&key, cx))),
        )
    }

    /// Where babysit stands: running, with Stop, or why it stopped, with Dismiss (and
    /// Continue in Claude Code when it stopped on something you should look at).
    fn render_babysit(&self, p: &Pal, rec: &PrRecord, b: &Babysit, cx: &mut Context<Self>) -> AnyElement {
        use gpui_kit::component::ActiveTheme as _;
        let key = rec.info.key();
        let color = match &b.ended {
            None => p.blue,
            Some(End::Green | End::Merged) => p.green,
            Some(End::Stopped | End::Closed) => p.muted,
            Some(End::Failed(_)) => p.red,
            Some(_) => p.yellow,
        };
        let (k_stop, k_dismiss, k_continue) = (key.clone(), key.clone(), key);
        let mut col = v_flex().gap_1().debug_selector(|| "babysit".into()).child(
            h_flex()
                .gap_3()
                .child(div().flex_1().min_w_0().child(line(p, color, b.describe())))
                .when(b.active(), |d| {
                    d.child(tagged(
                        "babysit-stop-button",
                        Button::new("babysit-stop")
                            .label("Stop")
                            .xsmall()
                            .ghost()
                            .tooltip("Stops babysit, and the fix attempt if one runs. Commits it pushed stay.")
                            .on_click(cx.listener(move |this, _, _, cx| this.stop_babysit(&k_stop, cx))),
                    ))
                })
                .when(!b.active(), |d| {
                    d.child(tagged(
                        "babysit-dismiss-button",
                        Button::new("babysit-dismiss")
                            .label("Dismiss")
                            .xsmall()
                            .ghost()
                            .on_click(cx.listener(move |this, _, _, cx| this.dismiss_babysit(&k_dismiss, cx))),
                    ))
                }),
        );
        if !b.note.is_empty() {
            col = col.child(
                div().pl_4().text_xs().text_color(p.muted).child(format!("Last attempt: {}", short(&b.note, 400))),
            );
        }
        if let Some(End::Denied(denied)) = &b.ended {
            let mono = cx.theme().mono_font_family.clone();
            col = col.children(denied.iter().enumerate().map(|(j, d)| {
                div()
                    .pl_4()
                    .text_xs()
                    .text_color(p.muted)
                    .font_family(mono.clone())
                    .child(sel(format!("babysit-denied-{j}"), d.clone()))
            }));
        }
        if b.needs_you() {
            col = col.child(
                h_flex().pl_4().pt_1().debug_selector(|| "babysit-continue".into()).child(
                    Button::new("babysit-continue")
                        .label("Continue in Claude Code")
                        .xsmall()
                        .outline()
                        .tooltip(
                            "Opens babysit's session in your terminal app, in its checkout, where Claude Code can ask \
                             you before it runs what wasn't allowed",
                        )
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.continue_babysit_in_claude_code(&k_continue, cx)),
                        ),
                ),
            );
        }
        col.into_any_element()
    }

    /// A PR you reviewed: what others said since you last looked.
    fn render_reviewed_news(&mut self, p: &Pal, rec: &PrRecord, cx: &mut Context<Self>) -> Option<AnyElement> {
        if rec.info.reviewed.is_none() || !rec.has_new_comments() {
            return None;
        }
        let k_seen = rec.info.key();
        Some(
            v_flex()
                .gap_3()
                .child(
                    h_flex()
                        .gap_2()
                        .child(heading(p, "What's new"))
                        .when_some(rec.info.my_review, |d, r| d.child(state(r.describe(), p.muted)))
                        .child(div().flex_1())
                        .child(
                            Button::new("reviewed-seen")
                                .label("Got it")
                                .xsmall()
                                .ghost()
                                .tooltip("Mark the comments as seen. Opening another PR does this too.")
                                .on_click(cx.listener(move |this, _, _, cx| this.mark_seen(&k_seen, cx))),
                        ),
                )
                .child(self.render_new_comments(p, rec, cx))
                .into_any_element(),
        )
    }

    /// Comments by others since you last looked, oldest first, and a button to ask the
    /// review session what to make of them.
    fn render_new_comments(&mut self, p: &Pal, rec: &PrRecord, cx: &mut Context<Self>) -> AnyElement {
        let key = rec.info.key();
        let comments = self.new_comments(&key);
        let can_ask = comments.as_ref().is_some_and(|c| !c.is_empty());
        let reviewed = rec.review.is_some();
        let busy = self.chat_busy.contains_key(&key);
        let k_ask = key.clone();
        let mut col = v_flex().gap_2().child(
            h_flex().gap_3().child(div().flex_1().min_w_0().child(line(p, p.blue, "New comments:".to_string()))).when(
                can_ask,
                |d| {
                    d.child(
                        Button::new("ask-advice")
                            .label("Ask for advice")
                            .small()
                            // Not primary: with a review, the walkthrough button is; without
                            // one, there is no session to ask.
                            .outline()
                            .disabled(!reviewed || busy)
                            .tooltip(if reviewed {
                                "Ask the review session what to make of these comments and what to reply. \
                                 The answer shows in the chat."
                            } else {
                                "assist hasn't reviewed this PR, so it has no session to ask. Review it first."
                            })
                            .on_click(cx.listener(move |this, _, _, cx| this.ask_advice(&k_ask, cx))),
                    )
                },
            ),
        );
        match comments {
            None => col = col.child(div().text_xs().text_color(p.muted).child("Loading the comments…")),
            // A review that only approved or asked for changes has no text of its own.
            Some(c) if c.is_empty() => {
                col = col.child(div().text_xs().text_color(p.muted).child("They're in the conversation below."))
            }
            Some(c) => {
                for (i, cm) in c.iter().enumerate() {
                    let when = cm
                        .at
                        .map(|t| t.with_timezone(&chrono::Local).format(" · %b %d %H:%M").to_string())
                        .unwrap_or_default();
                    let body = (!cm.body.is_empty())
                        .then(|| self.markdown_body(p, sid(format!("new-comment-{i}")), &cm.body, cx));
                    let reply_to = cm.reply_to.as_ref().map(|(who, text)| {
                        div()
                            .pl_2()
                            .border_l_2()
                            .border_color(p.border)
                            .text_xs()
                            .text_color(p.muted)
                            .child(format!("In reply to {who}: {}", short(text, 240)))
                    });
                    col = col.child(
                        v_flex()
                            .gap_1()
                            .p_3()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(p.border)
                            .bg(p.bg)
                            .child(
                                h_flex()
                                    .gap_1()
                                    .text_xs()
                                    .child(div().font_weight(FontWeight::SEMIBOLD).child(cm.author.clone()))
                                    .child(div().text_color(p.muted).child(format!("{}{when}", cm.place))),
                            )
                            .children(reply_to)
                            .when_some(body, |d, b| d.child(b)),
                    );
                }
            }
        }
        col.into_any_element()
    }

    /// "Merge?" with a confirmation that picks how, as GitHub's merge button does. When
    /// GitHub won't merge it, why not, and no button.
    fn render_merge(&self, p: &Pal, rec: &PrRecord, news: bool, cx: &mut Context<Self>) -> AnyElement {
        if let Some(why) = rec.info.own.as_ref().and_then(OwnStatus::merge_block_text) {
            let text = if news { "CI passed." } else { "CI is passing." };
            return v_flex()
                .gap_1()
                .child(line(p, p.green, text.to_string()))
                .child(line(p, p.yellow, why))
                .into_any_element();
        }
        let key = rec.info.key();
        let merging = self.merging.contains(&key);
        let confirming = self.merge_confirm.as_ref() == Some(&key);
        let text = if news { "CI passed. Merge it?" } else { "CI is passing." };
        let mut col = v_flex().gap_2();
        let k_ask = key.clone();
        col =
            col.child(h_flex().gap_3().child(div().flex_1().min_w_0().child(line(p, p.green, text.to_string()))).when(
                !confirming,
                |d| {
                    d.child(
                        Button::new("merge")
                            .label(if merging { "Merging…" } else { "Merge…" })
                            .small()
                            .map(|b| action_variant(b, news, rec))
                            .disabled(merging || rec.info.number.is_none())
                            .on_click(cx.listener(move |this, _, _, cx| this.ask_merge(Some(k_ask.clone()), cx))),
                    )
                },
            ));
        if confirming {
            let mut row = h_flex()
                .gap_1()
                .flex_wrap()
                .p_2()
                .rounded(px(6.))
                .border_1()
                .border_color(p.border)
                .child(div().text_xs().pr_2().child(format!("Merge {} into {}?", rec.info.label(), rec.info.base)));
            if !rec.info.is_approved() {
                row = row.child(div().text_xs().pr_2().text_color(p.yellow).child("It isn't approved yet."));
            }
            for method in MergeMethod::ALL {
                let k = key.clone();
                row = row.child(
                    Button::new(sid(format!("merge-{method:?}")))
                        .label(method.label())
                        .xsmall()
                        .when(method == MergeMethod::Squash, |b| b.primary())
                        .when(method != MergeMethod::Squash, |b| b.ghost())
                        .on_click(cx.listener(move |this, _, _, cx| this.merge_pr(&k, method, cx))),
                );
            }
            row = row.child(
                Button::new("merge-cancel")
                    .label("Cancel")
                    .xsmall()
                    .ghost()
                    .on_click(cx.listener(|this, _, _, cx| this.ask_merge(None, cx))),
            );
            col = col.child(row);
        }
        if let Some(e) = self.merge_errors.get(&key) {
            col = col.child(
                div().text_xs().text_color(p.red).child(sel("merge-error", format!("Not merged: {}", short(e, 400)))),
            );
        }
        col.into_any_element()
    }
}

/// The variant of the one action that matters on news: primary before a review, outline
/// once the Overview's walkthrough button is the primary one, ghost when nothing is new.
fn action_variant(b: Button, news: bool, rec: &PrRecord) -> Button {
    match (news, rec.review.is_some()) {
        (true, false) => b.primary(),
        (true, true) => b.outline(),
        (false, _) => b.ghost(),
    }
}

fn ci_color(p: &Pal, ci: Ci) -> Hsla {
    match ci {
        Ci::Pending => p.yellow,
        Ci::Passing => p.green,
        Ci::Failing => p.red,
    }
}

/// One line with a colored dot in front.
fn line(p: &Pal, color: Hsla, text: String) -> Div {
    h_flex()
        .gap_2()
        .child(div().flex_none().size(px(7.)).rounded_full().bg(color))
        .child(div().min_w_0().child(text))
        .text_color(p.fg)
}

/// A button tests can find by `id`.
fn tagged(id: &'static str, b: Button) -> Div {
    div().debug_selector(move || id.into()).child(b)
}
