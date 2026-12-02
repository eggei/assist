//! Prompt feedback: a development tool for tuning assist's prompts before release. It is not
//! part of the product and comes out once the default prompts are settled (see
//! `docs/prompt-feedback.md` for what to remove).
//!
//! You flag text an agent wrote (highlight part of it, or take the whole block) and say what
//! would serve you better. An improver run on the Review Assist model works out why the prompt
//! produced that text, then either adds a small piece of *guidance* to a prompt or holds the
//! feedback in the log until more like it comes in.
//!
//! Guidance is kept apart from the templates: it is appended when a prompt is sent, every
//! change is a new version of that prompt's guidance, and any version can be restored.
//! Everything lives in `guidance.json` in assist's home folder.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::agent::{self, Run, Session};
use crate::config::{Config, home};
use crate::model::{PrRecord, Role};
use crate::prompts;

/// Bump when the file changes meaning in a way an older build would get wrong.
pub const FORMAT: u32 = 1;

/// The prompts guidance can go into: the ones whose answers you can flag.
pub const TARGETS: &[&str] = &[prompts::REVIEW, prompts::SESSION_SYSTEM, prompts::ESCALATION, prompts::ADVISE];

/// What the agent reads above the guidance.
const HEADING: &str = "Guidance from the reviewer's feedback on earlier output. Follow it where it applies; where it conflicts with the instructions above, it wins:";

/// One version of one prompt's guidance.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Version {
    pub prompt: String,
    /// Counts from 1 within each prompt. Version 0 is no guidance.
    pub n: u32,
    pub text: String,
    pub at: DateTime<Utc>,
    /// What changed, in a few words.
    pub why: String,
    #[serde(default)]
    pub feedback_id: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    /// The improver is still working on it.
    #[default]
    Thinking,
    /// It changed a prompt's guidance.
    Applied,
    /// It kept the feedback in the log and changed nothing.
    Held,
    Failed,
}

/// One piece of feedback and what came of it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Feedback {
    /// F1, F2, … so the improver can refer to earlier ones.
    pub id: String,
    pub at: DateTime<Utc>,
    pub pr: String,
    pub pr_title: String,
    /// The prompt that produced the text.
    pub source: String,
    /// Where the text was, e.g. "Verdict" or "Walkthrough item W3".
    pub block: String,
    pub block_text: String,
    /// The part you highlighted. Empty when you flagged the whole block.
    pub quote: String,
    pub comment: String,
    pub outcome: Outcome,
    /// The prompt and guidance version it produced, when it changed one.
    #[serde(default)]
    pub version: Option<(String, u32)>,
    /// The improver's words to you.
    #[serde(default)]
    pub reply: String,
    /// Why the prompt led the agent to write the text, as the improver sees it.
    #[serde(default)]
    pub diagnosis: String,
    /// Earlier feedback this one builds on.
    #[serde(default)]
    pub related: Vec<String>,
    #[serde(default)]
    pub cost: f64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    pub format: u32,
    pub versions: Vec<Version>,
    pub feedback: Vec<Feedback>,
}

pub fn path() -> PathBuf {
    home().join("guidance.json")
}

impl Store {
    /// Reads `guidance.json`. A file that doesn't parse is moved aside (and logged) rather
    /// than overwritten by the next save.
    pub fn load() -> Self {
        Self::load_from(&path())
    }

