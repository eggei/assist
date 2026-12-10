//! The settings view.

use gpui_kit::*;

use super::*;
use crate::permissions::AgentPermissions;

impl Workspace {
    /// Shows the settings in place of the PR, or hides them. Closes the prompt editor.
    pub fn toggle_settings(&mut self, cx: &mut Context<Self>) {
        self.show_settings = !self.show_settings;
        if self.show_settings {
            self.show_prompts = false;
        }
        cx.notify();
    }

    /// Sets what Claude may do in the runs you start, and closes the first-launch screen.
    pub fn set_agent_permissions(&mut self, level: AgentPermissions, cx: &mut Context<Self>) {
        self.cfg.agent_permissions = Some(level);
        self.onboarding = false;
        self.onboarding_pick = None;
        self.save_config();
        cx.notify();
    }

    /// Reviews waiting for their turn.
    pub fn queued_reviews(&self) -> usize {
        self.queue.len()
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::{AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext, px, size};

    use super::Workspace;

    /// The switch turns the limit off (with a warning) and back on; + raises it.
    #[gpui::test]
    fn settings_change_how_many_reviews_run_at_once(cx: &mut TestAppContext) {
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
        cx.update(|_, cx| ws.update(cx, |ws, cx| ws.set_review_limit(Some(2), cx)));
        cx.update(|_, cx| ws.update(cx, |ws, cx| ws.toggle_settings(cx)));
        let draw = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                let _ = window.draw(cx);
            })
        };
        let limit = |cx: &mut VisualTestContext| ws.read_with(cx, |ws, _| ws.cfg.review_limit());
        draw(cx);
        assert!(cx.debug_bounds("reviews-warning").is_none());
        assert!(cx.debug_bounds("assist-model").is_some(), "Review Assist's model and effort are shown");

        let switch = cx.debug_bounds("limit-reviews").expect("the switch is drawn");
        cx.simulate_click(switch.center(), Modifiers::default());
        draw(cx);
        assert_eq!(limit(cx), None);
        assert!(cx.debug_bounds("reviews-warning").is_some(), "no limit warns");

        cx.simulate_click(switch.center(), Modifiers::default());
        draw(cx);
        assert_eq!(limit(cx), Some(2), "back on at the number it had");
        let more = cx.debug_bounds("reviews-more").expect("the + button is drawn");
        cx.simulate_click(more.center(), Modifiers::default());
        draw(cx);
        assert_eq!(limit(cx), Some(3));
    }

    /// − and + step the status interval; − stops at the floor the rate limit sets.
    #[gpui::test]
    fn settings_change_how_often_pr_status_is_checked(cx: &mut TestAppContext) {
        use crate::source::status::MIN_SECONDS;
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
        cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                ws.prs.clear();
                ws.set_status_seconds(30, cx);
                ws.toggle_settings(cx);
            })
        });
        let draw = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                let _ = window.draw(cx);
            })
        };
        let every = |cx: &mut VisualTestContext| ws.read_with(cx, |ws, _| ws.status_interval());
        let click = |cx: &mut VisualTestContext, id: &'static str| {
            let b = cx.debug_bounds(id).expect("the button is drawn");
            cx.simulate_click(b.center(), Modifiers::default());
            draw(cx);
        };
        draw(cx);
        click(cx, "status-more");
        assert_eq!(every(cx), 45);
        for _ in 0..5 {
            click(cx, "status-fewer");
        }
        assert_eq!(every(cx), MIN_SECONDS, "no further than the floor");
        assert_eq!(ws.read_with(cx, |ws, _| ws.cfg.status_seconds), MIN_SECONDS);
    }

    pub(in crate::app) fn workspace(cx: &mut TestAppContext) -> (Entity<Workspace>, VisualTestContext) {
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

    pub(in crate::app) fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
    }

    pub(in crate::app) fn click(cx: &mut VisualTestContext, id: &'static str) {
        let b = cx.debug_bounds(id).unwrap_or_else(|| panic!("{id} is drawn"));
        cx.simulate_click(b.center(), Modifiers::default());
        draw(cx);
    }

    /// The first launch covers the window until a level is picked; Continue waits for a pick.
    #[gpui::test]
    fn the_first_launch_asks_what_claude_may_do(cx: &mut TestAppContext) {
        use crate::permissions::AgentPermissions;
        let (ws, mut cx) = workspace(cx);
        cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                ws.cfg.agent_permissions = None;
                ws.onboarding = true;
                cx.notify();
            })
        });
        draw(&mut cx);
        assert!(cx.debug_bounds("onboarding").is_some());
        for id in ["onboard-read_only", "onboard-claude_code", "onboard-full"] {
            assert!(cx.debug_bounds(id).is_some(), "{id}");
        }
        assert!(cx.debug_bounds("onboard-claude_code-warning").is_some());
        assert!(cx.debug_bounds("onboard-full-warning").is_some());
        assert!(cx.debug_bounds("onboard-read_only-warning").is_none(), "read-only needs no warning");

        click(&mut cx, "onboarding-continue");
        assert!(ws.read_with(&cx, |ws, _| ws.onboarding), "nothing picked yet");

        click(&mut cx, "onboard-claude_code");
        assert_eq!(ws.read_with(&cx, |ws, _| ws.cfg.agent_permissions), None, "only Continue saves it");
        click(&mut cx, "onboarding-continue");
        let (shown, level) = ws.read_with(&cx, |ws, _| (ws.onboarding, ws.cfg.agent_permissions));
        assert!(!shown);
        assert_eq!(level, Some(AgentPermissions::ClaudeCode));
        assert!(cx.debug_bounds("onboarding").is_none());
    }

    /// Settings shows the level in use and changes it with a click.
    #[gpui::test]
    fn settings_change_what_claude_may_do(cx: &mut TestAppContext) {
        use crate::permissions::AgentPermissions;
        let (ws, mut cx) = workspace(cx);
        cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                ws.cfg.agent_permissions = Some(AgentPermissions::ReadOnly);
                ws.toggle_settings(cx);
            })
        });
        draw(&mut cx);
        ws.read_with(&cx, |ws, _| ws.settings_scroll.scroll_to_bottom());
        draw(&mut cx);
        click(&mut cx, "perm-full");
        assert_eq!(ws.read_with(&cx, |ws, _| ws.cfg.agent_permissions), Some(AgentPermissions::Full));
        assert!(cx.debug_bounds("perm-full-warning").is_some());
        for id in ["perm-read_only-command", "perm-claude_code-command", "perm-full-command"] {
            assert!(cx.debug_bounds(id).is_some(), "{id}: the flags each level runs with");
        }
        click(&mut cx, "perm-claude_code");
        assert_eq!(ws.read_with(&cx, |ws, _| ws.cfg.agent_permissions), Some(AgentPermissions::ClaudeCode));
    }

    /// What Claude wasn't allowed to run shows under its answer, with a way to go on in Claude Code.
    #[gpui::test]
    fn denials_show_under_the_answer(cx: &mut TestAppContext) {
        use crate::model::*;
        let (ws, mut cx) = workspace(cx);
        let info = crate::actions::tests::info(31);
        let key = info.key();
        cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                let mut rec = PrRecord::new(info);
                rec.chat.push(ChatMsg::new(Role::User, "File an issue for the flaky test.", None));
                let answer = ChatMsg::new(Role::Assistant, "I wasn't allowed to create it.", None);
                rec.chat.push(ChatMsg { denied: vec!["Bash: gh issue create --title Flaky".into()], ..answer });
                ws.prs.insert(key.clone(), rec);
                ws.selected = Some(key.clone());
                cx.notify();
            })
        });
        draw(&mut cx);
        assert!(cx.debug_bounds("denied-0").is_none());
        assert!(cx.debug_bounds("denied-1").is_some());
        assert!(cx.debug_bounds("denied-continue-1").is_some(), "a way to go on in Claude Code");
    }
}
