//! The PR in the middle: overview, walkthrough and files.

use std::collections::{HashMap, HashSet};

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{
    Diff, DiffAnnotation, DiffDecoration, DiffFile, DiffFileStatus, DiffHunkSeparator, DiffLinePosition, DiffLineRange,
    DiffSide, DiffState,
};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::avatars::AVATAR;
use super::comments;
use super::file_tree;
use super::sticky;
use super::theme::*;
use crate::app::{Asked, ComposerPlace, Pane, Tab, Workspace};
use crate::feedback::Block;
use crate::model::Role;
use crate::model::*;
use crate::shortcuts::Shortcut;

impl Workspace {
    // ---------------- center ----------------

    pub(super) fn render_center(&mut self, p: &Pal, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let container = v_flex().size_full().min_w_0();
        if self.show_prompts {
            return container.child(self.render_prompts(p, window, cx));
        }
        if self.show_settings {
            return container.child(self.render_settings(p, cx));
        }
        let Some(key) = self.selected.clone() else {
            return container.child(
                v_flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .text_color(p.muted)
                    .child(div().text_lg().child("assist"))
                    .child("Select a pull request on the left.")
                    .child(div().text_xs().child(format!("Config: {}", crate::config::config_path().display()))),
            );
        };
        let Some(rec) = self.rec(&key).cloned() else { return container };

        // Your own PR has no Review tab: GitHub's "finish your review" is for other people's PRs.
        let mine = Workspace::is_mine(&rec);
        if mine && self.tab == Tab::Review {
            self.tab = Tab::Overview;
        }
        let tabs = [
            (Tab::Overview, "Overview"),
            (Tab::Walkthrough, "Walkthrough"),
            (Tab::Files, "Files"),
            (Tab::Review, "Review"),
        ];
        // No background: the header and the tabs read as one block above the content.
        let mut tab_bar = h_flex().h(px(34.)).px_2().gap_1().border_b_1().border_color(p.border);
        // Numbered to show the order of the flow.
        for (n, (tab, label)) in tabs.into_iter().filter(|(t, _)| !(mine && *t == Tab::Review)).enumerate() {
            let active = self.tab == tab;
            let count = match tab {
                Tab::Walkthrough => match rec.open_items() {
                    0 => None,
                    n => Some(n.to_string()),
                },
                Tab::Files => self.diffs.get(&key).map(|d| d.files.len().to_string()),
                Tab::Review => match rec.draft.comments.len() {
                    0 => None,
                    n => Some(n.to_string()),
                },
                Tab::Overview => None,
            };
            tab_bar = tab_bar.child(
                div()
                    .id(sid(format!("tab-{label}")))
                    .px_3()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .cursor_pointer()
                    .border_b_2()
                    .border_color(if active { p.fg } else { gpui_kit::transparent_black() })
                    .text_color(if active { p.fg } else { p.muted })
                    .when(active, |d| d.font_weight(FontWeight::MEDIUM))
                    .hover(|s| s.text_color(p.fg))
                    // Cmd and the number goes to it.
                    .child(div().text_color(p.faint).child(format!("⌘{}", n + 1)))
                    .child(label)
                    .children(count.map(|c| div().text_color(p.faint).child(c)))
                    .on_click(cx.listener(move |this, _, _, cx| this.show_tab(tab, cx))),
            );
        }

        let body: AnyElement = match self.tab {
            Tab::Overview => {
                let body = self.render_overview(p, &rec, window, cx).into_any_element();
                self.overview_with_selection_bar(p, body, window, cx)
            }
            Tab::Walkthrough => self.render_walkthrough(p, &rec, window, cx).into_any_element(),
            Tab::Files => self.render_files(p, &rec, cx).into_any_element(),
            Tab::Review => self.render_review(p, &rec, window, cx).into_any_element(),
        };

        let find_bar = self.render_find_bar(p, Pane::Main, cx);
        container
            .child(self.render_header(p, &rec, cx))
            .child(tab_bar)
            .children(find_bar)
            .child(div().flex_1().min_h_0().w_full().child(body))
    }

    /// The refresh button of a PR on GitHub: spins while you're waiting on it. While assist
    /// fetches the PR's comments or diff in the background, what's shown is from the cache
    /// and a quiet "updating…" says so.
    fn render_refresh(&self, p: &Pal, rec: &PrRecord, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if rec.info.source != SourceKind::Gh || rec.info.number.is_none() {
            return None;
        }
        let key = rec.info.key();
        let refreshing = self.refreshing.contains(&key);
        let updating = !refreshing && (self.conversation_loading(&key) || self.diff_updating(&key));
        let hint = self.shortcut_hint(Shortcut::RefreshPr);
        Some(
            h_flex()
                .flex_none()
                .gap_1()
                .when(updating, |d| {
                    d.child(
                        div().text_xs().text_color(p.faint).debug_selector(|| "pr-updating".into()).child("updating…"),
                    )
                })
                .child(
                    Button::new("refresh-pr")
                        .icon(gpui_kit::assets::IconName::RefreshCw)
                        .small()
                        .ghost()
                        .loading(refreshing)
                        .tooltip(if refreshing {
                            "Getting the latest from GitHub…".to_string()
                        } else {
                            format!("Get the latest on this PR from GitHub: reviews, CI, new commits, comments{hint}")
                        })
                        .children(self.keycap(Shortcut::RefreshPr))
                        .on_click(cx.listener(move |this, _, _, cx| this.refresh_pr(&key, cx))),
                ),
        )
    }

