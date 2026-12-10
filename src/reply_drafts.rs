//! Draft replies and comments the review session proposes in its answers. The session puts
//! each one in a fenced block tagged `reply-draft` holding one JSON object: the text, and
//! where it goes. The chat shows such a block as a card to edit the text and post it.
//!
//! ````text
//! ```reply-draft
//! {"reply_to": "123", "body": "Good catch, fixed in the next commit."}
//! ```
//! ````
//!
//! The target is a thread to reply in (`reply_to`, the id of a comment in it), lines of a
//! file (`path`, `line`, and `start_line` for a range, `side` "old" for removed lines), or a
//! whole file (`path` alone). A block that doesn't read as one stays in the text as it was.

use serde_json::Value;

use crate::model::LineRef;

/// The tag on a draft's fenced block.
pub const TAG: &str = "reply-draft";

/// Where a proposed draft goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// A reply in the thread that has the comment with this id.
    Reply(String),
    /// A new comment on lines of the diff.
    Lines(LineRef),
    /// A new comment on a whole file.
    File(String),
}

/// One draft the session proposed.
#[derive(Clone, Debug, PartialEq)]
pub struct Proposal {
    pub target: Target,
    pub body: String,
}

/// A piece of an answer: Markdown, or a proposed draft.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Text(String),
    Draft(Proposal),
}

/// Splits an answer into its text and the drafts in it, in order. Text pieces are trimmed
/// and empty ones left out. A `reply-draft` block that isn't closed, isn't JSON, or has no
/// text or no target stays in the text as written.
pub fn split(answer: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut text = String::new();
    let mut lines = answer.split_inclusive('\n');
    while let Some(line) = lines.next() {
        if !opens_draft(line) {
            text.push_str(line);
            continue;
        }
        let mut block = String::new();
        let mut closed = false;
        let mut raw = line.to_string();
        for l in lines.by_ref() {
            raw.push_str(l);
            if l.trim() == "```" {
                closed = true;
                break;
            }
            block.push_str(l);
        }
        match proposal(&block).filter(|_| closed) {
            Some(p) => {
                push_text(&mut parts, &mut text);
                parts.push(Part::Draft(p));
            }
            None => text.push_str(&raw),
        }
    }
    push_text(&mut parts, &mut text);
    parts
}

fn opens_draft(line: &str) -> bool {
    line.trim().strip_prefix("```").is_some_and(|info| info.trim() == TAG)
}

fn push_text(parts: &mut Vec<Part>, text: &mut String) {
    let t = text.trim();
    if !t.is_empty() {
        parts.push(Part::Text(t.to_string()));
    }
    text.clear();
}

/// Reads a block's JSON. None unless it has text and a target.
fn proposal(block: &str) -> Option<Proposal> {
    let v: Value = serde_json::from_str(block.trim()).ok()?;
    let body = v.get("body")?.as_str()?.trim().to_string();
    if body.is_empty() {
        return None;
    }
    let number = |k: &str| match v.get(k) {
        Some(Value::Number(n)) => n.as_u64().map(|n| n as usize),
        Some(Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    };
    let reply_to = match v.get("reply_to") {
        Some(Value::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    };
    let path = v.get("path").and_then(|p| p.as_str()).map(|p| p.trim().trim_start_matches("./").to_string());
    let target = match (reply_to, path.filter(|p| !p.is_empty())) {
        (Some(id), _) => Target::Reply(id),
        (None, Some(path)) => match number("line").filter(|&n| n > 0) {
            Some(end) => {
                let start = number("start_line").filter(|&s| s > 0 && s <= end).unwrap_or(end);
                let modified = v.get("side").and_then(|s| s.as_str()).is_none_or(|s| s != "old");
                Target::Lines(LineRef { path, start, end, modified, code: String::new() })
            }
            None if v.get("line").is_some_and(|l| !l.is_null()) => return None,
            None => Target::File(path),
        },
        (None, None) => return None,
    };
    Some(Proposal { target, body })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proposals(answer: &str) -> Vec<Proposal> {
        split(answer)
            .into_iter()
            .filter_map(|p| match p {
                Part::Draft(d) => Some(d),
                Part::Text(_) => None,
            })
            .collect()
    }

    fn draft(target: Target, body: &str) -> Part {
        Part::Draft(Proposal { target, body: body.into() })
    }

    #[test]
    fn drafts_come_out_of_the_answer_in_order() {
        let answer = "ann asks why the lock is there.\n\n```reply-draft\n{\"reply_to\": \"42\", \"body\": \"Two writers share it.\"}\n```\n\nAnd on the new file:\n```reply-draft\n{\"path\": \"./src/a.rs\", \"line\": 12, \"start_line\": 10, \"body\": \" Split this? \"}\n```\n```reply-draft\n{\"path\": \"README.md\", \"body\": \"Docs?\"}\n```\n";
        let lines = LineRef { path: "src/a.rs".into(), start: 10, end: 12, modified: true, code: String::new() };
        assert_eq!(
            split(answer),
            [
                Part::Text("ann asks why the lock is there.".into()),
                draft(Target::Reply("42".into()), "Two writers share it."),
                Part::Text("And on the new file:".into()),
                draft(Target::Lines(lines), "Split this?"),
                draft(Target::File("README.md".into()), "Docs?"),
            ]
        );
        assert_eq!(proposals(answer).len(), 3);
    }

    #[test]
    fn targets_read_the_way_github_numbers_them() {
        let one = |json: &str| proposals(&format!("```reply-draft\n{json}\n```")).pop().map(|p| p.target);
        assert_eq!(one(r#"{"reply_to": 42, "body": "x"}"#), Some(Target::Reply("42".into())));
        let old = LineRef { path: "a.rs".into(), start: 7, end: 7, modified: false, code: String::new() };
        assert_eq!(one(r#"{"path": "a.rs", "line": "7", "side": "old", "body": "x"}"#), Some(Target::Lines(old)));
        // A start after the end is dropped: the comment goes on the last line.
        let last = LineRef { path: "a.rs".into(), start: 3, end: 3, modified: true, code: String::new() };
        assert_eq!(one(r#"{"path": "a.rs", "line": 3, "start_line": 9, "body": "x"}"#), Some(Target::Lines(last)));
        assert_eq!(one(r#"{"path": "a.rs", "line": null, "body": "x"}"#), Some(Target::File("a.rs".into())));
    }

    #[test]
    fn a_block_that_doesnt_read_stays_as_text() {
        for bad in [
            "```reply-draft\n{\"reply_to\": \"42\", \"body\": \"no end\"}\n",
            "```reply-draft\nnot json\n```",
            "```reply-draft\n{\"reply_to\": \"42\"}\n```",
            "```reply-draft\n{\"reply_to\": \"42\", \"body\": \"  \"}\n```",
            "```reply-draft\n{\"body\": \"where?\"}\n```",
            "```reply-draft\n{\"path\": \"a.rs\", \"line\": 0, \"body\": \"x\"}\n```",
        ] {
            assert_eq!(split(bad), [Part::Text(bad.trim().to_string())], "{bad}");
        }
        // Other code blocks are left alone.
        let code = "Try:\n```rust\nlet x = 1;\n```";
        assert_eq!(split(code), [Part::Text(code.into())]);
        assert_eq!(split(""), []);
    }
}
