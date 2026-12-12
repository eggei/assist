//! Rendering. Three areas: the PR list on the left,
//! the PR in the middle, the review session on the right. Each area is its own file;
//! the state they draw lives in `app`.

mod avatars;
mod comments;
mod feedback;
mod file_tree;
mod find;
mod images;
mod own;
mod permissions;
mod pr_refs;
mod pr_view;
mod prompt_editor;
mod reply_cards;
mod review_tab;
mod selection_bar;
mod session;
mod settings;
mod shortcuts;
mod sidebar;
pub(crate) mod sticky;
mod theme;
pub(crate) use theme::apply_palette;
mod threads;

use std::path::PathBuf;

use gpui_kit::component::TitleBar;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::{Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::{
    ApproveReview, AskInClaudeCode, AskReviewSession, CloseFind, FIND_CONTEXT, Find, FindNext, FindPrevious, NextPr,
    OpenOnGithub, Pane, Part, PartView, PreviousPr, ReReview, RefreshPr, ShowFiles, ShowOverview, ShowReview,
    ShowWalkthrough, Tab, Workspace,
};
use theme::*;

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Pal::new(cx);
        // Bring back what you typed on the selected PR and didn't send.
        self.sync_chat_input(window, cx);
        self.restore_composer(window, cx);
        // The list, the PR and the chat's messages draw in views of their own, so typing in
        // a box here doesn't draw them again (see `app::parts`).
        let sidebar = self.part_element(Part::Sidebar, cx);
        let center = self.part_element(Part::Center, cx);
        let session = self.render_session(&p, window, cx).into_any_element();
        // Cmd+F opens the find bar over the pane clicked last.
        let in_pane = |pane: Pane, el: AnyElement| {
            div()
                .size_full()
                .capture_any_mouse_down(cx.listener(move |this, _, _, _| this.finder.last_pane = pane))
                .child(el)
        };
        let ws = cx.entity().downgrade();
        let panels = h_resizable("main")
            .on_resize(move |state, _, cx| {
                let sizes = state.read(cx).sizes().clone();
                let w = |i: usize| sizes.get(i).map(|s| f32::from(*s));
                let _ = ws.update(cx, |this, _| this.set_panel_widths(w(0), w(2)));
            })
            .child(
                resizable_panel()
                    .size(px(self.cfg.sidebar_width))
                    .size_range(px(180.)..px(1000.))
                    .fixed()
                    .child(sidebar),
            )
            .child(resizable_panel().child(in_pane(Pane::Main, center)))
            .child(
                resizable_panel()
                    .size(px(self.cfg.session_width))
                    .size_range(px(280.)..px(1000.))
                    .fixed()
                    .child(in_pane(Pane::Chat, session)),
            );
        let zoom = self.render_zoom(&p, window, cx);
        let onboarding = self.render_onboarding(&p, cx);
        let approve_confirm = self.render_approve_confirm(&p, cx);
        v_flex()
            .id("workspace")
            .key_context(FIND_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Find, window, cx| this.open_find(window, cx)))
            .on_action(cx.listener(|this, _: &FindNext, _, cx| this.find_step(true, cx)))
            .on_action(cx.listener(|this, _: &FindPrevious, _, cx| this.find_step(false, cx)))
            .on_action(cx.listener(|this, _: &ApproveReview, _, cx| this.approve_by_shortcut(cx)))
            .on_action(
                cx.listener(|this, _: &AskReviewSession, window, cx| this.ask_session_with_selection(window, cx)),
            )
            .on_action(cx.listener(|this, _: &AskInClaudeCode, window, cx| this.chat_ask_in_claude_code(window, cx)))
            .on_action(cx.listener(|this, _: &RefreshPr, _, cx| this.refresh_by_shortcut(cx)))
            .on_action(cx.listener(|this, _: &ReReview, _, cx| this.re_review_by_shortcut(cx)))
            .on_action(cx.listener(|this, _: &OpenOnGithub, _, cx| this.open_on_github(cx)))
            .on_action(cx.listener(|this, _: &NextPr, _, cx| this.step_pr(true, cx)))
            .on_action(cx.listener(|this, _: &PreviousPr, _, cx| this.step_pr(false, cx)))
            .on_action(cx.listener(|this, _: &ShowOverview, _, cx| this.show_tab(Tab::Overview, cx)))
            .on_action(cx.listener(|this, _: &ShowWalkthrough, _, cx| this.show_tab(Tab::Walkthrough, cx)))
            .on_action(cx.listener(|this, _: &ShowFiles, _, cx| this.show_tab(Tab::Files, cx)))
            .on_action(cx.listener(|this, _: &ShowReview, _, cx| this.show_tab(Tab::Review, cx)))
            .on_action(cx.listener(|this, _: &CloseFind, window, cx| {
                // Esc closes the image zoom first, then the find bar, then forgets the PRs
                // picked with Cmd+click.
                if this.zoom.is_some() || (!this.close_find(window, cx) && !this.clear_picked(cx)) {
                    cx.propagate();
                }
            }))
            .relative()
            .size_full()
            .bg(p.bg)
            .text_color(p.fg)
            .text_sm()
            .child(self.render_title_bar(&p, cx))
            .child(div().flex_1().min_h_0().w_full().child(panels))
            .child(self.render_status_bar(&p, cx))
            .children(self.render_row_menu())
            .when_some(zoom, |d, z| d.child(z))
            .children(approve_confirm)
            .when_some(onboarding, |d, o| d.child(o))
    }
}

