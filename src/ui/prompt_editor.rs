//! The prompt editor, shown in place of the PR.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::theme::*;
use crate::app::Workspace;
use crate::prompts;

/// One step of the flow strip: a prompt, or what happens between prompts.
enum Step {
    Prompt(&'static str),
    Note(&'static str),
}

impl Workspace {
    // ---------------- center: prompt editor ----------------

    pub(super) fn render_prompts(&mut self, p: &Pal, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let key = self.prompt_key;
        let def = prompts::def(key);
        let editor = self.prompt_editor(key, window, cx);
        let current = editor.read(cx).value().to_string();
        let unsaved = current != self.cfg.prompt(key);
        let missing = prompts::missing(&current, def.required);
        // Development only: the prompt's feedback guidance in place of its template.
        let guidance = self.fb.show_guidance && crate::feedback::TARGETS.contains(&key);

        // Left: the prompts as a tree, one group per Claude session.
        let mut list = v_flex().w(px(250.)).flex_none().h_full().py_2().gap_0p5().border_r_1().border_color(p.border);
        let fix = format!("{} · {}", crate::app::FIX_MODEL, crate::app::FIX_EFFORT);
        let groups: [(&[&str], _, _); 3] = [
            (&[prompts::REVIEW], "Review", self.cfg.assist_label()),
            (&[prompts::SESSION_SYSTEM], "Questions", self.cfg.fast_label()),
            (&[prompts::FIX_CI, prompts::FIX_COMMENT, prompts::BABYSIT], "Your PRs", fix),
        ];
        for (n, (roots, label, model)) in groups.into_iter().enumerate() {
            list = list.child(
                h_flex()
                    .px_3()
                    .pt(px(if n == 0 { 4. } else { 14. }))
                    .pb_1()
                    .justify_between()
                    .text_xs()
                    .text_color(p.muted)
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(format!("{} · {label}", n + 1)))
                    .child(model),
            );
            let members = roots
                .iter()
                .flat_map(|&root| prompts::DEFS.iter().filter(move |d| d.key == root || d.parent == Some(root)));
            for d in members {
                let child = d.parent.is_some();
                let active = d.key == key;
                let k = d.key;
                list = list.child(
                    h_flex()
                        .id(sid(format!("prompt-{}", d.key)))
                        .mx_1()
                        .px_2()
                        .py_1p5()
                        .gap_2()
                        .rounded(px(4.))
                        .cursor_pointer()
                        .when(active, |e| e.bg(p.selected))
                        .when(!active, |e| e.hover(|s| s.bg(p.hover)))
                        .when(child, |e| e.pl(px(22.)).child(div().text_color(p.muted).child("↳")))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .when(!child, |e| e.font_weight(FontWeight::SEMIBOLD))
                                .child(d.name),
                        )
                        .when(self.cfg.is_prompt_edited(d.key), |e| e.child(state("edited", p.yellow)))
                        // Development-only prompt feedback: left as it is, it goes before release.
                        .when(self.cfg.guidance.contains_key(d.key), |e| e.child(chip("guided", p.accent)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.prompt_key = k;
                            cx.notify();
                        })),
                );
            }
        }

        let mono = cx.theme().mono_font_family.clone();
        let mut vars = v_flex().gap_1();
        for (name, what) in def.vars {
            vars = vars.child(
                h_flex()
                    .gap_2()
                    .text_xs()
                    .child(
                        div().flex_none().font_family(mono.clone()).text_color(p.fg).child(format!("{{{{{name}}}}}")),
                    )
                    .child(div().text_color(p.muted).child(*what)),
            );
        }

        let body = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .p_4()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(def.name))
                    .when(self.cfg.is_prompt_edited(key), |d| d.child(state("edited", p.yellow)))
                    .when(unsaved, |d| d.child(state("unsaved", p.fg)))
                    .child(div().flex_1())
                    .children(self.guidance_switch(p, key, cx)),
            )
            .child(div().text_xs().text_color(p.muted).child(def.about))
            .when_some(def.parent, |d, parent| {
                d.child(
                    div()
                        .text_xs()
                        .text_color(p.muted)
                        .child(format!("Part of: {} (sent in the same Claude session)", prompts::def(parent).name)),
                )
            })
            .when(guidance, |d| d.child(self.render_guidance(p, key, window, cx)))
            .when(!guidance && !def.vars.is_empty(), |d| d.child(heading(p, "Values")).child(vars))
            .when(!guidance, |d| d.child(div().flex_1().min_h_0().child(Textarea::new(&editor).h_full())))
            .when(!guidance && !missing.is_empty(), |d| {
                let names = missing.iter().map(|m| format!("{{{{{m}}}}}")).collect::<Vec<_>>().join(", ");
                d.child(
                    div()
                        .text_xs()
                        .text_color(p.yellow)
                        .child(format!("This prompt doesn't use {names}. assist will add it at the end.")),
                )
            })
            .when(!guidance, |d| {
                d.child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("save-prompt")
                                .label("Save")
                                .small()
                                .primary()
                                .disabled(!unsaved)
                                .on_click(cx.listener(move |this, _, window, cx| this.save_prompt(key, window, cx))),
                        )
                        .child(
                            Button::new("reset-prompt")
                                .label("Reset to default")
                                .small()
                                .ghost()
                                .disabled(!self.cfg.is_prompt_edited(key) && !unsaved)
                                .on_click(cx.listener(move |this, _, window, cx| this.reset_prompt(key, window, cx))),
                        )
                        .child(div().flex_1())
                        .child(
                            div()
                                .text_xs()
                                .text_color(p.muted)
                                .child("Output formats are fixed. Saved to config.toml."),
                        ),
                )
            });

        v_flex()
            .size_full()
            .child(self.render_prompt_flow(p, key, cx))
            .child(h_flex().flex_1().min_h_0().child(list).child(body))
    }

    /// How the prompts connect, left to right. Click a step to open its prompt.
    fn render_prompt_flow(&self, p: &Pal, active: &'static str, cx: &mut Context<Self>) -> impl IntoElement {
        let steps = [
            Step::Note("You click Review"),
            Step::Prompt(prompts::REVIEW),
            Step::Note("result becomes the"),
            Step::Prompt(prompts::BRIEFING),
            Step::Note("first message of the"),
            Step::Prompt(prompts::SESSION_SYSTEM),
            Step::Note("stuck? sends an"),
            Step::Prompt(prompts::ESCALATION),
            Step::Note("to Review Assist, whose answer comes back as the"),
            Step::Prompt(prompts::RELAY),
        ];
        let mut row = h_flex()
            .flex_wrap()
            .gap_x_2()
            .gap_y_1()
            .px_4()
            .py_2()
            .text_xs()
            .border_b_1()
            .border_color(p.border)
            .bg(p.panel);
        for step in steps {
            row = match step {
                Step::Note(text) => row.child(div().text_color(p.muted).child(format!("{text} →"))),
                Step::Prompt(k) => {
                    let selected = k == active;
                    row.child(
                        div()
                            .id(sid(format!("flow-{k}")))
                            .px_2()
                            .py_0p5()
                            .rounded(px(4.))
                            .border_1()
                            .cursor_pointer()
                            .border_color(if selected { p.fg } else { p.border })
                            .when(selected, |d| d.bg(p.selected))
                            .hover(|s| s.bg(p.hover))
                            .child(prompts::def(k).name)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.prompt_key = k;
                                cx.notify();
                            })),
                    )
                }
            };
        }
        row
    }
}
