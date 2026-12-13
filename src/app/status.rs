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

    /// Checks one PR now, after you acted on it, so the list catches up without
    /// waiting for the next round.
    pub fn refresh_status(&mut self, key: &str, cx: &mut Context<Self>) {
        self.check_statuses(Some(key.to_string()), cx);
    }

    /// The refresh button in the PR's header (and its shortcut): asks GitHub about this one PR
    /// now, whatever the schedule. Where it stands (reviews, CI, new commits, title and
    /// description) comes from the status check's query and is folded in the same way; its
    /// comments and threads are fetched again; and when its head moved, the diff of the new
    /// head is made. Only PRs on GitHub have anything to ask.
    pub fn refresh_pr(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(rec) = self.rec(key) else { return };
        let Some(number) = rec.info.number.filter(|_| rec.info.source == SourceKind::Gh) else { return };
        if self.refreshing.contains(key) {
            return;
        }
        let repo = rec.info.repo_path.clone();
        let label = rec.info.label();
        let watched = Watched { number, own: rec.info.own.is_some() };
        let key = key.to_string();
        self.refreshing.insert(key.clone());
        // A fetch of the comments already on its way will do.
        let conversation = (!self.conversation_loading(&key)).then(|| {
            self.conv_loading.insert(key.clone());
            self.conversation_job(&key)
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let r = repo.clone();
            let status = process::job(None, move || status::one(&r, watched));
            let comments = async move {
                match conversation {
                    Some(job) => Some(job.await),
                    None => None,
                }
            };
            let (status, comments) = futures::join!(status, comments);
            this.update(cx, |this, cx| {
                this.refreshing.remove(&key);
                let mut errors = Vec::new();
                // Before the comments are taken in, so a change here doesn't fetch them again.
                match status {
                    Ok(Some(st)) => this.apply_statuses(&repo, vec![st], cx),
                    Ok(None) => errors.push("GitHub didn't say how it stands".to_string()),
                    Err(e) => errors.push(format!("{e:#}")),
                }
                if let Some(res) = comments {
                    this.conv_loading.remove(&key);
                    errors.extend(this.fold_conversation(&key, res, cx).map(|e| format!("comments: {e}")));
                }
                // The diff of the head it has now, if that moved.
                this.ensure_diff(&key, cx);
                if !errors.is_empty() {
                    log::warn!("refreshing {key}: {}", errors.join("; "));
                    this.status = format!("Couldn't refresh {label}: {}", errors.join("; "));
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// What you said on a PR (a review, or a plain comment when `review` is None) shows in
    /// the list at once (see [`actions::spoke`]); then GitHub is asked.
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

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use gpui_kit::{AppContext as _, Entity, Focusable as _, TestAppContext, VisualTestContext, px, size};

    use crate::app::{Tab, Workspace};
    use crate::model::*;
    use crate::source::{self, Conversation, PrComment};
    use crate::store;

    fn stage(cx: &mut TestAppContext) -> (Entity<Workspace>, VisualTestContext) {
        let home = std::env::temp_dir().join(format!("assist-composer-test-{}", std::process::id()));
        // SAFETY: every test that sets ASSIST_HOME sets it to this same folder.
        unsafe { std::env::set_var("ASSIST_HOME", &home) };
        source::set_viewer("me");
        cx.update(gpui_kit::init);
        // Jobs run on their own threads and wake the window from there.
        cx.executor().allow_parking();
        let slot: Rc<RefCell<Option<Entity<Workspace>>>> = Rc::default();
        let s2 = slot.clone();
        let window = cx.add_window(move |window, cx| {
            window.resize(size(px(1400.), px(900.)));
            let ws = cx.new(|cx| Workspace::new(window, cx));
            *s2.borrow_mut() = Some(ws.clone());
            gpui_kit::base::Root::new(ws, window, cx)
        });
        let ws = slot.borrow().clone().unwrap();
        (ws, VisualTestContext::from_window(window.into(), cx))
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|w, cx| {
            let _ = w.draw(cx);
        });
    }

    /// Runs the window until `done`, while jobs on their own threads finish.
    fn wait(ws: &Entity<Workspace>, cx: &mut VisualTestContext, done: impl Fn(&Workspace) -> bool) {
        for _ in 0..500 {
            cx.run_until_parked();
            if ws.read_with(cx, |ws, _| done(ws)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("timed out");
    }

    /// A kept PR of a repo that isn't there, so every gh and git call fails at once. Its
    /// comments and the diff of an earlier head are in the cache from an earlier run.
    fn cached_pr(n: u64) -> PrRecord {
        let mut info = crate::actions::tests::info(n);
        info.repo_path = std::env::temp_dir().join("assist-no-such-repo");
        let key = info.key();
        let comment =
            PrComment { id: "1".into(), author: "ann".into(), body: "Cached words".into(), ..Default::default() };
        source::keep_conversation(&key, &Conversation { comments: vec![comment], ..Default::default() }).unwrap();
        let earlier = store::diff_cache(&key, &"b".repeat(40));
        std::fs::create_dir_all(earlier.parent().unwrap()).unwrap();
        std::fs::write(earlier, "diff --git a/x.rs b/x.rs\n--- a/x.rs\n+++ b/x.rs\n@@ -1 +1 @@\n-old\n+new\n").unwrap();
        let mut rec = PrRecord::new(info);
        rec.kept = true;
        rec
    }

    fn comments(ws: &Workspace, key: &str) -> Option<Vec<String>> {
        match ws.conversations.get(key) {
            Some((_, Ok(c))) => Some(c.comments.iter().map(|c| c.body.clone()).collect()),
            _ => None,
        }
    }

    /// A PR kept from an earlier run opens with what the cache holds while GitHub and git are
    /// asked again, and keeps showing it when they can't answer.
    #[gpui::test]
    fn a_cached_pr_opens_at_once_and_updates_in_the_background(cx: &mut TestAppContext) {
        let (ws, mut vcx) = stage(cx);
        let cx = &mut vcx;
        let rec = cached_pr(41);
        let key = rec.info.key();
        cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                ws.prs.insert(key.clone(), rec);
                ws.tab = Tab::Overview;
                ws.select(key.clone(), cx);
            })
        });
        let shown = ws.read_with(cx, |ws, _| (comments(ws, &key), ws.conversation_loading(&key)));
        assert_eq!(shown, (Some(vec!["Cached words".to_string()]), true), "the cached comments, while they're fetched");
        // Not `draw`, which runs what is waiting first: once GitHub has answered and the earlier
        // diff isn't read yet, nothing is updating for a moment.
        cx.update(|w, cx| {
            let _ = w.draw(cx);
        });
        assert!(cx.debug_bounds("pr-updating").is_some(), "the header says it's updating");

        // The head's diff has to be made; the earlier head's shows meanwhile.
        wait(&ws, cx, |ws| ws.diffs.contains_key(&key));
        let sha = ws.read_with(cx, |ws, _| ws.diffs[&key].sha.clone());
        assert_eq!(sha, "b".repeat(12));

        wait(&ws, cx, |ws| !ws.conversation_loading(&key) && !ws.diff_updating(&key));
        let left = ws.read_with(cx, |ws, _| (comments(ws, &key), ws.diffs.contains_key(&key)));
        assert_eq!(
            left,
            (Some(vec!["Cached words".to_string()]), true),
            "GitHub couldn't answer: what was shown stays"
        );
        let _ = std::fs::remove_file(store::conversation_cache(&key));
    }

    /// The refresh button (or Cmd+R) asks GitHub about the PR now; it spins until the answer
    /// is in, and what went wrong shows in the status bar.
    #[gpui::test]
    fn refreshing_a_pr_spins_until_done_and_says_what_went_wrong(cx: &mut TestAppContext) {
        let (ws, mut vcx) = stage(cx);
        let cx = &mut vcx;
        let rec = cached_pr(42);
        let key = rec.info.key();
        cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                ws.cfg.shortcuts.clear();
                crate::app::shortcuts::bind(&ws.cfg.shortcuts, cx);
                ws.prs.insert(key.clone(), rec);
                ws.tab = Tab::Overview;
                ws.select(key.clone(), cx);
            })
        });
        wait(&ws, cx, |ws| !ws.conversation_loading(&key) && !ws.diff_updating(&key));
        draw(cx);
        cx.update(|window, cx| ws.update(cx, |ws, cx| window.focus(&ws.focus, cx)));
        cx.simulate_keystrokes("cmd-r");
        let started = ws.read_with(cx, |ws, _| (ws.refreshing.contains(&key), ws.conversation_loading(&key)));
        assert_eq!(started, (true, true), "Cmd+R refreshes the PR and its comments");
        draw(cx);
        assert!(cx.debug_bounds("pr-updating").is_none(), "the button spins instead");

        wait(&ws, cx, |ws| ws.refreshing.is_empty());
        let (status, shown) = ws.read_with(cx, |ws, _| (ws.status.clone(), comments(ws, &key)));
        assert!(status.starts_with("Couldn't refresh #42"), "{status}");
        assert_eq!(shown, Some(vec!["Cached words".to_string()]));
        let _ = std::fs::remove_file(store::conversation_cache(&key));
    }

    /// Cmd+R refreshes the open PR wherever the keyboard is: typing in the chat box, in the
    /// diff, or on something no longer drawn (the diff after going to another tab, a menu
    /// that closed).
    #[gpui::test]
    fn cmd_r_refreshes_the_open_pr_wherever_focus_is(cx: &mut TestAppContext) {
        let (ws, mut vcx) = stage(cx);
        let cx = &mut vcx;
        let rec = cached_pr(43);
        let key = rec.info.key();
        cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                ws.cfg.shortcuts.clear();
                crate::app::shortcuts::bind(&ws.cfg.shortcuts, cx);
                ws.prs.insert(key.clone(), rec);
                ws.tab = Tab::Files;
                ws.select(key.clone(), cx);
            })
        });
        wait(&ws, cx, |ws| !ws.conversation_loading(&key) && !ws.diff_updating(&key) && ws.diffs.contains_key(&key));
        draw(cx);
        let (chat, diff) = ws.read_with(cx, |ws, cx| {
            (ws.chat_input.read(cx).focus_handle(cx), ws.diffs[&key].state.read(cx).focus_handle(cx))
        });
        let gone = cx.update(|_, cx| cx.focus_handle());
        let places = [
            ("the chat box", chat, Tab::Files),
            ("the diff", diff.clone(), Tab::Files),
            ("the diff, in the Overview", diff, Tab::Overview),
            ("nothing drawn", gone, Tab::Overview),
        ];
        for (place, focus, tab) in places {
            cx.update(|window, cx| {
                window.focus(&focus, cx);
                ws.update(cx, |ws, cx| {
                    ws.status.clear();
                    ws.tab = tab;
                    cx.notify();
                });
            });
            draw(cx);
            cx.simulate_keystrokes("cmd-r");
            wait(&ws, cx, |ws| ws.refreshing.is_empty() && !ws.conversation_loading(&key));
            let status = ws.read_with(cx, |ws, _| ws.status.clone());
            assert!(status.starts_with("Couldn't refresh #43"), "focus on {place}: {status:?}");
        }
        let typed = ws.read_with(cx, |ws, cx| ws.chat_input.read(cx).value().to_string());
        assert_eq!(typed, "", "Cmd+R types nothing");
        let _ = std::fs::remove_file(store::conversation_cache(&key));
    }
}