    /// The PR's title, and under it one small line: who, which PR, which branch into which.
    /// On the right only refresh and GitHub, as icons. Re-review is in the PR list's
    /// right-click menu (and on its shortcut).
    pub(super) fn render_header(&self, p: &Pal, rec: &PrRecord, cx: &mut Context<Self>) -> impl IntoElement {
        let key = rec.info.key();
        let busy = matches!(rec.status, ReviewStatus::Reviewing | ReviewStatus::Queued);
        let k3 = key.clone();
        let url = rec.info.url.clone();
        let github_hint = self.shortcut_hint(Shortcut::OpenOnGithub);
        v_flex()
            .px_5()
            .pt_4()
            .pb_3()
            .gap_1p5()
            .child(
                // The title wraps instead of being cut off; the buttons stay on its first line.
                h_flex()
                    .gap_2()
                    .items_start()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(18.))
                            .line_height(px(26.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg)
                            .debug_selector(|| "pr-title".into())
                            .child(sel(
                                "pr-title",
                                rec.review
                                    .as_ref()
                                    .map(|r| r.title.clone())
                                    .filter(|t| !t.trim().is_empty())
                                    .unwrap_or_else(|| rec.info.title.clone()),
                            )),
                    )
                    .when(busy, |d| {
                        d.child(
                            Button::new("cancel-review")
                                .label("Cancel review")
                                .small()
                                .ghost()
                                .on_click(cx.listener(move |this, _, _, cx| this.cancel_review(&k3, cx))),
                        )
                    })
                    .children(self.render_refresh(p, rec, cx))
                    .when_some(url, |d, url| {
                        d.child(
                            Button::new("open")
                                .icon(gpui_kit::assets::IconName::Github)
                                .small()
                                .ghost()
                                .tooltip(format!("Open on GitHub{github_hint}"))
                                .on_click(move |_, _, cx| cx.open_url(&url)),
                        )
                    }),
            )
            // The author's avatar before "author · #12 · branch → base".
            .child(
                h_flex()
                    .gap_1p5()
                    .child(self.avatar(p, &rec.info.author, rec.info.source == SourceKind::Gh, AVATAR))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(p.muted)
                            .truncate()
                            .debug_selector(|| "pr-label".into())
                            .child(meta_line(p, header_meta(p, rec))),
                    ),
            )
            .when(rec.status == ReviewStatus::Failed, |d| {
                d.child(
                    div()
                        .text_xs()
                        .text_color(p.red)
                        .child(sel("review-failed", format!("Review failed: {}", short(&rec.status_note, 400)))),
                )
            })
            .when(rec.status == ReviewStatus::Reviewing, |d| {
                d.child(div().text_xs().text_color(p.muted).child(if self.round_jobs.contains(&key) {
                    "Walking through the new commits. This usually takes a minute or two."
                } else {
                    "Reviewing. This usually takes a few minutes."
                }))
            })
    }

    /// The Overview, written like a news story: the most important understanding first, so
    /// you can stop reading at any point. For a stacked PR, what the whole stack does comes
    /// before anything else. Then what changed since your review (if anything did), what
    /// this PR does, how it works, what it touches, what needs a look and whether it should
    /// merge. The conversation, the session's briefing and the activity fold away below.
    pub(super) fn render_overview(
        &mut self,
        p: &Pal,
        rec: &PrRecord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let key = rec.info.key();
        let scroll = self.finder.overview_scroll.clone();
        // The sections, in a column narrow enough to read; space separates them, not boxes.
        let mut col = v_flex().w_full().max_w(px(680.)).gap(px(30.)).pb_8();
        let pane =
            |col| div().id("overview").track_scroll(&scroll).size_full().overflow_y_scroll().px_6().py_5().child(col);
        // In a stack: the whole of it first, with this PR's place, and a way to the others.
        let stacked = match self.render_stack_story(p, rec, cx) {
            Some(stack) => {
                col = col.child(stack);
                true
            }
            None => false,
        };
        // On your own PR: where it stands and what changed since you last looked. On a PR you
        // reviewed: what others said since.
        if let Some(status) = self.render_own_status(p, rec, cx) {
            col = col.child(status);
        }
        let Some(r) = &rec.review else {
            // Before a review: the author's own description and the conversation so far.
            let k = key.clone();
            let busy = matches!(rec.status, ReviewStatus::Reviewing | ReviewStatus::Queued);
            // One primary button per screen: your own PR's news may already have it.
            let own_primary = Workspace::own_status_has_primary(rec);
            col = col.child(
                v_flex().gap_2().items_start().child(div().text_color(p.muted).child("Not reviewed yet.")).child(
                    Button::new("review-big")
                        .label(if busy { "Reviewing…" } else { "Review this PR" })
                        .when(!own_primary, |b| b.primary())
                        .when(own_primary, |b| b.outline())
                        .small()
                        .disabled(busy)
                        .children((!busy).then(|| self.keycap(Shortcut::ReReview)).flatten())
                        .on_click(cx.listener(move |this, _, _, cx| this.request_review(&k, cx))),
                ),
            );
            let body = rec.info.body.trim();
            col = col.child(v_flex().gap_2().child(heading(p, "Description")).child(if body.is_empty() {
                div().text_color(p.muted).child("The author left no description.").into_any_element()
            } else {
                self.markdown_body(p, "pr-body".into(), body, cx)
            }));
            return pane(col.child(self.render_conversation(p, rec, true, window, cx)));
        };
        let repo = rec.info.repo_name.clone();

        // What changed since your review, when something did.
        match rec.since_review() {
            SinceReview::Nothing => {}
            SinceReview::Quiet => {
                col = col.child(
                    div()
                        .debug_selector(|| "since-review-quiet".into())
                        .text_sm()
                        .text_color(p.muted)
                        .child(QUIET_SINCE_REVIEW),
                );
            }
            SinceReview::Changed(rounds) => {
                let day = day_label(r.created_at, chrono::Utc::now());
                let mut block = v_flex()
                    .debug_selector(|| "since-review".into())
                    .gap_2()
                    .pl(px(14.))
                    .border_l_2()
                    .border_color(p.yellow)
                    .child(heading(p, format!("Since your review {day}")).text_size(px(15.)));
                for (i, round) in rounds.iter().rev().enumerate() {
                    let when = day_label(round.created_at, chrono::Utc::now());
                    block = block
                        .child(div().text_xs().text_color(p.muted).child(format!("{} · {when}", round.describe())))
                        .child(div().text_size(px(15.)).line_height(px(24.)).text_color(p.fg).child(
                            self.md_view_with_prs(
                                p,
                                Pane::Main,
                                &scroll,
                                sid(format!("since-{i}")),
                                &round.overall,
                                &repo,
                                cx,
                            ),
                        ));
                    if !round.how_to_look.trim().is_empty() {
                        block = block.child(div().text_sm().line_height(px(22.)).text_color(p.body).child(
                            self.md_view_with_prs(
                                p,
                                Pane::Main,
                                &scroll,
                                sid(format!("since-look-{i}")),
                                &round.how_to_look,
                                &repo,
                                cx,
                            ),
                        ));
                    }
                }
                col = col.child(block);
            }
        }

        // What the PR does (its part, in a stack), what to look at, and the way in.
        let current: Vec<&WalkItem> = rec.current_items().collect();
        let open_findings: Vec<&WalkItem> = current
            .iter()
            .copied()
            .filter(|i| matches!(i.kind, ItemKind::Issue | ItemKind::Risk | ItemKind::Question))
            .filter(|i| i.status == ItemStatus::Open)
            .collect();
        let open_now = current.iter().filter(|i| i.status == ItemStatus::Open).count();
        let nothing = current.is_empty();
        let cta = if open_now > 0 {
            format!("Start walkthrough · {open_now} step{}", if open_now == 1 { "" } else { "s" })
        } else if nothing {
            "Nothing needs a look · Open files".to_string()
        } else {
            "Every item is handled · Open walkthrough".to_string()
        };
        let k_cta = key.clone();
        let reviewed = format!("reviewed {}", day_label(r.created_at, chrono::Utc::now()));
        let look = to_look_at(p, &open_findings);
        col = col
            .child(
                v_flex()
                    .gap(px(10.))
                    .child(
                        h_flex()
                            .child(
                                heading(p, if stacked { "What's this PR's part?" } else { "What does this PR do?" })
                                    .flex_1(),
                            )
                            .child(self.feedback_button(p, &key, Block::Verdict, cx)),
                    )
                    .child(
                        div()
                            .debug_selector(|| "verdict-text".into())
                            .text_size(px(15.))
                            .line_height(px(24.))
                            .text_color(p.fg)
                            .child(self.find_sel(p, Pane::Main, &scroll, "verdict".into(), r.lede().to_string())),
                    )
                    .child(div().text_xs().text_color(p.faint).child(meta_line(p, vec![look, Part::Plain(reviewed)])))
                    .child(
                        h_flex().pt_1().child(
                            Button::new("start-walkthrough")
                                .label(cta)
                                .primary()
                                .small()
                                .when(!nothing, |b| b.child(fixed_keycap("cmd-2")))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if nothing {
                                        this.tab = Tab::Files;
                                        this.ensure_diff(&k_cta, cx);
                                        cx.notify();
                                    } else {
                                        this.start_walkthrough(&k_cta, cx);
                                    }
                                })),
                        ),
                    ),
            )
            .children(self.feedback_card(p, &key, &Block::Verdict, cx));

        // How it works, step by step, each with where it happens.
        if !r.how.is_empty() {
            let mut steps = v_flex().gap(px(10.));
            for (i, st) in r.how.iter().enumerate() {
                let k = key.clone();
                let (file, line) = (st.file.clone(), st.line);
                let place = (!file.is_empty()).then(|| {
                    let shown = if line > 0 { format!("{file}:{line}") } else { file.clone() };
                    div()
                        .id(sid(format!("how-at-{i}")))
                        .text_xs()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_color(p.muted)
                        .cursor_pointer()
                        .hover(|s| s.text_color(p.link))
                        .child(shown)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.ensure_diff(&k, cx);
                            this.jump_to(&k, &file, line.max(1), cx);
                        }))
                });
                steps =
                    steps.child(
                        h_flex()
                            .items_start()
                            .gap_3()
                            .child(
                                div().w(px(14.)).flex_none().text_sm().text_color(p.faint).child(format!("{}", i + 1)),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(div().text_sm().line_height(px(22.)).text_color(p.body).child(
                                        self.find_sel(p, Pane::Main, &scroll, format!("how-{i}"), st.text.clone()),
                                    ))
                                    .children(place),
                            ),
                    );
            }
            col = col.child(v_flex().gap(px(12.)).child(heading(p, "How does it work?")).child(steps));
        }

        // What it touches beyond its own lines.
        if !r.touches.is_empty() {
            let mut list = v_flex().gap_0p5();
            for (i, t) in r.touches.iter().enumerate() {
                list = list.child(
                    h_flex()
                        .items_start()
                        .gap_2()
                        .text_sm()
                        .line_height(px(22.))
                        .child(div().flex_none().text_color(p.faint).child("–"))
                        .child(div().flex_1().min_w_0().text_color(p.body).child(self.find_sel(
                            p,
                            Pane::Main,
                            &scroll,
                            format!("touches-{i}"),
                            t.clone(),
                        ))),
                );
            }
            col = col.child(v_flex().gap(px(10.)).child(heading(p, "What does it touch?")).child(list));
        }

        // A review from before these questions were asked: its description stands in for them.
        if r.how.is_empty() && r.touches.is_empty() && !r.description.trim().is_empty() {
            col = col
                .child(
                    v_flex()
                        .gap(px(10.))
                        .child(h_flex().child(heading(p, "What does it change?").flex_1()).child(self.feedback_button(
                            p,
                            &key,
                            Block::Description,
                            cx,
                        )))
                        .child(div().text_sm().text_color(p.body).child(self.md_view_with_prs(
                            p,
                            Pane::Main,
                            &scroll,
                            "refined-desc".into(),
                            &r.description,
                            &repo,
                            cx,
                        ))),
                )
                .children(self.feedback_card(p, &key, &Block::Description, cx));
        }

        // What needs a look: the open issues, risks and questions, each a way into the walkthrough.
        let mut needs = v_flex().gap(px(14.));
        if open_findings.is_empty() {
            needs = needs
                .child(div().text_sm().text_color(p.muted).child("Nothing. No issues, risks or questions are open."));
        }
        for it in &open_findings {
            let (k, id) = (key.clone(), it.id.clone());
            let detail = (!it.detail.trim().is_empty()).then(|| {
                div().text_sm().line_height(px(20.)).text_color(p.muted).child(self.md_view_with_prs(
                    p,
                    Pane::Main,
                    &scroll,
                    sid(format!("needs-detail-{}", it.id)),
                    &it.detail,
                    &repo,
                    cx,
                ))
            });
            needs = needs.child(
                h_flex()
                    .id(sid(format!("needs-{}", it.id)))
                    .items_start()
                    .gap_3()
                    .cursor_pointer()
                    .rounded(px(6.))
                    .child(
                        div()
                            .w(px(64.))
                            .flex_none()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(kind_color(p, it.kind))
                            .child(kind_word(it.kind)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.fg)
                                    .hover(|s| s.text_color(p.link))
                                    .child(it.title.clone()),
                            )
                            .children(detail),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.open_item(&k, &id, cx))),
            );
        }
        col = col.child(v_flex().gap(px(12.)).child(heading(p, "What needs a look?")).child(needs));

        // Whether it should merge. A review from before this was asked led with its verdict.
        let merge = if r.merge.trim().is_empty() && !r.part.trim().is_empty() { &r.overall } else { &r.merge };
        if !merge.trim().is_empty() {
            col = col.child(v_flex().gap(px(10.)).child(heading(p, "Should it merge?")).child(
                div().text_sm().line_height(px(22.)).text_color(p.body).child(self.md_view_with_prs(
                    p,
                    Pane::Main,
                    &scroll,
                    "merge-call".into(),
                    merge,
                    &repo,
                    cx,
                )),
            ));
        }

        // The rest, folded away.
        col = col.child(div().w_full().h(px(1.)).bg(p.border));
        let mut folds = v_flex().gap_4();
        if rec.info.source == SourceKind::Gh {
            let count = match self.conversations.get(&key).map(|(_, c)| c) {
                Some(Ok(c)) if !c.comments.is_empty() => Some(c.comments.len().to_string()),
                _ => None,
            };
            folds = folds.child(fold(
                p,
                "toggle-conversation",
                "Conversation",
                count,
                self.show_conversation,
                cx,
                |this| this.show_conversation = !this.show_conversation,
            ));
            if self.show_conversation {
                folds = folds.child(self.render_conversation(p, rec, false, window, cx));
            }
        }
        folds = folds.child(fold(
            p,
            "toggle-brief",
            "Briefing for the review session",
            None,
            self.show_briefing,
            cx,
            |this| this.show_briefing = !this.show_briefing,
        ));
        if self.show_briefing {
            folds = folds
                .child(
                    h_flex()
                        .items_start()
                        .gap_2()
                        .child(div().flex_1().min_w_0().text_sm().child(self.md_view(
                            p,
                            Pane::Main,
                            &scroll,
                            "briefing".into(),
                            &r.agent_summary,
                            cx,
                        )))
                        .child(self.feedback_button(p, &key, Block::Briefing, cx)),
                )
                .children(self.feedback_card(p, &key, &Block::Briefing, cx));
        }
        if !rec.actions.is_empty() {
            let n = rec.actions.len().to_string();
            folds = folds.child(fold(p, "toggle-activity", "Activity", Some(n), self.show_activity, cx, |this| {
                this.show_activity = !this.show_activity
            }));
            if self.show_activity {
                let mut log = v_flex().gap_1();
                for a in rec.actions.iter().rev().take(30) {
                    let (txt, c) = match a.status {
                        ActionStatus::Pending => ("pending", p.yellow),
                        ActionStatus::Applied => ("done", p.green),
                        ActionStatus::Rejected => ("rejected", p.muted),
                        ActionStatus::Failed => ("failed", p.red),
                    };
                    log = log.child(
                        h_flex()
                            .gap_2()
                            .text_xs()
                            .child(state(txt, c))
                            .child(
                                div()
                                    .text_color(p.faint)
                                    .child(a.at.with_timezone(&chrono::Local).format("%b %d %H:%M").to_string()),
                            )
                            .child(
                                div().flex_1().min_w_0().truncate().child(sel(format!("act-{}", a.id), a.describe())),
                            )
                            .when(!a.error.is_empty() && a.status == ActionStatus::Failed, |d| {
                                d.child(div().text_color(p.red).child(short(&a.error, 80)))
                            }),
                    );
                }
                folds = folds.child(log);
            }
        }
        pane(col.child(folds))
    }

    /// For a stacked PR: what the whole stack does, a strip with a segment per PR (this one
    /// lit, the others colored by where their review stands), this PR's place in words, and
    /// the list of the stack's PRs from the bottom (merges first) up, folded away when it has
    /// more than three. A click on another PR of the stack opens it here; one assist doesn't
    /// keep opens on GitHub.
    fn render_stack_story(&self, p: &Pal, rec: &PrRecord, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let nav = crate::sync::stack_nav(rec, self.prs.values())?;
        // Merge order: the bottom first.
        let entries: Vec<&crate::sync::StackEntry> = nav.entries.iter().rev().collect();
        let size = entries.len();
        let at = entries.iter().position(|e| e.here).map_or(0, |i| i + 1);

        // The heading, with the stack's name and where it lands on the right.
        let mut aside = Vec::new();
        if let Some(name) = nav.story.as_ref().map(|s| s.name.clone()).filter(|n| !n.is_empty()) {
            aside.push(name);
        }
        aside.push(match &nav.base {
            Some(base) => format!("{size} PRs into {base}"),
            None => format!("{size} PRs"),
        });
        let head = h_flex()
            .gap_3()
            .child(heading(p, "What does the whole stack do?").flex_1())
            .child(div().flex_none().text_xs().text_color(p.faint).child(aside.join(" · ")));
        let goal = match nav.story.as_ref() {
            Some(story) => div()
                .debug_selector(|| "stack-goal".into())
                .text_size(px(15.))
                .line_height(px(24.))
                .text_color(p.fg)
                .child(sel("stack-goal", story.goal.clone())),
            None => {
                div().text_sm().text_color(p.muted).child("Review a PR of this stack to see what the whole stack does.")
            }
        };

        // A segment per PR.
        let mut strip = h_flex().w_full().items_center().gap(px(3.)).h(px(10.));
        for (i, e) in entries.iter().enumerate() {
            let color = if e.here { p.fg } else { segment_color(p, e.rec) };
            let tip = format!("{} · {}", e.label, e.title);
            let seg = div()
                .id(sid(format!("stack-seg-{i}")))
                .flex_1()
                .h(px(if e.here { 10. } else { 6. }))
                .rounded(px(2.))
                .bg(color)
                .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx));
            strip = strip.child(match (e.here, e.rec, e.url.clone()) {
                (false, Some(other), _) => {
                    let key = other.info.key();
                    seg.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| this.select(key.clone(), cx)))
                }
                (false, None, Some(url)) => seg.cursor_pointer().on_click(move |_, _, cx| cx.open_url(&url)),
                _ => seg,
            });
        }
        let place = div().text_xs().text_color(p.muted).child(position_line(at, size));

        // The list, folded away for a stack of more than three. Top first, as the PR list and
        // "below it" have it; the strip above reads in merge order, left to right.
        let folded = folds_stack_list(size) && !self.show_stack_list;
        let mut list = v_flex().gap_0p5();
        if !folded {
            for e in entries.iter().rev() {
                list = list.child(self.stack_row(p, e, cx));
            }
        }
        let toggle = folds_stack_list(size).then(|| {
            let label = if self.show_stack_list { "Hide the list".to_string() } else { format!("Show all {size} PRs") };
            div()
                .id("toggle-stack-list")
                .debug_selector(|| "toggle-stack-list".into())
                .text_sm()
                .text_color(p.muted)
                .cursor_pointer()
                .hover(|s| s.text_color(p.fg))
                .child(format!("{} {label}", if self.show_stack_list { "▾" } else { "▸" }))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.show_stack_list = !this.show_stack_list;
                    cx.notify();
                }))
        });
        Some(
            v_flex()
                .debug_selector(|| "stack-story".into())
                .gap(px(10.))
                .child(head)
                .child(goal)
                .child(v_flex().gap_1p5().pt_1().child(strip).child(place))
                .when(!folded, |d| d.child(list))
                .children(toggle),
        )
    }

    /// One PR of the stack in the Overview's list: its number as a link, its title, and
    /// where its review stands.
    fn stack_row(&self, p: &Pal, e: &crate::sync::StackEntry, cx: &mut Context<Self>) -> impl IntoElement {
        let id = format!("stack-row-{}", e.label);
        let selector = id.clone();
        let row = h_flex()
            .id(sid(id))
            .debug_selector(move || selector)
            .gap_2()
            .px_2()
            .py_1()
            .rounded(px(5.))
            .text_sm()
            .child(div().flex_none().w(px(56.)).text_xs().text_color(p.link).child(e.label.clone()))
            .child(div().flex_1().min_w_0().truncate().child(e.title.clone()));
        match (e.here, e.rec, e.url.clone()) {
            (true, _, _) => row.bg(p.selected).font_weight(FontWeight::MEDIUM).child(state("you are here", p.fg)),
            (false, Some(other), _) => {
                let key = other.info.key();
                row.cursor_pointer()
                    .hover(|s| s.bg(p.hover))
                    .children(stack_cue(p, other))
                    .children(review_cue(p, other))
                    .on_click(cx.listener(move |this, _, _, cx| this.select(key.clone(), cx)))
            }
            (false, None, Some(url)) => row
                .cursor_pointer()
                .text_color(p.muted)
                .hover(|s| s.bg(p.hover).text_color(p.fg))
                .child(Icon::new(IconName::ExternalLink).size_3().flex_none())
                .on_click(move |_, _, cx| cx.open_url(&url)),
            (false, None, None) => row.text_color(p.muted),
        }
    }

    /// Everyone's comments on the PR, newest first: the conversation, reviews and inline
    /// comments, with replies under the comment they answer.
    fn render_conversation(
        &mut self,
        p: &Pal,
        rec: &PrRecord,
        with_heading: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if rec.info.source != SourceKind::Gh {
            return div().into_any_element();
        }
        let key = rec.info.key();
        let mut col = v_flex().gap_2();
        let loaded = self.conversations.get(&key).map(|(_, c)| c.clone());
        let count = match &loaded {
            Some(Ok(c)) if !c.comments.is_empty() => c.comments.len().to_string(),
            _ => String::new(),
        };
        if with_heading {
            col = col.child(
                h_flex()
                    .gap_2()
                    .child(heading(p, "Conversation"))
                    .child(div().text_xs().text_color(p.faint).child(count))
                    .when(self.conversation_loading(&key), |d| {
                        d.child(div().text_xs().text_color(p.muted).child("updating…"))
                    }),
            );
        } else if self.conversation_loading(&key) {
            col = col.child(div().text_xs().text_color(p.muted).child("updating…"));
        }
        match &loaded {
            None => col = col.child(div().text_xs().text_color(p.muted).child("Loading comments…")),
            Some(Err(e)) => {
                col = col.child(
                    div().text_xs().text_color(p.red).child(format!("Couldn't load comments: {}", short(e, 200))),
                )
            }
            Some(Ok(c)) if c.comments.is_empty() => {
                col = col.child(div().text_xs().text_color(p.muted).child("No comments yet."))
            }
            Some(Ok(c)) => {
                // Who wrote each comment. The PR's author may only have an avatar from the list.
                let author = (rec.info.author.as_str(), rec.info.author_avatar.as_deref());
                let people = c.comments.iter().map(|cm| match cm.avatar.as_deref() {
                    None if cm.author.eq_ignore_ascii_case(author.0) => author,
                    url => (cm.author.as_str(), url),
                });
                self.ensure_avatars(people, cx);
                // No cards (a comment's code has its own border): a divider between threads.
                for (i, t) in c.threads().iter().enumerate() {
                    let thread = self.render_thread(p, rec, t, i, window, cx);
                    col = col.child(div().pt_3().border_t_1().border_color(p.border).child(thread));
                }
            }
        }
        col.into_any_element()
    }

    pub(super) fn render_walkthrough(
        &mut self,
        p: &Pal,
        rec: &PrRecord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let key = rec.info.key();
        // The latest walkthrough, unless you picked another.
        let walks = rec.walks();
        let Some(walk) = self.walk_shown.get(&key).copied().filter(|w| walks.contains(w)).or(rec.latest_walk()) else {
            return v_flex().id("walk").size_full().p_4().child(div().text_color(p.muted).child(match rec.status {
                ReviewStatus::Reviewing | ReviewStatus::Queued => "The walkthrough appears when the review finishes.",
                _ => "No walkthrough yet. Click Review.",
            }));
        };
        let items = rec.walk_items(walk).to_vec();
        let round = match walk {
            Walk::Round(i) => rec.rounds.get(i),
            Walk::Review => None,
        };
        let files = self.diffs.get(&key).map(|d| d.files.clone());
        let mut col =
            v_flex().id("walk").track_scroll(&self.finder.walk_scroll).size_full().overflow_y_scroll().p_4().gap_4();
        // Just after an item was handled, bring the next open one to the top, once.
        // Child 0 is the header, so item `ix` is child `ix + 1`.
        if let Some((k, handled)) = self.handled_now.take()
            && k == key
            && let Some(ix) = next_open_after(&items, &handled)
        {
            self.finder.walk_scroll.scroll_to_top_of_item(ix + 1);
            self.focused_item = Some(items[ix].id.clone());
        }
        let total = items.len();
        let steps = items.iter().filter(|i| !i.kind.is_finding()).count();
        let findings = total - steps;
        let open = items.iter().filter(|i| i.kind.is_finding() && i.status == ItemStatus::Open).count();
        let summary = match (steps, findings) {
            (0, f) => format!("{open} of {f} still open"),
            (s, 0) => format!("{s} step{} · nothing to flag", if s == 1 { "" } else { "s" }),
            (s, f) => format!("{s} step{} · {open} of {f} findings still open", if s == 1 { "" } else { "s" }),
        };
        // One child above the items, so item `ix` stays child `ix + 1`: the walkthrough
        // picker, what a round covers, the summary line and the new-commits notice.
        let mut header = v_flex().gap_2();
        if walks.len() > 1 {
            header = header.child(self.render_walk_picker(p, rec, &walks, walk, cx));
        }
        if let Some(r) = round {
            header = header
                .child(div().max_w(px(720.)).text_color(p.fg).child(sel("round-overall", r.overall.clone())))
                .when(r.rewritten, |d| {
                    d.child(state(
                        "The branch was rebased or force-pushed, so this compares its commits before and after.",
                        p.yellow,
                    ))
                });
        }
        header = header
            .child(
                div()
                    .text_xs()
                    .text_color(p.muted)
                    .child(format!("{summary} · in the order the change runs, not file order")),
            )
            .children(self.render_new_commits_notice(p, rec, cx));
        col = col.child(header);
        if total == 0 {
            col = col.child(div().text_color(p.muted).child(if round.is_some() {
                "Nothing in the new commits needs a look."
            } else {
                "Nothing needs a look. See Overview for the summary."
            }));
        }
        for (ix, item) in items.iter().enumerate() {
            let folded =
                item.status != ItemStatus::Open && !self.expanded_items.contains(&format!("{key}|{}", item.id));
            col = col.child(if folded {
                self.render_folded_item(p, &key, ix, item, cx).into_any_element()
            } else {
                self.render_item(p, &key, ix, item, files.as_deref(), window, cx).into_any_element()
            });
        }
        col
    }

    /// The PR's walkthroughs, newest first: pick one to read. The latest is shown unless you pick.
    fn render_walk_picker(
        &self,
        p: &Pal,
        rec: &PrRecord,
        walks: &[Walk],
        shown: Walk,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let key = rec.info.key();
        let now = chrono::Utc::now();
        let mut row = h_flex().flex_wrap().gap_1().text_xs();
        for (n, w) in walks.iter().copied().enumerate() {
            let active = w == shown;
            let k = key.clone();
            row = row.child(
                div()
                    .id(sid(format!("walk-{n}")))
                    .px_2()
                    .py_0p5()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .text_color(if active { p.fg } else { p.muted })
                    .when(active, |d| d.bg(p.selected).font_weight(FontWeight::MEDIUM))
                    .when(!active, |d| d.hover(|s| s.bg(p.hover).text_color(p.fg)))
                    .child(rec.walk_label(w, now))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.walk_shown.insert(k.clone(), w);
                        this.focused_item = None;
                        this.finder.walk_scroll.scroll_to_item(0);
                        cx.notify();
                    })),
            );
        }
        row
    }

    /// Shown while the latest head has no walkthrough: says so, and offers to walk through
    /// the new commits (or says that it's doing it, or why it couldn't).
    fn render_new_commits_notice(&self, p: &Pal, rec: &PrRecord, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if !rec.is_stale() {
            return None;
        }
        let key = rec.info.key();
        let busy = matches!(rec.status, ReviewStatus::Reviewing | ReviewStatus::Queued);
        let walking = self.round_jobs.contains(&key);
        let failed =
            (rec.status == ReviewStatus::Reviewed && !rec.status_note.is_empty()).then(|| rec.status_note.clone());
        Some(
            v_flex()
                .gap_1()
                .child(
                    h_flex()
                        .gap_2()
                        .child(state("New commits since this walkthrough", p.yellow))
                        .when(walking, |d| {
                            d.child(div().text_xs().text_color(p.muted).child(match rec.status {
                                ReviewStatus::Queued => "Queued…",
                                _ => "Walking through them…",
                            }))
                        })
                        .when(!busy, |d| {
                            d.child(
                                Button::new("walk-new-commits")
                                    .label("Walk through new commits")
                                    .xsmall()
                                    .outline()
                                    .tooltip("Review Assist reads only what changed since this walkthrough")
                                    .on_click(cx.listener(move |this, _, _, cx| this.request_round(&key, cx))),
                            )
                        }),
                )
                .children(failed.map(|e| div().text_xs().text_color(p.red).child(sel("round-failed", short(&e, 400))))),
        )
    }

    /// A handled item as one line: its title and how it was handled. A click opens it up.
    fn render_folded_item(
        &mut self,
        p: &Pal,
        key: &str,
        ix: usize,
        item: &WalkItem,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let expand = format!("{key}|{}", item.id);
        item_frame(p, ix)
            .id(sid(format!("item-{}", item.id)))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.expanded_items.insert(expand.clone());
                cx.notify();
            }))
            .child(
                h_flex()
                    .gap_2()
                    // Lines up with an open item's text, which sits after its 2 px rule.
                    .ml(px(2.))
                    .px_3()
                    .py_1p5()
                    .rounded(px(4.))
                    .hover(|s| s.bg(p.hover))
                    .child(div().text_xs().text_color(p.faint).child(item_number(item)))
                    .child(state(kind_word(item.kind), kind_color(p, item.kind)).opacity(0.55))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(p.muted)
                            .line_through()
                            .child(item.title.clone()),
                    )
                    .children(status_word(p, item))
                    .child(div().text_xs().text_color(p.muted).child("▸")),
            )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_item(
        &mut self,
        p: &Pal,
        key: &str,
        ix: usize,
        item: &WalkItem,
        files: Option<&[crate::diff::FilePatch]>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let done = item.status != ItemStatus::Open;
        let is_step = !item.kind.is_finding();
        let kc = kind_color(p, item.kind);
        // Lines the diff doesn't show take no comment, here or on GitHub. Findings should
        // sit where the reviewer would comment, so one that doesn't is marked.
        let anchor = files.map(|f| crate::diff::anchor(f, &item.file, item.line_start, item.line_end));
        let off_diff = !is_step && anchor.is_some_and(|a| !a.in_diff());
        let input = self.item_input(key, &item.id, window, cx);
        let ctx = self.item_context(key, &item.id);
        // Questions asked here are answered in the review session's chat, not under the item.
        let busy_here = self.chat_busy.contains_key(key)
            && self
                .rec(key)
                .and_then(|r| r.chat.iter().rev().find(|m| m.role == Role::User))
                .is_some_and(|m| m.context == ctx);

        // The draft comments written from this item, and the composer if it was opened here.
        // Other comments on these lines show in Files and Review, not here.
        let place = ComposerPlace::Item(item.id.clone());
        let ws = cx.entity().downgrade();
        let composer = self.composer.clone().filter(|c| c.is_at(key, &place));
        let drafts: Vec<DraftComment> =
            self.rec(key).map(|r| r.draft.written_from(&item.id).cloned().collect()).unwrap_or_default();

        // Its text, with find matches marked, in reading order.
        let scroll = self.finder.walk_scroll.clone();
        let title = self.find_sel(p, Pane::Main, &scroll, format!("item-title-{}", item.id), item.title.clone());
        let detail = self.find_sel(p, Pane::Main, &scroll, format!("item-detail-{}", item.id), item.detail.clone());
        let why =
            self.find_sel(p, Pane::Main, &scroll, format!("item-why-{}", item.id), format!("· {}", item.order_reason));

        // The lines it points at, drawn by the diff view so they get syntax highlighting.
        let code: AnyElement = match self.snippet_state(key, item, cx) {
            Some((state, lines)) => {
                let rem = window.rem_size();
                let row = rem * (f32::from(cx.theme().mono_font_size) / 16.) * 1.6;
                let range = DiffLineRange::new(item.file.clone(), DiffSide::Modified, item.line_start, item.line_end);
                let mut decorations = vec![DiffDecoration::new(range).with_background(kc.opacity(0.14))];
                decorations.extend(comments::decorations(p, composer.as_ref().map(|c| &c.lines), &drafts));
                let (this, k_add, pl, st) = (ws.clone(), key.to_string(), place.clone(), state.clone());
                let area = div()
                    .id(sid(format!("snippet-{}", item.id)))
                    .w_full()
                    .h(row * (lines.min(24) + 1) as f32 + px(2.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(p.border)
                    .overflow_hidden();
                let found = self.find_in_snippet(p, key, ix, item, &state, cx);
                let diff = Diff::new(&state)
                    .span_highlights(found)
                    .header_visible(false)
                    .hunk_separator(DiffHunkSeparator::Simple)
                    .decorations(decorations)
                    .on_add_annotation(move |range: &DiffLineRange, window, cx| {
                        let _ = this.update(cx, |ws, cx| ws.open_composer(&k_add, pl.clone(), &st, range, window, cx));
                    });
                comments::pick_area(&ws, key, place.clone(), &state, area, diff).into_any_element()
            }
            None => div()
                .p_2()
                .rounded(px(4.))
                .border_1()
                .border_color(p.border)
                .text_xs()
                .text_color(p.muted)
                .child(match anchor {
                    None => "Loading diff…".to_string(),
                    Some(crate::diff::Anchor::FileNotInDiff) => format!(
                        "This PR doesn't change {}, so you can't comment on it here or on GitHub. Comment on the change it relates to in Files.",
                        item.file
                    ),
                    Some(_) => {
                        "These lines are outside the diff, so you can't comment on them here or on GitHub (see Files)."
                            .to_string()
                    }
                })
                .into_any_element(),
        };

        let (k_jump, file, line) = (key.to_string(), item.file.clone(), item.line_start);
        let (k_res, id_res) = (key.to_string(), item.id.clone());
        let (k_dis, id_dis) = (key.to_string(), item.id.clone());
        let (k_re, id_re) = (key.to_string(), item.id.clone());
        let fold = format!("{key}|{}", item.id);
        let item_id = item.id.clone();
        let focused = self.focused_item.as_deref() == Some(item.id.as_str());
        let mono = cx.theme().mono_font_family.clone();

        // No card: a divider above, and a 2 px rule on the left that marks the focused item
        // (transparent on the others, so the text doesn't shift).
        let body = v_flex()
            .gap_2()
            .pl_3()
            .border_l_2()
            .border_color(if focused { p.fg } else { gpui_kit::transparent_black() })
            .when(done, |d| d.opacity(0.55))
            .child(
                // A handled item folds back to one line on a click on its header. The
                // feedback link stops its own click, so it doesn't fold the item too.
                h_flex()
                    .id(sid(format!("item-head-{}", item.id)))
                    .debug_selector({
                        let id = item.id.clone();
                        move || format!("item-head-{id}")
                    })
                    .gap_2()
                    .when(done, |d| {
                        d.cursor_pointer().on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                            if is_plain_click(e) {
                                this.expanded_items.remove(&fold);
                                cx.notify();
                            }
                        }))
                    })
                    .child(div().text_xs().text_color(p.faint).child(item_number(item)))
                    .child(state(kind_word(item.kind), kc))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_weight(FontWeight::SEMIBOLD)
                            .when(done, |d| d.line_through())
                            .child(title),
                    )
                    .when(off_diff, |d| d.child(state("not in the diff", p.yellow)))
                    .children(status_word(p, item))
                    .child(self.feedback_button(p, key, Block::Item(item.id.clone()), cx))
                    .when(done, |d| d.child(div().text_xs().text_color(p.muted).child("▾"))),
            )
            .child(div().max_w(px(720.)).child(detail))
            .children(self.feedback_card(p, key, &Block::Item(item.id.clone()), cx))
            .child(
                h_flex()
                    .gap_2()
                    .text_xs()
                    .child(
                        div()
                            .id(sid(format!("jump-{}", item.id)))
                            .flex_none()
                            .cursor_pointer()
                            .font_family(mono)
                            .text_color(p.muted)
                            .hover(|s| s.text_color(p.fg).underline())
                            .tooltip(|window, cx| gpui_kit::component::tooltip::Tooltip::new("Jump to file").build(window, cx))
                            .child(format!("{}:{} ↗", item.file, item.line_start))
                            .on_click(cx.listener(move |this, _, _, cx| this.jump_to(&k_jump, &file, line, cx))),
                    )
                    .child(div().flex_1().min_w_0().text_color(p.faint).truncate().child(why)),
            )
            .child(code)
            .children(
                drafts
                    .iter()
                    .filter(|c| composer.as_ref().is_none_or(|k| k.editing.as_deref() != Some(c.id.as_str())))
                    .map(|c| comments::draft_card(p, &ws, key, c, place.clone(), true)),
            )
            .when_some(composer.as_ref(), |d, c| d.child(comments::composer_card(p, &ws, c)))
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().child(Textarea::new(&input).small()))
                    .child({
                        let (k, ctx, input) = (key.to_string(), ctx.clone(), input.clone());
                        Button::new(sid(format!("cc-{}", item.id)))
                            .label("Claude Code")
                            .xsmall()
                            .ghost()
                            .tooltip("Asks this in Claude Code in your terminal, with the item as context: the same session, with your skills and tools")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let text = input.read(cx).value().to_string();
                                input.update(cx, |s, cx| s.clean(window, cx));
                                if let Some(c) = ctx.clone() {
                                    this.ask_in_claude_code(&k, text, Asked::Item(c), cx);
                                }
                            }))
                    })
                    .when(busy_here, |d| d.child(div().text_xs().text_color(p.muted).child("thinking…")))
                    .when(!done, |d| {
                        d.child(
                            Button::new(sid(format!("res-{}", item.id)))
                                .label(if is_step { "Got it" } else { "Resolve" })
                                .xsmall()
                                .ghost()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.add_action(&k_res, ActionKind::ResolveItem, String::new(), id_res.clone(), cx)
                                })),
                        )
                    })
                    .when(!done && !is_step, |d| {
                        d.child(
                            Button::new(sid(format!("dis-{}", item.id))).label("Dismiss").xsmall().ghost().on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.add_action(&k_dis, ActionKind::DismissItem, String::new(), id_dis.clone(), cx)
                                }),
                            ),
                        )
                    })
                    .when(done, |d| {
                        d.child(Button::new(sid(format!("re-{}", item.id))).label("Reopen").xsmall().ghost().on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.add_action(&k_re, ActionKind::ReopenItem, String::new(), id_re.clone(), cx)
                            }),
                        ))
                    }),
            );

        item_frame(p, ix)
            .id(sid(format!("item-{}", item.id)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.focused_item = Some(item_id.clone());
                cx.notify();
            }))
            .child(body)
    }

    pub(super) fn render_files(&mut self, p: &Pal, rec: &PrRecord, cx: &mut Context<Self>) -> AnyElement {
        let key = rec.info.key();
        if let Some(err) = self.diff_errors.get(&key) {
            return h_flex()
                .size_full()
                .p_4()
                .child(div().text_color(p.red).child(format!("Couldn't load the diff: {err}")))
                .into_any_element();
        }
        let tracker = self.sticky_headers.entry(key.clone()).or_default().clone();
        let found = self.find_in_diff(p, &key, cx);
        let Some(d) = self.diffs.get(&key) else {
            return h_flex()
                .size_full()
                .p_4()
                .child(div().text_color(p.muted).child("Loading diff…"))
                .into_any_element();
        };
        // Findings mark the diff; the walkthrough's steps stay in the walkthrough.
        let items: Vec<WalkItem> = rec.current_items().filter(|i| i.kind.is_finding()).cloned().collect();
        let mut per_file: HashMap<String, usize> = HashMap::new();
        for it in items.iter().filter(|i| i.status == ItemStatus::Open) {
            *per_file.entry(it.file.clone()).or_default() += 1;
        }

        // The changed files as a folder tree, like Zed's project panel.
        let mut list =
            v_flex().id("file-list").size_full().overflow_y_scroll().border_r_1().border_color(p.border).py_1();
        let empty = HashSet::new();
        let collapsed = self.collapsed_dirs.get(&key).unwrap_or(&empty);
        let selected = self.selected_file.get(&key);
        let paths: Vec<&str> = d.files.iter().map(|f| f.path.as_str()).collect();
        for row in file_tree::rows(&paths, collapsed) {
            match row.kind {
                file_tree::RowKind::Dir { path, label, expanded, files } => {
                    // A folded-shut folder still shows what's inside: open findings, and the open file.
                    let (n, has_selected) = if expanded {
                        (0, false)
                    } else {
                        let inside = || files.iter().map(|&i| &d.files[i].path);
                        (
                            inside().map(|f| per_file.get(f).copied().unwrap_or(0)).sum(),
                            inside().any(|f| Some(f) == selected),
                        )
                    };
                    let k = key.clone();
                    let toggled = path.clone();
                    list = list.child(
                        tree_row(p, sid(format!("dir-{path}")), row.depth)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let shut = this.collapsed_dirs.entry(k.clone()).or_default();
                                if !shut.remove(&toggled) {
                                    shut.insert(toggled.clone());
                                }
                                cx.notify();
                            }))
                            .child(
                                tree_slot().child(
                                    Icon::new(if expanded { IconName::ChevronDown } else { IconName::ChevronRight })
                                        .size_3()
                                        .text_color(p.muted),
                                ),
                            )
                            .child(
                                Icon::new(if expanded { IconName::FolderOpen } else { IconName::Folder })
                                    .size_3p5()
                                    .flex_none()
                                    .text_color(p.muted),
                            )
                            .child(div().flex_1().min_w_0().truncate().child(label))
                            .when(has_selected, |d| d.child(div().size(px(6.)).rounded_full().bg(p.fg)))
                            .when(n > 0, |d| d.child(div().text_color(p.faint).child(n.to_string()))),
                    );
                }
                file_tree::RowKind::File { index, name } => {
                    let f = &d.files[index];
                    let path = f.path.clone();
                    let k = key.clone();
                    let n = per_file.get(&f.path).copied().unwrap_or(0);
                    let is_selected = selected == Some(&f.path);
                    list = list.child(
                        tree_row(p, sid(format!("f-{}", f.path)), row.depth)
                            .when(is_selected, |d| d.bg(p.selected))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.selected_file.insert(k.clone(), path.clone());
                                if let Some(d) = this.diffs.get(&k) {
                                    d.state.update(cx, |s, cx| s.scroll_to_file(&path, cx));
                                }
                                cx.notify();
                            }))
                            .child(tree_slot())
                            .child(Icon::new(IconName::File).size_3p5().flex_none().text_color(p.muted))
                            .child(div().flex_1().min_w_0().truncate().child(name))
                            .when(n > 0, |d| d.child(div().text_color(p.faint).child(n.to_string())))
                            .child(div().text_color(p.green).child(format!("+{}", f.additions)))
                            .child(div().text_color(p.red).child(format!("-{}", f.deletions))),
                    );
                }
            }
        }

        // Walkthrough items, your draft comments and the composer appear under the line
        // they point at. One annotation per line holds all of them.
        // Replies show under their threads in the Conversation, not here.
        let drafts: Vec<DraftComment> = rec.draft.comments.iter().filter(|c| c.reply_to.is_none()).cloned().collect();
        let composer = self.composer.clone().filter(|c| c.is_at(&key, &ComposerPlace::Files));
        // Comments on whole files (GitHub's, yours and the composer) go under the file's header.
        let file_threads: Vec<crate::source::Thread> = match self.conversations.get(&key) {
            Some((_, Ok(conv))) => {
                conv.threads().into_iter().filter(|t| t.root.code.as_ref().is_some_and(|c| c.start == 0)).collect()
            }
            _ => Vec::new(),
        };
        let mut file_paths: Vec<String> = file_threads
            .iter()
            .filter_map(|t| t.root.code.as_ref().map(|c| c.path.clone()))
            .chain(drafts.iter().filter(|c| c.lines.is_file()).map(|c| c.lines.path.clone()))
            .chain(composer.iter().filter(|c| c.lines.is_file()).map(|c| c.lines.path.clone()))
            .filter(|path| d.files.iter().any(|f| &f.path == path))
            .collect();
        file_paths.sort();
        file_paths.dedup();
        let mut at: Vec<DiffLinePosition> = items
            .iter()
            .filter(|i| i.status == ItemStatus::Open)
            .map(|i| DiffLinePosition::new(i.file.clone(), DiffSide::Modified, i.line_end))
            .chain(
                drafts
                    .iter()
                    .map(|c| DiffLinePosition::new(c.lines.path.clone(), comments::side(&c.lines), c.lines.end)),
            )
            .chain(
                composer
                    .iter()
                    .map(|c| DiffLinePosition::new(c.lines.path.clone(), comments::side(&c.lines), c.lines.end)),
            )
            .filter(|pos| d.state.read(cx).has_line(pos))
            .collect();
        let mut seen = std::collections::HashSet::new();
        at.retain(|pos| seen.insert((pos.path().clone(), pos.side() == DiffSide::Modified, pos.line())));
        let annotations: Vec<DiffAnnotation> = at
            .into_iter()
            .map(|pos| {
                let id = format!("ann-{}-{}-{}", pos.path(), pos.side() == DiffSide::Modified, pos.line());
                DiffAnnotation::line(sid(id), pos)
            })
            .chain(file_paths.into_iter().map(|path| DiffAnnotation::file(sid(format!("file-ann-{path}")), path)))
            .collect();
        let decorations = comments::decorations(p, composer.as_ref().map(|c| &c.lines), &drafts);
        let pal = *p;
        let ws = cx.entity().downgrade();
        let (this, k_ask, k_ask2) = (ws.clone(), key.clone(), key.clone());
        let (state, area_state, area_ws) = (d.state.clone(), d.state.clone(), ws.clone());
        // Each header reports where it was drawn, for the header pinned at the top.
        let file_ixs: HashMap<SharedString, usize> =
            d.state.read(cx).files().iter().enumerate().rev().map(|(i, f)| (f.path().clone(), i)).collect();
        let probes = tracker.clone();
        // Your own PR has no review to comment in, and a branch has no GitHub.
        let can_comment = rec.info.source == SourceKind::Gh && !self.is_own_pr(&key);
        let (w_file, k_file) = (ws.clone(), key.clone());
        let diff = Diff::new(&d.state)
            .render_header(move |file: &DiffFile, _, _| {
                let ix = file_ixs.get(file.path()).copied();
                let comment = can_comment.then(|| file_comment_button("file-comment", &w_file, &k_file, file));
                file_header(&pal, file, comment).relative().when_some(ix, |d, ix| d.child(sticky::probe(&probes, ix)))
            })
            .on_add_annotation(move |range: &DiffLineRange, window, cx| {
                let _ =
                    this.update(cx, |ws, cx| ws.open_composer(&k_ask, ComposerPlace::Files, &state, range, window, cx));
            })
            .annotations(annotations)
            .decorations(decorations)
            .span_highlights(found)
            .render_annotation(move |ann: &DiffAnnotation, _, _| {
                let Some(pos) = ann.position() else {
                    let path = ann.path().as_ref();
                    let on_file = |l: &LineRef| l.is_file() && l.path == path;
                    let editing =
                        |c: &DraftComment| composer.as_ref().is_some_and(|k| k.editing.as_ref() == Some(&c.id));
                    return v_flex()
                        .gap_1()
                        .children(
                            file_threads
                                .iter()
                                .filter(|t| t.root.code.as_ref().is_some_and(|c| c.path == path))
                                .map(|t| comments::file_thread(&pal, t)),
                        )
                        .children(
                            drafts
                                .iter()
                                .filter(|c| on_file(&c.lines) && !editing(c))
                                .map(|c| comments::draft_card(&pal, &ws, &k_ask2, c, ComposerPlace::Files, false)),
                        )
                        .children(
                            composer
                                .as_ref()
                                .filter(|c| on_file(&c.lines))
                                .map(|c| comments::composer_card(&pal, &ws, c)),
                        );
                };
                let (path, line, modified) = (ann.path().as_ref(), pos.line(), pos.side() == DiffSide::Modified);
                let mut col = v_flex().gap_1();
                for it in items
                    .iter()
                    .filter(|i| modified && i.status == ItemStatus::Open && i.file == path && i.line_end == line)
                {
                    col = col.child(
                        v_flex()
                            .mx_2()
                            .my_1()
                            .p_2()
                            .rounded(px(4.))
                            .border_l_2()
                            .border_color(kind_color(&pal, it.kind))
                            .bg(pal.elevated)
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(super::theme::state(
                                        format!("{} {}", kind_word(it.kind), it.id),
                                        kind_color(&pal, it.kind),
                                    ))
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(sel(format!("ann-title-{}", it.id), it.title.clone())),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(pal.muted)
                                    .child(sel(format!("ann-detail-{}", it.id), it.detail.clone())),
                            ),
                    );
                }
                let here = |l: &LineRef| l.path == path && l.modified == modified && l.end == line;
                for c in drafts.iter().filter(|c| here(&c.lines)) {
                    let editing = composer.as_ref().is_some_and(|k| k.editing.as_deref() == Some(c.id.as_str()));
                    if !editing {
                        col = col.child(comments::draft_card(&pal, &ws, &k_ask2, c, ComposerPlace::Files, true));
                    }
                }
                if let Some(c) = composer.as_ref().filter(|c| here(&c.lines)) {
                    col = col.child(comments::composer_card(&pal, &ws, c));
                }
                col
            });

        let hint = div()
            .px_3()
            .py_1()
            .text_xs()
            .text_color(p.muted)
            .border_b_1()
            .border_color(p.border)
            .child("Press + and drag to pick lines (or select them, then press +) to comment on them or ask the review session.");
        // The header of the file at the top, pinned over the diff (see `sticky`). Jumps the
        // pinned header can't follow frame by frame: a drag on the scrollbar, and the keys
        // that move by pages or to the end.
        let pinned = tracker.borrow().shown().and_then(|pin| {
            let s = d.state.read(cx);
            let file = s.files().get(pin.file)?;
            let collapsed = s.is_file_collapsed(file.path());
            let comment =
                can_comment.then(|| file_comment_button("pinned-file-comment", &cx.entity().downgrade(), &key, file));
            Some((pin.file, pinned_header(p, &d.state, file, collapsed, comment).into_any_element()))
        });
        let (t_down, t_up, t_out, t_key) = (tracker.clone(), tracker.clone(), tracker.clone(), tracker.clone());
        let area = div()
            .id("files-diff")
            .debug_selector(|| "files-diff".into())
            .size_full()
            .capture_any_mouse_down(move |e, _, _| t_down.borrow_mut().pressed(f32::from(e.position.x)))
            .capture_any_mouse_up(move |_, _, _| t_up.borrow_mut().scrub(false))
            .on_mouse_up_out(MouseButton::Left, move |_, _, _| t_out.borrow_mut().scrub(false))
            .capture_key_down(move |e, _, _| {
                if matches!(e.keystroke.key.as_str(), "pageup" | "pagedown" | "home" | "end") {
                    t_key.borrow_mut().lost();
                }
            });
        let diff_column = v_flex().size_full().min_w_0().child(hint).child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(comments::pick_area(&area_ws, &key, ComposerPlace::Files, &area_state, area, diff))
                // Inside the diff's 1px border.
                .child(
                    div()
                        .absolute()
                        .top(px(1.))
                        .left(px(1.))
                        .right(px(1.))
                        .bottom(px(1.))
                        .child(sticky::Pinned::new(&tracker, pinned)),
                ),
        );
        // Drag the file list's edge to resize it; the width is remembered.
        let ws_resize = cx.entity().downgrade();
        h_resizable("files")
            .on_resize(move |state, _, cx| {
                if let Some(w) = state.read(cx).sizes().first().map(|s| f32::from(*s)) {
                    let _ = ws_resize.update(cx, |this, _| this.set_files_width(w));
                }
            })
            .child(resizable_panel().size(px(self.cfg.files_width)).size_range(px(140.)..px(900.)).fixed().child(list))
            .child(resizable_panel().child(diff_column))
            .into_any_element()
    }
}

