//! Where PRs come from. `gh` when it works, plain git otherwise.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, bail};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::model::{
    ActionKind, BlockReason, Ci, DraftComment, MergeBlock, MyReview, OwnStatus, PrInfo, PrRecord, ReviewEvent,
    ReviewedStatus, SourceKind, StackMember, StackPos,
};
use crate::{process, store};

pub mod pending;
pub mod status;

/// Long enough for a fetch of a big repo on a slow connection.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// Runs a command and returns its output; fails when it exits with an error.
pub fn run(cmd: &str, args: &[&str], cwd: &Path) -> Result<String> {
    let out = status(cmd, args, cwd)?;
    if !out.status.success() {
        bail!("{cmd} {} failed: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Runs a command to the end, whatever its exit status.
pub fn status(cmd: &str, args: &[&str], cwd: &Path) -> Result<std::process::Output> {
    let mut c = Command::new(cmd);
    c.args(args).current_dir(cwd);
    process::output(c, None, COMMAND_TIMEOUT).with_context(|| format!("running {cmd}"))
}

pub fn git(repo: &Path, args: &[&str]) -> Result<String> {
    run("git", args, repo)
}

/// owner/name from the origin remote, or the folder name.
pub fn repo_name(repo: &Path) -> String {
    if let Ok(url) = git(repo, &["remote", "get-url", "origin"]) {
        let url = url.trim().trim_end_matches(".git");
        let tail: Vec<&str> = url.rsplit(['/', ':']).take(2).collect();
        if tail.len() == 2 {
            return format!("{}/{}", tail[1], tail[0]);
        }
    }
    repo.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "repo".into())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GhPr {
    number: u64,
    title: String,
    #[serde(default)]
    body: String,
    author: Option<GhAuthor>,
    head_ref_name: String,
    base_ref_name: String,
    head_ref_oid: String,
    url: String,
    #[serde(default)]
    is_draft: bool,
    #[serde(default)]
    review_decision: Option<String>,
    #[serde(default)]
    latest_reviews: Vec<GhReview>,
    /// The rest is asked for on your own PRs only (see `OWN_FIELDS`).
    #[serde(default)]
    status_check_rollup: Vec<GhCheck>,
    #[serde(default)]
    review_requests: Vec<serde_json::Value>,
    #[serde(default)]
    comments: Vec<GhNote>,
    #[serde(default)]
    reviews: Vec<GhNote>,
    #[serde(default)]
    merge_state_status: Option<String>,
}

/// One entry of a commit's checks: a check run (Actions and other apps) or a commit status.
#[derive(Deserialize)]
struct GhCheck {
    /// Check runs.
    #[serde(default, deserialize_with = "lenient")]
    name: String,
    #[serde(default, deserialize_with = "lenient")]
    status: String,
    #[serde(default, deserialize_with = "lenient")]
    conclusion: String,
    /// Commit statuses.
    #[serde(default, deserialize_with = "lenient")]
    context: String,
    #[serde(default, deserialize_with = "lenient")]
    state: String,
    /// Whether the base branch requires it. Only GraphQL says (see [`blocked_prs`]).
    #[serde(default, rename = "isRequired")]
    is_required: bool,
    /// When a check run started, or a commit status was set. GraphQL queries ask for a
    /// status's `createdAt` under this name, as `gh pr list` gives it.
    #[serde(default, rename = "startedAt", alias = "createdAt")]
    started_at: Option<DateTime<Utc>>,
    /// The workflow a check run belongs to: `gh pr list` names it here, GraphQL under
    /// `checkSuite` (see [`GhCheck::workflow`]).
    #[serde(default, rename = "workflowName", deserialize_with = "lenient")]
    workflow_name: String,
    #[serde(default, rename = "checkSuite")]
    check_suite: Option<serde_json::Value>,
    /// The check's page. For a GitHub Actions job it holds the run's id, the only place
    /// `gh pr list` gives it (see [`GhCheck::run`]).
    #[serde(default, rename = "detailsUrl", deserialize_with = "lenient")]
    details_url: String,
}

/// What a GraphQL query asks about each of a commit's checks, for PR `n`.
fn check_fields(n: u64) -> String {
    format!(
        "... on CheckRun {{ name status conclusion startedAt detailsUrl \
         checkSuite {{ workflowRun {{ databaseId event workflow {{ name }} }} }} \
         isRequired(pullRequestNumber: {n}) }} \
         ... on StatusContext {{ context state startedAt: createdAt isRequired(pullRequestNumber: {n}) }}"
    )
}

/// A string `gh` may give as null (a check that hasn't finished has no conclusion).
fn lenient<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(d)?.unwrap_or_default())
}

impl GhCheck {
    fn ci(&self) -> Ci {
        let failed = |s: &str| {
            matches!(s, "FAILURE" | "ERROR" | "TIMED_OUT" | "CANCELLED" | "ACTION_REQUIRED" | "STARTUP_FAILURE")
        };
        if !self.state.is_empty() {
            // A commit status.
            return match self.state.as_str() {
                s if failed(s) => Ci::Failing,
                "SUCCESS" => Ci::Passing,
                _ => Ci::Pending,
            };
        }
        if !self.status.eq_ignore_ascii_case("COMPLETED") {
            return Ci::Pending;
        }
        if failed(&self.conclusion) { Ci::Failing } else { Ci::Passing }
    }

    fn label(&self) -> &str {
        if self.name.is_empty() { &self.context } else { &self.name }
    }

    fn workflow(&self) -> &str {
        if !self.workflow_name.is_empty() {
            return &self.workflow_name;
        }
        let nested = self.check_suite.as_ref().and_then(|s| s.pointer("/workflowRun/workflow/name"));
        nested.and_then(|n| n.as_str()).unwrap_or_default()
    }

    /// The id of the workflow run a check run belongs to: GraphQL gives it under
    /// `checkSuite`, `gh pr list` only in the link to the job (`.../actions/runs/<id>/job/...`).
    fn run(&self) -> Option<u64> {
        let nested = self.check_suite.as_ref().and_then(|s| s.pointer("/workflowRun/databaseId"));
        nested.and_then(|id| id.as_u64()).or_else(|| {
            let rest = self.details_url.split_once("/actions/runs/")?.1;
            rest.split('/').next()?.parse().ok()
        })
    }

    /// What started the check's workflow run (`pull_request`, `push`, ...), when GraphQL says.
    fn event(&self) -> &str {
        let nested = self.check_suite.as_ref().and_then(|s| s.pointer("/workflowRun/event"));
        nested.and_then(|e| e.as_str()).unwrap_or_default()
    }
}

/// The checks that count. A commit keeps every run of its checks: a job re-run on the same
/// commit, or a workflow run cancelled when a newer one started, stays in the list next to
/// the run that replaced it. Only the newest run of a workflow (per event that started it)
/// counts, so a job the newer run left out or renamed (`build` became `build (lint)` and
/// `build (cache)`) doesn't keep the cancelled run red. Within that run, only the latest
/// of a check of one name counts, as on GitHub's checks page; one that hasn't started yet
/// is the latest. List order is kept.
fn latest(checks: &[GhCheck]) -> Vec<&GhCheck> {
    let mut newest_run: HashMap<(&str, &str), u64> = HashMap::new();
    for c in checks {
        if let Some(run) = c.run() {
            let newest = newest_run.entry((c.workflow(), c.event())).or_insert(run);
            *newest = (*newest).max(run);
        }
    }
    let current = |c: &GhCheck| c.run().is_none_or(|run| newest_run.get(&(c.workflow(), c.event())) == Some(&run));
    let rank = |c: &GhCheck| (c.started_at.is_none(), c.started_at);
    let mut newest: HashMap<(&str, &str), usize> = HashMap::new();
    for (i, c) in checks.iter().enumerate().filter(|(_, c)| current(c)) {
        let slot = newest.entry((c.workflow(), c.label())).or_insert(i);
        if rank(c) >= rank(&checks[*slot]) {
            *slot = i;
        }
    }
    let mut keep: Vec<usize> = newest.into_values().collect();
    keep.sort_unstable();
    keep.into_iter().map(|i| &checks[i]).collect()
}

/// CI on the head commit: failing once any check fails, then running while any runs.
/// A check a later run of it replaced doesn't count (see [`latest`]).
fn ci_of(checks: &[GhCheck]) -> (Option<Ci>, Vec<String>) {
    let checks = latest(checks);
    let failed: Vec<String> = checks.iter().filter(|c| c.ci() == Ci::Failing).map(|c| c.label().to_string()).collect();
    let ci = if !failed.is_empty() {
        Some(Ci::Failing)
    } else if checks.iter().any(|c| c.ci() == Ci::Pending) {
        Some(Ci::Pending)
    } else {
        (!checks.is_empty()).then_some(Ci::Passing)
    };
    (ci, failed)
}

/// What your own PR's list entry says about CI, review requests and others' comments.
/// A review counts as a comment when it says something: a body, or line comments (which
/// GitHub files under a "commented" review). A bare approval doesn't.
fn own_status(p: &GhPr) -> OwnStatus {
    let author = p.author.as_ref().map(|a| a.login.as_str()).unwrap_or_default();
    let (ci, failed_checks) = ci_of(&p.status_check_rollup);
    OwnStatus {
        ci,
        failed_checks,
        review_requests: p.review_requests.len(),
        last_comment_at: last_said(p, |login| !login.eq_ignore_ascii_case(author)),
        merge_block: match p.merge_state_status.as_deref() {
            Some("BLOCKED") => Some(MergeBlock::Blocked),
            Some("DIRTY") => Some(MergeBlock::Conflicts),
            _ => None,
        },
        block_reasons: Vec::new(),
    }
}

/// Fills in why GitHub blocks each of your blocked PRs. Leaves the reasons empty when
/// GitHub won't say, so the card says assist can't tell instead of failing the poll.
fn add_block_reasons(repo: &Path, prs: &mut [PrInfo]) {
    let blocked: Vec<u64> = prs
        .iter()
        .filter(|p| p.own.as_ref().is_some_and(|o| o.merge_block == Some(MergeBlock::Blocked)))
        .filter_map(|p| p.number)
        .collect();
    if blocked.is_empty() {
        return;
    }
    let found = match blocked_prs(repo, &blocked) {
        Ok(found) => found,
        Err(e) => {
            log::warn!("couldn't ask GitHub why {blocked:?} can't merge: {e:#}");
            return;
        }
    };
    for p in prs {
        let decision = p.review_decision.clone();
        if let (Some(n), Some(own)) = (p.number, p.own.as_mut())
            && let Some(pr) = found.get(&format!("pr{n}"))
        {
            own.block_reasons = block_reasons(decision.as_deref(), pr);
        }
    }
}

/// What a merge rule could be waiting on that `gh pr list` doesn't say: the review threads
/// and which checks are required. One GraphQL call for all of `numbers`, keyed `pr<number>`.
fn blocked_prs(repo: &Path, numbers: &[u64]) -> Result<serde_json::Map<String, serde_json::Value>> {
    let one = |n: u64| {
        format!(
            "pr{n}: pullRequest(number: {n}) {{ reviewThreads(first: 100) {{ nodes {{ isResolved }} }} \
             commits(last: 1) {{ nodes {{ commit {{ statusCheckRollup {{ contexts(first: 100) {{ nodes {{ \
             {} }} }} }} }} }} }} }}",
            check_fields(n)
        )
    };
    let prs: Vec<String> = numbers.iter().map(|&n| one(n)).collect();
    let query = format!(
        "query($owner: String!, $name: String!) {{ repository(owner: $owner, name: $name) {{ {} }} }}",
        prs.join(" ")
    );
    let args = ["api", "graphql", "-F", "owner={owner}", "-F", "name={repo}", "-f", &format!("query={query}")];
    let answer: serde_json::Value = serde_json::from_str(&run("gh", &args, repo)?)?;
    answer
        .pointer("/data/repository")
        .and_then(|r| r.as_object())
        .cloned()
        .ok_or_else(|| anyhow!("GitHub's answer has no repository"))
}

/// What one PR from [`blocked_prs`] has that a merge rule could be waiting on.
fn block_reasons(review_decision: Option<&str>, pr: &serde_json::Value) -> Vec<BlockReason> {
    let mut out = Vec::new();
    let threads = pr.pointer("/reviewThreads/nodes").and_then(|n| n.as_array());
    let unresolved = threads.map_or(0, |t| t.iter().filter(|t| t["isResolved"] == false).count());
    if unresolved > 0 {
        out.push(BlockReason::Unresolved(unresolved));
    }
    match review_decision {
        Some("REVIEW_REQUIRED") => out.push(BlockReason::ReviewRequired),
        Some("CHANGES_REQUESTED") => out.push(BlockReason::ChangesRequested),
        _ => {}
    }
    let checks: Vec<GhCheck> = pr
        .pointer("/commits/nodes/0/commit/statusCheckRollup/contexts/nodes")
        .and_then(|c| serde_json::from_value(c.clone()).ok())
        .unwrap_or_default();
    let failing: Vec<String> = latest(&checks)
        .into_iter()
        .filter(|c| c.is_required && c.ci() != Ci::Passing)
        .map(|c| c.label().to_string())
        .collect();
    if !failing.is_empty() {
        out.push(BlockReason::Checks(failing));
    }
    out
}

/// When someone `who` accepts last said something on the PR: a comment, or a review that
/// says something. A reply in a line thread shows up as a "commented" review.
fn last_said(p: &GhPr, who: impl Fn(&str) -> bool) -> Option<DateTime<Utc>> {
    let by = |n: &&GhNote| n.author.as_ref().is_some_and(|a| who(&a.login));
    let said = |n: &&GhNote| !n.body.trim().is_empty() || matches!(n.state.as_str(), "COMMENTED" | "CHANGES_REQUESTED");
    let comments = p.comments.iter().filter(by).filter_map(|n| n.created_at);
    let reviews = p.reviews.iter().filter(by).filter(said).filter_map(|n| n.created_at);
    comments.chain(reviews).max()
}

/// A PR you reviewed: when you last spoke on it (any review counts, approvals too), and
/// when anyone else did.
fn reviewed_status(p: &GhPr, me: &str) -> ReviewedStatus {
    let mine = |n: &GhNote| n.author.as_ref().is_some_and(|a| a.login.eq_ignore_ascii_case(me));
    let mine_at = p.comments.iter().chain(&p.reviews).filter(|n| mine(n)).filter_map(|n| n.created_at).max();
    ReviewedStatus { mine_at, last_comment_at: last_said(p, |login| !login.eq_ignore_ascii_case(me)) }
}

#[derive(Deserialize)]
struct GhReview {
    author: Option<GhAuthor>,
    #[serde(default)]
    state: String,
}

static LOGIN: Mutex<Option<String>> = Mutex::new(None);

/// Your GitHub login, asked once per run (and again until it's known).
pub fn viewer() -> Option<String> {
    let mut login = LOGIN.lock().unwrap_or_else(|e| e.into_inner());
    if login.is_none() {
        *login = run("gh", &["api", "user", "--jq", ".login"], Path::new("."))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
    }
    login.clone()
}

/// Sets your GitHub login, as if gh had answered.
#[cfg(test)]
pub fn set_viewer(login: &str) {
    *LOGIN.lock().unwrap_or_else(|e| e.into_inner()) = Some(login.to_string());
}

/// Your GitHub login if it's already known; never runs gh, so the UI can ask.
pub fn known_viewer() -> Option<String> {
    LOGIN.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Your latest review among a PR's latest reviews (one per reviewer).
fn my_review(reviews: &[GhReview], me: Option<&str>) -> Option<MyReview> {
    let me = me?;
    reviews
        .iter()
        .filter(|r| r.author.as_ref().is_some_and(|a| a.login.eq_ignore_ascii_case(me)))
        .find_map(|r| MyReview::parse(&r.state))
}

#[derive(Deserialize)]
struct GhAuthor {
    login: String,
    /// GraphQL's `avatarUrl` or REST's `avatar_url`. `gh pr list` and `gh pr view` leave it out.
    #[serde(default, alias = "avatarUrl")]
    avatar_url: Option<String>,
}

impl GhAuthor {
    fn avatar(&self) -> Option<String> {
        self.avatar_url.as_deref().and_then(crate::avatars::url)
    }
}

pub fn gh_available() -> bool {
    status("gh", &["auth", "status"], Path::new(".")).is_ok_and(|o| o.status.success())
}

/// Which open PRs a poll asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    /// PRs that ask for your review directly, and your own PRs. Two gh calls, nothing
    /// fetched with git.
    Mine,
    /// Every open PR (or, without gh, every remote branch ahead of the default branch).
    All,
}

/// Lists open PRs for one repo. Uses gh when allowed and working, else remote branches.
/// With `Scope::Mine` there is no git fallback: plain git can't tell who is asked to review
/// or whose PR it is, and falling back would fetch every branch.
pub fn list(repo: &Path, use_gh: bool, scope: Scope) -> Result<(SourceKind, Vec<PrInfo>)> {
    if !repo.join(".git").exists() {
        bail!("{} is not a git clone", repo.display());
    }
    if use_gh {
        match list_gh(repo, scope == Scope::All) {
            Ok(mut prs) => {
                add_gh_stacks(repo, &mut prs, scope == Scope::All);
                return Ok((SourceKind::Gh, prs));
            }
            Err(err) if scope != Scope::All => return Err(err),
            Err(err) => log::warn!("gh failed for {}, using git: {err}", repo.display()),
        }
    }
    match scope {
        Scope::Mine => Ok((SourceKind::Git, Vec::new())),
        Scope::All => Ok((SourceKind::Git, list_git(repo)?)),
    }
}

const GH_FIELDS: &str =
    "number,title,body,author,headRefName,baseRefName,headRefOid,url,isDraft,reviewDecision,latestReviews";

/// Your own PRs also bring CI, pending review requests, everyone's comments and whether
/// GitHub would merge them, so assist can tell you when one of them changes and offer to
/// merge only when GitHub would.
const OWN_FIELDS: &str = "number,title,body,author,headRefName,baseRefName,headRefOid,url,isDraft,reviewDecision,\
                          latestReviews,statusCheckRollup,reviewRequests,comments,reviews,mergeStateStatus";

/// PRs you reviewed also bring everyone's comments, so assist can tell you when someone answers.
const REVIEWED_FIELDS: &str = "number,title,body,author,headRefName,baseRefName,headRefOid,url,isDraft,\
                               reviewDecision,latestReviews,comments,reviews";

/// Which listing a PR came from, for what it carries beyond the basics.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Listing {
    Plain,
    /// `author:@me`, with [`OwnStatus`].
    Own,
    /// `reviewed-by:@me`, with [`ReviewedStatus`].
    Reviewed,
}

