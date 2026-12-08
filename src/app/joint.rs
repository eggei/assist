//! PRs picked together in the list (Cmd+click), and reviewing them: separately, or in one
//! Review Assist session whose reviews know about each other (see `agent::review_joint`).
//!
//! A joint review goes through the review queue like any other: each of its PRs waits in
//! the queue, and when the first of them comes up the rest leave the queue with it.

use chrono::Utc;
use gpui_kit::*;

use super::*;
use crate::agent;
use crate::model::*;
use crate::process::{self, Priority};
use crate::source;
use crate::store;

impl Workspace {
    /// Cmd+click: adds the PR to the picked ones, or takes it back out. The PR you're
    /// looking at is picked along with the first one, as in Finder.
    pub fn toggle_picked(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.picked.is_empty()
            && let Some(open) = self.selected.clone().filter(|s| s != key && self.rec(s).is_some())
        {
            self.picked.push(open);
        }
        match self.picked.iter().position(|k| k == key) {
            Some(i) => {
                self.picked.remove(i);
            }
            None => self.picked.push(key.to_string()),
        }
        cx.notify();
    }

    /// Forgets the picked PRs. False when none were picked.
    pub fn clear_picked(&mut self, cx: &mut Context<Self>) -> bool {
        if self.picked.is_empty() {
            return false;
        }
        self.picked.clear();
        cx.notify();
        true
    }

    /// The picked PRs that are still listed, in the order they were picked.
    pub fn picked(&self) -> Vec<String> {
        self.picked.iter().filter(|k| self.rec(k).is_some()).cloned().collect()
    }

    /// Queues a review of each picked PR on its own.
    pub fn review_picked_separately(&mut self, cx: &mut Context<Self>) {
        let keys = self.picked();
        self.picked.clear();
        for key in keys {
            self.request_review(&key, cx);
        }
        cx.notify();
    }

    /// Queues one joint review of the picked PRs.
    pub fn review_picked_together(&mut self, cx: &mut Context<Self>) {
        let keys = self.picked();
        self.picked.clear();
        self.request_joint_review(keys, cx);
    }

    fn busy(&self, key: &str) -> bool {
        self.running_reviews.contains(key) || self.queue.iter().any(|k| k == key)
    }

    /// Queues `keys` to be reviewed together in one session. PRs already reviewing or
    /// waiting are left as they are; with fewer than two left, each is reviewed on its own.
    pub fn request_joint_review(&mut self, keys: Vec<String>, cx: &mut Context<Self>) {
        let mut keys: Vec<String> = keys.into_iter().filter(|k| self.rec(k).is_some() && !self.busy(k)).collect();
        keys.dedup();
        // The bottom of a stack usually has the lowest number: it goes first, and the
        // session runs in its checkout.
        keys.sort_by_key(|k| self.rec(k).map(|r| (r.info.repo_path.clone(), r.info.number)));
        if keys.len() < 2 {
            for key in keys {
                self.request_review(&key, cx);
            }
            return;
        }
        for key in &keys {
            let note = format!("Waiting to review together with {}", self.joint_others(key, &keys));
            if let Some(r) = self.rec_mut(key) {
                r.status = ReviewStatus::Queued;
                r.status_note = note;
                r.kept = true;
            }
            self.joint.insert(key.clone(), keys.clone());
            // Asking for a review is choosing to keep the PR.
            self.save(key);
            self.queue.push_back(key.clone());
        }
        self.pump(cx);
        cx.notify();
    }

