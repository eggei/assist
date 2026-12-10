//! Keyboard shortcuts in the window: their keys in GPUI's keymap, what each one does, and
//! recording new keys in Settings. Which keys a shortcut has is decided in `crate::shortcuts`.

use std::collections::BTreeMap;
use std::rc::Rc;

use gpui_kit::component::input::Position;
use gpui_kit::*;

use super::pr_list;
use super::*;
use crate::shortcuts::{self, Combo, Shortcut};

actions!(
    assist_shortcuts,
    [
        ApproveReview,
        AskReviewSession,
        AskInClaudeCode,
        OpenOnGithub,
        RefreshPr,
        ReReview,
        NextPr,
        PreviousPr,
        ShowOverview,
        ShowWalkthrough,
        ShowFiles,
        ShowReview
    ]
);

/// The key context around the Review tab.
pub const REVIEW_TAB: &str = "ReviewTab";
/// The key context around the review session's box.
pub const SESSION_INPUT: &str = "SessionInput";

const NAMESPACE: &str = "assist_shortcuts::";

/// Cmd+1 to Cmd+4 go to the PR's tabs, numbered as the tab bar numbers them. Fixed keys.
pub const TAB_KEYS: [(&str, Tab); 4] =
    [("cmd-1", Tab::Overview), ("cmd-2", Tab::Walkthrough), ("cmd-3", Tab::Files), ("cmd-4", Tab::Review)];

fn parse_context(c: &str) -> Rc<KeyBindingContextPredicate> {
    Rc::new(KeyBindingContextPredicate::parse(c).expect("a valid context"))
}

/// The keymap entries for a shortcut. The ones that work in a text box are bound inside the
/// box's own context, where they win over the box's bindings for the same keys (a text box
/// takes Cmd+Enter as a "submit" that does nothing on its own).
fn key_bindings(s: Shortcut, combo: &Combo, cx: &App) -> Vec<KeyBinding> {
    let entries: Vec<(Box<dyn Action>, Option<String>)> = match s {
        // Anywhere, for when nothing in particular has the keyboard (the action itself checks
        // that the Review tab is showing), and in the Review tab's text boxes.
        Shortcut::Approve => {
            vec![(Box::new(ApproveReview), None), (Box::new(ApproveReview), Some(format!("{REVIEW_TAB} > Input")))]
        }
        Shortcut::AskSession => vec![(Box::new(AskReviewSession), None)],
        Shortcut::AskInClaudeCode => vec![(Box::new(AskInClaudeCode), Some(format!("{SESSION_INPUT} > Input")))],
        Shortcut::RefreshPr => vec![(Box::new(RefreshPr), None)],
        Shortcut::ReReview => vec![(Box::new(ReReview), None)],
        Shortcut::OpenOnGithub => vec![(Box::new(OpenOnGithub), None)],
        // Outside a text box: inside one, its own Shift+Up/Down (extend the selection) is bound in
        // a deeper context, so it wins.
        Shortcut::NextPr => vec![(Box::new(NextPr), None)],
        Shortcut::PreviousPr => vec![(Box::new(PreviousPr), None)],
    };
    entries
        .into_iter()
        .filter_map(|(action, context)| {
            KeyBinding::load(&combo.to_string(), action, context.as_deref().map(parse_context), false, None, cx)
                .inspect_err(|e| log::warn!("shortcut {} on {combo}: {e}", s.id()))
                .ok()
        })
        .collect()
}

/// The tab keys. They work in text boxes too, where none of them types or edits anything.
fn tab_bindings(cx: &App) -> Vec<KeyBinding> {
    TAB_KEYS
        .iter()
        .filter_map(|&(keys, tab)| {
            let action: Box<dyn Action> = match tab {
                Tab::Overview => Box::new(ShowOverview),
                Tab::Walkthrough => Box::new(ShowWalkthrough),
                Tab::Files => Box::new(ShowFiles),
                Tab::Review => Box::new(ShowReview),
            };
            KeyBinding::load(keys, action, None, false, None, cx).ok()
        })
        .collect()
}

