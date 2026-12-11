//! Claude Code, run headless (`claude -p`). Uses the login the user already has.
//!
//! Two roles:
//! - Review Assist (the stronger model) does one deep review per PR head, and answers
//!   escalations by resuming that same session, so it keeps what it already read;
//! - the fast model runs the per-PR *review session*. Every question about the
//!   PR goes to this one session, which the user can also open with
//!   `claude --resume <id>`.

use std::path::Path;
use std::process::Command;

use anyhow::{Result, anyhow, bail};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::config::Config;
use crate::model::{
    ActionKind, ItemKind, LineRef, PendingReview, PrAction, PrInfo, PrRecord, Review, Round, RoundKind, WalkItem,
    short_sha,
};
use crate::permissions::{self, AgentPermissions, RunKind};
use crate::process;
use crate::prompts;
use crate::source::{Delta, PrComment};
use crate::stream;
use crate::usage;

pub struct RunResult {
    pub structured: Option<Value>,
    pub text: String,
    pub cost: f64,
    /// What Claude tried to run and wasn't allowed to, one line each (see `permissions::denials`).
    pub denials: Vec<String>,
}

#[derive(Deserialize)]
struct CliOut {
    #[serde(default)]
    result: String,
    #[serde(default)]
    structured_output: Option<Value>,
    #[serde(default)]
    total_cost_usd: f64,
    #[serde(default)]
    is_error: bool,
    #[serde(default)]
    subtype: String,
    #[serde(default)]
    permission_denials: Vec<Value>,
    #[serde(default)]
    usage: Option<Value>,
    #[serde(default, rename = "modelUsage")]
    model_usage: Option<Value>,
}

pub enum Session<'a> {
    /// Start a new session with this id.
    New(&'a str),
    /// Continue an existing session.
    Resume(&'a str),
}

pub struct Run<'a> {
    pub cfg: &'a Config,
    pub model: &'a str,
    /// `--effort` for the run. Empty leaves the CLI's default.
    pub effort: &'a str,
    pub cwd: &'a Path,
    pub session: Session<'a>,
    pub system: Option<&'a str>,
    pub schema: Option<Value>,
    /// Who started the run, which decides what it may do (see `permissions`).
    pub kind: RunKind,
    /// The tools a read-only run gets. Higher levels get Claude Code's default set.
    pub tools: &'a str,
    pub extra_dirs: Vec<String>,
    pub name: Option<String>,
}

impl Run<'_> {
    pub fn exec(&self, prompt: &str) -> Result<RunResult> {
        let mut cmd = self.command();
        cmd.args(["--output-format", "json"]);
        let out = process::output(cmd, Some(prompt.as_bytes()), self.timeout())?;
        let stdout = String::from_utf8_lossy(&out.stdout);
        let parsed: CliOut = serde_json::from_str(stdout.trim()).map_err(|e| {
            anyhow!(
                "claude exited with {} and no JSON ({e}): {}{}",
                out.status,
                String::from_utf8_lossy(&out.stderr).trim(),
                stdout.chars().take(400).collect::<String>()
            )
        })?;
        parsed.into_result()
    }

    /// Like [`Run::exec`], handing the answer so far to `on_text` while it's written: the
    /// structured output's `answer` with a schema, else the text.
    pub fn exec_streaming(&self, prompt: &str, on_text: &mut dyn FnMut(&str)) -> Result<RunResult> {
        let mut cmd = self.command();
        cmd.args(["--output-format", "stream-json", "--verbose", "--include-partial-messages"]);
        let mut reader = stream::Reader::new(self.schema.as_ref().map(|_| "answer"));
        let mut last = String::new();
        let (status, stderr) = process::lines(cmd, Some(prompt.as_bytes()), self.timeout(), |line| {
            if let Some(text) = reader.line(line) {
                on_text(text);
            }
            if !line.trim().is_empty() {
                last = line.chars().take(400).collect();
            }
        })?;
        let result = reader.result().ok_or_else(|| {
            anyhow!("claude exited with {status} and no result: {}{last}", String::from_utf8_lossy(&stderr).trim())
        })?;
        let parsed: CliOut =
            serde_json::from_value(result).map_err(|e| anyhow!("claude's result didn't parse ({e}): {last}"))?;
        parsed.into_result()
    }

    fn timeout(&self) -> std::time::Duration {
        std::time::Duration::from_secs(self.cfg.agent_timeout_minutes.max(1) * 60)
    }

    /// `claude -p` with this run's settings, but no output format.
    fn command(&self) -> Command {
        let level = self.cfg.permissions_for(self.kind);
        let own_rules = (level == AgentPermissions::ClaudeCode).then(|| permissions::own_rules(self.cwd)).flatten();
        let permission_args = permissions::cli_args(level, self.tools, own_rules.as_deref());
        let mut cmd = Command::new(&self.cfg.claude_bin);
        cmd.current_dir(self.cwd).arg("-p").args(["--model", self.model]).args(permission_args);
        match self.session {
            Session::New(id) => {
                cmd.args(["--session-id", id]);
            }
            Session::Resume(id) => {
                cmd.args(["--resume", id]);
            }
        }
        if !self.effort.trim().is_empty() {
            cmd.args(["--effort", self.effort.trim()]);
        }
        if let Some(name) = &self.name {
            cmd.args(["--name", name]);
        }
        if let Some(sys) = self.system {
            cmd.args(["--append-system-prompt", sys]);
        }
        if let Some(schema) = &self.schema {
            cmd.args(["--json-schema", &schema.to_string()]);
        }
        for d in &self.extra_dirs {
            cmd.args(["--add-dir", d]);
        }
        cmd
    }
}

impl CliOut {
    fn into_result(self) -> Result<RunResult> {
        // A run that failed still used its tokens.
        usage::add(usage::Tokens::from_result(self.model_usage.as_ref(), self.usage.as_ref()));
        if self.is_error {
            bail!("claude: {} {}", self.subtype, self.result);
        }
        let structured = self
            .structured_output
            .or_else(|| serde_json::from_str::<Value>(self.result.trim()).ok().filter(|v| v.is_object()));
        let denials = permissions::denials(&self.permission_denials);
        Ok(RunResult { structured, text: self.result, cost: self.total_cost_usd, denials })
    }
}

pub(crate) fn pr_header(pr: &PrInfo) -> String {
    format!(
        "Repository: {repo}\nPR: {label}{url}\nBranch: {branch} -> {base}\nAuthor: {author}\nHead: {sha}\nTitle: {title}\n\nDescription as written by the author:\n{body}\n",
        repo = pr.repo_name,
        label = pr.label(),
        url = pr.url.as_deref().map(|u| format!(" ({u})")).unwrap_or_default(),
        branch = pr.branch,
        base = pr.base,
        author = pr.author,
        sha = pr.head_sha,
        title = pr.title,
        body = if pr.body.trim().is_empty() { "(empty)" } else { pr.body.trim() },
    )
}

