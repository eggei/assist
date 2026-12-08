//! People's GitHub avatars as small circles: the PR list's rows, the PR header and the
//! comments. Until a picture loads, and for people who aren't on GitHub, the circle shows
//! their initial.

use gpui_kit::*;

use super::theme::*;
use crate::app::{AvatarLoad, Workspace};
use crate::avatars;

/// How big an avatar is drawn in the PR list, the header and the comments.
pub(super) const AVATAR: f32 = 16.;

impl Workspace {
    /// `name`'s avatar, `size` px across. `github` is false for a branch's git author: a
    /// git name isn't a GitHub login, so it gets the initial only.
    pub(super) fn avatar(&self, p: &Pal, name: &str, github: bool, size: f32) -> AnyElement {
        let key = avatars::key(name);
        let picture = match self.avatars.get(&key).filter(|_| github) {
            Some(AvatarLoad::Ready(path)) => Some(path.clone()),
            _ => None,
        };
        let picture_selector = format!("avatar-picture-{key}");
        let circle = div()
            .debug_selector(move || format!("avatar-{key}"))
            .flex_none()
            .size(px(size))
            .rounded_full()
            .overflow_hidden()
            // Faint, so it reads as who, not as a state: color in the UI means state.
            .bg(hsla(avatars::hue(name), 0.3, 0.5, 0.22));
        match picture {
            Some(path) => circle
                .child(img(path).debug_selector(move || picture_selector).size(px(size)).rounded_full())
                .into_any_element(),
            None => circle
                .flex()
                .items_center()
                .justify_center()
                .text_size(px((size * 0.6).round()))
                .line_height(px(size))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.muted)
                .child(avatars::initial(name))
                .into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::{AppContext as _, Bounds, Entity, Pixels, TestAppContext, VisualTestContext, px, size};

    use crate::app::{AvatarLoad, Workspace};
    use crate::model::*;

    fn draw(cx: &mut VisualTestContext) {
        for _ in 0..2 {
            cx.update(|w, cx| {
                let _ = w.draw(cx);
            });
            cx.run_until_parked();
        }
    }

    #[gpui::test]
    fn a_rows_avatar_sits_on_its_title_line_and_keeps_the_row_height(cx: &mut TestAppContext) {
        let home = std::env::temp_dir().join(format!("assist-composer-test-{}", std::process::id()));
        // SAFETY: every test that sets ASSIST_HOME sets it to this same folder.
        unsafe { std::env::set_var("ASSIST_HOME", &home) };
        std::fs::create_dir_all(&home).unwrap();
        let png = home.join("avatar.png");
        image::RgbaImage::from_pixel(64, 64, image::Rgba([40, 120, 200, 255])).save(&png).unwrap();
        crate::source::set_viewer("me");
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
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        // A GitHub PR by "zed-ann" and a branch by the git author "Quinn Q".
        let gh = PrInfo { author: "zed-ann".into(), review_requested: true, ..crate::actions::tests::info(70) };
        let git = PrInfo {
            source: SourceKind::Git,
            author: "Quinn Q".into(),
            review_requested: true,
            ..crate::actions::tests::info(71)
        };
        let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
        let row_selector = leak(format!("row-{}", gh.key()));
        let title_selector = leak(format!("row-title-{}", gh.key()));
        let meta_selector = leak(format!("row-meta-{}", gh.key()));
        cx.update(|_, cx| {
            ws.update(cx, |ws, _| {
                ws.cfg.max_parallel_reviews = 0;
                for info in [gh, git] {
                    let mut rec = PrRecord::new(info);
                    rec.kept = true;
                    ws.prs.insert(rec.info.key(), rec);
                }
            })
        });
        draw(&mut cx);

        // Until a picture loads, each person shows by their initial.
        assert!(cx.debug_bounds("avatar-zed-ann").is_some() && cx.debug_bounds("avatar-quinn q").is_some());
        assert!(cx.debug_bounds("avatar-picture-zed-ann").is_none());
        let row = cx.debug_bounds(row_selector).expect("the PR's row");
        let avatar = cx.debug_bounds("avatar-zed-ann").expect("the author's avatar");
        let title = cx.debug_bounds(title_selector).expect("the title");
        assert_eq!((f32::from(avatar.size.width), f32::from(avatar.size.height)), (16., 16.));
        assert!(avatar.origin.x < title.origin.x, "the avatar starts the row");
        let middle = |b: Bounds<Pixels>| f32::from(b.origin.y) + f32::from(b.size.height) / 2.;
        assert!((middle(avatar) - middle(title)).abs() <= 1., "on the title's line: {avatar:?} {title:?}");
        assert!(avatar.size.height <= title.size.height, "no taller than the title's line");
        // The line under the title starts where the title does, past the avatar.
        let meta = cx.debug_bounds(meta_selector).expect("the meta line");
        assert!(meta.origin.x >= avatar.origin.x + avatar.size.width, "{meta:?} {avatar:?}");

        // The picture loads: the row keeps its height. A git name is no GitHub login, so
        // the branch keeps its initial even if a GitHub user of that name has a picture.
        cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                ws.avatars.insert("zed-ann".into(), AvatarLoad::Ready(png.clone()));
                ws.avatars.insert("quinn q".into(), AvatarLoad::Ready(png.clone()));
                cx.notify();
            })
        });
        draw(&mut cx);
        assert!(cx.debug_bounds("avatar-picture-zed-ann").is_some(), "the picture replaces the initial");
        assert!(cx.debug_bounds("avatar-picture-quinn q").is_none(), "a branch's author keeps the initial");
        let loaded = cx.debug_bounds(row_selector).unwrap();
        assert_eq!(loaded.size.height, row.size.height, "same height with the picture");
    }
}
