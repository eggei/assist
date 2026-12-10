//! What Claude may do in the runs you start: the first-launch screen that asks, and the
//! Settings section that changes it.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::radio::Radio;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::theme::*;
use crate::app::Workspace;
use crate::permissions::AgentPermissions;

/// Runs that follow the level, for the intro text.
const WHICH_RUNS: &str = "This applies to the runs you start: answers in the review session, the questions it hands \
     to Review Assist, and the CI babysitter on your own PRs. Reviews and walkthroughs assist starts on its own \
     are always read-only.";

impl Workspace {
    /// The three levels, each with what it allows and what to watch out for. `picked` is
    /// checked; a click calls `pick`. `prefix` keeps the ids of the two places apart.
    fn permission_choices(
        &self,
        p: &Pal,
        prefix: &'static str,
        picked: Option<AgentPermissions>,
        pick: impl Fn(&mut Workspace, AgentPermissions, &mut Context<Workspace>) + Clone + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        let mono = cx.theme().mono_font_family.clone();
        let mut list = v_flex().gap_4();
        for level in AgentPermissions::ALL {
            let id = format!("{prefix}-{}", level.key());
            let ws = cx.entity().downgrade();
            let pick = pick.clone();
            let warning_color = if level == AgentPermissions::Full { p.red } else { p.yellow };
            list = list.child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .debug_selector({
                                let id = id.clone();
                                move || id.clone()
                            })
                            .child(
                                Radio::new(sid(id.clone()))
                                    .label(level.label())
                                    .checked(picked == Some(level))
                                    .on_click(move |_, _, cx| {
                                        let pick = pick.clone();
                                        let _ = ws.update(cx, |this, cx| pick(this, level, cx));
                                    }),
                            ),
                    )
                    .child(div().pl(px(24.)).text_xs().text_color(p.muted).child(level.about()))
                    .child(
                        div()
                            .debug_selector({
                                let id = id.clone();
                                move || format!("{id}-command")
                            })
                            .pl(px(24.))
                            .text_xs()
                            .font_family(mono.clone())
                            .text_color(p.faint)
                            .child(sel(format!("{id}-command"), level.command_line())),
                    )
                    .when_some(level.warning(), |d, w| {
                        d.child(
                            div()
                                .debug_selector(move || format!("{id}-warning"))
                                .pl(px(24.))
                                .text_xs()
                                .text_color(warning_color)
                                .child(w),
                        )
                    }),
            );
        }
        list
    }

    /// Settings → Claude's permissions: the level in use, changed with a click.
    pub(super) fn render_permission_settings(&mut self, p: &Pal, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let level = self.cfg.agent_permissions;
        v_flex()
            .gap_2()
            .child(heading(p, "Claude's permissions"))
            .child(div().text_xs().text_color(p.muted).child(WHICH_RUNS))
            .when(level.is_none(), |d| {
                d.child(div().text_xs().text_color(p.yellow).child("Not picked yet, so those runs are read-only."))
            })
            .child(self.permission_choices(p, "perm", level, |this, l, cx| this.set_agent_permissions(l, cx), cx))
            .child(div().text_xs().text_color(p.muted).child(
                "agent_permissions in the settings file: read_only, claude_code or full. Changes apply to the next \
                 run.",
            ))
    }

    /// Covers the window on the first launch (and the first launch after an update) until
    /// a level is picked.
    pub(super) fn render_onboarding(&mut self, p: &Pal, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.onboarding {
            return None;
        }
        let picked = self.onboarding_pick;
        let choices = self.permission_choices(
            p,
            "onboard",
            picked,
            |this, l, cx| {
                this.onboarding_pick = Some(l);
                cx.notify();
            },
            cx,
        );
        let card = v_flex()
            .w_full()
            .max_w(px(640.))
            .gap_6()
            .child(
                v_flex()
                    .gap_2()
                    .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child("What may Claude do for you?"))
                    .child(div().text_color(p.muted).child(
                        "assist runs Claude Code in a checkout of each PR. Pick how much it may do when you ask it \
                         something. Until you pick, it stays read-only.",
                    ))
                    .child(div().text_xs().text_color(p.muted).child(WHICH_RUNS)),
            )
            .child(choices)
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        div().debug_selector(|| "onboarding-continue".into()).child(
                            Button::new("onboarding-continue")
                                .label("Continue")
                                .primary()
                                .disabled(picked.is_none())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(l) = picked {
                                        this.set_agent_permissions(l, cx);
                                    }
                                })),
                        ),
                    )
                    .child(div().text_xs().text_color(p.muted).child("You can change it any time in Settings.")),
            );
        Some(
            div()
                .id("onboarding")
                .debug_selector(|| "onboarding".into())
                .absolute()
                .inset_0()
                .occlude()
                .bg(p.bg)
                .overflow_y_scroll()
                .child(div().flex().justify_center().p_6().pt(px(72.)).child(card))
                .into_any_element(),
        )
    }
}