/// Puts the shortcuts' current keys in the keymap, in place of the ones they had. Every other
/// binding stays, in its order, so the shortcuts are still the last added and win ties.
pub fn bind(overrides: &BTreeMap<String, String>, cx: &mut App) {
    let keymap = cx.key_bindings();
    let others: Vec<KeyBinding> =
        keymap.borrow().bindings().filter(|b| !b.action().name().starts_with(NAMESPACE)).cloned().collect();
    let mut ours: Vec<KeyBinding> = tab_bindings(cx);
    for (s, c) in shortcuts::all(overrides) {
        if let Some(c) = c {
            ours.extend(key_bindings(s, &c, cx));
        }
    }
    cx.clear_key_bindings();
    cx.bind_keys(others);
    cx.bind_keys(ours);
}

/// A key that only modifies others; recording waits for the key they go with.
fn is_modifier(key: &str) -> bool {
    matches!(key, "shift" | "control" | "ctrl" | "alt" | "cmd" | "platform" | "function" | "fn" | "capslock")
}

impl Workspace {
    /// A key while the approval asks for confirmation: Enter (with ⌘ too, so pressing the
    /// shortcut twice works) approves, Esc cancels. Any other key cancels and goes on to
    /// where it was going, so typing on doesn't lose a letter.
    fn approve_confirm_key(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) -> bool {
        if is_modifier(&keystroke.key) {
            return false;
        }
        let m = keystroke.modifiers;
        let plain = !m.control && !m.alt && !m.shift;
        match keystroke.key.as_str() {
            "enter" if plain => {
                self.confirm_approve(cx);
                true
            }
            "escape" if plain && !m.platform => {
                self.cancel_approve(cx);
                true
            }
            _ => {
                self.cancel_approve(cx);
                false
            }
        }
    }

    /// A shortcut's keys now.
    pub fn shortcut(&self, s: Shortcut) -> Option<Combo> {
        shortcuts::binding(&self.cfg.shortcuts, s)
    }

    /// A shortcut's keys for a tooltip, e.g. " (⌘↩)", or nothing when it has none.
    pub fn shortcut_hint(&self, s: Shortcut) -> String {
        self.shortcut(s).map(|c| format!(" ({})", c.symbols())).unwrap_or_default()
    }

    /// Gives a shortcut new keys (or none), saves them and puts them to work right away.
    pub fn set_shortcut(&mut self, s: Shortcut, combo: Option<Combo>, cx: &mut Context<Self>) {
        shortcuts::set(&mut self.cfg.shortcuts, s, combo);
        self.save_config();
        bind(&self.cfg.shortcuts, cx);
        cx.notify();
    }

    pub fn reset_shortcut(&mut self, s: Shortcut, cx: &mut Context<Self>) {
        self.set_shortcut(s, Some(s.default_combo()), cx);
    }

    /// Waits for the next key combination and gives it to `s`. Esc cancels.
    pub fn record_shortcut(&mut self, s: Option<Shortcut>, cx: &mut Context<Self>) {
        self.recording = s;
        self.record_note = None;
        cx.notify();
    }

    /// A key pressed anywhere, before the keymap sees it. While a shortcut is being recorded
    /// it takes the key, so the combination doesn't also run what it's bound to now.
    pub(super) fn intercept_key(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) -> bool {
        if self.approve_confirm.is_some() {
            return self.approve_confirm_key(keystroke, cx);
        }
        let Some(s) = self.recording else { return false };
        // Settings were closed while recording: stop, and let the key through.
        if !self.show_settings {
            self.record_shortcut(None, cx);
            return false;
        }
        if is_modifier(&keystroke.key) {
            return true;
        }
        let m = keystroke.modifiers;
        if keystroke.key == "escape" && !m.platform && !m.control && !m.alt && !m.shift {
            self.record_shortcut(None, cx);
            return true;
        }
        let combo =
            Combo { cmd: m.platform, ctrl: m.control, alt: m.alt, shift: m.shift, key: keystroke.key.to_lowercase() };
        if !combo.is_usable() {
            self.record_note = Some(format!("{} types text. Hold ⌘, ⌃ or ⌥ with the key.", combo.symbols()));
            cx.notify();
            return true;
        }
        self.recording = None;
        self.record_note = None;
        self.set_shortcut(s, Some(combo), cx);
        true
    }