fn review_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": [
            "title", "description", "author_notes", "part", "how", "touches", "merge", "stack_goal", "stack_name",
            "overall", "walkthrough", "agent_summary"
        ],
        "properties": {
            "title": {"type": "string"},
            "description": {"type": "string"},
            "author_notes": {"type": "array", "items": {"type": "string"}},
            "part": {"type": "string", "description": "One or two sentences a newcomer understands: what the PR does and why; for a stacked PR, its part in the stack."},
            "how": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["text", "file", "line"],
                    "properties": {
                        "text": {"type": "string"},
                        "file": {"type": "string", "description": "Where the step happens, as in the diff. Empty when it isn't one place."},
                        "line": {"type": "integer", "description": "Its first line in the new version; 0 with no file."}
                    }
                }
            },
            "touches": {"type": "array", "items": {"type": "string"}},
            "merge": {"type": "string"},
            "stack_goal": {"type": "string", "description": "What the whole stack does, in one sentence. Empty when the PR isn't stacked."},
            "stack_name": {"type": "string", "description": "Two or three words naming the stack. Empty when the PR isn't stacked."},
            "overall": {"type": "string", "description": "Two or three sentences: what this PR does and how risky it is."},
            "walkthrough": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["title", "detail", "kind", "file", "line_start", "line_end", "order_reason"],
                    "properties": {
                        "title": {"type": "string"},
                        "detail": {"type": "string"},
                        "kind": {"type": "string", "enum": ["step", "issue", "risk", "question"]},
                        "file": {"type": "string", "description": "Where the reviewer would comment to the author, as in the diff. For an issue, risk or question: the file this PR changes in a way that causes the problem or should fix it. Name other code it affects in detail (\"See path:line.\")."},
                        "line_start": {"type": "integer", "description": "First line, in the new version. For a finding, a line this PR adds or changes: GitHub takes comments only on lines in the diff."},
                        "line_end": {"type": "integer"},
                        "order_reason": {"type": "string"}
                    }
                }
            },
            "agent_summary": {"type": "string"}
        }
    })
}

/// The answer of a walkthrough of new commits: the walkthrough fields of a review, plus
/// whether the commits might change the reviewer's last review and how to look at them.
fn commits_schema() -> Value {
    let review = review_schema();
    let props = &review["properties"];
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["significant", "how_to_look", "overall", "walkthrough", "agent_summary"],
        "properties": {
            "significant": {"type": "boolean"},
            "how_to_look": {"type": "string"},
            "overall": props["overall"].clone(),
            "walkthrough": props["walkthrough"].clone(),
            "agent_summary": props["agent_summary"].clone()
        }
    })
}

/// What the author wrote besides the description, for the review prompt.
pub fn format_author_comments(comments: &anyhow::Result<Vec<PrComment>>) -> String {
    match comments {
        Ok(c) if c.is_empty() => "(none)".into(),
        Ok(c) => c.iter().map(|c| format!("--- {}\n{}\n", c.place, c.body)).collect(),
        Err(e) => format!("(couldn't load them: {e})"),
    }
}

/// Runs the deep review in a new session with the given id (the caller saves it first,
/// so the review can be picked up after a restart; see [`recover_review`]).
pub fn review(
    cfg: &Config,
    pr: &PrInfo,
    diff: &str,
    diff_path: &Path,
    author_comments: &str,
    worktree: &Path,
    session: &str,
) -> Result<Review> {
    let prompt = review_prompt(cfg, pr, diff, diff_path, author_comments);
    let parent = diff_path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let res = Run {
        cfg,
        model: &cfg.assist_model,
        effort: &cfg.assist_effort,
        cwd: worktree,
        session: Session::New(session),
        system: None,
        schema: Some(review_schema()),
        kind: RunKind::Automatic,
        tools: "Read,Grep,Glob",
        extra_dirs: vec![parent],
        name: Some(format!("assist review {} {}", pr.repo_name, pr.label())),
    }
    .exec(&prompt)?;
    let v = res.structured.ok_or_else(|| anyhow!("the review came back without structured output: {}", res.text))?;
    let review = review_from_value(&v, &pr.head_sha, session, res.cost, worktree);
    log_off_diff(pr, diff, &review);
    Ok(review)
}

/// The Review Assist prompt for one PR, with its diff inlined or pointed at.
fn review_prompt(cfg: &Config, pr: &PrInfo, diff: &str, diff_path: &Path, author_comments: &str) -> String {
    let diff_part = if diff.len() <= cfg.max_inline_diff_kb * 1000 {
        format!(
            "The full diff (against the merge base) follows. It is also saved at {}.\n\n```diff\n{diff}\n```",
            diff_path.display()
        )
    } else {
        format!(
            "The diff is large ({} KB). Read it from {} in parts with the Read tool.",
            diff.len() / 1024,
            diff_path.display()
        )
    };
    let header = pr_header(pr);
    let stack = stack_text(pr);
    cfg.render_prompt(
        prompts::REVIEW,
        &[("pr", &header), ("stack", &stack), ("author_comments", author_comments), ("diff", &diff_part)],
    )
}

/// Where the PR sits in its stack, for the review prompt: every open PR of the stack from
/// the bottom up, this one marked.
pub(crate) fn stack_text(pr: &PrInfo) -> String {
    let Some(st) = pr.stack.as_ref().filter(|s| s.size > 1 || s.members.len() > 1) else {
        return "This PR is not part of a stack.".into();
    };
    let base = st.base.as_deref().unwrap_or(&pr.base);
    let size = st.size.max(st.members.len());
    let mut out = format!(
        "This PR is part of a stack of {size} open PRs that lands in {base}. Each PR builds on the one below it. From the bottom (merges first) up:\n"
    );
    if st.members.is_empty() {
        out.push_str(&format!("(the listing didn't name them; this PR is number {} from the bottom)\n", st.position));
    }
    for m in &st.members {
        let here = if m.label == pr.label() { "  <- this PR" } else { "" };
        let title = if m.title.is_empty() { "(title unknown)" } else { &m.title };
        out.push_str(&format!("{}. {} {title}{here}\n", m.position, m.label));
    }
    out
}

/// The prompt asks for findings on lines the PR changes; notes the ones that aren't, to see
/// how often that happens. The walkthrough marks them for the reviewer.
fn log_off_diff(pr: &PrInfo, diff: &str, review: &Review) {
    let files = crate::diff::parse(diff);
    for it in review.walkthrough.iter().filter(|i| i.kind.is_finding()) {
        let at = crate::diff::anchor(&files, &it.file, it.line_start, it.line_end);
        if !at.in_diff() {
            log::warn!(
                "{} {}: {} is anchored {} ({}:{})",
                pr.repo_name,
                pr.label(),
                it.id,
                at.label(),
                it.file,
                it.line_start
            );
        }
    }
}

/// One PR of a joint review (see [`review_joint`]), fetched and checked out.
pub struct JointMember {
    pub info: PrInfo,
    pub diff: String,
    /// Where the diff is saved. The PR's prompt for its subagent goes beside it.
    pub diff_path: std::path::PathBuf,
    pub author_comments: String,
    pub worktree: std::path::PathBuf,
}

/// The structured answer of a joint review: one review per PR, each tagged with its PR.
fn joint_schema() -> Value {
    let mut one = review_schema();
    one["required"].as_array_mut().expect("required is a list").insert(0, json!("pr"));
    one["properties"]["pr"] = json!({"type": "string", "description": "The PR as listed, like \"#12\"."});
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["reviews"],
        "properties": {"reviews": {"type": "array", "items": one}}
    })
}

