use std::collections::BTreeMap;
use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SourceKind {
    /// A GitHub PR found with `gh`.
    Gh,
    /// A remote branch ahead of the default branch (no GitHub needed).
    Git,
}

/// What the source (gh or git) says about a PR. Refreshed on every poll.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PrInfo {
    pub source: SourceKind,
    pub repo_path: PathBuf,
    pub repo_name: String,
    /// GitHub number, or None for branch-based PRs.
    pub number: Option<u64>,
    pub branch: String,
    pub base: String,
    pub head_sha: String,
    pub title: String,
    pub body: String,
    pub author: String,
    /// The author's GitHub avatar (see [`crate::avatars`]). Status checks bring it; `gh pr list` can't.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author_avatar: Option<String>,
    pub url: Option<String>,
    pub is_draft: bool,
    /// GitHub's review decision (APPROVED, CHANGES_REQUESTED, REVIEW_REQUIRED), if any.
    pub review_decision: Option<String>,
    /// Your latest review on GitHub, if you've submitted one.
    #[serde(default)]
    pub my_review: Option<MyReview>,
    /// GitHub asks you (directly, not through a team) to review this PR.
    /// Only these PRs are reviewed automatically.
    #[serde(default)]
    pub review_requested: bool,
    /// Where the PR sits in a stack of PRs that build on each other, if it's in one.
    #[serde(default)]
    pub stack: Option<StackPos>,
    /// CI, review requests and comments. Only your own PRs have it (see [`OwnStatus`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<OwnStatus>,
    /// Who spoke last. Only PRs you reviewed have it (see [`ReviewedStatus`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewed: Option<ReviewedStatus>,
}

/// A PR you reviewed, as gh lists it on each poll: when you last spoke on it, and when
/// anyone else did. Comments by others after both are news.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ReviewedStatus {
    /// Your latest review or comment.
    #[serde(default)]
    pub mine_at: Option<DateTime<Utc>>,
    /// When someone other than you last commented, replied in a thread, or reviewed with a comment.
    #[serde(default)]
    pub last_comment_at: Option<DateTime<Utc>>,
}

/// Why GitHub won't merge your PR as it stands, from its merge state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MergeBlock {
    /// The base branch's rules say no. [`BlockReason`]s say which.
    Blocked,
    /// It conflicts with the base branch.
    Conflicts,
}

/// Something GitHub is waiting on before it merges a blocked PR. GitHub doesn't say which
/// rule blocks it, so these are what the PR has that a rule could be waiting on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlockReason {
    /// Review threads nobody has resolved.
    Unresolved(usize),
    ReviewRequired,
    ChangesRequested,
    /// Required checks that haven't passed, by name.
    Checks(Vec<String>),
}

impl BlockReason {
    pub fn describe(&self) -> String {
        match self {
            BlockReason::Unresolved(1) => "1 unresolved conversation".into(),
            BlockReason::Unresolved(n) => format!("{n} unresolved conversations"),
            BlockReason::ReviewRequired => "it needs an approving review".into(),
            BlockReason::ChangesRequested => "changes were requested".into(),
            BlockReason::Checks(names) => format!("required checks haven't passed ({})", names.join(", ")),
        }
    }
}

/// Where CI stands on the PR's head commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ci {
    Pending,
    Passing,
    Failing,
}

impl Ci {
    pub fn describe(self) -> &'static str {
        match self {
            Ci::Pending => "CI running",
            Ci::Passing => "CI passing",
            Ci::Failing => "CI failing",
        }
    }
}

/// What gh says about one of your own PRs beyond the list, refreshed on every poll.
/// assist compares it with what you last saw ([`Seen`]) to tell you what changed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OwnStatus {
    /// None when the head commit has no checks.
    #[serde(default)]
    pub ci: Option<Ci>,
    /// The checks that failed, by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed_checks: Vec<String>,
    /// People and teams asked to review it who haven't yet.
    #[serde(default)]
    pub review_requests: usize,
    /// When someone other than you last commented or reviewed with a comment.
    #[serde(default)]
    pub last_comment_at: Option<DateTime<Utc>>,
    /// Why GitHub won't merge it, if it won't. None while GitHub is still working it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge_block: Option<MergeBlock>,
    /// What a blocked merge waits on. Empty when assist couldn't find out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub block_reasons: Vec<BlockReason>,
}

impl OwnStatus {
    /// Why GitHub won't merge it, in a sentence. None when GitHub would.
    pub fn merge_block_text(&self) -> Option<String> {
        Some(match self.merge_block? {
            MergeBlock::Conflicts => "It conflicts with the base branch, so GitHub can't merge it.".into(),
            MergeBlock::Blocked if self.block_reasons.is_empty() => {
                "GitHub is blocking the merge, and assist can't tell why. Check the PR on GitHub.".into()
            }
            MergeBlock::Blocked => {
                let reasons: Vec<String> = self.block_reasons.iter().map(BlockReason::describe).collect();
                format!("GitHub is blocking the merge: {}.", reasons.join("; "))
            }
        })
    }
}

/// What you had seen of your own PR when you last looked at it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Seen {
    pub head_sha: String,
    #[serde(default)]
    pub ci: Option<Ci>,
    #[serde(default)]
    pub review_decision: Option<String>,
    #[serde(default)]
    pub comment_at: Option<DateTime<Utc>>,
}

/// Where one of your own PRs stands. The PR list shows it in place of the review status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnState {
    /// A draft, or nobody is asked to review it.
    Idle,
    WaitingForReview,
    /// Someone commented since you last looked.
    NewComments,
    ChangesRequested,
    Approved,
}

impl OwnState {
    pub fn describe(self) -> &'static str {
        match self {
            OwnState::Idle => "idle",
            OwnState::WaitingForReview => "waiting for review",
            OwnState::NewComments => "new comments",
            OwnState::ChangesRequested => "changes requested",
            OwnState::Approved => "approved",
        }
    }
}

/// Something that changed on your own PR (or new comments on one you reviewed) since you
/// last looked, most urgent first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Attention {
    CiFailed,
    NewComments,
    /// GitHub's review decision moved, e.g. from none to approved.
    ReviewChanged {
        from: Option<String>,
        to: Option<String>,
    },
    CiPassed,
}

impl Attention {
    /// A few words for the PR list.
    pub fn short(&self) -> String {
        match self {
            Attention::CiFailed => "CI failed".into(),
            Attention::NewComments => "new comments".into(),
            Attention::ReviewChanged { to, .. } => decision_words(to.as_deref()).into(),
            Attention::CiPassed => "CI passed".into(),
        }
    }
}

/// GitHub's review decision in words.
pub fn decision_words(d: Option<&str>) -> &'static str {
    match d {
        Some("APPROVED") => "approved",
        Some("CHANGES_REQUESTED") => "changes requested",
        Some("REVIEW_REQUIRED") => "review required",
        _ => "no review decision",
    }
}

/// Numbers walkthrough items `W<first>`, `W<first + 1>`, … in their order.
fn renumber(items: &mut [WalkItem], first: usize) {
    for (n, it) in items.iter_mut().enumerate() {
        it.id = format!("W{}", first + n);
    }
}

/// A PR's place in a stack: GitHub's stacked PRs (`gh stack`), or PRs (or branches) that
/// build on each other's branches.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackPos {
    /// The same for every PR of one stack: GitHub's stack number, or the bottom branch.
    pub id: String,
    /// 1 is the bottom, the PR closest to the base branch. 0 when unknown.
    pub position: usize,
    /// How many open PRs the stack has. 0 when unknown.
    pub size: usize,
    /// The PR (`#12`) or branch this one sits on. None at the bottom.
    pub below: Option<String>,
    /// Every open PR of the stack, this one too, from the bottom up, including those assist
    /// doesn't keep. Empty in records saved before assist listed them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<StackMember>,
    /// The branch the bottom of the stack merges into, when the listing says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
}

/// One open PR of a stack, as the listing names it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackMember {
    /// `#12`, or the branch of a branch-based PR: what [`PrInfo::label`] says.
    pub label: String,
    /// Empty when the listing didn't say.
    #[serde(default)]
    pub title: String,
    /// Its place, as in [`StackPos::position`].
    pub position: usize,
}

impl StackPos {
    /// How the PR list and header put it, e.g. "stack 2/3 · on #12".
    pub fn describe(&self) -> String {
        let mut s = if self.position > 0 && self.size > 0 {
            format!("stack {}/{}", self.position, self.size)
        } else {
            "stacked".to_string()
        };
        if let Some(b) = &self.below {
            s.push_str(&format!(" · on {b}"));
        }
        s
    }
}

/// Where your latest review on GitHub stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MyReview {
    Approved,
    ChangesRequested,
    Commented,
    Dismissed,
    #[serde(other)]
    Other,
}

impl MyReview {
    pub fn parse(s: &str) -> Option<Self> {
        match serde_json::from_value(serde_json::Value::String(s.to_string())).ok()? {
            Self::Other => None,
            r => Some(r),
        }
    }

    /// How the PR list and header put it.
    pub fn describe(self) -> &'static str {
        match self {
            Self::Approved => "you approved",
            Self::ChangesRequested => "you requested changes",
            Self::Commented => "you commented",
            Self::Dismissed => "your review was dismissed",
            Self::Other => "you reviewed",
        }
    }
}