fn gh_open(repo: &Path, search: Option<&str>, fields: &str) -> Result<Vec<GhPr>> {
    let mut args = vec!["pr", "list", "--state", "open", "--limit", "100", "--json", fields];
    if let Some(q) = search {
        args.extend(["--search", q]);
    }
    Ok(serde_json::from_str(&run("gh", &args, repo)?)?)
}

fn to_info(repo: &Path, name: &str, p: GhPr, review_requested: bool, listing: Listing) -> PrInfo {
    let me = viewer();
    PrInfo {
        own: (listing == Listing::Own).then(|| own_status(&p)),
        reviewed: me.as_deref().filter(|_| listing == Listing::Reviewed).map(|me| reviewed_status(&p, me)),
        my_review: my_review(&p.latest_reviews, me.as_deref()),
        source: SourceKind::Gh,
        repo_path: repo.to_path_buf(),
        repo_name: name.to_string(),
        number: Some(p.number),
        branch: p.head_ref_name,
        base: p.base_ref_name,
        head_sha: p.head_ref_oid,
        title: p.title,
        body: p.body,
        author_avatar: p.author.as_ref().and_then(GhAuthor::avatar),
        author: p.author.map(|a| a.login).unwrap_or_default(),
        url: Some(p.url),
        is_draft: p.is_draft,
        review_decision: p.review_decision.filter(|s| !s.is_empty()),
        review_requested,
        stack: None,
    }
}

/// Open PRs that request a review from you directly. Team requests don't count.
const REQUESTED_QUERY: &str = "user-review-requested:@me";

/// Open PRs you have reviewed. GitHub stops asking you once you review, so these drop out
/// of `REQUESTED_QUERY` but stay yours to follow until they're merged.
const REVIEWED_QUERY: &str = "reviewed-by:@me";

/// Your own PRs (with what `OWN_FIELDS` adds), the PRs you reviewed (with their comments),
/// the PRs that ask for your review, and with `everything` every other open PR. A PR in
/// more than one listing comes from the first.
fn list_gh(repo: &Path, everything: bool) -> Result<Vec<PrInfo>> {
    let name = repo_name(repo);
    let requested = gh_open(repo, Some(REQUESTED_QUERY), GH_FIELDS)?;
    let asks: std::collections::HashSet<u64> = requested.iter().map(|p| p.number).collect();
    let own = gh_open(repo, Some("author:@me"), OWN_FIELDS)?.into_iter().map(|p| (p, Listing::Own));
    let reviewed = gh_open(repo, Some(REVIEWED_QUERY), REVIEWED_FIELDS)?.into_iter().map(|p| (p, Listing::Reviewed));
    let rest = if everything { gh_open(repo, None, GH_FIELDS)? } else { requested };
    let mut out: Vec<PrInfo> = Vec::new();
    for (p, listing) in own.chain(reviewed).chain(rest.into_iter().map(|p| (p, Listing::Plain))) {
        if !out.iter().any(|i| i.number == Some(p.number)) {
            let asks = asks.contains(&p.number);
            out.push(to_info(repo, &name, p, asks, listing));
        }
    }
    add_block_reasons(repo, &mut out);
    Ok(out)
}

/// How a PR is merged, as GitHub's merge button offers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeMethod {
    Squash,
    Merge,
    Rebase,
}

impl MergeMethod {
    pub const ALL: [MergeMethod; 3] = [MergeMethod::Squash, MergeMethod::Merge, MergeMethod::Rebase];

    fn flag(self) -> &'static str {
        match self {
            MergeMethod::Squash => "--squash",
            MergeMethod::Merge => "--merge",
            MergeMethod::Rebase => "--rebase",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MergeMethod::Squash => "Squash and merge",
            MergeMethod::Merge => "Create a merge commit",
            MergeMethod::Rebase => "Rebase and merge",
        }
    }
}

/// Merges the PR on GitHub, but only while its head is still `head_sha`, the commit you saw.
pub fn merge_pr(pr: &PrInfo, method: MergeMethod, head_sha: &str) -> Result<()> {
    let Some(n) = pr.number.filter(|_| pr.source == SourceKind::Gh) else {
        bail!("this PR comes from a branch, not GitHub, so there is nothing to merge it with");
    };
    let n = n.to_string();
    run("gh", &["pr", "merge", &n, method.flag(), "--match-head-commit", head_sha], &pr.repo_path)?;
    Ok(())
}

// ---------- stacks ----------

/// A stack as GitHub's API (the one `gh stack` uses) returns it. Its PRs go bottom to top.
#[derive(Deserialize)]
struct GhStack {
    number: u64,
    #[serde(default)]
    open: bool,
    /// The branch the stack merges into.
    #[serde(default)]
    base: Option<GhRef>,
    #[serde(default)]
    pull_requests: Vec<GhStackPr>,
}

