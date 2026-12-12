//! What actions do to a PR record. Local actions (item status, line comments in your draft
//! review) apply here directly; GitHub-facing ones run through `source::gh_action` and
//! [`finish_remote`] records the result. The review session hears about everything through
//! `session_notes`.

use crate::diff::{self, FilePatch};
use chrono::{DateTime, Utc};

use crate::model::{
    ActionKind, ActionStatus, DraftComment, ItemStatus, LineRef, MyReview, PrAction, PrRecord, ReviewedStatus,
    SourceKind,
};

/// What a line comment is checked against before it goes in the draft review.
#[derive(Clone, Copy, Default)]
pub struct CommentTarget<'a> {
    /// The PR's diff at its current head, as the app shows it. None until it's loaded.
    pub files: Option<&'a [FilePatch]>,
    /// You wrote the PR, so it has no review of yours to add comments to.
    pub own_pr: bool,
}

/// Applies a pending local action. `by_user` means it came from a button, so the session is told.
/// A line comment the session asked for that can't go in the draft fails, and the session
/// hears why. Returns false when there is nothing to apply (unknown id, already handled, or
/// a GitHub action).
pub fn apply_local(rec: &mut PrRecord, id: &str, by_user: bool, target: CommentTarget) -> bool {
    let Some(act) = rec.actions.iter().find(|a| a.id == id).cloned() else { return false };
    if act.status != ActionStatus::Pending || act.is_remote() {
        return false;
    }
    // Where a line comment landed, for the action's record: the diff's path, lines in order.
    let mut landed = None;
    let result: Result<(), String> = match act.kind {
        ActionKind::ResolveItem | ActionKind::DismissItem | ActionKind::ReopenItem => {
            let status = match act.kind {
                ActionKind::ResolveItem => ItemStatus::Resolved,
                ActionKind::DismissItem => ItemStatus::Dismissed,
                _ => ItemStatus::Open,
            };
            match rec.item_mut(&act.item_id) {
                Some(it) => {
                    it.status = status;
                    Ok(())
                }
                None => Err("no such walkthrough item".into()),
            }
        }
        ActionKind::LineComment => draft_comment(rec, &act, target).map(|c| {
            landed = Some(LineRef { code: String::new(), ..c.lines.clone() });
            rec.draft.comments.push(c);
            rec.kept = true;
        }),
        _ => Err("unknown action".into()),
    };
    if let Some(a) = rec.actions.iter_mut().find(|a| a.id == id) {
        match &result {
            Ok(()) => {
                a.status = ActionStatus::Applied;
                if landed.is_some() {
                    a.lines = landed;
                }
            }
            Err(e) => {
                a.status = ActionStatus::Failed;
                a.error = e.clone();
            }
        }
    }
    match &result {
        Ok(()) if by_user => rec.session_notes.push(format!("The reviewer did this in the app: {}", act.describe())),
        Err(e) if act.kind == ActionKind::LineComment => rec
            .session_notes
            .push(format!("Couldn't add your line comment to the draft review ({}): {e}", act.describe())),
        _ => {}
    }
    true
}

/// Gives a line comment the lines the question was asked about when the session left out
/// where it goes (the reviewer said "here" or "this line"): all of them, or only the file
/// when the session gave line numbers.
pub fn default_anchor(act: &mut PrAction, asked: Option<&LineRef>) {
    let Some(asked) = asked.filter(|_| act.kind == ActionKind::LineComment) else { return };
    match act.lines.as_mut() {
        Some(l) if !l.path.trim().is_empty() => {}
        Some(l) if l.start > 0 => l.path = asked.path.clone(),
        _ => act.lines = Some(LineRef { code: String::new(), ..asked.clone() }),
    }
}