/// Reviews several PRs in one Review Assist session (`session`, a new id). The run starts
/// a subagent per PR with that PR's own review prompt, written to a file beside its diff,
/// then reconciles the results so each review knows about the others. It runs in the
/// first PR's checkout and reads the rest through `--add-dir`.
///
/// Gives each PR's review in `members`' order, or why that PR got none. Every review
/// records the session and the folder it ran in, which follow-up questions resume.
pub fn review_joint(cfg: &Config, members: &[JointMember], session: &str) -> Result<Vec<Result<Review>>> {
    let first = members.first().ok_or_else(|| anyhow!("nothing to review"))?;
    let mut listing = String::new();
    let mut dirs = Vec::new();
    for m in members {
        let prompt_path = m.diff_path.with_extension("prompt.md");
        std::fs::write(&prompt_path, review_prompt(cfg, &m.info, &m.diff, &m.diff_path, &m.author_comments))?;
        listing.push_str(&format!(
            "- {label}: {title}\n  Repository: {repo}, branch {branch} -> {base}\n  Checked out at: {wt}\n  Prompt file for its subagent: {prompt}\n",
            label = m.info.label(),
            title = m.info.title,
            repo = m.info.repo_name,
            branch = m.info.branch,
            base = m.info.base,
            wt = m.worktree.display(),
            prompt = prompt_path.display(),
        ));
        let wt = (m.worktree != first.worktree).then(|| m.worktree.to_string_lossy().into_owned());
        let diff_dir = m.diff_path.parent().map(|d| d.to_string_lossy().into_owned());
        for d in wt.into_iter().chain(diff_dir) {
            if !dirs.contains(&d) {
                dirs.push(d);
            }
        }
    }
    let count = members.len().to_string();
    let prompt = cfg.render_prompt(prompts::JOINT, &[("count", &count), ("prs", &listing)]);
    let labels: Vec<String> = members.iter().map(|m| m.info.label()).collect();
    let res = Run {
        cfg,
        model: &cfg.assist_model,
        effort: &cfg.assist_effort,
        cwd: &first.worktree,
        session: Session::New(session),
        system: None,
        schema: Some(joint_schema()),
        kind: RunKind::Automatic,
        tools: "Read,Grep,Glob,Agent",
        extra_dirs: dirs,
        name: Some(format!("assist joint review {} {}", first.info.repo_name, labels.join(" "))),
    }
    .exec(&prompt)?;
    let v =
        res.structured.ok_or_else(|| anyhow!("the joint review came back without structured output: {}", res.text))?;
    let cost = res.cost / members.len() as f64;
    let reviews = joint_reviews(&v, members, session, cost, &first.worktree);
    for (m, r) in members.iter().zip(&reviews) {
        if let Ok(r) = r {
            log_off_diff(&m.info, &m.diff, r);
        }
    }
    Ok(reviews)
}

/// Matches the joint answer's reviews to `members` by their `pr`, falling back to the
/// order when a label doesn't match any.
fn joint_reviews(v: &Value, members: &[JointMember], session: &str, cost: f64, ran_in: &Path) -> Vec<Result<Review>> {
    let list = v.get("reviews").and_then(Value::as_array).cloned().unwrap_or_default();
    let label_of = |r: &Value| r.get("pr").and_then(Value::as_str).unwrap_or_default().trim().to_string();
    members
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let label = m.info.label();
            let found = list
                .iter()
                .find(|r| label_of(r) == label)
                .or_else(|| list.get(i).filter(|r| !labels_any(&label_of(r), members)));
            match found {
                Some(r) => Ok(review_from_value(r, &m.info.head_sha, session, cost, ran_in)),
                None => Err(anyhow!("the joint review returned nothing for {label}")),
            }
        })
        .collect()
}

/// Whether `label` names one of `members`, so it can't stand for another by position.
fn labels_any(label: &str, members: &[JointMember]) -> bool {
    members.iter().any(|m| m.info.label() == label)
}

fn or(a: String, b: String) -> String {
    if a.is_empty() { b } else { a }
}

/// A list of strings in the answer, without empty ones.
fn strings(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(|a| a.as_array())
        .map(|a| a.iter().filter_map(|n| n.as_str()).map(str::to_string).filter(|n| !n.trim().is_empty()).collect())
        .unwrap_or_default()
}

/// The "how it works" steps in the answer, without empty ones.
fn how_steps(v: &Value) -> Vec<crate::model::HowStep> {
    let list = v.get("how").and_then(Value::as_array).cloned().unwrap_or_default();
    list.iter()
        .map(|st| crate::model::HowStep {
            text: st.get("text").and_then(Value::as_str).unwrap_or_default().trim().to_string(),
            file: st.get("file").and_then(Value::as_str).unwrap_or_default().trim().to_string(),
            line: st.get("line").and_then(Value::as_u64).unwrap_or(0) as usize,
        })
        .filter(|st| !st.text.is_empty())
        .collect()
}

fn review_from_value(v: &Value, head_sha: &str, session: &str, cost: f64, worktree: &Path) -> Review {
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string();
    let mut items = Vec::new();
    for (i, it) in v.get("walkthrough").and_then(|w| w.as_array()).cloned().unwrap_or_default().iter().enumerate() {
        let g = |k: &str| it.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string();
        let n = |k: &str| it.get(k).and_then(|x| x.as_u64()).unwrap_or(1) as usize;
        items.push(WalkItem {
            id: format!("W{}", i + 1),
            title: g("title"),
            detail: g("detail"),
            kind: ItemKind::parse(&g("kind")),
            file: g("file"),
            line_start: n("line_start"),
            line_end: n("line_end").max(n("line_start")),
            order_reason: g("order_reason"),
            status: Default::default(),
        });
    }
    Review {
        head_sha: head_sha.to_string(),
        // Transcripts of reviews started by older builds use the old names.
        title: or(s("title"), s("ideal_title")),
        description: or(s("description"), s("ideal_description")),
        author_notes: strings(v, "author_notes"),
        walkthrough: items,
        agent_summary: s("agent_summary"),
        overall: s("overall"),
        part: s("part"),
        how: how_steps(v),
        touches: strings(v, "touches"),
        merge: s("merge"),
        stack_goal: s("stack_goal"),
        stack_name: s("stack_name"),
        assist_session_id: session.to_string(),
        cost_usd: cost,
        created_at: chrono::Utc::now(),
        worktree: Some(worktree.to_path_buf()),
    }
}

/// Whether a `claude` process for this session is still running, e.g. one left behind
/// when assist was killed without the chance to stop it.
fn session_running(session: &str) -> bool {
    let mut cmd = Command::new("pgrep");
    cmd.args(["-f", session]);
    process::output(cmd, None, std::time::Duration::from_secs(10)).is_ok_and(|o| o.status.success())
}

/// Whether Claude Code has saved this session, so it can be resumed.
pub fn session_exists(session: &str) -> bool {
    session_file(session).is_some()
}

/// The name a review session is listed under in `claude --resume`.
pub fn session_name(rec: &PrRecord) -> String {
    format!("assist session {} {}", rec.info.repo_name, rec.info.label())
}

