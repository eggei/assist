//! Running, recovering and canceling reviews.

use chrono::Utc;
use gpui_kit::*;

use super::*;
use crate::agent;
use crate::model::Role;
use crate::model::*;
use crate::source;
use crate::{process, store};

impl Workspace {
    // ---------- reviews ----------

    pub fn request_review(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.running_reviews.contains(key) || self.queue.iter().any(|k| k == key) {
            return;
        }
        if let Some(r) = self.rec_mut(key) {
            r.status = ReviewStatus::Queued;
            r.status_note.clear();
            r.kept = true;
        }
        // Asking for a review is choosing to keep the PR: its record is saved from now on.
        self.save(key);
        self.queue.push_back(key.to_string());
        self.pump(cx);
        cx.notify();
    }

    /// Takes a queued review off the queue, or stops a running one.
    pub fn cancel_review(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(pos) = self.queue.iter().position(|k| k == key) {
            self.queue.remove(pos);
            if let Some(r) = self.rec_mut(key) {
                r.status = if r.review.is_some() { ReviewStatus::Reviewed } else { ReviewStatus::NotReviewed };
                r.status_note.clear();
            }
            self.save(key);
            cx.notify();
        } else if self.running_reviews.contains(key) {
            if let Some(r) = self.rec_mut(key) {
                r.status_note = "Canceling…".into();
            }
            process::cancel(&review_tag(key));
            cx.notify();
        }
    }

    pub(super) fn pump(&mut self, cx: &mut Context<Self>) {
        while self.running_reviews.len() < self.cfg.max_parallel_reviews {
            let Some(key) = self.queue.pop_front() else { break };
            self.run_review(key, cx);
        }
    }

    pub(super) fn run_review(&mut self, key: String, cx: &mut Context<Self>) {
        log::info!("reviewing {key}");
        let Some(rec) = self.rec_mut(&key) else { return };
        rec.status = ReviewStatus::Reviewing;
        rec.status_note = "Fetching and checking out…".into();
        let session = uuid::Uuid::new_v4().to_string();
        rec.pending_review = Some(PendingReview {
            session_id: session.clone(),
            head_sha: rec.info.head_sha.clone(),
            started_at: Utc::now(),
        });
        let info = rec.info.clone();
        let cfg = self.cfg.clone();
        self.running_reviews.insert(key.clone());
        self.save(&key);
        cx.notify();
        let tag = review_tag(&key);
        cx.spawn(async move |this, cx| {
            let k2 = key.clone();
            let res = process::job(Some(tag), move || {
                let text = source::diff(&info, true)?;
                let wt = source::worktree(&info, &info.head_sha)?;
                let path = store::diff_cache(&k2, &info.head_sha);
                let comments = source::author_comments(&info);
                if let Err(e) = &comments {
                    log::warn!("{k2}: couldn't load the author's comments: {e:#}");
                }
                let comments = agent::format_author_comments(&comments);
                agent::review(&cfg, &info, &text, &path, &comments, &wt, &session)
            })
            .await;
            this.update(cx, |this, cx| this.finish_review(&key, res, cx)).ok();
        })
        .detach();
    }

    /// Picks up a review that was running when assist last closed (see `agent::recover_review`).
    /// If its session can't be found, the PR is reviewed again from scratch.
    pub(super) fn recover_review(&mut self, key: String, cx: &mut Context<Self>) {
        let Some(rec) = self.rec_mut(&key) else { return };
        let Some(pending) = rec.pending_review.clone() else { return };
        rec.status = ReviewStatus::Reviewing;
        rec.status_note = "Picking up the review that was running when assist closed…".into();
        let info = rec.info.clone();
        let cfg = self.cfg.clone();
        self.running_reviews.insert(key.clone());
        cx.notify();
        let tag = review_tag(&key);
        cx.spawn(async move |this, cx| {
            let res = process::job(Some(tag), move || {
                let diff_dir = store::diff_cache(&info.key(), &pending.head_sha)
                    .parent()
                    .map(|p| p.to_string_lossy().into_owned());
                let worktree = || {
                    // Reviews started before per-commit worktrees ran in the legacy folder.
                    let legacy = store::legacy_worktree_dir(&info.key());
                    let mine = store::worktree_dir(&info.key(), &pending.head_sha);
                    if !mine.exists() && legacy.join(".git").exists() {
                        Ok(legacy)
                    } else {
                        source::worktree(&info, &pending.head_sha)
                    }
                };
                agent::recover_review(&cfg, &pending, worktree, diff_dir)
            })
            .await;
            this.update(cx, |this, cx| match res {
                Ok(review) => this.finish_review(&key, Ok(review), cx),
                Err(e) if process::is_canceled(&e) => this.finish_review(&key, Err(e), cx),
                Err(e) => {
                    this.running_reviews.remove(&key);
                    if let Some(r) = this.rec_mut(&key) {
                        r.pending_review = None;
                    }
                    this.status = format!("Couldn't pick up the unfinished review of {key} ({e}); reviewing it again.");
                    this.request_review(&key, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn finish_review(&mut self, key: &str, res: anyhow::Result<Review>, cx: &mut Context<Self>) {
        let key = key.to_string();
        self.running_reviews.remove(&key);
        let Some(rec) = self.rec_mut(&key) else { return };
        rec.pending_review = None;
        match &res {
            Ok(r) => log::info!("review of {key} done: {} items, ${:.2}", r.walkthrough.len(), r.cost_usd),
            Err(e) => log::warn!("review of {key} stopped: {e:#}"),
        }
        match res {
            Ok(review) => {
                let cost = review.cost_usd;
                let sha = review.head_sha.clone();
                let had_session = rec.session_started;
                rec.review = Some(review);
                rec.status = ReviewStatus::Reviewed;
                rec.status_note.clear();
                // A new briefing needs a fresh session.
                rec.session_id = Some(uuid::Uuid::new_v4().to_string());
                rec.session_started = false;
                if had_session {
                    rec.chat.push(ChatMsg {
                        role: Role::Note,
                        text: format!(
                            "New review for head {}. Later questions go to a new session.",
                            &sha[..7.min(sha.len())]
                        ),
                        context: None,
                        at: Utc::now(),
                    });
                }
                self.spent += cost;
                if self.selected.as_deref() == Some(&key) && self.tab == Tab::Overview {
                    self.tab = Tab::Walkthrough;
                }
            }
            Err(e) if process::is_canceled(&e) => {
                rec.status = if rec.review.is_some() { ReviewStatus::Reviewed } else { ReviewStatus::NotReviewed };
                rec.status_note = "Review canceled.".into();
            }
            Err(e) => {
                rec.status = ReviewStatus::Failed;
                rec.status_note = e.to_string();
            }
        }
        self.save(&key);
        self.pump(cx);
        cx.notify();
    }
}
