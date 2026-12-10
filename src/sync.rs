//! Folds a poll's PR list into the records assist holds. Pure: the caller saves, queues and
//! forgets what the result says, so the rules here can be tested without a window.

use std::collections::HashSet;
use std::path::Path;

use indexmap::IndexMap;

use crate::babysit::Step;
use crate::model::{PrInfo, PrRecord, ReviewStatus, SourceKind};
use crate::source::status::{PrState, PrStatus};

/// PR key -> record, in the order the sidebar shows them.
pub type Prs = IndexMap<String, PrRecord>;

pub struct Poll<'a> {
    pub repo: &'a Path,
    /// Whether the list came from gh or git.
    pub kind: SourceKind,
    /// This is the repo's first listing of a wider scope (Mine, Other) this run, so PRs
    /// already open aren't "new".
    pub first_full: bool,
    /// Review PRs automatically when they start asking for your review.
    pub auto_review: bool,
}

#[derive(Debug, Default, PartialEq)]
pub struct Merged {
    /// Keys in the list (so they aren't gone).
    pub listed: Vec<String>,
    /// Records that changed and should be saved.
    pub save: Vec<String>,
    /// PRs to review now. Their status is already `Queued`.
    pub queue: Vec<String>,
    /// Reviewed PRs whose new commits to walk through now (see `PrRecord::rounds`). Their
    /// status is already `Queued`.
    pub rounds: Vec<String>,
    /// PRs that were only ever listed and left the list: drop them from memory.
    pub forget: Vec<String>,
    /// Kept PRs missing from the list. They may have been merged or closed.
    pub missing: Vec<String>,
}

/// Only PRs that ask for your review are reviewed automatically: when they first show up
/// asking, or when an existing PR starts asking. The same goes for walking through the new
/// commits of a PR that has a review: when its head moves while it asks for you, or when it
/// asks again after new commits. `list` holds what the poll covered; PRs
/// outside it are left alone except that (for the same source) they no longer ask for your review.
pub fn merge(prs: &mut Prs, poll: &Poll, list: Vec<PrInfo>) -> Merged {
    let mut out = Merged::default();
    let live: HashSet<String> = list.iter().map(|i| i.key()).collect();
    for info in list {
        let key = info.key();
        out.listed.push(key.clone());
        if let Some(rec) = prs.get_mut(&key) {
            let newly_requested = info.review_requested && !rec.info.review_requested;
            let moved = rec.info.head_sha != info.head_sha;
            let mut changed = rec.info.head_sha != info.head_sha
                || rec.info.title != info.title
                || rec.info.review_requested != info.review_requested
                || rec.info.review_decision != info.review_decision
                || rec.info.own != info.own
                || rec.closed;
            // `gh pr list` doesn't say what the author looks like; the status check did.
            let avatar = info
                .author_avatar
                .clone()
                .or_else(|| rec.info.author_avatar.take().filter(|_| rec.info.author == info.author));
            rec.info = info;
            rec.info.author_avatar = avatar;
            rec.closed = false;
            if newly_requested {
                rec.unseen = true;
                rec.kept = true;
            }
            // Your own PR is kept, so what you last saw of it survives a restart.
            if rec.info.own.is_some() && (!rec.kept || rec.seen.is_none()) {
                rec.kept = true;
                if rec.seen.is_none() {
                    rec.mark_seen();
                }
                changed = true;
            }
            // So is a PR you reviewed, until it's merged. What's new on it counts from your
            // own latest word, so it isn't marked seen here.
            if rec.info.reviewed.is_some() && !rec.kept {
                rec.kept = true;
                changed = true;
            }
            if poll.auto_review && newly_requested && rec.review.is_none() && rec.status == ReviewStatus::NotReviewed {
                rec.status = ReviewStatus::Queued;
                out.queue.push(key.clone());
            }
            if poll.auto_review
                && rec.info.review_requested
                && (moved || newly_requested)
                && rec.review.is_some()
                && rec.status == ReviewStatus::Reviewed
                && rec.is_stale()
            {
                rec.status = ReviewStatus::Queued;
                out.rounds.push(key.clone());
            }
            if changed {
                out.save.push(key);
            }
        } else {
            let mut rec = PrRecord::new(info);
            rec.kept = rec.info.review_requested || rec.info.own.is_some() || rec.info.reviewed.is_some();
            // What's there when assist first sees your PR isn't news. On a PR you reviewed,
            // comments after your own latest one are.
            if rec.info.own.is_some() {
                rec.mark_seen();
            }
            if poll.first_full && !rec.info.review_requested {
                rec.unseen = false;
            }
            if poll.auto_review && rec.info.review_requested {
                rec.status = ReviewStatus::Queued;
                out.queue.push(key.clone());
            }
            prs.insert(key.clone(), rec);
            out.save.push(key);
        }
    }

    for (key, rec) in prs.iter_mut() {
        if rec.info.repo_path != poll.repo || live.contains(key) {
            continue;
        }
        if !rec.kept {
            out.forget.push(key.clone());
            continue;
        }
        if rec.info.source == poll.kind && rec.info.review_requested {
            rec.info.review_requested = false;
            out.save.push(key.clone());
        }
        out.missing.push(key.clone());
    }
    out
}

