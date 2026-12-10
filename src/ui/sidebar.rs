//! The PR list on the left.

use std::collections::HashSet;
use std::path::PathBuf;

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::avatars::AVATAR;
use super::find::reveal_in;
use super::theme::*;
use crate::app::{ListMode, Workspace, pr_list};
use crate::model::*;
use crate::shortcuts::Shortcut;

impl Workspace {
    // ---------------- left: PR list ----------------

    pub(super) fn render_sidebar(&mut self, p: &Pal, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Every author's avatar, including the PR the header shows. Branches have no GitHub login.
        let authors: Vec<(String, Option<String>)> = self
            .prs
            .values()
            .filter(|r| r.info.source == SourceKind::Gh)
            .map(|r| (r.info.author.clone(), r.info.author_avatar.clone()))
            .collect();
        self.ensure_avatars(authors.iter().map(|(login, url)| (login.as_str(), url.as_deref())), cx);
        let mut list = v_flex()
            .id("pr-list")
            .debug_selector(|| "pr-list".into())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.pr_list_scroll)
            .py_1();
        if self.loading_other() {
            list = list.child(self.render_loading_other(p, cx));
        }
        // Your own PRs and those you reviewed: the ones where something changed since you
        // last looked go on top. What folds away depends on the list (see `pr_list::sections`).
        // Shift+Up/Down walks the rows in this same order (`pr_list::Sections::order`).
        let sections = self.list_sections();
        if !sections.news.is_empty() {
            let n = sections.news.iter().map(Vec::len).sum::<usize>();
            list = list.child(section_header(p, "Needs attention", Some(n)));
            list = self.render_groups(p, list, sections.news.iter().map(Vec::as_slice), cx);
            if !sections.active.is_empty() {
                let next = if self.list_mode == ListMode::Mine { "Nothing new" } else { "Waiting for your review" };
                list = list.child(section_header(p, next, None));
            }
        }
        list = self.render_groups(p, list, sections.active.iter().map(Vec::as_slice), cx);
        let (folded, fold_label) = (&sections.folded, sections.fold_label);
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
            list = list.child(fold_toggle(p, "toggle-approved", open, fold_label, folded).on_click(cx.listener(
                |this, _, _, cx| {
                    this.show_approved = !this.show_approved;
                    cx.notify();
                },
            )));
            let selected = self.selected.as_deref();
            list = self.render_groups(p, list, pr_list::unfolded(folded, open, selected), cx);
        }
        // PRs you hid wait at the very bottom, folded, until you bring them back.
        let hidden = &sections.hidden;
        if !hidden.is_empty() {
            let open = self.show_hidden;
            list = list.child(fold_toggle(p, "toggle-hidden", open, "Hidden", hidden).on_click(cx.listener(
                |this, _, _, cx| {
                    this.show_hidden = !this.show_hidden;
                    cx.notify();
                },
            )));
            let selected = self.selected.as_deref();
            list = self.render_groups(p, list, pr_list::unfolded(hidden, open, selected), cx);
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
                    .child(self.render_list_title())
                    .child(self.render_mode_toggle(p, cx))
                    .child(
                        Button::new("refresh")
                            .icon(gpui_kit::assets::IconName::RefreshCw)
                            .loading(self.polling)
                            .ghost()
                            .xsmall()
                            .tooltip(if self.polling { "Checking…" } else { "Check for PRs now" })
                            .on_click(cx.listener(|this, _, _, cx| this.poll(cx))),
                    ),
            )
            .child(list)
            .children(self.render_picked_bar(p, cx))
            .children(self.render_list_hint(p))
    }

    /// The keys that walk the list, at its foot, when they have keys.
    fn render_list_hint(&self, p: &Pal) -> Option<impl IntoElement> {
        let (up, down) = (self.shortcut(Shortcut::PreviousPr)?, self.shortcut(Shortcut::NextPr)?);
        Some(
            div()
                .flex_none()
                .h(px(30.))
                .px_3()
                .flex()
                .items_center()
                .border_t_1()
                .border_color(p.border)
                .text_xs()
                .text_color(p.faint)
                .debug_selector(|| "list-keys".into())
                .child(format!("{} {} move between PRs", up.symbols(), down.symbols())),
        )
    }

    /// With several PRs picked (Cmd+click): how many, and the two ways to review them.
    fn render_picked_bar(&self, p: &Pal, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let n = self.picked().len();
        if n < 2 {
            return None;
        }
        // Each way to start, with a few words on what it means.
        let option = |button: Button, about: &'static str| {
            v_flex()
                .gap_0p5()
                .child(button.small().w_full())
                .child(div().px_1().text_xs().text_color(p.muted).child(about))
        };
        Some(
            v_flex()
                .debug_selector(|| "picked-bar".into())
                .flex_none()
                .p_2()
                .gap_2()
                .border_t_1()
                .border_color(p.border)
                .child(
                    h_flex()
                        .justify_between()
                        .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).child(format!("{n} PRs selected")))
                        .child(
                            Button::new("clear-picked")
                                .label("Clear")
                                .ghost()
                                .xsmall()
                                .child(fixed_keycap("escape"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.clear_picked(cx);
                                })),
                        ),
                )
                .child(option(
                    Button::new("review-separately")
                        .label("Start reviews separately")
                        .outline()
                        .on_click(cx.listener(|this, _, _, cx| this.review_picked_separately(cx))),
                    "Each PR on its own",
                ))
                .child(option(
                    Button::new("review-together")
                        .label("Start reviews in one session")
                        .primary()
                        .on_click(cx.listener(|this, _, _, cx| this.review_picked_together(cx))),
                    "Reviews know about each other",
                )),
        )
    }

    /// Other's PRs are being fetched: says so, how far along it is with several projects,
    /// and offers to stop. What already loaded stays.
    fn render_loading_other(&self, p: &Pal, cx: &mut Context<Self>) -> impl IntoElement {
        let (done, total) = self.poll_progress;
        let progress = (self.poll_scope == Some(crate::source::Scope::All) && total > 1)
            .then(|| format!("{done} of {total} projects"));
        h_flex()
            .debug_selector(|| "loading-other".into())
            .mx_1()
            .px_2()
            .py_1()
            .gap_2()
            .text_xs()
            // The words give way to Cancel when the list is narrow.
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(div().min_w_0().truncate().text_color(p.muted).child("Loading other PRs…"))
                    .children(progress.map(|t| div().flex_none().text_color(p.faint).child(t))),
            )
            .child(
                div().flex_none().debug_selector(|| "cancel-other".into()).child(
                    Button::new("cancel-other")
                        .label("Cancel")
                        .ghost()
                        .xsmall()
                        .tooltip("Stop loading. The PRs that already loaded stay.")
                        .on_click(cx.listener(|this, _, _, cx| this.stop_loading_other(cx))),
                ),
            )
    }

    /// "Pull requests", with the keys that move through the list in its tooltip.
    fn render_list_title(&self) -> impl IntoElement {
        let keys: Vec<String> = [(Shortcut::PreviousPr, "previous PR"), (Shortcut::NextPr, "next PR")]
            .into_iter()
            .filter_map(|(s, what)| self.shortcut(s).map(|c| format!("{} {what}", c.symbols())))
            .collect();
        div().id("pr-list-title").font_weight(FontWeight::SEMIBOLD).child("Pull requests").when(!keys.is_empty(), |d| {
            let tip = keys.join(" · ");
            d.tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
        })
    }

    /// Groups of PRs in list order, each repo's under its name when every project is shown.
    fn render_groups<'a>(
        &self,
        p: &Pal,
        mut list: Stateful<Div>,
        groups: impl IntoIterator<Item = &'a [PrRecord]>,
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
        let shown = |r: &&PrRecord| !r.closed && self.in_active_repo(r) && !self.is_hidden(r);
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

    /// A PR on its own, or a stack: a quiet header line, then its PRs from the top of the
    /// stack down to the one on the base branch, indented behind a thin rule.
    fn render_group(&self, p: &Pal, group: &[PrRecord], cx: &mut Context<Self>) -> AnyElement {
        if group.len() == 1 && group[0].info.stack.is_none() {
            return self.render_pr_row(p, &group[0], false, cx).into_any_element();
        }
        let size =
            group.iter().filter_map(|r| r.info.stack.as_ref()).map(|s| s.size).max().unwrap_or(0).max(group.len());
        let count =
            if group.len() < size { format!("{} of {size} PRs here", group.len()) } else { format!("{size} PRs") };
        // What the bottom PR (listed last) sits on, when that's a branch rather than another
        // PR of the stack.
        let base = group
            .iter()
            .rev()
            .find_map(|r| r.info.stack.as_ref().and_then(|s| s.below.clone()).filter(|b| !b.starts_with('#')))
            .or_else(|| group.iter().find_map(|r| r.info.stack.as_ref().and_then(|s| s.base.clone())));
        // The stack's name, once Review Assist named it in a review of one of its PRs.
        let name = crate::sync::stack_story(group.iter())
            .map(|s| s.name)
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "Stack".into());
        // flex_none keeps the scrolling list from squeezing the block and clipping rows.
        let mut rows = v_flex().ml(px(12.)).border_l_1().border_color(p.border);
        for rec in group {
            rows = rows.child(self.render_pr_row(p, rec, true, cx));
        }
        v_flex()
            .flex_none()
            .mx_1()
            .my_1()
            .child(
                div().px_2().py_0p5().text_xs().text_color(p.muted).truncate().child(meta_line(
                    p,
                    [Some(Part::Marked(name, p.body, FontWeight::MEDIUM)), Some(Part::Plain(count))]
                        .into_iter()
                        .chain([base.map(|b| Part::Plain(format!("on {b}")))])
                        .flatten()
                        .collect(),
                )),
            )
            .child(rows)
            .into_any_element()
    }

    pub(super) fn render_pr_row(
        &self,
        p: &Pal,
        rec: &PrRecord,
        in_stack: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let key = rec.info.key();
        // With PRs picked (Cmd+click), they are what's highlighted; otherwise the one open.
        let selected = if self.picked.is_empty() {
            self.selected.as_deref() == Some(key.as_str())
        } else {
            self.picked.contains(&key)
        };
        let own_state = rec.own_state();
        let state_part = match (own_state, rec.status) {
            // Your own PR: where it stands on GitHub, not Review Assist's progress.
            (Some(s), _) => {
                let text = s.describe().to_string();
                match s {
                    OwnState::Idle | OwnState::WaitingForReview => Part::Plain(text),
                    OwnState::NewComments => Part::Marked(text, p.fg, FontWeight::MEDIUM),
                    OwnState::ChangesRequested => Part::Marked(text, p.red, FontWeight::MEDIUM),
                    OwnState::Approved => Part::Marked(text, p.green, FontWeight::MEDIUM),
                }
            }
            (None, status) => review_state(p, rec, status),
        };
        let attention = rec.attention();
        // One quiet line under the title: who, where the review stands, and what changed.
        // Only the exceptional parts get color.
        let mut meta = Vec::new();
        if own_state.is_none() {
            meta.push(Part::Plain(rec.info.author.clone()));
        }
        // The PR's number, quiet, so you can match it with GitHub and the terminal.
        if let Some(n) = rec.info.number {
            meta.push(Part::Plain(format!("#{n}")));
        }
        // In a stack the header and the order say it; outside one, the line does.
        if let Some(s) = rec.info.stack.as_ref().filter(|_| !in_stack) {
            meta.push(Part::Plain(s.describe()));
        }
        meta.push(state_part);
        if let Some(ci) = rec.info.own.as_ref().and_then(|o| o.ci) {
            let text = ci.describe().to_string();
            meta.push(match ci {
                Ci::Failing => Part::Marked(text, p.red, FontWeight::MEDIUM),
                Ci::Passing => Part::Marked(text, p.green, FontWeight::MEDIUM),
                Ci::Pending => Part::Plain(text),
            });
        }
        if let Some(b) = &rec.babysit
            && let Some(text) = b.short()
        {
            meta.push(match () {
                _ if b.active() => Part::Marked(text, p.blue, FontWeight::MEDIUM),
                _ if b.needs_you() => Part::Marked(text, p.yellow, FontWeight::MEDIUM),
                _ => Part::Plain(text),
            });
        }
        if rec.info.is_draft {
            meta.push(Part::Plain("draft".into()));
        }
        if rec.is_stale() {
            meta.push(Part::Plain("new commits".into()));
        }
        if let Some(s) = rec.info.remote_status().filter(|_| own_state.is_none()) {
            meta.push(match rec.info.my_review {
                Some(MyReview::Approved) => Part::Marked(s.into(), p.green, FontWeight::MEDIUM),
                Some(MyReview::ChangesRequested) => Part::Marked(s.into(), p.red, FontWeight::MEDIUM),
                Some(_) => Part::Plain(s.into()),
                None if rec.info.is_approved() => Part::Marked(s.into(), p.green, FontWeight::MEDIUM),
                None => Part::Marked(s.into(), p.red, FontWeight::MEDIUM),
            });
        }
        let news_color = if attention.first() == Some(&Attention::CiFailed) { p.red } else { p.fg };
        let news = (!attention.is_empty()).then(|| {
            div()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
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
        // Go to PR, Review and Hide live in the row's right-click menu (see `app::row_menu`).
        let k_menu = key.clone();
        let (row_selector, title_selector, meta_selector) =
            (format!("row-{key}"), format!("row-title-{key}"), format!("row-meta-{key}"));
        v_flex()
            .id(sid(format!("row-{key}")))
            .debug_selector(move || row_selector)
            .when(!in_stack, |d| d.mx_1())
            .rounded(px(4.))
            .px_2()
            .py_1p5()
            .cursor_pointer()
            .when(selected, |d| d.bg(p.selected))
            // Selected from the keyboard: scroll the list to it.
            .when(self.selected.as_deref() == Some(key.as_str()) && self.reveal_selected_row.get(), |d| {
                let (reveal, pending) = (reveal_in(self.pr_list_scroll.clone()), self.reveal_selected_row.clone());
                d.on_prepaint(move |bounds, window, cx| {
                    pending.set(false);
                    reveal(bounds, window, cx);
                })
            })
            .when(!selected, |d| d.hover(|s| s.bg(p.hover)))
            .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                if e.modifiers().platform {
                    this.toggle_picked(&k, cx);
                } else {
                    this.picked.clear();
                    this.select(k.clone(), cx);
                }
            }))
            .child(
                h_flex()
                    .gap_2()
                    // Who wrote it, at a glance. It sits on the title's line, so the row keeps its height.
                    .child(self.avatar(p, &rec.info.author, rec.info.source == SourceKind::Gh, AVATAR))
                    .child(
                        div()
                            .debug_selector(move || title_selector)
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .when(rec.unseen, |d| d.font_weight(FontWeight::BOLD))
                            .child(rec.info.title.clone()),
                    ),
            )
            // The lines under the title start past the avatar, in line with the title.
            .child(
                v_flex().pl(px(AVATAR + 8.)).children(news).children(review_button.map(|b| h_flex().child(b))).child(
                    div()
                        .debug_selector(move || meta_selector)
                        .text_xs()
                        .text_color(p.muted)
                        .truncate()
                        .child(meta_line(p, meta)),
                ),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_row_menu(&k_menu, e.position, window, cx);
                }),
            )
    }
}