/// The number an item shows: its id's, so "resolve W7" in the session is the item marked 7,
/// whichever walkthrough holds it.
/// What the Overview says when new commits came in after the review but none of them needs
/// a look: CI, lint or test fixes, rebases.
pub(super) const QUIET_SINCE_REVIEW: &str =
    "There has been some activity on the PR since you reviewed last, but none needs your attention.";

/// A stack of more than this many PRs shows only its strip until you open its list.
const STACK_LIST_FOLDS_ABOVE: usize = 3;

/// Whether the Overview folds a stack's list of PRs away at first.
pub(super) fn folds_stack_list(size: usize) -> bool {
    size > STACK_LIST_FOLDS_ABOVE
}

/// A PR's place in its stack in words, without PR numbers: "7th of 11 · builds on the 6 PRs
/// below it · 4 PRs build on it". `at` counts from the bottom, 1 first; 0 when unknown.
pub(super) fn position_line(at: usize, size: usize) -> String {
    if at == 0 || size == 0 {
        return format!("{size} PRs");
    }
    let below = match at - 1 {
        0 => "merges first".to_string(),
        1 => "builds on the PR below it".to_string(),
        n => format!("builds on the {n} PRs below it"),
    };
    let above = match size.saturating_sub(at) {
        0 => "nothing builds on it yet".to_string(),
        1 => "1 PR builds on it".to_string(),
        n => format!("{n} PRs build on it"),
    };
    format!("{} of {size} · {below} · {above}", ordinal(at))
}