/// What a status check changed on one PR.
#[derive(Debug, Default, PartialEq)]
pub struct Applied {
    /// Something changed: save the record and redraw.
    pub changed: bool,
    /// It started asking for your review and is now `Queued` for one.
    pub queued: bool,
    /// It has a review and new commits to walk through (see `PrRecord::rounds`), and is now
    /// `Queued` for that.
    pub round: bool,
    /// It's merged or closed: check it the way a PR that left the list is checked.
    pub gone: bool,
    /// Babysit wants a fix attempt started (see [`crate::babysit::Step::Fix`]).
    pub babysit_fix: bool,
    /// Babysit just stopped: stop an attempt that runs.
    pub babysit_end: bool,
}

/// Folds a status check's answer into the PR's record, by the same rules as [`merge`]: a PR
/// that starts asking for your review is kept, marked new and (with `auto_review`) queued;
/// one you reviewed is kept.
pub fn apply_status(rec: &mut PrRecord, st: &PrStatus, auto_review: bool) -> Applied {
    let ci = st.own.as_ref().map_or(rec.info.own.as_ref().and_then(|o| o.ci), |o| o.ci);
    let step = rec.babysit.as_mut().map(|b| b.on_status(st.state, &st.head_sha, ci, chrono::Utc::now()));
    let (babysit_fix, babysit_end) = (step == Some(Step::Fix), step == Some(Step::End));
    if st.state != PrState::Open {
        return Applied { gone: true, changed: babysit_end, babysit_fix, babysit_end, ..Default::default() };
    }
    let before = rec.info.clone();
    let newly_requested = st.review_requested && !rec.info.review_requested;
    let moved = rec.info.head_sha != st.head_sha;
    let info = &mut rec.info;
    info.title.clone_from(&st.title);
    if let Some(body) = &st.body {
        info.body.clone_from(body);
    }
    if st.author_avatar.is_some() {
        info.author_avatar.clone_from(&st.author_avatar);
    }
    info.head_sha.clone_from(&st.head_sha);
    info.is_draft = st.is_draft;
    info.review_decision.clone_from(&st.review_decision);
    info.my_review = st.my_review;
    info.review_requested = st.review_requested;
    if info.own.is_some() {
        if let Some(own) = &st.own {
            info.own = Some(own.clone());
        }
    } else {
        info.reviewed.clone_from(&st.reviewed);
    }
    let mut out = Applied {
        changed: rec.info != before || step.is_some_and(|s| s != Step::Nothing),
        babysit_fix,
        babysit_end,
        ..Default::default()
    };
    if newly_requested {
        rec.unseen = true;
        rec.kept = true;
        if auto_review && rec.review.is_none() && rec.status == ReviewStatus::NotReviewed {
            rec.status = ReviewStatus::Queued;
            out.queued = true;
        }
    }
    if auto_review
        && rec.info.review_requested
        && (moved || newly_requested)
        && rec.review.is_some()
        && rec.status == ReviewStatus::Reviewed
        && rec.is_stale()
    {
        rec.status = ReviewStatus::Queued;
        out.round = true;
    }
    if rec.info.reviewed.is_some() && !rec.kept {
        rec.kept = true;
        out.changed = true;
    }
    out
}

/// Sidebar order: by repo, newest PR first.
pub fn sort(prs: &mut Prs) {
    prs.sort_by(|_, a, _, b| {
        a.info
            .repo_name
            .cmp(&b.info.repo_name)
            .then(b.info.number.unwrap_or(0).cmp(&a.info.number.unwrap_or(0)))
            .then(b.first_seen.cmp(&a.first_seen))
    });
}

/// Splits the list into groups: each stack is one group, top to bottom (the PR furthest from
/// the base branch first, the one on the base branch last), placed where its first PR is;
/// every other PR is a group of its own. The list's order is kept otherwise. PRs whose place
/// in their stack isn't known go to the top of it, in list order.
pub fn stack_groups(rows: Vec<PrRecord>) -> Vec<Vec<PrRecord>> {
    let mut taken = vec![false; rows.len()];
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for i in 0..rows.len() {
        if taken[i] {
            continue;
        }
        let mut group: Vec<usize> = if rows[i].info.stack.is_some() {
            (i..rows.len()).filter(|&j| !taken[j] && same_stack(&rows[i], &rows[j])).collect()
        } else {
            vec![i]
        };
        // The sort is stable, so PRs at the same place keep list order.
        group.sort_by_key(|&j| top_first(rows[j].info.stack.as_ref().map_or(0, |s| s.position)));
        for &j in &group {
            taken[j] = true;
        }
        groups.push(group);
    }
    let mut rows: Vec<Option<PrRecord>> = rows.into_iter().map(Some).collect();
    groups.into_iter().map(|g| g.into_iter().filter_map(|j| rows[j].take()).collect()).collect()
}

/// Both PRs are in one stack of one repo.
fn same_stack(a: &PrRecord, b: &PrRecord) -> bool {
    a.info.repo_path == b.info.repo_path && matches!((&a.info.stack, &b.info.stack), (Some(x), Some(y)) if x.id == y.id)
}

