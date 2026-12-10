//! The PR list's sections and the order its rows show in, so the sidebar draws them and
//! Shift+Up/Down steps through them the same way. Pure, so it is tested here.

use super::ListMode;
use crate::model::PrRecord;
use crate::sync;

/// The PR list's sections, each a list of groups (a PR on its own, or a stack from its top
/// down), in the order the sidebar shows them.
pub struct Sections {
    /// Your own PRs and those you reviewed where something changed since you last looked.
    pub news: Vec<Vec<PrRecord>>,
    /// The rest of the list, unfolded.
    pub active: Vec<Vec<PrRecord>>,
    /// What folds away under `fold_label`: approved PRs in Other, quiet reviewed ones in
    /// Asks you.
    pub folded: Vec<Vec<PrRecord>>,
    pub fold_label: &'static str,
    /// PRs you hid, folded at the very bottom.
    pub hidden: Vec<Vec<PrRecord>>,
}

/// Splits the PRs a list shows (`shown`) and the ones you hid from it into its sections.
/// Your own PRs: their state shows on each row, so nothing folds away. Asks you: PRs you
/// reviewed fold away under Reviewed until someone comments. Other: approved PRs fold away
/// at the bottom. A stack stays in one piece: it folds away only once all of it does.
pub fn sections(mode: ListMode, shown: Vec<PrRecord>, hidden: Vec<PrRecord>) -> Sections {
    let groups = sync::stack_groups(shown);
    let hidden = sync::stack_groups(hidden);
    match mode {
        ListMode::Mine | ListMode::Asks => {
            let (news, rest) = sync::split_attention(groups);
            let (active, folded) = if mode == ListMode::Asks { sync::split_reviewed(rest) } else { (rest, Vec::new()) };
            Sections { news, active, folded, fold_label: "Reviewed", hidden }
        }
        ListMode::Other => {
            let (active, folded) = sync::split_approved(groups);
            Sections { news: Vec::new(), active, folded, fold_label: "Approved", hidden }
        }
    }
}

/// What a folding section shows: everything when open. Folded, it still shows the PR
/// you're looking at, with the rest of its stack.
pub fn unfolded<'a>(groups: &'a [Vec<PrRecord>], open: bool, selected: Option<&str>) -> Vec<&'a [PrRecord]> {
    groups
        .iter()
        .filter(|g| open || g.iter().any(|r| selected == Some(r.info.key().as_str())))
        .map(Vec::as_slice)
        .collect()
}

impl Sections {
    /// The keys of the rows the list shows, top to bottom, given which folds are open.
    pub fn order(&self, show_folded: bool, show_hidden: bool, selected: Option<&str>) -> Vec<String> {
        [
            unfolded(&self.news, true, selected),
            unfolded(&self.active, true, selected),
            unfolded(&self.folded, show_folded, selected),
            unfolded(&self.hidden, show_hidden, selected),
        ]
        .into_iter()
        .flatten()
        .flatten()
        .map(|r| r.info.key())
        .collect()
    }
}

/// The row after (or before) `selected` in `order`. With nothing selected, or a selection
/// the list doesn't show, the first row. At either end, nothing: the list doesn't wrap.
pub fn step(order: &[String], selected: Option<&str>, forward: bool) -> Option<String> {
    let Some(i) = selected.and_then(|s| order.iter().position(|k| k == s)) else {
        return order.first().cloned();
    };
    let next = if forward { i.checked_add(1) } else { i.checked_sub(1) };
    next.and_then(|j| order.get(j)).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;

    fn pr(n: u64) -> PrRecord {
        PrRecord::new(crate::actions::tests::info(n))
    }

    fn approved(n: u64) -> PrRecord {
        let mut r = pr(n);
        r.info.review_decision = Some("APPROVED".into());
        r
    }

    /// `n` at `position` (1 is the bottom) of the stack `id`.
    fn stacked(n: u64, id: &str, position: usize) -> PrRecord {
        let mut r = pr(n);
        r.info.stack = Some(StackPos { id: id.into(), position, size: 3, below: None, ..Default::default() });
        r
    }

    fn numbers(order: &[String], all: &[PrRecord]) -> Vec<u64> {
        order.iter().map(|k| all.iter().find(|r| &r.info.key() == k).unwrap().info.number.unwrap()).collect()
    }

    #[test]
    fn rows_are_in_the_order_the_list_shows_them() {
        // A stack lists from its top down; approved PRs fold away under Approved; hidden
        // ones wait at the bottom.
        let shown = vec![pr(1), stacked(2, "s", 1), approved(3), stacked(4, "s", 2), pr(5)];
        let hidden = vec![pr(6)];
        let all: Vec<PrRecord> = shown.iter().chain(&hidden).cloned().collect();
        let s = sections(ListMode::Other, shown, hidden);
        assert_eq!(s.fold_label, "Approved");
        assert_eq!(numbers(&s.order(false, false, None), &all), vec![1, 4, 2, 5]);
        assert_eq!(numbers(&s.order(true, false, None), &all), vec![1, 4, 2, 5, 3]);
        assert_eq!(numbers(&s.order(true, true, None), &all), vec![1, 4, 2, 5, 3, 6]);
        // A folded PR you're looking at still shows.
        let three = all[2].info.key();
        assert_eq!(numbers(&s.order(false, false, Some(&three)), &all), vec![1, 4, 2, 5, 3]);
    }

    #[test]
    fn news_comes_first_in_your_own_list() {
        let mut news = pr(2);
        news.info.own = Some(OwnStatus { ci: Some(Ci::Failing), ..Default::default() });
        news.seen = Some(Seen::default());
        let all = vec![pr(1), news];
        let s = sections(ListMode::Mine, all.clone(), Vec::new());
        assert_eq!(s.news.len(), 1, "CI failing needs you");
        assert_eq!(numbers(&s.order(false, false, None), &all), vec![2, 1]);
    }

    #[test]
    fn steps_stop_at_the_ends() {
        let order: Vec<String> = ["a", "b", "c"].map(String::from).to_vec();
        assert_eq!(step(&order, None, true).as_deref(), Some("a"), "nothing selected: the first");
        assert_eq!(step(&order, None, false).as_deref(), Some("a"));
        assert_eq!(step(&order, Some("gone"), true).as_deref(), Some("a"));
        assert_eq!(step(&order, Some("a"), true).as_deref(), Some("b"));
        assert_eq!(step(&order, Some("b"), false).as_deref(), Some("a"));
        assert_eq!(step(&order, Some("c"), true), None, "the last stays");
        assert_eq!(step(&order, Some("a"), false), None, "the first stays");
        assert_eq!(step(&[], None, true), None);
    }
}
