//! Your own PRs and those you reviewed: marking what changed as seen, advice on new
//! comments, fixing failing CI in Claude Code, merging.

use gpui_kit::*;

use super::session::{Asked, Launch, open_in_terminal, terminal_system, with_notes};
use super::*;
use crate::agent;
use crate::model::Role;
use crate::source::{MergeMethod, PrComment};

/// The model and effort Fix with Opus runs the PR's session on in Claude Code.
pub const FIX_MODEL: &str = "opus";
pub const FIX_EFFORT: &str = "high";

/// What a fix in Claude Code is about, as the status line and the chat tell it.
pub(super) struct FixTask {
    /// "fixing CI": what Opus is doing.
    pub doing: String,
    /// "to fix CI, push, …": what it was asked, after "Asked Opus … in Claude Code".
    pub asked: String,
}

impl Workspace {
    /// "Got it": what your PR shows now is no longer news.
    pub fn mark_seen(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.rec_mut(key).is_some_and(|r| r.mark_seen()) {
            self.save(key);
        }
        self.refresh_status(key, cx);
        cx.notify();
    }

    /// Comments by others since you last looked, oldest first, from the PR's conversation.
    /// None until the conversation has loaded.
    pub fn new_comments(&self, key: &str) -> Option<Vec<PrComment>> {
        let rec = self.rec(key)?;
        let me = source::known_viewer().unwrap_or_else(|| rec.info.author.clone());
        let since = rec.comments_seen_until();
        let Some((_, Ok(c))) = self.conversations.get(key) else { return None };
        Some(
            c.comments
                .iter()
                .filter(|c| !c.author.eq_ignore_ascii_case(&me))
                .filter(|c| c.at.is_some_and(|at| since.is_none_or(|s| at > s)))
                .cloned()
                .collect(),
        )
    }

    /// Asks the review session what to make of the new comments: whether they hold up and
    /// what to reply.
    pub fn ask_advice(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(comments) = self.new_comments(key).filter(|c| !c.is_empty()) else { return };
        let role = if self.is_own_pr(key) { "the author" } else { "a reviewer" };
        let message = self.cfg.render_prompt(prompts::ADVISE, &[("role", role), ("comments", &advice_list(&comments))]);
        let n = comments.len();
        let context = if n == 1 { "1 new comment".to_string() } else { format!("{n} new comments") };
        self.send(key, "What should I make of the new comments?".into(), Asked::Prompt { context, message }, cx);
    }

    /// Opens the PR's session in Claude Code on Opus at high effort, asked to fix the failing
    /// CI, push, and watch CI until it's green. A PR that hasn't been reviewed has no
    /// session yet, so a new one starts in a checkout of the PR head.
    pub fn fix_ci(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(rec) = self.rec(key) else { return };
        let own = rec.info.own.clone().unwrap_or_default();
        let checks = if own.failed_checks.is_empty() {
            "(see `gh pr checks`)".to_string()
        } else {
            own.failed_checks.join(", ")
        };
        let number = rec.info.number.map(|n| n.to_string()).unwrap_or_default();
        let prompt = self
            .cfg
            .render_prompt(prompts::FIX_CI, &[("branch", &rec.info.branch), ("number", &number), ("checks", &checks)]);
        let task =
            FixTask { doing: "fixing CI".into(), asked: "to fix CI, push, and watch CI until it's green".into() };
        self.open_fix(key, prompt, task, cx);
    }

