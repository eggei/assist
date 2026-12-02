//! The review session chat on the right.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::theme::*;
use crate::app::{Asked, Pane, Workspace};
use crate::feedback::Block;
use crate::model::Role;
use crate::model::*;

impl Workspace {
    // ---------------- right: the review session ----------------

    pub(super) fn render_session(&mut self, p: &Pal, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = v_flex().size_full().bg(p.panel).border_l_1().border_color(p.border);
        let Some(key) = self.selected.clone() else {
            return panel
                .child(div().p_3().text_color(p.muted).child("The review session for the selected PR shows here."));
        };
        let Some(rec) = self.rec(&key).cloned() else { return panel };
        if rec.chat.len() != self.last_chat_len {
            self.last_chat_len = rec.chat.len();
            self.chat_scroll.scroll_to_bottom();
        }
        let resume = self.resume_command(&key);
        let busy = self.chat_busy.get(&key).cloned();

        let mut msgs =
            v_flex().id("chat").track_scroll(&self.chat_scroll).flex_1().min_h_0().overflow_y_scroll().p_3().gap_3();
        if rec.chat.is_empty() {
            msgs = msgs.child(div().text_xs().text_color(p.muted).child(
                "One session per PR. Questions from walkthrough items and from here all go to it. It answers from Review Assist's briefing and asks Review Assist when it needs to. It can also act on the PR: try \"approve with a short note\" or \"resolve W2\".",
            ));
        }
        let scroll = self.chat_scroll.clone();
        for (i, m) in rec.chat.iter().enumerate() {
            let el = match m.role {
                Role::User => {
                    let ctx = m.context.as_ref().map(|c| {
                        self.find_sel(p, Pane::Chat, &scroll, format!("m-ctx-{i}"), format!("↳ {}", short(c, 60)))
                    });
                    let text = self.find_sel(p, Pane::Chat, &scroll, format!("m-{i}"), m.text.clone());
                    v_flex()
                        .gap_0p5()
                        .items_end()
                        .when_some(ctx, |d, c| d.child(div().text_xs().text_color(p.muted).child(c)))
                        .child(
                            div().max_w(px(330.)).px_2().py_1().rounded(px(6.)).bg(p.accent.opacity(0.18)).child(text),
                        )
                }
                Role::Assistant => v_flex()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .child(div().flex_1().text_xs().text_color(p.muted).child(self.cfg.fast_label()))
                            .child(self.feedback_button(p, &key, Block::Chat(i), cx)),
                    )
                    .child(self.md_view(p, Pane::Chat, &scroll, sid(format!("m-{i}")), &m.text, cx))
                    .children(self.feedback_card(p, &key, &Block::Chat(i), cx)),
                Role::Assist => v_flex()
                    .gap_0p5()
                    .p_2()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(p.yellow.opacity(0.4))
                    .child(
                        h_flex()
                            .child(div().flex_1().text_xs().text_color(p.yellow).child("Review Assist (escalation)"))
                            .child(self.feedback_button(p, &key, Block::Chat(i), cx)),
                    )
                    .child(self.md_view(p, Pane::Chat, &scroll, sid(format!("m-{i}")), &m.text, cx))
                    .children(self.feedback_card(p, &key, &Block::Chat(i), cx)),
                Role::Note => {
                    let text = self.find_sel(p, Pane::Chat, &scroll, format!("m-{i}"), m.text.clone());
                    v_flex().child(div().text_xs().text_color(p.muted).child(text))
                }
            };
            msgs = msgs.child(el);
        }

