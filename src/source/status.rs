//! The quick check of where the PRs in the list stand: reviews, CI, new commits and new
//! comments. One GraphQL query asks about many PRs of a repo at once, so checking every PR
//! costs about one point of GitHub's hourly budget per repo. Finding new PRs and review
//! requests stays with the slower poll (`list`).

use super::*;

/// GitHub's GraphQL budget for a user token, in points per hour. Every `gh` call the user
/// makes, in assist or elsewhere, spends from the same budget.
pub const POINTS_PER_HOUR: u64 = 5_000;
/// The share of that budget status checks may use, in percent. The rest is left for
/// assist's other calls and the user's own gh use.
pub const BUDGET_PERCENT: u64 = 25;
/// Never check more often than this, however few PRs there are.
pub const MIN_SECONDS: u64 = 15;
/// How often status is checked unless the settings say otherwise.
pub const DEFAULT_SECONDS: u64 = 30;
/// PRs asked about in one query. GitHub caps a query's size; 50 stays well inside it.
const PRS_PER_QUERY: usize = 50;

/// A PR to check, and whether it's yours: yours also bring CI and whether GitHub would
/// merge them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Watched {
    pub number: u64,
    pub own: bool,
}

impl Watched {
    /// The lists (GraphQL connections) the query asks for on this PR. GitHub charges by them.
    fn connections(self) -> u64 {
        // Latest reviews, review requests, comments and reviews; yours add the last commit,
        // its checks, and the review threads.
        if self.own { 7 } else { 4 }
    }
}

/// What one check costs, in points: GitHub charges each query a point per hundred lists it
/// asks for, rounded, and at least one. This rounds up, so it never guesses low.
pub fn cycle_cost(repos: &[Vec<Watched>]) -> u64 {
    repos
        .iter()
        .flat_map(|prs| prs.chunks(PRS_PER_QUERY))
        .map(|chunk| chunk.iter().map(|w| w.connections()).sum::<u64>().div_ceil(100).max(1))
        .sum()
}

/// The shortest interval, in seconds, at which checks costing `cost` points each stay within
/// [`BUDGET_PERCENT`] of the hourly budget. Never below [`MIN_SECONDS`].
pub fn min_seconds(cost: u64) -> u64 {
    let budget = POINTS_PER_HOUR * BUDGET_PERCENT / 100;
    (3600 * cost).div_ceil(budget).max(MIN_SECONDS)
}

/// The intervals, in seconds, the settings' − and + step through.
const STEPS: [u64; 10] = [15, 20, 30, 45, 60, 90, 120, 180, 300, 600];

/// The interval one step down (`up` false) or up from `current`, never below `floor`. None
/// when there's no step that way.
pub fn step(current: u64, floor: u64, up: bool) -> Option<u64> {
    if up {
        STEPS.into_iter().find(|&s| s > current.max(floor))
    } else {
        STEPS.into_iter().rev().find(|&s| s < current).map(|s| s.max(floor)).filter(|&s| s < current)
    }
}

/// An interval as the settings show it: "30 s", "2 min", "1 min 30 s".
pub fn describe(seconds: u64) -> String {
    match (seconds / 60, seconds % 60) {
        (0, s) => format!("{s} s"),
        (m, 0) => format!("{m} min"),
        (m, s) => format!("{m} min {s} s"),
    }
}

/// Whether the PR is still open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrState {
    Open,
    Merged,
    Closed,
}

/// Where one PR stands, as a status check finds it.
#[derive(Clone, Debug, PartialEq)]
pub struct PrStatus {
    pub number: u64,
    pub state: PrState,
    pub title: String,
    /// The author's avatar (see [`crate::avatars`]).
    pub author_avatar: Option<String>,
    pub head_sha: String,
    pub is_draft: bool,
    pub review_decision: Option<String>,
    pub my_review: Option<MyReview>,
    /// GitHub asks you directly (not through a team) to review it.
    pub review_requested: bool,
    /// Only for PRs asked about as yours.
    pub own: Option<OwnStatus>,
    /// Someone else's PR that you have reviewed.
    pub reviewed: Option<ReviewedStatus>,
    /// The description, only when asked for ([`one`]): the routine check leaves it to the poll.
    pub body: Option<String>,
}

