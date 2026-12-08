//! Images in PR descriptions and comments. GitHub keeps uploads behind the viewer's login,
//! so they are downloaded with the `gh` token into `<home>/images` and shown from there.
//! Each image in a body is drawn as a preview inside a link that opens it in the zoom view.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{Result, bail};

use crate::process;

/// The link scheme an image is wrapped in, so a click on it opens the zoom view.
pub const ZOOM_SCHEME: &str = "assist-image:";

const FETCH_TIMEOUT: Duration = Duration::from_secs(60);

/// The http(s) image URLs in a Markdown body, in order, each once: `![alt](url)` and `<img src="url">`.
pub fn urls(body: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for found in images(body) {
        if !out.contains(&found.url) {
            out.push(found.url);
        }
    }
    out
}

/// The largest an image is drawn in a body; a click opens it full size.
pub const PREVIEW_MAX: (u32, u32) = (640, 400);

/// The body with every image that isn't already a link turned into a [`ZOOM_SCHEME`] link.
/// An image whose size `size_of` knows is drawn at most [`PREVIEW_MAX`]: the text view
/// otherwise keeps a wide screenshot's full height, leaving a tall empty box.
pub fn with_zoom_links(body: &str, size_of: impl Fn(&str) -> Option<(u32, u32)>) -> String {
    let mut out = String::with_capacity(body.len() + 64);
    let mut at = 0;
    for found in images(body) {
        if found.linked {
            continue;
        }
        out.push_str(&body[at..found.span.start]);
        let image = &body[found.span.clone()];
        let url = &found.url;
        match size_of(url) {
            Some(natural) => {
                let (w, h) = preview_size(natural, found.size);
                out.push_str(&format!(
                    "[<img src=\"{url}\" alt=\"{}\" width=\"{w}\" height=\"{h}\">]({ZOOM_SCHEME}{url})",
                    found.alt.replace(['"', '<', '>', '[', ']'], "")
                ));
            }
            None if found.html => out.push_str(&format!("<a href=\"{ZOOM_SCHEME}{url}\">{image}</a>")),
            None => out.push_str(&format!("[{image}]({ZOOM_SCHEME}{url})")),
        }
        at = found.span.end;
    }
    out.push_str(&body[at..]);
    out
}

/// The size to draw an image at: the size the author gave (or its own), shrunk to fit
/// [`PREVIEW_MAX`] with its proportions kept.
pub fn preview_size(natural: (u32, u32), asked: (Option<u32>, Option<u32>)) -> (u32, u32) {
    let (nw, nh) = (natural.0.max(1) as f32, natural.1.max(1) as f32);
    let (w, h) = match asked {
        (Some(w), Some(h)) => (w as f32, h as f32),
        (Some(w), None) => (w as f32, w as f32 * nh / nw),
        (None, Some(h)) => (h as f32 * nw / nh, h as f32),
        (None, None) => (nw, nh),
    };
    let scale = (PREVIEW_MAX.0 as f32 / w).min(PREVIEW_MAX.1 as f32 / h).min(1.0);
    (((w * scale).round() as u32).max(1), ((h * scale).round() as u32).max(1))
}

/// The image URL a clicked link stands for, if the link is one of ours.
pub fn zoom_target(link: &str) -> Option<&str> {
    link.strip_prefix(ZOOM_SCHEME)
}

struct Found {
    url: String,
    alt: String,
    /// The `width` and `height` an `<img>` asks for.
    size: (Option<u32>, Option<u32>),
    span: std::ops::Range<usize>,
    html: bool,
    /// Already inside a Markdown link, `[![alt](url)](target)`; left alone.
    linked: bool,
}

fn images(body: &str) -> Vec<Found> {
    let mut out = Vec::new();
    let bytes = body.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if body[i..].starts_with("![")
            && let Some(f) = markdown_image(body, i)
        {
            i = f.span.end;
            out.push(f);
            continue;
        }
        // Compared as bytes: `i + 4` may fall inside a multi-byte character.
        if bytes[i..].get(..4).is_some_and(|b| b.eq_ignore_ascii_case(b"<img"))
            && let Some(f) = html_image(body, i)
        {
            i = f.span.end;
            out.push(f);
            continue;
        }
        i += body[i..].chars().next().map_or(1, char::len_utf8);
    }
    out.retain(|f| f.url.starts_with("https://") || f.url.starts_with("http://"));
    out
}

