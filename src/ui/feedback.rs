//! Prompt feedback (development only, see `crate::feedback`): the feedback button on text an
//! agent wrote, the card under it, and each prompt's guidance in the prompt editor.

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::theme::*;
use crate::app::Workspace;
use crate::feedback::{self, Block, Outcome};
use crate::prompts;

impl Workspace {
    /// A small "feedback" link for a block an agent wrote. Highlight part of the block first
    /// to point at it; pressing the link keeps the highlight so it can be quoted.
    pub(super) fn feedback_button(&self, p: &Pal, key: &str, block: Block, cx: &mut Context<Self>) -> AnyElement {
        let id = block.id();
        let k = key.to_string();
        div()
            .id(sid(format!("fb-{id}")))
            .flex_none()
            .px_1()
            .text_xs()
            .text_color(p.muted.opacity(0.7))
            .cursor_pointer()
            .hover(|s| s.text_color(p.accent))
            .child("feedback")
            .debug_selector({
                let id = id.clone();
                move || format!("fb-{id}")
            })
            .keep_text_selection(sid(format!("fb-keep-{id}")))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.open_feedback(&k, block.clone(), window, cx)
            }))
            .into_any_element()
    }

    /// Under a block: the feedback box while you write, then the improver's answer.
    pub(super) fn feedback_card(
        &self,
        p: &Pal,
        key: &str,
        block: &Block,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let card = || {
            v_flex()
                .id(sid(format!("fb-card-{}", block.id())))
                .gap_2()
                .p_2()
                .rounded(px(6.))
                .border_1()
                .border_color(p.accent.opacity(0.5))
                .bg(p.elevated)
                .text_sm()
                .on_click(|_, _, cx| cx.stop_propagation())
        };
        let rec = self.rec(key)?;
        if self.fb.is_drafting(key, block) {
            let d = self.fb.draft.as_ref()?;
            let source = prompts::def(block.source(rec)).name;
            return Some(
                card()
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.muted)
                            .child(format!("Feedback on the {} · tunes the {source} prompt", block.label().to_lowercase())),
                    )
                    .child(if d.quote.is_empty() {
                        div().text_xs().text_color(p.muted).child("About the whole block. Highlight text before pressing feedback to point at part of it.")
                    } else {
                        div()
                            .pl_2()
                            .border_l_2()
                            .border_color(p.accent)
                            .text_xs()
                            .child(sel(format!("fb-quote-{}", block.id()), format!("“{}”", short(&d.quote, 400))))
                    })
                    .child(Textarea::new(&d.input))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("fb-send")
                                    .label("Send feedback")
                                    .xsmall()
                                    .primary()
                                    .on_click(cx.listener(|this, _, _, cx| this.send_feedback(cx))),
                            )
                            .child(
                                Button::new("fb-cancel")
                                    .label("Cancel")
                                    .xsmall()
                                    .ghost()
                                    .on_click(cx.listener(|this, _, _, cx| this.close_feedback(cx))),
                            )
                            .child(div().flex_1().text_xs().text_color(p.muted).child(format!(
                                "{} works out why the prompt wrote this, then adjusts it a little or keeps your note until more like it comes in.",
                                self.cfg.assist_model
                            ))),
                    )
                    .into_any_element(),
            );
        }
        let f = self.fb.shown_for(key, block)?;
        let (word, color) = match f.outcome {
            Outcome::Thinking => ("thinking…", p.yellow),
            Outcome::Applied => ("prompt updated", p.green),
            Outcome::Held => ("kept in the log", p.blue),
            Outcome::Failed => ("failed", p.red),
        };
        let undo = f.version.clone().filter(|(prompt, n)| self.fb.store.current_n(prompt) == *n);
        let open = f.version.as_ref().and_then(|(prompt, _)| feedback::TARGETS.iter().copied().find(|k| k == prompt));
        Some(
            card()
                .child(
                    h_flex()
                        .gap_2()
                        .text_xs()
                        .child(div().text_color(p.muted).child(format!("Feedback {}", f.id)))
                        .child(chip(word, color))
                        .child(div().flex_1())
                        .child(
                            div()
                                .id("fb-dismiss")
                                .cursor_pointer()
                                .text_color(p.muted)
                                .hover(|s| s.text_color(p.fg))
                                .child("×")
                                .on_click(cx.listener(|this, _, _, cx| this.close_feedback(cx))),
                        ),
                )
                .when(f.outcome == Outcome::Thinking, |d| {
                    d.child(
                        div()
                            .text_xs()
                            .text_color(p.muted)
                            .child("Working out why the prompt wrote this. Usually under a minute."),
                    )
                })
                .when(!f.reply.is_empty(), |d| d.child(sel(format!("fb-reply-{}", f.id), f.reply.clone())))
                .when_some(f.version.clone(), |d, (prompt, n)| {
                    d.child(
                        h_flex()
                            .gap_2()
                            .text_xs()
                            .child(div().text_color(p.muted).child(format!(
                                "{} guidance is now version {n}. It applies from the next run.",
                                prompts::def(&prompt).name
                            )))
                            .when_some(undo, |d, (prompt, n)| {
                                d.child(Button::new("fb-undo").label("Undo").xsmall().ghost().on_click(
                                    cx.listener(move |this, _, _, cx| this.restore_guidance(&prompt, n - 1, cx)),
                                ))
                            })
                            .when_some(open, |d, k| {
                                d.child(
                                    Button::new("fb-open")
                                        .label("See guidance")
                                        .xsmall()
                                        .ghost()
                                        .on_click(cx.listener(move |this, _, _, cx| this.open_guidance(k, cx))),
                                )
                            }),
                    )
                })
                .into_any_element(),
        )
    }

    /// The prompt editor's switch between a prompt's template and its guidance.
    pub(super) fn guidance_switch(&self, p: &Pal, key: &'static str, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !feedback::TARGETS.contains(&key) {
            return None;
        }
        let n = self.fb.store.current_n(key);
        let has = !self.fb.store.current(key).trim().is_empty();
        let tab = |id: &'static str, label: String, on: bool, guidance: bool| {
            div()
                .id(id)
                .px_2()
                .py_0p5()
                .rounded(px(4.))
                .cursor_pointer()
                .text_xs()
                .border_1()
                .border_color(if on { p.accent } else { p.border })
                .when(on, |d| d.bg(p.selected))
                .hover(|s| s.bg(p.hover))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.fb.show_guidance = guidance;
                    cx.notify();
                }))
        };
        let on = self.fb.show_guidance;
        Some(
            h_flex()
                .gap_1()
                .child(tab("tab-template", "Template".into(), !on, false))
                .child(tab("tab-guidance", if has { format!("Guidance · v{n}") } else { "Guidance".into() }, on, true))
                .into_any_element(),
        )
    }

    /// A prompt's guidance: the text sent after the template, its versions and the feedback
    /// that shaped it.
    pub(super) fn render_guidance(
        &mut self,
        p: &Pal,
        key: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let editor = self.guidance_editor(key, window, cx);
        let current = self.fb.store.current(key).to_string();
        let unsaved = editor.read(cx).value().trim() != current.trim();
        let now = self.fb.store.current_n(key);

        let mut versions = v_flex().gap_1();
        let mut rows: Vec<(u32, String, String)> = self
            .fb
            .store
            .history(key)
            .iter()
            .map(|v| (v.n, v.at.with_timezone(&chrono::Local).format("%b %d %H:%M").to_string(), v.why.clone()))
            .collect();
        rows.push((0, String::new(), "No guidance: the bare template".into()));
        for (n, at, why) in rows {
            versions = versions.child(
                h_flex()
                    .gap_2()
                    .text_xs()
                    .child(div().w(px(28.)).flex_none().font_weight(FontWeight::SEMIBOLD).child(format!("v{n}")))
                    .child(div().w(px(90.)).flex_none().text_color(p.muted).child(at))
                    .child(div().flex_1().min_w_0().child(sel(format!("gv-{key}-{n}"), why)))
                    .child(if n == now {
                        chip("current", p.green).into_any_element()
                    } else {
                        Button::new(sid(format!("restore-{key}-{n}")))
                            .label("Restore")
                            .xsmall()
                            .ghost()
                            .on_click(cx.listener(move |this, _, _, cx| this.restore_guidance(key, n, cx)))
                            .into_any_element()
                    }),
            );
        }

        let mut log = v_flex().gap_2();
        let entries: Vec<_> = self
            .fb
            .store
            .feedback
            .iter()
            .rev()
            .filter(|f| f.source == key || f.version.as_ref().is_some_and(|(p, _)| p == key))
            .collect();
        if entries.is_empty() {
            log = log.child(
                div()
                    .text_xs()
                    .text_color(p.muted)
                    .child("None yet. Press feedback next to text this prompt produced (verdict, walkthrough items, chat answers…)."),
            );
        }
        for f in entries {
            let (word, color) = match f.outcome {
                Outcome::Thinking => ("thinking…".to_string(), p.yellow),
                Outcome::Applied => {
                    (f.version.as_ref().map(|(_, n)| format!("→ v{n}")).unwrap_or_else(|| "applied".into()), p.green)
                }
                Outcome::Held => ("held".to_string(), p.blue),
                Outcome::Failed => ("failed".to_string(), p.red),
            };
            log = log.child(
                v_flex()
                    .gap_0p5()
                    .p_2()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(p.border)
                    .text_xs()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(f.id.clone()))
                            .child(chip(word, color))
                            .child(div().flex_1().min_w_0().truncate().text_color(p.muted).child(format!(
                                "{} · {} · {}",
                                f.block,
                                short(&f.pr_title, 50),
                                f.at.with_timezone(&chrono::Local).format("%b %d %H:%M")
                            ))),
                    )
                    .when(!f.quote.is_empty(), |d| {
                        d.child(
                            div()
                                .pl_2()
                                .border_l_2()
                                .border_color(p.border)
                                .text_color(p.muted)
                                .child(sel(format!("fq-{}", f.id), format!("“{}”", short(&f.quote, 300)))),
                        )
                    })
                    .child(sel(format!("fc-{}", f.id), format!("You: {}", f.comment)))
                    .when(!f.reply.is_empty(), |d| {
                        d.child(sel(format!("fr-{}", f.id), format!("Improver: {}", f.reply)))
                    })
                    .when(!f.diagnosis.is_empty(), |d| {
                        d.child(
                            div()
                                .text_color(p.muted)
                                .child(sel(format!("fd-{}", f.id), format!("Why: {}", f.diagnosis))),
                        )
                    }),
            );
        }

        v_flex()
            .id("guidance")
            .flex_1()
            .min_h_0()
            .gap_3()
            .overflow_y_scroll()
            .child(div().text_xs().text_color(p.muted).child(
                "Sent after the template on every run of this prompt. Feedback adds to it a little at a time; you can also edit it by hand. Each change is a version you can go back to. Development only: fold what works into the default prompt before release.",
            ))
            .child(div().h(px(220.)).flex_none().child(Textarea::new(&editor).h_full()))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("save-guidance")
                            .label("Save as new version")
                            .small()
                            .primary()
                            .disabled(!unsaved)
                            .on_click(cx.listener(move |this, _, window, cx| this.save_guidance(key, window, cx))),
                    )
                    .child(div().text_xs().text_color(p.muted).child(format!("Saved to {}", feedback::path().display()))),
            )
            .child(section_label(p, "VERSIONS"))
            .child(versions)
            .child(section_label(p, "FEEDBACK"))
            .child(log)
            .into_any_element()
    }
}
