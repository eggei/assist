//! Prompt feedback (development only, see `crate::feedback`): flagging text an agent wrote,
//! running the improver, and editing or restoring each prompt's guidance.

use std::collections::HashMap;

use chrono::Utc;
use gpui_kit::component::input::TextareaState;
use gpui_kit::*;

use super::*;
use crate::feedback::{self, Block, Decision, Feedback, Outcome, Store};

/// Feedback you're writing on one block.
pub struct FeedbackDraft {
    pub key: String,
    pub block: Block,
    /// What you highlighted in the block before pressing feedback; empty for the whole block.
    pub quote: String,
    pub input: Entity<TextareaState>,
}

#[derive(Default)]
pub struct FeedbackUi {
    pub store: Store,
    pub draft: Option<FeedbackDraft>,
    /// The feedback whose answer shows under its block: PR key, block id, feedback id.
    pub shown: Option<(String, String, String)>,
    /// The prompt editor shows the guidance instead of the template.
    pub show_guidance: bool,
    guidance_editors: HashMap<&'static str, Entity<TextareaState>>,
}

impl FeedbackUi {
    pub fn load() -> Self {
        let mut store = Store::load();
        if store.recover()
            && let Err(e) = store.save()
        {
            log::warn!("couldn't save {}: {e:#}", feedback::path().display());
        }
        Self { store, ..Self::default() }
    }

    /// The feedback to show under a block, if any.
    pub fn shown_for(&self, key: &str, block: &Block) -> Option<&Feedback> {
        let (k, b, id) = self.shown.as_ref()?;
        (k == key && *b == block.id()).then(|| self.store.feedback.iter().find(|f| &f.id == id)).flatten()
    }

    pub fn is_drafting(&self, key: &str, block: &Block) -> bool {
        self.draft.as_ref().is_some_and(|d| d.key == key && d.block == *block)
    }
}