/// `![alt](url "title")` starting at `start`.
fn markdown_image(body: &str, start: usize) -> Option<Found> {
    let alt_end = start + 2 + body[start + 2..].find("](")?;
    if body[start + 2..alt_end].contains('\n') {
        return None;
    }
    let alt = body[start + 2..alt_end].to_string();
    let dest_start = alt_end + 2;
    let close = dest_start + body[dest_start..].find(')')?;
    let dest = body[dest_start..close].trim();
    let url = dest.split_whitespace().next()?.trim_matches(|c| c == '<' || c == '>');
    Some(Found {
        url: url.to_string(),
        alt,
        size: (None, None),
        span: start..close + 1,
        html: false,
        linked: start > 0 && body[..start].ends_with('['),
    })
}

/// `<img ... src="url" ...>` starting at `start`.
fn html_image(body: &str, start: usize) -> Option<Found> {
    let end = start + body[start..].find('>')? + 1;
    let tag = &body[start..end];
    let number = |name| attr(tag, name).and_then(|v| v.trim_end_matches("px").parse::<u32>().ok()).filter(|n| *n > 0);
    Some(Found {
        url: attr(tag, "src")?.to_string(),
        alt: attr(tag, "alt").unwrap_or_default().to_string(),
        size: (number("width"), number("height")),
        span: start..end,
        html: true,
        linked: false,
    })
}

/// The value of an HTML attribute in a tag: `name="v"`, `name='v'` or `name=v`.
fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    let at = loop {
        let at = from + lower[from..].find(name)?;
        let before = lower[..at].chars().last();
        let rest = lower[at + name.len()..].trim_start();
        if before.is_some_and(char::is_whitespace) && rest.starts_with('=') {
            break at;
        }
        from = at + name.len();
    };
    let after_eq = at + name.len() + tag[at + name.len()..].find('=')? + 1;
    let value = tag[after_eq..].trim_start();
    Some(match value.chars().next()? {
        q @ ('"' | '\'') => &value[1..1 + value[1..].find(q)?],
        _ => value.split(|c: char| c.is_whitespace() || c == '>').next()?.trim_end_matches('/'),
    })
}

/// Where an image is kept once downloaded.
pub fn cache_path(dir: &Path, url: &str) -> PathBuf {
    dir.join(format!("{:016x}", hash(url)))
}

/// FNV-1a: stable across builds and runs, unlike `DefaultHasher`.
pub fn hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// The image at `url`, from the cache or downloaded into it.
pub fn fetch(dir: &Path, url: &str) -> Result<PathBuf> {
    let path = cache_path(dir, url);
    if path.exists() {
        return Ok(path);
    }
    // GitHub uploads need the viewer's login.
    download(url, &path, github_token().filter(|_| is_github(url)).as_deref())?;
    Ok(path)
}

/// Downloads the image at `url` to `path`, sending `token` if one is given. A download
/// that fails or isn't an image leaves `path` as it was.
pub fn download(url: &str, path: &Path, token: Option<&str>) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let part = path.with_extension("part");
    let mut cmd = Command::new("curl");
    cmd.args(["--silent", "--show-error", "--location", "--fail", "--max-time", "50", "--config", "-", "--output"])
        .arg(&part)
        .arg(url);
    // The token goes on stdin, so it isn't in the process list, and only to GitHub: curl
    // drops it when redirected to the storage host.
    let config = match token {
        Some(t) => format!("header = \"Authorization: Bearer {t}\"\n"),
        None => String::new(),
    };
    let out = process::output(cmd, Some(config.as_bytes()), FETCH_TIMEOUT)?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&part);
        let err = String::from_utf8_lossy(&out.stderr);
        let err = err.trim().trim_start_matches("curl: ");
        // "(22) The requested URL returned error: 404" -> "The requested URL returned error: 404"
        let err = err.split_once(") ").filter(|(code, _)| code.starts_with('(')).map_or(err, |(_, rest)| rest);
        bail!("{err}");
    }
    if dimensions(&part).is_none() {
        let _ = std::fs::remove_file(&part);
        bail!("not an image this app can show");
    }
    std::fs::rename(&part, path)?;
    Ok(())
}

/// Width and height in pixels, read from the file's header.
pub fn dimensions(path: &Path) -> Option<(u32, u32)> {
    image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.into_dimensions().ok()
}

fn is_github(url: &str) -> bool {
    let host = url.split("://").nth(1).and_then(|r| r.split(['/', '?', '#']).next()).unwrap_or_default();
    let host = host.rsplit('@').next().unwrap_or_default().split(':').next().unwrap_or_default();
    host == "github.com" || host.ends_with(".githubusercontent.com")
}