    fn load_from(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else { return Self { format: FORMAT, ..Self::default() } };
        match serde_json::from_str::<Store>(&text) {
            Ok(mut s) => {
                s.format = FORMAT;
                s
            }
            Err(e) => {
                let aside = path.with_extension("json.bad");
                log::warn!("{} doesn't parse ({e}); moved it to {}", path.display(), aside.display());
                let _ = std::fs::rename(path, aside);
                Self { format: FORMAT, ..Self::default() }
            }
        }
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&path())
    }

    fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(tmp, path)?;
        Ok(())
    }

    /// The guidance a prompt is sent with now. Empty when it has none.
    pub fn current(&self, prompt: &str) -> &str {
        self.latest(prompt).map(|v| v.text.as_str()).unwrap_or("")
    }

    /// The version a prompt's guidance is at now. 0 when it never had any.
    pub fn current_n(&self, prompt: &str) -> u32 {
        self.latest(prompt).map(|v| v.n).unwrap_or(0)
    }

    fn latest(&self, prompt: &str) -> Option<&Version> {
        self.versions.iter().rev().find(|v| v.prompt == prompt)
    }

    /// Every prompt's guidance now, leaving out the empty ones.
    pub fn all_current(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for v in &self.versions {
            out.insert(v.prompt.clone(), v.text.clone());
        }
        out.retain(|_, t| !t.trim().is_empty());
        out
    }

    /// A prompt's versions, newest first.
    pub fn history(&self, prompt: &str) -> Vec<&Version> {
        self.versions.iter().rev().filter(|v| v.prompt == prompt).collect()
    }

    /// Saves a new version of a prompt's guidance. Returns its number, or None when the text
    /// is what the prompt already has.
    pub fn set(&mut self, prompt: &str, text: &str, why: &str, feedback_id: Option<String>) -> Option<u32> {
        let text = text.trim();
        if text == self.current(prompt).trim() {
            return None;
        }
        let n = self.current_n(prompt) + 1;
        self.versions.push(Version {
            prompt: prompt.to_string(),
            n,
            text: text.to_string(),
            at: Utc::now(),
            why: why.trim().to_string(),
            feedback_id,
        });
        Some(n)
    }

    /// Makes version `n` of a prompt's guidance current again, as a new version. Version 0
    /// is no guidance.
    pub fn restore(&mut self, prompt: &str, n: u32) -> Option<u32> {
        let text = if n == 0 {
            String::new()
        } else {
            self.versions.iter().find(|v| v.prompt == prompt && v.n == n)?.text.clone()
        };
        self.set(prompt, &text, &format!("Restored version {n}"), None)
    }

    /// A new id for the next piece of feedback.
    pub fn next_id(&self) -> String {
        format!("F{}", self.feedback.len() + 1)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Feedback> {
        self.feedback.iter_mut().find(|f| f.id == id)
    }

    /// Feedback whose improver run was cut off by quitting: nothing will answer it now.
    /// Returns whether anything changed.
    pub fn recover(&mut self) -> bool {
        let mut changed = false;
        for f in self.feedback.iter_mut().filter(|f| f.outcome == Outcome::Thinking) {
            f.outcome = Outcome::Failed;
            f.reply = "assist closed before the improver answered. Send it again if it still matters.".into();
            changed = true;
        }
        changed
    }
}

/// The prompt as sent: the rendered template, then the guidance, if any.
pub fn with_guidance(prompt: String, guidance: Option<&String>) -> String {
    match guidance.map(|g| g.trim()) {
        Some(g) if !g.is_empty() => format!("{prompt}\n\n{HEADING}\n{g}"),
        _ => prompt,
    }
}

/// The window's selection, if it lies inside the block's text: what you highlighted before
/// pressing feedback. A selection somewhere else gives an empty quote (the whole block).
/// Compared by letters and digits only, since the block is Markdown and the selection is
/// the rendered text.
pub fn quote_from_selection(block_text: &str, selection: &str) -> String {
    let norm = |t: &str| t.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let wanted = norm(selection);
    if wanted.is_empty() || !norm(block_text).contains(&wanted) {
        return String::new();
    }
    selection.trim().to_string()
}

/// Text an agent wrote, that you can flag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Verdict,
    /// Review Assist's title and description.
    Description,
    AuthorNotes,
    /// A walkthrough item, by id.
    Item(String),
    Briefing,
    /// A chat message, by index.
    Chat(usize),
}

impl Block {
    /// Unique within a PR, for matching cards to blocks.
    pub fn id(&self) -> String {
        match self {
            Block::Verdict => "verdict".into(),
            Block::Description => "description".into(),
            Block::AuthorNotes => "author-notes".into(),
            Block::Item(id) => format!("item-{id}"),
            Block::Briefing => "briefing".into(),
            Block::Chat(i) => format!("chat-{i}"),
        }
    }

    pub fn label(&self) -> String {
        match self {
            Block::Verdict => "Verdict".into(),
            Block::Description => "Title and description".into(),
            Block::AuthorNotes => "Notes from the author".into(),
            Block::Item(id) => format!("Walkthrough item {id}"),
            Block::Briefing => "Briefing for the review session".into(),
            Block::Chat(i) => format!("Chat message {}", i + 1),
        }
    }