#[derive(Deserialize)]
struct GhRef {
    #[serde(rename = "ref")]
    name: String,
}

#[derive(Deserialize)]
struct GhStackPr {
    number: u64,
    #[serde(default)]
    state: String,
}

/// Places in GitHub's stacked PRs, by PR number. Only open PRs count, and it takes two
/// of them to make a stack. GitHub names the PRs by number only, so their titles are
/// left for [`name_members`].
fn positions_from_stacks(stacks: &[GhStack]) -> HashMap<u64, StackPos> {
    let mut out = HashMap::new();
    for s in stacks.iter().filter(|s| s.open) {
        let open: Vec<u64> =
            s.pull_requests.iter().filter(|p| p.state.eq_ignore_ascii_case("open")).map(|p| p.number).collect();
        if open.len() < 2 {
            continue;
        }
        let members: Vec<StackMember> = open
            .iter()
            .enumerate()
            .map(|(i, n)| StackMember { label: format!("#{n}"), title: String::new(), position: i + 1 })
            .collect();
        for (i, n) in open.iter().enumerate() {
            out.insert(
                *n,
                StackPos {
                    id: format!("gh-{}", s.number),
                    position: i + 1,
                    size: open.len(),
                    below: i.checked_sub(1).map(|b| format!("#{}", open[b])),
                    members: members.clone(),
                    base: s.base.as_ref().map(|b| b.name.clone()).filter(|b| !b.is_empty()),
                },
            );
        }
    }
    out
}

/// Fills in the titles a stack's members lack, by label.
fn name_members(stack: &mut StackPos, titles: &HashMap<String, String>) {
    for m in stack.members.iter_mut().filter(|m| m.title.is_empty()) {
        if let Some(t) = titles.get(&m.label) {
            m.title = t.clone();
        }
    }
}

/// An open PR (or branch) and the branch it's based on, for working out stacks without
/// GitHub's stack data.
struct Link {
    head: String,
    base: String,
    /// How the PR list names it: `#12`, or the branch.
    label: String,
    title: String,
}

fn parent_of<'a>(by_head: &HashMap<&str, &'a Link>, l: &Link) -> Option<&'a Link> {
    by_head.get(l.base.as_str()).copied().filter(|p| p.head != l.head)
}

/// Stacks from branches: a PR based on another open PR's branch sits on it. Keyed by head branch.
fn positions_from_bases(links: &[Link]) -> HashMap<String, StackPos> {
    let by_head: HashMap<&str, &Link> = links.iter().map(|l| (l.head.as_str(), l)).collect();
    // Each link's depth and the bottom of its chain (a cycle stops the walk).
    let walk = |l: &Link| {
        let (mut depth, mut cur, mut seen) = (0, l.head.as_str(), std::collections::HashSet::new());
        let mut at = l;
        while let Some(p) = parent_of(&by_head, at) {
            if !seen.insert(p.head.as_str()) {
                break;
            }
            depth += 1;
            cur = p.head.as_str();
            at = p;
        }
        (depth, cur.to_string())
    };
    let walked: Vec<(usize, String)> = links.iter().map(walk).collect();
    let mut size: HashMap<&str, usize> = HashMap::new();
    for (depth, root) in &walked {
        let s = size.entry(root.as_str()).or_default();
        *s = (*s).max(depth + 1);
    }
    // Each stack's PRs from the bottom up; at the same height, in the links' order.
    let mut members: HashMap<&str, Vec<StackMember>> = HashMap::new();
    for (l, (depth, root)) in links.iter().zip(&walked) {
        let m = StackMember { label: l.label.clone(), title: l.title.clone(), position: depth + 1 };
        members.entry(root.as_str()).or_default().push(m);
    }
    for m in members.values_mut() {
        m.sort_by_key(|m| m.position);
    }
    let mut out = HashMap::new();
    for (l, (depth, root)) in links.iter().zip(&walked) {
        let n = size[root.as_str()];
        if n >= 2 {
            let below = parent_of(&by_head, l).map(|p| p.label.clone());
            out.insert(
                l.head.clone(),
                StackPos {
                    id: format!("br-{root}"),
                    position: depth + 1,
                    size: n,
                    below,
                    members: members[root.as_str()].clone(),
                    base: by_head.get(root.as_str()).map(|r| r.base.clone()),
                },
            );
        }
    }
    out
}

/// Marks the PRs that are stacked. GitHub's stacks come first; PRs outside them are chained
/// through their base branches, using every open PR (`all_open` says `prs` already is that).
/// The same list names the PRs of a stack that `prs` doesn't have.
fn add_gh_stacks(repo: &Path, prs: &mut [PrInfo], all_open: bool) {
    let Some(name) = prs.first().map(|p| p.repo_name.clone()) else { return };
    let stacks = run("gh", &["api", &format!("repos/{name}/stacks?per_page=100")], repo)
        .and_then(|s| Ok(serde_json::from_str::<Vec<GhStack>>(&s)?));
    let from_github = match stacks {
        Ok(s) => positions_from_stacks(&s),
        Err(e) => {
            log::debug!("no GitHub stacks for {name}: {e:#}");
            HashMap::new()
        }
    };
    for p in prs.iter_mut() {
        p.stack = p.number.and_then(|n| from_github.get(&n).cloned());
    }
    let trunk = default_branch(repo);
    let to_chain = !prs.iter().all(|p| p.stack.is_some() || p.base == trunk);
    let unnamed = prs
        .iter()
        .filter_map(|p| p.stack.as_ref())
        .flat_map(|s| &s.members)
        .any(|m| !prs.iter().any(|p| p.label() == m.label));
    let links = if to_chain || unnamed { open_links(repo, &name, prs, all_open) } else { None };
    if to_chain && let Some(links) = &links {
        let chains = positions_from_bases(links);
        for p in prs.iter_mut().filter(|p| p.stack.is_none()) {
            p.stack = chains.get(&p.branch).cloned();
        }
    }
    let mut titles: HashMap<String, String> =
        links.iter().flatten().map(|l| (l.label.clone(), l.title.clone())).collect();
    titles.extend(prs.iter().map(|p| (p.label(), p.title.clone())));
    for s in prs.iter_mut().filter_map(|p| p.stack.as_mut()) {
        name_members(s, &titles);
    }
}

/// Every open PR's branches and title. `prs` is that list already when `all_open`.
fn open_links(repo: &Path, name: &str, prs: &[PrInfo], all_open: bool) -> Option<Vec<Link>> {
    let link = |n: u64, head: &str, base: &str, title: &str| Link {
        head: head.into(),
        base: base.into(),
        label: format!("#{n}"),
        title: title.into(),
    };
    if all_open {
        return Some(prs.iter().filter_map(|p| Some(link(p.number?, &p.branch, &p.base, &p.title))).collect());
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Branches {
        number: u64,
        title: String,
        head_ref_name: String,
        base_ref_name: String,
    }
    let args = ["pr", "list", "--state", "open", "--limit", "200", "--json", "number,title,headRefName,baseRefName"];
    match run("gh", &args, repo).and_then(|s| Ok(serde_json::from_str::<Vec<Branches>>(&s)?)) {
        Ok(all) => Some(all.iter().map(|b| link(b.number, &b.head_ref_name, &b.base_ref_name, &b.title)).collect()),
        Err(e) => {
            log::warn!("listing branches of {name} for stacks: {e:#}");
            None
        }
    }
}

/// Without gh: a branch sits on the nearest other listed branch whose head it contains.
fn add_git_stacks(repo: &Path, branches: &mut [PrInfo], ahead: &HashMap<String, usize>) {
    let mut links = Vec::new();
    for b in branches.iter() {
        let merged =
            git(repo, &["for-each-ref", "--merged", &b.head_sha, "--format=%(refname:short)", "refs/remotes/origin"])
                .unwrap_or_default();
        let contained: std::collections::HashSet<&str> =
            merged.lines().map(|l| l.trim().trim_start_matches("origin/")).collect();
        let parent = branches
            .iter()
            .filter(|o| o.branch != b.branch && o.head_sha != b.head_sha && contained.contains(o.branch.as_str()))
            .max_by_key(|o| ahead.get(&o.branch).copied().unwrap_or(0));
        links.push(Link {
            head: b.branch.clone(),
            base: parent.map_or_else(|| b.base.clone(), |p| p.branch.clone()),
            label: b.branch.clone(),
            title: b.title.clone(),
        });
    }
    let chains = positions_from_bases(&links);
    for b in branches.iter_mut() {
        b.stack = chains.get(&b.branch).cloned();
    }
}

fn default_branch(repo: &Path) -> String {
    git(repo, &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"])
        .ok()
        .map(|s| s.trim().trim_start_matches("origin/").to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "main".into())
}

/// The GitHub-agnostic fallback: every remote branch with commits that the
/// default branch doesn't have, updated in the last 30 days, is a "PR".
fn list_git(repo: &Path) -> Result<Vec<PrInfo>> {
    git(repo, &["fetch", "--prune", "--no-tags", "origin"])?;
    let base = default_branch(repo);
    let name = repo_name(repo);
    let refs = git(
        repo,
        &[
            "for-each-ref",
            "--format=%(refname:short)\t%(objectname)\t%(authorname)\t%(committerdate:unix)\t%(subject)",
            "refs/remotes/origin",
        ],
    )?;
    let cutoff = chrono::Utc::now().timestamp() - 30 * 24 * 3600;
    let mut out = Vec::new();
    let mut aheads = HashMap::new();
    for line in refs.lines() {
        let parts: Vec<&str> = line.splitn(5, '\t').collect();
        if parts.len() < 5 {
            continue;
        }
        let branch = parts[0].trim_start_matches("origin/");
        if branch == base || branch == "HEAD" || parts[0] == "origin" {
            continue;
        }
        if parts[3].parse::<i64>().unwrap_or(0) < cutoff {
            continue;
        }
        let range = format!("origin/{base}..{}", parts[1]);
        let ahead: usize = git(repo, &["rev-list", "--count", &range])?.trim().parse().unwrap_or(0);
        if ahead == 0 {
            continue;
        }
        aheads.insert(branch.to_string(), ahead);
        let log = git(repo, &["log", "--format=- %s", "-n", "30", &range]).unwrap_or_default();
        out.push(PrInfo {
            source: SourceKind::Git,
            repo_path: repo.to_path_buf(),
            repo_name: name.clone(),
            number: None,
            branch: branch.to_string(),
            base: base.clone(),
            head_sha: parts[1].to_string(),
            title: parts[4].to_string(),
            body: format!("Commits on this branch:\n{log}"),
            author: parts[2].to_string(),
            author_avatar: None,
            url: None,
            is_draft: false,
            review_decision: None,
            my_review: None,
            // Plain git has no review requests, so branches are never reviewed automatically.
            review_requested: false,
            stack: None,
            own: None,
            reviewed: None,
        });
    }
    add_git_stacks(repo, &mut out, &aheads);
    Ok(out)
}

/// What happened to a PR that is no longer in the open list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gone {
    Merged,
    Closed,
    /// Still open (it just fell outside the listing).
    StillOpen,
}

pub fn gone_state(pr: &PrInfo) -> Result<Gone> {
    match pr.number {
        Some(n) => {
            #[derive(Deserialize)]
            struct S {
                state: String,
            }
            let json = run("gh", &["pr", "view", &n.to_string(), "--json", "state"], &pr.repo_path)?;
            let s: S = serde_json::from_str(&json)?;
            Ok(match s.state.as_str() {
                "MERGED" => Gone::Merged,
                "OPEN" => Gone::StillOpen,
                _ => Gone::Closed,
            })
        }
        None => {
            // A branch counts as merged once its head is part of the base branch.
            // Fetch just the base so this works without a full `git fetch`.
            let repo = &pr.repo_path;
            let spec = format!("+refs/heads/{0}:refs/remotes/origin/{0}", pr.base);
            git(repo, &["fetch", "--no-tags", "origin", &spec])?;
            let base = format!("origin/{}", pr.base);
            let merged = status("git", &["merge-base", "--is-ancestor", &pr.head_sha, &base], repo)?.status.success();
            if merged {
                return Ok(Gone::Merged);
            }
            let head = format!("refs/heads/{}", pr.branch);
            let exists = !git(repo, &["ls-remote", "--heads", "origin", &head])?.trim().is_empty();
            Ok(if exists { Gone::StillOpen } else { Gone::Closed })
        }
    }
}

/// One lock per repo, so two jobs never fetch or add worktrees in the same repo at once
/// (git would fail on its own lock files).
fn repo_lock(repo: &Path) -> Arc<Mutex<()>> {
    static LOCKS: LazyLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = LazyLock::new(Default::default);
    let mut locks = LOCKS.lock().unwrap_or_else(|e| e.into_inner());
    locks.entry(repo.to_path_buf()).or_default().clone()
}

/// Fetches the PR head and its base, returns the merge base. Call with the repo lock held.
fn fetch_refs(pr: &PrInfo) -> Result<String> {
    let repo = &pr.repo_path;
    let base_spec = format!("+refs/heads/{0}:refs/remotes/origin/{0}", pr.base);
    let head_spec = match pr.number {
        Some(n) => format!("+refs/pull/{n}/head:refs/assist/pr-{n}"),
        None => format!("+refs/heads/{0}:refs/remotes/origin/{0}", pr.branch),
    };
    git(repo, &["fetch", "--no-tags", "origin", &head_spec, &base_spec])?;
    let base_ref = format!("origin/{}", pr.base);
    let mb = git(repo, &["merge-base", &base_ref, &pr.head_sha])?;
    Ok(mb.trim().to_string())
}

/// The unified diff of the PR against its merge base. Cached per head SHA.
/// The PR's diff, from the cache or made with git. With `keep` it is written to the cache;
/// PRs assist doesn't keep leave nothing on disk but the fetched refs, which cleanup removes.
pub fn diff(pr: &PrInfo, keep: bool) -> Result<String> {
    let cache = store::diff_cache(&pr.key(), &pr.head_sha);
    if let Ok(text) = std::fs::read_to_string(&cache) {
        return Ok(text);
    }
    let lock = repo_lock(&pr.repo_path);
    let mb = {
        let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
        fetch_refs(pr)?
    };
    let text = git(&pr.repo_path, &["diff", "--no-color", "--no-ext-diff", "-M", &mb, &pr.head_sha])?;
    if !keep {
        return Ok(text);
    }
    if let Some(dir) = cache.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&cache, &text)?;
    Ok(text)
}