        let mut pending = v_flex().gap_1();
        for a in rec
            .actions
            .iter()
            // A line comment that couldn't go in the draft shows why here, since the
            // session's answer already said it added it.
            .filter(|a| {
                a.status == ActionStatus::Pending
                    || (a.status == ActionStatus::Failed && (a.is_remote() || a.kind == ActionKind::LineComment))
            })
            .rev()
            .take(6)
        {
            let (k1, id1, k2, id2) = (key.clone(), a.id.clone(), key.clone(), a.id.clone());
            let sending = a.error == "Sending…";
            pending = pending.child(
                v_flex()
                    .p_2()
                    .gap_1()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(if a.status == ActionStatus::Failed {
                        p.red.opacity(0.5)
                    } else {
                        p.yellow.opacity(0.5)
                    })
                    .child(div().text_xs().text_color(p.muted).child(if a.status == ActionStatus::Failed {
                        "Action failed"
                    } else {
                        "Proposed action · needs your OK"
                    }))
                    .child(div().child(sel(format!("proposed-{}", a.id), a.describe())))
                    .when(a.kind == ActionKind::SetDescription || a.body.len() > 90, |d| {
                        d.child(div().text_xs().text_color(p.muted).child(short(&a.body, 400)))
                    })
                    .when(a.status == ActionStatus::Failed, |d| {
                        d.child(div().text_xs().text_color(p.red).child(short(&a.error, 200)))
                    })
                    .child(
                        h_flex()
                            .gap_1()
                            .when(a.status == ActionStatus::Pending, |d| {
                                d.child(
                                    Button::new(sid(format!("ok-{}", a.id)))
                                        .label(if sending { "Sending…" } else { "Confirm" })
                                        .xsmall()
                                        .primary()
                                        .disabled(sending)
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| this.apply_action(&k1, &id1, true, cx)),
                                        ),
                                )
                            })
                            .child(
                                Button::new(sid(format!("no-{}", a.id)))
                                    .label(if a.status == ActionStatus::Failed { "Dismiss" } else { "Reject" })
                                    .xsmall()
                                    .ghost()
                                    .disabled(sending)
                                    .on_click(cx.listener(move |this, _, _, cx| this.reject_action(&k2, &id2, cx))),
                            ),
                    ),
            );
        }

        panel
            .child(
                h_flex()
                    .h(px(36.))
                    .px_3()
                    .justify_between()
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        h_flex()
                            .gap_2()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child("Review session"))
                            .child(div().text_xs().text_color(p.muted).child(format!("{} · escalates to Review Assist", self.cfg.fast_label()))),
                    )
                    .when_some(resume, |d, cmd| {
                        let k = key.clone();
                        d.child(
                            h_flex()
                                .gap_1()
                                .child(
                                    Button::new("open-claude-code")
                                        .label("Open in Claude Code")
                                        .xsmall()
                                        .primary()
                                        .tooltip("Continues this exact session in your terminal app, with your own skills, tools and permission prompts")
                                        .on_click(cx.listener(move |this, _, _, cx| this.open_in_claude_code(&k, cx))),
                                )
                                .child(
                                    Button::new("copy-resume")
                                        .label("Copy cmd")
                                        .xsmall()
                                        .ghost()
                                        .tooltip("Copies `claude --resume <session>` to run it yourself")
                                        .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(cmd.clone()))),
                                ),
                        )
                    }),
            )
            .children(self.render_find_bar(p, Pane::Chat, cx))
            .child(msgs)
            .child(
                v_flex()
                    .p_2()
                    .gap_2()
                    .border_t_1()
                    .border_color(p.border)
                    .child(pending)
                    .when_some(busy, |d, b| {
                        let k = key.clone();
                        d.child(
                            h_flex()
                                .gap_2()
                                .child(div().flex_1().text_xs().text_color(p.yellow).child(b))
                                .child(
                                    Button::new("stop-chat")
                                        .label("Stop")
                                        .xsmall()
                                        .ghost()
                                        .on_click(cx.listener(move |this, _, _, cx| this.stop_chat(&k, cx))),
                                ),
                        )
                    })
                    .child(
                        h_flex().gap_1().child(div().flex_1().child(Input::new(&self.chat_input))).when(
                            rec.review.is_some(),
                            |d| {
                                let k = key.clone();
                                d.child(
                                    Button::new("chat-claude-code")
                                        .label("Claude Code")
                                        .xsmall()
                                        .ghost()
                                        .tooltip("Asks this in Claude Code in your terminal: the same session, with your skills and tools. Empty opens the session.")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            let input = this.chat_input.clone();
                                            let text = input.read(cx).value().to_string();
                                            input.update(cx, |s, cx| s.clean(window, cx));
                                            this.ask_in_claude_code(&k, text, Asked::Chat, cx);
                                        })),
                                )
                            },
                        ),
                    ),
            )
    }
}
