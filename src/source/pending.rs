//! Your pending review on GitHub: the review GitHub keeps for you while you write it. Its
//! comments show on github.com as "Pending" and only you see them until it's submitted.
//! assist's draft review ([`ReviewDraft`]) lives there: this reads it, puts comments on it,
//! edits and deletes them, and submits it, all through `gh api graphql`. So a review can be
//! started in assist and finished on GitHub, or the other way around.

use super::*;
use crate::model::{GithubComment, LineRef, ReplyTo, ReviewDraft};
use serde_json::{Value, json};

/// What GitHub has of yours on a PR.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PendingState {
    /// The PR's node id, which a new review needs.
    pub pr_id: String,
    pub review: Option<PendingReview>,
    /// The PR's review threads, to reply in: thread node id by its first comment's number.
    pub threads: HashMap<String, String>,
}

/// Your pending review.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PendingReview {
    pub id: String,
    /// The number the REST API knows it by (`pull_request_review_id` on its comments).
    pub database_id: u64,
    pub body: String,
    /// The commit it was started on.
    pub commit: String,
    pub comments: Vec<PendingComment>,
}

/// A comment on your pending review, as GitHub has it.
#[derive(Clone, Debug, PartialEq)]
pub struct PendingComment {
    pub id: String,
    pub body: String,
    /// Where it is; for a reply, the place of its thread.
    pub lines: LineRef,
    pub reply_to: Option<ReplyTo>,
}

/// Your pending review, the PR's threads (to reply in), and the PR's id. Comments past the
/// first 100 threads, or 100 comments in a thread, aren't read.
const PENDING_QUERY: &str = "query($owner: String!, $name: String!, $n: Int!) { repository(owner: $owner, name: $name) { \
     pullRequest(number: $n) { id \
     reviews(states: PENDING, first: 10) { nodes { id databaseId viewerDidAuthor body commit { oid } } } \
     reviewThreads(first: 100) { nodes { id path line startLine originalLine originalStartLine diffSide subjectType \
     comments(first: 100) { nodes { id databaseId body author { login } pullRequestReview { id } } } } } } } }";

/// Reads your pending review on the PR from GitHub.
pub fn fetch(pr: &PrInfo) -> Result<PendingState> {
    let n = gh_number(pr)?;
    if cfg!(test) {
        bail!("tests don't talk to GitHub");
    }
    let n = format!("n={n}");
    let q = format!("query={PENDING_QUERY}");
    let args = ["api", "graphql", "-F", "owner={owner}", "-F", "name={repo}", "-F", &n, "-f", &q];
    let answer: Value = serde_json::from_str(&run("gh", &args, &pr.repo_path)?)?;
    parse_state(&answer)
}

fn gh_number(pr: &PrInfo) -> Result<u64> {
    match pr.number {
        Some(n) if pr.source == SourceKind::Gh => Ok(n),
        _ => bail!("this PR comes from a branch, not GitHub, so there is no review to write"),
    }
}

