use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use anyhow::{Result, bail};

use crate::config::home;
use crate::model::PrRecord;

/// Bump when a record changes meaning in a way an older build would get wrong.
pub const FORMAT: u32 = 1;

fn dir() -> PathBuf {
    home().join("prs")
}

pub fn load_all() -> Vec<PrRecord> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir()) else { return out };
    for e in entries.flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "json") {
            match std::fs::read_to_string(&p).map(|t| serde_json::from_str::<PrRecord>(&t)) {
                Ok(Ok(mut r)) => {
                    if r.format > FORMAT {
                        log::warn!("{} was written by a newer assist; showing it read-only", p.display());
                        r.read_only = true;
                    } else {
                        r.format = FORMAT;
                    }
                    out.push(r)
                }
                Ok(Err(err)) => log::warn!("skipping {}: {err}", p.display()),
                Err(err) => log::warn!("skipping {}: {err}", p.display()),
            }
        }
    }
    out
}

/// Numbers each copy of a record taken for writing, so a write never puts back an older copy.
static TAKEN: AtomicU64 = AtomicU64::new(1);

/// Record key -> the number of the copy last written. Held while writing, so writes of
/// records don't overlap.
static WRITTEN: LazyLock<Mutex<HashMap<String, u64>>> = LazyLock::new(Mutex::default);

/// Writes the record, unless it isn't kept (see `PrRecord::kept`).
pub fn save(rec: &PrRecord) -> Result<()> {
    write_copy(rec, TAKEN.fetch_add(1, Ordering::Relaxed)).map(|_| ())
}

/// A copy of a record to write off the main thread with [`Snapshot::write`].
pub struct Snapshot {
    rec: PrRecord,
    n: u64,
}

/// A copy of the record to write later, or None when it isn't written (see [`save`]).
pub fn snapshot(rec: &PrRecord) -> Option<Snapshot> {
    (rec.kept && !rec.read_only).then(|| Snapshot { rec: rec.clone(), n: TAKEN.fetch_add(1, Ordering::Relaxed) })
}

impl Snapshot {
    /// Writes the copy, unless a newer one of the record (or a [`save`] after the copy was
    /// taken) is already on disk. True if it wrote.
    pub fn write(self) -> Result<bool> {
        write_copy(&self.rec, self.n)
    }
}

fn write_copy(rec: &PrRecord, n: u64) -> Result<bool> {
    if !rec.kept || rec.read_only {
        return Ok(false);
    }
    let key = rec.info.key();
    let mut written = WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
    if written.get(&key).is_some_and(|&last| last > n) {
        return Ok(false);
    }
    std::fs::create_dir_all(dir())?;
    let path = dir().join(format!("{key}.json"));
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(rec)?)?;
    std::fs::rename(tmp, path)?;
    written.insert(key, n);
    Ok(true)
}

pub fn worktrees_dir() -> PathBuf {
    home().join("worktrees")
}

/// The checkout of one commit of a PR: `worktrees/<key>@<sha12>`. Each reviewed commit gets
/// its own, so a review of a new push never moves the files under a running session.
pub fn worktree_dir(key: &str, sha: &str) -> PathBuf {
    worktrees_dir().join(format!("{key}@{}", &sha[..sha.len().min(12)]))
}

/// Babysit's own checkout of a PR: `worktrees/<key>@babysit`. Unlike the review's, it moves
/// to the PR's latest commit before each fix attempt (see `source::babysit_worktree`).
pub fn babysit_dir(key: &str) -> PathBuf {
    worktrees_dir().join(format!("{key}@babysit"))
}

/// Where versions before per-commit worktrees kept a PR's only worktree.
pub fn legacy_worktree_dir(key: &str) -> PathBuf {
    worktrees_dir().join(key)
}

/// The folder the review's Claude sessions ran in, if known. Claude Code finds a session
/// by its folder, so follow-up questions and `claude --resume` have to run there.
pub fn session_dir(rec: &PrRecord) -> Option<PathBuf> {
    let review = rec.review.as_ref()?;
    Some(review.worktree.clone().unwrap_or_else(|| legacy_worktree_dir(&rec.info.key())))
}

pub fn diffs_dir() -> PathBuf {
    home().join("diffs")
}

pub fn diff_cache(key: &str, sha: &str) -> PathBuf {
    diffs_dir().join(format!("{key}__{}.diff", &sha[..sha.len().min(12)]))
}

/// A cached diff of an earlier head of the PR, the newest one: `(its sha's first 12
/// characters, the file)`. Shown while the diff of the PR's head is made.
pub fn earlier_diff(key: &str) -> Option<(String, PathBuf)> {
    let prefix = format!("{key}__");
    let entries = std::fs::read_dir(diffs_dir()).ok()?;
    entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let sha = name.strip_prefix(&prefix)?.strip_suffix(".diff")?.to_string();
            // Not a walkthrough's `<since>..<head>`.
            if sha.is_empty() || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
            let modified = e.metadata().and_then(|m| m.modified()).ok()?;
            Some((modified, sha, e.path()))
        })
        .max_by_key(|(modified, _, _)| *modified)
        .map(|(_, sha, path)| (sha, path))
}