/// Where Claude Code keeps a session's transcript: `<config dir>/projects/<cwd>/<id>.jsonl`.
fn session_file(session: &str) -> Option<std::path::PathBuf> {
    let base = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|| dirs::home_dir().map(|h| h.join(".claude")))?;
    std::fs::read_dir(base.join("projects"))
        .ok()?
        .flatten()
        .map(|d| d.path().join(format!("{session}.jsonl")))
        .find(|p| p.exists())
}

/// The last complete review the session returned, read from its transcript.
/// With `--json-schema`, the answer is the input of a `StructuredOutput` tool call.
fn finished_review_in(path: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    let required = ["overall", "walkthrough", "agent_summary"];
    text.lines()
        .rev()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter_map(|d| d.pointer("/message/content").and_then(|c| c.as_array()).cloned())
        .flatten()
        .filter(|c| {
            c.get("type").and_then(|t| t.as_str()) == Some("tool_use")
                && c.get("name").and_then(|n| n.as_str()) == Some("StructuredOutput")
        })
        .filter_map(|c| c.get("input").cloned())
        .find(|v| {
            required.iter().all(|k| v.get(k).is_some()) && (v.get("title").is_some() || v.get("ideal_title").is_some())
        })
}

const WAIT_FOR_ORPHAN: std::time::Duration = std::time::Duration::from_secs(2 * 60 * 60);

/// Picks up a review that was running when assist last closed:
/// - waits while its `claude` process is still running;
/// - takes the result from the session's transcript if the review got that far;
/// - otherwise resumes the session (`worktree()` gives its checkout) and asks it to finish.
pub fn recover_review(
    cfg: &Config,
    pending: &PendingReview,
    worktree: impl FnOnce() -> Result<std::path::PathBuf>,
    diff_dir: Option<String>,
) -> Result<Review> {
    let started = std::time::Instant::now();
    while session_running(&pending.session_id) && started.elapsed() < WAIT_FOR_ORPHAN {
        process::sleep(std::time::Duration::from_secs(10))?;
    }
    let file = session_file(&pending.session_id).ok_or_else(|| anyhow!("the review's session was never saved"))?;
    let wt = worktree()?;
    if let Some(v) = finished_review_in(&file) {
        return Ok(review_from_value(&v, &pending.head_sha, &pending.session_id, 0.0, &wt));
    }
    let res = Run {
        cfg,
        model: &cfg.assist_model,
        effort: &cfg.assist_effort,
        cwd: &wt,
        session: Session::Resume(&pending.session_id),
        system: None,
        schema: Some(review_schema()),
        kind: RunKind::Automatic,
        tools: "Read,Grep,Glob",
        extra_dirs: diff_dir.into_iter().collect(),
        name: None,
    }
    .exec(&cfg.render_prompt(prompts::CONTINUE, &[]))?;
    let v = res
        .structured
        .ok_or_else(|| anyhow!("the resumed review came back without structured output: {}", res.text))?;
    Ok(review_from_value(&v, &pending.head_sha, &pending.session_id, res.cost, &wt))
}

/// How a walkthrough of new commits runs.
pub enum RoundRun<'a> {
    /// Resumes the Review Assist session that already read the PR, in the checkout it ran in.
    Resume { session: &'a str, cwd: &'a Path },
    /// That session is gone: a new one, in the new head's checkout, told what the earlier
    /// walkthroughs found (see [`earlier_walkthroughs`]).
    Fresh { session: &'a str, earlier: &'a str },
}

/// Walks through what changed on the PR since its last walkthrough (`delta`), with the new
/// head checked out at `head_wt` and the changes saved at `delta_path`.
pub fn walk_new_commits(
    cfg: &Config,
    pr: &PrInfo,
    delta: &Delta,
    delta_path: &Path,
    head_wt: &Path,
    run: RoundRun,
) -> Result<Round> {
    let (since, head) = (short_sha(&delta.since), short_sha(&delta.head));
    let what = if delta.rewritten {
        format!(
            "The branch was rebased or force-pushed since {since}, so its commits were rewritten. What follows is `git range-diff` of the PR's commits before and after: `=` marks a commit that didn't change, `!` one that did, `<` one that is gone and `>` a new one; the indented diff lines show how each commit's own patch changed. Changes that came in from the base branch are left out."
        )
    } else {
        format!("What changed from {since} to {head} (`git diff {since} {head}`) follows.")
    };
    let diff_part = if delta.diff.len() <= cfg.max_inline_diff_kb * 1000 {
        format!("{what} It is also saved at {}.\n\n```diff\n{}\n```", delta_path.display(), delta.diff)
    } else {
        format!(
            "{what} It is large ({} KB): read it from {} in parts with the Read tool.",
            delta.diff.len() / 1024,
            delta_path.display()
        )
    };
    let (session, cwd, context, checkout) = match run {
        RoundRun::Resume { session, cwd } => (
            session,
            cwd,
            "You reviewed this PR earlier in this session; build on what you read then.".to_string(),
            format!(
                "The new head ({head}) is checked out at {}. Your working directory still holds the commit you reviewed, so read the new code from that folder.",
                head_wt.display()
            ),
        ),
        RoundRun::Fresh { session, earlier } => (
            session,
            head_wt,
            format!(
                "You haven't seen this PR before. Its earlier walkthroughs found this:\n\n{earlier}\nRead the code where you need more than this."
            ),
            format!("Your working directory is a checkout of the new head ({head})."),
        ),
    };
    let commits = if delta.log.trim().is_empty() { "(none)" } else { delta.log.trim() };
    let prompt = cfg.render_prompt(
        prompts::NEW_COMMITS,
        &[
            ("pr", &pr_header(pr)),
            ("since", since),
            ("context", &context),
            ("checkout", &checkout),
            ("commits", commits),
            ("diff", &diff_part),
        ],
    );
    let diff_dir = delta_path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let resumed = matches!(run, RoundRun::Resume { .. });
    let mut extra_dirs = vec![diff_dir];
    if resumed {
        extra_dirs.push(head_wt.to_string_lossy().into_owned());
    }
    let res = Run {
        cfg,
        model: &cfg.assist_model,
        effort: &cfg.assist_effort,
        cwd,
        session: if resumed { Session::Resume(session) } else { Session::New(session) },
        system: None,
        schema: Some(commits_schema()),
        kind: RunKind::Automatic,
        tools: "Read,Grep,Glob",
        extra_dirs,
        name: (!resumed).then(|| format!("assist new commits {} {}", pr.repo_name, pr.label())),
    }
    .exec(&prompt)?;
    let v = res
        .structured
        .ok_or_else(|| anyhow!("the walkthrough of new commits came back without structured output: {}", res.text))?;
    let r = review_from_value(&v, &delta.head, session, res.cost, cwd);
    Ok(Round {
        kind: RoundKind::NewCommits,
        since_sha: delta.since.clone(),
        base_sha: delta.base.clone(),
        head_sha: delta.head.clone(),
        commits: delta.commits,
        rewritten: delta.rewritten,
        walkthrough: r.walkthrough,
        overall: r.overall,
        agent_summary: r.agent_summary,
        significant: v.get("significant").and_then(Value::as_bool),
        how_to_look: v.get("how_to_look").and_then(Value::as_str).unwrap_or_default().trim().to_string(),
        assist_session_id: r.assist_session_id,
        cost_usd: r.cost_usd,
        created_at: r.created_at,
        worktree: r.worktree,
    })
}