/// "1 risk to look at ↓", in the color of the worst open finding; "Nothing to look at"
/// when none is open.
fn to_look_at(p: &Pal, open: &[&WalkItem]) -> Part {
    if open.is_empty() {
        return Part::Plain("Nothing to look at".into());
    }
    let mut words = Vec::new();
    for (kind, word) in [(ItemKind::Issue, "issue"), (ItemKind::Risk, "risk"), (ItemKind::Question, "question")] {
        let n = open.iter().filter(|i| i.kind == kind).count();
        if n > 0 {
            words.push(format!("{n} {word}{}", if n == 1 { "" } else { "s" }));
        }
    }
    let worst = if open.iter().any(|i| i.kind == ItemKind::Issue) {
        ItemKind::Issue
    } else if open.iter().any(|i| i.kind == ItemKind::Risk) {
        ItemKind::Risk
    } else {
        ItemKind::Question
    };
    Part::Marked(format!("{} to look at ↓", words.join(", ")), kind_color(p, worst), FontWeight::MEDIUM)
}

/// A fold's toggle line: "▸ Conversation 12". A click opens or closes it.
fn fold(
    p: &Pal,
    id: &'static str,
    label: &str,
    count: Option<String>,
    open: bool,
    cx: &mut Context<Workspace>,
    toggle: impl Fn(&mut Workspace) + 'static,
) -> impl IntoElement {
    h_flex()
        .id(id)
        .debug_selector(move || id.into())
        .gap_2()
        .text_sm()
        .text_color(p.muted)
        .cursor_pointer()
        .hover(|s| s.text_color(p.fg))
        .child(format!("{} {label}", if open { "▾" } else { "▸" }))
        .children(count.map(|c| div().text_color(p.faint).child(c)))
        .on_click(cx.listener(move |this, _, _, cx| {
            toggle(this);
            cx.notify();
        }))
}