/// Reads [`PENDING_QUERY`]'s answer.
fn parse_state(answer: &Value) -> Result<PendingState> {
    let pr = answer.pointer("/data/repository/pullRequest").filter(|p| p.is_object());
    let pr = pr.ok_or_else(|| anyhow!("GitHub's answer has no pull request"))?;
    let s = |v: &Value, k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string();
    let mut state = PendingState { pr_id: s(pr, "id"), ..Default::default() };
    let nodes = |v: &Value, path: &str| v.pointer(path).and_then(|n| n.as_array()).cloned().unwrap_or_default();
    state.review =
        nodes(pr, "/reviews/nodes").into_iter().find(|r| r["viewerDidAuthor"] == true).map(|r| PendingReview {
            id: s(&r, "id"),
            database_id: r["databaseId"].as_u64().unwrap_or(0),
            body: s(&r, "body"),
            commit: r.pointer("/commit/oid").and_then(|x| x.as_str()).unwrap_or_default().to_string(),
            comments: Vec::new(),
        });
    let review_id = state.review.as_ref().map(|r| r.id.clone());
    for t in nodes(pr, "/reviewThreads/nodes") {
        let comments = nodes(&t, "/comments/nodes");
        let Some(root) = comments.first() else { continue };
        let root_id = root["databaseId"].as_u64().map(|n| n.to_string()).unwrap_or_default();
        if !root_id.is_empty() {
            state.threads.insert(root_id.clone(), s(&t, "id"));
        }
        let Some(review_id) = &review_id else { continue };
        let n = |k: &str| t[k].as_u64().map(|n| n as usize);
        let lines = if s(&t, "subjectType") == "FILE" {
            LineRef::file(s(&t, "path"))
        } else {
            let end = n("line").or(n("originalLine")).unwrap_or(0);
            let start = n("startLine").or(n("originalStartLine")).unwrap_or(end).min(end);
            LineRef { path: s(&t, "path"), start, end, modified: s(&t, "diffSide") != "LEFT", code: String::new() }
        };
        let root_author = root.pointer("/author/login").and_then(|x| x.as_str()).unwrap_or_default().to_string();
        for (i, c) in comments.iter().enumerate() {
            if c.pointer("/pullRequestReview/id").and_then(|x| x.as_str()) != Some(review_id.as_str()) {
                continue;
            }
            let reply_to = (i > 0).then(|| ReplyTo { comment: root_id.clone(), author: root_author.clone() });
            let comment = PendingComment { id: s(c, "id"), body: s(c, "body"), lines: lines.clone(), reply_to };
            state.review.as_mut().expect("there is a review").comments.push(comment);
        }
    }
    Ok(state)
}

/// Brings the draft in line with what GitHub has (`state`, read just now): comments that
/// left your pending review (submitted, or deleted on github.com) leave the draft, and
/// comments written there join it. A comment edited on github.com takes GitHub's text
/// unless it was edited in assist too. Comments not on GitHub yet stay. Returns whether
/// anything changed.
pub fn reconcile(draft: &mut ReviewDraft, state: &PendingState, head_sha: &str) -> bool {
    let before = draft.clone();
    let Some(review) = &state.review else {
        draft.comments.retain(|c| c.github.is_none());
        draft.github_review = None;
        draft.to_delete.clear();
        return *draft != before;
    };
    let on_github: HashMap<&str, &PendingComment> = review.comments.iter().map(|c| (c.id.as_str(), c)).collect();
    draft.comments.retain(|c| c.github.as_ref().is_none_or(|g| on_github.contains_key(g.id.as_str())));
    draft.to_delete.retain(|id| on_github.contains_key(id.as_str()));
    for c in draft.comments.iter_mut() {
        let Some(g) = c.github.as_mut() else { continue };
        let theirs = &on_github[g.id.as_str()].body;
        if &g.body != theirs {
            if c.body == g.body {
                c.body = theirs.clone();
            }
            g.body = theirs.clone();
        }
    }
    let known: HashSet<String> = draft
        .comments
        .iter()
        .filter_map(|c| c.github.as_ref().map(|g| g.id.clone()))
        .chain(draft.to_delete.iter().cloned())
        .collect();
    let commit = if review.commit.is_empty() { head_sha } else { review.commit.as_str() };
    for c in review.comments.iter().filter(|c| !known.contains(&c.id)) {
        let mut d = DraftComment::new(c.lines.clone(), c.body.clone(), commit.to_string(), None);
        d.reply_to = c.reply_to.clone();
        d.github = Some(GithubComment { id: c.id.clone(), body: c.body.clone() });
        draft.comments.push(d);
    }
    if draft.body.trim().is_empty() && !review.body.trim().is_empty() {
        draft.body = review.body.clone();
    }
    draft.github_review = Some(review.id.clone());
    *draft != before
}

/// What one push did, to record in the draft (see [`record`]).
#[derive(Debug, Default)]
pub struct Pushed {
    /// What GitHub had before the push.
    pub state: PendingState,
    /// The pending review the comments went on: the one there was, or a new one.
    pub review_id: Option<String>,
    /// New and edited comments, by draft id: how GitHub has them now, or why it refused.
    pub comments: Vec<(String, Result<GithubComment, String>)>,
    /// Deleted comments by node id, and whether that worked.
    pub deleted: Vec<(String, Result<(), String>)>,
}