/// Sorts places in a stack highest first. A place that isn't known (0) counts as above
/// every known one.
fn top_first(position: usize) -> std::cmp::Reverse<usize> {
    std::cmp::Reverse(match position {
        0 => usize::MAX,
        n => n,
    })
}

/// One PR of a stack, as the Overview's stack navigator lists it.
#[derive(Debug)]
pub struct StackEntry<'a> {
    /// `#12`, or the branch.
    pub label: String,
    /// Empty when nobody said.
    pub title: String,
    /// The PR as assist keeps it; None for one it doesn't keep.
    pub rec: Option<&'a PrRecord>,
    /// The PR you're looking at.
    pub here: bool,
    /// The GitHub page of a PR assist doesn't keep, when that's known.
    pub url: Option<String>,
}

/// The stack a PR is in, for the Overview.
#[derive(Debug)]
pub struct StackNav<'a> {
    /// Top first, the PR on the base branch last, in the PR list's order.
    pub entries: Vec<StackEntry<'a>>,
    /// The branch the bottom PR merges into, when known.
    pub base: Option<String>,
    /// What the whole stack does and its short name, from the newest review of a PR in it
    /// that says. None before any of them was reviewed with it.
    pub story: Option<StackStory>,
}

/// What a stack does, as Review Assist put it when it reviewed one of its PRs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackStory {
    /// Two or three words, e.g. "Chirp narration". May be empty.
    pub name: String,
    /// One sentence.
    pub goal: String,
}

/// The newest stack story among `recs`' reviews, or None when none has one.
pub fn stack_story<'a>(recs: impl IntoIterator<Item = &'a PrRecord>) -> Option<StackStory> {
    recs.into_iter()
        .filter_map(|r| r.review.as_ref())
        .filter(|r| !r.stack_goal.trim().is_empty())
        .max_by_key(|r| r.created_at)
        .map(|r| StackStory { name: r.stack_name.trim().to_string(), goal: r.stack_goal.trim().to_string() })
}

/// The whole stack `current` is in: the PRs of it that assist keeps (`kept`, in list order,
/// `current` among them), then the stack's other open PRs, ordered like the PR list orders a
/// stack. None when `current` isn't stacked or nothing else of its stack is known.
pub fn stack_nav<'a>(current: &'a PrRecord, kept: impl IntoIterator<Item = &'a PrRecord>) -> Option<StackNav<'a>> {
    let stack = current.info.stack.as_ref()?;
    let here = current.info.key();
    let mut recs: Vec<&PrRecord> =
        kept.into_iter().filter(|r| same_stack(current, r) && (!r.closed || r.info.key() == here)).collect();
    if !recs.iter().any(|r| r.info.key() == here) {
        recs.insert(0, current);
    }
    let place = |r: &PrRecord| r.info.stack.as_ref().map_or(0, |s| s.position);
    let mut entries: Vec<(usize, StackEntry)> = recs
        .iter()
        .map(|r| {
            let entry = StackEntry {
                label: r.info.label(),
                title: r.info.title.clone(),
                rec: Some(*r),
                here: r.info.key() == here,
                url: None,
            };
            (place(r), entry)
        })
        .collect();
    for m in &stack.members {
        if entries.iter().any(|(_, e)| e.label == m.label) {
            continue;
        }
        let url = m
            .label
            .strip_prefix('#')
            .filter(|n| n.parse::<u64>().is_ok())
            .and_then(|n| sibling_url(current.info.url.as_deref()?, n));
        let entry = StackEntry { label: m.label.clone(), title: m.title.clone(), rec: None, here: false, url };
        entries.push((m.position, entry));
    }
    if entries.len() < 2 {
        return None;
    }
    entries.sort_by_key(|(position, _)| top_first(*position));
    // Without the stack's own word, the bottom PR's base when assist keeps that PR.
    let base = stack.base.clone().or_else(|| {
        entries.last().filter(|(position, _)| *position == 1).and_then(|(_, e)| Some(e.rec?.info.base.clone()))
    });
    let story = stack_story(entries.iter().filter_map(|(_, e)| e.rec));
    Some(StackNav { entries: entries.into_iter().map(|(_, e)| e).collect(), base, story })
}

/// The page of PR `number` in the repo of the PR whose page is `url`.
fn sibling_url(url: &str, number: &str) -> Option<String> {
    let (repo, last) = url.trim_end_matches('/').rsplit_once('/')?;
    (repo.ends_with("/pull") && last.parse::<u64>().is_ok()).then(|| format!("{repo}/{number}"))
}

/// Splits groups into those that still need you and those that are approved. A stack folds
/// away only once every PR of it is approved, so it's never split between the two.
pub fn split_approved(groups: Vec<Vec<PrRecord>>) -> (Vec<Vec<PrRecord>>, Vec<Vec<PrRecord>>) {
    groups.into_iter().partition(|g| !g.iter().all(|r| r.info.is_approved()))
}

