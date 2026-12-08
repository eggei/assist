//! The PR list's right-click menu. It opens just below and right of the pointer, so the
//! pointer doesn't cover its first item (gpui-kit's context menu opens right under it).

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::*;

use super::*;

/// How far from the pointer's tip the menu's top left corner sits: past the arrow.
pub const OFFSET: Point<Pixels> = Point { x: px(10.), y: px(14.) };

/// The open menu: where it was asked for, and the menu itself.
pub struct RowMenu {
    pub at: Point<Pixels>,
    pub menu: Entity<PopupMenu>,
    _dismissed: Subscription,
}

impl Workspace {
    /// Opens the menu of the PR row under the pointer at `at` (window coordinates).
    pub fn open_row_menu(&mut self, key: &str, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rec) = self.rec(key) else { return };
        let url = rec.info.url.clone();
        let busy = self.running_reviews.contains(key) || self.queue.iter().any(|k| k == key);
        let review_label = match rec.status {
            _ if busy => "Reviewing…",
            ReviewStatus::Reviewed | ReviewStatus::Failed => "Review again",
            _ => "Review",
        };
        let hidden = self.is_hidden(rec);
        // A row among the PRs picked with Cmd+click also offers to review all of them.
        let picked = self.picked();
        let picked = (picked.len() > 1 && picked.iter().any(|k| k == key)).then_some(picked.len());
        let ws = cx.entity().downgrade();
        let key = key.to_string();
        let menu = PopupMenu::build(window, cx, move |mut menu, _, _| {
            menu = menu.min_w(px(180.));
            if let Some(n) = picked {
                let (ws_apart, ws_together) = (ws.clone(), ws.clone());
                menu = menu
                    .item(PopupMenuItem::new(format!("Review {n} PRs separately")).icon(IconName::Sparkles).on_click(
                        move |_, _, cx| {
                            let _ = ws_apart.update(cx, |this, cx| this.review_picked_separately(cx));
                        },
                    ))
                    .item(PopupMenuItem::new(format!("Review {n} PRs in one session")).icon(IconName::Layers).on_click(
                        move |_, _, cx| {
                            let _ = ws_together.update(cx, |this, cx| this.review_picked_together(cx));
                        },
                    ))
                    .separator();
            }
            if let Some(url) = url {
                menu = menu.item(
                    PopupMenuItem::new("Go to PR")
                        .icon(IconName::ExternalLink)
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                );
            }
            let (ws_review, key_review) = (ws.clone(), key.clone());
            menu = menu.item(PopupMenuItem::new(review_label).icon(IconName::Sparkles).disabled(busy).on_click(
                move |_, _, cx| {
                    let _ = ws_review.update(cx, |this, cx| this.request_review(&key_review, cx));
                },
            ));
            let (ws_hide, key_hide) = (ws.clone(), key.clone());
            menu.separator().item(
                PopupMenuItem::new(if hidden { "Unhide" } else { "Hide" })
                    .icon(if hidden { IconName::Eye } else { IconName::EyeOff })
                    .on_click(move |_, _, cx| {
                        let _ = ws_hide.update(cx, |this, cx| this.set_hidden(&key_hide, !hidden, cx));
                    }),
            )
        });
        self.show_row_menu(menu, at, window, cx);
    }

    /// Shows `menu` at `at` and keeps it until it's dismissed: by a pick, Esc or a click
    /// elsewhere.
    pub(super) fn show_row_menu(
        &mut self,
        menu: Entity<PopupMenu>,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dismissed = cx.subscribe_in(&menu, window, |this, menu, _: &DismissEvent, _, cx| {
            // A right-click on another row opens its menu before this one hears it's dismissed.
            if this.row_menu.as_ref().is_some_and(|m| &m.menu == menu) {
                this.row_menu = None;
                cx.notify();
            }
        });
        menu.focus_handle(cx).focus(window, cx);
        self.row_menu = Some(RowMenu { at, menu, _dismissed: dismissed });
        cx.notify();
    }

    /// The open menu, drawn over everything.
    pub fn render_row_menu(&self) -> Option<AnyElement> {
        let m = self.row_menu.as_ref()?;
        Some(
            deferred(
                anchored()
                    .position(m.at + OFFSET)
                    .snap_to_window_with_margin(px(8.))
                    .anchor(Anchor::TopLeft)
                    .child(m.menu.clone()),
            )
            .with_priority(gpui_kit::base::POPUP_PRIORITY)
            .into_any_element(),
        )
    }
}
