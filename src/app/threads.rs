//! The PR's comment threads in the Overview's Conversation: the code a review comment is
//! on, which resolved threads are unfolded, and replying from assist.

use std::collections::{HashMap, HashSet};

use gpui_kit::component::diff::{DiffFile, DiffState};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;

use super::*;
use crate::source::PrComment;

/// What the Conversation's threads keep between frames. Not saved.
#[derive(Default)]
pub struct ThreadsUi {
    /// Diff views of the code review comments are on, by `<pr>|<comment id>`.
    snippets: HashMap<String, Entity<DiffState>>,
    /// Resolved threads opened up again, by `<pr>|<first comment's id>`. The others show
    /// as one line.
    unfolded: HashSet<String>,
    /// Open reply boxes, by `<pr>|<first comment's id>`.
    replies: HashMap<String, Entity<InputState>>,
    /// Replies being posted, by the same key.
    posting: HashSet<String>,
    /// Why a reply didn't go out, by the same key.
    reply_errors: HashMap<String, String>,
}

/// A thread's reply box, while it's open: the box, whether the reply is being posted, and
/// why the last try failed.
pub struct ReplyBox {
    pub input: Entity<InputState>,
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

    /// The reply box under a thread, if it's open.
    pub fn reply_box(&self, key: &str, root: &str) -> Option<ReplyBox> {
        let k = format!("{key}|{root}");
        Some(ReplyBox {
            input: self.threads.replies.get(&k)?.clone(),
            posting: self.threads.posting.contains(&k),
            error: self.threads.reply_errors.get(&k).cloned(),
        })
    }

    /// Opens a reply box under the thread `root` starts, focused. Enter posts it.
    pub fn open_reply(&mut self, key: &str, root: &str, window: &mut Window, cx: &mut Context<Self>) {
        let k = format!("{key}|{root}");
        if let Some(input) = self.threads.replies.get(&k) {
            input.update(cx, |s, cx| s.focus(window, cx));
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Reply…  (Enter to send)"));
        input.update(cx, |s, cx| s.focus(window, cx));
        let (pr, id) = (key.to_string(), root.to_string());
        let sub = cx.subscribe_in(&input, window, move |this, input, ev: &InputEvent, _, cx| {
            if let InputEvent::PressEnter { .. } = ev {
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

    /// Drops what the threads kept for a PR that's gone.
    pub(super) fn forget_threads(&mut self, key: &str) {
        let prefix = format!("{key}|");
        self.threads.snippets.retain(|k, _| !k.starts_with(&prefix));
        self.threads.unfolded.retain(|k| !k.starts_with(&prefix));
        self.threads.replies.retain(|k, _| !k.starts_with(&prefix));
        self.threads.reply_errors.retain(|k, _| !k.starts_with(&prefix));
    }
}
