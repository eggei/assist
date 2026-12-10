//! Markdown with images (PR descriptions and comments), and the zoom view an image opens in.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::*;

use super::theme::*;
use crate::app::{ImageLoad, MIN_SCALE, Pane, Workspace};
use crate::images;

const STEP: f32 = 1.25;

impl Workspace {
    /// A Markdown body whose images are downloaded with your GitHub login and open in the
    /// zoom view when clicked.
    pub(super) fn markdown_body(
        &mut self,
        p: &Pal,
        id: SharedString,
        body: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Everywhere it's used, it's in the Overview tab.
        let scroll = self.finder.overview_scroll.clone();
        let urls = images::urls(body);
        if urls.is_empty() {
            return self.md_view(p, Pane::Main, &scroll, id, body, cx).into_any_element();
        }
        self.ensure_images([body], cx);
        let paths = self.image_paths();
        // Until an image is downloaded it is drawn from a file that doesn't exist: nothing shows.
        let pending = crate::app::images_dir().join("pending");
        let ws = cx.entity().downgrade();
        let sizes: std::collections::HashMap<&str, (u32, u32)> = urls
            .iter()
            .filter_map(|u| match self.images.get(u) {
                Some(ImageLoad::Ready { size, .. }) => Some((u.as_str(), *size)),
                _ => None,
            })
            .collect();
        let linked = images::with_zoom_links(body, |u| sizes.get(u).copied());
        let view = self
            .md_view(p, Pane::Main, &scroll, id, &linked, cx)
            .image_source(move |uri| match paths.get(uri.as_ref()) {
                Some(path) => ImageSource::from(path.clone()),
                None => ImageSource::from(pending.clone()),
            })
            .on_link_click(move |link, event, window, cx| {
                if let Some(url) = images::zoom_target(link) {
                    if !event.is_right_click() {
                        let url = url.to_string();
                        ws.update(cx, |this, cx| this.open_zoom(&url, window, cx)).ok();
                    }
                } else if !event.is_right_click() {
                    cx.open_url(link);
                }
            });

        let loading = urls.iter().filter(|u| matches!(self.images.get(*u), Some(ImageLoad::Loading))).count();
        let failed: Vec<&str> = urls
            .iter()
            .filter_map(|u| match self.images.get(u) {
                Some(ImageLoad::Failed(e)) => Some(e.as_str()),
                _ => None,
            })
            .collect();
        let mut col = v_flex().gap_1().child(view);
        if loading > 0 {
            col = col.child(
                div()
                    .text_xs()
                    .text_color(p.muted)
                    .child(format!("Loading {loading} image{}…", if loading == 1 { "" } else { "s" })),
            );
        }
        if let Some(why) = failed.first() {
            col = col.child(div().text_xs().text_color(p.yellow).child(format!(
                "{} image{} couldn't load: {}",
                failed.len(),
                if failed.len() == 1 { "" } else { "s" },
                short(why, 160)
            )));
        }
        col.into_any_element()
    }

