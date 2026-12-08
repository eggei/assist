//! The settings view, shown in place of the PR.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::theme::*;
use crate::app::Workspace;

impl Workspace {
    // ---------------- center: settings ----------------

    pub(super) fn render_settings(&mut self, p: &Pal, cx: &mut Context<Self>) -> impl IntoElement {
        let limited = self.cfg.limit_parallel_reviews;
        let n = self.cfg.max_parallel_reviews.max(1);
        let ws = cx.entity().downgrade();

        let stepper = h_flex()
            .gap_2()
            .child(div().text_color(if limited { p.fg } else { p.muted }).child("Reviews at once"))
            .child(
                Button::new("reviews-fewer")
                    .label("−")
                    .small()
                    .ghost()
                    .disabled(!limited || n <= 1)
                    .tooltip("Run fewer reviews at once")
                    .on_click(cx.listener(move |this, _, _, cx| this.set_review_limit(Some(n - 1), cx))),
            )
            .child(
                div()
                    .min_w(px(28.))
                    .text_center()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if limited { p.fg } else { p.muted })
                    .child(n.to_string()),
            )
            .child(
                div().debug_selector(|| "reviews-more".into()).child(
                    Button::new("reviews-more")
                        .label("+")
                        .small()
                        .ghost()
                        .disabled(!limited)
                        .tooltip("Run more reviews at once")
                        .on_click(cx.listener(move |this, _, _, cx| this.set_review_limit(Some(n + 1), cx))),
                ),
            );

        let running = self.running_reviews.len();
        let waiting = self.queued_reviews();
        let now = match (running, waiting) {
            (0, 0) => "No reviews running.".to_string(),
            (r, 0) => format!("{r} running."),
            (r, w) => format!("{r} running, {w} waiting."),
        };

        let reviews = v_flex()
            .gap_2()
            .child(heading(p, "Reviews"))
            .child(div().debug_selector(|| "limit-reviews".into()).child(
                Switch::new("limit-reviews").checked(limited).label("Limit how many reviews run at once").on_click(
                    move |on: &bool, _, cx| {
                        let on = *on;
                        let _ = ws.update(cx, |this, cx| this.set_review_limit(on.then_some(n), cx));
                    },
                ),
            ))
            .child(div().text_xs().text_color(p.muted).child(
                "Reviews past the limit wait in a queue and start, in order, as running ones finish. \
                 Lowering it lets running reviews finish.",
            ))
            .child(stepper)
            .when(!limited, |d| {
                d.child(div().debug_selector(|| "reviews-warning".into()).text_xs().text_color(p.yellow).child(
                    "Every queued review starts right away. Each one runs Claude and searches a \
                             full checkout of the repo, so many at once can slow your Mac down and spend \
                             more at the same time.",
                ))
            })
            .child(div().text_xs().text_color(p.muted).child(now));

        let model_row = |id: &'static str, role: &'static str, label: String, what: &'static str| {
            v_flex()
                .gap_0p5()
                .child(
                    h_flex()
                        .gap_2()
                        .child(div().flex_1().child(role))
                        .child(div().debug_selector(move || id.into()).font_weight(FontWeight::MEDIUM).child(label)),
                )
                .child(div().text_xs().text_color(p.muted).child(what))
        };
        let models = v_flex()
            .gap_2()
            .child(heading(p, "Models"))
            .child(model_row(
                "assist-model",
                "Review Assist",
                self.cfg.assist_label(),
                "The deep review of each PR, and the questions the review session escalates to it.",
            ))
            .child(model_row(
                "session-model",
                "Review session",
                self.cfg.fast_label(),
                "Answers your questions about the PR and proposes actions.",
            ))
            .child(div().text_xs().text_color(p.muted).child(
                "Model and effort: assist_model and assist_effort, fast_model and fast_effort in the settings \
                 file. Effort goes from low to max; empty uses Claude Code's default.",
            ));

        let show_notch = self.cfg.show_notch;
        let ws = cx.entity().downgrade();
        let notch = v_flex()
            .gap_2()
            .child(section_label(p, "NOTCH"))
            .child(div().debug_selector(|| "show-notch".into()).child(
                Switch::new("show-notch").checked(show_notch).label("Show PR counts around the notch").on_click(
                    move |on: &bool, _, cx| {
                        let on = *on;
                        let _ = ws.update(cx, |this, cx| this.set_show_notch(on, cx));
                    },
                ),
            ))
            .child(div().text_xs().text_color(p.muted).child(
                "Left of the notch: PRs waiting for your review. Right of it: your open PRs. Click a side \
                 to open that list. Without a notch, it sits at the top center of the menu bar.",
            ));

        v_flex()
            .size_full()
            .p_4()
            .gap_6()
            .max_w(px(640.))
            .child(
                v_flex().gap_1().child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child("Settings")).child(
                    div()
                        .text_xs()
                        .text_color(p.muted)
                        .child(format!("Saved to {}", crate::config::config_path().display())),
                ),
            )
            .child(reviews)
            .child(models)
            // The notch indicator is macOS only: elsewhere it never opens.
            .when(cfg!(target_os = "macos"), |d| d.child(notch))
    }
}