/// What changed on a PR since a head assist walked through, for a walkthrough of the new commits.
#[derive(Debug)]
pub struct Delta {
    pub since: String,
    pub head: String,
    /// Where the changes start: `since`, or the PR's new merge base after a rebase or force-push.
    pub base: String,
    /// `since` isn't an ancestor of `head`: the branch was rebased or force-pushed.
    pub rewritten: bool,
    /// Commits in `base..head`.
    pub commits: usize,
    /// Those commits' subjects and messages, oldest first.
    pub log: String,
    /// `git diff since head`; after a rebase, `git range-diff` of the PR's commits before
    /// and after, which leaves out what the rebase brought in from the base branch.
    pub diff: String,
}

/// What changed on the PR between `since` (a head assist walked through) and its head now.
pub fn delta(pr: &PrInfo, since: &str) -> Result<Delta> {
    let repo = &pr.repo_path;
    let have = |sha: &str| {
        status("git", &["cat-file", "-e", &format!("{sha}^{{commit}}")], repo).is_ok_and(|o| o.status.success())
    };
    // The base branch is fetched too: a rebase is told apart from the base's own commits by it.
    {
        let lock = repo_lock(repo);
        let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
        fetch_refs(pr)?;
    }
    if !have(since) {
        bail!(
            "the commit the last walkthrough was made for ({}) is gone from the repo, so assist can't tell what changed. Review the PR again instead.",
            crate::model::short_sha(since)
        );
    }
    delta_in(repo, &format!("origin/{}", pr.base), since, &pr.head_sha)
}

/// [`delta`] on commits the repo already has, with the base branch at `base_ref`.
fn delta_in(repo: &Path, base_ref: &str, since: &str, head: &str) -> Result<Delta> {
    let log = |range: &str| git(repo, &["log", "--reverse", "--no-color", "--format=--- %h %s%n%b", range]);
    let count = |range: &str| -> Result<usize> {
        let n = git(repo, &["rev-list", "--count", range])?;
        n.trim().parse().map_err(|e| anyhow!("git rev-list --count said {n:?}: {e}"))
    };
    let diff = |from: &str| git(repo, &["diff", "--no-color", "--no-ext-diff", "-M", from, head]);
    let delta = |base: String, rewritten, diff: String| -> Result<Delta> {
        let range = format!("{base}..{head}");
        Ok(Delta {
            since: since.to_string(),
            head: head.to_string(),
            commits: count(&range)?,
            log: log(&range)?,
            base,
            rewritten,
            diff,
        })
    };
    if status("git", &["merge-base", "--is-ancestor", since, head], repo)?.status.success() {
        return delta(since.to_string(), false, diff(since)?);
    }
    // Rebased or force-pushed: compare the PR's own commits before and after, so changes
    // that came in from the base branch don't show up as the author's.
    let merge_base = |sha: &str| git(repo, &["merge-base", base_ref, sha]).map(|s| s.trim().to_string());
    match (merge_base(since), merge_base(head)) {
        (Ok(old_base), Ok(new_base)) => {
            let old = format!("{old_base}..{since}");
            let new = format!("{new_base}..{head}");
            match git(repo, &["range-diff", "--no-color", &old, &new]) {
                Ok(text) => delta(new_base, true, text),
                Err(e) => {
                    log::warn!("git range-diff {old} {new} failed, diffing the heads instead: {e:#}");
                    delta(new_base, true, diff(since)?)
                }
            }
        }
        _ => {
            let common = git(repo, &["merge-base", since, head]).map(|s| s.trim().to_string())?;
            delta(common, true, diff(since)?)
        }
    }
}

/// A detached worktree at commit `sha` of the PR, for Claude to read. Made once per commit
/// and never checked out again, so a session reading it never sees files move.
pub fn worktree(pr: &PrInfo, sha: &str) -> Result<PathBuf> {
    let dir = store::worktree_dir(&pr.key(), sha);
    if dir.join(".git").exists() {
        return Ok(dir);
    }
    let repo = &pr.repo_path;
    let lock = repo_lock(repo);
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    if dir.join(".git").exists() {
        return Ok(dir);
    }
    let commit = format!("{sha}^{{commit}}");
    if status("git", &["cat-file", "-e", &commit], repo).map(|o| !o.status.success()).unwrap_or(true) {
        fetch_refs(pr)?;
    }
    std::fs::create_dir_all(store::worktrees_dir())?;
    let _ = git(repo, &["worktree", "prune"]);
    let d = dir.to_string_lossy().into_owned();
    git(repo, &["worktree", "add", "--detach", "--force", &d, sha]).map_err(|e| anyhow!("creating worktree: {e}"))?;
    Ok(dir)
}

/// Babysit's own checkout of the PR (see `store::babysit_dir`), made if missing and moved to
/// `head` with anything an earlier attempt left behind thrown away. Detached, so no branch
/// of yours is touched; the review's checkouts stay as they are.
pub fn babysit_worktree(pr: &PrInfo, head: &str) -> Result<PathBuf> {
    let dir = store::babysit_dir(&pr.key());
    let repo = &pr.repo_path;
    let lock = repo_lock(repo);
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    let commit = format!("{head}^{{commit}}");
    if status("git", &["cat-file", "-e", &commit], repo).map(|o| !o.status.success()).unwrap_or(true) {
        fetch_refs(pr)?;
    }
    if dir.join(".git").exists() {
        git(&dir, &["checkout", "--detach", "--force", head])?;
        git(&dir, &["clean", "-fd"])?;
    } else {
        std::fs::create_dir_all(store::worktrees_dir())?;
        let _ = git(repo, &["worktree", "prune"]);
        let d = dir.to_string_lossy().into_owned();
        git(repo, &["worktree", "add", "--detach", "--force", &d, head])
            .map_err(|e| anyhow!("creating babysit's worktree: {e}"))?;
    }
    Ok(dir)
}

/// The commit `branch` points at on origin. None when origin has no such branch (a PR from
/// a fork, or a deleted branch).
pub fn remote_head(repo: &Path, branch: &str) -> Result<Option<String>> {
    let r = format!("refs/heads/{branch}");
    let out = git(repo, &["ls-remote", "origin", &r])?;
    Ok(out.lines().find(|l| l.ends_with(&format!("\t{r}"))).and_then(|l| l.split('\t').next()).map(str::to_string))
}

/// The checkout the PR's review sessions run in (see `store::session_dir`), recreated
/// if it was deleted.
pub fn session_worktree(rec: &PrRecord) -> Result<PathBuf> {
    let review = rec.review.as_ref().ok_or_else(|| anyhow!("no review yet"))?;
    match store::session_dir(rec) {
        Some(dir) if dir.join(".git").exists() => Ok(dir),
        _ => worktree(&rec.info, &review.head_sha),
    }
}

/// A comment on the PR: in its conversation, as a review, or on a line of code.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrComment {
    /// GitHub's id: the number of a comment on code, the node id of the others.
    pub id: String,
    pub author: String,
    /// The author's GitHub avatar (see [`crate::avatars`]), when GitHub said.
    pub avatar: Option<String>,
    /// "commented", "approved", "requested changes", "reviewed", or "on path:line".
    pub place: String,
    pub body: String,
    pub at: Option<DateTime<Utc>>,
    /// A reply in a line thread: who wrote the comment it answers, and what they said.
    pub reply_to: Option<(String, String)>,
    /// A reply in a line thread: the id of the comment it answers.
    pub in_reply_to: Option<String>,
    /// A comment on code: where, and the lines it was written on.
    pub code: Option<CodeRef>,
}

/// A comment and the replies to it, oldest first. Only comments on code have replies:
/// GitHub's conversation comments and reviews stand alone.
#[derive(Clone, Debug, PartialEq)]
pub struct Thread {
    pub root: PrComment,
    pub replies: Vec<PrComment>,
    /// Someone marked the thread resolved on GitHub.
    pub resolved: bool,
}

impl Thread {
    /// Every comment in it, oldest first.
    pub fn comments(&self) -> impl Iterator<Item = &PrComment> {
        std::iter::once(&self.root).chain(&self.replies)
    }

    /// When someone last wrote in it.
    pub fn last_at(&self) -> Option<DateTime<Utc>> {
        self.comments().filter_map(|c| c.at).max()
    }
}

