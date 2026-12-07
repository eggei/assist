//! The PR's comment threads in the Overview's Conversation: the code a review comment is on.

use std::collections::HashMap;

use gpui_kit::component::diff::{DiffFile, DiffState};
use gpui_kit::*;

use super::*;
use crate::source::PrComment;

/// What the Conversation's threads keep between frames. Not saved.
#[derive(Default)]
pub struct ThreadsUi {
    /// Diff views of the code review comments are on, by `<pr>|<comment id>`.
    snippets: HashMap<String, Entity<DiffState>>,
}

impl Workspace {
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
    }
}
