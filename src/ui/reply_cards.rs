//! Draft replies and comments the review session proposes, drawn as cards in its answer:
//! where the draft goes, its text to edit, and Post and Discard.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::theme::*;
use crate::app::{Pane, Workspace};
use crate::model::*;
use crate::reply_drafts::{self, Part, Proposal};

impl Workspace {
    /// The `i`th chat message, an answer: its Markdown (PR numbers in it linked, see
    /// `pr_refs`), with a card for each draft in it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn chat_answer(
        &mut self,
        p: &Pal,
        key: &str,
        i: usize,
        m: &ChatMsg,
        scroll: &ScrollHandle,
        repo: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let fence = format!("```{}", reply_drafts::TAG);
        let parts = if m.text.contains(&fence) { reply_drafts::split(&m.text) } else { Vec::new() };
        if !parts.iter().any(|p| matches!(p, Part::Draft(_))) {
            return vec![
                self.md_view_with_prs(p, Pane::Chat, scroll, sid(format!("m-{i}")), &m.text, repo, cx)
                    .into_any_element(),
            ];
        }
        let (mut texts, mut drafts) = (0, 0);
        let mut out = Vec::new();
        for part in parts {
            match part {
                Part::Text(t) => {
                    // The first piece keeps the message's id, which the answer had while written.
                    let id = if texts == 0 { format!("m-{i}") } else { format!("m-{i}-{texts}") };
                    texts += 1;
                    out.push(self.md_view_with_prs(p, Pane::Chat, scroll, sid(id), &t, repo, cx).into_any_element());
                }
                Part::Draft(d) => {
                    let id = ReplyCard::id(m.at, drafts);
                    drafts += 1;
                    out.push(self.reply_card(p, key, &id, d, window, cx));
                }
            }
        }
        out
    }

    fn reply_card(
        &mut self,
        p: &Pal,
        key: &str,
        id: &str,
        d: Proposal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(rec) = self.rec(key) else { return div().into_any_element() };
        let card = rec.reply_cards.get(id).cloned().unwrap_or_default();
        let own = Workspace::is_mine(rec);
        let linked = card.draft.as_ref().and_then(|c| rec.draft.comments.iter().find(|x| &x.id == c)).cloned();
        let target = self.reply_card_target(key, &d.target);
        let tag = format!("card-{id}");
        let frame = v_flex()
            .id(sid(tag.clone()))
            .my_1()
            .p_2()
            .gap_1()
            .rounded(px(6.))
            .border_1()
            .border_color(p.border)
            .bg(p.elevated);

        let place = {
            let label = div().min_w_0().truncate().text_color(p.muted).child(target.label.clone());
            match target.jump.clone() {
                Some((path, line)) => {
                    let k = key.to_string();
                    label
                        .id(sid(format!("{tag}-jump")))
                        .cursor_pointer()
                        .hover(|s| s.text_color(p.fg).underline())
                        .tooltip(|window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new("Jump to file").build(window, cx)
                        })
                        .on_click(cx.listener(move |this, _, _, cx| this.jump_to(&k, &path, line, cx)))
                        .into_any_element()
                }
                None => label.into_any_element(),
            }
        };
        let head = |badge: Div| h_flex().gap_2().text_xs().child(badge).child(div().flex_1().min_w_0().child(place));

        match card.state {
            CardState::Discarded => {
                let (k, i) = (key.to_string(), id.to_string());
                return h_flex()
                    .id(sid(tag.clone()))
                    .gap_2()
                    .text_xs()
                    .text_color(p.faint)
                    .child(div().flex_1().min_w_0().truncate().child(format!("Discarded draft: {}", target.label)))
                    .child(
                        Button::new(sid(format!("{tag}-restore")))
                            .label("Restore")
                            .xsmall()
                            .ghost()
                            .on_click(cx.listener(move |this, _, _, cx| this.restore_reply_card(&k, &i, cx))),
                    )
                    .into_any_element();
            }
            CardState::Posted | CardState::Pending => {
                let body = if card.body.is_empty() { d.body.clone() } else { card.body.clone() };
                let (badge, note) =
                    match (card.state, &linked) {
                        (CardState::Posted, _) => (state("posted", p.green), None),
                        (_, Some(c)) => {
                            let (badge, why) = super::comments::sync_state(p, c);
                            let note = why.unwrap_or_else(|| {
                                div()
                                    .text_xs()
                                    .text_color(p.muted)
                                    .child("On your pending review; it goes out when you submit your review.")
                            });
                            (badge, Some(note))
                        }
                        (_, None) => (
                            state("sent", p.muted),
                            Some(div().text_xs().text_color(p.muted).child(
                                "No longer in your draft review: it went out with your review, or was removed.",
                            )),
                        ),
                    };
                return frame
                    .child(head(badge))
                    .child(
                        TextView::markdown(sid(format!("{tag}-body")), linked.map(|c| c.body).unwrap_or(body))
                            .selectable(true),
                    )
                    .children(note)
                    .into_any_element();
            }
            CardState::Open => {}
        }

        let input = self.reply_card_input(key, id, &d.body, window, cx);
        let posting = self.reply_cards.posting(key, id);
        let now = own || self.card_posts_now(key, &d.target);
        let tooltip = if now {
            "Posts it on GitHub now"
        } else {
            "Adds it to your pending review on GitHub; it goes out when you submit your review"
        };
        let (k_post, i_post, k_drop, i_drop) = (key.to_string(), id.to_string(), key.to_string(), id.to_string());
        frame
            .child(head(state("draft", p.accent)))
            .child(Textarea::new(&input).small().disabled(posting))
            .when(!card.error.is_empty(), |f| {
                f.child(div().text_xs().text_color(p.red).child(format!("Not posted: {}", short(&card.error, 300))))
            })
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        Button::new(sid(format!("{tag}-post")))
                            .label(if posting { "Posting…" } else { "Post" })
                            .xsmall()
                            .primary()
                            .disabled(posting)
                            .tooltip(tooltip)
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.post_reply_card(&k_post, &i_post, &d, cx)),
                            ),
                    )
                    .child(
                        Button::new(sid(format!("{tag}-discard")))
                            .label("Discard")
                            .xsmall()
                            .ghost()
                            .disabled(posting)
                            .on_click(cx.listener(move |this, _, _, cx| this.discard_reply_card(&k_drop, &i_drop, cx))),
                    ),
            )
            .into_any_element()
    }
}
