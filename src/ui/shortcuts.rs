//! The keyboard shortcuts section of Settings: each shortcut's keys, recording new ones,
//! removing them, going back to the default, and what else uses the same keys.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::theme::*;
use crate::app::Workspace;
use crate::shortcuts::{self, Clash, Shortcut};

impl Workspace {
    /// The hint for a button whose action has a configurable shortcut: its current keys, or
    /// nothing when it has none. Add it with `.children(self.keycap(Shortcut::…))`.
    pub(super) fn keycap(&self, s: Shortcut) -> Option<Div> {
        self.shortcut(s).map(|c| keycap(c.symbols()))
    }

    pub(super) fn render_shortcut_settings(&mut self, p: &Pal, cx: &mut Context<Self>) -> impl IntoElement {
        let bound = shortcuts::all(&self.cfg.shortcuts);
        let mut col = v_flex().gap_3().child(heading(p, "Keyboard shortcuts"));
        for (s, combo) in bound.iter().cloned() {
            let recording = self.recording == Some(s);
            let keys = if recording {
                div().text_color(p.fg).child("Press the keys… Esc cancels")
            } else {
                match &combo {
                    Some(c) => div().font_weight(FontWeight::MEDIUM).text_color(p.fg).child(c.symbols()),
                    None => div().text_color(p.muted).child("None"),
                }
            };
            let clashes = shortcuts::clashes(&bound, s);
            let id = s.id();
            col = col.child(
                v_flex()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(div().flex_1().min_w_0().child(s.label()))
                            .child(keys)
                            .child(
                                div().debug_selector(move || format!("record-{id}")).child(
                                    Button::new(sid(format!("record-{id}")))
                                        .label(if recording { "Cancel" } else { "Record" })
                                        .xsmall()
                                        .ghost()
                                        .tooltip("Press the new key combination next")
                                        .when(recording, |b| b.child(fixed_keycap("escape")))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.record_shortcut((!recording).then_some(s), cx)
                                        })),
                                ),
                            )
                            .child(
                                Button::new(sid(format!("unbind-{id}")))
                                    .label("Remove")
                                    .xsmall()
                                    .ghost()
                                    .disabled(combo.is_none())
                                    .on_click(cx.listener(move |this, _, _, cx| this.set_shortcut(s, None, cx))),
                            )
                            .child(
                                Button::new(sid(format!("reset-{id}")))
                                    .label("Reset")
                                    .xsmall()
                                    .ghost()
                                    .disabled(shortcuts::is_default(&self.cfg.shortcuts, s))
                                    .tooltip(format!("Back to {}", s.default_combo().symbols()))
                                    .on_click(cx.listener(move |this, _, _, cx| this.reset_shortcut(s, cx))),
                            ),
                    )
                    .child(div().text_xs().text_color(p.muted).child(s.about()))
                    .when(!clashes.is_empty(), |d| {
                        let names: Vec<String> = clashes.iter().map(Clash::describe).collect();
                        d.child(
                            div()
                                .debug_selector(move || format!("clash-{id}"))
                                .text_xs()
                                .text_color(p.yellow)
                                .child(format!("Same keys as {}. Only one of them runs.", names.join(", "))),
                        )
                    })
                    .when_some(self.record_note.clone().filter(|_| recording), |d, note| {
                        d.child(div().text_xs().text_color(p.yellow).child(note))
                    }),
            );
        }
        col
    }
}