/// A stack strip segment's color for a PR other than the open one: red or yellow while its
/// review has an open issue or risk, gray once reviewed, a lighter gray while it asks for
/// your review, and the border color when nothing is known.
fn segment_color(p: &Pal, rec: Option<&PrRecord>) -> Hsla {
    let Some(rec) = rec else { return p.border };
    let open = |kind: ItemKind| rec.current_items().any(|i| i.kind == kind && i.status == ItemStatus::Open);
    if rec.review.is_none() {
        return if rec.info.review_requested { p.faint } else { p.border };
    }
    if open(ItemKind::Issue) {
        p.red
    } else if open(ItemKind::Risk) || open(ItemKind::Question) {
        p.yellow
    } else {
        p.muted
    }
}

/// Where another PR of the stack's review stands, when assist reviewed it: "1 issue" in red,
/// "1 risk" in yellow, "reviewed" in gray.
fn review_cue(p: &Pal, rec: &PrRecord) -> Option<Div> {
    rec.review.as_ref()?;
    let open = |kind: ItemKind| rec.current_items().filter(|i| i.kind == kind && i.status == ItemStatus::Open).count();
    let plural = |n: usize, w: &str| format!("{n} {w}{}", if n == 1 { "" } else { "s" });
    Some(match (open(ItemKind::Issue), open(ItemKind::Risk)) {
        (0, 0) => state("reviewed", p.muted),
        (0, r) => state(plural(r, "risk"), p.yellow),
        (i, _) => state(plural(i, "issue"), p.red),
    })
}