impl PrInfo {
    /// Where the PR stands on GitHub for you: your own review first, then the overall decision.
    pub fn remote_status(&self) -> Option<&'static str> {
        if let Some(r) = self.my_review {
            return Some(r.describe());
        }
        match self.review_decision.as_deref() {
            Some("APPROVED") => Some("approved"),
            Some("CHANGES_REQUESTED") => Some("changes requested"),
            _ => None,
        }
    }

    /// Approved, by you or by GitHub's review decision. These fold away in the PR list.
    /// (See docs/future.md: new commits on an approved PR should bring it back.)
    pub fn is_approved(&self) -> bool {
        self.my_review == Some(MyReview::Approved) || self.review_decision.as_deref() == Some("APPROVED")
    }

    pub fn key(&self) -> String {
        let id = match self.number {
            Some(n) => format!("pr-{n}"),
            None => format!("br-{}", self.branch.replace('/', "_")),
        };
        format!("{}__{}", self.repo_name.replace('/', "_"), id)
    }

    pub fn label(&self) -> String {
        match self.number {
            Some(n) => format!("#{n}"),
            None => self.branch.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ReviewStatus {
    #[default]
    NotReviewed,
    Queued,
    Reviewing,
    Reviewed,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ItemStatus {
    #[default]
    Open,
    Resolved,
    Dismissed,
}

/// What kind of finding a walkthrough item is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    /// Wrong, or breaks something.
    #[default]
    Issue,
    /// Probably right, but could break something the diff doesn't show.
    Risk,
    /// Needs an answer from the author.
    Question,
    /// A stop on the change's core flow: how it works at this point. Not a finding.
    Step,
    /// Older reviews also made notes; anything else lands here too.
    #[serde(other)]
    Note,
}

impl ItemKind {
    pub fn parse(s: &str) -> Self {
        serde_json::from_value(serde_json::Value::String(s.trim().to_lowercase())).unwrap_or(Self::Note)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Issue => "issue",
            Self::Risk => "risk",
            Self::Question => "question",
            Self::Step => "step",
            Self::Note => "note",
        }
    }

    /// Something to act on or decide, as opposed to a step that shows how the change works.
    pub fn is_finding(self) -> bool {
        self != Self::Step
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WalkItem {
    pub id: String,
    /// One short line: the finding.
    pub title: String,
    /// One to three sentences. Kept short on purpose: the ask box is for depth.
    pub detail: String,
    pub kind: ItemKind,
    pub file: String,
    pub line_start: usize,
    pub line_end: usize,
    /// Why this item comes at this point in the walkthrough.
    pub order_reason: String,
    #[serde(default)]
    pub status: ItemStatus,
}

/// One step of how a PR works, in the order the code runs, with where it happens.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HowStep {
    pub text: String,
    /// The file the step happens in, as in the diff. Empty when it isn't one place.
    #[serde(default)]
    pub file: String,
    /// The step's first line in that file, in the new version. 0 when there is none.
    #[serde(default)]
    pub line: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Review {
    pub head_sha: String,
    /// The PR's title as Review Assist would write it, from the code rather than the author's text.
    #[serde(alias = "ideal_title")]
    pub title: String,
    /// The PR's description as Review Assist would write it (Markdown), without the author's notes.
    #[serde(alias = "ideal_description")]
    pub description: String,
    /// What the author told reviewers (warnings, requests, known issues), word for word,
    /// from the description and their comments.
    #[serde(default)]
    pub author_notes: Vec<String>,
    pub walkthrough: Vec<WalkItem>,
    /// Detailed summary for the review session: what changed, how it affects the rest of the app.
    pub agent_summary: String,
    pub overall: String,
    /// What the PR does, in one or two sentences a newcomer understands; for a stacked PR,
    /// its part in the stack. The Overview's first answer. Empty in reviews made before it
    /// was asked for, which show `overall` instead.
    #[serde(default)]
    pub part: String,
    /// How the change works, step by step in the order the code runs.
    #[serde(default)]
    pub how: Vec<HowStep>,
    /// What the change touches: services, data, users, config, size. Short phrases.
    #[serde(default)]
    pub touches: Vec<String>,
    /// Whether it should merge, and on what condition.
    #[serde(default)]
    pub merge: String,
    /// For a stacked PR: what the whole stack does, in one sentence. Empty otherwise.
    #[serde(default)]
    pub stack_goal: String,
    /// For a stacked PR: a name for the stack of two or three words ("Chirp narration").
    #[serde(default)]
    pub stack_name: String,
    /// The Review Assist session that made the review. Escalations resume it.
    #[serde(alias = "smart_session_id")]
    pub assist_session_id: String,
    pub cost_usd: f64,
    pub created_at: DateTime<Utc>,
    /// The checkout the review ran in. Its sessions can only be resumed from there.
    /// None for reviews made before per-commit worktrees (they ran in the legacy folder).
    #[serde(default)]
    pub worktree: Option<PathBuf>,
}

impl Review {
    /// The Overview's first answer: what the PR does (its part, for a stacked PR). Reviews
    /// made before that was asked for give their verdict instead.
    pub fn lede(&self) -> &str {
        if self.part.trim().is_empty() { &self.overall } else { &self.part }
    }
}

/// Where a walkthrough goes on after item `id` is handled: the first open item after it,
/// or else the first open item before it.
pub fn next_open_after(items: &[WalkItem], id: &str) -> Option<usize> {
    let at = items.iter().position(|i| i.id.eq_ignore_ascii_case(id))?;
    let open = |ix: &usize| items[*ix].status == ItemStatus::Open;
    (at + 1..items.len()).find(open).or_else(|| (0..at).find(open))
}

/// What a [`Round`] walks through.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoundKind {
    /// The commits pushed since the walkthrough before it.
    #[default]
    NewCommits,
    /// A whole review that a later full review replaced, kept so its walkthrough isn't lost.
    EarlierReview,
}

/// A walkthrough besides the review's own: most often of the commits pushed after the last
/// walkthrough, so you see what changed without losing the walkthrough you read.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Round {
    #[serde(default)]
    pub kind: RoundKind,
    /// The head the walkthrough before this one was made for.
    #[serde(default)]
    pub since_sha: String,
    /// Where the changes this round read start: `since_sha`, or the PR's new merge base
    /// when the branch was rebased or force-pushed.
    #[serde(default)]
    pub base_sha: String,
    pub head_sha: String,
    /// Commits in `base_sha..head_sha`.
    #[serde(default)]
    pub commits: usize,
    /// `since_sha` isn't an ancestor of `head_sha`: the branch was rebased or force-pushed,
    /// so the round compared the PR's commits before and after instead of diffing the heads.
    #[serde(default)]
    pub rewritten: bool,
    pub walkthrough: Vec<WalkItem>,
    /// Two or three sentences on what the new commits do.
    pub overall: String,
    /// Briefing on the new commits for the review session.
    #[serde(default)]
    pub agent_summary: String,
    /// Whether the new commits might change the reviewer's last review: new behavior, a fix
    /// to something they flagged, a new problem. False for CI, lint, test and comment fixes
    /// and rebases. None in rounds made before it was asked, which count as significant.
    #[serde(default)]
    pub significant: Option<bool>,
    /// For a significant round: how to look at it, e.g. which items to read again.
    #[serde(default)]
    pub how_to_look: String,
    /// The Review Assist session that made it: the review's own, resumed, or a new one.
    #[serde(default)]
    pub assist_session_id: String,
    #[serde(default)]
    pub cost_usd: f64,
    pub created_at: DateTime<Utc>,
    /// The checkout its session ran in (see [`Review::worktree`]).
    #[serde(default)]
    pub worktree: Option<PathBuf>,
}

impl Round {
    /// A full review, kept as a round once a new full review replaces it.
    fn earlier_review(r: Review) -> Self {
        Self {
            kind: RoundKind::EarlierReview,
            since_sha: String::new(),
            base_sha: String::new(),
            head_sha: r.head_sha,
            commits: 0,
            rewritten: false,
            walkthrough: r.walkthrough,
            overall: r.overall,
            agent_summary: r.agent_summary,
            assist_session_id: r.assist_session_id,
            cost_usd: r.cost_usd,
            created_at: r.created_at,
            worktree: r.worktree,
            ..Default::default()
        }
    }

    /// Whether the round might change the reviewer's last review. The model's word for it,
    /// except that a round with an open issue, risk or question always counts. Rounds made
    /// before the model was asked count too.
    pub fn needs_attention(&self) -> bool {
        let flags = self.walkthrough.iter().any(|i| {
            matches!(i.kind, ItemKind::Issue | ItemKind::Risk | ItemKind::Question) && i.status == ItemStatus::Open
        });
        self.significant.unwrap_or(true) || flags
    }

    /// What the round covers, e.g. "3 commits since abc1234", or "rebased since abc1234".
    pub fn describe(&self) -> String {
        let since = short_sha(&self.since_sha);
        match (self.rewritten, self.commits) {
            (true, _) => format!("rebased since {since}"),
            (false, 1) => format!("1 commit since {since}"),
            (false, n) => format!("{n} commits since {since}"),
        }
    }
}

/// The first seven characters of a commit id, as git shows them.
pub fn short_sha(sha: &str) -> &str {
    &sha[..sha.len().min(7)]
}

/// One of a PR's walkthroughs: the review's own, or a round (by index in `PrRecord::rounds`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Walk {
    Review,
    Round(usize),
}