/// Walkthrough items for a briefing: id, kind, status, place, title and detail.
fn items_text(items: &[WalkItem]) -> String {
    let mut out = String::new();
    for it in items {
        out.push_str(&format!(
            "- {} [{}] ({:?}) {}:{}-{} — {}\n  {}\n",
            it.id,
            it.kind.label(),
            it.status,
            it.file,
            it.line_start,
            it.line_end,
            it.title,
            it.detail
        ));
    }
    out
}

/// What the review and the rounds after it found, for a new Review Assist session that
/// walks through new commits without having read the PR.
pub fn earlier_walkthroughs(rec: &PrRecord) -> String {
    let Some(r) = rec.review.as_ref() else { return String::new() };
    let mut out = format!(
        "Review (for {}):\nOverall: {}\n\nSummary:\n{}\n\nItems:\n{}",
        short_sha(&r.head_sha),
        r.overall,
        r.agent_summary,
        items_text(&r.walkthrough)
    );
    for (_, round) in rec.follow_ups() {
        out.push('\n');
        out.push_str(&round_text(round));
    }
    out
}

/// One walkthrough of new commits, for the review session.
pub fn round_text(round: &Round) -> String {
    let rebased = if round.rewritten { " The branch was rebased or force-pushed." } else { "" };
    format!(
        "Walkthrough of new commits ({}, head {}).{rebased}\nOverall: {}\n\nItems:\n{}\nSummary:\n{}\n",
        round.describe(),
        short_sha(&round.head_sha),
        round.overall,
        items_text(&round.walkthrough),
        round.agent_summary
    )
}

fn answer_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["answer", "escalate", "actions"],
        "properties": {
            "answer": {
                "type": "string",
                "description": "The complete answer, in Markdown. It is the only text the reviewer sees: put any map, tree, table or list in it in full."
            },
            "escalate": {"type": "string"},
            "actions": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["kind", "body", "item_id"],
                    "properties": {
                        "kind": {"type": "string", "enum": ["approve", "request_changes", "comment", "line_comment", "set_title", "set_description", "resolve_item", "dismiss_item", "reopen_item"]},
                        "body": {"type": "string"},
                        "item_id": {"type": "string"},
                        "path": {"type": "string", "description": "line_comment only: the file, relative to the repo root as in the diff."},
                        "line": {"type": "integer", "description": "line_comment only: the line to comment on, or the last line of a range."},
                        "start_line": {"type": "integer", "description": "line_comment only, for a range: its first line."},
                        "side": {"type": "string", "enum": ["new", "old"], "description": "line_comment only: the version of the file the line numbers are in; new unless the lines were removed."}
                    }
                }
            }
        }
    })
}

pub fn briefing(cfg: &Config, rec: &PrRecord) -> String {
    let Some(r) = rec.review.as_ref() else { return String::new() };
    let items = items_text(&r.walkthrough);
    let mut new_commits = String::new();
    for (_, round) in rec.follow_ups() {
        if new_commits.is_empty() {
            new_commits.push_str(
                "NEW COMMITS SINCE THE REVIEW (oldest first; the latest is what the reviewer sees first)\n\n",
            );
        }
        new_commits.push_str(&round_text(round));
        new_commits.push('\n');
    }
    let header = pr_header(&rec.info);
    let notes = if r.author_notes.is_empty() {
        "(none)".to_string()
    } else {
        r.author_notes.iter().map(|n| format!("- {}\n", n.replace('\n', "\n  "))).collect()
    };
    cfg.render_prompt(
        prompts::BRIEFING,
        &[
            ("pr", &header),
            ("overall", &r.overall),
            ("title", &r.title),
            ("description", &r.description),
            ("author_notes", &notes),
            ("walkthrough", &items),
            ("summary", &r.agent_summary),
            ("new_commits", &new_commits),
        ],
    )
}

pub struct Answer {
    pub answer: String,
    pub escalate: String,
    pub actions: Vec<PrAction>,
    pub cost: f64,
    /// What the session tried to run and wasn't allowed to.
    pub denials: Vec<String>,
}

fn parse_answer(res: RunResult) -> Answer {
    let Some(v) = res.structured else {
        return Answer {
            answer: res.text,
            escalate: String::new(),
            actions: vec![],
            cost: res.cost,
            denials: res.denials,
        };
    };
    let actions = v
        .get("actions")
        .and_then(|a| a.as_array())
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|a| {
            let g = |k: &str| a.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string();
            let mut act = PrAction::new(ActionKind::parse(&g("kind")), g("body"), g("item_id"));
            if act.kind == ActionKind::LineComment {
                act.lines = comment_lines(a);
            }
            act
        })
        .collect();
    Answer {
        answer: v.get("answer").and_then(|x| x.as_str()).unwrap_or_default().to_string(),
        escalate: v.get("escalate").and_then(|x| x.as_str()).unwrap_or_default().trim().to_string(),
        actions,
        cost: res.cost,
        denials: res.denials,
    }
}

/// Where a line comment from the session goes. None when it gave neither file nor line.
fn comment_lines(a: &Value) -> Option<LineRef> {
    let n = |k: &str| a.get(k).and_then(|x| x.as_u64()).unwrap_or(0) as usize;
    let path = a.get("path").and_then(|x| x.as_str()).unwrap_or_default().trim().to_string();
    let (line, first) = (n("line"), n("start_line"));
    if path.is_empty() && line == 0 {
        return None;
    }
    let end = line.max(first);
    let start = if first == 0 || line == 0 { end } else { first.min(line) };
    let side = a.get("side").and_then(|x| x.as_str()).unwrap_or_default().trim();
    let modified = !(side.eq_ignore_ascii_case("old") || side.eq_ignore_ascii_case("left"));
    Some(LineRef { path, start, end, modified, code: String::new() })
}

/// Sends one message to the PR's review session (fast model). Starts the session with the briefing if needed.
/// `on_text` gets the answer so far while it's written.
pub fn ask_session(
    cfg: &Config,
    rec: &PrRecord,
    session_id: &str,
    started: bool,
    cwd: &Path,
    message: &str,
    on_text: &mut dyn FnMut(&str),
) -> Result<Answer> {
    let prompt = if started { message.to_string() } else { format!("{}\n\n---\n\n{message}", briefing(cfg, rec)) };
    let tools = session_tools(cfg.permissions_for(RunKind::User), &rec.info.repo_path);
    let system = cfg.render_prompt(prompts::SESSION_SYSTEM, &[("tools", &tools)]);
    let res = Run {
        cfg,
        model: &cfg.fast_model,
        effort: &cfg.fast_effort,
        cwd,
        session: if started { Session::Resume(session_id) } else { Session::New(session_id) },
        system: Some(&system),
        schema: Some(answer_schema()),
        kind: RunKind::User,
        tools: "Read,Grep,Glob",
        extra_dirs: vec![],
        name: if started { None } else { Some(session_name(rec)) },
    }
    .exec_streaming(&prompt, on_text)?;
    Ok(parse_answer(res))
}

