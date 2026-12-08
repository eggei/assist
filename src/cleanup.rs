//! Deletes everything assist keeps for a PR once it is merged, so data doesn't pile up.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::config::home;
use crate::model::PrRecord;
use crate::source::git;
use crate::store;

/// Removes, for one PR:
/// - its worktrees (and git's bookkeeping for them),
/// - the fetched `refs/assist/pr-N` ref,
/// - cached diffs,
/// - the Claude Code sessions that ran in the worktree (review + Q&A),
/// - the PR record itself.
///
/// Best effort: returns what couldn't be removed instead of stopping.
pub fn purge(rec: &PrRecord) -> Vec<String> {
    let mut problems = Vec::new();
    let key = rec.info.key();
    let repo = &rec.info.repo_path;

    // Every worktree of the PR (one per reviewed commit, or the legacy single one),
    // with the Claude sessions that ran in it.
    let worktrees: Vec<PathBuf> = std::fs::read_dir(store::worktrees_dir())
        .map(|entries| {
            entries
                .flatten()
                .filter(|e| worktree_key(&e.file_name().to_string_lossy()) == key)
                .map(|e| e.path())
                .collect()
        })
        .unwrap_or_default();
    for wt in &worktrees {
        let session_dirs = session_dirs_for(wt);
        let d = wt.to_string_lossy().into_owned();
        if git(repo, &["worktree", "remove", "--force", &d]).is_err()
            && let Err(e) = std::fs::remove_dir_all(wt)
        {
            problems.push(format!("worktree {}: {e}", wt.display()));
            continue;
        }
        remove_sessions(&session_dirs);
    }
    let _ = git(repo, &["worktree", "prune"]);

    if let Some(n) = rec.info.number {
        let r = format!("refs/assist/pr-{n}");
        if git(repo, &["rev-parse", "--verify", "--quiet", &r]).is_ok()
            && let Err(e) = git(repo, &["update-ref", "-d", &r])
        {
            problems.push(format!("{r}: {e}"));
        }
    }

    let prefix = format!("{key}__");
    if let Ok(entries) = std::fs::read_dir(home().join("diffs")) {
        for e in entries.flatten() {
            if e.file_name().to_string_lossy().starts_with(&prefix) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }

    let record = home().join("prs").join(format!("{key}.json"));
    if record.exists()
        && let Err(e) = std::fs::remove_file(&record)
    {
        problems.push(format!("record {}: {e}", record.display()));
    }
    problems
}

/// Leaves files younger than this alone, so the sweep never races a review or
/// a diff load that started after it took its snapshot.
const ORPHAN_MIN_AGE: Duration = Duration::from_secs(3600);

fn old_enough(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age >= ORPHAN_MIN_AGE)
}

/// Deletes local data that no kept record owns: worktrees (and their Claude sessions),
/// cached diffs, and `refs/assist/pr-N` refs. This catches PRs that were dropped
/// without a purge, such as records from older versions or failed cleanups.
/// A record on disk owns its data, even when its repo is no longer watched.
pub fn sweep_orphans(repos: &[PathBuf]) -> Vec<String> {
    let records = store::load_all();
    let kept: HashSet<String> = records.iter().map(|r| r.info.key()).collect();
    let kept_numbers: Vec<(PathBuf, u64)> =
        records.iter().filter_map(|r| r.info.number.map(|n| (r.info.repo_path.clone(), n))).collect();
    let mut removed = Vec::new();

    if let Ok(entries) = std::fs::read_dir(store::worktrees_dir()) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let path = e.path();
            let owner = records.iter().find(|r| r.info.key() == worktree_key(&name));
            if owner.is_some_and(|r| still_needed(r, &name)) || !old_enough(&path) {
                continue;
            }
            let session_dirs = session_dirs_for(&path);
            if std::fs::remove_dir_all(&path).is_ok() {
                remove_sessions(&session_dirs);
                removed.push(format!("worktree {name}"));
            }
        }
    }
    for repo in repos {
        let _ = git(repo, &["worktree", "prune"]);
    }

    if let Ok(entries) = std::fs::read_dir(home().join("diffs")) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some((key, _)) = name.rsplit_once("__") else { continue };
            if !kept.contains(key) && old_enough(&e.path()) && std::fs::remove_file(e.path()).is_ok() {
                removed.push(format!("diff {name}"));
            }
        }
    }

    for repo in repos {
        let Ok(refs) = git(repo, &["for-each-ref", "--format=%(refname)", "refs/assist/"]) else { continue };
        for r in refs.lines() {
            let n = r.strip_prefix("refs/assist/pr-").and_then(|n| n.parse::<u64>().ok());
            let owned = n.is_some_and(|n| kept_numbers.iter().any(|(p, k)| p == repo && *k == n));
            if !owned && git(repo, &["update-ref", "-d", r]).is_ok() {
                removed.push(r.to_string());
            }
        }
    }
    removed
}