    /// The prompt whose answer this text is.
    pub fn source(&self, rec: &PrRecord) -> &'static str {
        match self {
            Block::Chat(i) if rec.chat.get(*i).is_some_and(|m| m.role == Role::Assist) => prompts::ESCALATION,
            Block::Chat(_) => prompts::SESSION_SYSTEM,
            _ => prompts::REVIEW,
        }
    }

    /// The block's text as the agent wrote it. None when it's gone (a new review, say).
    pub fn text(&self, rec: &PrRecord) -> Option<String> {
        if let Block::Chat(i) = self {
            let m = rec.chat.get(*i)?;
            return matches!(m.role, Role::Assistant | Role::Assist).then(|| m.text.clone());
        }
        let r = rec.review.as_ref()?;
        Some(match self {
            Block::Verdict => r.overall.clone(),
            Block::Description => format!("Title: {}\n\n{}", r.title, r.description),
            Block::AuthorNotes => r.author_notes.iter().map(|n| format!("- {n}")).collect::<Vec<_>>().join("\n"),
            Block::Item(id) => {
                let i = r.walkthrough.iter().find(|i| &i.id == id)?;
                format!(
                    "[{}] {}\n{}\n({}:{}-{}; placed here because: {})",
                    i.kind.label(),
                    i.title,
                    i.detail,
                    i.file,
                    i.line_start,
                    i.line_end,
                    i.order_reason
                )
            }
            Block::Briefing => r.agent_summary.clone(),
            Block::Chat(_) => unreachable!(),
        })
    }

    /// What the improver needs around the block: the PR, the review it came from and, for a
    /// chat answer, the question it answered.
    pub fn context(&self, rec: &PrRecord) -> String {
        let mut out = agent::pr_header(&rec.info);
        if let Some(r) = &rec.review {
            out.push_str(&format!(
                "\nREVIEW ASSIST'S RESULT (for head {})\nOverall: {}\nTitle: {}\nDescription:\n{}\n\nAuthor's notes:\n{}\n\nWalkthrough:\n",
                r.head_sha,
                r.overall,
                r.title,
                r.description,
                if r.author_notes.is_empty() { "(none)".to_string() } else { r.author_notes.join("\n---\n") },
            ));
            for i in &r.walkthrough {
                out.push_str(&format!(
                    "- {} [{}] {} ({}:{}): {}\n",
                    i.id,
                    i.kind.label(),
                    i.title,
                    i.file,
                    i.line_start,
                    i.detail
                ));
            }
            if r.walkthrough.is_empty() {
                out.push_str("(no items)\n");
            }
        } else {
            out.push_str("\n(The PR has no review.)\n");
        }
        if let Block::Chat(i) = self {
            let asked = rec.chat[..(*i).min(rec.chat.len())].iter().rev().find(|m| m.role == Role::User);
            if let Some(q) = asked {
                out.push_str(&format!(
                    "\nTHE QUESTION THE CHAT MESSAGE ANSWERS{}\n{}\n",
                    q.context.as_deref().map(|c| format!(" (asked from: {c})")).unwrap_or_default(),
                    q.text
                ));
            }
        }
        out
    }
}

/// What the improver decided.
#[derive(Debug, PartialEq)]
pub struct Decision {
    pub apply: bool,
    pub prompt: String,
    pub guidance: String,
    pub diagnosis: String,
    pub reply: String,
    pub related: Vec<String>,
    pub cost: f64,
}

const IMPROVER: &str = "You tune the prompts of assist, a pull request review app, from its user's feedback. assist sends prompts to Claude agents; their answers become the text the user reads: a review's verdict, title and description, walkthrough items, a briefing for the Q&A session, and chat answers. The user just flagged one piece of that text and said what would serve them better.

Work out why the prompt led the agent to write that text, then decide whether the prompt should change.

Each prompt is a fixed template plus a short list of guidance, learned from earlier feedback and appended when the prompt is sent. You change only the guidance, never a template.