impl Pushed {
    /// Why some comments didn't go on GitHub, if any didn't.
    pub fn failures(&self) -> Option<String> {
        let failed: Vec<&str> =
            self.comments.iter().filter_map(|(_, r)| r.as_ref().err()).map(|e| e.as_str()).collect();
        match failed.as_slice() {
            [] => None,
            [one] => Some(format!("A comment didn't go on GitHub: {one}")),
            [first, ..] => Some(format!("{} comments didn't go on GitHub, the first because: {first}", failed.len())),
        }
    }
}

/// Puts the draft's news on your pending review: new comments (starting the review on
/// `commit` if there's none), edits and deletions. Reads GitHub first, so an edit to a
/// comment that's no longer pending is skipped (see [`reconcile`]).
pub fn push(pr: &PrInfo, commit: &str, draft: &ReviewDraft) -> Result<Pushed> {
    let state = fetch(pr)?;
    let mut out = Pushed { review_id: state.review.as_ref().map(|r| r.id.clone()), ..Default::default() };
    let pending: HashSet<&str> = state.review.iter().flat_map(|r| &r.comments).map(|c| c.id.as_str()).collect();
    for id in &draft.to_delete {
        let res = if pending.contains(id.as_str()) { delete_comment(pr, id) } else { Ok(()) };
        out.deleted.push((id.clone(), res.map_err(|e| format!("{e:#}"))));
    }
    for c in draft.comments.iter().filter(|c| c.needs_push()) {
        let res = match &c.github {
            Some(g) if pending.contains(g.id.as_str()) => update_comment(pr, &g.id, &c.body),
            // No longer pending: reconcile drops it.
            Some(_) => continue,
            None => match ensure_review(pr, &state, commit, &mut out.review_id) {
                Ok(review) => add_comment(pr, &review, &state, c),
                Err(e) => Err(e),
            },
        };
        out.comments.push((c.id.clone(), res.map_err(|e| format!("{e:#}"))));
    }
    out.state = state;
    Ok(out)
}

/// Records what a push did in the draft, after [`reconcile`] with its `state`. A comment
/// removed while it went up is deleted on the next push.
pub fn record(draft: &mut ReviewDraft, pushed: &Pushed) {
    if pushed.review_id.is_some() {
        draft.github_review = pushed.review_id.clone();
    }
    for (id, res) in &pushed.deleted {
        if res.is_ok() {
            draft.to_delete.retain(|d| d != id);
        }
    }
    for (id, res) in &pushed.comments {
        match (draft.comments.iter_mut().find(|c| &c.id == id), res) {
            (Some(c), Ok(g)) => {
                c.github = Some(g.clone());
                c.error.clear();
            }
            (Some(c), Err(e)) => c.error = e.clone(),
            (None, Ok(g)) => draft.to_delete.push(g.id.clone()),
            (None, Err(_)) => {}
        }
    }
}

/// Pushes the draft, then submits your pending review as `event` with the draft's body.
/// Nothing is submitted if a comment didn't go on GitHub. The push's result comes back
/// either way, to record.
pub fn submit(pr: &PrInfo, commit: &str, draft: &ReviewDraft, event: ReviewEvent) -> (Option<Pushed>, Result<()>) {
    let mut pushed = match push(pr, commit, draft) {
        Ok(p) => p,
        Err(e) => return (None, Err(e)),
    };
    if let Some(why) = pushed.failures() {
        return (Some(pushed), Err(anyhow!("{why}. Nothing was submitted.")));
    }
    let state = pushed.state.clone();
    let res = ensure_review(pr, &state, commit, &mut pushed.review_id).and_then(|review| {
        let input = json!({ "pullRequestReviewId": review, "event": event.api(), "body": draft.body.trim() });
        graphql(&pr.repo_path, SUBMIT, json!({ "input": input })).map(|_| ())
    });
    (Some(pushed), res.context("GitHub didn't take the review"))
}

/// Posts one new comment right away, as a review of its own that only comments: for your
/// own PR, which has no review in assist. Refused when you have a pending review on it,
/// since GitHub keeps one per person and this would submit it.
pub fn post_now(pr: &PrInfo, commit: &str, c: &DraftComment) -> Result<()> {
    let state = fetch(pr)?;
    if state.review.is_some() {
        bail!("you have a pending review on this PR on GitHub; finish or discard it there first");
    }
    let mut review_id = None;
    let review = ensure_review(pr, &state, commit, &mut review_id)?;
    add_comment(pr, &review, &state, c)?;
    let input = json!({ "pullRequestReviewId": review, "event": ReviewEvent::Comment.api() });
    graphql(&pr.repo_path, SUBMIT, json!({ "input": input }))?;
    Ok(())
}

