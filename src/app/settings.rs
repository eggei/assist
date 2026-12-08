//! The settings view.

use gpui_kit::*;

use super::*;

impl Workspace {
    /// Shows the settings in place of the PR, or hides them. Closes the prompt editor.
    pub fn toggle_settings(&mut self, cx: &mut Context<Self>) {
        self.show_settings = !self.show_settings;
        if self.show_settings {
            self.show_prompts = false;
        }
        cx.notify();
    }

    /// Reviews waiting for their turn.
    pub fn queued_reviews(&self) -> usize {
        self.queue.len()
    }
}

#[cfg(test)]
mod tests {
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
}