    /// Approve, from the Review tab: asks first (see `confirm_approve`). When GitHub would
    /// refuse the approval, or a review is already on its way, what the Approve button does.
    pub fn approve_by_shortcut(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.selected.clone() else { return };
        if self.tab != Tab::Review || self.show_settings || self.show_prompts || self.zoom.is_some() {
            return;
        }
        let Some(rec) = self.rec(&key) else { return };
        if rec.info.source != SourceKind::Gh {
            return;
        }
        let refused = ReviewEvent::Approve.refusal(&rec.draft, self.is_own_pr(&key)).is_some();
        if refused || self.submitting.contains_key(&key) {
            self.submit_review(&key, ReviewEvent::Approve, cx);
            return;
        }
        self.approve_confirm = Some(key);
        cx.notify();
    }

    /// Sends the approval the shortcut asked about.
    pub fn confirm_approve(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.approve_confirm.take() else { return };
        self.submit_review(&key, ReviewEvent::Approve, cx);
        cx.notify();
    }

    pub fn cancel_approve(&mut self, cx: &mut Context<Self>) {
        if self.approve_confirm.take().is_some() {
            cx.notify();
        }
    }

    /// Goes to a tab of the open PR, as clicking it does. Your own PR has no Review tab.
    pub fn show_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        let Some(key) = self.selected.clone() else { return };
        if self.show_settings || self.show_prompts || self.zoom.is_some() || self.onboarding {
            return;
        }
        if tab == Tab::Review && self.rec(&key).is_some_and(Self::is_mine) {
            return;
        }
        self.tab = tab;
        if tab == Tab::Files {
            self.ensure_diff(&key, cx);
        }
        cx.notify();
    }

    /// Refreshes the open PR, as its refresh button does.
    pub fn refresh_by_shortcut(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.selected.clone() else { return };
        if self.show_settings || self.show_prompts {
            return;
        }
        self.refresh_pr(&key, cx);
    }

    /// Reviews the open PR again, unless a review of it is already running or waiting.
    pub fn re_review_by_shortcut(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.selected.clone() else { return };
        if self.show_settings || self.show_prompts {
            return;
        }
        let busy = self.rec(&key).is_some_and(|r| matches!(r.status, ReviewStatus::Reviewing | ReviewStatus::Queued));
        if !busy {
            self.request_review(&key, cx);
        }
    }

    /// Selects the PR below (or above) the one selected in the PR list, as clicking it does,
    /// and scrolls the list to it. With none selected, the first. At either end, nothing.
    pub fn step_pr(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.zoom.is_some() || self.onboarding {
            return;
        }
        let order = self.list_sections().order(self.show_approved, self.show_hidden, self.selected.as_deref());
        let Some(key) = pr_list::step(&order, self.selected.as_deref(), forward) else { return };
        self.picked.clear();
        self.reveal_selected_row.set(true);
        self.select(key, cx);
    }

    /// Opens the PR on GitHub, as the header's Open on GitHub button does.
    pub fn open_on_github(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.selected.clone() else { return };
        if self.show_settings || self.show_prompts {
            return;
        }
        match self.rec(&key).and_then(|r| r.info.url.clone()) {
            Some(url) => cx.open_url(&url),
            None => {
                self.status = "This is a branch, not a GitHub PR, so there is nothing to open on GitHub.".into();
                cx.notify();
            }
        }
    }

    /// Takes what the review session's box holds to Claude Code in the terminal, as the
    /// Claude Code button does.
    pub fn chat_ask_in_claude_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.selected.clone() else { return };
        if self.rec(&key).is_some_and(|r| r.review.is_none()) {
            // The button isn't shown before a review; keep what's typed.
            self.status =
                "This PR hasn't been reviewed yet. Click Review first; the session starts from the review.".into();
            cx.notify();
            return;
        }
        let input = self.chat_input.clone();
        let text = input.read(cx).value().to_string();
        input.update(cx, |s, cx| s.clean(window, cx));
        self.ask_in_claude_code(&key, text, Asked::Chat, cx);
    }

    /// Puts the cursor in the review session's box. Text selected in the PR goes into the
    /// message first, as a quote.
    pub fn ask_session_with_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_none() || self.show_settings || self.show_prompts {
            return;
        }
        let picked = self.selected_text_to_quote(window, cx);
        self.quote_in_chat(picked.as_deref(), window, cx);
    }

    /// The text selected in the PR view: in Markdown and plain text (comment threads
    /// included), or in a diff (the code above a thread's comments too).
    fn selected_text_to_quote(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        let text = gpui_kit::base::TextSelection::selected_text(window, cx);
        if !text.trim().is_empty() {
            return Some(text);
        }
        let key = self.selected.as_ref()?;
        let diffs: Vec<&Entity<DiffState>> = match self.tab {
            Tab::Files => self.diffs.get(key).map(|d| &d.state).into_iter().collect(),
            Tab::Walkthrough => {
                let prefix = format!("{key}|");
                self.snippets.iter().filter(|(k, _)| k.starts_with(&prefix)).map(|(_, s)| s).collect()
            }
            // The code above review comments in the Conversation's threads.
            Tab::Overview => self.thread_snippets(key).collect(),
            _ => Vec::new(),
        };
        diffs.into_iter().map(|s| s.read(cx).selected_text(cx)).find(|t| !t.trim().is_empty())
    }

    /// Focuses the review session's box with the cursor at the end, after `quote` (if any)
    /// is added to it as a Markdown quote.
    pub fn quote_in_chat(&mut self, quote: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.chat_input.clone();
        if let Some(q) = quote.filter(|q| !q.trim().is_empty()) {
            let text = shortcuts::with_quote(&input.read(cx).value(), q);
            // set_value doesn't report a change, so the unsent text is noted here.
            input.update(cx, |s, cx| s.set_value(text.clone(), window, cx));
            if let Some(key) = self.selected.clone() {
                self.note_unsent(&key, |u| u.chat = text, cx);
            }
        }
        cursor_to_end(&input, window, cx);
        cx.notify();
    }
}

