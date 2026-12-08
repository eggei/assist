//! Folds a poll's PR list into the records assist holds. Pure: the caller saves, queues and
//! forgets what the result says, so the rules here can be tested without a window.

use std::collections::HashSet;
use std::path::Path;

use indexmap::IndexMap;

use crate::model::{PrInfo, PrRecord, ReviewStatus, SourceKind};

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
            rec.info = info;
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

/// Splits the list into groups: each stack is one group, bottom to top, placed where its
/// first PR is; every other PR is a group of its own. The list's order is kept otherwise.
/// PRs whose place in their stack isn't known go to the top of it, in list order.
pub fn stack_groups(rows: Vec<PrRecord>) -> Vec<Vec<PrRecord>> {
    let same_stack = |a: &PrRecord, b: &PrRecord| {
        a.info.repo_path == b.info.repo_path
            && matches!((&a.info.stack, &b.info.stack), (Some(x), Some(y)) if x.id == y.id)
    };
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
        // Stable, so unknown places (0) keep list order after the known ones.
        group.sort_by_key(|&j| rows[j].info.stack.as_ref().map_or(usize::MAX, |s| s.position.wrapping_sub(1)));
        for &j in &group {
            taken[j] = true;
        }
        groups.push(group);
    }
    let mut rows: Vec<Option<PrRecord>> = rows.into_iter().map(Some).collect();
    groups.into_iter().map(|g| g.into_iter().filter_map(|j| rows[j].take()).collect()).collect()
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
    fn a_stack_is_listed_together_bottom_to_top() {
        use crate::model::StackPos;
        let in_stack = |n: u64, id: &str, position: usize| {
            let stack = Some(StackPos { id: id.into(), position, size: 3, below: None });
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
        assert_eq!(groups, vec![vec![5, 7, 9], vec![8], vec![4, 6], vec![1, 3], vec![2]]);
    }

    #[test]
    fn a_stack_folds_into_approved_only_when_all_of_it_is_approved() {
        use crate::model::{MyReview, StackPos};
        let rec = |n: u64, stacked: bool, approved: bool| {
            let stack = stacked.then(|| StackPos { id: "gh-1".into(), position: 0, size: 2, below: None });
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
}
