//! The find bar's search: where a query matches the texts a pane shows, and which match is
//! the current one. Plain, case-insensitive substring search. No UI here; `app::find` drives it.

use std::collections::HashMap;
use std::ops::Range;

/// Byte ranges of `query` in `text`, ignoring case, in order and not overlapping.
/// Ranges always fall on character boundaries of `text`.
pub fn find_all(text: &str, query: &str) -> Vec<Range<usize>> {
    if query.is_empty() || text.is_empty() {
        return Vec::new();
    }
    let needle = query.to_lowercase();
    if text.is_ascii() {
        // Lowercasing ASCII keeps every byte where it is.
        return text.to_ascii_lowercase().match_indices(&needle).map(|(i, m)| i..i + m.len()).collect();
    }
    // Lowercasing can change a character's length, so remember where each lowercased byte came from.
    let mut lower = String::with_capacity(text.len());
    let mut from = Vec::with_capacity(text.len());
    for (i, c) in text.char_indices() {
        for l in c.to_lowercase() {
            lower.push(l);
            from.extend(std::iter::repeat_n(i, l.len_utf8()));
        }
    }
    let mut out: Vec<Range<usize>> = Vec::new();
    for (s, m) in lower.match_indices(&needle) {
        let start = from[s];
        let last = from[s + m.len() - 1];
        let end = last + text[last..].chars().next().map_or(0, char::len_utf8);
        if out.last().is_none_or(|prev| prev.end <= start) {
            out.push(start..end);
        }
    }
    out
}

/// The texts a pane shows, in reading order, gathered while it is drawn. Each has a key that
/// names the same text from one frame to the next. Pushing the same texts as last frame
/// allocates nothing.
#[derive(Default)]
pub struct Segments {
    list: Vec<(String, String)>,
    next: usize,
    changed: bool,
}

impl Segments {
    pub fn push(&mut self, key: &str, text: &str) {
        let i = self.next;
        self.next += 1;
        if let Some((k, t)) = self.list.get(i)
            && k == key
            && t == text
        {
            return;
        }
        self.list.truncate(i);
        self.list.push((key.to_string(), text.to_string()));
        self.changed = true;
    }

    /// Ends a frame. True when its texts differ from the previous frame's.
    pub fn finish(&mut self) -> bool {
        if self.list.len() > self.next {
            self.list.truncate(self.next);
            self.changed = true;
        }
        self.next = 0;
        std::mem::take(&mut self.changed)
    }

    pub fn list(&self) -> &[(String, String)] {
        &self.list
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// A match: a byte range in the text with this key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub key: String,
    pub range: Range<usize>,
}

/// The matches of one query and which is current.
#[derive(Default)]
pub struct Search {
    query: String,
    hits: Vec<Hit>,
    current: Option<usize>,
    by_key: HashMap<String, Vec<usize>>,
}

impl Search {
    /// Searches `segments` for `query`. The current match stays where it was if it is still
    /// there, otherwise moves to the next match after it (wrapping), or the first.
    /// Returns true when the current match starts somewhere else than before.
    pub fn run(&mut self, query: &str, segments: &[(String, String)]) -> bool {
        let before = self.current().cloned();
        let anchor = before
            .as_ref()
            .filter(|_| !query.is_empty())
            .and_then(|h| segments.iter().position(|(k, _)| *k == h.key).map(|i| (i, h.range.start)));
        self.query = query.to_string();
        self.hits.clear();
        self.by_key.clear();
        let mut order = Vec::new();
        for (i, (key, text)) in segments.iter().enumerate() {
            for range in find_all(text, query) {
                self.by_key.entry(key.clone()).or_default().push(self.hits.len());
                self.hits.push(Hit { key: key.clone(), range });
                order.push(i);
            }
        }
        self.current = if self.hits.is_empty() {
            None
        } else {
            let at = anchor.and_then(|a| (0..self.hits.len()).find(|&j| (order[j], self.hits[j].range.start) >= a));
            Some(at.unwrap_or(0))
        };
        let at = |h: Option<&Hit>| h.map(|h| (h.key.clone(), h.range.start));
        at(self.current()) != at(before.as_ref())
    }

