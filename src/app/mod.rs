//! App state and everything that changes it. Rendering lives in `ui`.
//!
//! - this file: the state, projects, polling and selection
//! - `review`: running, recovering and canceling reviews
//! - `session`: the review session chat and the actions it proposes
//! - `composer`: review comments and questions on lines picked in a diff
//! - `review_draft`: your review, kept on your pending review on GitHub, and submitting it
//! - `prompt_editor`: the prompt editor
//! - `settings`: the settings view
//! - `shortcuts`: keyboard shortcuts: their keys in the keymap, what they do, recording them
//! - `selection`: the toolbar over text highlighted in the Overview (Ask, Comment)
//! - `unsent`: text typed but not sent yet, kept across PR switches and restarts
//! - `own`: your own PRs: marking what you've seen, fixing CI in Claude Code, merging
//! - `feedback`: prompt feedback and guidance (development only)
//! - `threads`: the comment threads in the Overview's Conversation
//! - `reply_cards`: draft replies the review session proposes, as cards in the chat
//! - `parts`: the views the window's big parts draw in, so typing doesn't draw them again
//! - `pr_refs`: PR numbers in Claude's answers: their titles on hover, and opening them
//! - `pr_list`: the PR list's sections and the order of its rows

mod babysit;
mod composer;
mod feedback;
mod find;
mod image_view;
mod joint;
mod own;
mod parts;
pub mod pr_list;
mod pr_refs;
mod prompt_editor;
mod reply_cards;
mod review;
mod review_draft;
mod row_menu;
mod selection;
mod session;
mod settings;
pub mod shortcuts;
mod status;
mod threads;
mod unsent;

pub use composer::{Composer, ComposerPlace, LinePick, PlusDrag};
pub use feedback::FeedbackUi;
pub use find::{
    CONTEXT as FIND_CONTEXT, CloseFind, Find, FindNext, FindPrevious, Finder, MdView, Pane,
    key_bindings as find_key_bindings,
};
pub use image_view::{AvatarLoad, ImageLoad, MIN_SCALE, Zoom, images_dir};
pub use own::{FIX_EFFORT, FIX_MODEL};
pub use parts::{Part, PartView, Parts};
pub use pr_refs::{Lookup, PrRefs, PrSummary};
pub use reply_cards::ReplyCardsUi;
pub use review_draft::PendingUi;
pub use row_menu::RowMenu;
pub use selection::SelectionBar;
pub use session::{Asked, Streaming};
pub use shortcuts::{
    ApproveReview, AskInClaudeCode, AskReviewSession, NextPr, OpenOnGithub, PreviousPr, ReReview, RefreshPr, ShowFiles,
    ShowOverview, ShowReview, ShowWalkthrough,
};
pub use threads::{ReplyBox, ThreadsUi};

use std::cell::Cell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use gpui_kit::component::Theme;
use gpui_kit::component::diff::{DiffFile, DiffLinePosition, DiffSide, DiffState};
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::*;

use crate::cleanup;
use crate::config::{Config, WindowFrame};
use crate::diff::{self, FilePatch};
use crate::model::*;
use crate::process::{self, Priority};
use crate::prompts;
use crate::source;
use crate::store;
use crate::sync::{self, Prs};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Overview,
    Walkthrough,
    Files,
    Review,
}

pub struct LoadedDiff {
    pub sha: String,
    pub files: Vec<FilePatch>,
    pub state: Entity<DiffState>,
}

pub struct Workspace {
    pub cfg: Config,
    pub prs: Prs,
    pub selected: Option<String>,
    pub tab: Tab,
    pub diffs: HashMap<String, LoadedDiff>,
    pub diff_errors: HashMap<String, String>,
    diff_loading: HashSet<String>,
    /// PR key -> its GitHub comments and review state, and when they were fetched.
    pub conversations: HashMap<String, (Instant, Result<source::Conversation, String>)>,
    conv_loading: HashSet<String>,
    /// PR key -> what the review session is doing right now.
    pub chat_busy: HashMap<String, String>,
    /// PR key -> the answer being written, shown below the chat until it's done.
    pub chat_stream: HashMap<String, Streaming>,
    pub running_reviews: HashSet<String>,
    pub(super) queue: VecDeque<String>,
    /// PRs whose queued or running job walks through new commits rather than reviewing
    /// the whole PR (see `Workspace::request_round`).
    pub round_jobs: HashSet<String>,
    /// PR key -> the walkthrough picked in the Walkthrough tab. None (or gone) shows the latest.
    pub walk_shown: HashMap<String, Walk>,
    /// Repos that have had at least one listing of each scope this run.
    known_repos: HashSet<(PathBuf, source::Scope)>,
    /// Kept PRs missing from the open list, and when their fate (merged/closed/still open)
    /// was last looked up. They are looked up again every `cleanup_minutes`.
    gone_checked: HashMap<String, Instant>,
    gone_checking: HashSet<String>,
    /// Which PRs the sidebar lists.
    pub list_mode: ListMode,
    /// The sidebar's section of approved PRs is unfolded.
    pub show_approved: bool,
    /// The sidebar's section of hidden PRs is unfolded.
    pub show_hidden: bool,
    /// The PR list's scroll position.
    pub pr_list_scroll: ScrollHandle,
    /// Scroll the PR list to the selected row when it's next drawn (after Shift+Up/Down).
    pub reveal_selected_row: Rc<Cell<bool>>,
    /// Whether the last poll could use gh.
    pub gh_ok: bool,
    /// A poll was asked for while one was running.
    repoll: bool,
    /// What the running poll lists, and how many of the repos it has done, of how many.
    pub poll_scope: Option<source::Scope>,
    pub poll_progress: (usize, usize),
    /// The running poll was told to stop; it ends after the repo it's on.
    pub poll_canceled: bool,
    /// A scheduled status check is running (see `status.rs`).
    status_checking: bool,
    /// PRs being refreshed with their refresh button (see `Workspace::refresh_pr`).
    pub refreshing: HashSet<String>,
    last_sweep: Option<Instant>,
    pub chat_input: Entity<TextareaState>,
    pub item_inputs: HashMap<String, Entity<TextareaState>>,
    /// The prompt editor is open in place of the PR.
    pub show_prompts: bool,
    /// The settings are open in place of the PR.
    pub show_settings: bool,
    /// The first-launch screen that asks what Claude may do in the runs you start, shown
    /// while `agent_permissions` isn't set, and the level picked on it so far.
    pub onboarding: bool,
    pub onboarding_pick: Option<crate::permissions::AgentPermissions>,
    pub settings_scroll: ScrollHandle,
    pub prompt_key: &'static str,
    /// One editor per prompt, made when first opened.
    prompt_editors: HashMap<&'static str, Entity<TextareaState>>,
    pub show_briefing: bool,
    /// The Overview's folds below the divider: the conversation and the activity log.
    pub show_conversation: bool,
    pub show_activity: bool,
    /// The Overview lists every PR of a stack of more than three only when asked.
    pub show_stack_list: bool,
    pub focused_item: Option<String>,
    /// Handled walkthrough items opened up again, by `<pr>|<item>`. Other handled items
    /// show as one line.
    pub expanded_items: HashSet<String>,
    /// An item handled in the walkthrough on screen, as `(pr, item)`: the next render
    /// scrolls the open item after it to the top.
    pub handled_now: Option<(String, String)>,
    /// PR key -> folders folded shut in the Files tab's tree, by full path. Not saved.
    pub collapsed_dirs: HashMap<String, HashSet<String>>,
    /// PR key -> the file last opened from the Files tab's tree. Not saved.
    pub selected_file: HashMap<String, String>,
    /// PR key -> what the Files tab's pinned file header follows from frame to frame.
    pub sticky_headers: HashMap<String, std::rc::Rc<std::cell::RefCell<crate::ui::sticky::Tracker>>>,
    /// Diff views of walkthrough snippets, by `<pr>|<item>|<head>`.
    pub snippets: HashMap<String, Entity<DiffState>>,
    /// Open under lines picked in a diff.
    pub composer: Option<Composer>,
    /// The selection in a diff as the last press began.
    pub line_pick: Option<LinePick>,
    /// The diff row the pointer was last over, and the row a press in a diff began on.
    pub hover_row: Option<(EntityId, DiffLinePosition)>,
    pub row_drag: Option<(EntityId, DiffLinePosition, Pixels)>,
    /// How many diff rows the pointer is over now (0 or 1, counted from hover changes).
    pub rows_hovered: usize,
    /// A press on a row's + that no row's own handler took; see `Workspace::plus_pressed`.
    pub plus_drag: Option<PlusDrag>,
    /// The Review tab's final comment, per PR.
    pub review_inputs: HashMap<String, Entity<TextareaState>>,
    /// PRs whose review is being sent, and how.
    pub submitting: HashMap<String, ReviewEvent>,
    /// Why a PR's review didn't go out.
    pub submit_errors: HashMap<String, String>,
    /// Your own PR whose Merge button was pressed, waiting for you to pick how to merge.
    pub merge_confirm: Option<String>,
    /// The PR the Approve shortcut asks about: Enter approves it, Esc cancels.
    pub approve_confirm: Option<String>,
    /// Your own PRs being merged.
    pub merging: HashSet<String>,
    /// Why a merge didn't go through.
    pub merge_errors: HashMap<String, String>,
    /// Your own PRs with a babysit fix attempt running (see `babysit`).
    pub babysitting: HashSet<String>,
    pub status: String,
    pub last_poll: Option<DateTime<Utc>>,
    /// When the last scheduled status check of the listed PRs finished (see `status`).
    pub last_status_check: Option<DateTime<Utc>>,
    /// The PR list's right-click menu while it's open.
    pub row_menu: Option<RowMenu>,
    /// PRs picked together with Cmd+click, in the order picked (see `joint`).
    pub picked: Vec<String>,
    /// The PRs of each waiting or running joint review, by the key of each of them.
    pub joint: HashMap<String, Vec<String>>,
    pub polling: bool,
    pub chat_scroll: ScrollHandle,
    pub last_chat_len: usize,
    /// Focused when nothing else is, so Cmd-C reaches the root and copies selected text.
    pub focus: FocusHandle,
    /// Images in descriptions and comments, by URL.
    pub images: HashMap<String, ImageLoad>,
    /// People's avatars, by login (see [`crate::avatars::key`]).
    pub avatars: HashMap<String, AvatarLoad>,
    pub zoom: Option<Zoom>,
    pub zoom_focus: FocusHandle,
    /// The PR whose unsent text the chat box holds.
    pub chat_for: Option<String>,
    /// PRs whose unsent text changed since it was last written, and whether a write is due.
    pub unsent_dirty: HashSet<String>,
    pub unsent_saving: bool,
    /// Counts changes to unsent text, so a save waits until typing pauses.
    pub unsent_edits: u64,
    /// Prompt feedback and guidance. Development only.
    pub fb: FeedbackUi,
    /// The find bar (Cmd+F).
    pub finder: Finder,
    /// The keyboard shortcut waiting in Settings for its new keys, and why the last key
    /// pressed for it wasn't taken.
    pub recording: Option<crate::shortcuts::Shortcut>,
    pub record_note: Option<String>,
    /// The toolbar over text highlighted in the Overview, and where the last press there began.
    pub selection_bar: Option<SelectionBar>,
    pub overview_press: Option<Point<Pixels>>,
    /// The Conversation's comment threads.
    pub threads: ThreadsUi,
    /// Drafts going up to (and coming from) your pending reviews on GitHub.
    pub pending: PendingUi,
    /// The draft replies the review session proposed, as cards in the chat.
    pub reply_cards: ReplyCardsUi,
    /// The views the PR list, the PR and the chat's messages draw in.
    pub parts: Parts,
    subs: Vec<Subscription>,
}