    /// The open image over the whole window: scroll to pan, pinch, the buttons or
    /// + − 0 1 to zoom, click the image to switch between fitted and actual size, Esc to close.
    pub(super) fn render_zoom(&mut self, p: &Pal, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let zoom = self.zoom.as_ref()?;
        let url = zoom.url.clone();
        let bar_h = 44.;
        let view = window.viewport_size();
        let (avail_w, avail_h) = (f32::from(view.width) - 48., f32::from(view.height) - bar_h - 48.);

        let (content, fit, info) = match self.images.get(&url) {
            Some(ImageLoad::Ready { path, size: (w, h) }) => {
                let (w, h) = (*w as f32, *h as f32);
                let fit = (avail_w / w).min(avail_h / h).clamp(MIN_SCALE, 1.0);
                let scale = zoom.scale.unwrap_or(fit);
                let fitted = zoom.scale.is_none();
                let el = img(path.clone())
                    .id("zoom-image")
                    .debug_selector(|| "zoom-image".into())
                    .flex_none()
                    .w(px(w * scale))
                    .h(px(h * scale))
                    .cursor(if fitted { CursorStyle::PointingHand } else { CursorStyle::Arrow })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.zoom_to(if fitted { Some(1.0) } else { None }, cx);
                    }))
                    .into_any_element();
                (el, fit, format!("{} × {} · {:.0}%", w as u32, h as u32, scale * 100.))
            }
            Some(ImageLoad::Failed(e)) => (
                div().text_color(p.yellow).child(format!("Couldn't load it: {e}")).into_any_element(),
                1.,
                String::new(),
            ),
            _ => (div().text_color(p.muted).child("Loading…").into_any_element(), 1., String::new()),
        };

        let button = |id: &'static str, label: &'static str, tip: &'static str| {
            Button::new(id).label(label).xsmall().ghost().tooltip(tip)
        };
        let open_url = url.clone();
        let bar = h_flex()
            .h(px(bar_h))
            .px_3()
            .gap_1()
            .border_b_1()
            .border_color(p.border)
            .bg(p.panel)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().flex_1().min_w_0().truncate().text_xs().text_color(p.muted).child(info))
            .child(
                button("zoom-out", "−", "Zoom out (−)")
                    .on_click(cx.listener(move |this, _, _, cx| this.zoom_by(1. / STEP, fit, cx))),
            )
            .child(
                button("zoom-fit", "Fit", "Fit to the window (0)")
                    .child(fixed_keycap("0"))
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_to(None, cx))),
            )
            .child(
                button("zoom-actual", "100%", "Actual size (1)")
                    .child(fixed_keycap("1"))
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_to(Some(1.0), cx))),
            )
            .child(
                button("zoom-in", "+", "Zoom in (+)")
                    .on_click(cx.listener(move |this, _, _, cx| this.zoom_by(STEP, fit, cx))),
            )
            .child(
                button("zoom-browser", "Open in browser", "Opens the image on GitHub")
                    .on_click(move |_, _, cx| cx.open_url(&open_url)),
            )
            .child(
                button("zoom-close", "×", "Close (Esc)")
                    .child(fixed_keycap("escape"))
                    .on_click(cx.listener(|this, _, window, cx| this.close_zoom(window, cx))),
            );

        Some(
            v_flex()
                .id("zoom")
                .key_context("ImageZoom")
                .track_focus(&self.zoom_focus)
                .absolute()
                .inset_0()
                .occlude()
                .bg(gpui_kit::black().opacity(0.88))
                .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                    match ev.keystroke.key.as_str() {
                        "escape" => this.close_zoom(window, cx),
                        "=" | "+" => this.zoom_by(STEP, fit, cx),
                        "-" => this.zoom_by(1. / STEP, fit, cx),
                        "0" => this.zoom_to(None, cx),
                        "1" => this.zoom_to(Some(1.0), cx),
                        _ => return,
                    }
                    cx.stop_propagation();
                }))
                .on_pinch(cx.listener(move |this, ev: &PinchEvent, _, cx| this.zoom_by(1. + ev.delta, fit, cx)))
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.close_zoom(window, cx)))
                .child(bar)
                .child(
                    div().id("zoom-scroll").flex_1().min_h_0().overflow_scroll().child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .min_w_full()
                            .min_h_full()
                            .p_6()
                            .child(content),
                    ),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Instant;

    use gpui_kit::{AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext, point, px, size};

    use crate::app::{ImageLoad, Tab, Workspace};
    use crate::model::*;
    use crate::source::{Conversation, PrComment};

    const URL: &str = "https://github.com/user-attachments/assets/shot";

    fn texts(cx: &mut VisualTestContext) -> Vec<(String, f32, f32)> {
        cx.update(|w, _| {
            gpui_kit::base::test_support::texts(w)
                .iter()
                .filter(|t| t.visible())
                .map(|t| (t.text().to_string(), f32::from(t.bounds().origin.x), f32::from(t.bounds().origin.y)))
                .collect()
        })
    }

    fn draw(cx: &mut VisualTestContext) {
        for _ in 0..3 {
            cx.update(|w, cx| {
                let _ = w.draw(cx);
            });
            // Images load on the background executor.
            cx.run_until_parked();
        }
    }

    #[gpui::test]
    fn a_comments_image_shows_and_opens_in_the_zoom_view(cx: &mut TestAppContext) {
        let home = std::env::temp_dir().join(format!("assist-composer-test-{}", std::process::id()));
        // SAFETY: every test that sets ASSIST_HOME sets it to this same folder.
        unsafe { std::env::set_var("ASSIST_HOME", &home) };
        std::fs::create_dir_all(&home).unwrap();
        let png = home.join("shot.png");
        image::RgbaImage::from_pixel(2662, 1610, image::Rgba([200, 40, 40, 255])).save(&png).unwrap();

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
        let info = crate::actions::tests::info(9);
        let key = info.key();
        cx.update(|_, cx| {
            ws.update(cx, |ws, _| {
                ws.prs.insert(key.clone(), PrRecord::new(info));
                ws.images.insert(URL.into(), ImageLoad::Ready { path: png.clone(), size: (2662, 1610) });
                let comment = |author: &str, body: String, at: i64| PrComment {
                    author: author.into(),
                    place: "commented".into(),
                    body,
                    at: chrono::DateTime::from_timestamp(at, 0),
                    ..Default::default()
                };
                ws.conversations.insert(
                    key.clone(),
                    (
                        Instant::now(),
                        Ok(Conversation {
                            comments: vec![
                                comment("older", "First comment".into(), 1_700_000_000),
                                comment(
                                    "newer",
                                    format!(
                                        "Look:\n\n<img width=\"1331\" height=\"805\" alt=\"Shot\" src=\"{URL}\" />"
                                    ),
                                    1_700_100_000,
                                ),
                            ],
                            ..Default::default()
                        }),
                    ),
                );
                ws.selected = Some(key);
                ws.tab = Tab::Overview;
            })
        });
        draw(&mut cx);

        // Newest first.
        let t = texts(&mut cx);
        let y_of = |s: &str| t.iter().find(|(x, _, _)| x == s).map(|(_, _, y)| *y);
        let (newer, older) = (y_of("Look:").expect("newer comment"), y_of("First comment").expect("older comment"));
        assert!(newer < older, "the newest comment comes first");
        // The screenshot is drawn as a preview (640×387), not at its own height.
        let gap = older - newer;
        assert!(gap > 387. && gap < 500., "the image is drawn as a preview ({newer} → {older})");
        let x = t.iter().find(|(s, _, _)| s == "Look:").unwrap().1;

        cx.simulate_click(point(px(x + 100.), px(newer + 150.)), Modifiers::default());
        draw(&mut cx);
        assert_eq!(ws.read_with(&cx, |ws, _| ws.zoom.as_ref().map(|z| z.url.clone())), Some(URL.to_string()));
        let scale = |cx: &mut VisualTestContext| ws.read_with(cx, |ws, _| ws.zoom.as_ref().and_then(|z| z.scale));
        let near = |a: Option<f32>, b: f32| a.is_some_and(|a| (a - b).abs() < 0.01);
        assert_eq!(scale(&mut cx), None, "opens fitted");

        // Fitted, the 2662×1610 image fills the window's height: (1080 − 44 − 48) / 1610.
        let fit = 988. / 1610.;
        let shown = cx.debug_bounds("zoom-image").expect("the zoom view draws the image");
        assert!((f32::from(shown.size.height) - 988.).abs() < 1., "fitted: {shown:?}");
        cx.simulate_keystrokes("-");
        draw(&mut cx);
        assert!(near(scale(&mut cx), fit / 1.25));
        cx.simulate_keystrokes("+");
        cx.simulate_keystrokes("+");
        draw(&mut cx);
        assert!(near(scale(&mut cx), fit * 1.25));
        cx.simulate_keystrokes("0");
        draw(&mut cx);
        assert_eq!(scale(&mut cx), None);
        // A click on the image itself shows it at actual size; a click outside it closes the view.
        let shown = cx.debug_bounds("zoom-image").unwrap();
        cx.simulate_click(shown.center(), Modifiers::default());
        draw(&mut cx);
        assert_eq!(scale(&mut cx), Some(1.0));
        let shown = cx.debug_bounds("zoom-image").unwrap();
        assert_eq!((f32::from(shown.size.width), f32::from(shown.size.height)), (2662., 1610.));
        cx.simulate_keystrokes("0");
        draw(&mut cx);
        cx.simulate_keystrokes("escape");
        draw(&mut cx);
        assert!(ws.read_with(&cx, |ws, _| ws.zoom.is_none()));

        cx.simulate_click(point(px(x + 100.), px(newer + 150.)), Modifiers::default());
        draw(&mut cx);
        assert!(ws.read_with(&cx, |ws, _| ws.zoom.is_some()));
        cx.simulate_click(point(px(60.), px(600.)), Modifiers::default());
        draw(&mut cx);
        assert!(ws.read_with(&cx, |ws, _| ws.zoom.is_none()), "a click outside the image closes it");
    }
}