    /// Opens the PR's session in Claude Code on Opus at high effort with `prompt` as its
    /// first message (see [`Workspace::fix_ci`]). A PR that hasn't been reviewed has no
    /// session yet, so a new one starts in a checkout of the PR head.
    pub(super) fn open_fix(&mut self, key: &str, prompt: String, task: FixTask, cx: &mut Context<Self>) {
        if self.chat_busy.contains_key(key) {
            self.status = format!(
                "The session is still answering here. Wait for it, or Stop it, before {} in Claude Code.",
                task.doing
            );
            cx.notify();
            return;
        }
        let cfg = self.cfg.clone();
        let Some(rec) = self.rec_mut(key) else { return };
        let reviewed = rec.review.is_some();
        // The PR's own session when there is one. A session started here without a review
        // isn't remembered: the review's session lives in another checkout.
        let (session, started, notes) = if reviewed {
            let s = rec.session_id.get_or_insert_with(|| uuid::Uuid::new_v4().to_string()).clone();
            (s, rec.session_started, rec.session_notes.clone())
        } else {
            (uuid::Uuid::new_v4().to_string(), false, Vec::new())
        };
        let message = with_notes(&notes, &prompt);
        let rec = rec.clone();
        let key = key.to_string();
        cx.spawn(async move |this, cx| {
            let res = process::job(None, move || -> anyhow::Result<String> {
                let mut launch = if reviewed {
                    let dir = source::session_worktree(&rec)?;
                    let started = started && agent::session_exists(&session);
                    Launch::new(dir, session, Some(message), &cfg, &rec, true, !started)
                } else {
                    Launch {
                        dir: source::worktree(&rec.info, &rec.info.head_sha)?,
                        session,
                        new_name: Some(agent::session_name(&rec)),
                        prompt: Some(message),
                        model: String::new(),
                        effort: String::new(),
                        system: terminal_system(&rec, true),
                    }
                };
                launch.model = FIX_MODEL.into();
                launch.effort = FIX_EFFORT.into();
                open_in_terminal(&cfg, &launch)
            })
            .await;
            this.update(cx, |this, cx| {
                match res {
                    Ok(app) => {
                        this.status = format!("{key}: Opus is {} in Claude Code, in {app}.", task.doing);
                        if let Some(r) = this.rec_mut(&key) {
                            if reviewed {
                                r.session_started = true;
                                r.session_notes.drain(..notes.len().min(r.session_notes.len()));
                            }
                            r.chat.push(ChatMsg::new(
                                Role::Note,
                                format!(
                                    "Asked Opus ({FIX_EFFORT} effort) in Claude Code, in {app}, {}. It works \
                                     there; this panel doesn't show it.",
                                    task.asked
                                ),
                                None,
                            ));
                        }
                        this.save(&key);
                    }
                    Err(e) => {
                        log::warn!("{} on {key} in a terminal: {e:#}", task.doing);
                        this.status = format!("Couldn't open Claude Code ({e:#}). Set terminal_app in config.toml.");
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Shows the merge choices for your PR, or hides them again.
    pub fn ask_merge(&mut self, key: Option<String>, cx: &mut Context<Self>) {
        if let Some(k) = &key {
            self.merge_errors.remove(k);
        }
        self.merge_confirm = key;
        cx.notify();
    }

    /// Merges your PR on GitHub, if its head is still the commit shown. On success the next
    /// poll finds it merged and removes what assist kept for it.
    pub fn merge_pr(&mut self, key: &str, method: MergeMethod, cx: &mut Context<Self>) {
        if self.merging.contains(key) {
            return;
        }
        let Some(rec) = self.rec(key) else { return };
        let (info, head, label) = (rec.info.clone(), rec.info.head_sha.clone(), rec.info.label());
        let key = key.to_string();
        self.merge_confirm = None;
        self.merge_errors.remove(&key);
        self.merging.insert(key.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = process::job(None, move || source::merge_pr(&info, method, &head)).await;
            this.update(cx, |this, cx| {
                this.merging.remove(&key);
                match res {
                    Ok(()) => {
                        this.status = format!("Merged {label}.");
                        if this.rec_mut(&key).is_some_and(|r| r.mark_seen()) {
                            this.save(&key);
                        }
                        // Out of the list and the notch now; asking GitHub confirms the merge
                        // and deletes what assist kept for it.
                        if let Some(r) = this.rec_mut(&key) {
                            r.closed = true;
                        }
                        let merged: Vec<PrRecord> = this.rec(&key).cloned().into_iter().collect();
                        this.check_gone(merged, cx);
                        this.poll(cx);
                    }
                    Err(e) => {
                        log::warn!("merging {key}: {e:#}");
                        this.merge_errors.insert(key.clone(), format!("{e:#}"));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

/// The new comments as the advice prompt lists them.
fn advice_list(comments: &[PrComment]) -> String {
    let mut out = String::new();
    for c in comments {
        let when = c.at.map(|t| t.format(" (%Y-%m-%d %H:%M UTC)").to_string()).unwrap_or_default();
        // The id a drafted reply names (see `reply_drafts`).
        let id = if c.id.is_empty() { String::new() } else { format!(" (comment {})", c.id) };
        out.push_str(&format!("- {} {}{when}{id}:\n", c.author, c.place));
        if let Some((who, body)) = &c.reply_to {
            out.push_str(&format!("  In reply to {who}:\n{}\n", quote(body)));
        }
        out.push_str(&quote(&c.body));
        out.push_str("\n\n");
    }
    out.trim_end().to_string()
}

fn quote(text: &str) -> String {
    text.lines().map(|l| format!("  > {l}")).collect::<Vec<_>>().join("\n")
}
