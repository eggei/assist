//! What actions do to a PR record. Local actions (item status) apply here directly;
//! GitHub-facing ones run through `source::gh_action` and [`finish_remote`] records the result.
//! The review session hears about everything through `session_notes`.

use crate::model::{ActionKind, ActionStatus, ItemStatus, MyReview, PrRecord};

/// Applies a pending local action. `by_user` means it came from a button, so the session is told.
/// Returns false when there is nothing to apply (unknown id, already handled, or a GitHub action).
pub fn apply_local(rec: &mut PrRecord, id: &str, by_user: bool) -> bool {
    let Some(act) = rec.actions.iter().find(|a| a.id == id).cloned() else { return false };
    if act.status != ActionStatus::Pending || act.is_remote() {
        return false;
    }
    let result = match act.kind {
        ActionKind::ResolveItem | ActionKind::DismissItem | ActionKind::ReopenItem => {
            let status = match act.kind {
                ActionKind::ResolveItem => ItemStatus::Resolved,
                ActionKind::DismissItem => ItemStatus::Dismissed,
                _ => ItemStatus::Open,
            };
            match rec
                .review
                .as_mut()
                .and_then(|rv| rv.walkthrough.iter_mut().find(|i| i.id.eq_ignore_ascii_case(act.item_id.trim())))
            {
                Some(it) => {
                    it.status = status;
                    Ok(())
                }
                None => Err("no such walkthrough item"),
            }
        }
        _ => Err("unknown action"),
    };
    if let Some(a) = rec.actions.iter_mut().find(|a| a.id == id) {
        match result {
            Ok(()) => a.status = ActionStatus::Applied,
            Err(e) => {
                a.status = ActionStatus::Failed;
                a.error = e.into();
            }
        }
    }
    if by_user && result.is_ok() {
        rec.session_notes.push(format!("The reviewer did this in the app: {}", act.describe()));
    }
    true
}

/// The reviewer turned down an action the session proposed.
pub fn reject(rec: &mut PrRecord, id: &str) {
    if let Some(a) = rec.actions.iter_mut().find(|a| a.id == id) {
        a.status = ActionStatus::Rejected;
        let d = a.describe();
        rec.session_notes.push(format!("The reviewer rejected the proposed action: {d}"));
    }
}

/// Records how a GitHub action went, and what it changed.
pub fn finish_remote(rec: &mut PrRecord, id: &str, result: Result<(), String>) {
    let Some(a) = rec.actions.iter_mut().find(|a| a.id == id) else { return };
    let (kind, body, desc) = (a.kind, a.body.clone(), a.describe());
    match result {
        Ok(()) => {
            a.status = ActionStatus::Applied;
            a.error.clear();
            match kind {
                // Until the next poll says otherwise.
                ActionKind::Approve => rec.info.my_review = Some(MyReview::Approved),
                ActionKind::RequestChanges => rec.info.my_review = Some(MyReview::ChangesRequested),
                ActionKind::SetTitle => rec.info.title = body,
                ActionKind::SetDescription => rec.info.body = body,
                _ => {}
            }
            rec.session_notes.push(format!("Done on GitHub: {desc}"));
        }
        Err(e) => {
            a.status = ActionStatus::Failed;
            a.error = e.clone();
            rec.session_notes.push(format!("Failed on GitHub: {desc} ({e})"));
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::model::*;

    pub fn info(n: u64) -> PrInfo {
        PrInfo {
            source: SourceKind::Gh,
            repo_path: "/r".into(),
            repo_name: "o/r".into(),
            number: Some(n),
            branch: format!("b{n}"),
            base: "main".into(),
            head_sha: "a".repeat(40),
            title: format!("PR {n}"),
            body: String::new(),
            author: "someone".into(),
            url: None,
            is_draft: false,
            review_decision: None,
            my_review: None,
            review_requested: false,
            stack: None,
            own: None,
            reviewed: None,
        }
    }

    fn reviewed() -> PrRecord {
        let mut rec = PrRecord::new(info(1));
        rec.review = Some(Review {
            head_sha: "a".repeat(40),
            title: String::new(),
            description: String::new(),
            author_notes: vec![],
            walkthrough: vec![WalkItem {
                id: "W1".into(),
                title: "t".into(),
                detail: "d".into(),
                kind: ItemKind::Issue,
                file: "f.rs".into(),
                line_start: 1,
                line_end: 2,
                order_reason: String::new(),
                status: ItemStatus::Open,
            }],
            agent_summary: String::new(),
            overall: String::new(),
            assist_session_id: String::new(),
            cost_usd: 0.,
            created_at: chrono::Utc::now(),
            worktree: None,
        });
        rec
    }

    #[test]
    fn local_actions_change_the_record_and_tell_the_session() {
        let mut rec = reviewed();
        let act = PrAction::new(ActionKind::ResolveItem, String::new(), "w1".into());
        let id = act.id.clone();
        rec.actions.push(act);
        assert!(apply_local(&mut rec, &id, true));
        assert_eq!(rec.review.as_ref().unwrap().walkthrough[0].status, ItemStatus::Resolved);
        assert_eq!(rec.actions[0].status, ActionStatus::Applied);
        assert_eq!(rec.session_notes.len(), 1);
        // Applying twice does nothing.
        assert!(!apply_local(&mut rec, &id, true));
    }

    #[test]
    fn a_missing_item_fails_the_action() {
        let mut rec = reviewed();
        let act = PrAction::new(ActionKind::DismissItem, String::new(), "W9".into());
        let id = act.id.clone();
        rec.actions.push(act);
        apply_local(&mut rec, &id, false);
        assert_eq!(rec.actions[0].status, ActionStatus::Failed);
        assert!(rec.session_notes.is_empty());
    }

    #[test]
    fn github_actions_are_not_applied_locally() {
        let mut rec = reviewed();
        let act = PrAction::new(ActionKind::Approve, String::new(), String::new());
        let id = act.id.clone();
        rec.actions.push(act);
        assert!(!apply_local(&mut rec, &id, true));
        finish_remote(&mut rec, &id, Ok(()));
        assert_eq!(rec.info.my_review, Some(MyReview::Approved));
        assert_eq!(rec.actions[0].status, ActionStatus::Applied);
    }
}
