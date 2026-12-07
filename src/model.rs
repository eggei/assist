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
#[derive(Clone, Debug, Serialize, Deserialize)]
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

/// A PR's place in a stack: GitHub's stacked PRs (`gh stack`), or PRs (or branches) that
/// build on each other's branches.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackPos {
    /// The same for every PR of one stack: GitHub's stack number, or the bottom branch.
    pub id: String,
    /// 1 is the bottom, the PR closest to the base branch. 0 when unknown.
    pub position: usize,
    /// How many open PRs the stack has. 0 when unknown.
    pub size: usize,
    /// The PR (`#12`) or branch this one sits on. None at the bottom.
    pub below: Option<String>,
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

#[derive(Clone, Debug, Serialize, Deserialize)]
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
    /// Where the walkthrough goes on after item `id` is handled: the first open item after
    /// it, or else the first open item before it.
    pub fn next_open_after(&self, id: &str) -> Option<usize> {
        let at = self.walkthrough.iter().position(|i| i.id.eq_ignore_ascii_case(id))?;
        let open = |ix: &usize| self.walkthrough[*ix].status == ItemStatus::Open;
        (at + 1..self.walkthrough.len()).find(open).or_else(|| (0..at).find(open))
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
    pub fn place(&self) -> String {
        let side = if self.modified { "" } else { " (old version)" };
        if self.start == self.end {
            format!("{}:{}{side}", self.path, self.start)
        } else {
            format!("{}:{}-{}{side}", self.path, self.start, self.end)
        }
    }
}

/// A comment on lines of the diff, waiting to go out with your review.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DraftComment {
    pub id: String,
    pub lines: LineRef,
    pub body: String,
    /// The PR head the line numbers belong to.
    pub head_sha: String,
    /// The walkthrough item it was written from (in its snippet or through its Ask box).
    /// Only that item shows it; the Files and Review tabs show every comment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
}

/// Your review as you write it in the Review tab, until you submit it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ReviewDraft {
    #[serde(default)]
    pub comments: Vec<DraftComment>,
    /// The review's own comment.
    #[serde(default)]
    pub body: String,
}

impl ReviewDraft {
    pub fn is_empty(&self) -> bool {
        self.comments.is_empty() && self.body.trim().is_empty()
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
    /// Your own PR as you last saw it. None until assist first sees it as yours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<Seen>,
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

impl PrRecord {
    pub fn new(info: PrInfo) -> Self {
        Self {
            info,
            first_seen: Utc::now(),
            status: ReviewStatus::NotReviewed,
            status_note: String::new(),
            review: None,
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
            seen: None,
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

    /// Open findings: what's still "to look at". Steps of the walkthrough don't count.
    pub fn open_items(&self) -> usize {
        self.review
            .as_ref()
            .map(|r| r.walkthrough.iter().filter(|i| i.kind.is_finding() && i.status == ItemStatus::Open).count())
            .unwrap_or(0)
    }

    pub fn is_stale(&self) -> bool {
        self.review.as_ref().is_some_and(|r| r.head_sha != self.info.head_sha)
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
        };
        assert_eq!(r.next_open_after("W2"), Some(3), "skips handled items");
        assert_eq!(r.next_open_after("w2"), Some(3), "ids as the session writes them");
        assert_eq!(r.next_open_after("W4"), Some(0), "wraps to the first open item");
        assert_eq!(r.next_open_after("W9"), None);
        r.walkthrough[0].status = ItemStatus::Resolved;
        r.walkthrough[3].status = ItemStatus::Resolved;
        assert_eq!(r.next_open_after("W4"), None, "nothing left open");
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
            lines: LineRef { path: "src/a.rs".into(), start: 10, end: 12, modified: true, code: String::new() },
            body: "x".into(),
            head_sha: "abc".into(),
            item: item.map(String::from),
        };
        // All on the same lines, so matching by place would show every one under W1.
        let draft = ReviewDraft {
            comments: vec![
                comment("mine", Some("W1")),
                comment("other-item", Some("W2")),
                comment("from-files", None),
                comment("mine-too", Some("W1")),
            ],
            body: String::new(),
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
}
