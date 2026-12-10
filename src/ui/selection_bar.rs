//! The toolbar over text highlighted in the Overview (see `crate::app::selection`).

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::theme::*;
use crate::app::Workspace;
use crate::shortcuts::Shortcut;

impl Workspace {
    /// The Overview, watched for the presses and releases that highlight text in it, with
    /// the toolbar over what's highlighted.
    pub(super) fn overview_with_selection_bar(
        &mut self,
        p: &Pal,
        body: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let bar = self.selection_bar_shown(window, cx).map(|b| {
            let ask_hint = self.shortcut_hint(Shortcut::AskSession);
            deferred(
                anchored().anchor(Anchor::BottomLeft).position(b.at - point(px(0.), px(6.))).snap_to_window().child(
                    h_flex()
                        .id("selection-bar")
                        .occlude()
                        .gap_0p5()
                        .p_0p5()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(p.border)
                        .bg(p.elevated)
                        .shadow_md()
                        .child(
                            div().debug_selector(|| "selection-ask".into()).child(
                                Button::new("selection-ask")
                                    .label("Ask")
                                    .xsmall()
                                    .ghost()
                                    .tooltip(format!("Ask the review session about this{ask_hint}"))
                                    .children(self.keycap(Shortcut::AskSession))
                                    .on_click(cx.listener(|this, _, window, cx| this.selection_ask(window, cx))),
                            ),
                        )
                        .when(b.can_comment, |d| {
                            d.child(
                                div().debug_selector(|| "selection-comment".into()).child(
                                    Button::new("selection-comment")
                                        .label("Comment")
                                        .xsmall()
                                        .ghost()
                                        .tooltip("Comment on the lines this quotes, or quote it in your review")
                                        .on_click(
                                            cx.listener(|this, _, window, cx| this.selection_comment(window, cx)),
                                        ),
                                ),
                            )
                        })
                        // Pressing a button keeps the selection it acts on.
                        .keep_text_selection("selection-bar-keep"),
                ),
            )
            .with_priority(1)
        });
        div()
            .id("overview-selection")
            .size_full()
            .capture_any_mouse_down(cx.listener(|this, ev: &MouseDownEvent, _, _| {
                if ev.button == MouseButton::Left {
                    this.overview_pressed(ev.position);
                }
            }))
            .capture_any_mouse_up(cx.listener(|this, ev: &MouseUpEvent, window, cx| {
                if ev.button == MouseButton::Left {
                    this.overview_released(ev.position, window, cx);
                }
            }))
            .on_scroll(cx.listener(|this, _: &ScrollEvent, _, cx| this.hide_selection_bar(cx)))
            .child(body)
            .children(bar)
            .into_any_element()
    }
}