/// The PR's comments as GitHub last gave them (see `source::cached_conversation`). Next to
/// the diffs, so a merged PR's go with them.
pub fn conversation_cache(key: &str) -> PathBuf {
    diffs_dir().join(format!("{key}__comments.json"))
}

/// The changes between two heads of a PR that a walkthrough of new commits reads.
pub fn delta_cache(key: &str, since: &str, head: &str) -> PathBuf {
    diffs_dir().join(format!("{key}__{}..{}.diff", &since[..since.len().min(12)], &head[..head.len().min(12)]))
}

/// Keeps Time Machine from backing up the checkouts and cached diffs: git makes them again
/// when needed, and each reviewed commit adds a full checkout. The exclusion sticks to the
/// folder, so it covers what goes in later. Records and chats are still backed up.
pub fn exclude_caches_from_backups() {
    if !cfg!(target_os = "macos") {
        return;
    }
    for dir in [worktrees_dir(), diffs_dir()] {
        if let Err(e) = exclude_from_backups(&dir) {
            log::warn!("couldn't exclude {} from Time Machine: {e:#}", dir.display());
        }
    }
}

fn exclude_from_backups(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut cmd = Command::new("tmutil");
    cmd.arg("addexclusion").arg(dir);
    let out = crate::process::output(cmd, None, Duration::from_secs(20))?;
    if !out.status.success() {
        bail!("tmutil: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> serde_json::Value {
        let info = json!({
            "source": "Gh", "repo_path": "/r", "repo_name": "o/r", "number": 1, "branch": "b",
            "base": "main", "head_sha": "abc", "title": "t", "body": "", "author": "a",
            "url": null, "is_draft": false
        });
        json!({"info": info, "first_seen": "2026-11-30T00:00:00Z", "review": null, "session_id": null})
    }

    #[test]
    fn keeps_fields_it_does_not_know() {
        let mut v = sample();
        v["from_the_future"] = json!({"x": 1});
        let rec: PrRecord = serde_json::from_value(v).unwrap();
        let back = serde_json::to_value(&rec).unwrap();
        assert_eq!(back["from_the_future"], json!({"x": 1}));
    }

    /// A copy written off the main thread never replaces what a later save wrote.
    #[test]
    fn an_older_copy_never_overwrites_a_newer_save() {
        let home = std::env::temp_dir().join(format!("assist-composer-test-{}", std::process::id()));
        // SAFETY: every test that sets ASSIST_HOME sets it to this same folder.
        unsafe { std::env::set_var("ASSIST_HOME", &home) };
        let mut rec: PrRecord = serde_json::from_value(sample()).unwrap();
        rec.info.number = Some(7_101);
        rec.kept = true;
        rec.unsent.chat = "typed".into();
        let older = snapshot(&rec).expect("a kept record is copied");
        rec.unsent.chat = "typed, then sent".into();
        save(&rec).unwrap();
        assert!(!older.write().unwrap(), "the older copy is dropped");
        let on_disk = |key: &str| -> PrRecord {
            serde_json::from_str(&std::fs::read_to_string(dir().join(format!("{key}.json"))).unwrap()).unwrap()
        };
        assert_eq!(on_disk(&rec.info.key()).unsent.chat, "typed, then sent");

        rec.unsent.chat = "later".into();
        assert!(snapshot(&rec).unwrap().write().unwrap(), "a newer copy is written");
        assert_eq!(on_disk(&rec.info.key()).unsent.chat, "later");

        rec.kept = false;
        assert!(snapshot(&rec).is_none(), "a record that isn't kept isn't copied");
    }

    #[test]
    fn finds_the_newest_cached_diff_of_an_earlier_head() {
        let home = std::env::temp_dir().join(format!("assist-composer-test-{}", std::process::id()));
        // SAFETY: every test that sets ASSIST_HOME sets it to this same folder.
        unsafe { std::env::set_var("ASSIST_HOME", &home) };
        let key = "o_r__pr-store-earlier";
        assert_eq!(earlier_diff(key), None);
        std::fs::create_dir_all(diffs_dir()).unwrap();
        let (old, new) = ("1".repeat(40), "2".repeat(40));
        std::fs::write(diff_cache(key, &old), "old").unwrap();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(diff_cache(key, &new), "new").unwrap();
        // Neither a walkthrough's diff of new commits nor the cached comments.
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(delta_cache(key, &old, &new), "delta").unwrap();
        std::fs::write(conversation_cache(key), "{}").unwrap();
        std::fs::write(diff_cache("o_r__pr-store-earlier-not", &new), "another PR").unwrap();
        assert_eq!(earlier_diff(key), Some(("2".repeat(12), diff_cache(key, &new))));
    }

    #[test]
    fn old_records_load_with_format_zero() {
        let rec: PrRecord = serde_json::from_value(sample()).unwrap();
        assert_eq!(rec.format, 0);
        assert!(!rec.read_only);
    }
}