    /// Moves to the next match, or the previous one, wrapping around. False when there are none.
    pub fn step(&mut self, forward: bool) -> bool {
        let n = self.hits.len();
        let Some(c) = self.current else { return false };
        self.current = Some(if forward { (c + 1) % n } else { (c + n - 1) % n });
        true
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn current(&self) -> Option<&Hit> {
        self.current.and_then(|c| self.hits.get(c))
    }

    /// "3 of 12", "No results", or nothing while the query is empty.
    pub fn label(&self) -> Option<String> {
        if self.query.is_empty() {
            return None;
        }
        Some(match self.current {
            Some(c) => format!("{} of {}", c + 1, self.hits.len()),
            None => "No results".into(),
        })
    }

    /// The matches in the text with this key, in order, each with whether it is the current one.
    pub fn in_key(&self, key: &str) -> Vec<(Range<usize>, bool)> {
        self.by_key
            .get(key)
            .map(|ixs| ixs.iter().map(|&i| (self.hits[i].range.clone(), Some(i) == self.current)).collect())
            .unwrap_or_default()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segs(texts: &[(&str, &str)]) -> Vec<(String, String)> {
        texts.iter().map(|(k, t)| (k.to_string(), t.to_string())).collect()
    }

    #[test]
    fn matches_ignore_case_and_do_not_overlap() {
        assert_eq!(find_all("Foo foo FOO", "foo"), vec![0..3, 4..7, 8..11]);
        assert_eq!(find_all("aaaa", "aa"), vec![0..2, 2..4]);
        assert_eq!(find_all("abc", "ABC"), vec![0..3]);
        assert!(find_all("abc", "").is_empty());
        assert!(find_all("", "a").is_empty());
        assert!(find_all("abc", "abcd").is_empty());
    }

    #[test]
    fn ranges_index_the_original_text_around_multibyte_characters() {
        let text = "Größe und GRÖSSE";
        let hits = find_all(text, "gröSSe");
        assert_eq!(hits.len(), 1);
        assert_eq!(&text[hits[0].clone()], "GRÖSSE");
        // 'İ' lowercases to two characters; the match still covers whole characters.
        let text = "xİy İ";
        for r in find_all(text, "i") {
            assert!(text.is_char_boundary(r.start) && text.is_char_boundary(r.end));
            assert_eq!(&text[r], "İ");
        }
        let text = "café CAFÉ";
        let hits: Vec<&str> = find_all(text, "café").into_iter().map(|r| &text[r]).collect();
        assert_eq!(hits, vec!["café", "CAFÉ"]);
    }

    #[test]
    fn segments_report_changes_only() {
        let mut s = Segments::default();
        s.push("a", "one");
        s.push("b", "two");
        assert!(s.finish());
        s.push("a", "one");
        s.push("b", "two");
        assert!(!s.finish());
        s.push("a", "one");
        assert!(s.finish(), "a text went away");
        assert_eq!(s.list().len(), 1);
        s.push("a", "uno");
        assert!(s.finish());
        assert_eq!(s.list()[0].1, "uno");
    }

    #[test]
    fn counts_and_wraps_both_ways() {
        let mut s = Search::default();
        assert_eq!(s.label(), None);
        s.run("x", &segs(&[("a", "x.x"), ("b", "none"), ("c", "X")]));
        assert_eq!(s.label().as_deref(), Some("1 of 3"));
        assert!(s.step(true));
        assert_eq!(s.current(), Some(&Hit { key: "a".into(), range: 2..3 }));
        s.step(true);
        assert_eq!(s.label().as_deref(), Some("3 of 3"));
        s.step(true);
        assert_eq!(s.label().as_deref(), Some("1 of 3"));
        s.step(false);
        assert_eq!(s.label().as_deref(), Some("3 of 3"));
        assert_eq!(s.in_key("a"), vec![(0..1, false), (2..3, false)]);
        assert_eq!(s.in_key("c"), vec![(0..1, true)]);
        assert!(s.in_key("b").is_empty());
    }

    #[test]
    fn no_results() {
        let mut s = Search::default();
        s.run("zzz", &segs(&[("a", "abc")]));
        assert_eq!(s.label().as_deref(), Some("No results"));
        assert!(!s.step(true));
        assert_eq!(s.current(), None);
    }

    #[test]
    fn the_current_match_stays_put_as_the_query_or_the_text_changes() {
        let mut s = Search::default();
        let texts = segs(&[("a", "fox"), ("b", "fog foo")]);
        assert!(s.run("fo", &texts));
        s.step(true);
        s.step(true);
        assert_eq!(s.current(), Some(&Hit { key: "b".into(), range: 4..6 }));
        // Typing more keeps the match it is on when it still matches...
        assert!(!s.run("foo", &texts));
        assert_eq!(s.current(), Some(&Hit { key: "b".into(), range: 4..7 }));
        // ...and new text elsewhere doesn't move it.
        let more = segs(&[("z", "foo first"), ("a", "fox"), ("b", "fog foo")]);
        assert!(!s.run("foo", &more));
        assert_eq!(s.label().as_deref(), Some("2 of 2"));
        // When it no longer matches, the next match after it becomes current, wrapping.
        let mut s = Search::default();
        s.run("fo", &texts);
        s.step(true);
        assert_eq!(s.current().map(|h| h.key.as_str()), Some("b"));
        assert!(s.run("fox", &texts));
        assert_eq!(s.current(), Some(&Hit { key: "a".into(), range: 0..3 }));
    }

    #[test]
    fn clearing_the_query_forgets_the_position() {
        let mut s = Search::default();
        let texts = segs(&[("a", "ab ab")]);
        s.run("ab", &texts);
        s.step(true);
        s.run("", &texts);
        assert_eq!(s.label(), None);
        s.run("ab", &texts);
        assert_eq!(s.label().as_deref(), Some("1 of 2"));
    }
}