const ADD_REVIEW: &str = "mutation($input: AddPullRequestReviewInput!) { \
     addPullRequestReview(input: $input) { pullRequestReview { id } } }";
const ADD_THREAD: &str = "mutation($input: AddPullRequestReviewThreadInput!) { \
     addPullRequestReviewThread(input: $input) { thread { comments(first: 1) { nodes { id body } } } } }";
const ADD_REPLY: &str = "mutation($input: AddPullRequestReviewThreadReplyInput!) { \
     addPullRequestReviewThreadReply(input: $input) { comment { id body } } }";
const UPDATE: &str = "mutation($input: UpdatePullRequestReviewCommentInput!) { \
     updatePullRequestReviewComment(input: $input) { pullRequestReviewComment { id body } } }";
const DELETE: &str = "mutation($input: DeletePullRequestReviewCommentInput!) { \
     deletePullRequestReviewComment(input: $input) { pullRequestReviewComment { id } } }";
const SUBMIT: &str = "mutation($input: SubmitPullRequestReviewInput!) { \
     submitPullRequestReview(input: $input) { pullRequestReview { id state } } }";

/// Your pending review's id: the one in `review`, else a new one started on `commit`,
/// which `review` then keeps.
fn ensure_review(pr: &PrInfo, state: &PendingState, commit: &str, review: &mut Option<String>) -> Result<String> {
    if let Some(id) = review {
        return Ok(id.clone());
    }
    let answer = graphql(&pr.repo_path, ADD_REVIEW, json!({ "input": review_input(&state.pr_id, commit) }))?;
    let id = answer.pointer("/data/addPullRequestReview/pullRequestReview/id").and_then(|x| x.as_str());
    let id = id.ok_or_else(|| anyhow!("GitHub didn't start a review"))?.to_string();
    *review = Some(id.clone());
    Ok(id)
}

/// A pending review: no event, so GitHub keeps it open.
fn review_input(pr_id: &str, commit: &str) -> Value {
    let mut input = json!({ "pullRequestId": pr_id });
    if !commit.is_empty() {
        input["commitOID"] = commit.into();
    }
    input
}

/// The input of the mutation that puts `c` on the pending review `review`: a reply in its
/// thread, a comment on the whole file, or one on lines (a range starts on `startLine`).
fn comment_input(review: &str, state: &PendingState, c: &DraftComment) -> Result<(&'static str, Value)> {
    if let Some(r) = &c.reply_to {
        let thread = state.threads.get(&r.comment).ok_or_else(|| anyhow!("the thread isn't on GitHub anymore"))?;
        let input =
            json!({ "pullRequestReviewId": review, "pullRequestReviewThreadId": thread, "body": c.body.trim() });
        return Ok((ADD_REPLY, input));
    }
    let mut input = json!({ "pullRequestReviewId": review, "path": c.lines.path, "body": c.body.trim() });
    if c.lines.is_file() {
        input["subjectType"] = "FILE".into();
        return Ok((ADD_THREAD, input));
    }
    let side = if c.lines.modified { "RIGHT" } else { "LEFT" };
    input["subjectType"] = "LINE".into();
    input["line"] = c.lines.end.into();
    input["side"] = side.into();
    if c.lines.start != c.lines.end {
        input["startLine"] = c.lines.start.into();
        input["startSide"] = side.into();
    }
    Ok((ADD_THREAD, input))
}

fn add_comment(pr: &PrInfo, review: &str, state: &PendingState, c: &DraftComment) -> Result<GithubComment> {
    let (mutation, input) = comment_input(review, state, c)?;
    let answer = graphql(&pr.repo_path, mutation, json!({ "input": input }))?;
    let made = answer
        .pointer("/data/addPullRequestReviewThread/thread/comments/nodes/0")
        .or_else(|| answer.pointer("/data/addPullRequestReviewThreadReply/comment"));
    // GitHub answers a thread it can't place on the diff with no thread at all.
    made.and_then(github_comment).ok_or_else(|| anyhow!("GitHub didn't take the comment on {}", c.lines.place()))
}