/// "today", "yesterday", or the date, for when a walkthrough was made.
pub fn day_label(at: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let (day, today) = (at.with_timezone(&chrono::Local).date_naive(), now.with_timezone(&chrono::Local).date_naive());
    match (today - day).num_days() {
        0 => "today".into(),
        1 => "yesterday".into(),
        _ => day.format("%b %-d").to_string(),
    }
}

/// A review that has been started but hasn't come back yet. Saved before the
/// `claude` process starts, so a review cut off by quitting (or a crash) can be picked up
/// from its session on the next launch instead of being lost.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PendingReview {
    pub session_id: String,
    pub head_sha: String,
    pub started_at: DateTime<Utc>,
    /// Every PR of the joint review this one is part of (see `agent::review_joint`), by
    /// key, this one included. Empty for a review of this PR alone. A joint review cut
    /// off by quitting starts over, together, instead of resuming.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub joint: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    User,
    Assistant,
    /// Review Assist's answer when the session escalated a question to it.
    #[serde(alias = "Smart")]
    Assist,
    Note,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChatMsg {
    pub role: Role,
    pub text: String,
    /// Where the question was asked from, e.g. "Walkthrough 3: Missing null check".
    pub context: Option<String>,
    pub at: DateTime<Utc>,
    /// What Claude tried to run while writing this answer and wasn't allowed to.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub denied: Vec<String>,
}

impl ChatMsg {
    pub fn new(role: Role, text: impl Into<String>, context: Option<String>) -> Self {
        Self { role, text: text.into(), context, at: Utc::now(), denied: Vec::new() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActionStatus {
    Pending,
    Applied,
    Rejected,
    Failed,
}

/// What an action does. Stored and sent to the session as snake_case strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionKind {
    Approve,
    RequestChanges,
    Comment,
    /// A comment on lines of the diff, put in your draft review (see [`DraftComment`]).
    LineComment,
    SetTitle,
    SetDescription,
    ResolveItem,
    DismissItem,
    ReopenItem,
    /// A kind this build doesn't know (from the session, or a newer assist). Never applied.
    #[serde(other)]
    Unknown,
}

impl ActionKind {
    /// Parses what the session sent. Unknown names become [`ActionKind::Unknown`].
    pub fn parse(s: &str) -> Self {
        serde_json::from_value(serde_json::Value::String(s.trim().to_string())).unwrap_or(Self::Unknown)
    }

    /// Actions that change something on GitHub need a click to confirm.
    pub fn is_remote(self) -> bool {
        matches!(self, Self::Approve | Self::RequestChanges | Self::Comment | Self::SetTitle | Self::SetDescription)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PrAction {
    pub id: String,
    pub kind: ActionKind,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub item_id: String,
    /// The lines a [`ActionKind::LineComment`] goes on, as the session gave them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<LineRef>,
    pub status: ActionStatus,
    #[serde(default)]
    pub error: String,
    pub at: DateTime<Utc>,
    /// The walkthrough item whose Ask box the question came from, so a line comment the
    /// session adds shows under that item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_item: Option<String>,
}

impl PrAction {
    pub fn new(kind: ActionKind, body: String, item_id: String) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            kind,
            body,
            item_id,
            lines: None,
            status: ActionStatus::Pending,
            error: String::new(),
            at: Utc::now(),
            from_item: None,
        }
    }

    pub fn is_remote(&self) -> bool {
        self.kind.is_remote()
    }

    pub fn describe(&self) -> String {
        let short = |s: &str| {
            let s = s.trim().replace('\n', " ");
            if s.chars().count() > 90 { format!("{}…", s.chars().take(90).collect::<String>()) } else { s }
        };
        match self.kind {
            ActionKind::Approve => format!(
                "Approve PR{}",
                if self.body.is_empty() { String::new() } else { format!(": {}", short(&self.body)) }
            ),
            ActionKind::RequestChanges => format!("Request changes: {}", short(&self.body)),
            ActionKind::Comment => format!("Comment: {}", short(&self.body)),
            ActionKind::LineComment => match self.lines.as_ref().filter(|l| !l.path.trim().is_empty()) {
                Some(l) => format!("Line comment on {}: {}", l.place(), short(&self.body)),
                None => format!("Line comment: {}", short(&self.body)),
            },
            ActionKind::SetTitle => format!("Set title: {}", short(&self.body)),
            ActionKind::SetDescription => "Replace the PR description".into(),
            ActionKind::ResolveItem => format!("Resolve walkthrough item {}", self.item_id),
            ActionKind::DismissItem => format!("Dismiss walkthrough item {}", self.item_id),
            ActionKind::ReopenItem => format!("Reopen walkthrough item {}", self.item_id),
            ActionKind::Unknown => format!("Unknown action {}", short(&self.body)),
        }
    }
}

/// Lines of one side of a file in the PR's diff.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LineRef {
    pub path: String,
    pub start: usize,
    pub end: usize,
    /// The new version of the file (GitHub's right side); otherwise the old one.
    pub modified: bool,
    /// The code on those lines, as the diff shows it.
    #[serde(default)]
    pub code: String,
}

impl LineRef {
    /// The whole file, for a comment on the file rather than on lines of it.
    pub fn file(path: impl Into<String>) -> Self {
        Self { path: path.into(), start: 0, end: 0, modified: true, code: String::new() }
    }

    /// True for the whole file (no lines).
    pub fn is_file(&self) -> bool {
        self.start == 0
    }

    pub fn place(&self) -> String {
        let side = if self.modified { "" } else { " (old version)" };
        if self.is_file() {
            self.path.clone()
        } else if self.start == self.end {
            format!("{}:{}{side}", self.path, self.start)
        } else {
            format!("{}:{}-{}{side}", self.path, self.start, self.end)
        }
    }
}

/// A comment in your review: on lines of the diff, on a whole file, or a reply in a thread
/// already on GitHub. It sits on your pending review on GitHub (shown there as "Pending")
/// until the review is submitted.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DraftComment {
    pub id: String,
    /// Where it goes; no lines (see [`LineRef::is_file`]) for a comment on the whole file.
    /// For a reply, the place of the thread it answers.
    pub lines: LineRef,
    pub body: String,
    /// The PR head the line numbers belong to.
    pub head_sha: String,
    /// The walkthrough item it was written from (in its snippet or through its Ask box).
    /// Only that item shows it; the Files and Review tabs show every comment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    /// A reply in a thread already on GitHub, instead of a thread of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<ReplyTo>,
    /// The comment on your pending review on GitHub, once it's there. None for one that
    /// hasn't gone up yet (written offline, or kept by an assist from before pending reviews).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github: Option<GithubComment>,
    /// Why the last try to put it on GitHub failed (a line outside the diff, say).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
}

impl DraftComment {
    pub fn new(lines: LineRef, body: String, head_sha: String, item: Option<String>) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            lines,
            body,
            head_sha,
            item,
            reply_to: None,
            github: None,
            error: String::new(),
        }
    }

    /// GitHub doesn't have it as it reads now: it isn't there yet, or it was edited since.
    pub fn needs_push(&self) -> bool {
        self.github.as_ref().is_none_or(|g| g.body != self.body)
    }

    /// "Reply to ann on src/a.rs:3", "src/a.rs:3" or "src/a.rs".
    pub fn place(&self) -> String {
        match &self.reply_to {
            Some(r) if r.author.is_empty() => format!("Reply on {}", self.lines.place()),
            Some(r) => format!("Reply to {} on {}", r.author, self.lines.place()),
            None => self.lines.place(),
        }
    }
}

/// The thread a reply goes in: GitHub's id (number) of its first comment, and who wrote it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ReplyTo {
    pub comment: String,
    #[serde(default)]
    pub author: String,
}

/// A draft comment as it is on GitHub: its node id, and the text GitHub has.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GithubComment {
    pub id: String,
    #[serde(default)]
    pub body: String,
}

/// A draft reply or comment the review session proposed in the chat, as you left it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ReplyCard {
    /// The text as you edited it; empty while it's the text proposed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub body: String,
    #[serde(default)]
    pub state: CardState,
    /// Why the last try to post it failed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
    /// The comment it became in your draft review, when it went on your pending review.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<String>,
}

impl ReplyCard {
    /// The card of the `n`th draft in the chat message written at `at`.
    pub fn id(at: DateTime<Utc>, n: usize) -> String {
        format!("{}-{n}", at.timestamp_millis())
    }
}

/// Where a proposed draft stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardState {
    /// Waiting for you to post or discard it.
    #[default]
    Open,
    /// Posted on GitHub.
    Posted,
    /// On your pending review, to go out with it.
    Pending,
    Discarded,
}

/// Your review as you write it in the Review tab, until you submit it. Its comments live
/// on your pending review on GitHub too, so you can finish it here or on github.com.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ReviewDraft {
    #[serde(default)]
    pub comments: Vec<DraftComment>,
    /// The review's own comment.
    #[serde(default)]
    pub body: String,
    /// GitHub's node id of your pending review, once there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github_review: Option<String>,
    /// Pending comments you removed in assist that are still on GitHub, by node id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub to_delete: Vec<String>,
}