fn item_number(item: &WalkItem) -> String {
    item.id.trim_start_matches(['W', 'w']).to_string()
}

/// How a handled item was handled, as a muted word; None while it is open.
fn status_word(p: &Pal, item: &WalkItem) -> Option<Div> {
    match item.status {
        ItemStatus::Open => None,
        ItemStatus::Resolved => Some(state(if item.kind.is_finding() { "resolved" } else { "seen" }, p.muted)),
        ItemStatus::Dismissed => Some(state("dismissed", p.muted)),
    }
}

/// One walkthrough item's place in the list: a divider above every item but the first.
/// It is a direct child of the scrolling column, so item `ix` stays child `ix + 1`.
fn item_frame(p: &Pal, ix: usize) -> Div {
    v_flex().when(ix > 0, |d| d.pt_4().border_t_1().border_color(p.border))
}

/// A single left click that didn't move: not a drag that selected text in the title, and
/// not the double or triple click that selects a word or the line.
fn is_plain_click(e: &ClickEvent) -> bool {
    match e {
        ClickEvent::Mouse(m) => {
            let moved = m.up.position - m.down.position;
            e.standard_click() && e.click_count() == 1 && moved.x.abs() < px(4.) && moved.y.abs() < px(4.)
        }
        _ => e.standard_click(),
    }
}

