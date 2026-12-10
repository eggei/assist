//! The window's big parts, each drawn by a view of its own: the PR list, the PR in the
//! middle and the review session's messages.
//!
//! GPUI draws a view again when anything inside it changes. With everything in the
//! workspace's one view, each key typed in the chat box drew the whole window again: the
//! list, the PR with its walkthrough and diffs, and every chat message. Each part's view
//! keeps what it drew until the workspace changes (`cx.notify()` on it) or something inside
//! that part does, so typing only draws the box and what's around it.

use std::collections::HashMap;

use gpui_kit::*;

use super::Workspace;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Sidebar,
    Center,
    /// The review session's messages, without the box you type in.
    ChatLog,
}

/// Draws one [`Part`] of the workspace (see `ui`).
pub struct PartView {
    pub ws: WeakEntity<Workspace>,
    pub part: Part,
    /// How many times it was drawn; tests check what typing draws.
    pub draws: usize,
    _changes: Subscription,
}

#[derive(Default)]
pub struct Parts {
    pub views: HashMap<Part, Entity<PartView>>,
    /// Draw a part again only when it changed. Tests turn this off: they change the
    /// workspace's state directly, without the `cx.notify()` real changes come with.
    pub cache: bool,
}

impl Parts {
    pub fn new() -> Self {
        Self { views: HashMap::new(), cache: !cfg!(test) }
    }
}

impl Workspace {
    /// The view that draws `part`, made on first use. It draws again whenever the
    /// workspace changes.
    pub fn part_view(&mut self, part: Part, cx: &mut Context<Self>) -> Entity<PartView> {
        if let Some(v) = self.parts.views.get(&part) {
            return v.clone();
        }
        let ws = cx.entity();
        let view = cx.new(|cx| PartView {
            ws: ws.downgrade(),
            part,
            draws: 0,
            _changes: cx.observe(&ws, |_, _, cx| cx.notify()),
        });
        self.parts.views.insert(part, view.clone());
        view
    }
}
