//! The quick status check of the listed PRs (see `source::status`): every `status_seconds`,
//! and right after you act on a PR. Finding new PRs stays with the slower poll.

use std::collections::BTreeMap;

use super::*;
use crate::source::status::{self, PrStatus, Watched};

impl Workspace {
    /// The PRs a status check asks about, by repo: those on GitHub that the list holds and
    /// you haven't hidden, and those babysit watches. PRs listed only by Other are checked
    /// while Other is shown.
    fn watched(&self, only: Option<&str>) -> BTreeMap<PathBuf, Vec<Watched>> {
        let mut out: BTreeMap<PathBuf, Vec<Watched>> = BTreeMap::new();
        for (key, r) in &self.prs {
            let Some(number) = r.info.number else { continue };
            if only.is_some_and(|k| k != key) {
                continue;
            }
            let shown = r.kept || self.list_mode == ListMode::Other || self.selected.as_ref() == Some(key);
            // Babysit needs every status check, even on a PR you've hidden.
            let babysat = r.babysit.as_ref().is_some_and(crate::babysit::Babysit::active);
            if r.info.source != SourceKind::Gh
                || r.closed
                || !(shown || babysat)
                || (self.is_hidden(r) && !babysat)
                || !self.cfg.repos.contains(&r.info.repo_path)
            {
                continue;
            }
            out.entry(r.info.repo_path.clone()).or_default().push(Watched { number, own: r.info.own.is_some() });
        }
        out
    }

    /// How many PRs a check asks about, in how many projects.
    pub fn status_watched(&self) -> (usize, usize) {
        let w = self.watched(None);
        (w.values().map(Vec::len).sum(), w.len())
    }

    /// What a check of every watched PR costs, in GitHub points.
    pub fn status_cost(&self) -> u64 {
        let w: Vec<Vec<Watched>> = self.watched(None).into_values().collect();
        status::cycle_cost(&w)
    }

    /// The shortest interval that keeps checks within their share of GitHub's rate limit.
    pub fn status_floor(&self) -> u64 {
        status::min_seconds(self.status_cost())
    }

    /// How often status is checked: the setting, raised to the floor if it's under it.
    pub fn status_interval(&self) -> u64 {
        self.cfg.status_seconds.max(self.status_floor())
    }

    /// Sets how often status is checked. Never below the floor.
    pub fn set_status_seconds(&mut self, seconds: u64, cx: &mut Context<Self>) {
        self.cfg.status_seconds = seconds.max(self.status_floor());
        self.save_config();
        cx.notify();
    }

    pub(super) fn start_status_loop(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(seconds) = this.update(cx, |this, _| this.status_interval()) else { break };
                cx.background_executor().timer(Duration::from_secs(seconds)).await;
                if this.update(cx, |this, cx| this.check_statuses(None, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Checks one PR now, after you acted on it, so the list and the notch catch up without
    /// waiting for the next round.
    pub fn refresh_status(&mut self, key: &str, cx: &mut Context<Self>) {
        self.check_statuses(Some(key.to_string()), cx);
    }

    /// What you said on a PR (a review, or a plain comment when `review` is None) shows in
    /// the list and the notch at once (see [`actions::spoke`]); then GitHub is asked.
    pub(super) fn after_speaking(&mut self, key: &str, review: Option<MyReview>, cx: &mut Context<Self>) {
        if let Some(rec) = self.rec_mut(key) {
            crate::actions::spoke(rec, review, Utc::now());
            self.save(key);
        }
        self.refresh_status(key, cx);
        cx.notify();
    }

    /// Asks GitHub how the watched PRs stand (or only `only`) and folds the answers in. A
    /// scheduled check is skipped while a poll or another check runs.
    fn check_statuses(&mut self, only: Option<String>, cx: &mut Context<Self>) {
        if !self.cfg.use_gh || !self.gh_ok {
            return;
        }
        let scheduled = only.is_none();
        if scheduled && (self.polling || self.status_checking) {
            return;
        }
        let watched = self.watched(only.as_deref());
        if watched.is_empty() {
            return;
        }
        self.status_checking |= scheduled;
        // A check you're waiting on goes ahead of background work.
        let priority = if scheduled { Priority::Background } else { Priority::Normal };
        cx.spawn(async move |this, cx| {
            let results = process::job_at(priority, None, move || {
                watched.into_iter().map(|(repo, prs)| (repo.clone(), status::statuses(&repo, &prs))).collect::<Vec<_>>()
            })
            .await;
            this.update(cx, |this, cx| {
                if scheduled {
                    this.status_checking = false;
                    this.last_status_check = Some(Utc::now());
                }
                for (repo, res) in results {
                    match res {
                        Ok(found) => this.apply_statuses(&repo, found, cx),
                        Err(e) => log::warn!("status check of {}: {e:#}", repo.display()),
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Folds one repo's answers into the records (see [`sync::apply_status`]) and acts on
    /// the result: saves, queues reviews, starts or stops babysit's fix attempts, and checks
    /// merged or closed PRs.
    fn apply_statuses(&mut self, repo: &std::path::Path, found: Vec<PrStatus>, cx: &mut Context<Self>) {
        let auto_review = self.cfg.auto_review_requested;
        let mut gone = Vec::new();
        let mut queued = false;
        let mut selected_changed = false;
        for st in found {
            let Some(key) = self
                .prs
                .iter()
                .find(|(_, r)| r.info.repo_path == repo && r.info.number == Some(st.number))
                .map(|(k, _)| k.clone())
            else {
                continue;
            };
            let Some(rec) = self.prs.get_mut(&key) else { continue };
            let applied = sync::apply_status(rec, &st, auto_review);
            if applied.changed {
                self.save(&key);
                selected_changed |= self.selected.as_ref() == Some(&key);
            }
            if applied.queued {
                self.queue.push_back(key.clone());
                queued = true;
            }
            if applied.round {
                self.round_jobs.insert(key.clone());
                self.queue.push_back(key.clone());
                queued = true;
            }
            if applied.babysit_fix || applied.babysit_end {
                self.babysit_after_status(&key, applied.babysit_fix, applied.babysit_end, cx);
            }
            let busy = self.running_reviews.contains(&key)
                || self.babysitting.contains(&key)
                || self.queue.contains(&key)
                || self.chat_busy.contains_key(&key)
                || self.gone_checking.contains(&key);
            if applied.gone && !busy {
                gone.extend(self.rec(&key).cloned());
            }
        }
        if queued {
            self.pump(cx);
        }
        // New reviews or comments on the PR you're looking at show without reopening it.
        if selected_changed && let Some(key) = self.selected.clone() {
            self.ensure_conversation(&key, true, cx);
        }
        self.check_gone(gone, cx);
    }
}