impl Render for PartView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.draws += 1;
        let part = self.part;
        self.ws.update(cx, |ws, cx| ws.render_part(part, window, cx)).unwrap_or_else(|_| Empty.into_any_element())
    }
}

impl Workspace {
    /// `part`, drawn by its own view, filling the space it's given.
    fn part_element(&mut self, part: Part, cx: &mut Context<Self>) -> AnyElement {
        let view = self.part_view(part, cx);
        let el = if self.parts.cache {
            view.cached(StyleRefinement::default().size_full()).into_any_element()
        } else {
            view.into_any_element()
        };
        div().size_full().min_h_0().min_w_0().child(el).into_any_element()
    }

    fn render_part(&mut self, part: Part, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = Pal::new(cx);
        match part {
            Part::Sidebar => self.render_sidebar(&p, window, cx).into_any_element(),
            Part::Center => {
                let el = self.render_center(&p, window, cx).into_any_element();
                self.find_frame_done(Pane::Main, window);
                self.prune_md_views(Pane::Main);
                el
            }
            Part::ChatLog => {
                let el = self.render_chat_log(&p, window, cx);
                self.find_frame_done(Pane::Chat, window);
                self.prune_md_views(Pane::Chat);
                el
            }
        }
    }

    // ---------------- top: title bar with the project picker ----------------

    fn render_title_bar(&self, p: &Pal, cx: &mut Context<Self>) -> impl IntoElement {
        let label = match &self.cfg.active_repo {
            Some(repo) => crate::source::repo_name(repo),
            None if self.cfg.repos.is_empty() => "Open a project".to_string(),
            None => "All projects".to_string(),
        };
        let ws = cx.entity().downgrade();
        let repos = self.cfg.repos.clone();
        let active = self.cfg.active_repo.clone();
        let picker = Button::new("project-picker")
            .label(label)
            .ghost()
            .small()
            .dropdown_caret(true)
            .tooltip(active.as_ref().map(|a| a.display().to_string()).unwrap_or_else(|| "Pick a project".into()))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                let pick = |repo: Option<PathBuf>| {
                    let ws = ws.clone();
                    move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                        let _ = ws.update(cx, |this, cx| this.set_active_repo(repo.clone(), cx));
                    }
                };
                menu = menu.min_w(px(240.)).max_h(px(480.)).scrollable(true);
                if repos.len() > 1 {
                    menu = menu.item(PopupMenuItem::new("All projects").checked(active.is_none()).on_click(pick(None)));
                    menu = menu.separator();
                }
                if !repos.is_empty() {
                    menu = menu.label("Projects");
                }
                for repo in &repos {
                    menu = menu.item(
                        PopupMenuItem::new(crate::source::repo_name(repo))
                            .checked(active.as_ref() == Some(repo))
                            .on_click(pick(Some(repo.clone()))),
                    );
                }
                if !repos.is_empty() {
                    menu = menu.separator();
                }
                let ws_open = ws.clone();
                menu = menu.item(PopupMenuItem::new("Open project…").on_click(move |_, _, cx| {
                    let _ = ws_open.update(cx, |this, cx| this.open_project_dialog(cx));
                }));
                if let Some(repo) = active.clone() {
                    let ws_rm = ws.clone();
                    menu = menu.item(
                        PopupMenuItem::new(format!("Remove {} from assist", crate::source::repo_name(&repo))).on_click(
                            move |_, _, cx| {
                                let _ = ws_rm.update(cx, |this, cx| this.remove_repo(repo.clone(), cx));
                            },
                        ),
                    );
                }
                menu
            });
        TitleBar::new().child(
            h_flex()
                .w_full()
                .pr_2()
                .justify_between()
                .child(div().text_xs().text_color(p.muted).font_weight(FontWeight::SEMIBOLD).child("assist"))
                .child(
                    h_flex()
                        .gap_1()
                        .child(
                            Button::new("prompts")
                                .label("Prompts")
                                .ghost()
                                .small()
                                .selected(self.show_prompts)
                                .tooltip("See and edit every prompt assist sends to Claude")
                                .on_click(cx.listener(|this, _, _, cx| this.toggle_prompts(cx))),
                        )
                        .child(
                            Button::new("settings")
                                .label("Settings")
                                .ghost()
                                .small()
                                .selected(self.show_settings)
                                .tooltip("How assist runs reviews")
                                .on_click(cx.listener(|this, _, _, cx| this.toggle_settings(cx))),
                        )
                        .child(picker),
                ),
        )
    }

    fn render_status_bar(&self, p: &Pal, _cx: &mut Context<Self>) -> impl IntoElement {
        // With gh, the listed PRs are checked every `status_seconds` (the setting in
        // Settings); the slower poll only looks for new PRs. Without gh there is only the poll.
        let describe = crate::source::status::describe;
        let poll_secs = self.cfg.poll_minutes.max(1) * 60;
        let with_gh = self.cfg.use_gh && self.gh_ok;
        let (last, every) = if with_gh {
            (self.last_poll.max(self.last_status_check), self.status_interval())
        } else {
            (self.last_poll, poll_secs)
        };
        let detail = if with_gh {
            format!(
                "The listed PRs are checked every {} (Settings, PR status). New PRs and review requests are \
                 looked for every {}.",
                describe(every),
                describe(poll_secs)
            )
        } else {
            format!("Branches are checked every {}.", describe(poll_secs))
        };
        let poll =
            div().id("refresh-status").flex_none().child(refresh_label(self.polling, last, every)).tooltip(
                move |window, cx| gpui_kit::component::tooltip::Tooltip::new(detail.clone()).build(window, cx),
            );
        h_flex()
            .h(px(24.))
            .px_3()
            .gap_3()
            .text_xs()
            .text_color(p.muted)
            .bg(p.panel)
            .border_t_1()
            .border_color(p.border)
            .child(poll)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(!self.status.is_empty(), |d| d.text_color(p.yellow))
                    .child(self.status.clone()),
            )
            .when(!self.running_reviews.is_empty(), |d| d.child(format!("{} reviewing", self.running_reviews.len())))
            .when(self.queued_reviews() > 0, |d| d.child(format!("{} waiting", self.queued_reviews())))
            .child(tokens_label())
            .child(
                Button::new("open-log")
                    .label("Log")
                    .xsmall()
                    .ghost()
                    .tooltip("Open assist's log file")
                    .on_click(|_, _, cx| cx.open_with_system(&crate::logging::path())),
            )
    }
}