impl ReviewDraft {
    pub fn is_empty(&self) -> bool {
        self.comments.is_empty() && self.body.trim().is_empty()
    }

    /// Something here isn't on GitHub yet: a new or edited comment, or a removal.
    pub fn needs_push(&self) -> bool {
        !self.to_delete.is_empty() || self.comments.iter().any(DraftComment::needs_push)
    }

    /// Removes a comment, and remembers to delete it on GitHub if it's there.
    pub fn remove(&mut self, id: &str) {
        let gone = self.comments.iter().filter(|c| c.id == id).filter_map(|c| c.github.as_ref()).map(|g| g.id.clone());
        let gone: Vec<String> = gone.collect();
        self.comments.retain(|c| c.id != id);
        self.to_delete.extend(gone);
    }

    /// The replies in your review to the thread `root` (its first comment's id) starts.
    pub fn replies_to<'a>(&'a self, root: &'a str) -> impl Iterator<Item = &'a DraftComment> {
        self.comments.iter().filter(move |c| c.reply_to.as_ref().is_some_and(|r| r.comment == root))
    }

    /// The line comments written from one walkthrough item, whatever lines they're on.
    pub fn written_from<'a>(&'a self, item_id: &'a str) -> impl Iterator<Item = &'a DraftComment> {
        self.comments.iter().filter(move |c| c.item.as_deref() == Some(item_id))
    }
}

/// What you typed on a PR but haven't sent or added yet, so a restart doesn't lose it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Unsent {
    /// The chat box.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub chat: String,
    /// Each walkthrough item's Ask box, by item id.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub items: std::collections::BTreeMap<String, String>,
    /// The composer under picked lines, while it's open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub composer: Option<UnsentComposer>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UnsentComposer {
    /// The walkthrough item whose snippet it's under; None for the Files tab.
    #[serde(default)]
    pub item: Option<String>,
    pub lines: LineRef,
    #[serde(default)]
    pub body: String,
    /// The draft comment it was editing.
    #[serde(default)]
    pub editing: Option<String>,
}

impl Unsent {
    pub fn is_empty(&self) -> bool {
        self.chat.trim().is_empty()
            && self.items.values().all(|t| t.trim().is_empty())
            && self.composer.as_ref().is_none_or(|c| c.body.trim().is_empty())
    }

    /// Keeps `text` for an item's Ask box, or forgets it when empty.
    pub fn set_item(&mut self, id: &str, text: String) {
        if text.is_empty() {
            self.items.remove(id);
        } else {
            self.items.insert(id.to_string(), text);
        }
    }
}

/// How a review you submit counts on GitHub.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReviewEvent {
    Comment,
    RequestChanges,
    Approve,
}

impl ReviewEvent {
    pub const ALL: [ReviewEvent; 3] = [ReviewEvent::Comment, ReviewEvent::RequestChanges, ReviewEvent::Approve];

    /// The name GitHub's API uses.
    pub fn api(self) -> &'static str {
        match self {
            ReviewEvent::Comment => "COMMENT",
            ReviewEvent::RequestChanges => "REQUEST_CHANGES",
            ReviewEvent::Approve => "APPROVE",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ReviewEvent::Comment => "Comment",
            ReviewEvent::RequestChanges => "Request changes",
            ReviewEvent::Approve => "Approve",
        }
    }

    pub fn action_kind(self) -> ActionKind {
        match self {
            ReviewEvent::Comment => ActionKind::Comment,
            ReviewEvent::RequestChanges => ActionKind::RequestChanges,
            ReviewEvent::Approve => ActionKind::Approve,
        }
    }

    /// Why the draft can't be submitted this way, if it can't. GitHub's own rules.
    pub fn refusal(self, draft: &ReviewDraft, own_pr: bool) -> Option<&'static str> {
        let has_body = !draft.body.trim().is_empty();
        match self {
            ReviewEvent::Approve | ReviewEvent::RequestChanges if own_pr => {
                Some("GitHub doesn't let you approve or request changes on your own PR.")
            }
            ReviewEvent::RequestChanges if !has_body => Some("Write a comment that says what to change."),
            ReviewEvent::Comment if !has_body && draft.comments.is_empty() => {
                Some("Write a comment or add line comments first.")
            }
            _ => None,
        }
    }
}

/// Everything assist keeps about one PR. Stored as one JSON file.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PrRecord {
    pub info: PrInfo,
    pub first_seen: DateTime<Utc>,
    #[serde(default)]
    pub status: ReviewStatus,
    #[serde(default)]
    pub status_note: String,
    pub review: Option<Review>,
    /// Walkthroughs besides the review's own, oldest first: of commits pushed after it, and
    /// earlier full reviews it replaced. Item ids are unique across the review and every round.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rounds: Vec<Round>,
    /// The single review session (fast model) for this PR. All questions go here.
    pub session_id: Option<String>,
    #[serde(default)]
    pub session_started: bool,
    #[serde(default)]
    pub chat: Vec<ChatMsg>,
    #[serde(default)]
    pub actions: Vec<PrAction>,
    /// Gone from the open list and confirmed closed without merging. Kept in case it reopens.
    /// (Merged PRs are deleted outright, see `cleanup`.)
    #[serde(default)]
    pub closed: bool,
    #[serde(default)]
    pub unseen: bool,
    /// Things that happened in the app since the session's last turn (button clicks, gh results).
    #[serde(default)]
    pub session_notes: Vec<String>,
    /// assist keeps data on disk (record, diffs, worktree) only for PRs that asked for
    /// your review or that you opened. Everything else lives in memory while listed.
    #[serde(default)]
    pub kept: bool,
    #[serde(default)]
    pub pending_review: Option<PendingReview>,
    /// Your review in progress: line comments and the final comment.
    #[serde(default)]
    pub draft: ReviewDraft,
    /// Text typed but not yet sent or added.
    #[serde(default, skip_serializing_if = "Unsent::is_empty")]
    pub unsent: Unsent,
    /// The draft replies and comments the review session proposed in the chat, as you
    /// left them, by card id (see [`ReplyCard::id`]). A card not here is untouched.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub reply_cards: BTreeMap<String, ReplyCard>,
    /// Your own PR as you last saw it. None until assist first sees it as yours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<Seen>,
    /// Babysit on your own PR: CI kept green by Claude (see `babysit`). Kept after it stops,
    /// so you see why, until you dismiss it or start it again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub babysit: Option<crate::babysit::Babysit>,
    /// Format of the record (see `store::FORMAT`). A record written by a newer assist is
    /// shown but never saved, so this build can't undo what it doesn't understand.
    #[serde(default)]
    pub format: u32,
    /// Fields this build doesn't know (written by a newer assist), kept when it saves.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
    #[serde(skip)]
    pub read_only: bool,
}

