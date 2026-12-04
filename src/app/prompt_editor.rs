//! The prompt editor.

use gpui_kit::component::input::TextareaState;
use gpui_kit::*;

use super::*;
use crate::prompts;

impl Workspace {
    // ---------- prompt editor ----------

    pub fn toggle_prompts(&mut self, cx: &mut Context<Self>) {
        self.show_prompts = !self.show_prompts;
        if self.show_prompts {
            self.show_settings = false;
        }
        cx.notify();
    }

    pub fn prompt_editor(
        &mut self,
        key: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TextareaState> {
        if let Some(e) = self.prompt_editors.get(key) {
            return e.clone();
        }
        let text = self.cfg.prompt(key);
        let e = cx.new(|cx| TextareaState::new(window, cx).default_value(text));
        self.prompt_editors.insert(key, e.clone());
        e
    }

    pub fn save_prompt(&mut self, key: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.prompt_editor(key, window, cx);
        let text = editor.read(cx).value().to_string();
        self.cfg.set_prompt(key, &text);
        self.finish_prompt_change(key, editor, window, cx);
    }

    pub fn reset_prompt(&mut self, key: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.prompt_editor(key, window, cx);
        self.cfg.set_prompt(key, prompts::def(key).default);
        self.finish_prompt_change(key, editor, window, cx);
    }

    pub(super) fn finish_prompt_change(
        &mut self,
        key: &'static str,
        editor: Entity<TextareaState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.status = match self.cfg.save() {
            Ok(()) => format!("Saved the {} prompt. It applies from the next run.", prompts::def(key).name),
            Err(e) => format!("Couldn't save config: {e}"),
        };
        let text = self.cfg.prompt(key);
        if editor.read(cx).value().as_ref() != text {
            editor.update(cx, |s, cx| s.set_value(text, window, cx));
        }
        cx.notify();
    }
}