/// Review Assist answers an escalated question, in the session that reviewed the PR. Its
/// text, cost and denials. `on_text` gets the answer so far while it's written.
pub fn ask_assist(
    cfg: &Config,
    assist_session: &str,
    cwd: &Path,
    question: &str,
    on_text: &mut dyn FnMut(&str),
) -> Result<RunResult> {
    let prompt = cfg.render_prompt(prompts::ESCALATION, &[("question", question)]);
    Run {
        cfg,
        model: &cfg.assist_model,
        effort: &cfg.assist_effort,
        cwd,
        session: Session::Resume(assist_session),
        system: None,
        schema: None,
        kind: RunKind::User,
        tools: "Read,Grep,Glob",
        extra_dirs: vec![],
        name: None,
    }
    .exec_streaming(&prompt, on_text)
}

/// How a babysit attempt says it went: `fixed` (it committed a fix), `reran` (it re-ran
/// failed checks without a change) or `gave_up` (the fix needs the author).
pub fn babysit_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["outcome", "summary"],
        "properties": {
            "outcome": {"type": "string", "enum": ["fixed", "reran", "gave_up"]},
            "summary": {"type": "string", "description": "What was wrong and what you did, in a sentence or two"}
        }
    })
}

/// What a babysit attempt is told about where it runs. `repo` is the author's own checkout.
pub fn babysit_system(pr: &PrInfo, repo: &Path) -> String {
    format!(
        "{header}\nYou are babysitting CI on the author's own PR, started from assist. You run headless: nobody \
         answers questions while you work, so decide or give up. Your working directory is a git worktree assist \
         made for babysit, detached at the PR's latest commit. Keep every change in it; never change the author's \
         own checkout of the repo ({repo}) or files outside this folder.",
        header = pr_header(pr),
        repo = repo.display(),
    )
}

/// One babysit attempt: `prompt` in the babysit session (`session`), in babysit's checkout
/// `cwd`, on the Review Assist model with the permissions you picked.
pub fn babysit(cfg: &Config, cwd: &Path, session: Session, system: &str, prompt: &str) -> Result<RunResult> {
    Run {
        cfg,
        model: &cfg.assist_model,
        effort: &cfg.assist_effort,
        cwd,
        session,
        system: Some(system),
        schema: Some(babysit_schema()),
        kind: RunKind::User,
        tools: "Read,Grep,Glob",
        extra_dirs: vec![],
        name: None,
    }
    .exec(prompt)
}