/// Checks the PRs of one repo, a query per [`PRS_PER_QUERY`] of them.
pub fn statuses(repo: &Path, prs: &[Watched]) -> Result<Vec<PrStatus>> {
    ask(repo, prs, false)
}

/// Checks one PR, with its description too: what refreshing a PR asks. None when GitHub
/// doesn't know the PR.
pub fn one(repo: &Path, pr: Watched) -> Result<Option<PrStatus>> {
    Ok(ask(repo, &[pr], true)?.pop())
}

fn ask(repo: &Path, prs: &[Watched], body: bool) -> Result<Vec<PrStatus>> {
    let me = viewer();
    let mut out = Vec::new();
    for chunk in prs.chunks(PRS_PER_QUERY) {
        let query = query(chunk, body);
        let args = ["api", "graphql", "-F", "owner={owner}", "-F", "name={repo}", "-f", &format!("query={query}")];
        let answer: serde_json::Value = serde_json::from_str(&run("gh", &args, repo)?)?;
        let found = answer.pointer("/data/repository").ok_or_else(|| anyhow!("GitHub's answer has no repository"))?;
        for w in chunk {
            match found.get(format!("pr{}", w.number)) {
                Some(pr) if !pr.is_null() => out.push(parse(pr, w.own, me.as_deref())?),
                _ => log::debug!("GitHub didn't say how #{} stands", w.number),
            }
        }
    }
    Ok(out)
}

/// The query for one chunk: each PR under the alias `pr<number>`, with its description
/// when `body`.
fn query(chunk: &[Watched], body: bool) -> String {
    let body = if body { "body " } else { "" };
    let one = |w: &Watched| {
        let n = w.number;
        let own = if w.own {
            format!(
                "mergeStateStatus reviewThreads(first: 100) {{ nodes {{ isResolved }} }} \
                 commits(last: 1) {{ nodes {{ commit {{ statusCheckRollup {{ contexts(first: 100) {{ nodes {{ \
                 {} }} }} }} }} }} }}",
                check_fields(n)
            )
        } else {
            String::new()
        };
        format!(
            "pr{n}: pullRequest(number: {n}) {{ number state title {body}url isDraft headRefName baseRefName headRefOid \
             reviewDecision author {{ login avatarUrl(size: 64) }} latestReviews(first: 50) {{ nodes {{ author {{ login }} state }} }} \
             reviewRequests(first: 50) {{ nodes {{ requestedReviewer {{ ... on User {{ login }} }} }} }} \
             comments(last: 30) {{ nodes {{ author {{ login }} createdAt }} }} \
             reviews(last: 30) {{ nodes {{ author {{ login }} body state submittedAt }} }} {own} }}"
        )
    };
    let prs: Vec<String> = chunk.iter().map(one).collect();
    format!(
        "query($owner: String!, $name: String!) {{ repository(owner: $owner, name: $name) {{ {} }} }}",
        prs.join(" ")
    )
}