/// The PR header's meta line: "author · #12 · branch → base", then where the review stands.
/// The stack is the Overview's first section, so it isn't repeated here. Only states that
/// aren't the default get color.
fn header_meta(p: &Pal, rec: &PrRecord) -> Vec<Part> {
    let mut parts = vec![Part::Plain(rec.info.author.clone())];
    if rec.info.number.is_some() {
        parts.push(Part::Plain(rec.info.label()));
    }
    parts.push(Part::Plain(format!("{} → {}", rec.info.branch, rec.info.base)));
    if rec.info.source == SourceKind::Git {
        parts.push(Part::Plain("branch (git only)".into()));
    }
    if let Some(s) = rec.info.remote_status() {
        parts.push(match rec.info.my_review {
            Some(MyReview::Approved) => Part::Marked(s.into(), p.green, FontWeight::MEDIUM),
            Some(MyReview::ChangesRequested) => Part::Marked(s.into(), p.red, FontWeight::MEDIUM),
            _ => Part::Plain(s.into()),
        });
    }
    if rec.is_stale() {
        parts.push(Part::Marked("reviewed an older head".into(), p.yellow, FontWeight::MEDIUM));
    }
    parts
}

/// Where another PR of the stack stands, in a word, when that isn't the default.
fn stack_cue(p: &Pal, rec: &PrRecord) -> Option<Div> {
    let i = &rec.info;
    Some(if i.is_approved() {
        state("approved", p.green)
    } else if i.my_review == Some(MyReview::ChangesRequested)
        || i.review_decision.as_deref() == Some("CHANGES_REQUESTED")
    {
        state("changes requested", p.red)
    } else if i.review_requested {
        state("asks you", p.yellow)
    } else if Workspace::is_mine(rec) {
        state("yours", p.muted)
    } else if i.is_draft {
        state("draft", p.muted)
    } else {
        return None;
    })
}

/// What a file's header in the Files tab's diff reads, after its collapse toggle: the path,
/// the lines added and removed, and whether the file is new, deleted or renamed. The header
/// in the diff and the copy pinned at the top both come from here, so whatever is added to
/// it shows on both.
fn file_header(p: &Pal, file: &DiffFile, comment: Option<Button>) -> Div {
    let name = match (file.original_path(), file.modified_path()) {
        (Some(old), Some(new)) if old != new => format!("{old} → {new}"),
        _ => file.path().to_string(),
    };
    let status = match file.status() {
        DiffFileStatus::Added => Some("Added file"),
        DiffFileStatus::Deleted => Some("Deleted file"),
        DiffFileStatus::Renamed => Some("Renamed"),
        DiffFileStatus::Copied => Some("Copied"),
        _ => None,
    };
    // As tall as the toggle beside it: `sticky` counts on the bar's height.
    h_flex()
        .h_5()
        .w_full()
        .min_w_0()
        .gap_2()
        .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(name))
        .child(div().text_xs().text_color(p.muted).child(format!("+{} −{}", file.additions(), file.deletions())))
        .when_some(status, |d, s| d.child(div().text_xs().text_color(p.muted).child(s)))
        .children(comment)
}

/// The Comment button on a file header in the Files tab: comments on the whole file.
fn file_comment_button(id: &str, ws: &WeakEntity<Workspace>, key: &str, file: &DiffFile) -> Button {
    let (w, k, path) = (ws.clone(), key.to_string(), file.path().to_string());
    Button::new(sid(format!("{id}-{path}")))
        .icon(IconName::Plus)
        .label("Comment")
        .xsmall()
        .ghost()
        .tooltip("Comment on the whole file")
        .on_click(move |_, window, cx| {
            w.update(cx, |ws, cx| ws.open_file_composer(&k, &path, window, cx)).ok();
        })
}

/// The header of the file at the top of the diff, pinned over it: the diff's own header bar,
/// drawn the same way. Collapsing the file from here scrolls back to its header, so the
/// header stands where the file was rather than wherever the rows below it land.
fn pinned_header(
    p: &Pal,
    state: &Entity<DiffState>,
    file: &DiffFile,
    collapsed: bool,
    comment: Option<Button>,
) -> Stateful<Div> {
    let (state, path) = (state.clone(), file.path().clone());
    h_flex()
        .id("pinned-file-header")
        .debug_selector(|| "pinned-file-header".into())
        .w_full()
        .min_w_0()
        .pl_1()
        .pr_3()
        .py_1()
        .gap_1()
        .text_sm()
        .text_color(p.fg)
        .bg(p.bg)
        .border_b_1()
        .border_color(p.border)
        .block_mouse_except_scroll()
        .child(
            Button::new("pinned-collapse-file")
                .ghost()
                .xsmall()
                .icon(if collapsed { IconName::ChevronRight } else { IconName::ChevronDown })
                .on_click(move |_, _, cx| {
                    state.update(cx, |s, cx| {
                        s.set_file_collapsed(&path, !collapsed, cx);
                        s.scroll_to_file(&path, cx);
                    })
                }),
        )
        .child(div().flex_1().min_w_0().child(file_header(p, file, comment)))
}

/// Width of the chevron slot, and of each level of indent in the file tree.
const TREE_INDENT: f32 = 12.;

/// A row of the file tree at `depth`: the indent, with a thin guide line per level as in Zed,
/// then whatever the caller adds. Guides line up under their folder's chevron because every
/// guide and the chevron slot are the same width and the row's gap separates each of them.
fn tree_row(p: &Pal, id: SharedString, depth: usize) -> Stateful<Div> {
    let guides = (0..depth).map(|_| {
        div()
            .w(px(TREE_INDENT))
            .h_full()
            .flex_none()
            .child(div().ml(px(TREE_INDENT / 2.)).h_full().border_l_1().border_color(p.border))
    });
    h_flex().id(id).h(px(22.)).px_2().gap_1().text_xs().cursor_pointer().hover(|s| s.bg(p.hover)).children(guides)
}