/// The tokens assist's Claude runs used today and in the last 7 days, with more on hover.
/// Claude's usage pages can't single out assist's runs, so this is where to see them.
fn tokens_label() -> impl IntoElement {
    use crate::usage::{grouped, short, summary};
    let s = summary();
    let t = s.today;
    let detail = format!(
        "Tokens used by assist's Claude runs.\nToday: {}\nLast 7 days: {}\nSince launch: {}\n\nToday by kind:\nInput: \
         {}\nOutput: {}\nCache writes: {}\nCache reads: {}",
        grouped(t.total()),
        grouped(s.week.total()),
        grouped(s.launch.total()),
        grouped(t.input),
        grouped(t.output),
        grouped(t.cache_write),
        grouped(t.cache_read)
    );
    div()
        .id("tokens-used")
        .flex_none()
        .child(format!("{} tokens today · {} in 7 days", short(t.total()), short(s.week.total())))
        .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(detail.clone()).build(window, cx))
}

/// The status bar's word on checking: running now, or when the last check finished and how
/// often checks run. Seconds show when they come more often than once a minute.
fn refresh_label(polling: bool, last: Option<chrono::DateTime<chrono::Utc>>, every_secs: u64) -> String {
    if polling {
        return "Checking for PRs…".into();
    }
    let Some(t) = last else { return "Not checked yet".into() };
    let format = if every_secs < 60 { "%H:%M:%S" } else { "%H:%M" };
    format!(
        "Checked {} · every {}",
        t.with_timezone(&chrono::Local).format(format),
        crate::source::status::describe(every_secs)
    )
}

#[cfg(test)]
mod tests {
    use super::refresh_label;

    #[test]
    fn the_status_bar_says_the_interval_you_set() {
        let t = chrono::Utc::now();
        assert!(refresh_label(false, Some(t), 30).ends_with("every 30 s"));
        assert!(refresh_label(false, Some(t), 300).ends_with("every 5 min"));
        assert_eq!(refresh_label(false, None, 30), "Not checked yet");
        assert_eq!(refresh_label(true, Some(t), 30), "Checking for PRs…");
    }
}