/// Review Assist's progress on a PR, as the list shows it.
fn review_state(p: &Pal, rec: &PrRecord, status: ReviewStatus) -> Part {
    match status {
        ReviewStatus::Queued => Part::Plain("queued".into()),
        ReviewStatus::Reviewing => Part::Plain("reviewing…".into()),
        ReviewStatus::Failed => Part::Marked("review failed".into(), p.red, FontWeight::MEDIUM),
        ReviewStatus::NotReviewed => Part::Plain("not reviewed".into()),
        ReviewStatus::Reviewed => match rec.open_items() {
            0 => Part::Plain("all items handled".into()),
            open => Part::Marked(format!("{open} to look at"), p.fg, FontWeight::MEDIUM),
        },
    }
}

/// The line that folds a section of the list (Reviewed, Approved, Hidden) open or shut,
/// with how many PRs it holds.
fn fold_toggle(p: &Pal, id: &'static str, open: bool, label: &'static str, groups: &[Vec<PrRecord>]) -> Stateful<Div> {
    h_flex()
        .id(id)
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
        .child(label)
        .child(div().text_color(p.faint).child(groups.iter().map(Vec::len).sum::<usize>().to_string()))
}

/// A heading that splits the list, like the Reviewed toggle but fixed, with an optional count.
fn section_header(p: &Pal, text: &'static str, count: Option<usize>) -> Div {
    h_flex()
        .gap_1()
        .mt_2()
        .mx_1()
        .px_2()
        .py_1()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.muted)
        .child(text)
        .children(count.map(|n| div().text_color(p.faint).child(n.to_string())))
}