/// The sidebar's lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListMode {
    /// PRs that ask for your review (the default). Only these are kept and reviewed on their own.
    Asks,
    /// Your own PRs.
    Mine,
    /// Every other open PR.
    Other,
}

/// The two numbers the notch shows.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NotchCounts {
    /// Other people's PRs that wait for your review, or have news since you reviewed them.
    pub to_review: usize,
    /// Your own open PRs.
    pub mine: usize,
}

impl ListMode {
    /// What a poll lists in this mode. Each also covers the PRs that ask for your review and
    /// your own PRs, so a change on one of yours reaches you whichever list is shown.
    pub fn scope(self) -> source::Scope {
        match self {
            ListMode::Asks | ListMode::Mine => source::Scope::Mine,
            ListMode::Other => source::Scope::All,
        }
    }
}

/// The diff lines a walkthrough item's snippet shows.
pub fn snippet_lines(files: &[FilePatch], item: &WalkItem) -> Vec<diff::DLine> {
    diff::snippet(files, &item.file, item.line_start, item.line_end, 3, 40)
}

/// Enter on its own sends what a chat or comment box holds. Shift+Enter has already put a
/// new line in it, and Cmd+Enter is left to the keyboard shortcuts.
pub fn sends(ev: &InputEvent) -> bool {
    matches!(ev, InputEvent::PressEnter { secondary: false, shift: false })
}

/// Whether the PR is yours, `viewer` being your GitHub login if gh has said it yet.
fn mine(viewer: Option<&str>, rec: &PrRecord) -> bool {
    match viewer {
        Some(me) => rec.info.author.eq_ignore_ascii_case(me),
        None => rec.info.own.is_some(),
    }
}

/// The job tag of the PR list's polls, so a cancel stops their gh and git commands.
const POLL_TAG: &str = "poll";

fn review_tag(key: &str) -> String {
    format!("review:{key}")
}

fn chat_tag(key: &str) -> String {
    format!("chat:{key}")
}

impl Workspace {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (cfg, status) = match Config::load() {
            Ok(c) => (c, String::new()),
            Err(e) => (Config::default(), format!("Config error, using defaults: {e}")),
        };
        let mut cfg = cfg;
        if cfg.active_repo.as_ref().is_some_and(|a| !cfg.repos.contains(a)) {
            cfg.active_repo = None;
        }
        let mut records = store::load_all();
        records.retain(|p| cfg.repos.contains(&p.info.repo_path));
        // Older versions saved a record for every open PR. Keep the ones that ask for
        // your review or hold your work; delete the rest along with their caches.
        let mut stale = Vec::new();
        records.retain_mut(|p| {
            if p.kept {
                return true;
            }
            if p.info.review_requested || p.has_work() {
                p.kept = true;
                let _ = store::save(p);
                return true;
            }
            stale.push(p.clone());
            false
        });
        // A babysit attempt that ran when assist quit was stopped with it; what it may have
        // pushed is still babysit's.
        for p in records.iter_mut().filter(|p| p.babysit.as_ref().is_some_and(|b| b.fixing)) {
            let dir = store::babysit_dir(&p.info.key());
            let pushed = source::git(&dir, &["rev-parse", "HEAD"]).ok().map(|h| h.trim().to_string());
            if let Some(b) = p.babysit.as_mut() {
                b.recover(pushed);
            }
            let _ = store::save(p);
        }
        let prs: Prs = records.into_iter().map(|r| (r.info.key(), r)).collect();
        if !stale.is_empty() {
            // Runs on its own thread; nothing waits for it.
            drop(process::job_at(Priority::Background, None, move || {
                for rec in stale {
                    cleanup::purge(&rec);
                }
            }));
        }