Decide one of:
- apply: the feedback shows a lasting preference about how the agent should write or what it should include or leave out, and the template plus the current guidance don't get it across (or get it across badly). Also apply when this feedback repeats earlier held feedback, so together they show a pattern; list those in related.
- hold: it is likely a one-off: a slip on this PR's facts, ordinary variance where the prompt already asks for the right thing, a preference tied to this PR's content, or too little to go on for a general rule. It stays in the log and you will see it with the next feedback, so a pattern can still emerge.

When you apply, change as little as possible: add one short bullet, or reword or merge one existing bullet. Don't rewrite the list. Each bullet is a general instruction to the agent (\"Keep the verdict to two sentences.\"), never about this PR, and doesn't repeat what the template already says. Keep a prompt's list under about 12 bullets, merging bullets that overlap. Return that prompt's whole new guidance (Markdown bullets) in guidance. Change the prompt that produced the text unless the fix clearly belongs to another one.

If you can't tell from the text alone whether the agent got the facts right, you may glance at the PR's code with Read, Grep and Glob (your working directory is a checkout of it when one exists). Don't go deep: this is about the prompt, not the review.

Return:
- decision: apply or hold.
- prompt: the key of the prompt you changed, or would change if more feedback like this comes in.
- guidance: the prompt's whole new guidance when you apply; empty when you hold.
- diagnosis: two or three sentences on why the prompt led the agent to write what it wrote.
- reply: one to three plain sentences to the user. When you apply, say what you changed. When you hold, say so and why, for example \"This looks specific to this PR, so I'll keep it in mind and wait for more feedback like it.\"
- related: ids of earlier feedback this one builds on, if any.";

fn schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["decision", "prompt", "guidance", "diagnosis", "reply", "related"],
        "properties": {
            "decision": {"type": "string", "enum": ["apply", "hold"]},
            "prompt": {"type": "string", "enum": TARGETS},
            "guidance": {"type": "string"},
            "diagnosis": {"type": "string"},
            "reply": {"type": "string"},
            "related": {"type": "array", "items": {"type": "string"}}
        }
    })
}

fn clip(s: &str, n: usize) -> String {
    let s = s.trim();
    if s.chars().count() > n { format!("{}…", s.chars().take(n).collect::<String>()) } else { s.to_string() }
}

/// The improver's prompt: its instructions, every target prompt with its guidance, the
/// earlier feedback, then the new feedback and its context.
pub fn improver_prompt(cfg: &Config, store: &Store, new: &Feedback, context: &str) -> String {
    let mut out = format!("{IMPROVER}\n\nPROMPTS\n");
    for key in TARGETS {
        let d = prompts::def(key);
        let g = store.current(key);
        out.push_str(&format!(
            "\n=== {key}: {} ===\nWhen it is sent: {}\nTemplate:\n{}\n\nCurrent guidance (version {}):\n{}\n",
            d.name,
            d.about,
            cfg.prompt(key),
            store.current_n(key),
            if g.trim().is_empty() { "(none)" } else { g },
        ));
    }
    out.push_str("\nEARLIER FEEDBACK (oldest first)\n");
    let earlier: Vec<&Feedback> = store.feedback.iter().filter(|f| f.id != new.id).collect();
    if earlier.is_empty() {
        out.push_str("(none yet)\n");
    }
    for f in earlier.iter().skip(earlier.len().saturating_sub(50)) {
        let what = match (f.outcome, &f.version) {
            (Outcome::Applied, Some((p, n))) => format!("applied to {p} as version {n}"),
            (Outcome::Applied, None) => "applied".into(),
            (Outcome::Held, _) => "held".into(),
            (Outcome::Failed, _) => "failed".into(),
            (Outcome::Thinking, _) => "in progress".into(),
        };
        out.push_str(&format!(
            "- {} ({}, {} on PR {}, from prompt {}): {what}\n  highlighted: {}\n  feedback: {}\n  your reply then: {}\n",
            f.id,
            f.at.format("%Y-%m-%d"),
            f.block,
            f.pr,
            f.source,
            if f.quote.is_empty() { "(the whole block)".into() } else { format!("\"{}\"", clip(&f.quote, 300)) },
            clip(&f.comment, 600),
            clip(&f.reply, 300),
        ));
    }
    out.push_str(&format!(
        "\nTHE NEW FEEDBACK ({})\nPrompt that produced the text: {}\nWhere it is in the app: {}\n\nThe block's full text:\n{}\n\nThe part the user highlighted: {}\n\nTheir feedback:\n{}\n\nCONTEXT\n{context}",
        new.id,
        new.source,
        new.block,
        new.block_text,
        if new.quote.is_empty() { "(nothing: the feedback is about the whole block)".into() } else { format!("\"{}\"", new.quote) },
        new.comment,
    ));
    out
}

