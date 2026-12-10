//! Your review of a PR, as GitHub has it: comments on lines and files, replies in threads,
//! a final comment, and whether it comments, requests changes or approves. Written in
//! assist, kept on your pending review on GitHub (see `source::pending`) and submitted as
//! one review.

use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::*;

use super::*;
use crate::actions;
use crate::source::pending;

/// Keeping drafts in step with pending reviews on GitHub.
#[derive(Default)]
pub struct PendingUi {
    /// PRs whose draft is going up to GitHub (or being read from it) now.
    syncing: HashSet<String>,
    /// PRs whose draft changed while it was going up, so it goes up again after.
    again: HashSet<String>,
    /// When each PR's draft was last in step with GitHub.
    last: HashMap<String, Instant>,
    /// Why the last sync failed, by PR.
    errors: HashMap<String, String>,
    /// Reviews submitted while their draft was going up, sent once it's done.
    submit_after: HashMap<String, ReviewEvent>,
}

impl PendingUi {
    pub fn syncing(&self, key: &str) -> bool {
        self.syncing.contains(key)
    }

    pub fn error(&self, key: &str) -> Option<&str> {
        self.errors.get(key).map(String::as_str)
    }

    pub(super) fn forget(&mut self, key: &str) {
        self.syncing.remove(key);
        self.again.remove(key);
        self.last.remove(key);
        self.errors.remove(key);
        self.submit_after.remove(key);
    }
}