/// The comments grouped into threads: each reply under the comment that started its
/// thread, in time order. Threads come newest activity first, so a new reply brings its
/// thread to the top. `resolved` holds the ids of the comments that start resolved threads.
pub fn threads(comments: &[PrComment], resolved: &HashSet<String>) -> Vec<Thread> {
    let parent: HashMap<&str, &str> = comments
        .iter()
        .filter(|c| !c.id.is_empty())
        .filter_map(|c| c.in_reply_to.as_deref().map(|p| (c.id.as_str(), p)))
        .collect();
    let known: HashSet<&str> = comments.iter().map(|c| c.id.as_str()).filter(|id| !id.is_empty()).collect();
    // GitHub points every reply at the thread's first comment, but follow a chain anyway.
    // A reply whose comment is gone (deleted, or empty) starts a thread of its own.
    let root_of = |c: &PrComment| -> String {
        let mut id = c.id.as_str();
        for _ in 0..comments.len() {
            match parent.get(id) {
                Some(p) if known.contains(p) && *p != id => id = p,
                _ => break,
            }
        }
        id.to_string()
    };
    let mut out: Vec<Thread> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    let roots = comments.iter().filter(|c| c.id.is_empty() || root_of(c) == c.id);
    for c in roots {
        if !c.id.is_empty() {
            at.insert(c.id.clone(), out.len());
        }
        out.push(Thread { root: c.clone(), replies: Vec::new(), resolved: resolved.contains(&c.id) });
    }
    for c in comments.iter().filter(|c| !c.id.is_empty()) {
        let root = root_of(c);
        if root != c.id
            && let Some(&i) = at.get(&root)
        {
            out[i].replies.push(c.clone());
        }
    }
    for t in &mut out {
        t.replies.sort_by_key(|c| c.at);
    }
    out.sort_by_key(|t| std::cmp::Reverse(t.last_at()));
    out
}

/// The code a review comment is attached to, as GitHub keeps it with the comment.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CodeRef {
    pub path: String,
    /// The lines it's on, first and last (the same for one line); 0 for a comment on the
    /// whole file. The current lines, or the ones it was written on when it's outdated.
    pub start: usize,
    pub end: usize,
    /// The code has changed since, so the comment no longer sits on the PR's diff.
    pub outdated: bool,
    /// GitHub's `diff_hunk`: the hunk up to and including the commented line.
    pub hunk: String,
}

impl CodeRef {
    /// "path:12", "path:3-5", or the path alone for a comment on the whole file.
    pub fn place(&self) -> String {
        match (self.start, self.end) {
            (0, _) => self.path.clone(),
            (s, e) if s == e => format!("{}:{s}", self.path),
            (s, e) => format!("{}:{s}-{e}", self.path),
        }
    }

    /// The diff lines to show above the comment, as GitHub does: the commented lines, and
    /// for one line the three before it too.
    pub fn snippet(&self) -> Vec<crate::diff::DLine> {
        if self.start == 0 {
            return Vec::new();
        }
        let span = self.end.saturating_sub(self.start) + 1;
        crate::diff::hunk_tail(&self.hunk, span.clamp(4, SNIPPET_MAX))
    }
}

/// The most code lines shown above one comment.
const SNIPPET_MAX: usize = 20;

/// What GitHub says about a PR beyond the list: everyone's comments, oldest first, and
/// where reviews stand. Kept PRs keep the last one fetched on disk (see
/// [`cached_conversation`]), so they open with their comments while GitHub is asked again.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Conversation {
    pub comments: Vec<PrComment>,
    pub my_review: Option<MyReview>,
    pub review_decision: Option<String>,
    /// The ids of the comments that start resolved threads.
    pub resolved: HashSet<String>,
}