fn github_comment(v: &Value) -> Option<GithubComment> {
    let id = v.get("id")?.as_str()?.to_string();
    Some(GithubComment { id, body: v.get("body").and_then(|b| b.as_str()).unwrap_or_default().to_string() })
}

fn update_comment(pr: &PrInfo, id: &str, body: &str) -> Result<GithubComment> {
    let input = json!({ "pullRequestReviewCommentId": id, "body": body.trim() });
    let answer = graphql(&pr.repo_path, UPDATE, json!({ "input": input }))?;
    answer
        .pointer("/data/updatePullRequestReviewComment/pullRequestReviewComment")
        .and_then(github_comment)
        .ok_or_else(|| anyhow!("GitHub didn't take the edit"))
}

fn delete_comment(pr: &PrInfo, id: &str) -> Result<()> {
    graphql(&pr.repo_path, DELETE, json!({ "input": { "id": id } }))?;
    Ok(())
}

/// Runs a GraphQL request through `gh api graphql`, in the PR's repo. GitHub's own words
/// on what went wrong become the error.
fn graphql(repo: &Path, query: &str, variables: Value) -> Result<Value> {
    if cfg!(test) {
        bail!("tests don't talk to GitHub");
    }
    let payload = serde_json::to_vec(&json!({ "query": query, "variables": variables }))?;
    let mut c = Command::new("gh");
    c.args(["api", "graphql", "--input", "-"]).current_dir(repo);
    let out = process::output(c, Some(&payload), COMMAND_TIMEOUT).context("running gh")?;
    let answer: Option<Value> = serde_json::from_slice(&out.stdout).ok();
    if let Some(why) = answer.as_ref().and_then(graphql_errors) {
        bail!("{why}");
    }
    if !out.status.success() {
        bail!("gh api graphql failed: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    answer.ok_or_else(|| anyhow!("GitHub's answer wasn't JSON"))
}

/// The messages of a GraphQL answer's errors, if it has any.
fn graphql_errors(answer: &Value) -> Option<String> {
    let errors = answer.get("errors")?.as_array()?;
    let messages: Vec<&str> = errors.iter().filter_map(|e| e.get("message")?.as_str()).collect();
    (!messages.is_empty()).then(|| messages.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pending review as GitHub's answer has it: a new thread on lines 3-5 (old side), a
    /// comment on a whole file, and a reply in someone else's thread. Another reviewer's
    /// pending review isn't yours.
    const ANSWER: &str = r#"{"data": {"repository": {"pullRequest": {
        "id": "PR_1",
        "reviews": {"nodes": [
            {"id": "PRR_theirs", "databaseId": 7, "viewerDidAuthor": false, "body": "", "commit": {"oid": "c0"}},
            {"id": "PRR_mine", "databaseId": 8, "viewerDidAuthor": true, "body": "Started on GitHub", "commit": {"oid": "c1"}}
        ]},
        "reviewThreads": {"nodes": [
            {"id": "PRRT_a", "path": "src/a.rs", "line": 5, "startLine": 3, "originalLine": 5, "originalStartLine": 3,
             "diffSide": "LEFT", "subjectType": "LINE",
             "comments": {"nodes": [{"id": "PRRC_a", "databaseId": 100, "body": "Why remove this?",
                 "author": {"login": "me"}, "pullRequestReview": {"id": "PRR_mine"}}]}},
            {"id": "PRRT_f", "path": "README.md", "line": null, "startLine": null, "originalLine": null,
             "originalStartLine": null, "diffSide": "RIGHT", "subjectType": "FILE",
             "comments": {"nodes": [{"id": "PRRC_f", "databaseId": 101, "body": "Docs?",
                 "author": {"login": "me"}, "pullRequestReview": {"id": "PRR_mine"}}]}},
            {"id": "PRRT_ann", "path": "src/b.rs", "line": 9, "startLine": 9, "originalLine": 9, "originalStartLine": null,
             "diffSide": "RIGHT", "subjectType": "LINE",
             "comments": {"nodes": [
                 {"id": "PRRC_ann", "databaseId": 42, "body": "Typo", "author": {"login": "ann"}, "pullRequestReview": {"id": "PRR_old"}},
                 {"id": "PRRC_r", "databaseId": 102, "body": "Fixed", "author": {"login": "me"}, "pullRequestReview": {"id": "PRR_mine"}}
             ]}}
        ]}
    }}}}"#;

    fn state() -> PendingState {
        parse_state(&serde_json::from_str(ANSWER).unwrap()).unwrap()
    }

    #[test]
    fn reads_your_pending_review_and_where_its_comments_are() {
        let s = state();
        assert_eq!(s.pr_id, "PR_1");
        let r = s.review.as_ref().expect("yours, not theirs");
        assert_eq!(
            (r.id.as_str(), r.database_id, r.body.as_str(), r.commit.as_str()),
            ("PRR_mine", 8, "Started on GitHub", "c1")
        );
        let places: Vec<String> = r.comments.iter().map(|c| c.lines.place()).collect();
        assert_eq!(places, ["src/a.rs:3-5 (old version)", "README.md", "src/b.rs:9"]);
        assert!(r.comments[1].lines.is_file());
        assert_eq!(r.comments[0].reply_to, None);
        assert_eq!(r.comments[2].reply_to, Some(ReplyTo { comment: "42".into(), author: "ann".into() }));
        assert_eq!(s.threads.get("42").map(String::as_str), Some("PRRT_ann"));
        assert_eq!(s.threads.len(), 3);

        let none = r#"{"data": {"repository": {"pullRequest": {"id": "PR_1", "reviews": {"nodes": []}, "reviewThreads": {"nodes": []}}}}}"#;
        assert_eq!(parse_state(&serde_json::from_str(none).unwrap()).unwrap().review, None);
        let missing =
            r#"{"data": {"repository": {"pullRequest": null}}, "errors": [{"message": "Could not resolve"}]}"#;
        assert!(parse_state(&serde_json::from_str(missing).unwrap()).is_err());
        assert_eq!(graphql_errors(&serde_json::from_str(missing).unwrap()).as_deref(), Some("Could not resolve"));
    }

    fn local(body: &str, lines: LineRef) -> DraftComment {
        DraftComment::new(lines, body.into(), "head".into(), None)
    }

    fn line(path: &str, start: usize, end: usize, modified: bool) -> LineRef {
        LineRef { path: path.into(), start, end, modified, code: String::new() }
    }

    #[test]
    fn comments_go_on_the_pending_review_as_github_expects() {
        let s = state();
        let (m, v) = comment_input("PRR_mine", &s, &local(" Nit ", line("src/a.rs", 7, 7, true))).unwrap();
        assert_eq!(m, ADD_THREAD);
        assert_eq!(
            v,
            json!({"pullRequestReviewId": "PRR_mine", "path": "src/a.rs", "body": "Nit", "subjectType": "LINE",
                   "line": 7, "side": "RIGHT"})
        );
        let (_, v) = comment_input("PRR_mine", &s, &local("Gone?", line("src/a.rs", 3, 5, false))).unwrap();
        assert_eq!((v["line"].clone(), v["startLine"].clone()), (json!(5), json!(3)));
        assert_eq!((v["side"].clone(), v["startSide"].clone()), (json!("LEFT"), json!("LEFT")));

        let (_, v) = comment_input("PRR_mine", &s, &local("Docs?", LineRef::file("README.md"))).unwrap();
        assert_eq!(
            v,
            json!({"pullRequestReviewId": "PRR_mine", "path": "README.md", "body": "Docs?", "subjectType": "FILE"})
        );

        let mut reply = local("Fixed", line("src/b.rs", 9, 9, true));
        reply.reply_to = Some(ReplyTo { comment: "42".into(), author: "ann".into() });
        let (m, v) = comment_input("PRR_mine", &s, &reply).unwrap();
        assert_eq!(m, ADD_REPLY);
        assert_eq!(
            v,
            json!({"pullRequestReviewId": "PRR_mine", "pullRequestReviewThreadId": "PRRT_ann", "body": "Fixed"})
        );
        reply.reply_to = Some(ReplyTo { comment: "999".into(), author: String::new() });
        assert!(comment_input("PRR_mine", &s, &reply).is_err(), "a thread GitHub doesn't have");

        assert_eq!(review_input("PR_1", "abc"), json!({"pullRequestId": "PR_1", "commitOID": "abc"}));
        assert!(review_input("PR_1", "").get("commitOID").is_none());
    }

    #[test]
    fn the_draft_follows_your_pending_review_on_github() {
        let s = state();
        let mut draft = ReviewDraft::default();
        // An old local-only comment stays, to be pushed.
        draft.comments.push(local("Local only", line("src/c.rs", 1, 1, true)));
        assert!(reconcile(&mut draft, &s, "head"));
        assert_eq!(draft.github_review.as_deref(), Some("PRR_mine"));
        assert_eq!(draft.body, "Started on GitHub", "an empty final comment takes the review's");
        let bodies: Vec<&str> = draft.comments.iter().map(|c| c.body.as_str()).collect();
        assert_eq!(bodies, ["Local only", "Why remove this?", "Docs?", "Fixed"]);
        assert!(draft.comments[1..].iter().all(|c| !c.needs_push() && c.head_sha == "c1"));
        assert!(draft.comments[0].needs_push());
        assert!(!reconcile(&mut draft, &s, "head"), "nothing new the second time");

        // Edited on github.com: the new text comes in, unless it was edited here too.
        let mut edited = s.clone();
        edited.review.as_mut().unwrap().comments[0].body = "Why remove this line?".into();
        edited.review.as_mut().unwrap().comments[1].body = "Docs, please.".into();
        draft.comments[2].body = "Docs here too?".into();
        reconcile(&mut draft, &edited, "head");
        assert_eq!(draft.comments[1].body, "Why remove this line?");
        assert!(!draft.comments[1].needs_push());
        assert_eq!(draft.comments[2].body, "Docs here too?", "your edit wins");
        assert!(draft.comments[2].needs_push());

        // Removed in assist: not brought back while its deletion waits.
        let gone = draft.comments[3].id.clone();
        draft.remove(&gone);
        assert_eq!(draft.to_delete, ["PRRC_r"]);
        reconcile(&mut draft, &edited, "head");
        assert!(draft.comments.iter().all(|c| c.id != gone));

        // Submitted (or discarded) on GitHub: what was there leaves; what wasn't stays.
        let submitted = PendingState { review: None, ..s.clone() };
        reconcile(&mut draft, &submitted, "head");
        assert_eq!(draft.comments.len(), 1);
        assert_eq!(draft.comments[0].body, "Local only");
        assert_eq!((draft.github_review.clone(), draft.to_delete.len()), (None, 0));
    }

    #[test]
    fn a_push_is_recorded_in_the_draft() {
        let mut draft = ReviewDraft::default();
        let (ok, bad, removed) = (
            local("Goes up", line("src/a.rs", 2, 2, true)),
            local("Off the diff", line("src/a.rs", 900, 900, true)),
            local("Removed meanwhile", line("src/a.rs", 3, 3, true)),
        );
        draft.comments = vec![ok.clone(), bad.clone()];
        draft.to_delete = vec!["PRRC_old".into()];
        let pushed = Pushed {
            review_id: Some("PRR_new".into()),
            comments: vec![
                (ok.id.clone(), Ok(GithubComment { id: "PRRC_1".into(), body: "Goes up".into() })),
                (bad.id.clone(), Err("Line could not be resolved".into())),
                (removed.id.clone(), Ok(GithubComment { id: "PRRC_3".into(), body: "Removed meanwhile".into() })),
            ],
            deleted: vec![("PRRC_old".into(), Ok(()))],
            ..Default::default()
        };
        assert!(pushed.failures().unwrap().contains("Line could not be resolved"));
        record(&mut draft, &pushed);
        assert_eq!(draft.github_review.as_deref(), Some("PRR_new"));
        assert!(!draft.comments[0].needs_push() && draft.comments[0].error.is_empty());
        assert_eq!(draft.comments[1].error, "Line could not be resolved");
        assert!(draft.comments[1].needs_push(), "tried again next time");
        assert_eq!(draft.to_delete, ["PRRC_3"], "the old one is gone; the one removed meanwhile goes next");
    }
}
