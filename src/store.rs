use std::path::PathBuf;

use anyhow::Result;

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

/// Writes the record, unless it isn't kept (see `PrRecord::kept`).
pub fn save(rec: &PrRecord) -> Result<()> {
    if !rec.kept || rec.read_only {
        return Ok(());
    }
    std::fs::create_dir_all(dir())?;
    let path = dir().join(format!("{}.json", rec.info.key()));
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(rec)?)?;
    std::fs::rename(tmp, path)?;
    Ok(())
}

pub fn worktrees_dir() -> PathBuf {
    home().join("worktrees")
}

/// The checkout of one commit of a PR: `worktrees/<key>@<sha12>`. Each reviewed commit gets
/// its own, so a review of a new push never moves the files under a running session.
pub fn worktree_dir(key: &str, sha: &str) -> PathBuf {
    worktrees_dir().join(format!("{key}@{}", &sha[..sha.len().min(12)]))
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

pub fn diff_cache(key: &str, sha: &str) -> PathBuf {
    home().join("diffs").join(format!("{key}__{}.diff", &sha[..sha.len().min(12)]))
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

    #[test]
    fn old_records_load_with_format_zero() {
        let rec: PrRecord = serde_json::from_value(sample()).unwrap();
        assert_eq!(rec.format, 0);
        assert!(!rec.read_only);
    }
}
