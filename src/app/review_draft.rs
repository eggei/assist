//! Your review of a PR, as GitHub has it: line comments, a final comment, and whether it
//! comments, requests changes or approves. Written in the Review tab, sent as one review.

use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::*;

use super::*;
use crate::actions;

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
        let (info, draft, commit) = (rec.info.clone(), rec.draft.clone(), Self::review_commit(rec));
        let key = key.to_string();
        self.save(&key);
        self.submitting.insert(key.clone(), event);
        self.submit_errors.remove(&key);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (i2, d2) = (info.clone(), draft.clone());
            let res =
                process::job(None, move || source::submit_review(&i2, &commit, event, &d2.body, &d2.comments)).await;
            this.update(cx, |this, cx| {
                this.submitting.remove(&key);
                match res {
                    Ok(()) => this.review_submitted(&key, event, &draft, cx),
                    Err(e) => {
                        log::warn!("submitting a review of {key}: {e:#}");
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
        rec.draft.comments.retain(|c| !sent.comments.iter().any(|s| s.id == c.id));
        let body_unchanged = rec.draft.body == sent.body;
        if body_unchanged {
            rec.draft.body.clear();
        }
        let act = PrAction::new(event.action_kind(), sent.body.trim().to_string(), String::new());
        let id = act.id.clone();
        rec.actions.push(act);
        actions::finish_remote(rec, &id, Ok(()));
        if !sent.comments.is_empty() {
            let places: Vec<String> = sent.comments.iter().map(|c| c.lines.place()).collect();
            rec.session_notes.push(format!("The review went out with line comments on {}", places.join(", ")));
        }
        let n = sent.comments.len();
        self.status = match n {
            0 => format!("Review submitted: {}", event.label()),
            1 => format!("Review submitted: {} with 1 line comment", event.label()),
            n => format!("Review submitted: {} with {n} line comments", event.label()),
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
