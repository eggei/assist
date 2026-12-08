//! The PR's comment threads in the Overview's Conversation: the code a review comment is
//! on, which resolved threads are unfolded, replying from assist, and handing a thread on
//! your own PR to Claude Code to fix.

use std::collections::{HashMap, HashSet};

use gpui_kit::component::diff::{DiffFile, DiffState};
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::*;

use super::own::FixTask;
use super::*;
use crate::source::{PrComment, Thread};

/// What the Conversation's threads keep between frames. Not saved.
#[derive(Default)]
pub struct ThreadsUi {
    /// Diff views of the code review comments are on, by `<pr>|<comment id>`.
    snippets: HashMap<String, Entity<DiffState>>,
    /// Resolved threads opened up again, by `<pr>|<first comment's id>`. The others show
    /// as one line.
    unfolded: HashSet<String>,
    /// Open reply boxes, by `<pr>|<first comment's id>`.
    replies: HashMap<String, Entity<TextareaState>>,
    /// Replies being posted, by the same key.
    posting: HashSet<String>,
    /// Why a reply didn't go out, by the same key.
    reply_errors: HashMap<String, String>,
}

/// A thread's reply box, while it's open: the box, whether the reply is being posted, and
/// why the last try failed.
pub struct ReplyBox {
    pub input: Entity<TextareaState>,
    pub posting: bool,
    pub error: Option<String>,
}

impl Workspace {
    pub fn thread_unfolded(&self, key: &str, root: &str) -> bool {
        self.threads.unfolded.contains(&format!("{key}|{root}"))
    }

    /// Opens a resolved thread, or folds it again.
    pub fn toggle_thread(&mut self, key: &str, root: &str, cx: &mut Context<Self>) {
        let k = format!("{key}|{root}");
        if !self.threads.unfolded.remove(&k) {
            self.threads.unfolded.insert(k);
        }
        cx.notify();
    }

    /// The diff view of the code a review comment is on, and how many lines it has. None
    /// for a comment that isn't on code, or when GitHub gave no code with it.
    pub fn comment_snippet(
        &mut self,
        key: &str,
        c: &PrComment,
        cx: &mut Context<Self>,
    ) -> Option<(Entity<DiffState>, usize)> {
        let code = c.code.as_ref()?;
        let lines = code.snippet();
        if lines.is_empty() {
            return None;
        }
        let id = format!("{key}|{}", c.id);
        if let Some(s) = self.threads.snippets.get(&id) {
            return Some((s.clone(), lines.len()));
        }
        let files = DiffFile::parse(&diff::mini_patch(&code.path, &lines)).ok()?;
        let state = cx.new(|cx| DiffState::new(files, cx).with_context_lines(None));
        self.threads.snippets.insert(id, state.clone());
        Some((state, lines.len()))
    }