impl Conversation {
    /// The comments as threads, newest activity first (see [`threads`]).
    pub fn threads(&self) -> Vec<Thread> {
        threads(&self.comments, &self.resolved)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GhThread {
    #[serde(default)]
    comments: Vec<GhNote>,
    #[serde(default)]
    reviews: Vec<GhNote>,
    #[serde(default)]
    latest_reviews: Vec<GhReview>,
    #[serde(default)]
    review_decision: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GhNote {
    #[serde(default, deserialize_with = "lenient")]
    id: String,
    author: Option<GhAuthor>,
    #[serde(default, deserialize_with = "lenient")]
    body: String,
    /// Reviews only.
    #[serde(default, deserialize_with = "lenient")]
    state: String,
    #[serde(alias = "submittedAt")]
    created_at: Option<DateTime<Utc>>,
}

#[derive(Deserialize)]
struct GhInline {
    #[serde(default)]
    id: u64,
    /// The review it belongs to; a pending one is only yours.
    #[serde(default)]
    pull_request_review_id: Option<u64>,
    #[serde(default)]
    in_reply_to_id: Option<u64>,
    user: Option<GhAuthor>,
    #[serde(default)]
    body: String,
    #[serde(default)]
    path: String,
    line: Option<u64>,
    original_line: Option<u64>,
    #[serde(default)]
    start_line: Option<u64>,
    #[serde(default)]
    original_start_line: Option<u64>,
    /// "line", or "file" for a comment on the whole file.
    #[serde(default, deserialize_with = "lenient")]
    subject_type: String,
    #[serde(default, deserialize_with = "lenient")]
    diff_hunk: String,
    created_at: Option<DateTime<Utc>>,
}

impl GhInline {
    /// Where it sits. GitHub drops `line` once the code it was on has changed (outdated);
    /// the lines it was written on stay in `original_line`.
    fn code(&self) -> CodeRef {
        let outdated = self.subject_type != "file" && self.line.is_none();
        let (start, end) = if self.subject_type == "file" {
            (None, None)
        } else if outdated {
            (self.original_start_line, self.original_line)
        } else {
            (self.start_line, self.line)
        };
        let end = end.unwrap_or(0) as usize;
        let start = start.map_or(end, |s| s as usize).min(end);
        CodeRef { path: self.path.clone(), start, end, outdated, hunk: self.diff_hunk.clone() }
    }
}

/// The PR's comments, reviews and inline comments, which threads are resolved, and your
/// review. Empty for branch-based PRs.
pub fn conversation(pr: &PrInfo) -> Result<Conversation> {
    load_conversation(pr, true)
}

/// The conversation last fetched for the PR `key`, if it was kept (see [`keep_conversation`]).
pub fn cached_conversation(key: &str) -> Option<Conversation> {
    let text = std::fs::read(store::conversation_cache(key)).ok()?;
    serde_json::from_slice(&text).inspect_err(|e| log::warn!("cached comments of {key}: {e}")).ok()
}

/// Writes the conversation to the cache, for the next time the PR opens before GitHub answers.
pub fn keep_conversation(key: &str, c: &Conversation) -> Result<()> {
    let path = store::conversation_cache(key);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(c)?)?;
    std::fs::rename(tmp, path)?;
    Ok(())
}

/// `with_resolved`: also ask which threads are resolved (one more call).
fn load_conversation(pr: &PrInfo, with_resolved: bool) -> Result<Conversation> {
    let Some(n) = pr.number.filter(|_| pr.source == SourceKind::Gh) else { return Ok(Conversation::default()) };
    let n = n.to_string();
    let fields = "comments,reviews,latestReviews,reviewDecision";
    let thread: GhThread = serde_json::from_str(&run("gh", &["pr", "view", &n, "--json", fields], &pr.repo_path)?)?;
    let inline_json = run(
        "gh",
        &["api", "--paginate", "--slurp", &format!("repos/{{owner}}/{{repo}}/pulls/{n}/comments")],
        &pr.repo_path,
    )?;
    let inline: Vec<Vec<GhInline>> = serde_json::from_str(&inline_json)?;
    let me = viewer();
    // Which threads are resolved, and who looks like what, is nice to have: without it,
    // every thread shows open and people show by their initial.
    let (resolved, avatars, pending) = match with_resolved.then(|| resolved_threads(pr, &n)) {
        Some(Ok(found)) => found,
        Some(Err(e)) => {
            log::warn!("reading which threads of {} are resolved: {e:#}", pr.label());
            Default::default()
        }
        None => Default::default(),
    };
    let my_review = my_review(&thread.latest_reviews, me.as_deref());
    let review_decision = thread.review_decision.clone().filter(|s| !s.is_empty());
    // Your pending review shows in the Review tab, not as comments others can read.
    let inline =
        inline.into_iter().flatten().filter(|c| c.pull_request_review_id.is_none_or(|r| !pending.contains(&r)));
    let mut comments = merge_comments(thread, inline.collect());
    add_avatars(&mut comments, avatars);
    Ok(Conversation { my_review, review_decision, comments, resolved })
}

/// What [`resolved_threads`] finds: resolved threads, avatars and your pending reviews.
type ThreadExtras = (HashSet<String>, HashMap<String, String>, HashSet<u64>);

/// The ids of the comments that start the PR's resolved review threads, the avatars of the
/// people who commented or reviewed, by login (see [`crate::avatars::key`]), and the numbers
/// of your pending reviews. The REST API says none of these, so this is one GraphQL call
/// for the first 100 threads. The lists of authors and reviews cost no more points than
/// the threads alone.
fn resolved_threads(pr: &PrInfo, number: &str) -> Result<ThreadExtras> {
    let query = "query($owner: String!, $name: String!, $n: Int!) { repository(owner: $owner, name: $name) { \
                 pullRequest(number: $n) { reviewThreads(first: 100) { nodes { isResolved \
                 comments(first: 1) { nodes { databaseId } } } } \
                 comments(last: 100) { nodes { author { login avatarUrl(size: 64) } } } \
                 reviews(last: 100) { nodes { author { login avatarUrl(size: 64) } } } \
                 pending: reviews(states: PENDING, first: 10) { nodes { databaseId viewerDidAuthor } } } } }";
    let n = format!("n={number}");
    let q = format!("query={query}");
    let args = ["api", "graphql", "-F", "owner={owner}", "-F", "name={repo}", "-F", &n, "-f", &q];
    let answer: serde_json::Value = serde_json::from_str(&run("gh", &args, &pr.repo_path)?)?;
    Ok((resolved_ids(&answer), avatars_in(&answer), pending_ids(&answer)))
}

/// The avatars of the authors of the PR's comments and reviews in a GraphQL answer.
fn avatars_in(answer: &serde_json::Value) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for list in ["comments", "reviews"] {
        let nodes = answer.pointer(&format!("/data/repository/pullRequest/{list}/nodes")).and_then(|n| n.as_array());
        for node in nodes.into_iter().flatten() {
            let author = node.get("author").cloned().and_then(|a| serde_json::from_value::<GhAuthor>(a).ok());
            if let Some((a, url)) = author.and_then(|a| a.avatar().map(|url| (a, url))) {
                out.insert(crate::avatars::key(&a.login), url);
            }
        }
    }
    out
}

/// Gives each comment its author's avatar: from `known`, or from another of their
/// comments that came with one (REST's inline comments do).
fn add_avatars(comments: &mut [PrComment], mut known: HashMap<String, String>) {
    for c in comments.iter() {
        if let Some(url) = &c.avatar {
            known.entry(crate::avatars::key(&c.author)).or_insert_with(|| url.clone());
        }
    }
    for c in comments.iter_mut().filter(|c| c.avatar.is_none()) {
        c.avatar = known.get(&crate::avatars::key(&c.author)).cloned();
    }
}

/// The numbers (`databaseId`) of your pending reviews in a GraphQL answer.
fn pending_ids(answer: &serde_json::Value) -> HashSet<u64> {
    let nodes = answer.pointer("/data/repository/pullRequest/pending/nodes").and_then(|n| n.as_array());
    nodes
        .into_iter()
        .flatten()
        .filter(|r| r["viewerDidAuthor"] == true)
        .filter_map(|r| r["databaseId"].as_u64())
        .collect()
}

fn resolved_ids(answer: &serde_json::Value) -> HashSet<String> {
    let nodes = answer.pointer("/data/repository/pullRequest/reviewThreads/nodes").and_then(|n| n.as_array());
    nodes
        .into_iter()
        .flatten()
        .filter(|t| t["isResolved"] == true)
        .filter_map(|t| t.pointer("/comments/nodes/0/databaseId").and_then(|id| id.as_u64()))
        .map(|id| id.to_string())
        .collect()
}

fn merge_comments(thread: GhThread, inline: Vec<GhInline>) -> Vec<PrComment> {
    let login = |a: &Option<GhAuthor>| a.as_ref().map(|a| a.login.clone()).unwrap_or_else(|| "ghost".into());
    let mut out = Vec::new();
    for c in thread.comments {
        if !c.body.trim().is_empty() {
            out.push(PrComment {
                id: c.id,
                author: login(&c.author),
                place: "commented".into(),
                body: c.body.trim().into(),
                at: c.created_at,
                ..Default::default()
            });
        }
    }
    // A pending review is only yours, and shows in the Review tab.
    for r in thread.reviews.into_iter().filter(|r| r.state != "PENDING") {
        let place = match r.state.as_str() {
            "APPROVED" => "approved",
            "CHANGES_REQUESTED" => "requested changes",
            "DISMISSED" => "reviewed (dismissed)",
            _ => "reviewed",
        };
        // A review without text says something only when it approves or asks for changes.
        if !r.body.trim().is_empty() || matches!(r.state.as_str(), "APPROVED" | "CHANGES_REQUESTED") {
            out.push(PrComment {
                id: r.id,
                author: login(&r.author),
                place: place.into(),
                body: r.body.trim().into(),
                at: r.created_at,
                ..Default::default()
            });
        }
    }
    let by_id: HashMap<u64, (String, String)> =
        inline.iter().map(|c| (c.id, (login(&c.user), c.body.trim().to_string()))).collect();
    for c in &inline {
        if !c.body.trim().is_empty() {
            out.push(c.comment(c.in_reply_to_id.and_then(|id| by_id.get(&id).cloned())));
        }
    }
    out.sort_by_key(|c| c.at);
    out
}

impl GhInline {
    /// As assist shows it; `reply_to` is who wrote the comment it answers, and what.
    fn comment(&self, reply_to: Option<(String, String)>) -> PrComment {
        let code = self.code();
        PrComment {
            id: self.id.to_string(),
            author: self.user.as_ref().map(|a| a.login.clone()).unwrap_or_else(|| "ghost".into()),
            avatar: self.user.as_ref().and_then(GhAuthor::avatar),
            place: format!("on {}", code.place()),
            body: self.body.trim().into(),
            at: self.created_at,
            reply_to,
            in_reply_to: self.in_reply_to_id.map(|id| id.to_string()),
            code: Some(code),
        }
    }
}

/// Posts `body` as a reply in the review thread on code that `thread` starts. Returns the
/// reply as GitHub stored it.
pub fn reply_in_thread(pr: &PrInfo, thread: &PrComment, body: &str) -> Result<PrComment> {
    let Some(n) = pr.number else { bail!("this PR comes from a branch, not GitHub, so there is nowhere to reply") };
    let id: u64 = thread.id.parse().map_err(|_| anyhow!("this comment isn't in a thread on code"))?;
    let path = format!("repos/{{owner}}/{{repo}}/pulls/{n}/comments/{id}/replies");
    let field = format!("body={body}");
    let out = run("gh", &["api", "-X", "POST", &path, "-f", &field], &pr.repo_path)?;
    let posted: GhInline = serde_json::from_str(&out)?;
    Ok(posted.comment(Some((thread.author.clone(), thread.body.clone()))))
}

/// Posts `body` on the PR's conversation, quoting `answers` above it: GitHub has no
/// replies there. Returns the comment as GitHub stored it.
pub fn reply_in_conversation(pr: &PrInfo, answers: &PrComment, body: &str) -> Result<PrComment> {
    let Some(n) = pr.number else { bail!("this PR comes from a branch, not GitHub, so there is nowhere to reply") };
    let text = quote_reply(&answers.body, body);
    let field = format!("body={text}");
    let path = format!("repos/{{owner}}/{{repo}}/issues/{n}/comments");
    let out = run("gh", &["api", "-X", "POST", &path, "-f", &field], &pr.repo_path)?;
    let posted: GhIssueComment = serde_json::from_str(&out)?;
    Ok(PrComment {
        id: posted.node_id,
        avatar: posted.user.as_ref().and_then(GhAuthor::avatar),
        author: posted.user.map(|u| u.login).unwrap_or_else(|| "ghost".into()),
        place: "commented".into(),
        body: posted.body.trim().into(),
        at: posted.created_at,
        ..Default::default()
    })
}

/// A comment on the conversation as the REST API gives it back.
#[derive(Deserialize)]
struct GhIssueComment {
    #[serde(default)]
    node_id: String,
    user: Option<GhAuthor>,
    #[serde(default)]
    body: String,
    created_at: Option<DateTime<Utc>>,
}

/// A reply that quotes what it answers, as GitHub's "Quote reply" writes it.
pub fn quote_reply(answers: &str, reply: &str) -> String {
    let quoted: Vec<String> =
        answers.trim().lines().map(|l| if l.trim().is_empty() { ">".to_string() } else { format!("> {l}") }).collect();
    format!("{}\n\n{}", quoted.join("\n"), reply.trim())
}

/// What the PR's author wrote besides the description, for Review Assist.
pub fn author_comments(pr: &PrInfo) -> Result<Vec<PrComment>> {
    Ok(by_author(&pr.author, load_conversation(pr, false)?.comments))
}

fn by_author(author: &str, comments: Vec<PrComment>) -> Vec<PrComment> {
    comments.into_iter().filter(|c| c.author.eq_ignore_ascii_case(author) && !c.body.is_empty()).collect()
}

/// Runs a GitHub-facing action through gh.
pub fn gh_action(pr: &PrInfo, kind: ActionKind, body: &str) -> Result<()> {
    let Some(n) = pr.number else {
        bail!("this PR comes from a branch, not GitHub, so there is nowhere to send it");
    };
    let n = n.to_string();
    let args: Vec<&str> = match kind {
        ActionKind::Approve if body.trim().is_empty() => vec!["pr", "review", &n, "--approve"],
        ActionKind::Approve => vec!["pr", "review", &n, "--approve", "--body", body],
        ActionKind::RequestChanges => vec!["pr", "review", &n, "--request-changes", "--body", body],
        ActionKind::Comment => vec!["pr", "comment", &n, "--body", body],
        ActionKind::SetTitle => vec!["pr", "edit", &n, "--title", body],
        ActionKind::SetDescription => vec!["pr", "edit", &n, "--body", body],
        other => bail!("{other:?} is not a GitHub action"),
    };
    run("gh", &args, &pr.repo_path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A repo in a temp folder, and a way to commit a file change to it.
    fn scratch_repo() -> (PathBuf, impl Fn(&str, &str) -> String) {
        let dir = std::env::temp_dir().join(format!("assist-delta-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]).unwrap();
        let repo = dir.clone();
        let commit = move |file: &str, msg: &str| {
            std::fs::write(repo.join(file), format!("{msg}\n")).unwrap();
            git(&repo, &["add", "."]).unwrap();
            let id = ["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"];
            git(&repo, &[&id[..], &["commit", "-qm", msg]].concat()).unwrap();
            git(&repo, &["rev-parse", "HEAD"]).unwrap().trim().to_string()
        };
        (dir, commit)
    }

    #[test]
    fn new_commits_on_top_of_the_reviewed_head_are_diffed_from_it() {
        let (dir, commit) = scratch_repo();
        commit("base.txt", "base");
        git(&dir, &["checkout", "-qb", "feature"]).unwrap();
        commit("a.txt", "first change");
        let reviewed = commit("b.txt", "second change");
        commit("c.txt", "fix the review comments");
        let head = commit("d.txt", "and one more");

        let d = delta_in(&dir, "main", &reviewed, &head).unwrap();
        assert!(!d.rewritten);
        assert_eq!((d.base.as_str(), d.commits), (reviewed.as_str(), 2));
        assert!(d.log.contains("fix the review comments") && d.log.contains("and one more"));
        assert!(d.log.find("fix the review").unwrap() < d.log.find("one more").unwrap(), "oldest first");
        assert!(d.diff.contains("c.txt") && d.diff.contains("d.txt"));
        assert!(!d.diff.contains("b.txt"), "only what changed since the reviewed head");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_rebase_compares_the_prs_commits_before_and_after() {
        let (dir, commit) = scratch_repo();
        commit("base.txt", "base");
        git(&dir, &["checkout", "-qb", "feature"]).unwrap();
        commit("a.txt", "first change");
        let reviewed = commit("b.txt", "second change");
        // The base branch moves on, and the PR is rebased onto it with one more commit.
        git(&dir, &["checkout", "-q", "main"]).unwrap();
        let main = commit("upstream.txt", "someone else's work");
        git(&dir, &["checkout", "-q", "-B", "feature", &main]).unwrap();
        commit("a.txt", "first change");
        commit("b.txt", "second change");
        let head = commit("c.txt", "new after the rebase");

        let d = delta_in(&dir, "main", &reviewed, &head).unwrap();
        assert!(d.rewritten);
        assert_eq!((d.base.as_str(), d.commits), (main.as_str(), 3));
        assert!(d.diff.contains("new after the rebase"), "range-diff names the new commit: {}", d.diff);
        assert!(!d.diff.contains("upstream.txt"), "the base branch's changes aren't the author's");
        assert!(!d.log.contains("someone else's work"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn githubs_stacks_place_their_open_prs_bottom_to_top() {
        let json = r#"[
            {"number": 40, "open": true, "base": {"ref": "main"}, "pull_requests": [
                {"number": 38, "state": "closed", "merged_at": "2026-12-01T00:00:00Z"},
                {"number": 39, "state": "open"}, {"number": 43, "state": "open"}, {"number": 44, "state": "open"}]},
            {"number": 30, "open": true, "pull_requests": [{"number": 28, "state": "closed"}, {"number": 29, "state": "open"}]},
            {"number": 20, "open": false, "pull_requests": [{"number": 18, "state": "open"}, {"number": 19, "state": "open"}]}
        ]"#;
        let stacks: Vec<GhStack> = serde_json::from_str(json).unwrap();
        let pos = positions_from_stacks(&stacks);
        let unnamed = |n: u64, position| StackMember { label: format!("#{n}"), title: String::new(), position };
        assert_eq!(
            pos[&39],
            StackPos {
                id: "gh-40".into(),
                position: 1,
                size: 3,
                below: None,
                members: vec![unnamed(39, 1), unnamed(43, 2), unnamed(44, 3)],
                base: Some("main".into()),
            }
        );
        assert_eq!(pos[&44].describe(), "stack 3/3 · on #43");
        assert_eq!(pos[&44].members, pos[&39].members, "every PR of the stack lists all of it");
        assert!(!pos.contains_key(&29), "one open PR left isn't a stack");
        assert!(!pos.contains_key(&18), "a closed stack");
    }

    #[test]
    fn a_stacks_prs_get_their_titles_by_label() {
        let mut s = StackPos {
            members: vec![
                StackMember { label: "#39".into(), title: String::new(), position: 1 },
                StackMember { label: "#43".into(), title: "Kept title".into(), position: 2 },
                StackMember { label: "#44".into(), title: String::new(), position: 3 },
            ],
            ..Default::default()
        };
        let titles: HashMap<String, String> =
            [("#39", "Add types"), ("#43", "Other")].map(|(l, t)| (l.to_string(), t.to_string())).into();
        name_members(&mut s, &titles);
        let names: Vec<&str> = s.members.iter().map(|m| m.title.as_str()).collect();
        assert_eq!(names, ["Add types", "Kept title", ""], "a title it has stays; one nobody knows stays empty");
    }

    #[test]
    fn prs_on_other_prs_branches_form_stacks() {
        let link = |n: u64, head: &str, base: &str| Link {
            head: head.into(),
            base: base.into(),
            label: format!("#{n}"),
            title: format!("PR {n}"),
        };
        let links = vec![
            link(78, "types", "main"),
            link(79, "publish", "types"),
            link(81, "parallel", "publish"),
            link(80, "vocalize", "publish"),
            link(83, "picker", "parallel"),
            link(72, "alone", "main"),
            link(90, "loop-a", "loop-b"),
            link(91, "loop-b", "loop-a"),
        ];
        let pos = positions_from_bases(&links);
        let types = &pos["types"];
        assert_eq!((types.id.as_str(), types.position, types.size, &types.below), ("br-types", 1, 4, &None));
        assert_eq!(types.base.as_deref(), Some("main"));
        let members: Vec<(&str, &str, usize)> =
            types.members.iter().map(|m| (m.label.as_str(), m.title.as_str(), m.position)).collect();
        assert_eq!(
            members,
            [("#78", "PR 78", 1), ("#79", "PR 79", 2), ("#81", "PR 81", 3), ("#80", "PR 80", 3), ("#83", "PR 83", 4)],
            "the whole stack from the bottom up, and nothing outside it"
        );
        assert_eq!(pos["picker"].members, types.members);
        assert_eq!(pos["picker"].describe(), "stack 4/4 · on #81");
        assert_eq!(pos["vocalize"].describe(), "stack 3/4 · on #79");
        assert!(!pos.contains_key("alone"));
        assert!(pos.contains_key("loop-a"), "a cycle ends the walk instead of hanging");
    }

    #[test]
    fn reads_ci_review_requests_and_others_comments_on_your_pr() {
        let pr = |checks: &str| -> GhPr {
            serde_json::from_str(&format!(
                r#"{{"number": 5, "title": "t", "author": {{"login": "Me"}}, "headRefName": "b", "baseRefName": "main",
                    "headRefOid": "abc", "url": "u", "reviewRequests": [{{"login": "ann"}}, {{"name": "core"}}],
                    "statusCheckRollup": {checks},
                    "comments": [{{"author": {{"login": "me"}}, "body": "pushed a fix", "createdAt": "2026-12-01T12:00:00Z"}},
                                 {{"author": {{"login": "ann"}}, "body": "why?", "createdAt": "2026-12-01T10:00:00Z"}}],
                    "reviews": [{{"author": {{"login": "bob"}}, "body": "", "state": "APPROVED", "submittedAt": "2026-12-01T13:00:00Z"}},
                                {{"author": {{"login": "bob"}}, "body": "", "state": "COMMENTED", "submittedAt": "2026-12-01T11:00:00Z"}}]}}"#
            ))
            .unwrap()
        };
        let failing =
            pr(r#"[{"__typename": "CheckRun", "name": "test", "status": "COMPLETED", "conclusion": "FAILURE"},
                             {"__typename": "CheckRun", "name": "lint", "status": "IN_PROGRESS", "conclusion": ""},
                             {"__typename": "StatusContext", "context": "ci/legacy", "state": "SUCCESS"}]"#);
        let own = own_status(&failing);
        assert_eq!((own.ci, own.failed_checks.as_slice()), (Some(Ci::Failing), ["test".to_string()].as_slice()));
        assert_eq!(own.review_requests, 2);
        // Your own comment and a bare approval don't count; line comments (a "commented" review) do.
        assert_eq!(own.last_comment_at.unwrap().to_rfc3339(), "2026-12-01T11:00:00+00:00");

        let running =
            r#"[{"name": "lint", "status": "QUEUED", "conclusion": null}, {"context": "ci", "state": "SUCCESS"}]"#;
        assert_eq!(own_status(&pr(running)).ci, Some(Ci::Pending));
        let green = r#"[{"name": "lint", "status": "COMPLETED", "conclusion": "SKIPPED"}, {"context": "ci", "state": "SUCCESS"}]"#;
        assert_eq!(own_status(&pr(green)).ci, Some(Ci::Passing));
        assert_eq!(own_status(&pr("[]")).ci, None);
        assert_eq!(own.merge_block, None);

        // `gh pr list` keeps every run of a check: the one run again (or the run that
        // replaced a cancelled one) is the one that counts. The same job name in another
        // workflow is another check.
        let rerun = r#"[
            {"name": "test", "workflowName": "CI", "status": "COMPLETED", "conclusion": "FAILURE", "startedAt": "2026-12-01T10:00:00Z"},
            {"name": "test", "workflowName": "CI", "status": "COMPLETED", "conclusion": "SUCCESS", "startedAt": "2026-12-01T10:05:00Z"},
            {"name": "lint", "workflowName": "CI", "status": "COMPLETED", "conclusion": "CANCELLED", "startedAt": "2026-12-01T10:00:00Z"},
            {"name": "lint", "workflowName": "CI", "status": "COMPLETED", "conclusion": "SKIPPED", "startedAt": "2026-12-01T10:06:00Z"},
            {"name": "test", "workflowName": "Nightly", "status": "COMPLETED", "conclusion": "SUCCESS", "startedAt": "2026-12-01T10:07:00Z"},
            {"__typename": "StatusContext", "context": "ci/legacy", "state": "SUCCESS", "startedAt": "2026-12-01T10:01:00Z"}]"#;
        assert_eq!(own_status(&pr(rerun)).ci, Some(Ci::Passing));
        let other_workflow_fails = rerun.replace(
            r#""workflowName": "Nightly", "status": "COMPLETED", "conclusion": "SUCCESS""#,
            r#""workflowName": "Nightly", "status": "COMPLETED", "conclusion": "FAILURE""#,
        );
        let own = own_status(&pr(&other_workflow_fails));
        assert_eq!((own.ci, own.failed_checks), (Some(Ci::Failing), vec!["test".to_string()]));
    }

    #[test]
    fn a_kept_conversation_reads_back_as_it_was() {
        let home = std::env::temp_dir().join(format!("assist-composer-test-{}", std::process::id()));
        // SAFETY: every test that sets ASSIST_HOME sets it to this same folder.
        unsafe { std::env::set_var("ASSIST_HOME", &home) };
        let key = "o_r__pr-source-cached";
        let _ = std::fs::remove_file(store::conversation_cache(key));
        assert!(cached_conversation(key).is_none());
        let code =
            CodeRef { path: "src/a.rs".into(), start: 3, end: 4, outdated: true, hunk: "@@ -1 +1 @@\n+x".into() };
        let c = Conversation {
            comments: vec![PrComment {
                id: "7".into(),
                author: "ann".into(),
                place: "on src/a.rs:3-4".into(),
                body: "Why?".into(),
                at: DateTime::from_timestamp(1_800_000_000, 0),
                in_reply_to: Some("6".into()),
                reply_to: Some(("bob".into(), "Done".into())),
                code: Some(code),
                ..Default::default()
            }],
            my_review: Some(MyReview::Approved),
            review_decision: Some("APPROVED".into()),
            resolved: HashSet::from(["6".to_string()]),
        };
        keep_conversation(key, &c).unwrap();
        let back = cached_conversation(key).unwrap();
        assert_eq!(back.comments, c.comments);
        assert_eq!((back.my_review, back.review_decision, back.resolved), (c.my_review, c.review_decision, c.resolved));
        // A cache that doesn't read is no cache.
        std::fs::write(store::conversation_cache(key), "not json").unwrap();
        assert!(cached_conversation(key).is_none());
    }

    #[test]
    fn reads_why_github_wont_merge_your_pr() {
        let block = |state: &str| {
            let pr: GhPr = serde_json::from_str(&format!(
                r#"{{"number": 5, "title": "t", "headRefName": "b", "baseRefName": "main", "headRefOid": "abc",
                    "url": "u", "mergeStateStatus": "{state}"}}"#
            ))
            .unwrap();
            own_status(&pr).merge_block
        };
        assert_eq!(block("BLOCKED"), Some(MergeBlock::Blocked));
        assert_eq!(block("DIRTY"), Some(MergeBlock::Conflicts));
        for fine in ["CLEAN", "UNSTABLE", "HAS_HOOKS", "BEHIND", "UNKNOWN"] {
            assert_eq!(block(fine), None, "{fine}");
        }
    }

    #[test]
    fn finds_what_a_blocked_merge_waits_on() {
        let pr: serde_json::Value = serde_json::from_str(
            r#"{"reviewThreads": {"nodes": [{"isResolved": false}, {"isResolved": true}, {"isResolved": false}]},
                "commits": {"nodes": [{"commit": {"statusCheckRollup": {"contexts": {"nodes": [
                    {"name": "all-tests-pass", "status": "COMPLETED", "conclusion": "FAILURE", "isRequired": true},
                    {"name": "deploy", "status": "COMPLETED", "conclusion": "SKIPPED", "isRequired": true},
                    {"name": "lint", "status": "COMPLETED", "conclusion": "FAILURE", "isRequired": false},
                    {"context": "ci/legacy", "state": "PENDING", "isRequired": true}]}}}}]}}"#,
        )
        .unwrap();
        assert_eq!(
            block_reasons(Some("CHANGES_REQUESTED"), &pr),
            [
                BlockReason::Unresolved(2),
                BlockReason::ChangesRequested,
                BlockReason::Checks(vec!["all-tests-pass".into(), "ci/legacy".into()]),
            ]
        );
        // A PR with no checks and nothing open has nothing assist can name.
        let quiet: serde_json::Value =
            serde_json::from_str(r#"{"reviewThreads": {"nodes": []}, "commits": {"nodes": []}}"#).unwrap();
        assert_eq!(block_reasons(Some("APPROVED"), &quiet), []);
        assert_eq!(block_reasons(Some("REVIEW_REQUIRED"), &quiet), [BlockReason::ReviewRequired]);
    }

    #[test]
    fn finds_your_review_among_the_latest() {
        let reviews: Vec<GhReview> = serde_json::from_str(
            r#"[{"author": {"login": "bob"}, "state": "APPROVED"},
                {"author": {"login": "Me"}, "state": "CHANGES_REQUESTED"}]"#,
        )
        .unwrap();
        assert_eq!(my_review(&reviews, Some("me")), Some(MyReview::ChangesRequested));
        assert_eq!(my_review(&reviews, Some("carol")), None);
        assert_eq!(my_review(&reviews, None), None);
    }

    #[test]
    fn a_pr_you_reviewed_knows_when_you_and_others_last_spoke() {
        let p: GhPr = serde_json::from_str(
            r#"{"number": 6, "title": "t", "author": {"login": "ann"}, "headRefName": "b", "baseRefName": "main",
                "headRefOid": "abc", "url": "u",
                "comments": [{"author": {"login": "ann"}, "body": "done", "createdAt": "2026-12-01T12:00:00Z"}],
                "reviews": [{"author": {"login": "Me"}, "body": "", "state": "APPROVED", "submittedAt": "2026-12-01T11:00:00Z"},
                            {"author": {"login": "ann"}, "body": null, "state": "COMMENTED", "submittedAt": "2026-12-01T13:00:00Z"}]}"#,
        )
        .unwrap();
        let r = reviewed_status(&p, "me");
        assert_eq!(r.mine_at.unwrap().to_rfc3339(), "2026-12-01T11:00:00+00:00", "a bare approval is your word too");
        // A reply in a line thread is a "commented" review without a body.
        assert_eq!(r.last_comment_at.unwrap().to_rfc3339(), "2026-12-01T13:00:00+00:00");
    }