/// What the review session is told it can do with its tools at `level`. `repo` is the
/// reviewer's own checkout, which it must leave alone.
pub fn session_tools(level: AgentPermissions, repo: &Path) -> String {
    let repo = repo.display();
    let common = format!(
        "Answer from the briefing first, and use your tools for checks in the checkout (your working directory). \
         When the reviewer asks for something beyond the actions below, for example to create a GitHub issue with \
         gh, to run the tests or to try a change, do it with your tools instead of saying you can only act on the \
         PR, and say in `answer` what you did. Keep using `actions` for the kinds it lists (reviews, comments, \
         title, description, items): the reviewer confirms those in the app. Keep file changes in this checkout, a \
         git worktree assist made for the PR; never change the reviewer's own checkout of the repo ({repo}) or \
         files outside this folder."
    );
    match level {
        AgentPermissions::ReadOnly => {
            "Answer from the briefing first. You may use Read, Grep and Glob for quick checks in \
             the checkout (your working directory). You can't run commands or change anything yourself: you act \
             only through `actions` below. When the reviewer asks for anything else, say they can do it by \
             continuing the session in Claude Code (the Open in Claude Code button)."
                .to_string()
        }
        AgentPermissions::ClaudeCode => format!(
            "{common} You run with the reviewer's own Claude Code tools, skills, MCP servers, permission rules and \
             permission mode, as in their terminal: what those allow runs, anything else is denied. So try what \
             they ask (gh included) instead of assuming you can't. Don't try another way around a denial; the \
             reviewer sees what was denied and can continue in Claude Code. Don't push or post anything unless \
             they asked."
        ),
        AgentPermissions::Full => format!(
            "{common} You run with full access: every tool runs without asking, so do only what the reviewer asked, \
             and check with them before anything hard to undo (pushing, posting, deleting)."
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_review_reads_the_overview_fields() {
        let v = json!({
            "title": "t", "description": "d", "author_notes": [], "overall": "Merge it.", "agent_summary": "s",
            "part": "Adds the Chirp service.",
            "how": [{"text": "Splits the text", "file": "a.rb", "line": 12}, {"text": "No file"}],
            "touches": ["app/services", "the image"],
            "merge": "Merge as is.", "stack_goal": "Narration with Chirp.", "stack_name": "Chirp narration",
            "walkthrough": []
        });
        let r = review_from_value(&v, "abc", "sess", 0.0, Path::new("/wt"));
        assert_eq!(r.part, "Adds the Chirp service.");
        assert_eq!(r.how.len(), 2);
        assert_eq!((r.how[0].file.as_str(), r.how[0].line), ("a.rb", 12));
        assert_eq!((r.how[1].file.as_str(), r.how[1].line), ("", 0), "a step needn't name a file");
        assert_eq!(r.touches, vec!["app/services".to_string(), "the image".to_string()]);
        assert_eq!(
            (r.merge.as_str(), r.stack_goal.as_str(), r.stack_name.as_str()),
            ("Merge as is.", "Narration with Chirp.", "Chirp narration")
        );
        assert_eq!(r.lede(), "Adds the Chirp service.");
    }

    #[test]
    fn the_prompt_lists_the_stack_bottom_up_and_marks_this_pr() {
        use crate::model::{StackMember, StackPos};
        let alone = crate::actions::tests::info(5);
        assert_eq!(stack_text(&alone), "This PR is not part of a stack.");

        let members = (1..=3)
            .map(|p| StackMember { label: format!("#{}", 10 + p), title: format!("Part {p}"), position: p })
            .collect();
        let stacked = PrInfo {
            stack: Some(StackPos {
                id: "s".into(),
                position: 2,
                size: 3,
                members,
                base: Some("main".into()),
                ..Default::default()
            }),
            ..crate::actions::tests::info(12)
        };
        let text = stack_text(&stacked);
        assert!(text.contains("stack of 3 open PRs that lands in main"), "{text}");
        let lines: Vec<&str> = text.lines().skip(1).collect();
        assert_eq!(lines, vec!["1. #11 Part 1", "2. #12 Part 2  <- this PR", "3. #13 Part 3"]);
    }

    #[test]
    fn a_joint_answer_goes_to_each_pr_by_its_label() {
        let member = |n: u64| JointMember {
            info: PrInfo { number: Some(n), head_sha: format!("{n}{n}"), ..crate::actions::tests::reviewed().info },
            diff: String::new(),
            diff_path: format!("/d/{n}.diff").into(),
            author_comments: String::new(),
            worktree: format!("/wt/{n}").into(),
        };
        let one = |pr: &str, title: &str| {
            json!({"pr": pr, "title": title, "description": "", "author_notes": [], "overall": "o", "agent_summary": "s",
                   "walkthrough": [{"title": "t", "detail": "Fixed by #13.", "kind": "issue", "file": "a.rs", "line_start": 1, "line_end": 1, "order_reason": "r"}]})
        };
        let members = [member(12), member(13), member(14)];
        // Out of order, and #14 missing.
        let v = json!({"reviews": [one("#13", "second"), one("#12", "first")]});
        let got = joint_reviews(&v, &members, "sid", 1.5, Path::new("/wt/12"));
        let first = got[0].as_ref().unwrap();
        assert_eq!((first.title.as_str(), first.head_sha.as_str()), ("first", "1212"));
        assert_eq!(got[1].as_ref().unwrap().title, "second");
        assert!(got[2].is_err(), "a PR the answer leaves out gets no review");
        // Every review resumes in the folder the joint session ran in.
        assert_eq!(first.worktree.as_deref(), Some(Path::new("/wt/12")));
        assert_eq!((first.assist_session_id.as_str(), first.cost_usd), ("sid", 1.5));
        // Labels it doesn't recognize fall back to the order.
        let v = json!({"reviews": [one("first", "a"), one("PR 13", "b"), one("", "c")]});
        let got = joint_reviews(&v, &members, "sid", 0., Path::new("/wt/12"));
        assert_eq!(got.iter().map(|r| r.as_ref().unwrap().title.clone()).collect::<Vec<_>>(), ["a", "b", "c"]);
        let schema = joint_schema();
        assert_eq!(schema["properties"]["reviews"]["items"]["required"][0], "pr");
    }

    #[test]
    fn reads_the_last_complete_review_from_a_transcript() {
        let dir = std::env::temp_dir().join(format!("assist-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("s.jsonl");
        let call = |input: Value| {
            json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "name": "StructuredOutput", "input": input}]}}).to_string()
        };
        let full = |title: &str| {
            json!({"title": title, "description": "d", "author_notes": ["Careful with X."], "overall": "o", "agent_summary": "s",
                   "walkthrough": [{"title": "t", "detail": "x", "kind": "issue", "file": "a.rs", "line_start": 3, "line_end": 2, "order_reason": "r"}]})
        };
        let lines = [
            "not json".to_string(),
            call(full("first")),
            call(json!({"title": "incomplete"})),
            call(full("last")),
            json!({"type": "cost-state"}).to_string(),
        ];
        std::fs::write(&path, lines.join("\n")).unwrap();
        let v = finished_review_in(&path).expect("a review");
        let r = review_from_value(&v, "abc", "sid", 0.0, Path::new("/wt"));
        assert_eq!(r.title, "last");
        assert_eq!(r.author_notes, vec!["Careful with X.".to_string()]);
        assert_eq!(r.walkthrough.len(), 1);
        assert_eq!((r.walkthrough[0].line_start, r.walkthrough[0].line_end), (3, 3));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_briefing_includes_the_walkthroughs_of_new_commits() {
        let cfg = Config::default();
        let mut rec = crate::actions::tests::reviewed();
        let plain = briefing(&cfg, &rec);
        assert!(!plain.contains("NEW COMMITS"));
        let v = json!({"title": "", "description": "", "author_notes": [], "overall": "Adds the retry.", "agent_summary": "Retry loop in net.rs.",
                       "walkthrough": [{"title": "Retries forever", "detail": "No cap.", "kind": "issue", "file": "net.rs", "line_start": 9, "line_end": 9, "order_reason": "r"}]});
        let r = review_from_value(&v, "bbb", "s", 0.0, Path::new("/wt"));
        rec.add_round(Round {
            kind: RoundKind::NewCommits,
            since_sha: "a".repeat(40),
            base_sha: "a".repeat(40),
            head_sha: "b".repeat(40),
            commits: 2,
            rewritten: false,
            walkthrough: r.walkthrough,
            overall: r.overall,
            agent_summary: r.agent_summary,
            assist_session_id: "s".into(),
            cost_usd: 0.,
            created_at: chrono::Utc::now(),
            worktree: None,
            ..Default::default()
        });
        let b = briefing(&cfg, &rec);
        assert!(b.starts_with(&plain.trim_end()[..plain.trim_end().len() - 1]), "the review's briefing comes first");
        for part in [
            "2 commits since aaaaaaa",
            "Adds the retry.",
            "- W2 [issue] (Open) net.rs:9-9 — Retries forever",
            "Retry loop in net.rs.",
        ] {
            assert!(b.contains(part), "{part} missing from:\n{b}");
        }
        assert!(earlier_walkthroughs(&rec).contains("Retries forever"), "a fresh run hears what was found");
    }

    #[test]
    fn the_session_puts_line_comments_on_lines_of_either_side() {
        let structured = json!({"answer": "Added.", "escalate": "", "actions": [
            {"kind": "line_comment", "body": "Check for None here.", "item_id": "", "path": "src/a.rs", "line": 14, "start_line": 12},
            {"kind": "line_comment", "body": "Why remove this?", "item_id": "", "path": "src/a.rs", "line": 7, "side": "old"},
            {"kind": "line_comment", "body": "Here.", "item_id": ""},
            {"kind": "comment", "body": "Overall fine.", "item_id": "", "path": "src/a.rs", "line": 3}
        ]});
        let a =
            parse_answer(RunResult { structured: Some(structured), text: String::new(), cost: 0.0, denials: vec![] });
        let lines: Vec<Option<LineRef>> = a.actions.iter().map(|a| a.lines.clone()).collect();
        let at =
            |start, end, modified| Some(LineRef { path: "src/a.rs".into(), start, end, modified, code: String::new() });
        assert_eq!(lines, vec![at(12, 14, true), at(7, 7, false), None, None]);
        assert_eq!(a.actions[0].kind, ActionKind::LineComment);
        assert_eq!(a.actions[0].body, "Check for None here.");
    }

    fn args(run: &Run) -> Vec<String> {
        run.command().get_args().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn automatic_runs_stay_read_only_and_yours_follow_the_permission_level() {
        let dir = std::env::temp_dir();
        for level in
            [None, Some(AgentPermissions::ReadOnly), Some(AgentPermissions::ClaudeCode), Some(AgentPermissions::Full)]
        {
            let cfg = Config { agent_permissions: level, ..Config::default() };
            let run = |kind| Run {
                cfg: &cfg,
                model: "opus",
                effort: "",
                cwd: &dir,
                session: Session::New("s"),
                system: None,
                schema: None,
                kind,
                tools: "Read,Grep,Glob",
                extra_dirs: vec![],
                name: None,
            };
            let auto = args(&run(RunKind::Automatic));
            assert!(auto.windows(2).any(|w| w == ["--tools", "Read,Grep,Glob"]), "{level:?}: {auto:?}");
            assert!(auto.windows(2).any(|w| w == ["--setting-sources", ""]), "{level:?}: {auto:?}");
            assert!(auto.contains(&"--safe-mode".to_string()));

            let user = args(&run(RunKind::User));
            let expected = permissions::cli_args(level.unwrap_or(AgentPermissions::ReadOnly), "Read,Grep,Glob", None);
            assert!(user.windows(expected.len()).any(|w| w == expected.as_slice()), "{level:?}: {user:?}");
            if level.is_some_and(|l| l != AgentPermissions::ReadOnly) {
                assert!(user.windows(2).any(|w| w == ["--setting-sources", "user"]), "{level:?}: {user:?}");
                assert!(!user.contains(&"--tools".to_string()), "the default tools: {user:?}");
            }
        }
    }

    #[test]
    fn your_runs_at_the_claude_code_level_get_the_rules_of_your_clone() {
        let clone = std::env::temp_dir().join(format!("assist-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(clone.join(".git")).unwrap();
        std::fs::create_dir_all(clone.join(".claude")).unwrap();
        std::fs::write(clone.join(".claude/settings.local.json"), r#"{"permissions": {"allow": ["Bash(gh api:*)"]}}"#)
            .unwrap();
        let rules = r#"{"permissions":{"allow":["Bash(gh api:*)"]}}"#;
        for (level, kind, gets_them) in [
            (AgentPermissions::ClaudeCode, RunKind::User, true),
            (AgentPermissions::ClaudeCode, RunKind::Automatic, false),
            (AgentPermissions::Full, RunKind::User, false),
        ] {
            let cfg = Config { agent_permissions: Some(level), ..Config::default() };
            let run = Run {
                cfg: &cfg,
                model: "opus",
                effort: "",
                cwd: &clone,
                session: Session::New("s"),
                system: None,
                schema: None,
                kind,
                tools: "Read,Grep,Glob",
                extra_dirs: vec![],
                name: None,
            };
            let a = args(&run);
            assert_eq!(a.windows(2).any(|w| w == ["--settings", rules]), gets_them, "{level:?} {kind:?}: {a:?}");
        }
        std::fs::remove_dir_all(clone).unwrap();
    }

    #[test]
    fn the_session_hears_what_it_may_do_at_each_level() {
        let repo = Path::new("/Users/me/src/app");
        let ro = session_tools(AgentPermissions::ReadOnly, repo);
        assert!(ro.contains("Read, Grep and Glob") && ro.contains("Open in Claude Code"), "{ro}");
        for level in [AgentPermissions::ClaudeCode, AgentPermissions::Full] {
            let t = session_tools(level, repo);
            assert!(t.contains("create a GitHub issue with gh"), "{t}");
            assert!(t.contains("never change the reviewer's own checkout of the repo (/Users/me/src/app)"), "{t}");
        }
        assert!(session_tools(AgentPermissions::ClaudeCode, repo).contains("anything else is denied"));
        assert!(session_tools(AgentPermissions::Full, repo).contains("without asking"));
        // An edited session prompt that leaves the level out still gets it, at the end.
        let mut cfg = Config::default();
        cfg.set_prompt(prompts::SESSION_SYSTEM, "Be brief.");
        let full = session_tools(AgentPermissions::Full, repo);
        let sys = cfg.render_prompt(prompts::SESSION_SYSTEM, &[("tools", &full)]);
        assert_eq!(sys, format!("Be brief.\n\n{full}"));
    }

    #[test]
    fn denials_in_the_result_come_with_the_answer() {
        let out: CliOut = serde_json::from_value(json!({
            "type": "result", "subtype": "success", "is_error": false, "result": "I couldn't run it.",
            "total_cost_usd": 0.01,
            "permission_denials": [{"tool_name": "Bash", "tool_use_id": "t1", "tool_input": {"command": "gh issue create --title x", "description": "d"}}]
        }))
        .unwrap();
        let a = parse_answer(out.into_result().unwrap());
        assert_eq!(a.answer, "I couldn't run it.");
        assert_eq!(a.denials, vec!["Bash: gh issue create --title x".to_string()]);
    }

    /// A stand-in for `claude` that reads the prompt and prints `out`.
    fn fake_claude(dir: &Path, out: &str) -> String {
        use std::os::unix::fs::PermissionsExt as _;
        let data = dir.join("out.jsonl");
        std::fs::write(&data, out).unwrap();
        let bin = dir.join("claude");
        std::fs::write(&bin, format!("#!/bin/sh\ncat > /dev/null\ncat '{}'\necho done >&2\n", data.display())).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        bin.to_string_lossy().into_owned()
    }

    #[test]
    fn a_streamed_answer_shows_as_it_comes_and_ends_as_the_result() {
        let dir = std::env::temp_dir().join(format!("assist-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = Config {
            claude_bin: fake_claude(&dir, include_str!("fixtures/stream-structured.jsonl")),
            ..Config::default()
        };
        let run = Run {
            cfg: &cfg,
            model: "haiku",
            effort: "",
            cwd: &dir,
            session: Session::New("s"),
            system: None,
            schema: Some(answer_schema()),
            kind: RunKind::Automatic,
            tools: "Read,Grep,Glob",
            extra_dirs: vec![],
            name: None,
        };
        let mut shown = Vec::new();
        let res = run.exec_streaming("hi", &mut |t| shown.push(t.to_string())).unwrap();
        let a = parse_answer(res);
        assert!(shown.len() > 3, "{shown:?}");
        assert_eq!(shown.last(), Some(&a.answer));
        assert!(a.answer.ends_with("celebrate 🎉."), "{}", a.answer);
        assert!(a.escalate.is_empty() && a.actions.is_empty());
        assert!(a.cost > 0.0);

        // A run that ends without a result says what it printed.
        let cfg = Config { claude_bin: fake_claude(&dir, "{\"type\":\"system\"}\n"), ..cfg.clone() };
        let err = Run { cfg: &cfg, ..run }.exec_streaming("hi", &mut |_| {}).err().unwrap();
        assert!(err.to_string().contains("no result: done"), "{err}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Streams one real answer on Haiku (costs a little): `cargo test live_stream -- --ignored`.
    #[test]
    #[ignore]
    fn live_stream_shows_the_answer_as_it_comes() {
        let cfg = Config::default();
        let dir = std::env::temp_dir();
        let run = |schema: Option<Value>, prompt: &str| {
            let mut shown = Vec::new();
            let res = Run {
                cfg: &cfg,
                model: "haiku",
                effort: "low",
                cwd: &dir,
                session: Session::New(&uuid::Uuid::new_v4().to_string()),
                system: None,
                schema,
                kind: RunKind::Automatic,
                tools: "Read,Grep,Glob",
                extra_dirs: vec![],
                name: None,
            }
            .exec_streaming(prompt, &mut |t| shown.push(t.to_string()))
            .unwrap();
            (shown, res)
        };
        let (shown, res) =
            run(Some(answer_schema()), "Answer in three sentences: why do tests matter? No actions, empty escalate.");
        let a = parse_answer(res);
        assert!(shown.len() > 2, "{shown:?}");
        assert_eq!(shown.last(), Some(&a.answer));
        let (shown, res) = run(None, "Answer in three sentences: why do tests matter?");
        assert!(shown.len() > 2, "{shown:?}");
        assert_eq!(shown.last(), Some(&res.text));
    }

    #[test]
    fn no_review_in_a_transcript_that_stopped_early() {
        let dir = std::env::temp_dir().join(format!("assist-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("s.jsonl");
        std::fs::write(
            &path,
            json!({"type": "assistant", "message": {"content": [{"type": "text", "text": "reading files"}]}})
                .to_string(),
        )
        .unwrap();
        assert!(finished_review_in(&path).is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