impl Workspace {
    /// Opens the feedback box under a block, quoting what's highlighted in it.
    pub fn open_feedback(&mut self, key: &str, block: Block, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self.rec(key).and_then(|r| block.text(r)) else { return };
        let selection = gpui_kit::base::TextSelection::selected_text(window, cx).to_string();
        let quote = feedback::quote_from_selection(&text, &selection);
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 10)
                .placeholder("What would be better here, and why? (\"Too long: one sentence is enough\", \"Say which caller breaks\")")
        });
        input.update(cx, |s, cx| s.focus(window, cx));
        self.fb.draft = Some(FeedbackDraft { key: key.to_string(), block, quote, input });
        self.fb.shown = None;
        cx.notify();
    }

    pub fn close_feedback(&mut self, cx: &mut Context<Self>) {
        self.fb.draft = None;
        self.fb.shown = None;
        cx.notify();
    }

    /// Logs the feedback and runs the improver on it in the background.
    pub fn send_feedback(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.fb.draft.take() else { return };
        let comment = draft.input.read(cx).value().trim().to_string();
        let Some(rec) = self.rec(&draft.key) else { return };
        let Some(block_text) = draft.block.text(rec) else { return };
        if comment.is_empty() {
            self.fb.draft = Some(draft);
            return;
        }
        let id = self.fb.store.next_id();
        let entry = Feedback {
            id: id.clone(),
            at: Utc::now(),
            pr: draft.key.clone(),
            pr_title: rec.info.title.clone(),
            source: draft.block.source(rec).to_string(),
            block: draft.block.label(),
            block_text,
            quote: draft.quote,
            comment,
            outcome: Outcome::Thinking,
            version: None,
            reply: String::new(),
            diagnosis: String::new(),
            related: vec![],
            cost: 0.0,
        };
        let context = draft.block.context(rec);
        // Where the improver may glance at the code: the checkout the review ran in.
        let cwd = store::session_dir(rec).filter(|d| d.exists()).unwrap_or_else(crate::config::home);
        self.fb.store.feedback.push(entry.clone());
        self.save_feedback();
        self.fb.shown = Some((draft.key.clone(), draft.block.id(), id.clone()));
        self.status = format!("Working out why the prompt wrote that ({id})…");
        let cfg = self.cfg.clone();
        let snapshot = Store {
            format: feedback::FORMAT,
            versions: self.fb.store.versions.clone(),
            feedback: self.fb.store.feedback.clone(),
        };
        cx.spawn(async move |this, cx| {
            let res = process::job(None, move || feedback::improve(&cfg, &snapshot, &entry, &context, &cwd)).await;
            this.update(cx, |this, cx| this.finish_feedback(&id, res, cx)).ok();
        })
        .detach();
        cx.notify();
    }

    fn finish_feedback(&mut self, id: &str, res: anyhow::Result<Decision>, cx: &mut Context<Self>) {
        let version = match &res {
            Ok(d) if d.apply => {
                let why = format!("{id}: {}", d.reply);
                self.fb.store.set(&d.prompt, &d.guidance, &why, Some(id.to_string())).map(|n| (d.prompt.clone(), n))
            }
            _ => None,
        };
        let Some(f) = self.fb.store.get_mut(id) else { return };
        match res {
            Ok(d) => {
                log::info!(
                    "feedback {id}: {} {} (${:.2})",
                    if d.apply { "applied to" } else { "held for" },
                    d.prompt,
                    d.cost
                );
                f.outcome = if version.is_some() { Outcome::Applied } else { Outcome::Held };
                f.version = version.clone();
                f.reply = d.reply;
                f.diagnosis = d.diagnosis;
                f.related = d.related;
                f.cost = d.cost;
                self.spent += d.cost;
                self.status = match &version {
                    Some((p, n)) => format!("{id}: updated the {} guidance to version {n}.", prompts::def(p).name),
                    None => format!("{id}: no prompt change; kept it in the log."),
                };
            }
            Err(e) => {
                log::warn!("feedback {id} failed: {e:#}");
                f.outcome = Outcome::Failed;
                f.reply = format!("The improver failed: {e}");
                self.status = format!("{id}: the improver failed.");
            }
        }
        if let Some((p, _)) = &version {
            self.guidance_changed(p, cx);
        }
        self.save_feedback();
        cx.notify();
    }

    fn save_feedback(&mut self) {
        if let Err(e) = self.fb.store.save() {
            self.status = format!("Couldn't save {}: {e}", feedback::path().display());
        }
    }

    /// After a prompt's guidance changes: runs from now on use it, and its editor shows it.
    fn guidance_changed(&mut self, prompt: &str, cx: &mut Context<Self>) {
        self.cfg.guidance = self.fb.store.all_current();
        if let Some(key) = feedback::TARGETS.iter().find(|k| **k == prompt) {
            // Made again with the new text the next time it's drawn.
            self.fb.guidance_editors.remove(key);
        }
        cx.notify();
    }

    pub fn guidance_editor(
        &mut self,
        key: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TextareaState> {
        if let Some(e) = self.fb.guidance_editors.get(key) {
            return e.clone();
        }
        let text = self.fb.store.current(key).to_string();
        let e = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("No guidance yet. Feedback on this prompt's answers lands here, or write some yourself as Markdown bullets.")
                .default_value(text)
        });
        self.fb.guidance_editors.insert(key, e.clone());
        e
    }

    /// Saves what you typed as a new version of a prompt's guidance.
    pub fn save_guidance(&mut self, key: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.guidance_editor(key, window, cx).read(cx).value().to_string();
        if let Some(n) = self.fb.store.set(key, &text, "Edited by hand", None) {
            self.status = format!("Saved version {n} of the {} guidance.", prompts::def(key).name);
            self.save_feedback();
            self.guidance_changed(key, cx);
        }
    }

    /// Makes an earlier version of a prompt's guidance current again (as a new version).
    pub fn restore_guidance(&mut self, key: &str, n: u32, cx: &mut Context<Self>) {
        if let Some(m) = self.fb.store.restore(key, n) {
            self.status = format!("Restored version {n} of the {} guidance as version {m}.", prompts::def(key).name);
            self.save_feedback();
            self.guidance_changed(key, cx);
        }
    }

    /// Opens a prompt's guidance in the prompt editor.
    pub fn open_guidance(&mut self, key: &'static str, cx: &mut Context<Self>) {
        self.show_prompts = true;
        self.show_settings = false;
        self.prompt_key = key;
        self.fb.show_guidance = true;
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use chrono::Utc;
    use gpui_kit::{
        AppContext as _, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px, size,
    };

    use super::{Decision, FeedbackUi};
    use crate::app::{Tab, Workspace};
    use crate::feedback::{Block, Feedback, Outcome};
    use crate::model::{PrRecord, Review, ReviewStatus, SourceKind};
    use crate::prompts;

    const VERDICT: &str = "Adds retries to the fetcher. Low risk; merge as is.";

    fn reviewed_pr() -> PrRecord {
        let mut info = crate::actions::tests::info(31);
        // A branch, so nothing asks gh for its conversation.
        info.source = SourceKind::Git;
        let mut rec = PrRecord::new(info);
        rec.review = Some(Review {
            head_sha: "a".repeat(40),
            title: "Add retries".into(),
            description: "Retries failed fetches.".into(),
            author_notes: vec![],
            walkthrough: vec![],
            agent_summary: "Briefing.".into(),
            overall: VERDICT.into(),
            assist_session_id: "s".into(),
            cost_usd: 0.0,
            created_at: Utc::now(),
            worktree: None,
        });
        rec.status = ReviewStatus::Reviewed;
        rec
    }

    /// Highlight part of the verdict, press its feedback link: the highlight is quoted.
    /// The improver's change then applies to the next prompt, and Undo takes it back.
    #[gpui::test]
    fn highlighted_text_is_quoted_and_applied_guidance_can_be_undone(cx: &mut TestAppContext) {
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
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        let rec = reviewed_pr();
        let key = rec.info.key();
        cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                ws.fb = FeedbackUi::default();
                ws.cfg.guidance.clear();
                ws.diff_loading.insert(key.clone());
                ws.prs.insert(key.clone(), rec);
                ws.selected = Some(key.clone());
                ws.tab = Tab::Overview;
                cx.notify();
            })
        });
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });

        let text = cx.debug_bounds("verdict-text").expect("the verdict is drawn");
        let y = text.center().y;
        cx.simulate_mouse_down(point(text.left() + px(1.), y), MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(point(text.left() + px(120.), y), Some(MouseButton::Left), Modifiers::default());
        cx.simulate_mouse_up(point(text.left() + px(120.), y), MouseButton::Left, Modifiers::default());
        let selected = cx.update(|window, cx| {
            let _ = window.draw(cx);
            gpui_kit::base::TextSelection::selected_text(window, cx).to_string()
        });
        assert!(!selected.trim().is_empty() && VERDICT.contains(selected.trim()), "selected {selected:?}");

        let button = cx.debug_bounds("fb-verdict").expect("the verdict has a feedback link");
        cx.simulate_click(button.center(), Modifiers::default());
        let quote = ws.read_with(cx, |ws, _| ws.fb.draft.as_ref().map(|d| (d.block.clone(), d.quote.clone())));
        assert_eq!(quote, Some((Block::Verdict, selected.trim().to_string())));

        // What the improver would answer, without running it.
        cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                let quote = ws.fb.draft.take().unwrap().quote;
                let id = ws.fb.store.next_id();
                ws.fb.store.feedback.push(Feedback {
                    id: id.clone(),
                    at: Utc::now(),
                    pr: key.clone(),
                    pr_title: "PR 31".into(),
                    source: prompts::REVIEW.into(),
                    block: Block::Verdict.label(),
                    block_text: VERDICT.into(),
                    quote,
                    comment: "Too vague: say what the risk is.".into(),
                    outcome: Outcome::Thinking,
                    version: None,
                    reply: String::new(),
                    diagnosis: String::new(),
                    related: vec![],
                    cost: 0.0,
                });
                ws.fb.shown = Some((key.clone(), Block::Verdict.id(), id.clone()));
                let decision = Decision {
                    apply: true,
                    prompt: prompts::REVIEW.into(),
                    guidance: "- In the verdict, name the main risk.".into(),
                    diagnosis: "The prompt asks how risky, not why.".into(),
                    reply: "Added a rule to name the main risk.".into(),
                    related: vec![],
                    cost: 0.1,
                };
                ws.finish_feedback(&id, Ok(decision), cx);
            })
        });
        ws.read_with(cx, |ws, _| {
            let f = ws.fb.shown_for(&key, &Block::Verdict).unwrap();
            assert_eq!((f.outcome, f.version.clone()), (Outcome::Applied, Some((prompts::REVIEW.to_string(), 1))));
            let sent = ws.cfg.render_prompt(prompts::REVIEW, &[("pr", "P"), ("diff", "D")]);
            assert!(sent.ends_with("- In the verdict, name the main risk."));
        });
        // The answer card draws; its Undo restores version 0, no guidance.
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        cx.update(|_, cx| ws.update(cx, |ws, cx| ws.restore_guidance(prompts::REVIEW, 0, cx)));
        ws.read_with(cx, |ws, _| {
            assert_eq!(ws.fb.store.current(prompts::REVIEW), "");
            assert_eq!(ws.fb.store.current_n(prompts::REVIEW), 2);
            assert!(!ws.cfg.render_prompt(prompts::REVIEW, &[]).contains("name the main risk"));
        });
    }
}