    /// The diff views of the code the PR's comment threads are on, so text selected in
    /// them can be quoted (see `Workspace::ask_session_with_selection`).
    pub(super) fn thread_snippets<'a>(&'a self, key: &str) -> impl Iterator<Item = &'a Entity<DiffState>> {
        let prefix = format!("{key}|");
        self.threads.snippets.iter().filter(move |(k, _)| k.starts_with(&prefix)).map(|(_, s)| s)
    }

    /// The reply box under a thread, if it's open.
    pub fn reply_box(&self, key: &str, root: &str) -> Option<ReplyBox> {
        let k = format!("{key}|{root}");
        Some(ReplyBox {
            input: self.threads.replies.get(&k)?.clone(),
            posting: self.threads.posting.contains(&k),
            error: self.threads.reply_errors.get(&k).cloned(),
        })
    }

    /// Opens a reply box under the thread `root` starts, focused. Enter posts it, and
    /// Shift+Enter starts a new line.
    pub fn open_reply(&mut self, key: &str, root: &str, window: &mut Window, cx: &mut Context<Self>) {
        let k = format!("{key}|{root}");
        if let Some(input) = self.threads.replies.get(&k) {
            input.update(cx, |s, cx| s.focus(window, cx));
            return;
        }
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 6)
                .submit_on_enter(true)
                .placeholder("Reply…  (Enter to send, Shift+Enter for a new line)")
        });
        input.update(cx, |s, cx| s.focus(window, cx));
        let (pr, id) = (key.to_string(), root.to_string());
        let sub = cx.subscribe_in(&input, window, move |this, input, ev: &InputEvent, _, cx| {
            if sends(ev) {
                let text = input.read(cx).value().to_string();
                this.send_reply(&pr, &id, text, cx);
            }
        });
        self.subs.push(sub);
        self.threads.replies.insert(k, input);
        cx.notify();
    }

    /// Closes a thread's reply box, dropping what was typed in it.
    pub fn close_reply(&mut self, key: &str, root: &str, cx: &mut Context<Self>) {
        let k = format!("{key}|{root}");
        if self.threads.posting.contains(&k) {
            return;
        }
        self.threads.replies.remove(&k);
        self.threads.reply_errors.remove(&k);
        cx.notify();
    }

    /// Posts a reply to the thread `root` starts. In a thread on code it goes into the
    /// thread; on the conversation it's a new comment that quotes the one it answers.
    /// It shows at once, and the conversation is fetched again.
    pub fn send_reply(&mut self, key: &str, root: &str, text: String, cx: &mut Context<Self>) {
        let k = format!("{key}|{root}");
        if text.trim().is_empty() || self.threads.posting.contains(&k) {
            return;
        }
        let Some(rec) = self.rec(key) else { return };
        let info = rec.info.clone();
        let Some((_, Ok(conv))) = self.conversations.get(key) else { return };
        let Some(answers) = conv.comments.iter().find(|c| c.id == root).cloned() else { return };
        self.threads.posting.insert(k.clone());
        self.threads.reply_errors.remove(&k);
        cx.notify();
        let key = key.to_string();
        cx.spawn(async move |this, cx| {
            let res = process::job(None, move || {
                if answers.code.is_some() {
                    source::reply_in_thread(&info, &answers, &text)
                } else {
                    source::reply_in_conversation(&info, &answers, &text)
                }
            })
            .await;
            this.update(cx, |this, cx| {
                this.threads.posting.remove(&k);
                match res {
                    Ok(posted) => {
                        this.threads.replies.remove(&k);
                        if let Some((_, Ok(c))) = this.conversations.get_mut(&key) {
                            c.comments.push(posted);
                            c.comments.sort_by_key(|c| c.at);
                        }
                        this.ensure_conversation(&key, true, cx);
                        // A reply is a plain comment: the list and the notch catch up at once.
                        this.after_speaking(&key, None, cx);
                    }
                    Err(e) => {
                        log::warn!("replying on {key}: {e:#}");
                        this.threads.reply_errors.insert(k, format!("{e:#}"));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Whether a thread can be handed to Claude Code to fix: on your own PR only, and only
    /// when it says something.
    pub fn can_fix_thread(rec: &PrRecord, t: &Thread) -> bool {
        rec.info.own.is_some() && t.comments().any(|c| !c.body.is_empty())
    }

    /// Opens the PR's session in Claude Code (Opus, high effort), asked to fix what the
    /// thread `root` starts asks for, commit, push, and draft a reply. Your own PR only.
    pub fn fix_thread(&mut self, key: &str, root: &str, cx: &mut Context<Self>) {
        let Some(rec) = self.rec(key) else { return };
        let Some((_, Ok(conv))) = self.conversations.get(key) else { return };
        let Some(t) = conv.threads().into_iter().find(|t| t.root.id == root) else { return };
        if !Self::can_fix_thread(rec, &t) {
            return;
        }
        let number = rec.info.number.map(|n| n.to_string()).unwrap_or_default();
        let thread = thread_text(&t);
        let prompt = self.cfg.render_prompt(
            prompts::FIX_COMMENT,
            &[("branch", &rec.info.branch), ("number", &number), ("thread", &thread)],
        );
        let place = t.root.code.as_ref().map(|c| format!(" on {}", c.place())).unwrap_or_default();
        let task = FixTask {
            doing: format!("working on {}'s comment", t.root.author),
            asked: format!("to fix {}'s comment{place}, commit and push, and draft a reply", t.root.author),
        };
        self.open_fix(key, prompt, task, cx);
    }

    /// Drops what the threads kept for a PR that's gone.
    pub(super) fn forget_threads(&mut self, key: &str) {
        let prefix = format!("{key}|");
        self.threads.snippets.retain(|k, _| !k.starts_with(&prefix));
        self.threads.unfolded.retain(|k| !k.starts_with(&prefix));
        self.threads.replies.retain(|k, _| !k.starts_with(&prefix));
        self.threads.reply_errors.retain(|k, _| !k.starts_with(&prefix));
    }
}

/// A thread as the Fix a comment prompt shows it: where it is, the code it was written on,
/// and every message, oldest first.
fn thread_text(t: &Thread) -> String {
    let mut out = String::new();
    match &t.root.code {
        Some(code) => {
            let outdated = if code.outdated { " (outdated: the code has changed since)" } else { "" };
            out.push_str(&format!("On {}{outdated}.\n", code.place()));
            let lines = code.snippet();
            if !lines.is_empty() {
                out.push_str("The code it was written on:\n```diff\n");
                for l in &lines {
                    out.push(match l.kind {
                        diff::LineKind::Added => '+',
                        diff::LineKind::Removed => '-',
                        diff::LineKind::Context => ' ',
                    });
                    out.push_str(&l.text);
                    out.push('\n');
                }
                out.push_str("```\n");
            }
        }
        None => out.push_str(&format!("On the PR's conversation ({} {}).\n", t.root.author, t.root.place)),
    }
    if t.resolved {
        out.push_str("The thread is marked resolved on GitHub.\n");
    }
    for c in t.comments() {
        let when = c.at.map(|at| at.format(" (%Y-%m-%d %H:%M UTC)").to_string()).unwrap_or_default();
        out.push_str(&format!("\n{}{when}:\n", c.author));
        let body = if c.body.is_empty() { "(no text)" } else { c.body.as_str() };
        out.push_str(&body.lines().map(|l| format!("> {l}")).collect::<Vec<_>>().join("\n"));
        out.push('\n');
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::{PrComment, Thread, thread_text};
    use crate::source::CodeRef;

    #[test]
    fn a_thread_reads_with_its_place_code_and_every_message() {
        let at = |h: i64| chrono::DateTime::from_timestamp(1_800_000_000 + h * 3600, 0);
        let root = PrComment {
            id: "1".into(),
            author: "ann".into(),
            body: "Why a lock here?".into(),
            at: at(0),
            code: Some(CodeRef {
                path: "src/a.rs".into(),
                start: 3,
                end: 3,
                outdated: true,
                hunk: "@@ -1,2 +1,3 @@\n a\n-b\n+let m = Mutex::new(());".into(),
            }),
            ..Default::default()
        };
        let reply = PrComment {
            id: "2".into(),
            author: "me".into(),
            body: "Two writers.\nSee b.rs.".into(),
            at: at(1),
            ..Default::default()
        };
        let t = Thread { root, replies: vec![reply], resolved: false };
        assert_eq!(
            thread_text(&t),
            "On src/a.rs:3 (outdated: the code has changed since).\nThe code it was written on:\n```diff\n a\n-b\n+let m = Mutex::new(());\n```\n\
             \nann (2027-01-15 08:00 UTC):\n> Why a lock here?\n\
             \nme (2027-01-15 09:00 UTC):\n> Two writers.\n> See b.rs."
        );
        let plain = PrComment {
            author: "bob".into(),
            place: "requested changes".into(),
            body: "Needs tests.".into(),
            ..Default::default()
        };
        let t = Thread { root: plain, replies: Vec::new(), resolved: false };
        assert_eq!(thread_text(&t), "On the PR's conversation (bob requested changes).\n\nbob:\n> Needs tests.");
    }
}