/// Focuses `input` with the cursor after its last character.
pub(super) fn cursor_to_end(input: &Entity<TextareaState>, window: &mut Window, cx: &mut App) {
    input.update(cx, |s, cx| {
        let last = s.value().split('\n').count().saturating_sub(1) as u32;
        s.set_cursor_position(Position::new(last, u32::MAX), window, cx);
    });
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::{AppContext as _, Entity, Focusable as _, Modifiers, TestAppContext, VisualTestContext, px, size};

    use crate::app::{Tab, Workspace};
    use crate::model::*;
    use crate::shortcuts::{Combo, Shortcut};

    fn stage(cx: &mut TestAppContext) -> (Entity<Workspace>, VisualTestContext) {
        let home = std::env::temp_dir().join(format!("assist-composer-test-{}", std::process::id()));
        // SAFETY: every test that sets ASSIST_HOME sets it to this same folder.
        unsafe { std::env::set_var("ASSIST_HOME", &home) };
        cx.update(gpui_kit::init);
        let slot: Rc<RefCell<Option<Entity<Workspace>>>> = Rc::default();
        let s2 = slot.clone();
        let window = cx.add_window(move |window, cx| {
            window.resize(size(px(1400.), px(900.)));
            let ws = cx.new(|cx| Workspace::new(window, cx));
            *s2.borrow_mut() = Some(ws.clone());
            gpui_kit::base::Root::new(ws, window, cx)
        });
        let ws = slot.borrow().clone().unwrap();
        (ws, VisualTestContext::from_window(window.into(), cx))
    }

    fn draw(cx: &mut VisualTestContext) {
        for _ in 0..2 {
            cx.update(|window, cx| {
                let _ = window.draw(cx);
            });
        }
    }

    /// A GitHub PR that isn't yours and has no review, selected on `tab`.
    fn open_pr(ws: &Entity<Workspace>, cx: &mut VisualTestContext, n: u64, tab: Tab) -> String {
        let mut info = crate::actions::tests::info(n);
        // Nowhere real: a review sent from here fails at once.
        info.repo_path = std::env::temp_dir().join("assist-no-such-repo");
        let key = info.key();
        cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                // Opening a PR doesn't fetch anything.
                ws.cfg.shortcuts.clear();
                crate::app::shortcuts::bind(&ws.cfg.shortcuts, cx);
                ws.prs.insert(key.clone(), PrRecord::new(info));
                ws.selected = Some(key.clone());
                ws.tab = tab;
            })
        });
        draw(cx);
        key
    }

    /// Cmd+Enter in the Review tab asks first, whether a text box has the keyboard or not;
    /// Enter approves, Esc cancels, and another key cancels and still types.
    #[gpui::test]
    fn cmd_enter_in_the_review_tab_asks_then_enter_approves(cx: &mut TestAppContext) {
        let (ws, mut vcx) = stage(cx);
        let cx = &mut vcx;
        let key = open_pr(&ws, cx, 31, Tab::Review);
        let asking = |cx: &mut VisualTestContext| ws.read_with(cx, |ws, _| ws.approve_confirm.clone());
        let body =
            |cx: &mut VisualTestContext| ws.read_with(cx, |ws, cx| ws.review_inputs[&key].read(cx).value().to_string());
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                let input = ws.review_inputs[&key].clone();
                input.update(cx, |s, cx| s.focus(window, cx));
            })
        });
        cx.simulate_input("Looks good.");
        cx.simulate_keystrokes("cmd-enter");
        assert_eq!(asking(cx), Some(key.clone()));
        assert_eq!(body(cx), "Looks good.", "no new line was typed");
        draw(cx);
        assert!(cx.debug_bounds("approve-confirm").is_some(), "the question shows");

        // Esc cancels; nothing goes out.
        cx.simulate_keystrokes("escape");
        assert_eq!(asking(cx), None);
        assert!(ws.read_with(cx, |ws, _| ws.submitting.is_empty()));

        // Another key cancels and types on.
        cx.simulate_keystrokes("cmd-enter");
        assert_eq!(asking(cx), Some(key.clone()));
        cx.simulate_input("!");
        assert_eq!(asking(cx), None);
        assert_eq!(body(cx), "Looks good.!");

        // With nothing in particular focused, it asks too, and Enter approves. Sending a
        // review starts a real thread, which tests can't wait on: mark one as already on its
        // way so approving stops there.
        cx.update(|window, cx| ws.update(cx, |ws, cx| window.focus(&ws.focus, cx)));
        cx.simulate_keystrokes("cmd-enter");
        assert_eq!(asking(cx), Some(key.clone()));
        cx.update(|_, cx| ws.update(cx, |ws, _| ws.submitting.insert(key.clone(), ReviewEvent::Comment)));
        cx.simulate_keystrokes("enter");
        assert_eq!(asking(cx), None, "Enter approved");
        assert_eq!(body(cx), "Looks good.!", "and typed nothing");

        // Elsewhere in the PR view the same keys don't ask.
        cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                ws.submitting.clear();
                ws.tab = Tab::Overview;
                cx.notify();
            })
        });
        cx.simulate_keystrokes("cmd-enter");
        assert_eq!(asking(cx), None);
    }

    /// Cmd+1 to Cmd+4 go to the tabs, from a text box too.
    #[gpui::test]
    fn cmd_number_goes_to_the_tab(cx: &mut TestAppContext) {
        let (ws, mut vcx) = stage(cx);
        let cx = &mut vcx;
        open_pr(&ws, cx, 38, Tab::Overview);
        let tab = |cx: &mut VisualTestContext| ws.read_with(cx, |ws, _| ws.tab);
        cx.update(|window, cx| ws.update(cx, |ws, cx| window.focus(&ws.focus, cx)));
        cx.simulate_keystrokes("cmd-4");
        assert!(tab(cx) == Tab::Review);
        cx.simulate_keystrokes("cmd-2");
        assert!(tab(cx) == Tab::Walkthrough);
        cx.simulate_keystrokes("cmd-1");
        assert!(tab(cx) == Tab::Overview);

        // In the review session's box.
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                let focus = ws.chat_input.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
            })
        });
        cx.simulate_keystrokes("cmd-4");
        assert!(tab(cx) == Tab::Review);
        assert_eq!(ws.read_with(cx, |ws, cx| ws.chat_input.read(cx).value().to_string()), "", "nothing typed");
    }

    #[gpui::test]
    fn cmd_enter_in_the_session_box_asks_in_claude_code(cx: &mut TestAppContext) {
        let (ws, mut vcx) = stage(cx);
        let cx = &mut vcx;
        let key = open_pr(&ws, cx, 32, Tab::Overview);
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                let focus = ws.chat_input.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
            })
        });
        cx.simulate_input("Where is this used?");
        cx.simulate_keystrokes("cmd-enter");
        let (status, chat, left) = ws.read_with(cx, |ws, cx| {
            (ws.status.clone(), ws.rec(&key).unwrap().chat.len(), ws.chat_input.read(cx).value().to_string())
        });
        // Not reviewed, so Claude Code isn't opened; it says why and keeps the question.
        assert!(status.contains("hasn't been reviewed"), "{status}");
        assert_eq!(chat, 0, "not sent to the session");
        assert_eq!(left, "Where is this used?");
    }

    #[gpui::test]
    fn the_ask_shortcut_focuses_the_session_box_and_can_be_rebound(cx: &mut TestAppContext) {
        let (ws, mut vcx) = stage(cx);
        let cx = &mut vcx;
        open_pr(&ws, cx, 33, Tab::Overview);
        let chat_focused = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
            cx.update(|window, cx| ws.read(cx).chat_input.read(cx).focus_handle(cx).is_focused(window))
        };
        assert!(!chat_focused(&ws, cx));
        cx.simulate_keystrokes("cmd-shift-c");
        assert!(chat_focused(&ws, cx));

        // Rebound in Settings: the new keys work at once and the old ones no longer do.
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                ws.set_shortcut(Shortcut::AskSession, Some(Combo::parse("cmd-alt-k").unwrap()), cx);
                window.focus(&ws.focus, cx);
            })
        });
        draw(cx);
        cx.simulate_keystrokes("cmd-shift-c");
        assert!(!chat_focused(&ws, cx));
        cx.simulate_keystrokes("cmd-alt-k");
        assert!(chat_focused(&ws, cx));

        // Quoted context goes in before the cursor.
        cx.update(|window, cx| ws.update(cx, |ws, cx| ws.quote_in_chat(Some("let x = 1;"), window, cx)));
        cx.simulate_input("Why?");
        let typed = ws.read_with(cx, |ws, cx| ws.chat_input.read(cx).value().to_string());
        assert_eq!(typed, "> let x = 1;\n\nWhy?");
        cx.update(|_, cx| ws.update(cx, |ws, cx| ws.reset_shortcut(Shortcut::AskSession, cx)));
    }

    #[gpui::test]
    fn cmd_shift_o_opens_the_pr_on_github(cx: &mut TestAppContext) {
        let (ws, mut vcx) = stage(cx);
        let cx = &mut vcx;
        let key = open_pr(&ws, cx, 35, Tab::Files);
        let url = "https://github.com/o/r/pull/35";
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                ws.prs.get_mut(&key).unwrap().info.url = Some(url.into());
                window.focus(&ws.focus, cx);
            })
        });
        cx.simulate_keystrokes("cmd-shift-o");
        assert_eq!(cx.opened_url().as_deref(), Some(url));

        // A branch has no page on GitHub: it says so instead.
        let branch = open_pr(&ws, cx, 36, Tab::Overview);
        cx.update(|window, cx| ws.update(cx, |ws, cx| window.focus(&ws.focus, cx)));
        cx.simulate_keystrokes("cmd-shift-o");
        let status = ws.read_with(cx, |ws, _| ws.status.clone());
        assert!(status.contains("not a GitHub PR"), "{status}");
        assert!(ws.read_with(cx, |ws, _| ws.rec(&branch).unwrap().info.url.is_none()));

        // Removed in Settings, the keys do nothing.
        cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                ws.status.clear();
                ws.set_shortcut(Shortcut::OpenOnGithub, None, cx);
            })
        });
        cx.simulate_keystrokes("cmd-shift-o");
        assert_eq!(ws.read_with(cx, |ws, _| ws.status.clone()), "");
        cx.update(|_, cx| ws.update(cx, |ws, cx| ws.reset_shortcut(Shortcut::OpenOnGithub, cx)));
    }

    /// Shift+Down and Shift+Up walk the PR list and stop at its ends. In a text box they
    /// extend the text selection instead.
    #[gpui::test]
    fn shift_arrows_move_through_the_pr_list(cx: &mut TestAppContext) {
        let (ws, mut vcx) = stage(cx);
        let cx = &mut vcx;
        let keys: Vec<String> = cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                ws.cfg.shortcuts.clear();
                crate::app::shortcuts::bind(&ws.cfg.shortcuts, cx);
                ws.prs.clear();
                ws.list_mode = crate::app::ListMode::Other;
                let mut keys = Vec::new();
                // More than the list has room for.
                for n in 100..130 {
                    // A branch: selecting it fetches no conversation, and no diff either.
                    let info = PrInfo { source: SourceKind::Git, ..crate::actions::tests::info(n) };
                    let key = info.key();
                    ws.diff_loading.insert(key.clone());
                    ws.prs.insert(key.clone(), PrRecord::new(info));
                    keys.push(key);
                }
                window.focus(&ws.focus, cx);
                keys
            })
        });
        draw(cx);
        let selected = |cx: &mut VisualTestContext| ws.read_with(cx, |ws, _| ws.selected.clone());
        let last = keys.len() - 1;
        cx.simulate_keystrokes("shift-down");
        assert_eq!(selected(cx), Some(keys[0].clone()), "nothing selected: the first");
        cx.simulate_keystrokes("shift-up");
        assert_eq!(selected(cx), Some(keys[0].clone()), "the first stays");
        cx.simulate_keystrokes(&vec!["shift-down"; last].join(" "));
        assert_eq!(selected(cx), Some(keys[last].clone()));
        cx.simulate_keystrokes("shift-down");
        assert_eq!(selected(cx), Some(keys[last].clone()), "the last stays");
        // The list scrolled down to it.
        draw(cx);
        let (list, row) = (cx.debug_bounds("pr-list").unwrap(), cx.debug_bounds(format!("row-{}", keys[last]).leak()));
        let row = row.expect("the last row is drawn");
        assert!(row.bottom() <= list.bottom() + gpui_kit::px(1.), "{row:?} in {list:?}");
        cx.simulate_keystrokes("shift-up");
        assert_eq!(selected(cx), Some(keys[last - 1].clone()));

        // In the review session's box the keys select text, and the PR stays.
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                let focus = ws.chat_input.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
            })
        });
        cx.simulate_input("one\ntwo");
        cx.simulate_keystrokes("shift-down shift-up");
        assert_eq!(selected(cx), Some(keys[last - 1].clone()));

        // Rebound, the new keys move and the old ones don't.
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                ws.set_shortcut(Shortcut::NextPr, Some(Combo::parse("alt-cmd-down").unwrap()), cx);
                window.focus(&ws.focus, cx);
            })
        });
        cx.simulate_keystrokes("shift-down");
        assert_eq!(selected(cx), Some(keys[last - 1].clone()));
        cx.simulate_keystrokes("alt-cmd-down");
        assert_eq!(selected(cx), Some(keys[last].clone()));
        cx.update(|_, cx| ws.update(cx, |ws, cx| ws.reset_shortcut(Shortcut::NextPr, cx)));
    }

    /// Buttons show their shortcut's current keys: new keys at once, none once it's removed.
    #[gpui::test]
    fn buttons_show_their_shortcuts_current_keys(cx: &mut TestAppContext) {
        let (ws, mut vcx) = stage(cx);
        let cx = &mut vcx;
        let key = open_pr(&ws, cx, 37, Tab::Overview);
        cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                ws.prs.get_mut(&key).unwrap().info.url = Some("https://github.com/o/r/pull/37".into());
                cx.notify();
            })
        });
        draw(cx);
        // The header's icon buttons keep their keys in their tooltips; the Overview's Review
        // button shows them.
        assert!(cx.debug_bounds("keys-⇧⌘R").is_some(), "Review shows its keys");

        let set = |cx: &mut VisualTestContext, combo: Option<&str>| {
            cx.update(|_, cx| {
                ws.update(cx, |ws, cx| ws.set_shortcut(Shortcut::ReReview, combo.map(|c| Combo::parse(c).unwrap()), cx))
            });
            draw(cx);
        };
        set(cx, Some("alt-cmd-g"));
        assert!(cx.debug_bounds("keys-⇧⌘R").is_none());
        assert!(cx.debug_bounds("keys-⌥⌘G").is_some());
        set(cx, None);
        assert!(cx.debug_bounds("keys-⌥⌘G").is_none(), "no keys, no hint");
        cx.update(|_, cx| ws.update(cx, |ws, cx| ws.reset_shortcut(Shortcut::ReReview, cx)));

        // Approve, in the Review tab.
        cx.update(|_, cx| ws.update(cx, |ws, _| ws.tab = Tab::Review));
        draw(cx);
        assert!(cx.debug_bounds("keys-⌘↵").is_some(), "Approve shows its keys");
    }

    /// Record in Settings: the next combination is saved; Esc cancels; Shift alone isn't enough.
    #[gpui::test]
    fn recording_a_shortcut_takes_the_next_combination(cx: &mut TestAppContext) {
        let (ws, mut vcx) = stage(cx);
        let cx = &mut vcx;
        open_pr(&ws, cx, 34, Tab::Overview);
        cx.update(|_, cx| ws.update(cx, |ws, cx| ws.toggle_settings(cx)));
        draw(cx);
        let record = cx.debug_bounds("record-ask_session").expect("Settings lists the shortcut");
        cx.simulate_click(record.center(), Modifiers::default());
        assert_eq!(ws.read_with(cx, |ws, _| ws.recording), Some(Shortcut::AskSession));
        cx.simulate_keystrokes("escape");
        let (recording, keys) = ws.read_with(cx, |ws, _| (ws.recording, ws.shortcut(Shortcut::AskSession)));
        assert_eq!((recording, keys), (None, Some(Shortcut::AskSession.default_combo())));

        cx.update(|_, cx| ws.update(cx, |ws, cx| ws.record_shortcut(Some(Shortcut::AskSession), cx)));
        cx.simulate_keystrokes("shift-k");
        assert!(ws.read_with(cx, |ws, _| ws.recording.is_some() && ws.record_note.is_some()));
        cx.simulate_keystrokes("cmd-alt-j");
        let (recording, keys, saved) = ws.read_with(cx, |ws, _| {
            (ws.recording, ws.shortcut(Shortcut::AskSession), ws.cfg.shortcuts.get("ask_session").cloned())
        });
        assert_eq!(recording, None);
        assert_eq!(keys, Some(Combo::parse("cmd-alt-j").unwrap()));
        assert_eq!(saved.as_deref(), Some("alt-cmd-j"));

        // On the keys of a shortcut that works in the same place, Settings says so.
        draw(cx);
        assert!(cx.debug_bounds("clash-ask_session").is_none());
        cx.update(|_, cx| ws.update(cx, |ws, cx| ws.record_shortcut(Some(Shortcut::AskSession), cx)));
        cx.simulate_keystrokes("cmd-enter");
        draw(cx);
        assert!(cx.debug_bounds("clash-ask_session").is_some());
        assert!(cx.debug_bounds("clash-approve").is_some());

        cx.update(|_, cx| ws.update(cx, |ws, cx| ws.reset_shortcut(Shortcut::AskSession, cx)));
        assert!(ws.read_with(cx, |ws, _| ws.cfg.shortcuts.is_empty()));
    }
}
