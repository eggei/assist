//! People's GitHub avatars, shown by the PR list's rows, the PR header and the comments.
//! The URLs come with what assist already asks GitHub; no request is made to find one. Each
//! person's picture is downloaded once into the image cache and kept by login, whatever
//! URL it came from, so the same person in many PRs costs one download.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::{Result, bail};

use crate::images;

/// The size asked for, in pixels: about twice the largest drawn, for Retina screens.
pub const SIZE: u32 = 64;

/// The only host avatars are downloaded from.
const HOST: &str = "https://avatars.githubusercontent.com/";

/// A picture older than this is downloaded again once its URL is known, so a changed
/// avatar shows up.
const FRESH: Duration = Duration::from_secs(7 * 24 * 3600);

/// The avatar URL GitHub gave (GraphQL's `avatarUrl`, REST's `avatar_url`), asking for
/// [`SIZE`] pixels. None unless it's on avatars.githubusercontent.com.
pub fn url(raw: &str) -> Option<String> {
    let rest = raw.trim().strip_prefix(HOST)?;
    let rest = rest.split('#').next()?;
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let plain =
        |s: &str, extra: &str| s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c) || extra.contains(c));
    if path.is_empty() || !plain(path, "/") || !plain(query, "=&") {
        return None;
    }
    let size = format!("s={SIZE}");
    let rest = query.split('&').filter(|kv| !kv.is_empty() && !kv.starts_with("s=") && !kv.starts_with("size="));
    let params: Vec<&str> = std::iter::once(size.as_str()).chain(rest).collect();
    Some(format!("{HOST}{path}?{}", params.join("&")))
}

/// Who a picture is kept for. GitHub logins ignore case.
pub fn key(login: &str) -> String {
    login.trim().to_lowercase()
}

/// Where a person's picture is kept: one file per login, in the image cache.
pub fn cache_path(dir: &Path, login: &str) -> PathBuf {
    images::cache_path(dir, &format!("avatar:{}", key(login)))
}

/// A person's cached picture, and whether it's recent enough to keep without asking again.
pub fn cached(dir: &Path, login: &str) -> Option<(PathBuf, bool)> {
    let path = cache_path(dir, login);
    let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok()?;
    let fresh = SystemTime::now().duration_since(modified).unwrap_or_default() < FRESH;
    Some((path, fresh))
}

/// Downloads a person's picture from `url` into the cache. If that fails, a picture
/// already there is kept: offline, last week's picture beats none.
pub fn fetch(dir: &Path, login: &str, url: &str) -> Result<PathBuf> {
    let path = cache_path(dir, login);
    let Some(url) = self::url(url) else { bail!("not a GitHub avatar: {url}") };
    match images::download(&url, &path, None) {
        Err(_) if path.exists() => Ok(path),
        res => res.map(|()| path),
    }
}

/// The letter a person is shown by until their picture loads: the first letter or digit
/// of their login (or, for a branch, their git name), upper case. "?" without one.
pub fn initial(name: &str) -> String {
    name.chars().find(|c| c.is_alphanumeric()).map_or_else(|| "?".to_string(), |c| c.to_uppercase().collect())
}

/// The hue (0 to 1) of the circle behind a person's initial: always the same for the same
/// person, and different between most people. The view keeps it faint.
pub fn hue(name: &str) -> f32 {
    (images::hash(&key(name)) % 360) as f32 / 360.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_githubs_avatar_host_for_a_small_picture() {
        // GraphQL's `avatarUrl(size: 64)` is kept as it is.
        assert_eq!(
            url("https://avatars.githubusercontent.com/u/52514315?s=64&u=f47da38b743b24c003119aa0c5f81c115615441b&v=4")
                .as_deref(),
            Some(
                "https://avatars.githubusercontent.com/u/52514315?s=64&u=f47da38b743b24c003119aa0c5f81c115615441b&v=4"
            )
        );
        // REST's `avatar_url` is full size: it's asked for small.
        assert_eq!(
            url("https://avatars.githubusercontent.com/u/9?v=4").as_deref(),
            Some("https://avatars.githubusercontent.com/u/9?s=64&v=4")
        );
        assert_eq!(
            url("https://avatars.githubusercontent.com/in/29110?size=460&v=4").as_deref(),
            Some("https://avatars.githubusercontent.com/in/29110?s=64&v=4")
        );
        assert_eq!(
            url("https://avatars.githubusercontent.com/u/9").as_deref(),
            Some("https://avatars.githubusercontent.com/u/9?s=64")
        );
        // Anywhere else, nothing is downloaded.
        for other in [
            "",
            "http://avatars.githubusercontent.com/u/9?v=4",
            "https://avatars.githubusercontent.com.evil.io/u/9",
            "https://avatars.githubusercontent.com@evil.io/u/9",
            "https://evil.io/https://avatars.githubusercontent.com/u/9",
            "https://avatars.githubusercontent.com/",
            "https://avatars.githubusercontent.com/u/9?v=4 --output /tmp/x",
        ] {
            assert_eq!(url(other), None, "{other}");
        }
    }

    #[test]
    fn keeps_one_picture_per_person() {
        let dir = Path::new("/cache");
        assert_eq!(cache_path(dir, "Ann"), cache_path(dir, "ann"));
        assert_eq!(cache_path(dir, " ann "), cache_path(dir, "ann"));
        assert_ne!(cache_path(dir, "ann"), cache_path(dir, "bob"));
        assert!(cache_path(dir, "ann").starts_with(dir));
        // Never the same file as an image of a comment.
        assert_ne!(cache_path(dir, "ann"), images::cache_path(dir, "ann"));
    }

    #[test]
    fn a_cached_picture_is_found_by_login_and_nothing_is_fetched_from_another_host() {
        let dir = std::env::temp_dir().join(format!("assist-avatars-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(cached(&dir, "ann").is_none(), "nothing cached: the initial shows");
        assert!(fetch(&dir, "ann", "https://evil.io/a.png").is_err(), "never another host");
        assert!(!dir.exists(), "nothing was written");
        std::fs::create_dir_all(&dir).unwrap();
        image::RgbaImage::from_pixel(4, 4, image::Rgba([1, 2, 3, 255]))
            .save_with_format(cache_path(&dir, "ann"), image::ImageFormat::Png)
            .unwrap();
        assert_eq!(cached(&dir, "Ann"), Some((cache_path(&dir, "ann"), true)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shows_an_initial_on_a_faint_circle_until_the_picture_loads() {
        assert_eq!(initial("eggei"), "E");
        assert_eq!(initial("Ege Ercan"), "E");
        assert_eq!(initial("-bot"), "B");
        assert_eq!(initial("9lives"), "9");
        assert_eq!(initial("élan"), "É");
        assert_eq!(initial(""), "?");
        assert_eq!(initial("--"), "?");
        assert_eq!(hue("Ann"), hue("ann"), "the same person, the same circle");
        assert!((0.0..1.0).contains(&hue("ann")));
        let hues: std::collections::HashSet<u32> =
            ["ann", "bob", "carol", "dave", "erin"].iter().map(|n| (hue(n) * 360.) as u32).collect();
        assert!(hues.len() >= 4, "people mostly get different circles: {hues:?}");
    }
}
