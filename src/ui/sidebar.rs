//! The PR list on the left.

use std::collections::HashSet;
use std::path::PathBuf;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::theme::*;
use crate::app::{ListMode, Workspace};
use crate::model::*;

impl Workspace {
    // ---------------- left: PR list ----------------

    pub(super) fn render_sidebar(&mut self, p: &Pal, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut list = v_flex().id("pr-list").flex_1().min_h_0().overflow_y_scroll().py_1();
        let groups = crate::sync::stack_groups(self.visible().cloned().collect());
        // Your own PRs and those you reviewed: the ones where something changed since you
        // last looked go on top.
        // Your own PRs: their state shows on each row, so nothing folds away.
        // Asks you: PRs you reviewed fold away under Reviewed until someone comments.
        // Other: approved PRs fold away at the bottom.
        // A stack stays in one piece: it folds away only once all of it does.
        let (active, folded, fold_label) = match self.list_mode {
            ListMode::Mine | ListMode::Asks => {
                let (news, rest) = crate::sync::split_attention(groups);
                let (rest, folded) = if self.list_mode == ListMode::Asks {
                    crate::sync::split_reviewed(rest)
                } else {
                    (rest, Vec::new())
                };
                if !news.is_empty() {
                    let n = news.iter().map(Vec::len).sum::<usize>();
                    list = list.child(section_header(p, format!("NEEDS ATTENTION {n}"), Some(p.accent)));
                    list = self.render_groups(p, list, &news, cx);
                    if !rest.is_empty() {
                        let next =
                            if self.list_mode == ListMode::Mine { "NOTHING NEW" } else { "WAITING FOR YOUR REVIEW" };
                        list = list.child(section_header(p, next.into(), None));
                    }
                }
                (rest, folded, "REVIEWED")
            }
            ListMode::Other => {
                let (active, approved) = crate::sync::split_approved(groups);
                (active, approved, "APPROVED")
            }
        };
        list = self.render_groups(p, list, &active, cx);
        // Repos with nothing to show still get a line saying so.
        let empty_text = match self.list_mode {
            _ if self.polling => "Checking…",
            ListMode::Other => "No other open PRs",
            ListMode::Asks if !self.gh_ok => {
                "Without gh, assist can't tell which PRs ask for you. Switch to Other to list branches."
            }
            ListMode::Mine if !self.gh_ok => "Without gh, assist can't tell which PRs are yours.",
            ListMode::Asks => "Nothing asks for your review",
            ListMode::Mine => "You have no open PRs here",
        };
        let shown: HashSet<PathBuf> = self.visible().map(|r| r.info.repo_path.clone()).collect();
        for repo in self.cfg.repos.iter().filter(|r| self.cfg.active_repo.as_ref().is_none_or(|a| a == *r)) {
            if shown.contains(repo) {
                continue;
            }
            if self.cfg.active_repo.is_none() {
                list = list.child(repo_header(p, &crate::source::repo_name(repo)));
            }
            list = list.child(div().px_3().pt_2().text_xs().text_color(p.muted).child(empty_text));
        }
        if !folded.is_empty() {
            let open = self.show_approved;
            list = list.child(
                h_flex()
                    .id("toggle-approved")
                    .mt_3()
                    .mx_1()
                    .px_2()
                    .py_1()
                    .gap_1()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.muted)
                    .hover(|s| s.bg(p.hover).text_color(p.fg))
                    .child(if open { "▾" } else { "▸" })
                    .child(format!("{fold_label} {}", folded.iter().map(Vec::len).sum::<usize>()))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_approved = !this.show_approved;
                        cx.notify();
                    })),
            );
            // Folded, the section still shows the PR you're looking at, with the rest of its stack.
            let selected = self.selected.clone();
            let shown: Vec<Vec<PrRecord>> = folded
                .into_iter()
                .filter(|g| open || g.iter().any(|r| selected.as_deref() == Some(r.info.key().as_str())))
                .collect();
            list = self.render_groups(p, list, &shown, cx);
        }
        if self.cfg.repos.is_empty() {
            list = list.child(
                div()
                    .px_3()
                    .pt_3()
                    .text_xs()
                    .text_color(p.muted)
                    .child("Open a project (a local clone) from the top right."),
            );
        }

        v_flex()
            .size_full()
            .bg(p.panel)
            .border_r_1()
            .border_color(p.border)
            .child(
                h_flex()
                    .h(px(36.))
                    .px_3()
                    .justify_between()
                    .border_b_1()
                    .border_color(p.border)
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Pull requests"))
                    .child(self.render_mode_toggle(p, cx))
                    .child(
                        Button::new("refresh")
                            .label(if self.polling { "Checking…" } else { "Refresh" })
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(|this, _, _, cx| this.poll(cx))),
                    ),
            )
            .child(list)
    }

    /// Groups of PRs in list order, each repo's under its name when every project is shown.
    fn render_groups(
        &self,
        p: &Pal,
        mut list: Stateful<Div>,
        groups: &[Vec<PrRecord>],
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let all_projects = self.cfg.active_repo.is_none();
        let mut current_repo = None;
        for group in groups {
            let repo = &group[0].info;
            if all_projects && current_repo.as_ref() != Some(&repo.repo_path) {
                current_repo = Some(repo.repo_path.clone());
                list = list.child(repo_header(p, &repo.repo_name));
            }
            list = list.child(self.render_group(p, group, cx));
        }
        list
    }

    /// "Asks you" (the default), "Mine" or "Other". Other is fetched when switched on; your
    /// own PRs are polled whichever list is shown, so Mine counts those that need you.
    pub(super) fn render_mode_toggle(&self, p: &Pal, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = |r: &&PrRecord| !r.closed && self.in_active_repo(r);
        let asking = self
            .prs
            .values()
            .filter(shown)
            .filter(|r| !Self::is_mine(r) && Self::is_asking(r) && !r.is_quiet_reviewed())
            .count();
        let news = self.prs.values().filter(shown).filter(|r| Self::is_mine(r) && !r.attention().is_empty()).count();
        let options = [
            (ListMode::Asks, format!("Asks you {asking}")),
            (ListMode::Mine, if news > 0 { format!("Mine {news}") } else { "Mine".to_string() }),
            (ListMode::Other, "Other".to_string()),
        ];
        let mut seg = h_flex().text_xs().rounded(px(4.)).border_1().border_color(p.border).overflow_hidden();
        for (mode, label) in options {
            let active = self.list_mode == mode;
            seg = seg.child(
                div()
                    .id(sid(format!("mode-{mode:?}")))
                    .px_2()
                    .py_0p5()
                    .cursor_pointer()
                    .when(active, |d| d.bg(p.selected).text_color(p.fg))
                    .when(!active, |d| d.text_color(p.muted).hover(|s| s.text_color(p.fg)))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_list_mode(mode, cx))),
            );
        }
        seg
    }

    /// A PR on its own, or a stack: one framed block with a header, its PRs numbered
    /// bottom (closest to the base branch) to top.
    fn render_group(&self, p: &Pal, group: &[PrRecord], cx: &mut Context<Self>) -> AnyElement {
        if group.len() == 1 && group[0].info.stack.is_none() {
            return self.render_pr_row(p, &group[0], false, cx).into_any_element();
        }
        let size =
            group.iter().filter_map(|r| r.info.stack.as_ref()).map(|s| s.size).max().unwrap_or(0).max(group.len());
        let count =
            if group.len() < size { format!("{} of {size} PRs here", group.len()) } else { format!("{size} PRs") };
        // What the bottom PR sits on, when that's a branch rather than another PR of the stack.
        let base = group[0].info.stack.as_ref().and_then(|s| s.below.clone()).filter(|b| !b.starts_with('#'));
        // overflow_hidden (which rounds the selected row's corners) drops the block's minimum
        // height to zero, so without flex_none the scrolling list squeezes it and clips rows.
        let mut block = v_flex()
            .flex_none()
            .mx_1()
            .my_1()
            .rounded(px(6.))
            .border_1()
            .border_color(p.accent.opacity(0.45))
            .bg(p.accent.opacity(0.06))
            .overflow_hidden()
            .child(
                h_flex()
                    .px_2()
                    .py_0p5()
                    .gap_1p5()
                    .text_xs()
                    .border_b_1()
                    .border_color(p.accent.opacity(0.25))
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(p.accent).child("STACK"))
                    .child(div().text_color(p.muted).truncate().child(match base {
                        Some(b) => format!("{count} · on {b} · bottom first"),
                        None => format!("{count} · bottom first"),
                    })),
            );
        for (i, rec) in group.iter().enumerate() {
            block = block.child(
                div()
                    .when(i > 0, |d| d.border_t_1().border_color(p.accent.opacity(0.15)))
                    .child(self.render_pr_row(p, rec, true, cx)),
            );
        }
        block.into_any_element()
    }

    pub(super) fn render_pr_row(
        &self,
        p: &Pal,
        rec: &PrRecord,
        in_stack: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let key = rec.info.key();
        let selected = self.selected.as_deref() == Some(key.as_str());
        let own_state = rec.own_state();
        let (glyph, gcolor, state_text) = match (own_state, rec.status) {
            // Your own PR: where it stands on GitHub, not Review Assist's progress.
            (Some(s), _) => {
                let (g, c) = match s {
                    OwnState::Idle => ("○", p.muted),
                    OwnState::WaitingForReview => ("◌", p.yellow),
                    OwnState::NewComments => ("●", p.blue),
                    OwnState::ChangesRequested => ("!", p.red),
                    OwnState::Approved => ("✓", p.green),
                };
                (g, c, s.describe().to_string())
            }
            (None, status) => review_glyph(p, rec, status),
        };
        let attention = rec.attention();
        // One quiet line under the title: who, where the review stands, and what changed.
        let mut meta = Vec::new();
        if own_state.is_none() {
            meta.push(rec.info.author.clone());
        }
        // In a stack's block the frame and the numbers say it; outside one, the line does.
        if let Some(s) = rec.info.stack.as_ref().filter(|_| !in_stack) {
            meta.push(s.describe());
        }
        let place = rec.info.stack.as_ref().filter(|s| in_stack && s.position > 0).map(|s| s.position.to_string());
        // Lines under the title start where the title does.
        let indent = if place.is_some() { 44. } else { 20. };
        meta.push(state_text);
        if let Some(ci) = rec.info.own.as_ref().and_then(|o| o.ci) {
            meta.push(ci.describe().into());
        }
        if rec.info.is_draft {
            meta.push("draft".into());
        }
        if rec.is_stale() {
            meta.push("new commits".into());
        }
        if let Some(s) = rec.info.remote_status().filter(|_| own_state.is_none()) {
            meta.push(s.into());
        }
        let news_color = if attention.first() == Some(&Attention::CiFailed) { p.red } else { p.accent };
        let news = (!attention.is_empty()).then(|| {
            div()
                .pl(px(indent))
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(news_color)
                .truncate()
                .child(attention.iter().map(Attention::short).collect::<Vec<_>>().join(" · "))
        });
        let (k, k_review) = (key.clone(), key.clone());
        // Reviews of PRs that don't ask for you run only when you ask, which also keeps the PR.
        let review_button = (rec.status == ReviewStatus::NotReviewed).then(|| {
            Button::new(sid(format!("review-{key}")))
                .label("Review")
                .xsmall()
                .ghost()
                .tooltip("Review this PR. Its data is kept on disk from now on.")
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.request_review(&k_review, cx);
                }))
        });
        v_flex()
            .id(sid(format!("row-{key}")))
            .when(!in_stack, |d| d.mx_1().rounded(px(4.)))
            .px_2()
            .py_1p5()
            .cursor_pointer()
            .when(selected, |d| d.bg(p.selected))
            .when(!selected, |d| d.hover(|s| s.bg(p.hover)))
            .on_click(cx.listener(move |this, _, _, cx| this.select(k.clone(), cx)))
            .child(
                h_flex()
                    .gap_2()
                    .children(place.map(|n| {
                        div()
                            .flex_none()
                            .w(px(16.))
                            .h(px(16.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .bg(p.accent.opacity(0.18))
                            .text_color(p.accent)
                            .child(n)
                    }))
                    .child(div().w(px(12.)).flex_none().text_color(gcolor).child(glyph))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .when(rec.unseen, |d| d.font_weight(FontWeight::BOLD))
                            .child(rec.info.title.clone()),
                    ),
            )
            .children(news)
            .children(review_button.map(|b| h_flex().pl(px(indent)).child(b)))
            .child(div().pl(px(indent)).text_xs().text_color(p.muted).truncate().child(meta.join(" · ")))
    }
}

/// Review Assist's progress on a PR, as the list shows it.
fn review_glyph(p: &Pal, rec: &PrRecord, status: ReviewStatus) -> (&'static str, Hsla, String) {
    match status {
        ReviewStatus::Queued => ("◌", p.muted, "queued".to_string()),
        ReviewStatus::Reviewing => ("◌", p.yellow, "reviewing…".to_string()),
        ReviewStatus::Failed => ("!", p.red, "review failed".to_string()),
        ReviewStatus::NotReviewed => ("○", p.muted, "not reviewed".to_string()),
        ReviewStatus::Reviewed => {
            let open = rec.open_items();
            if open > 0 {
                ("●", p.blue, format!("{open} to look at"))
            } else {
                ("✓", p.green, "all items handled".to_string())
            }
        }
    }
}

/// A heading that splits the list, like the Approved toggle but fixed.
fn section_header(p: &Pal, text: String, color: Option<Hsla>) -> Div {
    div()
        .mt_2()
        .mx_1()
        .px_2()
        .py_1()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color.unwrap_or(p.muted))
        .child(text)
}