    /// The other PRs of a joint review, as "#12 and #13".
    fn joint_others(&self, key: &str, group: &[String]) -> String {
        let labels: Vec<String> =
            group.iter().filter(|k| *k != key).filter_map(|k| self.rec(k)).map(|r| r.info.label()).collect();
        match labels.as_slice() {
            [] => String::new(),
            [one] => one.clone(),
            [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
        }
    }

    /// Takes a waiting PR out of its joint review. The rest still go together, or alone
    /// once only one is left.
    pub(super) fn leave_joint(&mut self, key: &str) {
        let Some(group) = self.joint.remove(key) else { return };
        let rest: Vec<String> = group.into_iter().filter(|k| k != key).collect();
        for k in &rest {
            if rest.len() < 2 {
                self.joint.remove(k);
                if let Some(r) = self.rec_mut(k).filter(|r| r.status == ReviewStatus::Queued) {
                    r.status_note.clear();
                }
            } else {
                self.joint.insert(k.clone(), rest.clone());
            }
        }
    }

    /// Stops a running joint review: all of its PRs, since they share one session.
    /// False when `key` isn't part of one.
    pub(super) fn cancel_joint(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let Some(group) = self.joint.get(key).cloned() else { return false };
        for k in &group {
            if let Some(r) = self.rec_mut(k) {
                r.status_note = "Canceling the joint review…".into();
            }
        }
        process::cancel(&review_tag(&group[0]));
        cx.notify();
        true
    }

    /// Whether `key` waits for a joint review, and the PRs to start with it: those of its
    /// group that are still waiting, in the queue or in `batch` (taken off the queue to
    /// start now) and not `started` yet. They leave the queue.
    pub(super) fn take_joint(&mut self, key: &str, batch: &[String], started: &HashSet<String>) -> Option<Vec<String>> {
        let group = self.joint.get(key)?.clone();
        let members: Vec<String> = group
            .into_iter()
            .filter(|k| k == key || (!started.contains(k) && (batch.contains(k) || self.queue.contains(k))))
            .collect();
        self.queue.retain(|k| !members.contains(k));
        Some(members)
    }

    /// Picks up joint reviews cut off by quitting: they start over, together.
    pub(super) fn rejoin_recoveries(&mut self, keys: &[String]) {
        for key in keys {
            let Some(rec) = self.rec_mut(key) else { continue };
            let Some(pending) = rec.pending_review.as_ref().filter(|p| !p.joint.is_empty()) else { continue };
            let group: Vec<String> = pending.joint.iter().filter(|k| keys.contains(k)).cloned().collect();
            rec.pending_review = None;
            rec.status_note = "Starting over the joint review that was running when assist closed…".into();
            if group.len() > 1 {
                self.joint.insert(key.clone(), group);
            }
        }
    }

    /// Reviews `keys` together (see `agent::review_joint`). One PR left runs alone.
    pub(super) fn run_joint(&mut self, keys: Vec<String>, cx: &mut Context<Self>) {
        let keys: Vec<String> = keys.into_iter().filter(|k| self.rec(k).is_some()).collect();
        if keys.len() < 2 {
            for key in keys {
                self.joint.remove(&key);
                self.run_review(key, cx);
            }
            return;
        }
        log::info!("reviewing {} together", keys.join(", "));
        let session = uuid::Uuid::new_v4().to_string();
        let mut infos = Vec::new();
        for key in &keys {
            self.joint.insert(key.clone(), keys.clone());
            let note = format!("Reviewing together with {}…", self.joint_others(key, &keys));
            let Some(rec) = self.rec_mut(key) else { continue };
            rec.status = ReviewStatus::Reviewing;
            rec.status_note = note;
            rec.pending_review = Some(PendingReview {
                session_id: session.clone(),
                head_sha: rec.info.head_sha.clone(),
                started_at: Utc::now(),
                joint: keys.clone(),
            });
            infos.push(rec.info.clone());
            self.running_reviews.insert(key.clone());
            self.save(key);
        }
        cx.notify();
        let cfg = self.cfg.clone();
        let tag = review_tag(&keys[0]);
        cx.spawn(async move |this, cx| {
            let res = process::job_at(Priority::Background, Some(tag), move || {
                let mut members = Vec::new();
                for info in infos {
                    let key = info.key();
                    let prepared = (|| -> anyhow::Result<agent::JointMember> {
                        let diff = source::diff(&info, true)?;
                        let worktree = source::worktree(&info, &info.head_sha)?;
                        let comments = source::author_comments(&info);
                        if let Err(e) = &comments {
                            log::warn!("{key}: couldn't load the author's comments: {e:#}");
                        }
                        Ok(agent::JointMember {
                            diff_path: store::diff_cache(&key, &info.head_sha),
                            author_comments: agent::format_author_comments(&comments),
                            info: info.clone(),
                            diff,
                            worktree,
                        })
                    })();
                    members.push(prepared.map_err(|e| anyhow::anyhow!("{}: {e:#}", info.label()))?);
                }
                process::with_priority(Priority::Low, || agent::review_joint(&cfg, &members, &session))
            })
            .await;
            this.update(cx, |this, cx| this.finish_joint(&keys, res, cx)).ok();
        })
        .detach();
    }

    /// Hands each PR its review from a joint run, or the reason it has none.
    pub(super) fn finish_joint(
        &mut self,
        keys: &[String],
        res: anyhow::Result<Vec<anyhow::Result<Review>>>,
        cx: &mut Context<Self>,
    ) {
        for key in keys {
            self.joint.remove(key);
        }
        match res {
            Ok(reviews) => {
                for (key, review) in keys.iter().zip(reviews) {
                    self.finish_review(key, review, cx);
                }
            }
            Err(e) => {
                for key in keys {
                    // Each PR gets its own copy, still telling a cancel from a failure.
                    let copy = if process::is_canceled(&e) {
                        anyhow::Error::new(process::Canceled)
                    } else {
                        anyhow::anyhow!("{e:#}")
                    };
                    self.finish_review(key, Err(copy), cx);
                }
            }
        }
    }
}