fn github_token() -> Option<String> {
    let out = process::output(
        {
            let mut c = Command::new("gh");
            c.args(["auth", "token"]);
            c
        },
        None,
        Duration::from_secs(15),
    )
    .ok()?;
    let token = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !token.is_empty() && !token.contains(['"', '\n'])).then_some(token)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = "Before:\n\n<img width=\"1331\" alt=\"Shot\" src=\"https://github.com/user-attachments/assets/a1\" />\n\n\
        | A | B |\n|---|---|\n| ![one](https://github.com/user-attachments/assets/b2) | ![two](<https://example.com/c.png> \"t\") |\n\n\
        [![badge](https://img.shields.io/x.svg)](https://ci.example.com) ![local](./x.png) ![again](https://github.com/user-attachments/assets/b2)";

    #[test]
    fn finds_markdown_and_html_images() {
        assert_eq!(
            urls(BODY),
            [
                "https://github.com/user-attachments/assets/a1",
                "https://github.com/user-attachments/assets/b2",
                "https://example.com/c.png",
                "https://img.shields.io/x.svg",
            ]
        );
        assert_eq!(urls("<IMG SRC=https://x.io/a.png>"), ["https://x.io/a.png"]);
        assert_eq!(urls("<img data-src=\"https://x.io/no.png\" src='https://x.io/yes.png'>"), ["https://x.io/yes.png"]);
        assert!(urls("an ![unfinished](https://x.io/a.png").is_empty());
    }

    #[test]
    fn multibyte_text_does_not_panic() {
        // A 4-byte look-ahead that ends inside a character used to panic: an emoji after
        // a CRLF, and the narrow no-break space in macOS screenshot names.
        assert!(urls("ok\n\r\n🤖 Generated with Claude Code").is_empty());
        assert_eq!(urls("Screenshot at 10.48\u{202f}AM <img src=\"https://x.io/a.png\">"), ["https://x.io/a.png"]);
        assert_eq!(with_zoom_links("ab—<IMG src=x>🤖", |_| None), "ab—<IMG src=x>🤖");
    }

    #[test]
    fn wraps_images_in_zoom_links_except_linked_ones() {
        // Sizes not known yet: the images stay as they are, inside a link.
        let out = with_zoom_links(BODY, |_| None);
        assert!(out.contains(
            "<a href=\"assist-image:https://github.com/user-attachments/assets/a1\"><img width=\"1331\" alt=\"Shot\" src=\"https://github.com/user-attachments/assets/a1\" /></a>"
        ));
        assert!(out.contains(
            "[![one](https://github.com/user-attachments/assets/b2)](assist-image:https://github.com/user-attachments/assets/b2)"
        ));
        assert!(out.contains("[![badge](https://img.shields.io/x.svg)](https://ci.example.com)"));
        assert!(out.contains(" ![local](./x.png) "));
        assert_eq!(zoom_target("assist-image:https://a/b"), Some("https://a/b"));
        assert_eq!(zoom_target("https://a/b"), None);

        // Known sizes: drawn no larger than the preview box.
        let out = with_zoom_links(BODY, |url| url.contains("/assets/").then_some((2662, 1610)));
        assert!(out.contains(
            "[<img src=\"https://github.com/user-attachments/assets/a1\" alt=\"Shot\" width=\"640\" height=\"387\">](assist-image:https://github.com/user-attachments/assets/a1)"
        ));
        assert!(out.contains(
            "<img src=\"https://github.com/user-attachments/assets/b2\" alt=\"one\" width=\"640\" height=\"387\">"
        ));
        assert!(out.contains("[![two](<https://example.com/c.png> \"t\")](assist-image:https://example.com/c.png)"));
    }

    #[test]
    fn previews_keep_proportions_and_never_grow() {
        assert_eq!(preview_size((2662, 1610), (None, None)), (640, 387));
        assert_eq!(preview_size((2662, 1610), (Some(1331), Some(805))), (640, 387));
        assert_eq!(preview_size((300, 2000), (None, None)), (60, 400));
        assert_eq!(preview_size((200, 100), (None, None)), (200, 100));
        assert_eq!(preview_size((2000, 1000), (Some(300), None)), (300, 150));
    }

    #[test]
    fn sends_the_token_only_to_github() {
        assert!(is_github("https://github.com/user-attachments/assets/a1"));
        assert!(is_github("https://private-user-images.githubusercontent.com/1/x.png?jwt=y"));
        assert!(!is_github("https://github.com.evil.io/a.png"));
        assert!(!is_github("https://evil.io/github.com/a.png"));
        assert!(!is_github("https://github.com@evil.io/a.png"));
    }
}
