//! The review session chat on the right.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::theme::*;
use crate::app::{Pane, Part, Workspace, shortcuts};
use crate::feedback::Block;
use crate::model::Role;
use crate::model::*;
use crate::shortcuts::Shortcut;

impl Workspace {
    /// Under an answer: what Claude tried to run and wasn't allowed to, and a way to go on
    /// in Claude Code, where it can ask for permission.
    fn render_denied(
        &mut self,
        p: &Pal,
        key: &str,
        i: usize,
        denied: &[String],
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        use gpui_kit::component::ActiveTheme as _;
        let k = key.to_string();
        let mono = cx.theme().mono_font_family.clone();
        v_flex()
            .debug_selector(move || format!("denied-{i}"))
            .mt_1()
            .gap_1()
            .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(p.yellow).child("Claude wasn't allowed to run:"))
            .children(denied.iter().enumerate().map(|(j, d)| {
                div()
                    .text_xs()
                    .text_color(p.muted)
                    .font_family(mono.clone())
                    .child(sel(format!("denied-{i}-{j}"), d.clone()))
            }))
            .child(
                h_flex().debug_selector(move || format!("denied-continue-{i}")).child(
                    Button::new(sid(format!("denied-continue-{i}")))
                        .label("Continue in Claude Code")
                        .xsmall()
                        .outline()
                        .tooltip("Opens this session in your terminal app, where Claude Code can ask you before it runs these")
                        .on_click(cx.listener(move |this, _, _, cx| this.open_in_claude_code(&k, cx))),
                ),
            )
    }

    // ---------------- right: the review session ----------------

    /// The review session's messages, drawn in a view of their own (see `parts`): typing in
    /// the box below doesn't draw them again.
    pub(super) fn render_chat_log(&mut self, p: &Pal, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(key) = self.selected.clone() else { return div().into_any_element() };
        // Only what the messages need: the record also holds the review and the walkthroughs.
        let Some((chat, repo, stacked, reviewed)) = self
            .rec(&key)
            .map(|r| (r.chat.clone(), r.info.repo_name.clone(), r.info.stack.is_some(), r.review.is_some()))
        else {
            return div().into_any_element();
        };
        if chat.len() != self.last_chat_len {
            self.last_chat_len = chat.len();
            self.chat_scroll.scroll_to_bottom();
        }
        let stream = self.chat_stream.get(&key).map(|s| (s.role, s.text.clone()));
        // Follow an answer while it's written, unless you scrolled up to read.
        if stream.is_some() && -self.chat_scroll.offset().y >= self.chat_scroll.max_offset().y - px(48.) {
            self.chat_scroll.scroll_to_bottom();
        }

        let mut msgs =
            v_flex().id("chat").track_scroll(&self.chat_scroll).size_full().overflow_y_scroll().p_3().gap_3();
        if chat.is_empty() {
            msgs = msgs.child(div().text_xs().text_color(p.muted).child(
                "Ask anything about this PR. It can also act on it, for example “approve with a short note” or “resolve W2”.",
            ));
            if reviewed {
                let mut list = v_flex().gap_1().child(div().text_xs().text_color(p.faint).child("Try asking"));
                for (i, q) in suggestions(stacked).into_iter().enumerate() {
                    list = list.child(
                        div()
                            .id(sid(format!("suggest-{i}")))
                            .px_2()
                            .py_1()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(p.border)
                            .text_sm()
                            .text_color(p.body)
                            .cursor_pointer()
                            .hover(|d| d.bg(p.elevated))
                            .child(q)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.chat_input.update(cx, |s, cx| s.set_value(q, window, cx));
                                let focus = this.chat_input.read(cx).focus_handle(cx);
                                window.focus(&focus, cx);
                            })),
                    );
                }
                msgs = msgs.child(list);
            }
        }
        let scroll = self.chat_scroll.clone();
        for (i, m) in chat.iter().enumerate() {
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
                        .child(div().max_w(px(330.)).px_2().py_1().rounded(px(6.)).bg(p.elevated).child(text))
                }
                Role::Assistant => v_flex()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .child(div().flex_1().text_xs().text_color(p.muted).child("Assist"))
                            .child(self.feedback_button(p, &key, Block::Chat(i), cx)),
                    )
                    .children(self.chat_answer(p, &key, i, m, &scroll, &repo, window, cx))
                    .children(self.feedback_card(p, &key, &Block::Chat(i), cx)),
                // A different speaker: a thin rule on the left marks it.
                Role::Assist => v_flex()
                    .gap_0p5()
                    .pl(px(12.))
                    .border_l_2()
                    .border_color(p.border)
                    .child(
                        h_flex()
                            .child(div().flex_1().text_xs().text_color(p.muted).child("Review Assist"))
                            .child(self.feedback_button(p, &key, Block::Chat(i), cx)),
                    )
                    .children(self.chat_answer(p, &key, i, m, &scroll, &repo, window, cx))
                    .children(self.feedback_card(p, &key, &Block::Chat(i), cx)),
                Role::Note => {
                    let text = self.find_sel(p, Pane::Chat, &scroll, format!("m-{i}"), m.text.clone());
                    v_flex().child(div().text_xs().text_color(p.muted).child(text))
                }
            };
            let el = if m.denied.is_empty() { el } else { el.child(self.render_denied(p, &key, i, &m.denied, cx)) };
            msgs = msgs.child(el);
        }
        if let Some((role, text)) = stream {
            // The id the finished answer gets, so it takes over without a redraw.
            let id = sid(format!("m-{}", chat.len()));
            let body = if text.is_empty() {
                div()
                    .debug_selector(|| "chat-typing".into())
                    .text_xs()
                    .text_color(p.muted)
                    .child("● ● ●")
                    .with_animation(
                        "chat-typing",
                        Animation::new(std::time::Duration::from_millis(1400))
                            .repeat()
                            .with_easing(pulsating_between(0.35, 1.)),
                        |d, t| d.opacity(t),
                    )
                    .into_any_element()
            } else {
                self.md_view_with_prs(p, Pane::Chat, &scroll, id, &text, &repo, cx).into_any_element()
            };
            let who = div().text_xs().text_color(p.muted);
            msgs = msgs.child(match role {
                Role::Assist => v_flex()
                    .gap_0p5()
                    .pl(px(12.))
                    .border_l_2()
                    .border_color(p.border)
                    .child(who.child("Review Assist"))
                    .child(body),
                _ => v_flex().gap_0p5().child(who.child("Assist")).child(body),
            });
        }
        msgs.into_any_element()
    }

    pub(super) fn render_session(&mut self, p: &Pal, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = v_flex().size_full().bg(p.panel).border_l_1().border_color(p.border);
        let Some(key) = self.selected.clone() else {
            return panel
                .child(div().p_3().text_color(p.muted).child("The review session for the selected PR shows here."));
        };
        // This is drawn on every key typed in the box, so it copies only what it shows.
        let Some(rec) = self.rec(&key) else { return panel };
        let has_review = rec.review.is_some();
        let actions: Vec<PrAction> = rec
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
            .cloned()
            .collect();
        let resume = self.resume_command(&key);
        let busy = self.chat_busy.get(&key).cloned();
        let msgs = self.part_element(Part::ChatLog, cx);
        let quote = self.shortcut(Shortcut::AskSession).map(|c| c.symbols());

        let mut pending = v_flex().gap_1();
        for a in &actions {
            let (k1, id1, k2, id2) = (key.clone(), a.id.clone(), key.clone(), a.id.clone());
            let sending = a.error == "Sending…";
            pending = pending.child(
                v_flex()
                    .p_2()
                    .gap_1()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(if a.status == ActionStatus::Failed { p.red.opacity(0.5) } else { p.border })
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
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Review session"))
                    .when_some(resume, |d, cmd| {
                        let k = key.clone();
                        d.child(
                            h_flex()
                                .gap_1()
                                .child(
                                    Button::new("open-claude-code")
                                        .icon(gpui_kit::assets::IconName::SquareTerminal)
                                        .label("Open in Claude Code")
                                        .xsmall()
                                        .outline()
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
                                .child(div().flex_1().text_xs().text_color(p.muted).child(b))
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
                        h_flex()
                            .gap_1()
                            .child(
                                div()
                                    .flex_1()
                                    .key_context(shortcuts::SESSION_INPUT)
                                    .child(Textarea::new(&self.chat_input)),
                            )
                            .when(has_review, |d| {
                                d.child(
                                    Button::new("chat-claude-code")
                                        .icon(gpui_kit::assets::IconName::SquareTerminal)
                                        .label("Claude Code")
                                        .xsmall()
                                        .ghost()
                                        .tooltip(format!("Asks this in Claude Code in your terminal: the same session, with your skills and tools. Empty opens the session.{}", self.shortcut_hint(Shortcut::AskInClaudeCode)))
                                        .children(self.keycap(Shortcut::AskInClaudeCode))
                                        .on_click(cx.listener(|this, _, window, cx| this.chat_ask_in_claude_code(window, cx))),
                                )
                            }),
                    )
                    .when_some(quote, |d, q| {
                        d.child(
                            div()
                                .debug_selector(|| "composer-hints".into())
                                .text_xs()
                                .text_color(p.faint)
                                .child(format!("{q} quotes a selection")),
                        )
                    }),
            )
    }
}

/// Questions to start a review session with. A PR in a stack gets ones about its place.
pub(crate) fn suggestions(stacked: bool) -> Vec<&'static str> {
    if stacked {
        vec![
            "How does this PR fit the stack?",
            "What here do the PRs above it rely on?",
            "Which PR should I review next?",
        ]
    } else {
        vec![
            "Walk me through the riskiest change",
            "How do the new parts fit the existing code?",
            "What would you test by hand?",
        ]
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_stacked_pr_gets_questions_about_its_place() {
        let stacked = super::suggestions(true);
        assert!(stacked.iter().any(|q| q.contains("stack")));
        assert!(stacked.iter().any(|q| q.contains("next")));
        assert!(super::suggestions(false).iter().all(|q| !q.contains("stack")));
    }

    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use gpui_kit::{AppContext as _, Entity, Focusable as _, TestAppContext, VisualTestContext};

    use crate::app::{Part, Tab, Workspace};
    use crate::model::*;

    fn draw(cx: &mut VisualTestContext) {
        for _ in 0..2 {
            cx.update(|w, cx| {
                let _ = w.draw(cx);
            });
        }
    }

    /// The real workspace in a test window, on a kept PR with a chat, the chat box focused
    /// and the parts drawn only when they change, as in the app.
    fn typing_on(cx: &mut TestAppContext, number: u64) -> (Entity<Workspace>, VisualTestContext, String) {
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
        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        let mut rec = crate::actions::tests::reviewed();
        rec.info.number = Some(number);
        rec.kept = true;
        rec.chat.push(ChatMsg::new(Role::User, "What does it change?", None));
        rec.chat.push(ChatMsg::new(Role::Assistant, "It **renames** a field, see #12.", None));
        let key = rec.info.key();
        let k = key.clone();
        vcx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                ws.parts.cache = true;
                ws.prs.insert(k.clone(), rec);
                ws.selected = Some(k);
                ws.tab = Tab::Walkthrough;
                let focus = ws.chat_input.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
            })
        });
        draw(&mut vcx);
        (ws, vcx, key)
    }

    /// How many times the list, the PR and the chat's messages were drawn.
    fn draws(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<usize> {
        ws.read_with(cx, |ws, cx| {
            [Part::Sidebar, Part::Center, Part::ChatLog].iter().map(|p| ws.parts.views[p].read(cx).draws).collect()
        })
    }

    /// Each key typed used to draw the whole window again: the list, the PR and every message.
    #[gpui::test]
    fn typing_in_the_chat_box_draws_only_the_box(cx: &mut TestAppContext) {
        let (ws, mut cx, _) = typing_on(cx, 7_201);
        // GPUI draws the whole window once when the keyboard takes over from the mouse.
        cx.simulate_input("W");
        draw(&mut cx);
        let before = draws(&ws, &mut cx);
        assert!(before.iter().all(|&n| n > 0), "{before:?}");
        for c in ["h", "y", "?"] {
            cx.simulate_input(c);
            draw(&mut cx);
        }
        assert_eq!(draws(&ws, &mut cx), before);
        assert_eq!(ws.read_with(&cx, |ws, cx| ws.chat_input.read(cx).value().to_string()), "Why?");

        // A change to the workspace draws them all again.
        cx.update(|_, cx| ws.update(cx, |_, cx| cx.notify()));
        draw(&mut cx);
        let after = draws(&ws, &mut cx);
        assert!(after.iter().zip(&before).all(|(a, b)| a > b), "{before:?} -> {after:?}");
    }

    /// What's typed is written once typing pauses, off the main thread, not on each key.
    #[gpui::test]
    fn typing_saves_the_text_once_it_pauses(cx: &mut TestAppContext) {
        let (_ws, mut cx, key) = typing_on(cx, 7_202);
        let file = crate::config::home().join("prs").join(format!("{key}.json"));
        let _ = std::fs::remove_file(&file);
        for c in ["a", "b", "c"] {
            cx.simulate_input(c);
            draw(&mut cx);
            cx.executor().advance_clock(Duration::from_millis(500));
            cx.run_until_parked();
        }
        assert!(!file.exists(), "saved while typing");
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        let saved: PrRecord = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(saved.unsent.chat, "abc");
    }
}