/// A place in a list as a word: "1st", "2nd", "3rd", "4th", "11th", "12th", "21st".
pub fn ordinal(n: usize) -> String {
    let suffix = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

/// What happened on a reviewed PR since its review, for the top of the Overview.
#[derive(Debug)]
pub enum SinceReview<'a> {
    /// Nothing walked through since the review.
    Nothing,
    /// New commits were walked through, but none of them needs the reviewer's attention:
    /// CI, lint or test fixes, rebases.
    Quiet,
    /// The rounds since the review that might change it, oldest first.
    Changed(Vec<&'a Round>),
}

impl PrRecord {
    /// Where the PR's review stands, in a few words: "Not reviewed", "Reviewing…",
    /// "Reviewed, no findings", "Reviewed · 1 issue, 2 risks". Counts open findings of the
    /// review and the walkthroughs after it.
    pub fn review_state(&self) -> String {
        if matches!(self.status, ReviewStatus::Reviewing | ReviewStatus::Queued) {
            return "Reviewing…".into();
        }
        if self.review.is_none() {
            return "Not reviewed".into();
        }
        let open: Vec<&WalkItem> = self.current_items().filter(|i| i.status == ItemStatus::Open).collect();
        let mut parts = Vec::new();
        for (kind, word) in [(ItemKind::Issue, "issue"), (ItemKind::Risk, "risk"), (ItemKind::Question, "question")] {
            let n = open.iter().filter(|i| i.kind == kind).count();
            if n > 0 {
                parts.push(format!("{n} {word}{}", if n == 1 { "" } else { "s" }));
            }
        }
        if parts.is_empty() { "Reviewed, no findings".into() } else { format!("Reviewed · {}", parts.join(", ")) }
    }

    /// See [`SinceReview`]. Only walkthroughs of new commits count, not earlier reviews.
    pub fn since_review(&self) -> SinceReview<'_> {
        let rounds: Vec<&Round> =
            self.follow_ups().map(|(_, r)| r).filter(|r| r.kind == RoundKind::NewCommits).collect();
        if rounds.is_empty() {
            return SinceReview::Nothing;
        }
        let changed: Vec<&Round> = rounds.into_iter().filter(|r| r.needs_attention()).collect();
        if changed.is_empty() { SinceReview::Quiet } else { SinceReview::Changed(changed) }
    }

    pub fn new(info: PrInfo) -> Self {
        Self {
            info,
            first_seen: Utc::now(),
            status: ReviewStatus::NotReviewed,
            status_note: String::new(),
            review: None,
            rounds: Vec::new(),
            session_id: None,
            session_started: false,
            chat: Vec::new(),
            actions: Vec::new(),
            closed: false,
            unseen: true,
            session_notes: Vec::new(),
            kept: false,
            pending_review: None,
            draft: ReviewDraft::default(),
            unsent: Unsent::default(),
            reply_cards: BTreeMap::new(),
            seen: None,
            babysit: None,
            format: crate::store::FORMAT,
            extra: Default::default(),
            read_only: false,
        }
    }

    /// True when the record holds something of yours: a review, a chat, actions or a draft.
    pub fn has_work(&self) -> bool {
        self.review.is_some()
            || !self.chat.is_empty()
            || !self.actions.is_empty()
            || !self.draft.is_empty()
            || !self.unsent.is_empty()
    }

    /// Open findings: what's still "to look at", in the review and the rounds after it.
    /// Steps of the walkthrough don't count.
    pub fn open_items(&self) -> usize {
        self.current_items().filter(|i| i.kind.is_finding() && i.status == ItemStatus::Open).count()
    }

    /// The latest head has no walkthrough yet: new commits came in after the last one.
    pub fn is_stale(&self) -> bool {
        self.reviewed_head().is_some_and(|h| h != self.info.head_sha)
    }

    /// The head of the latest walkthrough: the review's, or the newest round's after it.
    pub fn reviewed_head(&self) -> Option<&str> {
        Some(self.walk_head(self.latest_walk()?))
    }

    /// Rounds made after the current review, oldest first. Rounds before it belong to
    /// reviews it replaced.
    pub fn follow_ups(&self) -> impl Iterator<Item = (usize, &Round)> {
        let since = self.review.as_ref().map(|r| r.created_at);
        self.rounds.iter().enumerate().filter(move |(_, r)| since.is_some_and(|s| r.created_at > s))
    }

    /// Every walkthrough, newest first. Empty before the first review.
    pub fn walks(&self) -> Vec<Walk> {
        if self.review.is_none() {
            return Vec::new();
        }
        let mut out: Vec<Walk> = (0..self.rounds.len()).map(Walk::Round).collect();
        out.push(Walk::Review);
        out.sort_by_key(|w| std::cmp::Reverse(self.walk_created(*w)));
        out
    }

    /// The review and the rounds after it, newest first.
    pub fn current_walks(&self) -> Vec<Walk> {
        let mut out: Vec<Walk> = self.follow_ups().map(|(i, _)| Walk::Round(i)).collect();
        out.reverse();
        out.extend(self.review.as_ref().map(|_| Walk::Review));
        out
    }

    /// The walkthrough the Walkthrough tab opens on: the newest of the review and its follow-ups.
    pub fn latest_walk(&self) -> Option<Walk> {
        self.review.as_ref()?;
        Some(self.follow_ups().last().map_or(Walk::Review, |(i, _)| Walk::Round(i)))
    }

    pub fn walk_items(&self, w: Walk) -> &[WalkItem] {
        match w {
            Walk::Review => self.review.as_ref().map(|r| r.walkthrough.as_slice()).unwrap_or_default(),
            Walk::Round(i) => self.rounds.get(i).map(|r| r.walkthrough.as_slice()).unwrap_or_default(),
        }
    }

    fn walk_head(&self, w: Walk) -> &str {
        match w {
            Walk::Review => self.review.as_ref().map(|r| r.head_sha.as_str()).unwrap_or_default(),
            Walk::Round(i) => self.rounds.get(i).map(|r| r.head_sha.as_str()).unwrap_or_default(),
        }
    }

    fn walk_created(&self, w: Walk) -> Option<DateTime<Utc>> {
        match w {
            Walk::Review => self.review.as_ref().map(|r| r.created_at),
            Walk::Round(i) => self.rounds.get(i).map(|r| r.created_at),
        }
    }

    /// How the walkthrough picker names `w`, e.g. "New commits · 3 commits since abc1234 · today".
    pub fn walk_label(&self, w: Walk, now: DateTime<Utc>) -> String {
        let day = self.walk_created(w).map(|t| day_label(t, now)).unwrap_or_default();
        match w {
            Walk::Review if self.rounds.iter().any(|r| r.kind == RoundKind::EarlierReview) => format!("Review · {day}"),
            Walk::Review => format!("Original review · {day}"),
            Walk::Round(i) => match self.rounds.get(i) {
                Some(r) if r.kind == RoundKind::NewCommits => format!("New commits · {} · {day}", r.describe()),
                _ => format!("Earlier review · {day}"),
            },
        }
    }

    /// Items of the review and the rounds after it: the walkthroughs that are current.
    pub fn current_items(&self) -> impl Iterator<Item = &WalkItem> {
        let review = self.review.iter().flat_map(|r| r.walkthrough.iter());
        review.chain(self.follow_ups().flat_map(|(_, r)| r.walkthrough.iter()))
    }

    /// The walkthrough item with this id (as the session writes it, any case), in any walkthrough.
    pub fn item(&self, id: &str) -> Option<&WalkItem> {
        let id = id.trim();
        let review = self.review.iter().flat_map(|r| r.walkthrough.iter());
        review.chain(self.rounds.iter().flat_map(|r| r.walkthrough.iter())).find(|i| i.id.eq_ignore_ascii_case(id))
    }

    pub fn item_mut(&mut self, id: &str) -> Option<&mut WalkItem> {
        let id = id.trim();
        let review = self.review.iter_mut().flat_map(|r| r.walkthrough.iter_mut());
        review
            .chain(self.rounds.iter_mut().flat_map(|r| r.walkthrough.iter_mut()))
            .find(|i| i.id.eq_ignore_ascii_case(id))
    }

    /// The number the next new item gets, so ids stay unique across walkthroughs (`W<n>`).
    fn next_item_number(&self) -> usize {
        let review = self.review.iter().flat_map(|r| r.walkthrough.iter());
        review
            .chain(self.rounds.iter().flat_map(|r| r.walkthrough.iter()))
            .filter_map(|i| i.id.trim_start_matches(['W', 'w']).parse::<usize>().ok())
            .max()
            .map_or(1, |n| n + 1)
    }

    /// Takes a new full review. The one it replaces, if any, is kept as an earlier
    /// walkthrough, and the new items are numbered after every item so far.
    pub fn set_review(&mut self, mut review: Review) {
        renumber(&mut review.walkthrough, self.next_item_number());
        if let Some(old) = self.review.take() {
            self.rounds.push(Round::earlier_review(old));
            self.rounds.sort_by_key(|r| r.created_at);
        }
        self.review = Some(review);
    }

    /// Adds a walkthrough of new commits, its items numbered after every item so far.
    pub fn add_round(&mut self, mut round: Round) {
        renumber(&mut round.walkthrough, self.next_item_number());
        self.rounds.push(round);
    }

    /// The Review Assist sessions a walkthrough of new commits can resume, newest first,
    /// with the checkout each ran in (None: the legacy folder). The caller takes the first
    /// that Claude Code still has.
    pub fn assist_sessions(&self) -> Vec<(String, Option<PathBuf>)> {
        let mut out: Vec<(String, Option<PathBuf>)> =
            self.review.iter().map(|r| (r.assist_session_id.clone(), r.worktree.clone())).collect();
        out.extend(self.follow_ups().map(|(_, r)| (r.assist_session_id.clone(), r.worktree.clone())));
        out.reverse();
        out.dedup_by(|a, b| a.0 == b.0);
        out.retain(|(s, _)| !s.is_empty());
        out
    }

    /// The PR as it is now, to compare with later. Only your own PRs and those you
    /// reviewed have one.
    fn now_seen(&self) -> Option<Seen> {
        let (ci, comment_at) = match (&self.info.own, &self.info.reviewed) {
            (Some(own), _) => (own.ci, own.last_comment_at),
            (None, Some(r)) => (None, r.last_comment_at),
            (None, None) => return None,
        };
        Some(Seen {
            head_sha: self.info.head_sha.clone(),
            ci,
            review_decision: self.info.review_decision.clone(),
            comment_at,
        })
    }

    /// Comments by others up to this time are not news: what you saw when you last looked
    /// and, on a PR you reviewed, your own latest review or comment (you answered after them).
    pub fn comments_seen_until(&self) -> Option<DateTime<Utc>> {
        let seen = self.seen.as_ref().and_then(|s| s.comment_at);
        match &self.info.reviewed {
            Some(r) if self.info.own.is_none() => seen.max(r.mine_at),
            _ => seen,
        }
    }

    /// Takes the PR as it is now as seen. Returns true when that changed anything.
    pub fn mark_seen(&mut self) -> bool {
        let now = self.now_seen();
        if now.is_none() || now == self.seen {
            return false;
        }
        self.seen = now;
        true
    }

    /// Someone commented on your PR, or on one you reviewed, since you last looked. Your own
    /// PR counts from when assist first saw it; a PR you reviewed from your latest word on it.
    pub fn has_new_comments(&self) -> bool {
        let last = match (&self.info.own, &self.info.reviewed) {
            (Some(_), _) if self.seen.is_none() => return false,
            (Some(own), _) => own.last_comment_at,
            (None, Some(r)) => r.last_comment_at,
            (None, None) => return false,
        };
        last.is_some_and(|at| self.comments_seen_until().is_none_or(|s| at > s))
    }

    /// A PR you reviewed that doesn't ask you again and has nothing new: it folds away
    /// under Reviewed until someone comments.
    pub fn is_quiet_reviewed(&self) -> bool {
        self.info.reviewed.is_some() && !self.info.review_requested && !self.has_new_comments()
    }

    /// Where your own PR stands; None for other people's PRs.
    pub fn own_state(&self) -> Option<OwnState> {
        let own = self.info.own.as_ref()?;
        Some(if self.has_new_comments() {
            OwnState::NewComments
        } else {
            match self.info.review_decision.as_deref() {
                Some("CHANGES_REQUESTED") => OwnState::ChangesRequested,
                Some("APPROVED") => OwnState::Approved,
                _ if own.review_requests > 0 && !self.info.is_draft => OwnState::WaitingForReview,
                _ => OwnState::Idle,
            }
        })
    }

    /// What changed on your own PR since you last looked, most urgent first. On a PR you
    /// reviewed, only new comments count. Empty for other PRs. CI counts again for each new
    /// head: a push that passes again is news.
    pub fn attention(&self) -> Vec<Attention> {
        if self.info.own.is_none() && self.info.reviewed.is_some() {
            return if self.has_new_comments() { vec![Attention::NewComments] } else { Vec::new() };
        }
        let (Some(own), Some(seen)) = (&self.info.own, &self.seen) else { return Vec::new() };
        let same_head = seen.head_sha == self.info.head_sha;
        let ci_new = |state: Ci| own.ci == Some(state) && !(same_head && seen.ci == Some(state));
        let mut out = Vec::new();
        if ci_new(Ci::Failing) {
            out.push(Attention::CiFailed);
        }
        if self.has_new_comments() {
            out.push(Attention::NewComments);
        }
        let decided = |d: &Option<String>| matches!(d.as_deref(), Some("APPROVED" | "CHANGES_REQUESTED"));
        let (from, to) = (&seen.review_decision, &self.info.review_decision);
        if from != to && (decided(from) || decided(to)) {
            out.push(Attention::ReviewChanged { from: from.clone(), to: to.clone() });
        }
        if ci_new(Ci::Passing) {
            out.push(Attention::CiPassed);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_open_item_follows_the_handled_one_and_wraps_around() {
        let item = |n: usize, status| WalkItem {
            id: format!("W{n}"),
            title: String::new(),
            detail: String::new(),
            kind: ItemKind::Issue,
            file: String::new(),
            line_start: 1,
            line_end: 1,
            order_reason: String::new(),
            status,
        };
        let mut r = Review {
            head_sha: String::new(),
            title: String::new(),
            description: String::new(),
            author_notes: vec![],
            walkthrough: vec![
                item(1, ItemStatus::Open),
                item(2, ItemStatus::Resolved),
                item(3, ItemStatus::Dismissed),
                item(4, ItemStatus::Open),
            ],
            agent_summary: String::new(),
            overall: String::new(),
            assist_session_id: String::new(),
            cost_usd: 0.,
            created_at: Utc::now(),
            worktree: None,
            ..Default::default()
        };
        assert_eq!(next_open_after(&r.walkthrough, "W2"), Some(3), "skips handled items");
        assert_eq!(next_open_after(&r.walkthrough, "w2"), Some(3), "ids as the session writes them");
        assert_eq!(next_open_after(&r.walkthrough, "W4"), Some(0), "wraps to the first open item");
        assert_eq!(next_open_after(&r.walkthrough, "W9"), None);
        r.walkthrough[0].status = ItemStatus::Resolved;
        r.walkthrough[3].status = ItemStatus::Resolved;
        assert_eq!(next_open_after(&r.walkthrough, "W4"), None, "nothing left open");
    }

    fn walk_item(n: usize, kind: ItemKind) -> WalkItem {
        WalkItem {
            id: format!("W{n}"),
            title: format!("item {n}"),
            detail: String::new(),
            kind,
            file: "a.rs".into(),
            line_start: 1,
            line_end: 1,
            order_reason: String::new(),
            status: ItemStatus::Open,
        }
    }

    fn at(day: u32) -> DateTime<Utc> {
        use chrono::TimeZone as _;
        Utc.with_ymd_and_hms(2026, 12, day, 12, 0, 0).unwrap()
    }

    fn review_at(head: &str, day: u32, items: usize) -> Review {
        Review {
            head_sha: head.into(),
            title: String::new(),
            description: String::new(),
            author_notes: vec![],
            walkthrough: (1..=items).map(|n| walk_item(n, ItemKind::Issue)).collect(),
            agent_summary: String::new(),
            overall: format!("review of {head}"),
            assist_session_id: format!("s-{head}"),
            cost_usd: 0.,
            created_at: at(day),
            worktree: Some(PathBuf::from(format!("/wt/{head}"))),
            ..Default::default()
        }
    }

    fn round_at(since: &str, head: &str, day: u32, items: usize) -> Round {
        Round {
            kind: RoundKind::NewCommits,
            since_sha: since.into(),
            base_sha: since.into(),
            head_sha: head.into(),
            commits: 3,
            rewritten: false,
            // The agent numbers every walkthrough from W1; the record renumbers them.
            walkthrough: (1..=items).map(|n| walk_item(n, ItemKind::Risk)).collect(),
            overall: format!("new commits up to {head}"),
            agent_summary: String::new(),
            assist_session_id: format!("s-{head}"),
            cost_usd: 0.,
            created_at: at(day),
            worktree: Some(PathBuf::from(format!("/wt/{head}"))),
            ..Default::default()
        }
    }

    #[test]
    fn records_from_before_rounds_load_and_save_unchanged() {
        let old = serde_json::json!({
            "info": {"source": "Gh", "repo_path": "/r", "repo_name": "o/r", "number": 1, "branch": "b",
                     "base": "main", "head_sha": "bbb", "title": "t", "body": "", "author": "a",
                     "url": null, "is_draft": false},
            "first_seen": "2026-11-30T00:00:00Z", "session_id": null,
            "review": {"head_sha": "aaa", "title": "T", "description": "D", "walkthrough": [
                {"id": "W1", "title": "t", "detail": "d", "kind": "issue", "file": "a.rs",
                 "line_start": 1, "line_end": 1, "order_reason": "r", "status": "Resolved"}],
                "agent_summary": "", "overall": "o", "assist_session_id": "s", "cost_usd": 0.0,
                "created_at": "2026-12-01T00:00:00Z"}
        });
        let rec: PrRecord = serde_json::from_value(old).unwrap();
        assert!(rec.rounds.is_empty() && rec.extra.is_empty());
        assert_eq!(rec.info.author_avatar, None, "from before avatars");
        assert_eq!(rec.latest_walk(), Some(Walk::Review));
        assert_eq!(rec.reviewed_head(), Some("aaa"));
        assert!(rec.is_stale(), "the head moved past the review");
        assert_eq!(rec.item("w1").map(|i| i.status), Some(ItemStatus::Resolved));
        assert!(!serde_json::to_string(&rec).unwrap().contains("rounds"), "nothing new is written");
        assert!(!serde_json::to_string(&rec).unwrap().contains("author_avatar"));

        // A round that a newer build saved reads back as it was written.
        let mut rec = rec;
        rec.add_round(round_at("aaa", "bbb", 2, 1));
        let back: PrRecord = serde_json::from_str(&serde_json::to_string(&rec).unwrap()).unwrap();
        assert_eq!(back.rounds.len(), 1);
        assert_eq!(back.rounds[0].walkthrough[0].id, "W2");
        assert!(!back.is_stale());
    }

    #[test]
    fn the_walkthrough_opens_on_the_latest_round_and_keeps_the_rest() {
        let mut rec = PrRecord::new(crate::actions::tests::info(6));
        assert_eq!((rec.latest_walk(), rec.walks()), (None, vec![]));
        rec.info.head_sha = "aaa".into();
        rec.set_review(review_at("aaa", 1, 2));
        assert_eq!(rec.walks(), vec![Walk::Review]);
        assert!(!rec.is_stale());

        // New commits: stale until a round covers the new head.
        rec.info.head_sha = "bbb".into();
        assert!(rec.is_stale());
        rec.add_round(round_at("aaa", "bbb", 2, 2));
        assert!(!rec.is_stale());
        assert_eq!(rec.latest_walk(), Some(Walk::Round(0)));
        let ids: Vec<&str> = rec.walk_items(Walk::Round(0)).iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["W3", "W4"], "ids stay unique across walkthroughs");

        // Statuses are kept per item, whichever walkthrough holds it.
        rec.item_mut("w4").unwrap().status = ItemStatus::Dismissed;
        rec.item_mut("W1").unwrap().status = ItemStatus::Resolved;
        assert_eq!(rec.open_items(), 2, "W2 and W3: open findings in the review and its rounds");

        rec.info.head_sha = "ccc".into();
        rec.add_round(round_at("bbb", "ccc", 3, 1));
        assert_eq!(rec.walks(), vec![Walk::Round(1), Walk::Round(0), Walk::Review]);
        assert_eq!(rec.current_walks(), rec.walks());
        assert_eq!(rec.reviewed_head(), Some("ccc"));
        let sessions: Vec<String> = rec.assist_sessions().into_iter().map(|(s, _)| s).collect();
        assert_eq!(sessions, ["s-ccc", "s-bbb", "s-aaa"], "the newest session first");

        // A full re-review replaces the review, but its walkthroughs stay reachable.
        rec.set_review(review_at("ccc", 4, 1));
        assert_eq!(rec.latest_walk(), Some(Walk::Review));
        assert_eq!(rec.review.as_ref().unwrap().walkthrough[0].id, "W6");
        assert_eq!(rec.walks().len(), 4);
        assert_eq!(rec.walks().last(), Some(&Walk::Round(0)), "the old review is the oldest");
        assert_eq!(rec.rounds[0].kind, RoundKind::EarlierReview);
        assert_eq!(rec.open_items(), 1, "earlier walkthroughs aren't current");
        assert_eq!(rec.follow_ups().count(), 0);
        assert_eq!(rec.current_walks(), vec![Walk::Review]);
        assert_eq!(rec.item("W1").map(|i| i.status), Some(ItemStatus::Resolved));
        assert_eq!(rec.assist_sessions()[0].0, "s-ccc");
    }

    #[test]
    fn walkthroughs_are_named_by_what_they_cover() {
        let mut rec = PrRecord::new(crate::actions::tests::info(7));
        rec.set_review(review_at("aaa", 1, 1));
        let now = at(3);
        assert_eq!(rec.walk_label(Walk::Review, now), format!("Original review · {}", day_label(at(1), now)));
        rec.add_round(round_at("aaaaaaaaaa", "bbb", 3, 0));
        assert_eq!(rec.walk_label(Walk::Round(0), now), "New commits · 3 commits since aaaaaaa · today");
        rec.rounds[0].rewritten = true;
        assert!(rec.walk_label(Walk::Round(0), now).contains("rebased since aaaaaaa"));
        rec.rounds[0].commits = 1;
        rec.rounds[0].rewritten = false;
        assert_eq!(rec.rounds[0].describe(), "1 commit since aaaaaaa");
        assert_eq!(day_label(at(2), now), "yesterday");
        rec.set_review(review_at("bbb", 4, 0));
        assert!(rec.walk_label(Walk::Review, at(4)).starts_with("Review · "));
        assert!(rec.walk_label(Walk::Round(0), at(4)).starts_with("Earlier review · "));
    }

    #[test]
    fn unsent_text_is_saved_with_the_pr_and_forgotten_when_sent() {
        let mut rec = PrRecord::new(crate::actions::tests::info(3));
        rec.unsent.chat = "half a question".into();
        rec.unsent.set_item("W2", "and this?".into());
        assert!(rec.has_work(), "unsent text keeps the PR");
        let back: PrRecord = serde_json::from_str(&serde_json::to_string(&rec).unwrap()).unwrap();
        assert_eq!(back.unsent, rec.unsent);

        // Sending clears each box, and then nothing of it is written.
        rec.unsent.chat.clear();
        rec.unsent.set_item("W2", String::new());
        assert!(rec.unsent.items.is_empty());
        assert!(!serde_json::to_string(&rec).unwrap().contains("unsent"));
    }

    #[test]
    fn says_why_github_wont_merge() {
        let own = |merge_block, block_reasons| OwnStatus { merge_block, block_reasons, ..Default::default() };
        assert_eq!(own(None, vec![]).merge_block_text(), None);
        assert_eq!(
            own(Some(MergeBlock::Blocked), vec![BlockReason::Unresolved(1), BlockReason::Checks(vec!["test".into()])])
                .merge_block_text()
                .unwrap(),
            "GitHub is blocking the merge: 1 unresolved conversation; required checks haven't passed (test)."
        );
        assert!(own(Some(MergeBlock::Blocked), vec![]).merge_block_text().unwrap().contains("can't tell why"));
        assert!(own(Some(MergeBlock::Conflicts), vec![]).merge_block_text().unwrap().contains("conflicts"));
    }

    #[test]
    fn your_own_pr_needs_you_when_ci_comments_or_the_review_decision_change() {
        use chrono::TimeZone as _;
        let t = |h: u32| Utc.with_ymd_and_hms(2026, 12, 1, h, 0, 0).unwrap();
        let mut rec = PrRecord::new(crate::actions::tests::info(4));
        assert!(rec.own_state().is_none() && !rec.mark_seen(), "not yours");

        rec.info.own = Some(OwnStatus { ci: Some(Ci::Pending), review_requests: 1, ..Default::default() });
        assert!(rec.attention().is_empty(), "nothing seen yet, so nothing is new");
        assert!(rec.mark_seen());
        assert_eq!(rec.own_state(), Some(OwnState::WaitingForReview));

        // CI fails and a reviewer comments.
        let own = rec.info.own.as_mut().unwrap();
        own.ci = Some(Ci::Failing);
        own.last_comment_at = Some(t(10));
        assert_eq!(rec.attention(), vec![Attention::CiFailed, Attention::NewComments]);
        assert_eq!(rec.own_state(), Some(OwnState::NewComments));
        rec.mark_seen();
        assert!(rec.attention().is_empty());
        assert_eq!(rec.own_state(), Some(OwnState::WaitingForReview));

        // A fix is pushed and passes; the reviewer approves.
        rec.info.head_sha = "b".repeat(40);
        rec.info.own.as_mut().unwrap().ci = Some(Ci::Passing);
        rec.info.review_decision = Some("APPROVED".into());
        let changed = Attention::ReviewChanged { from: None, to: Some("APPROVED".into()) };
        assert_eq!(rec.attention(), vec![changed, Attention::CiPassed]);
        assert_eq!(rec.own_state(), Some(OwnState::Approved));
        rec.mark_seen();

        // Another push that passes again is news; a review decision of "required" isn't.
        rec.info.head_sha = "c".repeat(40);
        rec.info.review_decision = Some("REVIEW_REQUIRED".into());
        assert_eq!(rec.attention().last(), Some(&Attention::CiPassed));
        rec.mark_seen();
        rec.info.review_decision = None;
        assert!(rec.attention().is_empty());
        rec.info.is_draft = true;
        assert_eq!(rec.own_state(), Some(OwnState::Idle));
    }

    #[test]
    fn a_pr_you_reviewed_folds_away_until_someone_else_comments() {
        use chrono::TimeZone as _;
        let t = |h: u32| Utc.with_ymd_and_hms(2026, 12, 1, h, 0, 0).unwrap();
        let mut rec = PrRecord::new(crate::actions::tests::info(5));
        assert!(!rec.is_quiet_reviewed() && !rec.mark_seen(), "not reviewed by you");

        // The author answered before your latest comment: you've seen it.
        rec.info.reviewed = Some(ReviewedStatus { mine_at: Some(t(11)), last_comment_at: Some(t(10)) });
        assert!(rec.is_quiet_reviewed() && rec.attention().is_empty());

        // They answer again. That's news even before assist has a "seen" for the PR.
        rec.info.reviewed.as_mut().unwrap().last_comment_at = Some(t(12));
        assert_eq!(rec.attention(), vec![Attention::NewComments]);
        assert!(!rec.is_quiet_reviewed());
        assert_eq!(rec.comments_seen_until(), Some(t(11)));

        // Looking at it (or replying) makes it quiet again.
        assert!(rec.mark_seen());
        assert!(rec.is_quiet_reviewed() && rec.own_state().is_none());
        rec.info.reviewed.as_mut().unwrap().last_comment_at = Some(t(13));
        rec.info.reviewed.as_mut().unwrap().mine_at = Some(t(14));
        assert!(rec.is_quiet_reviewed(), "you replied after them");

        // Asked to review again: it's waiting for you, not folded.
        rec.info.review_requested = true;
        assert!(!rec.is_quiet_reviewed());
    }

    #[test]
    fn a_review_follows_githubs_rules() {
        let mut draft = ReviewDraft::default();
        assert!(ReviewEvent::Comment.refusal(&draft, false).is_some(), "nothing to say");
        assert!(ReviewEvent::RequestChanges.refusal(&draft, false).is_some(), "needs a reason");
        assert_eq!(ReviewEvent::Approve.refusal(&draft, false), None);
        draft.body = "Looks good, one nit.".into();
        assert_eq!(ReviewEvent::Comment.refusal(&draft, false), None);
        assert_eq!(ReviewEvent::RequestChanges.refusal(&draft, false), None);
        assert!(ReviewEvent::Approve.refusal(&draft, true).is_some(), "not on your own PR");
        assert_eq!(ReviewEvent::Comment.refusal(&draft, true), None);
    }

    #[test]
    fn only_rounds_that_might_change_the_review_need_attention() {
        let mut rec = PrRecord::new(crate::actions::tests::info(7));
        rec.info.head_sha = "aaa".into();
        rec.set_review(review_at("aaa", 1, 1));
        assert!(matches!(rec.since_review(), SinceReview::Nothing));

        // CI and lint fixes: the model says they don't matter and they flag nothing.
        let quiet = |since: &str, head: &str, day| Round { significant: Some(false), ..round_at(since, head, day, 0) };
        rec.add_round(quiet("aaa", "bbb", 2));
        rec.add_round(quiet("bbb", "ccc", 3));
        assert!(matches!(rec.since_review(), SinceReview::Quiet));

        // A round the model calls insignificant but that raises a risk still counts.
        let mut flagged = quiet("ccc", "ddd", 4);
        flagged.walkthrough.push(walk_item(1, ItemKind::Risk));
        assert!(flagged.needs_attention());
        flagged.walkthrough[0].status = ItemStatus::Resolved;
        assert!(!flagged.needs_attention(), "a handled risk no longer does");

        // A significant round shows, and only it.
        rec.add_round(Round {
            significant: Some(true),
            how_to_look: "Read W3.".into(),
            ..round_at("ccc", "ddd", 4, 0)
        });
        match rec.since_review() {
            SinceReview::Changed(r) => assert_eq!(r.iter().map(|r| r.head_sha.as_str()).collect::<Vec<_>>(), ["ddd"]),
            other => panic!("expected a change, got {other:?}"),
        }

        // Rounds from before the model was asked about it count as significant.
        let old: Round = serde_json::from_value(serde_json::json!({
            "head_sha": "x", "walkthrough": [], "overall": "o", "created_at": "2026-01-01T00:00:00Z"
        }))
        .unwrap();
        assert_eq!((old.significant, old.how_to_look.as_str()), (None, ""));
        assert!(old.needs_attention());
    }

    #[test]
    fn reviews_without_the_overview_fields_still_load_and_lead_with_the_verdict() {
        let old = r#"{"head_sha": "a", "title": "T", "description": "D", "walkthrough": [],
            "agent_summary": "", "overall": "Merge it.", "assist_session_id": "s", "cost_usd": 0.0,
            "created_at": "2026-01-01T00:00:00Z"}"#;
        let r: Review = serde_json::from_str(old).unwrap();
        assert!(r.part.is_empty() && r.how.is_empty() && r.touches.is_empty() && r.merge.is_empty());
        assert!(r.stack_goal.is_empty() && r.stack_name.is_empty());
        assert_eq!(r.lede(), "Merge it.");
        let r = Review { part: "Adds a cache.".into(), ..r };
        assert_eq!(r.lede(), "Adds a cache.");
    }

    #[test]
    fn places_read_as_ordinals() {
        let words: Vec<String> = [1, 2, 3, 4, 7, 11, 12, 13, 21, 22, 23, 101, 111].map(ordinal).into();
        assert_eq!(
            words,
            ["1st", "2nd", "3rd", "4th", "7th", "11th", "12th", "13th", "21st", "22nd", "23rd", "101st", "111th"]
        );
    }

    #[test]
    fn the_review_state_counts_open_findings() {
        let mut rec = PrRecord::new(crate::actions::tests::info(8));
        assert_eq!(rec.review_state(), "Not reviewed");
        rec.info.head_sha = "aaa".into();
        rec.set_review(review_at("aaa", 1, 2));
        assert_eq!(rec.review_state(), "Reviewed · 2 issues");
        rec.review.as_mut().unwrap().walkthrough[0].status = ItemStatus::Resolved;
        rec.review.as_mut().unwrap().walkthrough[1].status = ItemStatus::Dismissed;
        assert_eq!(rec.review_state(), "Reviewed, no findings");
        rec.info.head_sha = "bbb".into();
        rec.add_round(round_at("aaa", "bbb", 2, 1));
        assert_eq!(rec.review_state(), "Reviewed · 1 risk", "the walkthroughs since count too");
    }

    #[test]
    fn reviews_from_older_builds_still_load() {
        let old = r#"{"head_sha": "a", "ideal_title": "T", "ideal_description": "D", "walkthrough": [],
            "agent_summary": "", "overall": "", "smart_session_id": "s", "cost_usd": 0.0,
            "created_at": "2026-01-01T00:00:00Z"}"#;
        let r: Review = serde_json::from_str(old).unwrap();
        assert_eq!((r.title.as_str(), r.description.as_str(), r.assist_session_id.as_str()), ("T", "D", "s"));
        assert!(r.author_notes.is_empty());
        let msg: ChatMsg =
            serde_json::from_str(r#"{"role": "Smart", "text": "x", "context": null, "at": "2026-01-01T00:00:00Z"}"#)
                .unwrap();
        assert_eq!(msg.role, Role::Assist);
    }

    #[test]
    fn action_kinds_keep_their_stored_names() {
        assert_eq!(serde_json::to_string(&ActionKind::RequestChanges).unwrap(), "\"request_changes\"");
        assert_eq!(ActionKind::parse("mark_reviewed"), ActionKind::Unknown, "no longer an action");
        assert_eq!(MyReview::parse("CHANGES_REQUESTED"), Some(MyReview::ChangesRequested));
        assert_eq!(MyReview::parse("PENDING"), None);
        assert_eq!(ActionKind::parse("launch_rockets"), ActionKind::Unknown);
        assert_eq!(ItemKind::parse("Step"), ItemKind::Step);
        assert!(!ItemKind::Step.is_finding() && ItemKind::Note.is_finding());
        let old = r#"{"id":"a","kind":"set_title","status":"Pending","at":"2026-01-01T00:00:00Z"}"#;
        let a: PrAction = serde_json::from_str(old).unwrap();
        assert_eq!(a.kind, ActionKind::SetTitle);
        assert!(a.is_remote());
        assert_eq!(a.lines, None);
        assert!(!serde_json::to_string(&a).unwrap().contains("lines"), "only line comments store lines");

        assert_eq!(ActionKind::parse("line_comment"), ActionKind::LineComment);
        let mut c = PrAction::new(ActionKind::LineComment, "Nit".into(), String::new());
        c.lines = Some(LineRef { path: "a.rs".into(), start: 3, end: 3, modified: false, code: String::new() });
        let back: PrAction = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back.lines, c.lines);
        assert_eq!(back.describe(), "Line comment on a.rs:3 (old version): Nit");
        assert_eq!(back.from_item, None);
        assert!(!serde_json::to_string(&a).unwrap().contains("from_item"));
    }

    #[test]
    fn an_item_shows_only_the_comments_written_from_it() {
        let comment = |id: &str, item: Option<&str>| DraftComment {
            id: id.into(),
            ..DraftComment::new(
                LineRef { path: "src/a.rs".into(), start: 10, end: 12, modified: true, code: String::new() },
                "x".into(),
                "abc".into(),
                item.map(String::from),
            )
        };
        // All on the same lines, so matching by place would show every one under W1.
        let draft = ReviewDraft {
            comments: vec![
                comment("mine", Some("W1")),
                comment("other-item", Some("W2")),
                comment("from-files", None),
                comment("mine-too", Some("W1")),
            ],
            ..Default::default()
        };
        let ids = |item: &str| draft.written_from(item).map(|c| c.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids("W1"), ["mine", "mine-too"]);
        assert_eq!(ids("W2"), ["other-item"]);
        assert!(ids("W3").is_empty());

        // Comments saved before items were remembered belong to no item.
        let old = r#"{"id":"a","lines":{"path":"a.rs","start":1,"end":1,"modified":true},"body":"b","head_sha":"c"}"#;
        let c: DraftComment = serde_json::from_str(old).unwrap();
        assert_eq!(c.item, None);
        assert!(!serde_json::to_string(&c).unwrap().contains("\"item\""));
    }

    #[test]
    fn a_draft_knows_what_github_has_yet() {
        // Saved before pending reviews: nothing on GitHub, so it all goes up.
        let old = r#"{"comments":[{"id":"a","lines":{"path":"a.rs","start":1,"end":1,"modified":true},"body":"b","head_sha":"c"}],"body":""}"#;
        let mut draft: ReviewDraft = serde_json::from_str(old).unwrap();
        assert_eq!((draft.github_review.clone(), draft.to_delete.len()), (None, 0));
        assert!(draft.comments[0].github.is_none() && draft.comments[0].reply_to.is_none());
        assert!(draft.needs_push());
        let saved = serde_json::to_string(&draft).unwrap();
        assert!(!saved.contains("github") && !saved.contains("to_delete") && !saved.contains("error"));

        // On GitHub as written: nothing to push, until it's edited.
        draft.comments[0].github = Some(GithubComment { id: "PRRC_1".into(), body: "b".into() });
        assert!(!draft.needs_push());
        draft.comments[0].body = "b, edited".into();
        assert!(draft.needs_push());

        // Removing it deletes it on GitHub next; one only here just goes.
        draft.comments.push(DraftComment::new(LineRef::file("README.md"), "Docs?".into(), "c".into(), None));
        let (on_github, local) = (draft.comments[0].id.clone(), draft.comments[1].id.clone());
        draft.remove(&local);
        assert!(draft.to_delete.is_empty());
        draft.remove(&on_github);
        assert_eq!((draft.comments.len(), draft.to_delete.clone()), (0, vec!["PRRC_1".to_string()]));
        assert!(draft.needs_push());
    }

    #[test]
    fn draft_comments_say_where_they_go() {
        let lines = LineRef { path: "src/a.rs".into(), start: 3, end: 3, modified: true, code: String::new() };
        let mut c = DraftComment::new(lines.clone(), "x".into(), "c".into(), None);
        assert_eq!(c.place(), "src/a.rs:3");
        c.reply_to = Some(ReplyTo { comment: "42".into(), author: "ann".into() });
        assert_eq!(c.place(), "Reply to ann on src/a.rs:3");
        let file = LineRef::file("README.md");
        assert!(file.is_file() && !lines.is_file());
        assert_eq!(file.place(), "README.md");

        let draft = ReviewDraft { comments: vec![c.clone()], ..Default::default() };
        assert_eq!(draft.replies_to("42").count(), 1);
        assert_eq!(draft.replies_to("7").count(), 0);
    }
}