fn decision_from(v: &Value, cost: f64) -> Result<Decision> {
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or_default().trim().to_string();
    let prompt = s("prompt");
    if !TARGETS.contains(&prompt.as_str()) {
        return Err(anyhow!("the improver named an unknown prompt: {prompt:?}"));
    }
    let guidance = s("guidance");
    let apply = s("decision") == "apply" && !guidance.is_empty();
    Ok(Decision {
        apply,
        prompt,
        guidance: if apply { guidance } else { String::new() },
        diagnosis: s("diagnosis"),
        reply: s("reply"),
        related: v
            .get("related")
            .and_then(|x| x.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
            .unwrap_or_default(),
        cost,
    })
}

/// Runs the improver on new feedback, in a fresh session on the Review Assist model.
pub fn improve(cfg: &Config, store: &Store, new: &Feedback, context: &str, cwd: &Path) -> Result<Decision> {
    let prompt = improver_prompt(cfg, store, new, context);
    let res = Run {
        cfg,
        model: &cfg.assist_model,
        effort: "",
        cwd,
        session: Session::New(&uuid::Uuid::new_v4().to_string()),
        system: None,
        schema: Some(schema()),
        tools: "Read,Grep,Glob",
        extra_dirs: vec![],
        name: Some(format!("assist feedback {}", new.id)),
    }
    .exec(&prompt)?;
    let v = res.structured.ok_or_else(|| anyhow!("the improver returned no result: {}", clip(&res.text, 300)))?;
    decision_from(&v, res.cost)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ChatMsg, ItemKind, ItemStatus, PrInfo, Review, SourceKind, WalkItem};

    fn temp_file() -> PathBuf {
        std::env::temp_dir().join(format!("assist-guidance-{}", uuid::Uuid::new_v4())).join("guidance.json")
    }

    fn rec() -> PrRecord {
        let info: PrInfo = serde_json::from_value(json!({
            "source": "Gh", "repo_path": "/r", "repo_name": "o/r", "number": 7, "branch": "b",
            "base": "main", "head_sha": "abc", "title": "t", "body": "", "author": "a",
            "url": null, "is_draft": false
        }))
        .unwrap();
        assert_eq!(info.source, SourceKind::Gh);
        let mut r = PrRecord::new(info);
        r.review = Some(Review {
            head_sha: "abc".into(),
            title: "Add retries".into(),
            description: "Retries **failed** fetches.".into(),
            author_notes: vec!["Watch the backoff.".into()],
            walkthrough: vec![WalkItem {
                id: "W1".into(),
                title: "Backoff never resets".into(),
                detail: "After a success the delay stays high.".into(),
                kind: ItemKind::Issue,
                file: "src/fetch.rs".into(),
                line_start: 10,
                line_end: 12,
                order_reason: "after the retry loop".into(),
                status: ItemStatus::Open,
            }],
            agent_summary: "Long briefing.".into(),
            overall: "Adds retries. Low risk.".into(),
            assist_session_id: "s".into(),
            cost_usd: 1.0,
            created_at: Utc::now(),
            worktree: None,
        });
        let msg = |role, text: &str, context: Option<&str>| ChatMsg {
            role,
            text: text.into(),
            context: context.map(str::to_string),
            at: Utc::now(),
        };
        r.chat = vec![
            msg(Role::User, "Is the delay capped?", Some("W1")),
            msg(Role::Assistant, "Yes, at 30 s.", None),
            msg(Role::Assist, "Capped in fetch.rs:40.", None),
        ];
        r
    }

    #[test]
    fn versions_count_per_prompt_and_any_can_be_restored() {
        let mut s = Store::default();
        assert_eq!(s.set(prompts::REVIEW, "- Be brief.", "first", Some("F1".into())), Some(1));
        assert_eq!(s.set(prompts::SESSION_SYSTEM, "- Cite lines.", "x", None), Some(1));
        assert_eq!(s.set(prompts::REVIEW, "- Be brief.", "same text", None), None);
        assert_eq!(s.set(prompts::REVIEW, "- Be brief.\n- No hedging.", "second", None), Some(2));
        assert_eq!(s.current(prompts::REVIEW), "- Be brief.\n- No hedging.");

        assert_eq!(s.restore(prompts::REVIEW, 1), Some(3));
        assert_eq!(s.current(prompts::REVIEW), "- Be brief.");
        assert_eq!(s.history(prompts::REVIEW)[0].why, "Restored version 1");

        assert_eq!(s.restore(prompts::REVIEW, 0), Some(4));
        assert_eq!(s.current(prompts::REVIEW), "");
        assert_eq!(s.restore(prompts::REVIEW, 9), None);
        // Empty guidance is left out of what gets sent; the other prompt keeps its own.
        let all = s.all_current();
        assert_eq!(all.len(), 1);
        assert_eq!(all[prompts::SESSION_SYSTEM], "- Cite lines.");
    }

    #[test]
    fn guidance_is_appended_only_when_there_is_some() {
        assert_eq!(with_guidance("P".into(), None), "P");
        assert_eq!(with_guidance("P".into(), Some(&"  ".into())), "P");
        let out = with_guidance("P".into(), Some(&"- Be brief.\n".into()));
        assert!(out.starts_with("P\n\n"));
        assert!(out.ends_with(":\n- Be brief."));
    }

    #[test]
    fn rendered_prompts_carry_their_guidance() {
        let mut cfg = Config::default();
        cfg.guidance.insert(prompts::ESCALATION.into(), "- Say how sure you are.".into());
        let out = cfg.render_prompt(prompts::ESCALATION, &[("question", "why?")]);
        assert!(out.contains("why?"));
        assert!(out.ends_with("- Say how sure you are."));
        // The template you edit stays bare.
        assert!(!cfg.prompt(prompts::ESCALATION).contains("Say how sure"));
        assert!(!cfg.render_prompt(prompts::RELAY, &[("answer", "a")]).contains("Say how sure"));
    }

    #[test]
    fn a_selection_counts_only_inside_the_block() {
        let md = "Retries **failed** fetches, with `backoff`.";
        assert_eq!(quote_from_selection(md, " failed fetches, with backoff "), "failed fetches, with backoff");
        assert_eq!(quote_from_selection(md, "something else"), "");
        assert_eq!(quote_from_selection(md, "  "), "");
        assert_eq!(quote_from_selection(md, "**"), "");
    }

    #[test]
    fn blocks_know_their_text_and_prompt() {
        let r = rec();
        assert_eq!(Block::Verdict.text(&r).as_deref(), Some("Adds retries. Low risk."));
        assert!(Block::Description.text(&r).unwrap().starts_with("Title: Add retries"));
        assert!(Block::Item("W1".into()).text(&r).unwrap().contains("Backoff never resets"));
        assert_eq!(Block::Item("W9".into()).text(&r), None);
        assert_eq!(Block::Chat(0).text(&r), None, "your own message isn't an agent's text");
        assert_eq!(Block::Chat(1).source(&r), prompts::SESSION_SYSTEM);
        assert_eq!(Block::Chat(2).source(&r), prompts::ESCALATION);
        assert_eq!(Block::Briefing.source(&r), prompts::REVIEW);
        let ctx = Block::Chat(1).context(&r);
        assert!(ctx.contains("Is the delay capped?") && ctx.contains("asked from: W1"));
        assert!(ctx.contains("W1 [issue] Backoff never resets"));
    }

    #[test]
    fn improver_sees_the_prompts_the_log_and_the_new_feedback() {
        let cfg = Config::default();
        let mut s = Store::default();
        s.set(prompts::REVIEW, "- Be brief.", "x", None);
        let old = Feedback {
            id: "F1".into(),
            at: Utc::now(),
            pr: "o-r-7".into(),
            pr_title: "t".into(),
            source: prompts::REVIEW.into(),
            block: "Verdict".into(),
            block_text: "v".into(),
            quote: String::new(),
            comment: "too long".into(),
            outcome: Outcome::Held,
            version: None,
            reply: "Holding.".into(),
            diagnosis: String::new(),
            related: vec![],
            cost: 0.0,
        };
        let new = Feedback { id: "F2".into(), quote: "Low risk.".into(), comment: "say why".into(), ..old.clone() };
        s.feedback = vec![old, new.clone()];
        let p = improver_prompt(&cfg, &s, &new, "CTX");
        assert!(
            p.contains("=== review: Review Assist ===") && p.contains("Current guidance (version 1):\n- Be brief.")
        );
        assert!(p.contains("- F1 (") && p.contains("held") && p.contains("feedback: too long"));
        assert!(!p.contains("- F2 ("), "the new feedback isn't listed as earlier feedback");
        assert!(p.contains("\"Low risk.\"") && p.contains("say why") && p.ends_with("CTX"));
    }

    #[test]
    fn reads_the_decision() {
        let v = json!({"decision": "apply", "prompt": "review", "guidance": " - Be brief. ", "diagnosis": "d", "reply": "r", "related": ["F1"]});
        let d = decision_from(&v, 0.5).unwrap();
        assert!(d.apply);
        assert_eq!((d.guidance.as_str(), d.related.clone(), d.cost), ("- Be brief.", vec!["F1".to_string()], 0.5));
        // Applying nothing is holding.
        let v = json!({"decision": "apply", "prompt": "review", "guidance": "", "diagnosis": "", "reply": "", "related": []});
        assert!(!decision_from(&v, 0.0).unwrap().apply);
        let v = json!({"decision": "hold", "prompt": "fix_ci", "guidance": "", "diagnosis": "", "reply": "", "related": []});
        assert!(decision_from(&v, 0.0).is_err());
    }

    /// Runs the real improver once (costs a little): `cargo test live_improver -- --ignored`.
    #[test]
    #[ignore]
    fn live_improver_returns_a_decision() {
        let cfg = Config { assist_model: "sonnet".into(), ..Config::default() };
        let r = rec();
        let block = Block::Verdict;
        let new = Feedback {
            id: "F1".into(),
            at: Utc::now(),
            pr: r.info.key(),
            pr_title: r.info.title.clone(),
            source: block.source(&r).into(),
            block: block.label(),
            block_text: block.text(&r).unwrap(),
            quote: "Low risk.".into(),
            comment: "Don't just say low risk: say what could go wrong, in one clause.".into(),
            outcome: Outcome::Thinking,
            version: None,
            reply: String::new(),
            diagnosis: String::new(),
            related: vec![],
            cost: 0.0,
        };
        let store = Store { feedback: vec![new.clone()], ..Store::default() };
        let d = improve(&cfg, &store, &new, &block.context(&r), &std::env::temp_dir()).unwrap();
        eprintln!("{d:#?}");
        assert!(!d.reply.is_empty() && !d.diagnosis.is_empty());
        assert_eq!(d.apply, !d.guidance.is_empty());
    }

    #[test]
    fn store_round_trips_and_recovers_cut_off_runs() {
        let path = temp_file();
        let mut s = Store::load_from(&path);
        s.set(prompts::REVIEW, "- Be brief.", "x", None);
        s.feedback.push(Feedback {
            id: "F1".into(),
            at: Utc::now(),
            pr: "p".into(),
            pr_title: "t".into(),
            source: prompts::REVIEW.into(),
            block: "Verdict".into(),
            block_text: "v".into(),
            quote: String::new(),
            comment: "c".into(),
            outcome: Outcome::Thinking,
            version: None,
            reply: String::new(),
            diagnosis: String::new(),
            related: vec![],
            cost: 0.0,
        });
        s.save_to(&path).unwrap();
        let mut back = Store::load_from(&path);
        assert_eq!(back.current(prompts::REVIEW), "- Be brief.");
        assert!(back.recover());
        assert_eq!(back.feedback[0].outcome, Outcome::Failed);
        assert!(!back.recover());

        // A file that doesn't parse is moved aside, not lost.
        std::fs::write(&path, "{not json").unwrap();
        assert!(Store::load_from(&path).versions.is_empty());
        assert!(path.with_extension("json.bad").exists());
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
