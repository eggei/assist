//! The PR's comment threads in the Overview's Conversation: the code a review comment is
//! on, and which resolved threads are unfolded.

use std::collections::{HashMap, HashSet};

use gpui_kit::component::diff::{DiffFile, DiffState};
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

    /// Drops what the threads kept for a PR that's gone.
    pub(super) fn forget_threads(&mut self, key: &str) {
        let prefix = format!("{key}|");
        self.threads.snippets.retain(|k, _| !k.starts_with(&prefix));
        self.threads.unfolded.retain(|k| !k.starts_with(&prefix));
    }
}
