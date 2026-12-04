//! Running, recovering and canceling reviews.

use chrono::Utc;
use gpui_kit::*;

use super::*;
use crate::agent;
use crate::model::Role;
use crate::model::*;
use crate::process::{self, Priority};
use crate::source;
use crate::store;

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
                // A review cut off by quitting waits here too; canceling drops it for good.
                r.pending_review = None;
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

    /// Starts queued reviews while the limit allows (see `Config::review_limit`).
    pub(super) fn pump(&mut self, cx: &mut Context<Self>) {
        for key in to_start(&mut self.queue, self.running_reviews.len(), self.cfg.review_limit()) {
            if self.rec(&key).is_some_and(|r| r.pending_review.is_some()) {
                self.recover_review(key, cx);
            } else {
                self.run_review(key, cx);
            }
        }
    }

    /// Queues the reviews cut off by quitting, ahead of the rest: they were running.
    pub(super) fn queue_recoveries(&mut self, keys: Vec<String>, cx: &mut Context<Self>) {
        for key in keys.into_iter().rev() {
            if let Some(r) = self.rec_mut(&key) {
                r.status = ReviewStatus::Queued;
                r.status_note = "Waiting to pick up the review that was running when assist closed…".into();
            }
            self.queue.push_front(key);
        }
        self.pump(cx);
    }

    /// Changes how many reviews run at once (None: no limit) and starts what now fits.
    pub fn set_review_limit(&mut self, limit: Option<usize>, cx: &mut Context<Self>) {
        match limit {
            Some(n) => {
                self.cfg.limit_parallel_reviews = true;
                self.cfg.max_parallel_reviews = n.max(1);
            }
            None => self.cfg.limit_parallel_reviews = false,
        }
        self.save_config();
        self.pump(cx);
        cx.notify();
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
            // Fetching and checking out runs in the background; Claude's run a step above it.
            let res = process::job_at(Priority::Background, Some(tag), move || {
                let text = source::diff(&info, true)?;
                let wt = source::worktree(&info, &info.head_sha)?;
                let path = store::diff_cache(&k2, &info.head_sha);
                let comments = source::author_comments(&info);
                if let Err(e) = &comments {
                    log::warn!("{k2}: couldn't load the author's comments: {e:#}");
                }
                let comments = agent::format_author_comments(&comments);
                process::with_priority(Priority::Low, || {
                    agent::review(&cfg, &info, &text, &path, &comments, &wt, &session)
                })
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
            let res = process::job_at(Priority::Low, Some(tag), move || {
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

/// Takes the reviews to start now off the front of `queue`: as many as fit beside the
/// `running` ones under `limit`, or all of them without a limit.
fn to_start(queue: &mut std::collections::VecDeque<String>, running: usize, limit: Option<usize>) -> Vec<String> {
    let room = limit.map_or(queue.len(), |n| n.saturating_sub(running));
    queue.drain(..room.min(queue.len())).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::to_start;

    fn queue(n: usize) -> VecDeque<String> {
        (1..=n).map(|i| format!("pr-{i}")).collect()
    }

    #[test]
    fn starts_two_at_once_and_queues_the_rest() {
        let mut q = queue(5);
        assert_eq!(to_start(&mut q, 0, Some(2)), ["pr-1", "pr-2"]);
        assert_eq!(q.len(), 3);
        // Both still run: nothing more starts.
        assert!(to_start(&mut q, 2, Some(2)).is_empty());
        // One finished: the next in line starts.
        assert_eq!(to_start(&mut q, 1, Some(2)), ["pr-3"]);
    }

    #[test]
    fn a_lowered_limit_lets_running_reviews_finish() {
        let mut q = queue(2);
        assert!(to_start(&mut q, 4, Some(2)).is_empty());
        assert_eq!(q.len(), 2);
    }

    #[test]
    fn without_a_limit_every_queued_review_starts() {
        let mut q = queue(7);
        assert_eq!(to_start(&mut q, 3, None).len(), 7);
        assert!(q.is_empty());
    }
}