impl Workspace {
    /// The final comment's editor for a PR, made once and kept in step with its draft.
    pub fn review_input(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> Entity<TextareaState> {
        if let Some(i) = self.review_inputs.get(key) {
            return i.clone();
        }
        let body = self.rec(key).map(|r| r.draft.body.clone()).unwrap_or_default();
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(4, 16)
                .placeholder("Leave a comment on the whole PR (Markdown)…")
                .default_value(body)
        });
        let k = key.to_string();
        let sub = cx.subscribe_in(&input, window, move |this, input, ev: &InputEvent, _, cx| match ev {
            InputEvent::Change => {
                let text = input.read(cx).value().to_string();
                if let Some(r) = this.rec_mut(&k) {
                    r.draft.body = text;
                    r.kept = true;
                }
                cx.notify();
            }
            InputEvent::Blur => this.save(&k),
            _ => {}
        });
        self.subs.push(sub);
        self.review_inputs.insert(key.to_string(), input.clone());
        input
    }

    /// True when you wrote the PR, so GitHub takes only a comment from you.
    pub fn is_own_pr(&self, key: &str) -> bool {
        let Some(r) = self.rec(key) else { return false };
        source::known_viewer().is_some_and(|me| me.eq_ignore_ascii_case(&r.info.author))
    }

    /// The commit the draft's line numbers belong to: the one its comments were written
    /// on when they agree, else the current head.
    pub fn review_commit(rec: &PrRecord) -> String {
        let mut shas = rec.draft.comments.iter().map(|c| c.head_sha.as_str());
        match shas.next() {
            Some(first) if !first.is_empty() && shas.all(|s| s == first) => first.to_string(),
            _ => rec.info.head_sha.clone(),
        }
    }

    /// Brings the PR's draft in step with your pending review on GitHub: puts new, edited
    /// and removed comments there, and takes in what was done on github.com. Runs when the
    /// draft changes (`force`) and when the PR is opened, at most once a minute unless
    /// something waits to go up. Comments kept by an assist from before pending reviews go
    /// up the same way. Not for your own PRs, which have no review.
    pub fn sync_draft(&mut self, key: &str, force: bool, cx: &mut Context<Self>) {
        // Tests don't talk to GitHub, and a job outliving its test upsets the test executor.
        if cfg!(test) {
            return;
        }
        let Some(rec) = self.rec(key) else { return };
        if rec.info.source != SourceKind::Gh || Self::is_mine(rec) || self.submitting.contains_key(key) {
            return;
        }
        if self.pending.syncing.contains(key) {
            if force {
                self.pending.again.insert(key.to_string());
            }
            return;
        }
        let stale = self.pending.last.get(key).is_none_or(|at| at.elapsed() >= Duration::from_secs(60));
        if !(force || stale || rec.draft.needs_push()) {
            return;
        }
        let (info, draft, commit) = (rec.info.clone(), rec.draft.clone(), Self::review_commit(rec));
        let key = key.to_string();
        self.pending.syncing.insert(key.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = process::job(None, move || pending::push(&info, &commit, &draft)).await;
            this.update(cx, |this, cx| {
                this.pending.syncing.remove(&key);
                this.pending.last.insert(key.clone(), Instant::now());
                match res {
                    Ok(pushed) => {
                        this.pending.errors.remove(&key);
                        this.record_push(&key, &pushed);
                    }
                    Err(e) => {
                        log::warn!("syncing the pending review of {key}: {e:#}");
                        this.pending.errors.insert(key.clone(), format!("{e:#}"));
                    }
                }
                if let Some(event) = this.pending.submit_after.remove(&key) {
                    this.submitting.remove(&key);
                    this.pending.again.remove(&key);
                    this.submit_review(&key, event, cx);
                } else if this.pending.again.remove(&key) {
                    this.sync_draft(&key, true, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Folds a push's news into the PR's draft: what GitHub had, then what the push did.
    fn record_push(&mut self, key: &str, pushed: &pending::Pushed) {
        let Some(rec) = self.rec_mut(key) else { return };
        let head = rec.info.head_sha.clone();
        let before = rec.draft.clone();
        pending::reconcile(&mut rec.draft, &pushed.state, &head);
        pending::record(&mut rec.draft, pushed);
        if rec.draft != before {
            // Comments started on github.com are worth keeping too.
            rec.kept |= !rec.draft.is_empty();
            let body_changed = rec.draft.body != before.body;
            self.save(key);
            if body_changed {
                // Made again from the draft the next time the tab draws.
                self.review_inputs.remove(key);
            }
        }
    }

    pub fn submit_review(&mut self, key: &str, event: ReviewEvent, cx: &mut Context<Self>) {
        if self.submitting.contains_key(key) {
            return;
        }
        let own = self.is_own_pr(key);
        let Some(rec) = self.rec(key) else { return };
        if let Some(why) = event.refusal(&rec.draft, own) {
            self.submit_errors.insert(key.to_string(), why.to_string());
            cx.notify();
            return;
        }
        let key = key.to_string();
        self.submit_errors.remove(&key);
        self.submitting.insert(key.clone(), event);
        if self.pending.syncing.contains(&key) {
            // Sent once the comments going up now are there, so none goes up twice.
            self.pending.submit_after.insert(key, event);
            cx.notify();
            return;
        }
        let Some(rec) = self.rec(&key) else { return };
        let (info, draft, commit) = (rec.info.clone(), rec.draft.clone(), Self::review_commit(rec));
        self.save(&key);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (i2, d2) = (info.clone(), draft.clone());
            let (pushed, res) = process::job(None, move || pending::submit(&i2, &commit, &d2, event)).await;
            this.update(cx, |this, cx| {
                this.submitting.remove(&key);
                this.pending.last.insert(key.clone(), Instant::now());
                match res {
                    Ok(()) => this.review_submitted(&key, event, &draft, cx),
                    Err(e) => {
                        log::warn!("submitting a review of {key}: {e:#}");
                        if let Some(p) = &pushed {
                            this.record_push(&key, p);
                        }
                        this.submit_errors.insert(key.clone(), format!("{e:#}"));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Clears what was sent, keeps anything written meanwhile, and logs it.
    fn review_submitted(&mut self, key: &str, event: ReviewEvent, sent: &ReviewDraft, cx: &mut Context<Self>) {
        let Some(rec) = self.rec_mut(key) else { return };
        // Everything on the pending review went with it, whether written here or on GitHub.
        rec.draft.comments.retain(|c| !sent.comments.iter().any(|s| s.id == c.id) && c.github.is_none());
        rec.draft.github_review = None;
        rec.draft.to_delete.clear();
        let body_unchanged = rec.draft.body == sent.body;
        if body_unchanged {
            rec.draft.body.clear();
        }
        let act = PrAction::new(event.action_kind(), sent.body.trim().to_string(), String::new());
        let id = act.id.clone();
        rec.actions.push(act);
        actions::finish_remote(rec, &id, Ok(()));
        if !sent.comments.is_empty() {
            let places: Vec<String> = sent.comments.iter().map(DraftComment::place).collect();
            rec.session_notes.push(format!("The review went out with comments on {}", places.join(", ")));
        }
        let n = sent.comments.len();
        self.status = match n {
            0 => format!("Review submitted: {}", event.label()),
            1 => format!("Review submitted: {} with 1 comment", event.label()),
            n => format!("Review submitted: {} with {n} comments", event.label()),
        };
        if body_unchanged {
            // Made again, empty, the next time the tab draws.
            self.review_inputs.remove(key);
        }
        let review = match event {
            ReviewEvent::Approve => MyReview::Approved,
            ReviewEvent::RequestChanges => MyReview::ChangesRequested,
            ReviewEvent::Comment => MyReview::Commented,
        };
        self.after_speaking(key, Some(review), cx);
        self.ensure_conversation(key, true, cx);
    }
}