/// The PR key a worktree folder belongs to: `<key>@<sha12>`, babysit's `<key>@babysit`, or
/// just `<key>` (legacy). Branch names may contain `@`, so only a trailing commit id or
/// `babysit` counts.
fn worktree_key(name: &str) -> &str {
    match name.rsplit_once('@') {
        Some((key, sha)) if sha.len() == 12 && sha.chars().all(|c| c.is_ascii_hexdigit()) => key,
        Some((key, "babysit")) => key,
        _ => name,
    }
}

/// Whether a PR still needs one of its worktrees: the one its review sessions run in,
/// the one the latest Review Assist session ran in (a walkthrough of new commits resumes
/// it), or the one for the current head (a review of it may be running or about to start).
/// Babysit's stays while the PR shows babysit, running or stopped (Continue in Claude Code
/// picks up there). Worktrees of older heads go, with their sessions.
fn still_needed(rec: &PrRecord, name: &str) -> bool {
    let dir = store::worktrees_dir().join(name);
    let head = store::worktree_dir(&rec.info.key(), &rec.info.head_sha);
    let pending = rec.pending_review.as_ref().map(|p| store::worktree_dir(&rec.info.key(), &p.head_sha));
    let assist = rec.assist_sessions().into_iter().next().and_then(|(_, wt)| wt);
    store::session_dir(rec).as_ref() == Some(&dir)
        || dir == head
        || pending.as_ref() == Some(&dir)
        || assist.as_ref() == Some(&dir)
        || (rec.babysit.is_some() && dir == store::babysit_dir(&rec.info.key()))
}

/// Claude names a session's folder after its working directory (as given, and resolved).
fn session_dirs_for(wt: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![claude_project_dir(wt)];
    if let Ok(real) = wt.canonicalize() {
        dirs.push(claude_project_dir(&real));
    }
    dirs
}

fn remove_sessions(dirs: &[PathBuf]) {
    for dir in dirs {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if let Some(id) = name.strip_suffix(".jsonl") {
                    let _ = std::fs::remove_dir_all(claude_home().join("session-env").join(id));
                }
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

fn claude_home() -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| dirs::home_dir().unwrap_or_default().join(".claude"))
}

/// `~/.claude/projects/<cwd with every non-alphanumeric character turned into '-'>`.
pub fn claude_project_dir(cwd: &Path) -> PathBuf {
    let slug: String = cwd.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    claude_home().join("projects").join(slug)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worktree_names_map_to_their_pr() {
        assert_eq!(worktree_key("o_r__pr-12@0123456789ab"), "o_r__pr-12");
        assert_eq!(worktree_key("o_r__pr-12"), "o_r__pr-12");
        assert_eq!(worktree_key("o_r__me@work"), "o_r__me@work");
        assert_eq!(worktree_key("o_r__me@work@0123456789ab"), "o_r__me@work");
        assert_eq!(worktree_key("o_r__pr-12@babysit"), "o_r__pr-12");
    }
}