/// Splits PRs you're following (your own, those you reviewed) into those where something
/// changed since you last looked and the rest. A stack goes up whole when any PR of it needs you.
pub fn split_attention(groups: Vec<Vec<PrRecord>>) -> (Vec<Vec<PrRecord>>, Vec<Vec<PrRecord>>) {
    groups.into_iter().partition(|g| g.iter().any(|r| !r.attention().is_empty()))
}

/// Splits "Asks you" into the PRs still waiting for your review and those you reviewed
/// that have nothing new. A stack folds away only once all of it is quiet.
pub fn split_reviewed(groups: Vec<Vec<PrRecord>>) -> (Vec<Vec<PrRecord>>, Vec<Vec<PrRecord>>) {
    groups.into_iter().partition(|g| !g.iter().all(PrRecord::is_quiet_reviewed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::tests::info;

    #[test]
    fn the_stack_story_comes_from_the_newest_review_that_tells_it() {
        let with = |n: u64, goal: &str, name: &str, mins: i64| {
            let mut rec = crate::actions::tests::reviewed();
            rec.info = info(n);
            let r = rec.review.as_mut().unwrap();
            r.stack_goal = goal.into();
            r.stack_name = name.into();
            r.created_at = chrono::Utc::now() - chrono::Duration::minutes(mins);
            rec
        };
        let old = with(1, "Old goal", "Old", 60);
        let new = with(2, " New goal ", "New", 5);
        let silent = with(3, "", "", 0);
        let unreviewed = PrRecord::new(info(4));
        let story = stack_story([&old, &new, &silent, &unreviewed]).unwrap();
        assert_eq!((story.goal.as_str(), story.name.as_str()), ("New goal", "New"));
        assert!(stack_story([&silent, &unreviewed]).is_none(), "nothing to tell before a review says");
    }

    fn poll(first_full: bool) -> Poll<'static> {
        Poll { repo: Path::new("/r"), kind: SourceKind::Gh, first_full, auto_review: true }
    }

    fn requested(n: u64) -> PrInfo {
        PrInfo { review_requested: true, ..info(n) }
    }

    #[test]
    fn a_new_review_request_is_kept_and_queued() {
        let mut prs = Prs::new();
        let m = merge(&mut prs, &poll(false), vec![requested(1)]);
        let key = requested(1).key();
        assert_eq!(m.queue, vec![key.clone()]);
        assert_eq!(m.save, vec![key.clone()]);
        assert!(prs[&key].kept && prs[&key].unseen);
        assert_eq!(prs[&key].status, ReviewStatus::Queued);
    }

    #[test]
    fn listed_prs_are_not_kept_or_reviewed() {
        let mut prs = Prs::new();
        let p = poll(true);
        let m = merge(&mut prs, &p, vec![info(2)]);
        assert!(m.queue.is_empty());
        let rec = &prs[&info(2).key()];
        assert!(!rec.kept && !rec.unseen);
    }

    #[test]
    fn an_existing_pr_that_starts_asking_is_queued_once() {
        let mut prs = Prs::new();
        merge(&mut prs, &poll(true), vec![info(3)]);
        let m = merge(&mut prs, &poll(true), vec![requested(3)]);
        assert_eq!(m.queue.len(), 1);
        let m = merge(&mut prs, &poll(true), vec![requested(3)]);
        assert!(m.queue.is_empty());
        assert!(m.save.is_empty(), "nothing changed");
    }

    #[test]
    fn prs_leaving_the_list() {
        let mut prs = Prs::new();
        merge(&mut prs, &poll(true), vec![info(4), requested(5)]);
        let m = merge(&mut prs, &poll(true), vec![]);
        // Listed only: forgotten. Kept: no longer asking, and checked for merge/close.
        assert_eq!(m.forget, vec![info(4).key()]);
        assert_eq!(m.missing, vec![requested(5).key()]);
        assert!(!prs[&requested(5).key()].info.review_requested);
    }

    #[test]
    fn prs_of_other_repos_are_left_alone() {
        let mut prs = Prs::new();
        merge(&mut prs, &poll(true), vec![requested(6)]);
        let other = Poll { repo: Path::new("/other"), ..poll(true) };
        let m = merge(&mut prs, &other, vec![]);
        assert!(m.missing.is_empty() && m.forget.is_empty());
        assert!(prs[&requested(6).key()].info.review_requested);
    }

    #[test]
    fn your_own_prs_are_kept_and_go_up_when_something_changes() {
        use crate::model::{Attention, Ci, OwnStatus};
        let own = |n: u64, ci: Ci| PrInfo { own: Some(OwnStatus { ci: Some(ci), ..Default::default() }), ..info(n) };
        let mut prs = Prs::new();
        let m = merge(&mut prs, &poll(true), vec![own(1, Ci::Pending), own(2, Ci::Passing)]);
        assert!(m.queue.is_empty(), "your own PRs aren't reviewed on their own");
        let key = own(1, Ci::Pending).key();
        assert!(prs[&key].kept && prs[&key].attention().is_empty(), "what's there at first isn't news");

        let m = merge(&mut prs, &poll(true), vec![own(1, Ci::Failing), own(2, Ci::Passing)]);
        assert_eq!(m.save, vec![key.clone()], "CI moved, so the record is saved");
        assert_eq!(prs[&key].attention(), vec![Attention::CiFailed]);
        let groups = stack_groups(prs.values().cloned().collect());
        let (up, rest) = split_attention(groups);
        assert_eq!((up.len(), rest.len()), (1, 1));
        assert_eq!(up[0][0].info.key(), key);
    }

    #[test]
    fn prs_you_reviewed_are_kept_and_fold_away_while_quiet() {
        use crate::model::{Attention, ReviewedStatus};
        use chrono::TimeZone as _;
        let t = |h: u32| chrono::Utc.with_ymd_and_hms(2026, 12, 1, h, 0, 0).unwrap();
        let reviewed = |n: u64, last: u32| PrInfo {
            reviewed: Some(ReviewedStatus { mine_at: Some(t(10)), last_comment_at: Some(t(last)) }),
            ..info(n)
        };
        let mut prs = Prs::new();
        let m = merge(&mut prs, &poll(true), vec![reviewed(1, 9), reviewed(2, 11), requested(3)]);
        assert_eq!(m.queue, vec![requested(3).key()], "only the request is reviewed on its own");
        let (k1, k2) = (reviewed(1, 9).key(), reviewed(2, 11).key());
        assert!(prs[&k1].kept && prs[&k2].kept, "kept until merged");
        assert!(prs[&k1].seen.is_none(), "news counts from your own latest comment");
        assert_eq!(prs[&k2].attention(), vec![Attention::NewComments], "answered after your review");

        let groups = stack_groups(prs.values().cloned().collect());
        let (news, rest) = split_attention(groups);
        let (waiting, folded) = split_reviewed(rest);
        let keys = |g: &[Vec<PrRecord>]| g.iter().flatten().map(|r| r.info.key()).collect::<Vec<_>>();
        assert_eq!(keys(&news), vec![k2]);
        assert_eq!(keys(&waiting), vec![requested(3).key()]);
        assert_eq!(keys(&folded), vec![k1]);
    }

    #[test]
    fn new_commits_on_a_reviewed_pr_are_walked_through_only_while_it_asks_for_you() {
        let mut prs = Prs::new();
        merge(&mut prs, &poll(true), vec![requested(8), info(9)]);
        for rec in prs.values_mut() {
            rec.set_review(crate::actions::tests::reviewed().review.unwrap());
            rec.status = ReviewStatus::Reviewed;
        }
        let pushed = |info: PrInfo| PrInfo { head_sha: "b".repeat(40), ..info };

        // Both get new commits; only the one that asks for you is walked through.
        let m = merge(&mut prs, &poll(true), vec![pushed(requested(8)), pushed(info(9))]);
        assert_eq!(m.rounds, vec![requested(8).key()]);
        assert!(m.queue.is_empty(), "not a full review");
        assert_eq!(prs[&requested(8).key()].status, ReviewStatus::Queued);
        assert_eq!(prs[&info(9).key()].status, ReviewStatus::Reviewed);

        // The same head on the next poll isn't new again.
        prs.get_mut(&requested(8).key()).unwrap().status = ReviewStatus::Reviewed;
        let m = merge(&mut prs, &poll(true), vec![pushed(requested(8)), pushed(info(9))]);
        assert!(m.rounds.is_empty());

        // Asked again after its new commits: walked through then.
        let m = merge(&mut prs, &poll(true), vec![pushed(requested(8)), pushed(requested(9))]);
        assert_eq!(m.rounds, vec![requested(9).key()]);

        // Off with auto-review.
        let off = Poll { auto_review: false, ..poll(true) };
        let again = |info: PrInfo| PrInfo { head_sha: "c".repeat(40), ..info };
        let m = merge(&mut prs, &off, vec![again(requested(8))]);
        assert!(m.rounds.is_empty());
    }

    #[test]
    fn auto_review_off_queues_nothing() {
        let mut prs = Prs::new();
        let p = Poll { auto_review: false, ..poll(false) };
        let m = merge(&mut prs, &p, vec![requested(7)]);
        assert!(m.queue.is_empty());
        assert_eq!(prs[&requested(7).key()].status, ReviewStatus::NotReviewed);
    }

    #[test]
    fn a_stack_is_listed_together_top_to_bottom() {
        use crate::model::StackPos;
        let in_stack = |n: u64, id: &str, position: usize| {
            let stack = Some(StackPos { id: id.into(), position, size: 3, ..Default::default() });
            PrRecord::new(PrInfo { stack, ..info(n) })
        };
        // Newest first, as `sort` leaves them.
        let rows = vec![
            in_stack(9, "gh-1", 3),
            PrRecord::new(info(8)),
            in_stack(7, "gh-1", 2),
            in_stack(6, "gh-2", 2),
            in_stack(5, "gh-1", 1),
            in_stack(4, "gh-2", 1),
            in_stack(3, "br-x", 0),
            PrRecord::new(info(2)),
            in_stack(1, "br-x", 1),
        ];
        let groups: Vec<Vec<u64>> =
            stack_groups(rows).iter().map(|g| g.iter().map(|r| r.info.number.unwrap()).collect()).collect();
        // The top of each stack first, the PR on the base branch last; a place that isn't
        // known (#3) goes on top.
        assert_eq!(groups, vec![vec![9, 7, 5], vec![8], vec![6, 4], vec![3, 1], vec![2]]);
    }

    /// A PR of stack `gh-1` at `position` of 4, with GitHub's list of the whole stack:
    /// #11 at the bottom, then #12, #13 and #14.
    fn in_gh_stack(n: u64, position: usize) -> PrRecord {
        use crate::model::{StackMember, StackPos};
        let members = (1..=4)
            .map(|p| StackMember { label: format!("#{}", 10 + p), title: format!("Part {p}"), position: p })
            .collect();
        let stack =
            StackPos { id: "gh-1".into(), position, size: 4, members, base: Some("main".into()), ..Default::default() };
        let url = Some(format!("https://github.com/o/r/pull/{n}"));
        PrRecord::new(PrInfo { stack: Some(stack), url, ..info(n) })
    }

    #[test]
    fn the_stack_navigator_lists_the_whole_stack_top_first() {
        let asks =
            PrRecord { info: PrInfo { review_requested: true, ..in_gh_stack(13, 3).info }, ..in_gh_stack(13, 3) };
        let kept = vec![in_gh_stack(14, 4), PrRecord::new(info(9)), asks.clone(), in_gh_stack(11, 1)];
        let nav = stack_nav(&kept[2], &kept).expect("a stacked PR has a navigator");
        let rows: Vec<(&str, &str, bool, bool)> =
            nav.entries.iter().map(|e| (e.label.as_str(), e.title.as_str(), e.rec.is_some(), e.here)).collect();
        assert_eq!(
            rows,
            [
                ("#14", "PR 14", true, false),
                ("#13", "PR 13", true, true),
                ("#12", "Part 2", false, false),
                ("#11", "PR 11", true, false)
            ],
            "kept PRs by their own title, the one assist doesn't keep by the stack's, the PR asking you marked"
        );
        assert_eq!(nav.entries[2].url.as_deref(), Some("https://github.com/o/r/pull/12"), "opens on GitHub");
        assert!(nav.entries.iter().filter(|e| e.rec.is_some()).all(|e| e.url.is_none()));
        assert_eq!(nav.base.as_deref(), Some("main"));
    }

    #[test]
    fn the_stack_navigator_keeps_to_one_stack() {
        assert!(stack_nav(&PrRecord::new(info(1)), &[]).is_none(), "not stacked");
        let other_repo = PrRecord {
            info: PrInfo { repo_path: "/elsewhere".into(), ..in_gh_stack(12, 2).info },
            ..in_gh_stack(12, 2)
        };
        let closed = PrRecord { closed: true, ..in_gh_stack(14, 4) };
        let mut other_stack = in_gh_stack(15, 2);
        other_stack.info.stack.as_mut().unwrap().id = "gh-2".into();
        let current = in_gh_stack(13, 3);
        let kept = [other_repo, closed, other_stack, current.clone()];
        let nav = stack_nav(&kept[3], &kept).unwrap();
        let labels: Vec<(&str, bool)> = nav.entries.iter().map(|e| (e.label.as_str(), e.rec.is_some())).collect();
        assert_eq!(labels, [("#14", false), ("#13", true), ("#12", false), ("#11", false)]);
    }

    #[test]
    fn an_old_record_shows_the_stack_assist_keeps() {
        use crate::model::StackPos;
        // Saved before stacks listed their PRs: only what assist keeps, and the bottom PR's base.
        let old = |n: u64, position| {
            let stack = Some(StackPos { id: "br-x".into(), position, size: 3, ..Default::default() });
            PrRecord::new(PrInfo {
                stack,
                base: if position == 1 { "develop".into() } else { format!("b{}", n - 1) },
                ..info(n)
            })
        };
        let kept = [old(21, 1), old(23, 3)];
        let nav = stack_nav(&kept[0], &kept).unwrap();
        let labels: Vec<&str> = nav.entries.iter().map(|e| e.label.as_str()).collect();
        assert_eq!(labels, ["#23", "#21"]);
        assert_eq!(nav.base.as_deref(), Some("develop"));
        assert!(stack_nav(&kept[0], &kept[..1]).is_none(), "alone, there is nothing to go to");
        let top_only = [old(23, 3)];
        assert!(stack_nav(&top_only[0], &top_only).is_none());
    }

    #[test]
    fn a_stack_member_opens_beside_the_pr_on_github() {
        assert_eq!(sibling_url("https://github.com/o/r/pull/7", "8").as_deref(), Some("https://github.com/o/r/pull/8"));
        assert_eq!(sibling_url("https://ghe.corp/o/r/pull/7/", "8").as_deref(), Some("https://ghe.corp/o/r/pull/8"));
        assert_eq!(sibling_url("https://github.com/o/r", "8"), None);
    }

    #[test]
    fn a_stack_reads_top_first_whatever_order_the_list_has() {
        use crate::model::StackPos;
        let in_stack = |n: u64, position: usize| {
            let stack = Some(StackPos { id: "gh-1".into(), position, size: 4, ..Default::default() });
            PrRecord::new(PrInfo { stack, ..info(n) })
        };
        // Oldest first, and a PR whose place isn't known yet.
        let rows = vec![in_stack(1, 1), in_stack(2, 0), in_stack(4, 3), in_stack(3, 2), in_stack(5, 0)];
        let order: Vec<u64> = stack_groups(rows)[0].iter().map(|r| r.info.number.unwrap()).collect();
        assert_eq!(order, vec![2, 5, 4, 3, 1]);
    }

    #[test]
    fn a_stack_folds_into_approved_only_when_all_of_it_is_approved() {
        use crate::model::{MyReview, StackPos};
        let rec = |n: u64, stacked: bool, approved: bool| {
            let stack = stacked.then(|| StackPos { id: "gh-1".into(), position: 0, size: 2, ..Default::default() });
            let my_review = approved.then_some(MyReview::Approved);
            PrRecord::new(PrInfo { stack, my_review, ..info(n) })
        };
        let groups = vec![
            vec![rec(1, true, true), rec(2, true, false)],
            vec![rec(3, false, true)],
            vec![rec(4, true, true), rec(5, true, true)],
        ];
        let nums = |gs: &Vec<Vec<PrRecord>>| -> Vec<Vec<u64>> {
            gs.iter().map(|g| g.iter().map(|r| r.info.number.unwrap()).collect()).collect()
        };
        let (active, approved) = split_approved(groups);
        assert_eq!(nums(&active), vec![vec![1, 2]]);
        assert_eq!(nums(&approved), vec![vec![3], vec![4, 5]]);
    }

    fn status(rec: &PrRecord) -> PrStatus {
        PrStatus {
            number: rec.info.number.unwrap(),
            state: PrState::Open,
            title: rec.info.title.clone(),
            author_avatar: rec.info.author_avatar.clone(),
            head_sha: rec.info.head_sha.clone(),
            is_draft: rec.info.is_draft,
            review_decision: rec.info.review_decision.clone(),
            my_review: rec.info.my_review,
            review_requested: rec.info.review_requested,
            own: rec.info.own.clone(),
            reviewed: rec.info.reviewed.clone(),
            body: None,
        }
    }

    #[test]
    fn status_checks_drive_babysit() {
        use crate::babysit::{Babysit, End};
        use crate::model::{Ci, OwnStatus};
        let own = |ci: Ci| PrInfo { own: Some(OwnStatus { ci: Some(ci), ..Default::default() }), ..info(4) };
        let mut rec = PrRecord::new(own(Ci::Pending));
        rec.babysit = Some(Babysit::start(&rec.info.head_sha, chrono::Utc::now()));

        let st = status(&rec);
        let a = apply_status(&mut rec, &st, false);
        assert!(!a.babysit_fix && !a.babysit_end && !a.changed, "CI runs: wait");

        let mut st = status(&rec);
        st.own = Some(OwnStatus { ci: Some(Ci::Failing), ..Default::default() });
        let a = apply_status(&mut rec, &st, false);
        assert!(a.babysit_fix && a.changed, "red CI starts an attempt, and the record is saved");
        assert_eq!(rec.babysit.as_ref().unwrap().attempts, 1);

        let mut st = status(&rec);
        st.state = PrState::Merged;
        let a = apply_status(&mut rec, &st, false);
        assert!(a.gone && a.babysit_end, "merged: babysit stops, and the attempt with it");
        assert_eq!(rec.babysit.as_ref().unwrap().ended, Some(End::Merged));

        let mut rec = PrRecord::new(own(Ci::Pending));
        rec.babysit = Some(Babysit::start(&rec.info.head_sha, chrono::Utc::now()));
        let mut st = status(&rec);
        st.head_sha = "a-commit-you-pushed".into();
        let a = apply_status(&mut rec, &st, false);
        assert!(a.babysit_end);
        assert_eq!(rec.babysit.as_ref().unwrap().ended, Some(End::UserPushed));
    }

    #[test]
    fn a_status_check_that_finds_nothing_new_changes_nothing() {
        let mut rec = PrRecord::new(info(1));
        let st = status(&rec);
        assert_eq!(apply_status(&mut rec, &st, true), Applied::default());
    }

    #[test]
    fn a_refresh_brings_the_new_description_and_a_routine_check_leaves_it() {
        let mut rec = PrRecord::new(PrInfo { body: "Old words".into(), ..info(1) });
        let st = status(&rec);
        assert!(!apply_status(&mut rec, &st, true).changed, "a check without the description keeps it");
        assert_eq!(rec.info.body, "Old words");
        let st = PrStatus { body: Some("New words".into()), ..status(&rec) };
        assert!(apply_status(&mut rec, &st, true).changed);
        assert_eq!(rec.info.body, "New words");
    }

    #[test]
    fn a_status_check_brings_new_commits_and_reviews() {
        use crate::model::MyReview;
        let mut rec = PrRecord::new(info(1));
        let st = PrStatus {
            head_sha: "c".repeat(40),
            review_decision: Some("APPROVED".into()),
            my_review: Some(MyReview::Approved),
            ..status(&rec)
        };
        let applied = apply_status(&mut rec, &st, true);
        assert!(applied.changed && !applied.queued && !applied.gone);
        assert_eq!(rec.info.head_sha, "c".repeat(40));
        assert!(rec.info.is_approved());
    }

    #[test]
    fn the_authors_avatar_comes_with_a_status_check_and_survives_the_next_poll() {
        let url = "https://avatars.githubusercontent.com/u/7?s=64&v=4".to_string();
        let mut prs = Prs::new();
        merge(&mut prs, &poll(true), vec![info(1)]);
        let rec = prs.get_mut(&info(1).key()).unwrap();
        let st = PrStatus { author_avatar: Some(url.clone()), ..status(rec) };
        assert!(apply_status(rec, &st, true).changed, "saved, so it shows after a restart");
        // A check that doesn't say keeps it.
        let st = PrStatus { author_avatar: None, ..status(rec) };
        apply_status(rec, &st, true);
        assert_eq!(rec.info.author_avatar.as_ref(), Some(&url));
        // `gh pr list` doesn't say what the author looks like.
        merge(&mut prs, &poll(true), vec![info(1)]);
        assert_eq!(prs[&info(1).key()].info.author_avatar.as_ref(), Some(&url));
        // Someone else under the same key never shows with it.
        merge(&mut prs, &poll(true), vec![PrInfo { author: "other".into(), ..info(1) }]);
        assert_eq!(prs[&info(1).key()].info.author_avatar, None);
    }

    #[test]
    fn a_pr_that_starts_asking_on_a_status_check_is_kept_and_queued_once() {
        let mut rec = PrRecord::new(info(1));
        let st = PrStatus { review_requested: true, ..status(&rec) };
        let applied = apply_status(&mut rec, &st, true);
        assert!(applied.changed && applied.queued);
        assert!(rec.kept && rec.unseen);
        assert_eq!(rec.status, ReviewStatus::Queued);
        assert_eq!(apply_status(&mut rec, &st, true), Applied::default(), "still asking isn't news");
    }

    /// The 30-second status check sees new commits before the next poll does, so it has to
    /// start the walkthrough of them too, by the same rules as `merge`.
    #[test]
    fn new_commits_seen_by_a_status_check_are_walked_through_while_it_asks_for_you() {
        let reviewed = |n: u64, asking: bool| {
            let mut rec = PrRecord::new(PrInfo { review_requested: asking, ..info(n) });
            rec.set_review(crate::actions::tests::reviewed().review.unwrap());
            rec.status = ReviewStatus::Reviewed;
            rec
        };
        let pushed = |rec: &PrRecord| PrStatus { head_sha: "b".repeat(40), ..status(rec) };

        let mut asking = reviewed(8, true);
        let st = pushed(&asking);
        let applied = apply_status(&mut asking, &st, true);
        assert!(applied.round && !applied.queued, "a walkthrough of the new commits, not a full review");
        assert_eq!(asking.status, ReviewStatus::Queued);
        asking.status = ReviewStatus::Reviewed;
        assert!(!apply_status(&mut asking, &st, true).round, "the same head isn't new again");

        let mut not_asking = reviewed(9, false);
        let st = pushed(&not_asking);
        assert!(!apply_status(&mut not_asking, &st, true).round);
        let st = PrStatus { review_requested: true, ..st };
        assert!(apply_status(&mut not_asking, &st, true).round, "asked again after its new commits");

        let mut off = reviewed(10, true);
        let st = pushed(&off);
        assert!(!apply_status(&mut off, &st, false).round, "off with auto-review");
    }

    #[test]
    fn a_status_check_of_someone_elses_pr_leaves_your_own_status_alone() {
        use crate::model::{Ci, OwnStatus, ReviewedStatus};
        let own = OwnStatus { ci: Some(Ci::Passing), ..Default::default() };
        let mut mine = PrRecord::new(PrInfo { own: Some(own.clone()), ..info(1) });
        let failing = OwnStatus { ci: Some(Ci::Failing), ..Default::default() };
        let st = PrStatus { own: Some(failing.clone()), reviewed: Some(ReviewedStatus::default()), ..status(&mine) };
        apply_status(&mut mine, &st, true);
        assert_eq!(mine.info.own, Some(failing));
        assert!(mine.info.reviewed.is_none(), "yours, not one you reviewed");

        let mut theirs = PrRecord::new(info(2));
        let st = PrStatus { own: Some(own), reviewed: Some(ReviewedStatus::default()), ..status(&theirs) };
        let applied = apply_status(&mut theirs, &st, true);
        assert!(applied.changed && theirs.kept, "a PR you reviewed is followed");
        assert!(theirs.info.own.is_none());
    }

    #[test]
    fn a_merged_or_closed_pr_is_gone_and_left_as_it_was() {
        let mut rec = PrRecord::new(info(1));
        for state in [PrState::Merged, PrState::Closed] {
            let st = PrStatus { state, title: "Renamed".into(), ..status(&rec) };
            assert_eq!(apply_status(&mut rec, &st, true), Applied { gone: true, ..Default::default() });
            assert_eq!(rec.info.title, "PR 1");
        }
    }
}