        let chat_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 8)
                .submit_on_enter(true)
                .placeholder("Ask the review session…  (Enter to send)")
        });

        let mut subs = Vec::new();
        subs.push(cx.subscribe_in(&chat_input, window, |this, input, ev: &InputEvent, window, cx| {
            if let (InputEvent::Change, Some(key)) = (ev, this.chat_for.clone()) {
                let text = input.read(cx).value().to_string();
                this.note_unsent(&key, |u| u.chat = text, cx);
            }
            if sends(ev) {
                let text = input.read(cx).value().to_string();
                if text.trim().is_empty() {
                    return;
                }
                if let Some(key) = this.selected.clone() {
                    input.update(cx, |s, cx| s.clean(window, cx));
                    this.send(&key, text, Asked::Chat, cx);
                }
            }
        }));

        let (finder, find_sub) = Self::new_finder(window, cx);
        subs.push(find_sub);

        // Keyboard shortcuts, with the keys config.toml gives them. Recording new keys in
        // Settings sees each key before the keymap does.
        shortcuts::bind(&cfg.shortcuts, cx);
        let ws = cx.entity().downgrade();
        subs.push(cx.intercept_keystrokes(move |ev, _, cx| {
            let taken = ws.update(cx, |this, cx| this.intercept_key(&ev.keystroke, cx)).unwrap_or(false);
            if taken {
                cx.stop_propagation();
            }
        }));
        // When what had the keyboard is gone (the diff after going to another tab, another
        // PR's comment box, a menu that closed), the window takes it back. Otherwise a key
        // reaches only the window's root, and shortcuts for the whole window (Cmd+R, Cmd+F,
        // Cmd+Shift+C) do nothing until something is clicked.
        subs.push(cx.on_focus_lost(window, |this, window, cx| window.focus(&this.focus, cx)));

        // Follow the system's light or dark appearance as it changes.
        subs.push(cx.observe_window_appearance(window, |_, window, cx| {
            Theme::sync_system_appearance(Some(window), cx);
            crate::ui::apply_palette(cx);
        }));
        // Remember where the window is; saved with the rest of the settings on quit.
        subs.push(cx.observe_window_bounds(window, |this, window, _| {
            if let WindowBounds::Windowed(b) = window.window_bounds() {
                this.cfg.window = Some(WindowFrame {
                    x: f32::from(b.origin.x),
                    y: f32::from(b.origin.y),
                    width: f32::from(b.size.width),
                    height: f32::from(b.size.height),
                });
            }
        }));
        cx.on_app_quit(|this, _| {
            this.save_config();
            // The final comment is saved when its editor loses focus; quitting may not get there.
            let typing: Vec<String> = this.review_inputs.keys().cloned().collect();
            for key in typing {
                this.save(&key);
            }
            this.save_unsent();
            async {}
        })
        .detach();

        let fb = FeedbackUi::load();
        cfg.guidance = fb.store.all_current();

        // App tests start without a level; they'd all have to click past the screen.
        let onboarding = cfg.agent_permissions.is_none() && !cfg!(test);
        let mut this = Self {
            cfg,
            prs,
            selected: None,
            tab: Tab::Walkthrough,
            diffs: HashMap::new(),
            diff_errors: HashMap::new(),
            diff_loading: HashSet::new(),
            conversations: HashMap::new(),
            conv_loading: HashSet::new(),
            chat_busy: HashMap::new(),
            chat_stream: HashMap::new(),
            running_reviews: HashSet::new(),
            queue: VecDeque::new(),
            round_jobs: HashSet::new(),
            walk_shown: HashMap::new(),
            known_repos: HashSet::new(),
            gone_checked: HashMap::new(),
            gone_checking: HashSet::new(),
            list_mode: ListMode::Asks,
            show_approved: false,
            show_hidden: false,
            pr_list_scroll: ScrollHandle::new(),
            reveal_selected_row: Rc::default(),
            gh_ok: true,
            repoll: false,
            poll_scope: None,
            poll_progress: (0, 0),
            poll_canceled: false,
            status_checking: false,
            refreshing: HashSet::new(),
            last_sweep: None,
            chat_input,
            item_inputs: HashMap::new(),
            show_prompts: false,
            show_settings: false,
            onboarding,
            onboarding_pick: None,
            settings_scroll: ScrollHandle::new(),
            prompt_key: prompts::REVIEW,
            prompt_editors: HashMap::new(),
            show_briefing: false,
            show_conversation: false,
            show_activity: false,
            show_stack_list: false,
            focused_item: None,
            expanded_items: HashSet::new(),
            handled_now: None,
            collapsed_dirs: HashMap::new(),
            selected_file: HashMap::new(),
            sticky_headers: HashMap::new(),
            snippets: HashMap::new(),
            composer: None,
            line_pick: None,
            hover_row: None,
            row_drag: None,
            rows_hovered: 0,
            plus_drag: None,
            review_inputs: HashMap::new(),
            submitting: HashMap::new(),
            submit_errors: HashMap::new(),
            merge_confirm: None,
            approve_confirm: None,
            merging: HashSet::new(),
            merge_errors: HashMap::new(),
            babysitting: HashSet::new(),
            status,
            last_poll: None,
            last_status_check: None,
            row_menu: None,
            picked: Vec::new(),
            joint: HashMap::new(),
            polling: false,
            chat_scroll: ScrollHandle::new(),
            last_chat_len: 0,
            focus: cx.focus_handle(),
            images: HashMap::new(),
            avatars: HashMap::new(),
            zoom: None,
            zoom_focus: cx.focus_handle(),
            chat_for: None,
            unsent_dirty: HashSet::new(),
            unsent_saving: false,
            unsent_edits: 0,
            fb,
            finder,
            recording: None,
            record_note: None,
            selection_bar: None,
            overview_press: None,
            threads: ThreadsUi::default(),
            pending: PendingUi::default(),
            reply_cards: ReplyCardsUi::default(),
            parts: Parts::new(),
            subs,
        };
        PrRefs::install(cx);
        window.focus(&this.focus, cx);
        // Reviews cut off by quitting: the ones whose claude session is known are picked up
        // from it; the rest go back to "not reviewed".
        let mut pending = Vec::new();
        for (key, p) in this.prs.iter_mut() {
            if p.pending_review.is_some() {
                pending.push(key.clone());
            } else if matches!(p.status, ReviewStatus::Reviewing | ReviewStatus::Queued) {
                p.status = if p.review.is_some() { ReviewStatus::Reviewed } else { ReviewStatus::NotReviewed };
            }
        }
        this.queue_recoveries(pending, cx);
        drop(process::job_at(Priority::Background, None, store::exclude_caches_from_backups));
        this.sort();
        if this.cfg.repos.is_empty() && this.status.is_empty() {
            this.status = "Open a project (a local clone) from the top right to start.".into();
        }
        this.start_poll_loop(cx);
        this.start_status_loop(cx);
        this
    }

    fn sort(&mut self) {
        sync::sort(&mut self.prs);
    }

    pub fn rec(&self, key: &str) -> Option<&PrRecord> {
        self.prs.get(key)
    }

    fn rec_mut(&mut self, key: &str) -> Option<&mut PrRecord> {
        self.prs.get_mut(key)
    }

    /// Saves config.toml; a failure is logged and shown in the status bar.
    fn save_config(&mut self) {
        if let Err(e) = self.cfg.save() {
            log::error!("saving config: {e:#}");
            self.status = format!("Couldn't save settings: {e}");
        }
    }

    /// Saves a PR record; a failure is logged and shown in the status bar.
    fn save(&mut self, key: &str) {
        if let Some(r) = self.rec(key)
            && let Err(e) = store::save(r)
        {
            log::error!("saving {key}: {e:#}");
            self.status = format!("Couldn't save {key}: {e}");
        }
    }

    // ---------- repos and polling ----------

    /// Asks for a folder with the system picker, then opens it as a project.
    pub fn open_project_dialog(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open project".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(cx, |this, cx| this.add_repo(path, cx));
            }
        })
        .detach();
    }

    /// Watches a local clone and makes it the active project. A folder inside a clone
    /// opens the clone it belongs to.
    pub fn add_repo(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let path = path.canonicalize().unwrap_or(path);
        let Some(root) = path.ancestors().find(|p| p.join(".git").exists()).map(PathBuf::from) else {
            self.status = format!("{} is not inside a git clone", path.display());
            cx.notify();
            return;
        };
        if !self.cfg.repos.contains(&root) {
            self.cfg.repos.push(root.clone());
        }
        self.status = format!("Opened {}", root.display());
        self.set_active_repo(Some(root), cx);
        self.poll(cx);
    }

    /// Picks the project the PR list shows. None shows every watched repo.
    /// Every watched repo is still polled, so review requests keep being picked up.
    pub fn set_active_repo(&mut self, repo: Option<PathBuf>, cx: &mut Context<Self>) {
        self.cfg.active_repo = repo;
        self.save_config();
        if let Some(key) = self.selected.clone()
            && self.rec(&key).is_some_and(|r| !self.in_active_repo(r))
        {
            self.leave_selected();
            self.selected = None;
        }
        cx.notify();
    }

    pub fn in_active_repo(&self, rec: &PrRecord) -> bool {
        self.cfg.active_repo.as_ref().is_none_or(|a| a == &rec.info.repo_path)
    }

    /// Remembers the panel widths the user dragged to.
    pub fn set_panel_widths(&mut self, sidebar: Option<f32>, session: Option<f32>) {
        let mut changed = false;
        if let Some(w) = sidebar.filter(|w| (*w - self.cfg.sidebar_width).abs() >= 1.) {
            self.cfg.sidebar_width = w;
            changed = true;
        }
        if let Some(w) = session.filter(|w| (*w - self.cfg.session_width).abs() >= 1.) {
            self.cfg.session_width = w;
            changed = true;
        }
        if changed {
            self.save_config();
        }
    }

    /// Remembers the width the Files tab's file list was dragged to.
    pub fn set_files_width(&mut self, width: f32) {
        if (width - self.cfg.files_width).abs() >= 1. {
            self.cfg.files_width = width;
            self.save_config();
        }
    }

    pub fn remove_repo(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.cfg.repos.retain(|p| p != &path);
        if self.cfg.active_repo.as_ref() == Some(&path) {
            self.cfg.active_repo = None;
        }
        self.save_config();
        self.prs.retain(|_, p| p.info.repo_path != path);
        if self.selected.as_ref().is_some_and(|k| self.rec(k).is_none()) {
            self.selected = None;
        }
        cx.notify();
    }

    fn start_poll_loop(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                let minutes = this
                    .update(cx, |this, cx| {
                        this.poll(cx);
                        this.cfg.poll_minutes.max(1)
                    })
                    .unwrap_or(5);
                cx.background_executor().timer(Duration::from_secs(minutes * 60)).await;
                if this.upgrade().is_none() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Switches the sidebar's list. Mine and Other are only fetched while shown, and PRs
    /// listed there live in memory until you review one (or comment on it).
    pub fn set_list_mode(&mut self, mode: ListMode, cx: &mut Context<Self>) {
        if self.list_mode == mode {
            return;
        }
        // Leaving Other: nobody is waiting for every open PR anymore.
        if self.list_mode == ListMode::Other {
            self.repoll = false;
            if self.poll_scope == Some(source::Scope::All) {
                self.cancel_poll();
            }
        }
        self.list_mode = mode;
        // The PR you were looking at belongs to the list you left; it doesn't follow you.
        if let Some(key) = self.selected.clone()
            && self.rec(&key).is_some_and(|r| !self.listed(r))
        {
            self.leave_selected();
            self.selected = None;
            self.focused_item = None;
            if self.composer.as_ref().is_some_and(|c| c.key == key) {
                self.composer = None;
            }
        }
        if mode == ListMode::Asks {
            // Drop listed-only PRs right away; nothing of theirs is on disk.
            let drop: Vec<String> = self
                .prs
                .iter()
                .filter(|(k, p)| !p.kept && self.selected.as_ref() != Some(*k))
                .map(|(k, _)| k.clone())
                .collect();
            for k in drop {
                self.forget(&k);
            }
        } else {
            self.poll(cx);
        }
        cx.notify();
    }

    /// The Other list is shown while a poll runs (or waits to run) that hasn't been told to stop.
    pub fn loading_other(&self) -> bool {
        self.list_mode == ListMode::Other && self.polling && !self.poll_canceled
    }

    /// Stops the running poll: its gh and git commands are killed, and what it already
    /// listed stays. Nothing polls again until the next round, unless asked.
    pub fn cancel_poll(&mut self) {
        if !self.polling {
            return;
        }
        self.poll_canceled = true;
        self.repoll = false;
        process::cancel(POLL_TAG);
    }

    /// The Cancel button while Other loads.
    pub fn stop_loading_other(&mut self, cx: &mut Context<Self>) {
        if self.loading_other() {
            self.cancel_poll();
            self.status = "Stopped loading other PRs. The list shows what had loaded.".into();
        }
        cx.notify();
    }

    /// Whether the PR is yours. Until gh has said who you are (it isn't asked before the
    /// first poll), what the record saved counts: GitHub listed it as yours.
    pub fn is_mine(rec: &PrRecord) -> bool {
        mine(source::known_viewer().as_deref(), rec)
    }

    /// It asks for your review, or you reviewed it: "Asks you" lists it until it's merged.
    pub fn is_asking(rec: &PrRecord) -> bool {
        rec.info.review_requested || rec.info.reviewed.is_some()
    }

    /// What the notch shows, across every project: PRs waiting for your review (counted the
    /// way "Asks you" counts them) and your own open PRs. Hidden PRs don't count.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn notch_counts(&self) -> NotchCounts {
        let mut counts = NotchCounts::default();
        for r in self.prs.values().filter(|r| !r.closed && !self.is_hidden(r)) {
            if Self::is_mine(r) {
                counts.mine += 1;
            } else if Self::is_asking(r) && !r.is_quiet_reviewed() {
                counts.to_review += 1;
            }
        }
        counts
    }

    /// Turns the notch indicator on or off.
    pub fn set_show_notch(&mut self, on: bool, cx: &mut Context<Self>) {
        self.cfg.show_notch = on;
        self.save_config();
        cx.notify();
    }

    /// Whether the current mode's list holds this PR. Each PR is in one list only.
    fn listed(&self, r: &PrRecord) -> bool {
        match self.list_mode {
            ListMode::Asks => !Self::is_mine(r) && Self::is_asking(r),
            ListMode::Mine => Self::is_mine(r),
            ListMode::Other => !Self::is_mine(r) && !Self::is_asking(r),
        }
    }

    /// The PRs the sidebar shows in the current mode. The PR you're looking at stays
    /// while you look at it, even if a poll drops it from the list. Hidden PRs aren't here
    /// (see [`Self::hidden_visible`]).
    pub fn visible(&self) -> impl Iterator<Item = &PrRecord> {
        self.in_list(false)
    }

    /// The PR list's sections, as the sidebar shows them.
    pub fn list_sections(&self) -> pr_list::Sections {
        pr_list::sections(self.list_mode, self.visible().cloned().collect(), self.hidden_visible().cloned().collect())
    }

    /// The current mode's hidden PRs, for the sidebar's folded "Hidden" section.
    pub fn hidden_visible(&self) -> impl Iterator<Item = &PrRecord> {
        self.in_list(true)
    }

    fn in_list(&self, hidden: bool) -> impl Iterator<Item = &PrRecord> {
        self.prs
            .iter()
            .filter(move |(k, r)| {
                !r.closed
                    && self.is_hidden(r) == hidden
                    && self.in_active_repo(r)
                    && (self.listed(r) || self.selected.as_ref() == Some(*k))
            })
            .map(|(_, r)| r)
    }

    /// Hidden from the PR list by you.
    pub fn is_hidden(&self, rec: &PrRecord) -> bool {
        self.cfg.hidden_prs.contains(&rec.info.key())
    }

    /// Hides a PR from the list, or brings it back. Saved right away; the notch follows.
    pub fn set_hidden(&mut self, key: &str, hidden: bool, cx: &mut Context<Self>) {
        let changed =
            if hidden { self.cfg.hidden_prs.insert(key.to_string()) } else { self.cfg.hidden_prs.remove(key) };
        if changed {
            self.save_config();
        }
        cx.notify();
    }

    pub fn poll(&mut self, cx: &mut Context<Self>) {
        if self.cfg.repos.is_empty() {
            cx.notify();
            return;
        }
        if self.polling {
            self.repoll = true;
            cx.notify();
            return;
        }
        self.polling = true;
        self.poll_canceled = false;
        let repos = self.cfg.repos.clone();
        let want_gh = self.cfg.use_gh;
        let scope = self.list_mode.scope();
        self.poll_scope = Some(scope);
        self.poll_progress = (0, repos.len());
        cx.notify();
        // One repo at a time, each folded in as it arrives, so the list fills as it goes and
        // a cancel keeps what already came in.
        cx.spawn(async move |this, cx| {
            let tag = Some(POLL_TAG.to_string());
            let gh_ok =
                process::job_at(Priority::Background, tag.clone(), move || want_gh && source::gh_available()).await;
            let mut errors = Vec::new();
            let mut gone = Vec::new();
            for (i, repo) in repos.into_iter().enumerate() {
                if this.update(cx, |this, _| this.poll_canceled).unwrap_or(true) {
                    break;
                }
                let r = repo.clone();
                let res =
                    process::job_at(Priority::Background, tag.clone(), move || source::list(&r, gh_ok, scope)).await;
                let went_on = this.update(cx, |this, cx| {
                    match res {
                        Ok((kind, list)) => gone.extend(this.merge(&repo, kind, scope, list)),
                        Err(e) if process::is_canceled(&e) || this.poll_canceled => {}
                        Err(e) => errors.push(format!("{}: {e}", repo.display())),
                    }
                    this.poll_progress.0 = i + 1;
                    this.sort();
                    cx.notify();
                });
                if went_on.is_err() {
                    return;
                }
            }
            this.update(cx, |this, cx| {
                this.polling = false;
                this.poll_scope = None;
                let canceled = std::mem::take(&mut this.poll_canceled);
                // A canceled check of gh says nothing about whether gh works.
                if !canceled {
                    this.gh_ok = gh_ok;
                    this.last_poll = Some(Utc::now());
                }
                for e in &errors {
                    log::warn!("poll: {e}");
                }
                if !errors.is_empty() {
                    this.status = errors.join("  |  ");
                } else if !canceled {
                    this.status.clear();
                }
                // A new comment on the PR you're looking at shows without reopening it.
                if let Some(key) = this.selected.clone() {
                    this.ensure_conversation(&key, false, cx);
                }
                this.pump(cx);
                this.check_gone(gone, cx);
                this.maybe_sweep(cx);
                if std::mem::take(&mut this.repoll) {
                    this.poll(cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn cleanup_interval(&self) -> Duration {
        Duration::from_secs(self.cfg.cleanup_minutes.max(1) * 60)
    }

    /// Every `cleanup_minutes`, deletes worktrees, diffs and refs that no record owns.
    fn maybe_sweep(&mut self, cx: &mut Context<Self>) {
        if self.last_sweep.is_some_and(|t| t.elapsed() < self.cleanup_interval()) {
            return;
        }
        self.last_sweep = Some(Instant::now());
        let repos = self.cfg.repos.clone();
        cx.spawn(async move |this, cx| {
            let removed = process::job_at(Priority::Background, None, move || cleanup::sweep_orphans(&repos)).await;
            if removed.is_empty() {
                return;
            }
            log::info!("removed leftovers: {}", removed.join(", "));
            this.update(cx, |this, cx| {
                if this.status.is_empty() {
                    this.status = format!("Cleaned up {} leftover cache entries", removed.len());
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Folds one repo's poll into the records (see [`sync::merge`]) and acts on the result.
    /// Returns kept PRs missing from the list that are due for a merged/closed check.
    fn merge(&mut self, repo: &PathBuf, kind: SourceKind, scope: source::Scope, list: Vec<PrInfo>) -> Vec<PrRecord> {
        let poll = sync::Poll {
            repo,
            kind,
            first_full: self.known_repos.insert((repo.clone(), scope)),
            auto_review: self.cfg.auto_review_requested,
        };
        let out = sync::merge(&mut self.prs, &poll, list);
        for k in &out.listed {
            self.gone_checked.remove(k);
        }
        for k in &out.save {
            self.save(k);
        }
        self.queue.extend(out.queue);
        for k in out.rounds {
            self.round_jobs.insert(k.clone());
            self.queue.push_back(k);
        }
        // The PR you're looking at stays, kept or not, until you look elsewhere.
        for k in &out.forget {
            if self.selected.as_ref() != Some(k) {
                self.forget(k);
            }
        }
        let interval = self.cleanup_interval();
        out.missing
            .iter()
            .filter(|k| {
                // Don't pull the rug out from under a running review or question.
                let busy =
                    self.running_reviews.contains(*k) || self.queue.contains(k) || self.chat_busy.contains_key(*k);
                let checked_recently = self.gone_checked.get(*k).is_some_and(|t| t.elapsed() < interval);
                !busy && !checked_recently && !self.gone_checking.contains(*k)
            })
            .filter_map(|k| self.rec(k).cloned())
            .collect()
    }

    /// Asks gh (or git) what happened to PRs that left the open list.
    /// Merged: everything assist kept for it is deleted. Closed: kept but hidden, in case it reopens.
    fn check_gone(&mut self, gone: Vec<PrRecord>, cx: &mut Context<Self>) {
        if gone.is_empty() {
            return;
        }
        for r in &gone {
            self.gone_checking.insert(r.info.key());
        }
        cx.spawn(async move |this, cx| {
            let results = process::job_at(Priority::Background, None, move || {
                gone.into_iter()
                    .map(|rec| {
                        let state = source::gone_state(&rec.info);
                        let problems = match state {
                            Ok(source::Gone::Merged) => cleanup::purge(&rec),
                            _ => Vec::new(),
                        };
                        (rec.info.key(), rec.info.label(), state, problems)
                    })
                    .collect::<Vec<_>>()
            })
            .await;
            this.update(cx, |this, cx| {
                let mut cleaned = Vec::new();
                let mut notes = Vec::new();
                for (key, label, state, problems) in results {
                    this.gone_checking.remove(&key);
                    match state {
                        Ok(source::Gone::Merged) => {
                            this.forget(&key);
                            // A merged PR never comes back, so there's nothing left to hide.
                            if this.cfg.hidden_prs.remove(&key) {
                                this.save_config();
                            }
                            cleaned.push(label);
                            notes.extend(problems);
                        }
                        Ok(state) => {
                            // Closed or still open: look again after `cleanup_minutes`.
                            this.gone_checked.insert(key.clone(), Instant::now());
                            let closed = state == source::Gone::Closed;
                            if let Some(r) = this.rec_mut(&key)
                                && r.closed != closed
                            {
                                r.closed = closed;
                                let _ = store::save(r);
                            }
                        }
                        // Try again on the next poll.
                        Err(e) => notes.push(format!("{label}: {e}")),
                    }
                }
                if !cleaned.is_empty() {
                    this.status = format!("Merged, local data removed: {}", cleaned.join(", "));
                }
                if !notes.is_empty() {
                    log::warn!("cleanup: {}", notes.join("; "));
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Drops a PR from memory (its files are already gone).
    fn forget(&mut self, key: &str) {
        self.prs.shift_remove(key);
        self.diffs.remove(key);
        self.diff_errors.remove(key);
        self.conversations.remove(key);
        self.forget_threads(key);
        let prefix = format!("{key}|");
        self.item_inputs.retain(|k, _| !k.starts_with(&prefix));
        self.snippets.retain(|k, _| !k.starts_with(&prefix));
        self.expanded_items.retain(|k| !k.starts_with(&prefix));
        self.review_inputs.remove(key);
        self.submit_errors.remove(key);
        self.pending.forget(key);
        self.reply_cards.forget(key);
        if self.composer.as_ref().is_some_and(|c| c.key == key) {
            self.composer = None;
        }
        if self.selected.as_deref() == Some(key) {
            self.selected = None;
            self.focused_item = None;
        }
    }

    // ---------- selection and diffs ----------

    pub fn select(&mut self, key: String, cx: &mut Context<Self>) {
        self.show_prompts = false;
        self.show_settings = false;
        if self.selected.as_ref() != Some(&key) {
            self.leave_selected();
        }
        // What changed on your own PR is told at the top of the Overview, and your own PR
        // has no Review tab.
        let to_overview = self.rec(&key).is_some_and(|r| {
            (r.review.is_none() && self.tab == Tab::Walkthrough)
                || (Self::is_mine(r) && self.tab == Tab::Review)
                || !r.attention().is_empty()
        });
        if to_overview {
            self.tab = Tab::Overview;
        }
        // Opening a PR only looks at it. Its data is kept on disk once you review it
        // or comment on it; until then nothing of it is saved (`store::save` skips it).
        if let Some(r) = self.rec_mut(&key)
            && r.unseen
        {
            r.unseen = false;
            let _ = store::save(r);
        }
        self.selected = Some(key.clone());
        self.focused_item = None;
        self.ensure_diff(&key, cx);
        self.ensure_conversation(&key, false, cx);
        self.sync_draft(&key, false, cx);
        cx.notify();
    }

    /// You've looked at the selected PR and are moving on: on your own PR, what it shows now
    /// is no longer news. Call before `selected` changes.
    fn leave_selected(&mut self) {
        let Some(key) = self.selected.clone() else { return };
        if self.merge_confirm.as_ref() == Some(&key) {
            self.merge_confirm = None;
        }
        self.approve_confirm = None;
        if self.rec_mut(&key).is_some_and(|r| r.mark_seen()) {
            self.save(&key);
        }
    }

    /// Fetches the PR's comments and review state from GitHub, at most once a minute
    /// unless `force`. Also refreshes where your review stands.
    pub fn ensure_conversation(&mut self, key: &str, force: bool, cx: &mut Context<Self>) {
        let Some(rec) = self.rec(key) else { return };
        if rec.info.source != SourceKind::Gh || self.conv_loading.contains(key) {
            return;
        }
        if !force && self.conversations.get(key).is_some_and(|(at, _)| at.elapsed() < Duration::from_secs(60)) {
            return;
        }
        let key = key.to_string();
        self.show_cached_conversation(&key, cx);
        let job = self.conversation_job(&key);
        self.conv_loading.insert(key.clone());
        cx.spawn(async move |this, cx| {
            let res = job.await;
            this.update(cx, |this, cx| {
                this.conv_loading.remove(&key);
                this.fold_conversation(&key, res, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// A PR opened for the first time this run shows the comments it had when assist last
    /// fetched them, until GitHub answers again. Only kept PRs have them on disk.
    fn show_cached_conversation(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.conversations.contains_key(key) {
            return;
        }
        let Some(c) = source::cached_conversation(key) else { return };
        self.ensure_images(c.comments.iter().map(|c| c.body.as_str()), cx);
        // As old as can be, so the next look asks GitHub.
        let at = Instant::now().checked_sub(Duration::from_secs(3600)).unwrap_or_else(Instant::now);
        self.conversations.insert(key.to_string(), (at, Ok(c)));
    }

    /// Fetches the PR's conversation off the main thread; a kept PR's is also written to
    /// the cache there.
    fn conversation_job(
        &self,
        key: &str,
    ) -> impl std::future::Future<Output = anyhow::Result<source::Conversation>> + 'static + use<> {
        let rec = self.rec(key);
        let info = rec.map(|r| r.info.clone());
        let keep = rec.is_some_and(|r| r.kept);
        let key = key.to_string();
        process::job(None, move || {
            let info = info.ok_or_else(|| anyhow::anyhow!("{key} is gone"))?;
            let c = source::conversation(&info)?;
            if keep && let Err(e) = source::keep_conversation(&key, &c) {
                log::warn!("caching the comments of {key}: {e:#}");
            }
            Ok(c)
        })
    }

    /// Takes in a fetched conversation, and with it where your review stands. When GitHub
    /// couldn't be asked, the comments already shown stay. Returns the error, if any.
    fn fold_conversation(
        &mut self,
        key: &str,
        res: anyhow::Result<source::Conversation>,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let c = match res {
            Ok(c) => c,
            Err(e) => {
                log::warn!("loading comments of {key}: {e:#}");
                let e = format!("{e:#}");
                if !self.conversations.get(key).is_some_and(|(_, c)| c.is_ok()) {
                    self.conversations.insert(key.to_string(), (Instant::now(), Err(e.clone())));
                }
                return Some(e);
            }
        };
        if let Some(r) = self.rec_mut(key)
            && (r.info.my_review != c.my_review || r.info.review_decision != c.review_decision)
        {
            r.info.my_review = c.my_review;
            r.info.review_decision = c.review_decision.clone();
            self.save(key);
        }
        self.ensure_images(c.comments.iter().map(|c| c.body.as_str()), cx);
        self.conversations.insert(key.to_string(), (Instant::now(), Ok(c)));
        None
    }

    pub fn conversation_loading(&self, key: &str) -> bool {
        self.conv_loading.contains(key)
    }

    pub fn ensure_diff(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(rec) = self.rec(key) else { return };
        let sha = rec.info.head_sha.clone();
        if self.diffs.get(key).is_some_and(|d| d.sha == sha) || self.diff_loading.contains(key) {
            return;
        }
        let (info, keep) = (rec.info.clone(), rec.kept);
        let key = key.to_string();
        // Nothing to show yet, and the head's diff has to be made with git: the diff of an
        // earlier head, cached, shows until it's ready.
        let earlier = !self.diffs.contains_key(&key) && !store::diff_cache(&key, &sha).exists();
        self.diff_loading.insert(key.clone());
        self.diff_errors.remove(&key);
        cx.spawn(async move |this, cx| {
            if earlier {
                let k = key.clone();
                let found = process::job(None, move || {
                    let (sha, path) = store::earlier_diff(&k)?;
                    std::fs::read_to_string(path).ok().map(|text| (sha, text))
                })
                .await;
                if let Some((old, text)) = found {
                    let shown = this.update(cx, |this, cx| {
                        if !this.diffs.contains_key(&key) {
                            this.show_diff(&key, old, &text, cx);
                            cx.notify();
                        }
                    });
                    if shown.is_err() {
                        return;
                    }
                }
            }
            let res = process::job(None, move || source::diff(&info, keep)).await;
            this.update(cx, |this, cx| {
                this.diff_loading.remove(&key);
                match res {
                    Ok(text) => this.show_diff(&key, sha, &text, cx),
                    Err(e) => {
                        this.diff_errors.insert(key.clone(), e.to_string());
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn show_diff(&mut self, key: &str, sha: String, text: &str, cx: &mut Context<Self>) {
        let files = diff::parse(text);
        let parsed = DiffFile::parse(text).unwrap_or_else(|e| {
            log::warn!("diff view parse error: {e}");
            Vec::new()
        });
        let state = cx.new(|cx| DiffState::new(parsed, cx));
        self.diffs.insert(key.to_string(), LoadedDiff { sha, files, state });
    }

    /// The diff shown is of an earlier head than the PR's, while the head's is made.
    pub fn diff_updating(&self, key: &str) -> bool {
        self.diff_loading.contains(key)
            && self.diffs.get(key).zip(self.rec(key)).is_some_and(|(d, r)| d.sha != r.info.head_sha)
    }

    /// The diff view for a walkthrough item's snippet, made once per PR head.
    /// None until the PR's diff is loaded, or when the diff has no lines there.
    pub fn snippet_state(
        &mut self,
        key: &str,
        item: &WalkItem,
        cx: &mut Context<Self>,
    ) -> Option<(Entity<DiffState>, usize)> {
        let d = self.diffs.get(key)?;
        let lines = snippet_lines(&d.files, item);
        if lines.is_empty() {
            return None;
        }
        let n = lines.len();
        let id = format!("{key}|{}|{}", item.id, d.sha);
        if let Some(s) = self.snippets.get(&id) {
            return Some((s.clone(), n));
        }
        let path = diff::find_file(&d.files, &item.file)?.path.clone();
        let files = DiffFile::parse(&diff::mini_patch(&path, &lines)).ok()?;
        let state = cx.new(|cx| DiffState::new(files, cx).with_context_lines(None));
        self.snippets.insert(id, state.clone());
        Some((state, n))
    }

    /// Opens the walkthrough at its first open item: in the latest walkthrough, or else in
    /// the newest one before it that still has one.
    pub fn start_walkthrough(&mut self, key: &str, cx: &mut Context<Self>) {
        self.tab = Tab::Walkthrough;
        self.walk_shown.remove(key);
        self.focused_item = None;
        if let Some(rec) = self.rec(key) {
            let first_open = rec.current_walks().into_iter().find_map(|w| {
                rec.walk_items(w).iter().find(|i| i.status == ItemStatus::Open).map(|i| (w, i.id.clone()))
            });
            if let Some((w, id)) = first_open {
                if Some(w) != rec.latest_walk() {
                    self.walk_shown.insert(key.to_string(), w);
                }
                self.focused_item = Some(id);
            }
        }
        cx.notify();
    }

    /// Opens the walkthrough at item `id`, in whichever walkthrough holds it.
    pub fn open_item(&mut self, key: &str, id: &str, cx: &mut Context<Self>) {
        self.tab = Tab::Walkthrough;
        self.walk_shown.remove(key);
        if let Some(rec) = self.rec(key) {
            let walk = rec.current_walks().into_iter().find(|w| rec.walk_items(*w).iter().any(|i| i.id == id));
            if let Some(w) = walk.filter(|w| Some(*w) != rec.latest_walk()) {
                self.walk_shown.insert(key.to_string(), w);
            }
        }
        self.focused_item = Some(id.to_string());
        cx.notify();
    }

    pub fn jump_to(&mut self, key: &str, file: &str, line: usize, cx: &mut Context<Self>) {
        self.tab = Tab::Files;
        if let Some(d) = self.diffs.get(key) {
            let pos = DiffLinePosition::new(file.to_string(), DiffSide::Modified, line);
            d.state.update(cx, |s, cx| {
                if s.has_line(&pos) {
                    s.scroll_to_line(pos, cx);
                    if let Some(t) = self.sticky_headers.get(key) {
                        t.borrow_mut().jumped_to_path(s.files(), file);
                    }
                } else {
                    s.scroll_to_file(file, cx);
                }
            });
        }
        cx.notify();
    }

    /// The PR's review session, once it has started: the folder it runs in and its id.
    pub fn resumable_session(&self, key: &str) -> Option<(PathBuf, String)> {
        let r = self.rec(key)?;
        let sid = r.session_id.clone().filter(|_| r.session_started)?;
        Some((store::session_dir(r)?, sid))
    }

    pub fn resume_command(&self, key: &str) -> Option<String> {
        let (dir, sid) = self.resumable_session(key)?;
        Some(session::resume_command(&dir, &self.cfg.claude_bin, &sid))
    }
}

#[cfg(test)]
mod list_tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext};

    use super::{ListMode, Workspace};
    use crate::model::*;

    fn pr(n: u64, author: &str, requested: bool) -> PrRecord {
        let info = PrInfo {
            source: SourceKind::Git,
            author: author.into(),
            review_requested: requested,
            ..crate::actions::tests::info(n)
        };
        let mut rec = PrRecord::new(info);
        rec.kept = requested;
        rec
    }

    /// Before the first poll asks gh who you are, your own PRs are told by what was saved
    /// with them, so Mine lists them right away.
    #[test]
    fn your_own_prs_are_known_before_gh_says_who_you_are() {
        let mut mine = pr(1, "Me", false);
        mine.info.own = Some(OwnStatus::default());
        let theirs = pr(2, "ann", false);
        assert!(super::mine(None, &mine) && !super::mine(None, &theirs));
        assert!(super::mine(Some("me"), &mine) && !super::mine(Some("me"), &theirs));
        assert!(super::mine(Some("me"), &pr(3, "me", false)), "gh's word decides once it's known");
    }

    /// Each list shows its PRs; opening one from Other saves nothing, and Review keeps it.
    #[gpui::test]
    fn lists_show_their_prs_and_only_a_review_keeps_an_other_pr(cx: &mut TestAppContext) {
        let home = std::env::temp_dir().join(format!("assist-composer-test-{}", std::process::id()));
        // SAFETY: every test that sets ASSIST_HOME sets it to this same folder.
        unsafe { std::env::set_var("ASSIST_HOME", &home) };
        crate::source::set_viewer("me");
        cx.update(gpui_kit::init);
        let slot: Rc<RefCell<Option<Entity<Workspace>>>> = Rc::default();
        let s2 = slot.clone();
        let window = cx.add_window(move |window, cx| {
            let ws = cx.new(|cx| Workspace::new(window, cx));
            *s2.borrow_mut() = Some(ws.clone());
            gpui_kit::base::Root::new(ws, window, cx)
        });
        let ws = slot.borrow().clone().unwrap();
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        let (asks, mine, other) = (pr(90, "ann", true), pr(91, "Me", false), pr(92, "bob", false));
        // You reviewed it, so GitHub no longer asks you; it stays under Asks you, not Other.
        let mut reviewed = pr(93, "carol", false);
        reviewed.info.reviewed = Some(Default::default());
        let other_key = other.info.key();
        let file = home.join("prs").join(format!("{other_key}.json"));
        let _ = std::fs::remove_file(&file);
        cx.update(|_, cx| {
            ws.update(cx, |ws, _| {
                // Nothing runs a review here: the queue only fills.
                ws.cfg.max_parallel_reviews = 0;
                // Nor does opening a PR fetch its diff.
                ws.diff_loading.insert(other_key.clone());
                for r in [asks.clone(), mine.clone(), other.clone(), reviewed.clone()] {
                    ws.prs.insert(r.info.key(), r);
                }
            })
        });
        let shown = |ws: &Entity<Workspace>, cx: &mut VisualTestContext, mode: ListMode| {
            cx.update(|_, cx| ws.update(cx, |ws, _| ws.list_mode = mode));
            ws.read_with(cx, |ws, _| ws.visible().map(|r| r.info.number.unwrap()).collect::<Vec<_>>())
        };
        assert_eq!(shown(&ws, cx, ListMode::Asks), vec![90, 93]);
        assert_eq!(shown(&ws, cx, ListMode::Mine), vec![91]);
        assert_eq!(shown(&ws, cx, ListMode::Other), vec![92]);
        // The notch counts the request, not the PR you reviewed with nothing new, nor Other.
        let counts = ws.read_with(cx, |ws, _| ws.notch_counts());
        assert_eq!(counts, super::NotchCounts { to_review: 1, mine: 1 });

        cx.update(|_, cx| ws.update(cx, |ws, cx| ws.select(other_key.clone(), cx)));
        assert!(!ws.read_with(cx, |ws, _| ws.rec(&other_key).unwrap().kept), "opening it keeps nothing");
        assert!(!file.exists());

        cx.update(|_, cx| ws.update(cx, |ws, cx| ws.request_review(&other_key, cx)));
        let status = ws.read_with(cx, |ws, _| {
            let r = ws.rec(&other_key).unwrap();
            (r.kept, r.status)
        });
        assert_eq!(status, (true, ReviewStatus::Queued));
        assert!(file.exists(), "a review keeps it on disk");
        let _ = std::fs::remove_file(&file);

        // A PR selected in one list doesn't follow you to another.
        let mine_key = mine.info.key();
        cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                ws.list_mode = ListMode::Mine;
                ws.diff_loading.insert(mine_key.clone());
                ws.select(mine_key.clone(), cx);
                ws.set_list_mode(ListMode::Other, cx);
            })
        });
        let (selected, shown) = ws.read_with(cx, |ws, _| {
            (ws.selected.clone(), ws.visible().map(|r| r.info.number.unwrap()).collect::<Vec<_>>())
        });
        assert_eq!((selected, shown), (None, vec![92]));
    }

    /// Hiding a PR moves it out of its list into the Hidden section, and out of the notch's
    /// counts; unhiding brings it back.
    #[gpui::test]
    fn hidden_prs_leave_the_list_and_the_notch(cx: &mut TestAppContext) {
        let home = std::env::temp_dir().join(format!("assist-composer-test-{}", std::process::id()));
        // SAFETY: every test that sets ASSIST_HOME sets it to this same folder.
        unsafe { std::env::set_var("ASSIST_HOME", &home) };
        crate::source::set_viewer("me");
        cx.update(gpui_kit::init);
        let slot: Rc<RefCell<Option<Entity<Workspace>>>> = Rc::default();
        let s2 = slot.clone();
        let window = cx.add_window(move |window, cx| {
            window.resize(gpui_kit::size(gpui_kit::px(1400.), gpui_kit::px(900.)));
            let ws = cx.new(|cx| Workspace::new(window, cx));
            *s2.borrow_mut() = Some(ws.clone());
            gpui_kit::base::Root::new(ws, window, cx)
        });
        let ws = slot.borrow().clone().unwrap();
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        let (a, b, mine) = (pr(80, "ann", true), pr(81, "bob", true), pr(82, "me", false));
        let (ka, kb) = (a.info.key(), b.info.key());
        cx.update(|_, cx| {
            ws.update(cx, |ws, _| {
                ws.cfg.max_parallel_reviews = 0;
                ws.list_mode = ListMode::Asks;
                ws.cfg.hidden_prs.clear();
                for r in [a, b, mine] {
                    ws.prs.insert(r.info.key(), r);
                }
            })
        });
        let lists = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
            ws.read_with(cx, |ws, _| {
                let nums = |it: &mut dyn Iterator<Item = &PrRecord>| it.map(|r| r.info.number.unwrap()).collect();
                let (shown, hidden): (Vec<u64>, Vec<u64>) = (nums(&mut ws.visible()), nums(&mut ws.hidden_visible()));
                (shown, hidden, ws.notch_counts().to_review)
            })
        };
        assert_eq!(lists(&ws, cx), (vec![80, 81], vec![], 2));

        // Hide is in the row's right-click menu, which opens past the pointer and closes on Esc.
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        let row = cx.debug_bounds(Box::leak(format!("row-{ka}").into_boxed_str())).expect("the row is drawn");
        let at = row.center();
        cx.simulate_mouse_down(at, gpui_kit::MouseButton::Right, gpui_kit::Modifiers::default());
        cx.simulate_mouse_up(at, gpui_kit::MouseButton::Right, gpui_kit::Modifiers::default());
        assert_eq!(ws.read_with(cx, |ws, _| ws.row_menu.as_ref().map(|m| m.at)), Some(at), "the menu opened");
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        cx.simulate_keystrokes("escape");
        assert!(ws.read_with(cx, |ws, _| ws.row_menu.is_none()), "Esc closes the menu");
        cx.update(|_, cx| ws.update(cx, |ws, cx| ws.set_hidden(&ka, true, cx)));
        assert_eq!(lists(&ws, cx), (vec![81], vec![80], 1), "hidden, and the notch follows");
        // Other tests write the same config.toml at the same time, so this checks the
        // setting, not the file (`config::tests` covers that it's written and read back).
        assert!(ws.read_with(cx, |ws, _| ws.cfg.hidden_prs.contains(&ka)));
        assert!(ws.read_with(cx, |ws, _| ws.selected.is_none()), "hiding doesn't open the PR");

        cx.update(|_, cx| ws.update(cx, |ws, cx| ws.set_hidden(&kb, true, cx)));
        assert_eq!(lists(&ws, cx), (vec![], vec![80, 81], 0));
        cx.update(|_, cx| ws.update(cx, |ws, cx| ws.set_hidden(&ka, false, cx)));
        assert_eq!(lists(&ws, cx), (vec![80], vec![81], 1));
        cx.update(|_, cx| ws.update(cx, |ws, cx| ws.set_hidden(&kb, false, cx)));
        assert!(ws.read_with(cx, |ws, _| ws.cfg.hidden_prs.is_empty()));
    }

    /// Cmd+click picks PRs, with the one open; a plain click forgets them. Reviewing them in
    /// one session queues them as one joint review, which starts together, and a PR taken
    /// off the queue leaves the rest together until only one is left.
    #[gpui::test]
    fn picked_prs_are_reviewed_together(cx: &mut TestAppContext) {
        let home = std::env::temp_dir().join(format!("assist-composer-test-{}", std::process::id()));
        // SAFETY: every test that sets ASSIST_HOME sets it to this same folder.
        unsafe { std::env::set_var("ASSIST_HOME", &home) };
        crate::source::set_viewer("me");
        cx.update(gpui_kit::init);
        let slot: Rc<RefCell<Option<Entity<Workspace>>>> = Rc::default();
        let s2 = slot.clone();
        let window = cx.add_window(move |window, cx| {
            window.resize(gpui_kit::size(gpui_kit::px(1400.), gpui_kit::px(900.)));
            let ws = cx.new(|cx| Workspace::new(window, cx));
            *s2.borrow_mut() = Some(ws.clone());
            gpui_kit::base::Root::new(ws, window, cx)
        });
        let ws = slot.borrow().clone().unwrap();
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        let recs = [pr(62, "ann", true), pr(60, "ann", true), pr(61, "ann", true)];
        let keys: Vec<String> = recs.iter().map(|r| r.info.key()).collect();
        let (k62, k60, k61) = (keys[0].clone(), keys[1].clone(), keys[2].clone());
        cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                // Nothing runs here: the queue only fills.
                ws.cfg.max_parallel_reviews = 0;
                ws.cfg.limit_parallel_reviews = true;
                ws.list_mode = ListMode::Asks;
                ws.cfg.hidden_prs.clear();
                for r in recs {
                    ws.diff_loading.insert(r.info.key());
                    ws.conv_loading.insert(r.info.key());
                    ws.prs.insert(r.info.key(), r);
                }
                ws.select(k62.clone(), cx);
            })
        });
        let draw = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                let _ = window.draw(cx);
            })
        };
        draw(cx);
        let row = |key: &str, cx: &mut VisualTestContext| {
            cx.debug_bounds(Box::leak(format!("row-{key}").into_boxed_str())).expect("the row is drawn").center()
        };
        let cmd = gpui_kit::Modifiers { platform: true, ..Default::default() };
        let at = row(&k60, cx);
        cx.simulate_click(at, cmd);
        assert_eq!(ws.read_with(cx, |ws, _| ws.picked.clone()), vec![k62.clone(), k60.clone()], "the open PR joins");
        draw(cx);
        assert!(cx.debug_bounds("picked-bar").is_some(), "two picked: the bar offers to review them");
        // A plain click forgets them and opens the PR.
        let at = row(&k61, cx);
        cx.simulate_click(at, gpui_kit::Modifiers::default());
        assert!(ws.read_with(cx, |ws, _| ws.picked.is_empty()));
        assert_eq!(ws.read_with(cx, |ws, _| ws.selected.clone()), Some(k61.clone()));
        for key in [&k60, &k62] {
            let at = row(key, cx);
            cx.simulate_click(at, cmd);
        }
        assert_eq!(ws.read_with(cx, |ws, _| ws.picked.len()), 3);

        cx.update(|_, cx| ws.update(cx, |ws, cx| ws.review_picked_together(cx)));
        let (queue, group, note, picked) = ws.read_with(cx, |ws, _| {
            (
                ws.queue.iter().cloned().collect::<Vec<_>>(),
                ws.joint.get(&k61).cloned(),
                ws.rec(&k61).unwrap().status_note.clone(),
                ws.picked.len(),
            )
        });
        let ordered = vec![k60.clone(), k61.clone(), k62.clone()];
        assert_eq!((queue, group, picked), (ordered.clone(), Some(ordered.clone()), 0), "lowest number first");
        assert_eq!(note, "Waiting to review together with #60 and #62");
        assert!(ws.read_with(cx, |ws, _| keys.iter().all(|k| ws.rec(k).unwrap().status == ReviewStatus::Queued)));
        draw(cx);

        // The first to come up takes the rest of its group off the queue with it.
        let members = ws.update(cx, |ws, _| {
            let batch = vec![k60.clone()];
            ws.queue.retain(|k| k != &k60);
            ws.take_joint(&k60, &batch, &Default::default())
        });
        assert_eq!(members, Some(ordered.clone()));
        assert!(ws.read_with(cx, |ws, _| ws.queue.is_empty()));
        cx.update(|_, cx| ws.update(cx, |ws, _| ws.queue.extend(ordered.clone())));

        // Taking PRs off the queue: two still go together, the last one goes alone.
        cx.update(|_, cx| ws.update(cx, |ws, cx| ws.cancel_review(&k62, cx)));
        let group = ws.read_with(cx, |ws, _| (ws.joint.get(&k60).cloned(), ws.joint.contains_key(&k62)));
        assert_eq!(group, (Some(vec![k60.clone(), k61.clone()]), false));
        cx.update(|_, cx| ws.update(cx, |ws, cx| ws.cancel_review(&k61, cx)));
        let (alone, note) = ws.read_with(cx, |ws, _| (ws.joint.is_empty(), ws.rec(&k60).unwrap().status_note.clone()));
        assert!(alone && note.is_empty(), "one left reviews alone");
        for key in &keys {
            let _ = std::fs::remove_file(home.join("prs").join(format!("{key}.json")));
        }
    }

    /// While Other loads, the list says so and offers Cancel, which stops the poll and
    /// keeps what's listed. Leaving Other stops it too.
    #[gpui::test]
    fn loading_other_prs_shows_and_can_be_canceled(cx: &mut TestAppContext) {
        let home = std::env::temp_dir().join(format!("assist-composer-test-{}", std::process::id()));
        // SAFETY: every test that sets ASSIST_HOME sets it to this same folder.
        unsafe { std::env::set_var("ASSIST_HOME", &home) };
        crate::source::set_viewer("me");
        cx.update(gpui_kit::init);
        let slot: Rc<RefCell<Option<Entity<Workspace>>>> = Rc::default();
        let s2 = slot.clone();
        let window = cx.add_window(move |window, cx| {
            window.resize(gpui_kit::size(gpui_kit::px(1400.), gpui_kit::px(900.)));
            let ws = cx.new(|cx| Workspace::new(window, cx));
            *s2.borrow_mut() = Some(ws.clone());
            gpui_kit::base::Root::new(ws, window, cx)
        });
        let ws = slot.borrow().clone().unwrap();
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        let other = pr(70, "bob", false);
        // A poll of every open PR, part way through (no real poll runs in this test).
        let start = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
            cx.update(|_, cx| {
                ws.update(cx, |ws, _| {
                    ws.list_mode = ListMode::Other;
                    ws.polling = true;
                    ws.poll_canceled = false;
                    ws.poll_scope = Some(crate::source::Scope::All);
                    ws.poll_progress = (1, 3);
                })
            })
        };
        cx.update(|_, cx| ws.update(cx, |ws, _| ws.prs.insert(other.info.key(), other.clone())));
        start(&ws, cx);
        let draw = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                let _ = window.draw(cx);
            })
        };
        draw(cx);
        assert!(cx.debug_bounds("loading-other").is_some(), "the list says it's loading");
        let cancel = cx.debug_bounds("cancel-other").expect("with a Cancel button");
        cx.simulate_click(cancel.center(), gpui_kit::Modifiers::default());
        draw(cx);
        assert!(ws.read_with(cx, |ws, _| ws.poll_canceled), "Cancel tells the poll to stop");
        assert!(cx.debug_bounds("loading-other").is_none());
        let shown = ws.read_with(cx, |ws, _| ws.visible().map(|r| r.info.number.unwrap()).collect::<Vec<_>>());
        assert_eq!(shown, vec![70], "what loaded stays");

        // Switching to another list stops it as well.
        start(&ws, cx);
        cx.update(|_, cx| ws.update(cx, |ws, cx| ws.set_list_mode(ListMode::Asks, cx)));
        assert!(ws.read_with(cx, |ws, _| ws.poll_canceled));
        cx.update(|_, cx| ws.update(cx, |ws, _| ws.polling = false));
    }

    /// Your own PR with news opens on the Overview (it has no Review tab), and what changed
    /// stops being news once you move on to another PR.
    #[gpui::test]
    fn leaving_your_own_pr_marks_what_changed_as_seen(cx: &mut TestAppContext) {
        let home = std::env::temp_dir().join(format!("assist-composer-test-{}", std::process::id()));
        // SAFETY: every test that sets ASSIST_HOME sets it to this same folder.
        unsafe { std::env::set_var("ASSIST_HOME", &home) };
        crate::source::set_viewer("me");
        cx.update(gpui_kit::init);
        let slot: Rc<RefCell<Option<Entity<Workspace>>>> = Rc::default();
        let s2 = slot.clone();
        let window = cx.add_window(move |window, cx| {
            let ws = cx.new(|cx| Workspace::new(window, cx));
            *s2.borrow_mut() = Some(ws.clone());
            gpui_kit::base::Root::new(ws, window, cx)
        });
        let ws = slot.borrow().clone().unwrap();
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        let mut mine = pr(93, "me", false);
        mine.info.own = Some(OwnStatus { ci: Some(Ci::Pending), ..Default::default() });
        mine.mark_seen();
        mine.info.own.as_mut().unwrap().ci = Some(Ci::Failing);
        let other = pr(94, "me", false);
        let (k_mine, k_other) = (mine.info.key(), other.info.key());
        cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                ws.diff_loading.extend([k_mine.clone(), k_other.clone()]);
                ws.prs.insert(k_mine.clone(), mine);
                ws.prs.insert(k_other.clone(), other);
                ws.tab = super::Tab::Review;
                ws.select(k_mine.clone(), cx);
            })
        });
        let (tab, news) = ws.read_with(cx, |ws, _| (ws.tab, ws.rec(&k_mine).unwrap().attention()));
        assert!(tab == super::Tab::Overview);
        assert_eq!(news, vec![Attention::CiFailed]);

        cx.update(|_, cx| ws.update(cx, |ws, cx| ws.select(k_other.clone(), cx)));
        assert!(ws.read_with(cx, |ws, _| ws.rec(&k_mine).unwrap().attention().is_empty()));
        let _ = std::fs::remove_file(home.join("prs").join(format!("{k_mine}.json")));
    }
}
