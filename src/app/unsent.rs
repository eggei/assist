//! Text you typed on a PR but haven't sent or added: the chat box, the walkthrough items'
//! Ask boxes and the composer. It's kept in the PR's record, so switching PRs or
//! restarting brings it back.

use std::time::Duration;

use gpui_kit::*;

use super::*;

/// How long typing has to pause before what's typed is written to disk.
const SAVE_AFTER: Duration = Duration::from_millis(800);

impl Workspace {
    /// Changes what's unsent on a PR and saves it shortly. Typing on a PR that isn't kept
    /// yet keeps it, as adding a comment would.
    pub fn note_unsent(&mut self, key: &str, change: impl FnOnce(&mut Unsent), cx: &mut Context<Self>) {
        let Some(rec) = self.rec_mut(key) else { return };
        let before = rec.unsent.clone();
        change(&mut rec.unsent);
        if rec.unsent == before {
            return;
        }
        if !rec.unsent.is_empty() && !rec.kept {
            rec.kept = true;
            // The list shows it as kept now. Other keys draw only the box (see `parts`).
            cx.notify();
        }
        self.unsent_dirty.insert(key.to_string());
        self.unsent_edits += 1;
        if self.unsent_saving {
            return;
        }
        self.unsent_saving = true;
        cx.spawn(async move |this, cx| {
            // Wait until typing pauses: each key would otherwise write the whole record.
            loop {
                let Ok(before) = this.read_with(cx, |this, _| this.unsent_edits) else { return };
                cx.background_executor().timer(SAVE_AFTER).await;
                match this.read_with(cx, |this, _| this.unsent_edits) {
                    Ok(now) if now == before => break,
                    Ok(_) => continue,
                    Err(_) => return,
                }
            }
            this.update(cx, |this, cx| this.save_unsent_in_background(cx)).ok();
        })
        .detach();
    }

    /// Writes the records whose unsent text changed, off the main thread: a record holds the
    /// review and the whole chat, and writing it there would stall typing.
    fn save_unsent_in_background(&mut self, cx: &mut Context<Self>) {
        self.unsent_saving = false;
        for key in std::mem::take(&mut self.unsent_dirty) {
            let Some(copy) = self.rec(&key).and_then(store::snapshot) else { continue };
            cx.background_spawn(async move {
                if let Err(e) = copy.write() {
                    log::error!("saving {key}: {e:#}");
                }
            })
            .detach();
        }
    }

    /// Writes the records whose unsent text changed, now (on quit).
    pub fn save_unsent(&mut self) {
        self.unsent_saving = false;
        for key in std::mem::take(&mut self.unsent_dirty) {
            self.save(&key);
        }
    }

    /// The chat box is one input for every PR: puts the selected PR's unsent text in it.
    pub fn sync_chat_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat_for == self.selected {
            return;
        }
        self.chat_for = self.selected.clone();
        let text =
            self.chat_for.as_deref().and_then(|k| self.rec(k)).map(|r| r.unsent.chat.clone()).unwrap_or_default();
        // set_value doesn't report a change, so this doesn't write back.
        self.chat_input.update(cx, |s, cx| s.set_value(text, window, cx));
    }

    /// Opens the composer left open on the selected PR, once its diff is loaded: after a
    /// restart, or when coming back from a PR that had a composer of its own. There's one
    /// composer at a time; another PR's keeps its text in that PR's record.
    pub fn restore_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.selected.clone() else { return };
        let key = key.as_str();
        if self.composer.as_ref().is_some_and(|c| c.key == key) || !self.diffs.contains_key(key) {
            return;
        }
        let Some(u) = self.rec(key).and_then(|r| r.unsent.composer.clone()) else { return };
        let place = u.item.clone().map_or(ComposerPlace::Files, ComposerPlace::Item);
        let editing =
            u.editing.filter(|id| self.rec(key).is_some_and(|r| r.draft.comments.iter().any(|c| &c.id == id)));
        self.show_composer(key, place, u.lines, u.body, editing, false, window, cx);
    }
}