/// One PR of the answer. It's put in the shape `gh pr list --json` gives, so it's read the
/// same way as a poll's PRs.
fn parse(pr: &serde_json::Value, own: bool, me: Option<&str>) -> Result<PrStatus> {
    let mut flat = pr.clone();
    for list in ["latestReviews", "reviewRequests", "comments", "reviews"] {
        let nodes = pr.pointer(&format!("/{list}/nodes")).cloned().unwrap_or_else(|| serde_json::json!([]));
        flat[list] = nodes;
    }
    let checks = pr.pointer("/commits/nodes/0/commit/statusCheckRollup/contexts/nodes").cloned();
    flat["statusCheckRollup"] = checks.unwrap_or_else(|| serde_json::json!([]));
    let p: GhPr = serde_json::from_value(flat)?;
    let state = match pr["state"].as_str() {
        Some("MERGED") => PrState::Merged,
        Some("CLOSED") => PrState::Closed,
        _ => PrState::Open,
    };
    let requested = |r: &serde_json::Value| {
        r.pointer("/requestedReviewer/login")
            .and_then(|l| l.as_str())
            .is_some_and(|l| me.is_some_and(|me| l.eq_ignore_ascii_case(me)))
    };
    let own = own.then(|| {
        let mut o = own_status(&p);
        if o.merge_block == Some(MergeBlock::Blocked) {
            o.block_reasons = block_reasons(p.review_decision.as_deref(), pr);
        }
        o
    });
    let my_review = my_review(&p.latest_reviews, me);
    // Like the poll: a PR you reviewed is followed as such unless it's yours.
    let reviewed = me.filter(|_| own.is_none() && my_review.is_some()).map(|me| reviewed_status(&p, me));
    Ok(PrStatus {
        number: p.number,
        state,
        review_requested: p.review_requests.iter().any(requested),
        author_avatar: p.author.as_ref().and_then(GhAuthor::avatar),
        title: p.title,
        head_sha: p.head_ref_oid,
        is_draft: p.is_draft,
        review_decision: p.review_decision.filter(|s| !s.is_empty()),
        my_review,
        own,
        reviewed,
        body: pr.get("body").is_some().then_some(p.body),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_check_costs_a_point_per_query_until_a_query_asks_for_more_than_a_hundred_lists() {
        let prs = |own: usize, other: usize| {
            let mut v: Vec<Watched> = (0..own).map(|n| Watched { number: n as u64, own: true }).collect();
            v.extend((0..other).map(|n| Watched { number: 1000 + n as u64, own: false }));
            v
        };
        assert_eq!(cycle_cost(&[]), 0);
        assert_eq!(cycle_cost(&[prs(3, 10)]), 1, "61 lists");
        assert_eq!(cycle_cost(&[prs(3, 10), prs(0, 2)]), 2, "a query per repo");
        assert_eq!(cycle_cost(&[prs(10, 40)]), 3, "230 lists in one query");
        assert_eq!(cycle_cost(&[prs(0, 120)]), 2 + 2 + 1, "three queries of 50, 50 and 20 PRs");
    }

    #[test]
    fn the_interval_never_spends_more_than_a_quarter_of_the_hourly_budget() {
        // A few repos cost little: the fixed floor holds.
        assert_eq!(min_seconds(1), MIN_SECONDS);
        assert_eq!(min_seconds(5), MIN_SECONDS);
        // 1,250 points an hour: 10 points a check allows one every 29 seconds.
        assert_eq!(min_seconds(10), 29);
        assert_eq!(min_seconds(40), 116);
        for cost in 1..200 {
            let per_hour = 3600 / min_seconds(cost) * cost;
            assert!(per_hour <= POINTS_PER_HOUR * BUDGET_PERCENT / 100, "{cost} points a check");
        }
        const { assert!(DEFAULT_SECONDS >= MIN_SECONDS) };
    }

    #[test]
    fn the_settings_step_through_intervals_but_never_below_the_floor() {
        assert_eq!(step(30, 15, false), Some(20));
        assert_eq!(step(30, 15, true), Some(45));
        assert_eq!(step(15, 15, false), None, "already at the floor");
        assert_eq!(step(600, 15, true), None, "already at the top");
        assert_eq!(step(60, 29, false), Some(45));
        assert_eq!(step(45, 29, false), Some(30));
        assert_eq!(step(30, 29, false), Some(29), "down to the floor itself, between steps");
        assert_eq!(step(29, 29, false), None);
        assert_eq!(step(20, 116, true), Some(120), "up from the floor, not from a setting under it");
        assert_eq!(describe(30), "30 s");
        assert_eq!(describe(120), "2 min");
        assert_eq!(describe(90), "1 min 30 s");
    }

    #[test]
    fn asks_for_each_pr_under_its_own_name_and_more_for_yours() {
        let q = query(&[Watched { number: 7, own: false }, Watched { number: 9, own: true }], false);
        assert!(q.contains("pr7: pullRequest(number: 7)") && q.contains("pr9: pullRequest(number: 9)"));
        assert_eq!(q.matches("statusCheckRollup").count(), 1, "CI only for your own PR");
        assert!(q.contains("isRequired(pullRequestNumber: 9)"));
        assert_eq!(
            q.matches("author { login avatarUrl(size: 64) }").count(),
            2,
            "each PR's author comes with an avatar"
        );
        assert_eq!(q.matches('{').count(), q.matches('}').count());
        assert!(!q.contains(" body url"), "the routine check leaves the description to the poll");
    }

    #[test]
    fn refreshing_one_pr_also_brings_its_description() {
        let q = query(&[Watched { number: 7, own: false }], true);
        assert!(q.contains("title body url"));
        let mut pr = answer("OPEN", "ann");
        assert_eq!(parse(&pr, false, Some("me")).unwrap().body, None, "not asked for, so not known");
        pr["body"] = "Fixes the flaky test.".into();
        assert_eq!(parse(&pr, false, Some("me")).unwrap().body.as_deref(), Some("Fixes the flaky test."));
    }

    fn answer(state: &str, author: &str) -> serde_json::Value {
        serde_json::json!({
            "number": 7, "state": state, "title": "Fix it", "url": "https://github.com/o/r/pull/7",
            "isDraft": false, "headRefName": "fix", "baseRefName": "main", "headRefOid": "b".repeat(40),
            "reviewDecision": "CHANGES_REQUESTED", "author": { "login": author, "avatarUrl": "https://avatars.githubusercontent.com/u/7?s=64&v=4" },
            "latestReviews": { "nodes": [ { "author": { "login": "me" }, "state": "CHANGES_REQUESTED" } ] },
            "reviewRequests": { "nodes": [ { "requestedReviewer": { "login": "carol" } }, { "requestedReviewer": {} } ] },
            "comments": { "nodes": [
                { "author": { "login": "ann" }, "createdAt": "2026-12-01T10:00:00Z" },
                { "author": { "login": "me" }, "createdAt": "2026-12-01T11:00:00Z" }
            ] },
            "reviews": { "nodes": [
                { "author": { "login": "me" }, "body": "", "state": "CHANGES_REQUESTED", "submittedAt": "2026-12-01T09:00:00Z" },
                { "author": { "login": "bob" }, "body": "", "state": "APPROVED", "submittedAt": "2026-12-01T12:00:00Z" }
            ] },
            "mergeStateStatus": "BLOCKED",
            "reviewThreads": { "nodes": [ { "isResolved": false }, { "isResolved": true } ] },
            "commits": { "nodes": [ { "commit": { "statusCheckRollup": { "contexts": { "nodes": [
                { "name": "test", "status": "COMPLETED", "conclusion": "FAILURE", "isRequired": true },
                { "context": "lint", "state": "SUCCESS", "isRequired": false }
            ] } } } } ] }
        })
    }

    #[test]
    fn reads_a_pr_you_reviewed() {
        use chrono::TimeZone as _;
        let st = parse(&answer("OPEN", "ann"), false, Some("me")).unwrap();
        assert_eq!(st.author_avatar.as_deref(), Some("https://avatars.githubusercontent.com/u/7?s=64&v=4"));
        assert_eq!(st.state, PrState::Open);
        assert_eq!(st.my_review, Some(MyReview::ChangesRequested));
        assert!(!st.review_requested, "only carol and a team are asked");
        assert!(st.own.is_none());
        let reviewed = st.reviewed.unwrap();
        assert_eq!(reviewed.mine_at, Some(Utc.with_ymd_and_hms(2026, 12, 1, 11, 0, 0).unwrap()));
        // Bob's bare approval says nothing, so Ann's comment is the last word from others.
        assert_eq!(reviewed.last_comment_at, Some(Utc.with_ymd_and_hms(2026, 12, 1, 10, 0, 0).unwrap()));
    }

    #[test]
    fn reads_your_own_pr_with_ci_and_why_github_blocks_it() {
        let st = parse(&answer("OPEN", "me"), true, Some("me")).unwrap();
        assert!(st.reviewed.is_none(), "yours, not one you reviewed");
        let own = st.own.unwrap();
        assert_eq!(own.ci, Some(Ci::Failing));
        assert_eq!(own.failed_checks, vec!["test".to_string()]);
        assert_eq!(own.review_requests, 2);
        assert_eq!(own.merge_block, Some(MergeBlock::Blocked));
        assert_eq!(
            own.block_reasons,
            vec![BlockReason::Unresolved(1), BlockReason::ChangesRequested, BlockReason::Checks(vec!["test".into()])]
        );
        assert_eq!(parse(&answer("MERGED", "me"), true, Some("me")).unwrap().state, PrState::Merged);
    }

    /// CI that was red, then fixed by running the checks again on the same commit: GitHub
    /// keeps the cancelled and failed runs next to the ones that replaced them. Only the
    /// latest run of each check counts, so the PR is green.
    #[test]
    fn checks_run_again_on_the_same_commit_replace_the_earlier_runs() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!("../fixtures/status-rerun.json")).unwrap();
        let own = parse(&fixture, true, Some("me")).unwrap().own.unwrap();
        assert_eq!((own.ci, own.failed_checks), (Some(Ci::Passing), vec![]));
        assert_eq!(own.block_reasons, vec![BlockReason::ReviewRequired], "the required check passed on its re-run");

        // The required check runs again: running, not failing, and still what GitHub waits on.
        let mut queued = fixture.clone();
        let nodes = queued.pointer_mut("/commits/nodes/0/commit/statusCheckRollup/contexts/nodes").unwrap();
        let mut again = nodes[11].clone();
        again["status"] = "QUEUED".into();
        again["conclusion"] = serde_json::Value::Null;
        again["startedAt"] = serde_json::Value::Null;
        nodes.as_array_mut().unwrap().push(again);
        let own = parse(&queued, true, Some("me")).unwrap().own.unwrap();
        assert_eq!(own.ci, Some(Ci::Pending));
        assert_eq!(
            own.block_reasons,
            vec![BlockReason::ReviewRequired, BlockReason::Checks(vec!["all-tests-pass".into()])]
        );

        // A re-run that fails is what counts, however the run before it went.
        let mut red = fixture;
        let nodes = red.pointer_mut("/commits/nodes/0/commit/statusCheckRollup/contexts/nodes").unwrap();
        let mut failed = nodes[7].clone();
        failed["conclusion"] = "FAILURE".into();
        failed["startedAt"] = "2026-12-09T22:10:00Z".into();
        nodes.as_array_mut().unwrap().push(failed);
        let own = parse(&red, true, Some("me")).unwrap().own.unwrap();
        assert_eq!((own.ci, own.failed_checks), (Some(Ci::Failing), vec!["rspec".to_string()]));
    }

    /// From a real PR: a workflow run cancelled when a newer one started on the same commit,
    /// where the newer run split a job in two (`js-setup` became `js-setup (lint)` and
    /// `js-setup (cache)`). Nothing in the newer run has the cancelled job's name, so only
    /// knowing which run is newest leaves it out.
    #[test]
    fn a_newer_run_of_a_workflow_replaces_every_check_of_the_older_one() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!("../fixtures/status-new-run.json")).unwrap();
        let own = parse(&fixture, true, Some("me")).unwrap().own.unwrap();
        assert_eq!((own.ci, own.failed_checks), (Some(Ci::Passing), vec![]));
        assert_eq!(own.block_reasons, vec![BlockReason::ReviewRequired]);

        // A job of the newer run that fails still counts.
        let mut red = fixture.clone();
        let nodes = red.pointer_mut("/commits/nodes/0/commit/statusCheckRollup/contexts/nodes").unwrap();
        let lint = nodes.as_array_mut().unwrap().iter_mut().find(|n| n["name"] == "js-setup (lint)").unwrap();
        lint["conclusion"] = "FAILURE".into();
        let own = parse(&red, true, Some("me")).unwrap().own.unwrap();
        assert_eq!((own.ci, own.failed_checks), (Some(Ci::Failing), vec!["js-setup (lint)".to_string()]));

        // Without the run's id under checkSuite, the link to the job says which run it is.
        let mut linked = fixture;
        let nodes = linked.pointer_mut("/commits/nodes/0/commit/statusCheckRollup/contexts/nodes").unwrap();
        for n in nodes.as_array_mut().unwrap() {
            if let Some(run) = n.pointer_mut("/checkSuite/workflowRun").filter(|r| r.is_object()) {
                run.as_object_mut().unwrap().remove("databaseId");
            }
        }
        let own = parse(&linked, true, Some("me")).unwrap().own.unwrap();
        assert_eq!((own.ci, own.failed_checks), (Some(Ci::Passing), vec![]));
    }

    #[test]
    fn asks_when_each_check_ran_and_in_which_workflow() {
        let q = query(&[Watched { number: 9, own: true }], false);
        assert!(q.contains("startedAt detailsUrl checkSuite { workflowRun { databaseId event workflow { name } } }"));
        assert!(q.contains("startedAt: createdAt"), "a commit status's time, under the same name");
    }
}