    #[test]
    fn a_reply_in_a_line_thread_knows_what_it_answers() {
        let thread: GhThread = serde_json::from_str(r#"{"comments": [], "reviews": []}"#).unwrap();
        let inline: Vec<GhInline> = serde_json::from_str(
            r#"[{"id": 1, "user": {"login": "me"}, "body": "Why a lock here?", "path": "a.rs", "line": 3, "original_line": 3, "created_at": "2026-12-01T10:00:00Z"},
                {"id": 2, "in_reply_to_id": 1, "user": {"login": "ann"}, "body": "Two writers.", "path": "a.rs", "line": 3, "original_line": 3, "created_at": "2026-12-01T11:00:00Z"}]"#,
        )
        .unwrap();
        let all = merge_comments(thread, inline);
        assert_eq!(all[0].reply_to, None);
        assert_eq!(all[1].reply_to, Some(("me".to_string(), "Why a lock here?".to_string())));
    }

    #[test]
    fn a_comment_on_code_keeps_its_lines_and_code() {
        let inline: Vec<GhInline> = serde_json::from_str(
            r#"[{"id": 1, "path": "a.rs", "line": 12, "original_line": 9, "start_line": 10, "original_start_line": 7,
                 "subject_type": "line", "diff_hunk": "@@ -1,2 +1,12 @@\n a\n+b\n+c\n+d\n+e\n+f"},
                {"id": 2, "path": "a.rs", "line": null, "original_line": 9, "start_line": null,
                 "subject_type": "line", "diff_hunk": "@@ -9,1 +9,1 @@\n-x\n+y"},
                {"id": 3, "path": "b.rs", "line": null, "original_line": null, "subject_type": "file", "diff_hunk": ""}]"#,
        )
        .unwrap();
        let codes: Vec<CodeRef> = inline.iter().map(GhInline::code).collect();
        assert_eq!((codes[0].place(), codes[0].outdated), ("a.rs:10-12".to_string(), false));
        assert_eq!(codes[0].snippet().len(), 4, "the three commented lines, and at least four");
        assert_eq!(
            (codes[1].place(), codes[1].outdated),
            ("a.rs:9".to_string(), true),
            "outdated: the lines it was on"
        );
        assert_eq!(codes[1].snippet().len(), 2, "the whole hunk when it's short");
        assert_eq!((codes[2].place(), codes[2].outdated), ("b.rs".to_string(), false), "on the whole file");
        assert!(codes[2].snippet().is_empty());
    }

    #[test]
    fn replies_group_under_the_comment_that_started_their_thread() {
        let thread: GhThread = serde_json::from_str(
            r#"{"comments": [{"id": "IC_1", "author": {"login": "bob"}, "body": "LGTM overall", "createdAt": "2026-12-01T09:00:00Z"}],
                "reviews": []}"#,
        )
        .unwrap();
        let inline: Vec<GhInline> = serde_json::from_str(
            r#"[{"id": 1, "user": {"login": "me"}, "body": "Why a lock here?", "path": "a.rs", "line": 3, "created_at": "2026-12-01T10:00:00Z"},
                {"id": 5, "user": {"login": "ann"}, "body": "Typo", "path": "b.rs", "line": 9, "created_at": "2026-12-01T10:30:00Z"},
                {"id": 2, "in_reply_to_id": 1, "user": {"login": "ann"}, "body": "Two writers.", "path": "a.rs", "line": 3, "created_at": "2026-12-01T11:00:00Z"},
                {"id": 4, "in_reply_to_id": 2, "user": {"login": "ann"}, "body": "Also the cache.", "path": "a.rs", "line": 3, "created_at": "2026-12-01T13:00:00Z"},
                {"id": 3, "in_reply_to_id": 1, "user": {"login": "me"}, "body": "Got it.", "path": "a.rs", "line": 3, "created_at": "2026-12-01T12:00:00Z"},
                {"id": 7, "in_reply_to_id": 6, "user": {"login": "cy"}, "body": "Answering a deleted comment", "path": "c.rs", "line": 1, "created_at": "2026-12-01T08:00:00Z"}]"#,
        )
        .unwrap();
        let all = merge_comments(thread, inline);
        let resolved = HashSet::from(["5".to_string()]);
        let threads = threads(&all, &resolved);
        let shape: Vec<(&str, Vec<&str>, bool)> = threads
            .iter()
            .map(|t| (t.root.id.as_str(), t.replies.iter().map(|r| r.id.as_str()).collect(), t.resolved))
            .collect();
        // Newest activity first; replies oldest first, a reply to a reply under the same root.
        assert_eq!(
            shape,
            vec![("1", vec!["2", "3", "4"], false), ("5", vec![], true), ("IC_1", vec![], false), ("7", vec![], false),]
        );
        assert_eq!(threads[0].last_at().unwrap().to_rfc3339(), "2026-12-01T13:00:00+00:00");
        assert_eq!(threads[0].comments().count(), 4);
    }

    #[test]
    fn a_reply_on_the_conversation_quotes_what_it_answers() {
        assert_eq!(
            quote_reply("Run the migration first.\n\nThen deploy.\n", " Done. "),
            "> Run the migration first.\n>\n> Then deploy.\n\nDone."
        );
    }

    #[test]
    fn a_reply_posted_in_a_thread_joins_it() {
        // What GitHub sends back for a reply.
        let posted: GhInline = serde_json::from_str(
            r#"{"id": 9, "in_reply_to_id": 1, "user": {"login": "me"}, "body": "Fixed in abc123.", "path": "a.rs",
                "line": 3, "original_line": 3, "subject_type": "line", "diff_hunk": "@@ -1 +1 @@\n-a\n+b",
                "created_at": "2026-12-02T10:00:00Z"}"#,
        )
        .unwrap();
        let root = PrComment { id: "1".into(), author: "ann".into(), body: "Why?".into(), ..Default::default() };
        let reply = posted.comment(Some(("ann".into(), "Why?".into())));
        assert_eq!(reply.in_reply_to.as_deref(), Some("1"));
        let t = threads(&[root, reply], &HashSet::new());
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].replies[0].body, "Fixed in abc123.");
    }

    #[test]
    fn reads_which_threads_are_resolved() {
        let answer: serde_json::Value = serde_json::from_str(
            r#"{"data": {"repository": {"pullRequest": {"reviewThreads": {"nodes": [
                {"isResolved": true, "comments": {"nodes": [{"databaseId": 11}]}},
                {"isResolved": false, "comments": {"nodes": [{"databaseId": 12}]}},
                {"isResolved": true, "comments": {"nodes": []}}]}}}}}"#,
        )
        .unwrap();
        assert_eq!(resolved_ids(&answer), HashSet::from(["11".to_string()]));
        assert!(resolved_ids(&serde_json::json!({"data": null})).is_empty());
    }

    #[test]
    fn each_comment_gets_its_authors_avatar_from_what_github_already_said() {
        let thread: GhThread = serde_json::from_str(
            r#"{"comments": [{"id": "IC_1", "author": {"login": "Ann"}, "body": "Thanks!", "createdAt": "2026-12-01T09:00:00Z"},
                             {"id": "IC_2", "author": {"login": "cy"}, "body": "Ship it", "createdAt": "2026-12-01T09:30:00Z"},
                             {"id": "IC_3", "author": {"login": "dee"}, "body": "Hm", "createdAt": "2026-12-01T09:40:00Z"}],
                "reviews": [{"id": "R_1", "author": {"login": "bot"}, "body": "", "state": "APPROVED", "submittedAt": "2026-12-01T10:00:00Z"}]}"#,
        )
        .unwrap();
        // REST's inline comments say what their author looks like.
        let inline: Vec<GhInline> = serde_json::from_str(
            r#"[{"id": 1, "user": {"login": "ann", "avatar_url": "https://avatars.githubusercontent.com/u/1?v=4"},
                 "body": "Why a lock here?", "path": "a.rs", "line": 3, "created_at": "2026-12-01T08:00:00Z"}]"#,
        )
        .unwrap();
        // So does the GraphQL call that asks which threads are resolved, for the others.
        let answer: serde_json::Value = serde_json::from_str(
            r#"{"data": {"repository": {"pullRequest": {"reviewThreads": {"nodes": []},
                "comments": {"nodes": [{"author": {"login": "cy", "avatarUrl": "https://avatars.githubusercontent.com/u/3?s=64&v=4"}},
                                       {"author": {"login": "dee", "avatarUrl": "https://elsewhere.io/dee.png"}},
                                       {"author": null}]},
                "reviews": {"nodes": [{"author": {"login": "bot", "avatarUrl": "https://avatars.githubusercontent.com/in/9?s=64&v=4"}}]}}}}}"#,
        )
        .unwrap();
        let known = avatars_in(&answer);
        assert_eq!(known.len(), 2, "only GitHub's avatar host: {known:?}");
        let mut all = merge_comments(thread, inline);
        add_avatars(&mut all, known);
        let avatar = |id: &str| all.iter().find(|c| c.id == id).and_then(|c| c.avatar.clone());
        assert_eq!(avatar("1").as_deref(), Some("https://avatars.githubusercontent.com/u/1?s=64&v=4"));
        assert_eq!(avatar("IC_1"), avatar("1"), "Ann's other comment, whatever the case of her login");
        assert_eq!(avatar("IC_2").as_deref(), Some("https://avatars.githubusercontent.com/u/3?s=64&v=4"));
        assert_eq!(avatar("R_1").as_deref(), Some("https://avatars.githubusercontent.com/in/9?s=64&v=4"));
        assert_eq!(avatar("IC_3"), None, "not GitHub's avatar host: the initial shows");
    }

    #[test]
    fn merges_every_comment_in_time_order() {
        let thread: GhThread = serde_json::from_str(
            r#"{"comments": [{"author": {"login": "Ann"}, "body": "Heads up: run the migration first.", "createdAt": "2026-01-01T10:00:00Z"},
                             {"author": {"login": "bob"}, "body": "LGTM", "createdAt": "2026-01-01T12:00:00Z"}],
                "reviews": [{"author": {"login": "ann"}, "body": "", "state": "COMMENTED", "submittedAt": "2026-01-01T11:00:00Z"},
                            {"author": {"login": "bob"}, "body": "", "state": "APPROVED", "submittedAt": "2026-01-01T13:00:00Z"}]}"#,
        )
        .unwrap();
        let inline: Vec<GhInline> = serde_json::from_str(
            r#"[{"user": {"login": "ann"}, "body": "Not sure about this lock.", "path": "src/a.rs", "line": null,
                 "original_line": 12, "created_at": "2026-01-01T11:00:00Z"}]"#,
        )
        .unwrap();
        let all = merge_comments(thread, inline);
        let places: Vec<(&str, &str)> = all.iter().map(|c| (c.author.as_str(), c.place.as_str())).collect();
        assert_eq!(
            places,
            vec![("Ann", "commented"), ("ann", "on src/a.rs:12"), ("bob", "commented"), ("bob", "approved")]
        );
        let mine = by_author("ann", all);
        assert_eq!(mine.len(), 2);
        assert_eq!(mine[1].body, "Not sure about this lock.");
    }

    #[test]
    fn your_pending_review_stays_out_of_the_conversation() {
        let answer = serde_json::json!({"data": {"repository": {"pullRequest": {"pending": {"nodes": [
            {"databaseId": 8, "viewerDidAuthor": true}, {"databaseId": 9, "viewerDidAuthor": false}
        ]}}}}});
        assert_eq!(pending_ids(&answer), HashSet::from([8]));
        assert!(pending_ids(&serde_json::json!({"data": null})).is_empty());

        let thread: GhThread = serde_json::from_str(
            r#"{"reviews": [{"author": {"login": "me"}, "body": "Draft so far", "state": "PENDING", "submittedAt": null},
                            {"author": {"login": "bob"}, "body": "Nice", "state": "COMMENTED", "submittedAt": "2026-01-01T13:00:00Z"}]}"#,
        )
        .unwrap();
        let all = merge_comments(thread, Vec::new());
        assert_eq!(all.iter().map(|c| c.author.as_str()).collect::<Vec<_>>(), ["bob"]);
        let c: GhInline =
            serde_json::from_str(r#"{"id": 5, "pull_request_review_id": 8, "body": "x", "path": "a.rs"}"#).unwrap();
        assert_eq!(c.pull_request_review_id, Some(8));
    }
}