/// The draft comment a line comment action stands for, or why GitHub wouldn't take it.
/// The same rules as a comment written in the app: a GitHub PR that isn't yours, and lines
/// of one hunk of the diff.
fn draft_comment(rec: &PrRecord, act: &PrAction, target: CommentTarget) -> Result<DraftComment, String> {
    if act.body.trim().is_empty() {
        return Err("the comment has no text".into());
    }
    if rec.info.source != SourceKind::Gh {
        return Err("review comments need a GitHub PR; this one is a branch".into());
    }
    if target.own_pr {
        return Err("this is the reviewer's own PR, which has no review to add line comments to".into());
    }
    let Some(asked) = act.lines.as_ref().filter(|l| !l.path.trim().is_empty() && l.start > 0) else {
        return Err("no file and line were given".into());
    };
    new_comment(rec, asked, &act.body, act.from_item.clone(), target.files)
}

/// A new comment on `asked` (lines, or a whole file when it has none), checked against the
/// diff `files` the way GitHub will: a file the PR changes, and lines of one hunk of it.
/// The path may leave out leading folders.
pub fn new_comment(
    rec: &PrRecord,
    asked: &LineRef,
    body: &str,
    item: Option<String>,
    files: Option<&[FilePatch]>,
) -> Result<DraftComment, String> {
    let body = body.trim();
    if body.is_empty() {
        return Err("the comment has no text".into());
    }
    if asked.path.trim().is_empty() {
        return Err("no file was given".into());
    }
    let Some(files) = files else {
        return Err("the PR's diff isn't loaded yet; open the PR's Files tab and ask again".into());
    };
    let wanted = asked.path.trim().trim_start_matches("./");
    let suffix = format!("/{wanted}");
    let Some(path) = files
        .iter()
        .find(|f| f.path == wanted)
        .or_else(|| files.iter().find(|f| f.path.ends_with(&suffix)))
        .map(|f| f.path.clone())
    else {
        return Err(format!("{wanted} isn't changed in this PR, so GitHub won't take a comment on it"));
    };
    if asked.is_file() {
        return Ok(DraftComment::new(LineRef::file(path), body.to_string(), rec.info.head_sha.clone(), item));
    }
    let lines = LineRef { path, code: String::new(), ..asked.clone() };
    let (start, end) = (lines.start.min(lines.end), lines.start.max(lines.end));
    let lines = LineRef { start, end, ..lines };
    if !diff::in_one_hunk(files, &lines.path, lines.modified, start, end) {
        let which = if lines.modified { "new" } else { "old" };
        let shown = (start..=end).any(|n| diff::in_one_hunk(files, &lines.path, lines.modified, n, n));
        let place = lines.place();
        return Err(if shown {
            format!("{place} isn't all inside one hunk of the diff; GitHub takes a comment only on lines of one hunk")
        } else {
            format!("{place} isn't in the diff ({which} side); GitHub takes comments only on lines the diff shows")
        });
    }
    let code = diff::lines_text(files, &lines.path, lines.modified, start, end);
    Ok(DraftComment::new(LineRef { code, ..lines }, body.to_string(), rec.info.head_sha.clone(), item))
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

/// What GitHub will say once your review (`review`) or plain comment (None) is in, shown
/// right away so the list and the notch move before the status check that follows confirms
/// it. A review answers the request for it, and someone else's PR you reviewed is followed
/// from then on; a plain comment only counts as your latest word on a PR you already reviewed.
pub fn spoke(rec: &mut PrRecord, review: Option<MyReview>, now: DateTime<Utc>) {
    if let Some(r) = review {
        // A comment-only review doesn't replace an approval or a request for changes.
        if r != MyReview::Commented || rec.info.my_review.is_none() {
            rec.info.my_review = Some(r);
        }
        rec.info.review_requested = false;
    }
    if rec.info.own.is_some() {
        return;
    }
    match &mut rec.info.reviewed {
        Some(reviewed) => reviewed.mine_at = Some(now),
        None if review.is_some() => {
            rec.info.reviewed = Some(ReviewedStatus { mine_at: Some(now), last_comment_at: None });
            rec.kept = true;
        }
        None => {}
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
            author_avatar: None,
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

    pub fn reviewed() -> PrRecord {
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
            ..Default::default()
        });
        rec
    }

    #[test]
    fn local_actions_change_the_record_and_tell_the_session() {
        let mut rec = reviewed();
        let act = PrAction::new(ActionKind::ResolveItem, String::new(), "w1".into());
        let id = act.id.clone();
        rec.actions.push(act);
        assert!(apply_local(&mut rec, &id, true, CommentTarget::default()));
        assert_eq!(rec.review.as_ref().unwrap().walkthrough[0].status, ItemStatus::Resolved);
        assert_eq!(rec.actions[0].status, ActionStatus::Applied);
        assert_eq!(rec.session_notes.len(), 1);
        // Applying twice does nothing.
        assert!(!apply_local(&mut rec, &id, true, CommentTarget::default()));
    }

    #[test]
    fn a_missing_item_fails_the_action() {
        let mut rec = reviewed();
        let act = PrAction::new(ActionKind::DismissItem, String::new(), "W9".into());
        let id = act.id.clone();
        rec.actions.push(act);
        apply_local(&mut rec, &id, false, CommentTarget::default());
        assert_eq!(rec.actions[0].status, ActionStatus::Failed);
        assert!(rec.session_notes.is_empty());
    }

    #[test]
    fn github_actions_are_not_applied_locally() {
        let mut rec = reviewed();
        let act = PrAction::new(ActionKind::Approve, String::new(), String::new());
        let id = act.id.clone();
        rec.actions.push(act);
        assert!(!apply_local(&mut rec, &id, true, CommentTarget::default()));
        finish_remote(&mut rec, &id, Ok(()));
        assert_eq!(rec.info.my_review, Some(MyReview::Approved));
        assert_eq!(rec.actions[0].status, ActionStatus::Applied);
    }

    /// Two hunks of src/a.rs: new lines 10-13 (11 and 12 added, old 11 removed), and 41.
    const PATCH: &str = "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -10,3 +10,4 @@\n fn a() {\n-    old();\n+    new();\n+    more();\n }\n@@ -40,1 +41,1 @@\n-x\n+y\n";

    fn line_comment(path: &str, start: usize, end: usize, modified: bool, body: &str) -> PrAction {
        let mut act = PrAction::new(ActionKind::LineComment, body.into(), String::new());
        act.lines = Some(LineRef { path: path.into(), start, end, modified, code: String::new() });
        act
    }

    /// Runs one line comment action from the session against [`PATCH`].
    fn apply_comment(rec: &mut PrRecord, act: PrAction, own_pr: bool) -> String {
        let files = diff::parse(PATCH);
        let id = act.id.clone();
        rec.actions.push(act);
        assert!(apply_local(rec, &id, false, CommentTarget { files: Some(&files), own_pr }));
        id
    }

    #[test]
    fn a_line_comment_from_the_session_goes_in_the_draft_like_one_you_wrote() {
        let mut rec = reviewed();
        assert!(!ActionKind::LineComment.is_remote(), "a draft comment applies at once");
        let act = line_comment("src/a.rs", 12, 11, true, "  Is `old()` still needed?\n");
        apply_comment(&mut rec, act, false);
        assert_eq!(rec.actions[0].status, ActionStatus::Applied);
        assert_eq!(rec.draft.comments.len(), 1);
        let c = &rec.draft.comments[0];
        // What the composer makes from lines 11-12 picked in Files.
        let lines = LineRef {
            path: "src/a.rs".into(),
            start: 11,
            end: 12,
            modified: true,
            code: "    new();\n    more();".into(),
        };
        assert_eq!(c.lines, lines);
        assert_eq!((c.body.as_str(), c.head_sha.as_str()), ("Is `old()` still needed?", rec.info.head_sha.as_str()));
        assert!(rec.kept);
        assert!(rec.session_notes.is_empty(), "the session asked for it, so it already knows");
        assert_eq!(rec.actions[0].describe(), "Line comment on src/a.rs:11-12: Is `old()` still needed?");

        // On a removed line, and with the path as the session might shorten it.
        apply_comment(&mut rec, line_comment("a.rs", 11, 11, false, "Why drop this?"), false);
        assert_eq!(rec.actions[1].status, ActionStatus::Applied, "{}", rec.actions[1].error);
        let c = &rec.draft.comments[1];
        assert_eq!((c.lines.path.as_str(), c.lines.modified, c.lines.code.as_str()), ("src/a.rs", false, "    old();"));
        assert_eq!(rec.actions[1].describe(), "Line comment on src/a.rs:11 (old version): Why drop this?");
        assert_eq!(c.item, None, "asked from the chat, so no item shows it");

        // Asked from a walkthrough item's Ask box: that item shows it.
        let mut act = line_comment("src/a.rs", 12, 12, true, "From W1");
        act.from_item = Some("w1".into());
        apply_comment(&mut rec, act, false);
        assert_eq!(rec.draft.comments[2].item.as_deref(), Some("w1"));
    }

    #[test]
    fn a_line_comment_github_would_refuse_fails_and_the_session_hears_why() {
        let cases: [(PrAction, &str); 6] = [
            (line_comment("src/a.rs", 20, 20, true, "x"), "isn't in the diff"),
            (line_comment("src/a.rs", 12, 41, true, "x"), "one hunk"),
            (line_comment("src/b.rs", 1, 1, true, "x"), "src/b.rs isn't changed in this PR"),
            (line_comment("src/a.rs", 12, 12, true, "  "), "no text"),
            (PrAction::new(ActionKind::LineComment, "x".into(), String::new()), "no file and line"),
            (line_comment("", 12, 12, true, "x"), "no file and line"),
        ];
        for (act, why) in cases {
            let mut rec = reviewed();
            apply_comment(&mut rec, act, false);
            let a = &rec.actions[0];
            assert_eq!(a.status, ActionStatus::Failed);
            assert!(a.error.contains(why), "{} should say {why}", a.error);
            assert!(rec.draft.comments.is_empty());
            assert_eq!(rec.session_notes.len(), 1);
            assert!(rec.session_notes[0].starts_with("Couldn't add your line comment"), "{}", rec.session_notes[0]);
            assert!(rec.session_notes[0].contains(&a.error));
        }

        // Your own PR has no review; a branch has no GitHub; without the diff nothing can be checked.
        let mut rec = reviewed();
        apply_comment(&mut rec, line_comment("src/a.rs", 12, 12, true, "x"), true);
        assert!(rec.actions[0].error.contains("own PR"), "{}", rec.actions[0].error);
        let mut rec = reviewed();
        rec.info.source = SourceKind::Git;
        apply_comment(&mut rec, line_comment("src/a.rs", 12, 12, true, "x"), false);
        assert!(rec.actions[0].error.contains("GitHub PR"), "{}", rec.actions[0].error);
        let mut rec = reviewed();
        let act = line_comment("src/a.rs", 12, 12, true, "x");
        let id = act.id.clone();
        rec.actions.push(act);
        apply_local(&mut rec, &id, false, CommentTarget::default());
        assert!(rec.actions[0].error.contains("diff isn't loaded"), "{}", rec.actions[0].error);
        assert!(rec.draft.comments.is_empty());
    }

    #[test]
    fn a_line_comment_without_a_place_goes_where_the_question_was_asked() {
        let asked = LineRef { path: "src/a.rs".into(), start: 11, end: 12, modified: true, code: "new();".into() };
        let mut act = PrAction::new(ActionKind::LineComment, "x".into(), String::new());
        default_anchor(&mut act, Some(&asked));
        assert_eq!(act.lines, Some(LineRef { code: String::new(), ..asked.clone() }));

        // Only line numbers given: the file asked about.
        let mut act = line_comment("", 13, 13, true, "x");
        default_anchor(&mut act, Some(&asked));
        assert_eq!(act.lines.as_ref().map(|l| (l.path.as_str(), l.start)), Some(("src/a.rs", 13)));

        // A place of its own, or a question from the chat, is left alone.
        let mut act = line_comment("src/b.rs", 3, 3, true, "x");
        default_anchor(&mut act, Some(&asked));
        assert_eq!(act.lines.as_ref().map(|l| l.path.as_str()), Some("src/b.rs"));
        let mut act = PrAction::new(ActionKind::LineComment, "x".into(), String::new());
        default_anchor(&mut act, None);
        assert_eq!(act.lines, None);
        let mut act = PrAction::new(ActionKind::Comment, "x".into(), String::new());
        default_anchor(&mut act, Some(&asked));
        assert_eq!(act.lines, None, "only line comments have a place");
    }

    #[test]
    fn a_review_shows_at_once_and_answers_the_request() {
        let now = Utc::now();
        let mut rec = PrRecord::new(PrInfo { review_requested: true, ..info(1) });
        assert!(!rec.is_quiet_reviewed());
        spoke(&mut rec, Some(MyReview::Approved), now);
        assert_eq!(rec.info.my_review, Some(MyReview::Approved));
        assert!(!rec.info.review_requested && rec.kept);
        assert_eq!(rec.info.reviewed.as_ref().and_then(|r| r.mine_at), Some(now));
        assert!(rec.is_quiet_reviewed(), "it leaves the PRs waiting for you, and the notch's count");

        // A comment-only review after it doesn't take the approval back.
        spoke(&mut rec, Some(MyReview::Commented), now);
        assert_eq!(rec.info.my_review, Some(MyReview::Approved));
    }

    #[test]
    fn a_plain_comment_only_counts_on_a_pr_you_reviewed() {
        let earlier = Utc::now() - chrono::Duration::hours(1);
        let now = Utc::now();
        let mut rec = PrRecord::new(PrInfo { review_requested: true, ..info(1) });
        spoke(&mut rec, None, now);
        assert!(rec.info.review_requested && rec.info.reviewed.is_none() && rec.info.my_review.is_none());

        let reviewed = Some(ReviewedStatus { mine_at: Some(earlier), last_comment_at: Some(earlier) });
        let mut rec = PrRecord::new(PrInfo { reviewed, ..info(2) });
        spoke(&mut rec, None, now);
        assert_eq!(rec.info.reviewed.unwrap().mine_at, Some(now));
    }

    #[test]
    fn your_own_pr_is_not_followed_as_one_you_reviewed() {
        let mut rec = PrRecord::new(PrInfo { own: Some(Default::default()), ..info(1) });
        spoke(&mut rec, Some(MyReview::Commented), Utc::now());
        assert!(rec.info.reviewed.is_none());
        assert_eq!(rec.info.my_review, Some(MyReview::Commented));
    }

    #[test]
    fn a_comment_can_go_on_a_whole_file_the_pr_changes() {
        let rec = reviewed();
        let files = diff::parse(PATCH);
        // The path may leave out leading folders.
        let c = new_comment(&rec, &LineRef::file("a.rs"), " Split this up? ", None, Some(&files)).unwrap();
        assert_eq!((c.lines.clone(), c.body.as_str()), (LineRef::file("src/a.rs"), "Split this up?"));
        let err = new_comment(&rec, &LineRef::file("src/b.rs"), "x", None, Some(&files)).unwrap_err();
        assert!(err.contains("isn't changed"), "{err}");
        let off = LineRef { path: "src/a.rs".into(), start: 30, end: 30, modified: true, code: String::new() };
        assert!(new_comment(&rec, &off, "x", None, Some(&files)).unwrap_err().contains("isn't in the diff"));
        assert!(new_comment(&rec, &LineRef::file("src/a.rs"), "x", None, None).is_err(), "no diff loaded");
    }
}
