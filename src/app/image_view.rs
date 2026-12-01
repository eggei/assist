//! Images in PR descriptions and comments: downloading them, and the zoom view.

use std::path::PathBuf;

use gpui_kit::*;

use super::Workspace;
use crate::{config, images, process};

pub enum ImageLoad {
    Loading,
    Ready { path: PathBuf, size: (u32, u32) },
    Failed(String),
}

/// An image opened over the window.
pub struct Zoom {
    pub url: String,
    /// `None` fits the image to the window.
    pub scale: Option<f32>,
}

pub const MIN_SCALE: f32 = 0.1;
pub const MAX_SCALE: f32 = 8.0;

pub fn images_dir() -> PathBuf {
    config::home().join("images")
}

impl Workspace {
    /// Starts downloading the images these bodies show that aren't loaded or loading.
    pub fn ensure_images<'a>(&mut self, bodies: impl IntoIterator<Item = &'a str>, cx: &mut Context<Self>) {
        let mut wanted: Vec<String> = Vec::new();
        for body in bodies {
            for url in images::urls(body) {
                if !self.images.contains_key(&url) && !wanted.contains(&url) {
                    wanted.push(url);
                }
            }
        }
        if wanted.is_empty() {
            return;
        }
        for url in &wanted {
            self.images.insert(url.clone(), ImageLoad::Loading);
        }
        cx.spawn(async move |this, cx| {
            let loaded = process::job(None, move || {
                let dir = images_dir();
                // A few at a time: a PR's screenshots are often several MB each.
                let mut out = Vec::new();
                for chunk in wanted.chunks(4) {
                    let got: Vec<_> = std::thread::scope(|s| {
                        let handles: Vec<_> = chunk
                            .iter()
                            .map(|url| {
                                let dir = &dir;
                                s.spawn(move || (url.clone(), images::fetch(dir, url)))
                            })
                            .collect();
                        handles.into_iter().filter_map(|h| h.join().ok()).collect()
                    });
                    out.extend(got);
                }
                out
            })
            .await;
            this.update(cx, |this, cx| {
                for (url, res) in loaded {
                    let state = match res.and_then(|path| {
                        images::dimensions(&path)
                            .map(|size| (path, size))
                            .ok_or_else(|| anyhow::anyhow!("not an image this app can show"))
                    }) {
                        Ok((path, size)) => ImageLoad::Ready { path, size },
                        Err(e) => {
                            log::warn!("loading image {url}: {e:#}");
                            ImageLoad::Failed(format!("{e:#}"))
                        }
                    };
                    this.images.insert(url, state);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Where a body's image is drawn from: the downloaded file, or, until it is there, a
    /// path that doesn't exist (so nothing is drawn and no failed load is remembered for it).
    pub fn image_paths(&self) -> std::sync::Arc<std::collections::HashMap<String, PathBuf>> {
        std::sync::Arc::new(
            self.images
                .iter()
                .filter_map(|(url, s)| match s {
                    ImageLoad::Ready { path, .. } => Some((url.clone(), path.clone())),
                    _ => None,
                })
                .collect(),
        )
    }

    pub fn open_zoom(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.zoom = Some(Zoom { url: url.to_string(), scale: None });
        window.focus(&self.zoom_focus, cx);
        cx.notify();
    }

    pub fn close_zoom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.zoom = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Multiplies the scale, starting from `fit` when the image is fitted.
    pub fn zoom_by(&mut self, factor: f32, fit: f32, cx: &mut Context<Self>) {
        if let Some(z) = &mut self.zoom {
            z.scale = Some((z.scale.unwrap_or(fit) * factor).clamp(MIN_SCALE, MAX_SCALE));
            cx.notify();
        }
    }

    pub fn zoom_to(&mut self, scale: Option<f32>, cx: &mut Context<Self>) {
        if let Some(z) = &mut self.zoom {
            z.scale = scale;
            cx.notify();
        }
    }
}
