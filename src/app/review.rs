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

    /// Queues a walkthrough of the commits pushed since the PR's last walkthrough. It runs
    /// through the review queue, like a review.
    pub fn request_round(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.running_reviews.contains(key) || self.queue.iter().any(|k| k == key) {
            return;
        }
        let Some(r) = self.rec_mut(key).filter(|r| r.is_stale()) else { return };
        r.status = ReviewStatus::Queued;
        r.status_note.clear();
        self.round_jobs.insert(key.to_string());
        self.save(key);
        self.queue.push_back(key.to_string());
        self.pump(cx);
        cx.notify();
    }

    /// Takes a queued review off the queue, or stops a running one.
    pub fn cancel_review(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(pos) = self.queue.iter().position(|k| k == key) {
            self.queue.remove(pos);
            self.round_jobs.remove(key);
            self.leave_joint(key);
            if let Some(r) = self.rec_mut(key) {
                r.status = if r.review.is_some() { ReviewStatus::Reviewed } else { ReviewStatus::NotReviewed };
                r.status_note.clear();
                // A review cut off by quitting waits here too; canceling drops it for good.
                r.pending_review = None;
            }
            self.save(key);
            cx.notify();
        } else if self.running_reviews.contains(key) && !self.cancel_joint(key, cx) {
            if let Some(r) = self.rec_mut(key) {
                r.status_note = "Canceling…".into();
            }
            process::cancel(&review_tag(key));
            cx.notify();
        }
    }

    /// Starts queued reviews while the limit allows (see `Config::review_limit`).
    pub(super) fn pump(&mut self, cx: &mut Context<Self>) {
        let batch = to_start(&mut self.queue, self.running_reviews.len(), self.cfg.review_limit());
        let mut started = HashSet::new();
        for key in batch.iter().cloned() {
            if started.contains(&key) {
                continue;
            }
            // A joint review starts with the first of its PRs to come up.
            if let Some(members) = self.take_joint(&key, &batch, &started) {
                started.extend(members.iter().cloned());
                self.run_joint(members, cx);
                continue;
            }
            started.insert(key.clone());
            if self.rec(&key).is_some_and(|r| r.pending_review.is_some()) {
                self.recover_review(key, cx);
            } else if self.round_jobs.contains(&key) {
                self.run_round(key, cx);
            } else {
                self.run_review(key, cx);
            }
        }
    }

    /// Queues the reviews cut off by quitting, ahead of the rest: they were running.
    pub(super) fn queue_recoveries(&mut self, keys: Vec<String>, cx: &mut Context<Self>) {
        self.rejoin_recoveries(&keys);
        for key in keys.into_iter().rev() {
            if let Some(r) = self.rec_mut(&key) {
                r.status = ReviewStatus::Queued;
                // A joint review starts over (see `rejoin_recoveries`), and says so already.
                if r.pending_review.is_some() {
                    r.status_note = "Waiting to pick up the review that was running when assist closed…".into();
                }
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
            joint: Vec::new(),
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

    /// Walks through what changed since the PR's last walkthrough (see
    /// `agent::walk_new_commits`), resuming the newest Review Assist session Claude Code
    /// still has, or else in a new one.
    pub(super) fn run_round(&mut self, key: String, cx: &mut Context<Self>) {
        let Some(rec) = self.rec_mut(&key) else {
            self.round_jobs.remove(&key);
            return;
        };
        let Some(since) = rec.reviewed_head().map(str::to_string) else {
            rec.status = ReviewStatus::NotReviewed;
            self.round_jobs.remove(&key);
            return;
        };
        log::info!("walking through the new commits of {key} since {}", short_sha(&since));
        rec.status = ReviewStatus::Reviewing;
        rec.status_note = "Fetching the new commits…".into();
        let info = rec.info.clone();
        let sessions = rec.assist_sessions();
        let earlier = agent::earlier_walkthroughs(rec);
        let cfg = self.cfg.clone();
        self.running_reviews.insert(key.clone());
        self.save(&key);
        cx.notify();
        let tag = review_tag(&key);
        let fresh = uuid::Uuid::new_v4().to_string();
        cx.spawn(async move |this, cx| {
            let k2 = key.clone();
            let res = process::job_at(Priority::Background, Some(tag), move || {
                let delta = source::delta(&info, &since)?;
                let head_wt = source::worktree(&info, &info.head_sha)?;
                let path = store::delta_cache(&k2, &since, &info.head_sha);
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                std::fs::write(&path, &delta.diff)?;
                // A session resumes only from the folder it ran in.
                let resume = sessions
                    .into_iter()
                    .map(|(s, wt)| (s, wt.unwrap_or_else(|| store::legacy_worktree_dir(&k2))))
                    .find(|(s, wt)| wt.exists() && agent::session_exists(s));
                let run = match &resume {
                    Some((session, cwd)) => agent::RoundRun::Resume { session, cwd },
                    None => agent::RoundRun::Fresh { session: &fresh, earlier: &earlier },
                };
                process::with_priority(Priority::Low, || {
                    agent::walk_new_commits(&cfg, &info, &delta, &path, &head_wt, run)
                })
            })
            .await;
            this.update(cx, |this, cx| this.finish_round(&key, res, cx)).ok();
        })
        .detach();
    }

    pub(super) fn finish_round(&mut self, key: &str, res: anyhow::Result<Round>, cx: &mut Context<Self>) {
        self.running_reviews.remove(key);
        self.round_jobs.remove(key);
        let Some(rec) = self.rec_mut(key) else { return };
        // A round adds to the review: the PR stays reviewed whatever happens to it.
        rec.status = if rec.review.is_some() { ReviewStatus::Reviewed } else { ReviewStatus::NotReviewed };
        let mut cost = 0.;
        match res {
            Ok(round) => {
                log::info!(
                    "new commits of {key} walked through: {} items, ${:.2}",
                    round.walkthrough.len(),
                    round.cost_usd
                );
                cost = round.cost_usd;
                rec.add_round(round);
                rec.status_note.clear();
                // A session that already started was briefed without it: it hears with the next question.
                if rec.session_started
                    && let Some(r) = rec.rounds.last()
                {
                    let text = agent::round_text(r);
                    rec.session_notes.push(format!("The reviewer got a new walkthrough of new commits:\n{text}"));
                }
                self.walk_shown.remove(key);
            }
            Err(e) if process::is_canceled(&e) => rec.status_note = "Walkthrough of the new commits canceled.".into(),
            Err(e) => {
                log::warn!("walking through the new commits of {key} stopped: {e:#}");
                rec.status_note = format!("Couldn't walk through the new commits: {e}");
            }
        }
        self.spent += cost;
        self.save(key);
        self.pump(cx);
        cx.notify();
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
                // The review it replaces stays reachable as an earlier walkthrough.
                rec.set_review(review);
                rec.status = ReviewStatus::Reviewed;
                rec.status_note.clear();
                // A new briefing needs a fresh session.
                rec.session_id = Some(uuid::Uuid::new_v4().to_string());
                rec.session_started = false;
                if had_session {
                    rec.chat.push(ChatMsg::new(
                        Role::Note,
                        format!(
                            "New review for head {}. Later questions go to a new session.",
                            &sha[..7.min(sha.len())]
                        ),
                        None,
                    ));
                }
                // Archiving the old review renumbers the rounds.
                self.walk_shown.remove(&key);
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
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;

    use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext, px, size};

    use super::to_start;
    use crate::app::{Tab, Workspace};
    use crate::model::*;

    /// A reviewed PR with new commits: walking through them goes through the review queue,
    /// the Walkthrough tab draws every walkthrough, and canceling leaves the PR reviewed.
    #[gpui::test]
    fn new_commits_are_walked_through_from_the_review_queue(cx: &mut TestAppContext) {
        let home = std::env::temp_dir().join(format!("assist-composer-test-{}", std::process::id()));
        // SAFETY: every test that sets ASSIST_HOME sets it to this same folder.
        unsafe { std::env::set_var("ASSIST_HOME", &home) };
        cx.update(gpui_kit::init);
        let slot: Rc<RefCell<Option<Entity<Workspace>>>> = Rc::default();
        let s2 = slot.clone();
        let window = cx.add_window(move |window, cx| {
            window.resize(size(px(1400.), px(900.)));
            let ws = cx.new(|cx| Workspace::new(window, cx));
            *s2.borrow_mut() = Some(ws.clone());
            gpui_kit::base::Root::new(ws, window, cx)
        });
        let ws = slot.borrow().clone().unwrap();
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        let mut rec = crate::actions::tests::reviewed();
        rec.info.number = Some(95);
        rec.status = ReviewStatus::Reviewed;
        rec.info.head_sha = "b".repeat(40);
        let key = rec.info.key();
        let draw = |cx: &mut VisualTestContext| {
            for _ in 0..2 {
                cx.update(|w, cx| {
                    let _ = w.draw(cx);
                });
            }
        };
        cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                // Nothing runs here: the queue only fills.
                ws.cfg.max_parallel_reviews = 0;
                // Nor does opening it fetch its diff or comments.
                ws.diff_loading.insert(key.clone());
                ws.conv_loading.insert(key.clone());
                ws.prs.insert(key.clone(), rec.clone());
                ws.select(key.clone(), cx);
                ws.tab = Tab::Walkthrough;
            })
        });
        draw(cx);

        cx.update(|_, cx| ws.update(cx, |ws, cx| ws.request_round(&key, cx)));
        let queued = ws.read_with(cx, |ws, _| {
            (ws.rec(&key).unwrap().status, ws.round_jobs.contains(&key), ws.queue.contains(&key))
        });
        assert_eq!(queued, (ReviewStatus::Queued, true, true));
        draw(cx);
        cx.update(|_, cx| ws.update(cx, |ws, cx| ws.cancel_review(&key, cx)));
        let canceled = ws.read_with(cx, |ws, _| (ws.rec(&key).unwrap().status, ws.round_jobs.contains(&key)));
        assert_eq!(canceled, (ReviewStatus::Reviewed, false));

        // A round arrives: the tab shows it first, and the original stays a click away.
        let round = Round {
            kind: RoundKind::NewCommits,
            since_sha: "a".repeat(40),
            base_sha: "a".repeat(40),
            head_sha: "b".repeat(40),
            commits: 2,
            rewritten: true,
            walkthrough: rec.review.as_ref().unwrap().walkthrough.clone(),
            overall: "Fixes the null check.".into(),
            agent_summary: String::new(),
            assist_session_id: "s".into(),
            cost_usd: 0.,
            created_at: chrono::Utc::now(),
            worktree: None,
        };
        cx.update(|_, cx| ws.update(cx, |ws, cx| ws.finish_round(&key, Ok(round), cx)));
        let (walk, stale, id) = ws.read_with(cx, |ws, _| {
            let r = ws.rec(&key).unwrap();
            (r.latest_walk(), r.is_stale(), r.rounds[0].walkthrough[0].id.clone())
        });
        assert_eq!((walk, stale, id.as_str()), (Some(Walk::Round(0)), false, "W2"));
        draw(cx);
        cx.update(|_, cx| ws.update(cx, |ws, _| ws.walk_shown.insert(key.clone(), Walk::Review)));
        draw(cx);
        cx.update(|_, cx| ws.update(cx, |ws, cx| ws.start_walkthrough(&key, cx)));
        let (shown, focused) = ws.read_with(cx, |ws, _| (ws.walk_shown.get(&key).copied(), ws.focused_item.clone()));
        assert_eq!((shown, focused.as_deref()), (None, Some("W2")), "the latest walkthrough's first open item");
        let _ = std::fs::remove_file(home.join("prs").join(format!("{key}.json")));
    }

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