/// The chevron's place in a tree row, left empty on files so names line up as in Zed.
fn tree_slot() -> Div {
    h_flex().w(px(TREE_INDENT)).flex_none().justify_center()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn the_position_line_says_what_is_below_and_above() {
        use super::position_line;
        assert_eq!(position_line(7, 11), "7th of 11 · builds on the 6 PRs below it · 4 PRs build on it");
        assert_eq!(position_line(1, 3), "1st of 3 · merges first · 2 PRs build on it");
        assert_eq!(position_line(2, 3), "2nd of 3 · builds on the PR below it · 1 PR builds on it");
        assert_eq!(position_line(3, 3), "3rd of 3 · builds on the 2 PRs below it · nothing builds on it yet");
        assert_eq!(position_line(0, 4), "4 PRs", "not found in the stack");
    }

    #[test]
    fn only_stacks_of_more_than_three_fold_their_list() {
        use super::folds_stack_list;
        assert!(!folds_stack_list(2));
        assert!(!folds_stack_list(3));
        assert!(folds_stack_list(4));
    }

    use gpui_kit::{AppContext as _, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px};

    use crate::app::{Tab, Workspace};
    use crate::model::{ItemStatus, PrRecord};

    fn draw(cx: &mut VisualTestContext) {
        for _ in 0..2 {
            cx.update(|w, cx| {
                let _ = w.draw(cx);
            });
        }
    }

    /// The real workspace in a test window, showing `rec` on `tab`.
    fn show(cx: &mut TestAppContext, rec: PrRecord, tab: Tab) -> (Entity<Workspace>, VisualTestContext) {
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
        let key = rec.info.key();
        vcx.update(|_, cx| {
            ws.update(cx, |ws, _| {
                ws.prs.insert(key.clone(), rec);
                ws.selected = Some(key);
                ws.tab = tab;
            })
        });
        draw(&mut vcx);
        (ws, vcx)
    }

    /// A handled item opened up folds back on a click on its header, but not on a drag that
    /// selects its title.
    #[gpui::test]
    fn a_click_on_a_handled_items_header_folds_it(cx: &mut TestAppContext) {
        let mut rec = crate::actions::tests::reviewed();
        rec.review.as_mut().unwrap().walkthrough[0].status = ItemStatus::Resolved;
        let open = format!("{}|W1", rec.info.key());
        let (ws, mut vcx) = show(cx, rec, Tab::Walkthrough);
        let cx = &mut vcx;
        let o = open.clone();
        cx.update(|_, cx| ws.update(cx, |ws, _| ws.expanded_items.insert(o)));
        draw(cx);
        let is_open = |cx: &mut VisualTestContext| ws.read_with(cx, |ws, _| ws.expanded_items.contains(&open));

        let head = cx.debug_bounds("item-head-W1").expect("the open item's header is drawn");
        let (left, y, m) = (head.origin.x + px(2.), head.center().y, Modifiers::default());
        cx.simulate_mouse_down(point(left, y), MouseButton::Left, m);
        cx.simulate_mouse_move(point(head.center().x, y), Some(MouseButton::Left), m);
        cx.simulate_mouse_up(point(head.center().x, y), MouseButton::Left, m);
        draw(cx);
        assert!(is_open(cx), "selecting the title doesn't fold the item");

        cx.simulate_click(point(left, y), m);
        draw(cx);
        assert!(!is_open(cx), "a click on the header folds it");
        assert!(cx.debug_bounds("item-head-W1").is_none(), "folded to one line");
    }

    /// On a stacked PR the Overview lists the whole stack with this PR marked, and a click on
    /// another PR of it opens that one.
    #[gpui::test]
    fn the_overview_goes_to_another_pr_of_the_stack(cx: &mut TestAppContext) {
        use crate::model::{PrInfo, StackMember, StackPos};
        let stacked = |n: u64, position| {
            let members = (1..=3)
                .map(|p| StackMember { label: format!("#{}", 10 + p), title: format!("Part {p}"), position: p })
                .collect();
            let stack = StackPos { id: "gh-1".into(), position, size: 3, members, ..Default::default() };
            let url = Some(format!("https://github.com/o/r/pull/{n}"));
            // From git, so opening it asks GitHub for nothing.
            let source = crate::model::SourceKind::Git;
            PrRecord::new(PrInfo { stack: Some(stack), url, source, ..crate::actions::tests::info(n) })
        };
        let asks = PrRecord { info: PrInfo { review_requested: true, ..stacked(11, 1).info }, ..stacked(11, 1) };
        let top = stacked(13, 3);
        let (top_key, top_sha) = (top.info.key(), top.info.head_sha.clone());
        let (ws, mut vcx) = show(cx, asks, Tab::Overview);
        let cx = &mut vcx;
        cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                ws.prs.insert(top_key.clone(), top);
                // Nor does it load the diff.
                let state = cx.new(|cx| gpui_kit::component::diff::DiffState::new(Vec::new(), cx));
                ws.diffs.insert(top_key.clone(), crate::app::LoadedDiff { sha: top_sha, files: Vec::new(), state });
            })
        });
        draw(cx);

        let here = cx.debug_bounds("stack-row-#11").expect("the PR asking you is listed");
        let up = cx.debug_bounds("stack-row-#13").expect("the top of the stack is listed");
        let between = cx.debug_bounds("stack-row-#12").expect("a PR assist doesn't keep is listed too");
        assert!(up.origin.y < between.origin.y && between.origin.y < here.origin.y, "top first, as the list has it");

        cx.simulate_click(up.center(), Modifiers::default());
        draw(cx);
        assert_eq!(ws.read_with(cx, |ws, _| ws.selected.clone()), Some(top_key), "the click opens #13");
    }

    /// Three files, each taller than the window.
    fn long_patch() -> String {
        let file = |name: &str, n: usize| {
            let lines: String = (0..n).map(|i| format!("+line {i}\n")).collect();
            format!("diff --git a/{name} b/{name}\n--- a/{name}\n+++ b/{name}\n@@ -0,0 +1,{n} @@\n{lines}")
        };
        [file("a.rs", 80), file("b.rs", 120), file("c.rs", 60)].concat()
    }

    fn scroll(cx: &mut VisualTestContext, at: gpui_kit::Point<gpui_kit::Pixels>, dy: f32) {
        cx.simulate_event(gpui_kit::ScrollEvent {
            position: at,
            delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(dy))),
            ..Default::default()
        });
        draw(cx);
    }

    /// The header of the file being read stays at the top of the Files tab, the next one
    /// pushes it out, and collapsing the file from the pinned header lands on its header.
    #[gpui::test]
    fn the_file_at_the_top_keeps_its_header_pinned(cx: &mut TestAppContext) {
        use gpui_kit::component::diff::{DiffFile, DiffState};

        let rec = crate::actions::tests::reviewed();
        let key = rec.info.key();
        let (ws, mut vcx) = show(cx, rec, Tab::Files);
        let cx = &mut vcx;
        let patch = long_patch();
        let k = key.clone();
        cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                let state = cx.new(|cx| DiffState::new(DiffFile::parse(&patch).unwrap(), cx));
                let files = crate::diff::parse(&patch);
                ws.diffs.insert(k, crate::app::LoadedDiff { sha: "a".repeat(40), files, state });
            })
        });
        for _ in 0..3 {
            draw(cx);
        }
        let state = ws.read_with(cx, |ws, _| ws.diffs[&key].state.clone());
        let tracker = ws.read_with(cx, |ws, _| ws.sticky_headers[&key].clone());
        let shown = |cx: &mut VisualTestContext| {
            draw(cx);
            cx.debug_bounds("pinned-file-header").map(|b| (tracker.borrow().shown().unwrap().file, b))
        };
        let area = cx.debug_bounds("files-diff").expect("the diff is drawn");
        let (view_top, mid) = (area.origin.y + px(1.), area.center());
        assert!(shown(cx).is_none(), "at the top, a.rs's own header is in place");

        scroll(cx, mid, -200.);
        let (file, b) = shown(cx).expect("a.rs's header is pinned");
        assert_eq!(file, 0);
        assert_eq!(b.origin.y, view_top);

        // b.rs's header at its place at the top: nothing to pin, which also checks that the
        // headers report where their bar is to the pixel.
        cx.update(|_, cx| state.update(cx, |s, cx| s.scroll_to_file("b.rs", cx)));
        assert!(shown(cx).is_none(), "b.rs's header stands at the top itself");
        scroll(cx, mid, -3.);
        let (file, b) = shown(cx).expect("b.rs's header is pinned once it moves up");
        assert_eq!((file, b.origin.y), (1, view_top));

        // A little above b.rs's header, a.rs's pinned header is pushed partly out.
        cx.update(|_, cx| state.update(cx, |s, cx| s.scroll_to_file("b.rs", cx)));
        draw(cx);
        scroll(cx, mid, 10.);
        let (file, b) = shown(cx).expect("a.rs's header is pinned above b.rs's");
        assert_eq!(file, 0);
        assert!(b.origin.y < view_top && b.bottom() > view_top, "pushed partly out: {b:?}");
        assert!(b.bottom() <= view_top + px(10.), "its bottom meets b.rs's header: {b:?}");

        // Deep inside b.rs, no header is on screen; b.rs stays pinned.
        cx.update(|_, cx| state.update(cx, |s, cx| s.scroll_to_file("b.rs", cx)));
        draw(cx);
        for _ in 0..10 {
            scroll(cx, mid, -150.);
        }
        let (file, b) = shown(cx).expect("b.rs's header stays pinned");
        assert_eq!(file, 1);

        // Collapsing b.rs from the pinned header brings its header back to the top.
        cx.simulate_click(point(b.origin.x + px(14.), b.center().y), Modifiers::default());
        draw(cx);
        assert!(state.read_with(cx, |s, _| s.is_file_collapsed("b.rs")));
        assert!(shown(cx).is_none(), "b.rs's header stands at the top");
    }

    /// The suggested title is never cut off: a long one wraps onto more lines.
    #[gpui::test]
    fn a_long_title_wraps_instead_of_being_cut_off(cx: &mut TestAppContext) {
        let mut rec = crate::actions::tests::reviewed();
        rec.review.as_mut().unwrap().title = "Make the walkthrough easier to follow ".repeat(12);
        let (_, mut vcx) = show(cx, rec, Tab::Overview);
        let short = vcx.debug_bounds("pr-label").expect("the PR label is drawn");
        let title = vcx.debug_bounds("pr-title").expect("the title is drawn");
        assert!(title.size.height > short.size.height * 2.5, "{title:?} wraps onto several lines");
        let window = vcx.update(|w, _| w.viewport_size());
        assert!(title.right() <= window.width, "{title:?} stays in the window ({window:?})");
    }
}
