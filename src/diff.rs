//! Just enough unified-diff parsing to cut out the hunk lines a walkthrough item points at,
//! to tell whether the diff shows those lines at all, and to read back the code of selected lines.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Context,
    Added,
    Removed,
}

#[derive(Clone, Debug)]
pub struct DLine {
    pub kind: LineKind,
    pub old: Option<usize>,
    pub new: Option<usize>,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct Hunk {
    pub lines: Vec<DLine>,
}

#[derive(Clone, Debug, Default)]
pub struct FilePatch {
    pub path: String,
    pub additions: usize,
    pub deletions: usize,
    pub hunks: Vec<Hunk>,
}

fn parse_range(s: &str) -> usize {
    s.trim_start_matches(['-', '+']).split(',').next().and_then(|n| n.parse().ok()).unwrap_or(1)
}

pub fn parse(patch: &str) -> Vec<FilePatch> {
    let mut files: Vec<FilePatch> = Vec::new();
    let (mut old, mut new) = (0usize, 0usize);
    for line in patch.lines() {
        if line.starts_with("diff --git ") {
            let path = line.rsplit(" b/").next().unwrap_or("").to_string();
            files.push(FilePatch { path, ..Default::default() });
            continue;
        }
        let Some(file) = files.last_mut() else { continue };
        if let Some(p) = line.strip_prefix("+++ b/") {
            file.path = p.to_string();
        } else if line.starts_with("+++ ") || line.starts_with("--- ") || line.starts_with("index ") {
        } else if line.starts_with("@@") {
            let parts: Vec<&str> = line.split_whitespace().collect();
            old = parts.get(1).map(|s| parse_range(s)).unwrap_or(1);
            new = parts.get(2).map(|s| parse_range(s)).unwrap_or(1);
            file.hunks.push(Hunk { lines: Vec::new() });
        } else if let Some(h) = file.hunks.last_mut() {
            let (kind, text) = match line.chars().next() {
                Some('+') => (LineKind::Added, &line[1..]),
                Some('-') => (LineKind::Removed, &line[1..]),
                Some(' ') => (LineKind::Context, &line[1..]),
                Some('\\') => continue,
                None => (LineKind::Context, ""),
                _ => continue,
            };
            let dl = match kind {
                LineKind::Added => {
                    file.additions += 1;
                    new += 1;
                    DLine { kind, old: None, new: Some(new - 1), text: text.into() }
                }
                LineKind::Removed => {
                    file.deletions += 1;
                    old += 1;
                    DLine { kind, old: Some(old - 1), new: None, text: text.into() }
                }
                LineKind::Context => {
                    old += 1;
                    new += 1;
                    DLine { kind, old: Some(old - 1), new: Some(new - 1), text: text.into() }
                }
            };
            h.lines.push(dl);
        }
    }
    files
}

/// The file a walkthrough item names: the exact path, or else one that ends with it.
pub fn find_file<'a>(files: &'a [FilePatch], path: &str) -> Option<&'a FilePatch> {
    files.iter().find(|f| f.path == path).or_else(|| files.iter().find(|f| f.path.ends_with(path)))
}

/// Where a walkthrough item's lines (new-file line numbers) sit in the PR's diff.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    /// At least one of the lines is added or changed by the PR.
    Changed,
    /// Inside a hunk, but only on unchanged lines around a change.
    Context,
    /// The PR changes the file, but not near these lines: no hunk shows them.
    OutsideHunks,
    /// The PR doesn't change the file at all.
    FileNotInDiff,
}

impl Anchor {
    /// Whether the diff shows these lines, so the reviewer can comment on them here and on
    /// GitHub (which takes line comments only on lines a hunk shows).
    pub fn in_diff(self) -> bool {
        matches!(self, Anchor::Changed | Anchor::Context)
    }

    pub fn label(self) -> &'static str {
        match self {
            Anchor::Changed => "on changed lines",
            Anchor::Context => "on unchanged lines next to a change",
            Anchor::OutsideHunks => "outside the diff",
            Anchor::FileNotInDiff => "in a file the PR doesn't change",
        }
    }
}

/// Where `start..=end` of `path` sits in the diff.
pub fn anchor(files: &[FilePatch], path: &str, start: usize, end: usize) -> Anchor {
    let Some(file) = find_file(files, path) else { return Anchor::FileNotInDiff };
    let (lo, hi) = (start.min(end), start.max(end));
    let shown: Vec<&DLine> =
        file.hunks.iter().flat_map(|h| &h.lines).filter(|l| l.new.is_some_and(|n| n >= lo && n <= hi)).collect();
    if shown.is_empty() {
        Anchor::OutsideHunks
    } else if shown.iter().any(|l| l.kind == LineKind::Added) {
        Anchor::Changed
    } else {
        Anchor::Context
    }
}

/// The diff lines around `start..=end` (new-file line numbers), at most `max` lines.
pub fn snippet(files: &[FilePatch], path: &str, start: usize, end: usize, ctx: usize, max: usize) -> Vec<DLine> {
    let Some(file) = find_file(files, path) else {
        return Vec::new();
    };
    let lo = start.saturating_sub(ctx);
    let hi = end.max(start) + ctx;
    let mut out = Vec::new();
    for h in &file.hunks {
        // A removed line sits before the next new line; use that for position.
        let mut next_new: Vec<usize> = vec![0; h.lines.len()];
        let mut upcoming = usize::MAX;
        for (i, l) in h.lines.iter().enumerate().rev() {
            if let Some(n) = l.new {
                upcoming = n;
            }
            next_new[i] = l.new.unwrap_or(upcoming);
        }
        for (i, l) in h.lines.iter().enumerate() {
            let pos = next_new[i];
            if pos >= lo && pos <= hi {
                out.push(l.clone());
            }
        }
    }
    if out.len() > max {
        out.truncate(max);
    }
    out
}

/// The last `n` lines of one hunk as GitHub gives it with a review comment (its
/// `diff_hunk`: the `@@` header, then the lines up to the commented one). These are the
/// lines GitHub shows above the comment.
pub fn hunk_tail(hunk: &str, n: usize) -> Vec<DLine> {
    let patch = format!("diff --git a/f b/f\n{hunk}");
    let mut lines: Vec<DLine> = parse(&patch).into_iter().flat_map(|f| f.hunks).flat_map(|h| h.lines).collect();
    lines.drain(..lines.len().saturating_sub(n));
    lines
}

/// A one-file, one-hunk patch holding `lines`, so a snippet can be drawn by the diff view
/// (with syntax highlighting) like any other diff.
pub fn mini_patch(path: &str, lines: &[DLine]) -> String {
    let old_start = lines.iter().find_map(|l| l.old).unwrap_or(1);
    let new_start = lines.iter().find_map(|l| l.new).unwrap_or(1);
    let old_count = lines.iter().filter(|l| l.kind != LineKind::Added).count();
    let new_count = lines.iter().filter(|l| l.kind != LineKind::Removed).count();
    let mut out = format!(
        "diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n@@ -{old_start},{old_count} +{new_start},{new_count} @@\n"
    );
    for l in lines {
        out.push(match l.kind {
            LineKind::Added => '+',
            LineKind::Removed => '-',
            LineKind::Context => ' ',
        });
        out.push_str(&l.text);
        out.push('\n');
    }
    out
}

/// The code of lines `start..=end` of one side of a file, as far as the diff shows them.
/// `modified` picks the new side, otherwise the old one.
pub fn lines_text(files: &[FilePatch], path: &str, modified: bool, start: usize, end: usize) -> String {
    let (lo, hi) = (start.min(end), start.max(end));
    let Some(file) = files.iter().find(|f| f.path == path) else { return String::new() };
    let mut out = Vec::new();
    for l in file.hunks.iter().flat_map(|h| &h.lines) {
        let n = if modified { l.new } else { l.old };
        if n.is_some_and(|n| n >= lo && n <= hi) {
            out.push(l.text.as_str());
        }
    }
    out.join("\n")
}

/// One side of a file's diff lines, in order: (line number, text).
fn side_lines(files: &[FilePatch], path: &str, modified: bool) -> Vec<Vec<(usize, String)>> {
    let Some(file) = files.iter().find(|f| f.path == path) else { return Vec::new() };
    file.hunks
        .iter()
        .map(|h| {
            h.lines.iter().filter_map(|l| (if modified { l.new } else { l.old }).map(|n| (n, l.text.clone()))).collect()
        })
        .collect()
}

/// The lines a text selection spans, found by matching its text around `line` (the line
/// where + was pressed). The diff view reports a dragged text selection only as that one
/// line; a drag over line numbers reports the whole range itself. The selection is matched
/// against the rows as the unified view draws them, deleted and added lines together, and
/// then against one side's lines alone (as the split view draws them). The answer is the
/// lines of `line`'s side that the matched rows hold.
pub fn selection_lines(
    files: &[FilePatch],
    path: &str,
    modified: bool,
    line: usize,
    selected: &str,
) -> Option<(usize, usize)> {
    let sel: Vec<&str> = selected.trim_end_matches('\n').split('\n').collect();
    let k = sel.len();
    if k < 2 {
        return None;
    }
    let file = files.iter().find(|f| f.path == path)?;
    let side = |l: &DLine| if modified { l.new } else { l.old };
    let matches = |w: &[&DLine]| {
        w[0].text.ends_with(sel[0]) && w[k - 1].text.starts_with(sel[k - 1]) && (1..k - 1).all(|i| w[i].text == sel[i])
    };
    let unified = file.hunks.iter().map(|h| h.lines.iter().collect::<Vec<_>>());
    let one_side = file.hunks.iter().map(|h| h.lines.iter().filter(|l| side(l).is_some()).collect::<Vec<_>>());
    for rows in unified.chain(one_side) {
        let Some(at) = rows.iter().position(|l| side(l) == Some(line)) else { continue };
        for s in at.saturating_sub(k - 1)..=at {
            let Some(w) = rows.get(s..s + k) else { break };
            if matches(w) {
                let mut ns = w.iter().filter_map(|l| side(l));
                let first = ns.next()?;
                return Some((first, ns.next_back().unwrap_or(first)));
            }
        }
    }
    None
}

/// Whether every line of `start..=end` is in the same hunk. GitHub takes line comments
/// only there.
pub fn in_one_hunk(files: &[FilePatch], path: &str, modified: bool, start: usize, end: usize) -> bool {
    let (lo, hi) = (start.min(end), start.max(end));
    side_lines(files, path, modified).iter().any(|h| (lo..=hi).all(|n| h.iter().any(|(m, _)| *m == n)))
}

/// The lines of one side between two picked rows that may sit on different sides, as
/// when a drag in the unified view starts on a deleted line and ends on an added one.
/// `from` and `to` are (modified side?, line number). Both on that side: the range
/// between them. Otherwise None when the rows aren't in one hunk of the file or no line
/// of that side lies between them.
pub fn span_on_side(
    files: &[FilePatch],
    path: &str,
    from: (bool, usize),
    to: (bool, usize),
    modified: bool,
) -> Option<(usize, usize)> {
    if from.0 == modified && to.0 == modified {
        return Some((from.1.min(to.1), from.1.max(to.1)));
    }
    let file = files.iter().find(|f| f.path == path)?;
    let number = |l: &DLine, m: bool| if m { l.new } else { l.old };
    file.hunks.iter().find_map(|h| {
        let row = |(m, n): (bool, usize)| h.lines.iter().position(|l| number(l, m) == Some(n));
        let (a, b) = (row(from)?, row(to)?);
        let rows = &h.lines[a.min(b)..=a.max(b)];
        let mut on_side = rows.iter().filter_map(|l| number(l, modified));
        let first = on_side.next()?;
        Some((first, on_side.next_back().unwrap_or(first)))
    })
}

/// Where text highlighted outside a diff (say, a code block in the Overview) sits in the
/// diff: the file and the new side's lines it covers, when exactly one place in one hunk
/// matches. Blank lines and the whitespace around each line don't count, so a quote that
/// was re-indented still matches; the first and last lines may be cut short, as a drag
/// that starts or ends mid-line leaves them. Too little text to tell code from prose
/// matches nothing.
pub fn locate_code(files: &[FilePatch], selected: &str) -> Option<(String, usize, usize)> {
    let sel: Vec<&str> = selected.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let k = sel.len();
    if sel.iter().map(|l| l.len()).sum::<usize>() < 12 {
        return None;
    }
    let matches = |w: &[(usize, &str)]| match k {
        // One line: the whole line, or a good part of it.
        1 => w[0].1 == sel[0] || (sel[0].len() >= 20 && w[0].1.contains(sel[0])),
        _ => w[0].1.ends_with(sel[0]) && w[k - 1].1.starts_with(sel[k - 1]) && (1..k - 1).all(|i| w[i].1 == sel[i]),
    };
    let mut found = None;
    for f in files {
        for h in &f.hunks {
            let rows: Vec<(usize, &str)> = h
                .lines
                .iter()
                .filter_map(|l| l.new.map(|n| (n, l.text.trim())))
                .filter(|(_, t)| !t.is_empty())
                .collect();
            for w in rows.windows(k).filter(|w| matches(w)) {
                if found.is_some() {
                    return None;
                }
                found = Some((f.path.clone(), w[0].0, w[k - 1].0));
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATCH: &str = "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -10,3 +10,4 @@\n fn a() {\n-    old();\n+    new();\n+    more();\n }\n";

    #[test]
    fn a_snippet_round_trips_through_a_mini_patch() {
        let files = parse(PATCH);
        let lines = snippet(&files, "src/a.rs", 11, 12, 1, 40);
        let again = parse(&mini_patch("src/a.rs", &lines));
        assert_eq!(again[0].hunks[0].lines.len(), lines.len());
        assert_eq!((again[0].additions, again[0].deletions), (2, 1));
        assert_eq!(again[0].hunks[0].lines[0].new, Some(10));
    }

    #[test]
    fn a_review_comments_hunk_ends_at_the_commented_line() {
        let hunk = "@@ -10,3 +10,4 @@ fn a() {\n fn a() {\n-    old();\n+    new();\n+    more();";
        let tail = hunk_tail(hunk, 2);
        assert_eq!(tail.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["    new();", "    more();"]);
        assert_eq!((tail[1].kind, tail[1].new), (LineKind::Added, Some(12)));
        assert_eq!(hunk_tail(hunk, 10).len(), 4, "the whole hunk when it is short");
        assert!(hunk_tail("", 4).is_empty());
    }

    #[test]
    fn finds_the_lines_a_text_selection_spans() {
        let files = parse(PATCH);
        // Dragged from inside line 11 to inside line 12, + pressed on 12 (or on 11).
        assert_eq!(selection_lines(&files, "src/a.rs", true, 12, "new();\n    mo"), Some((11, 12)));
        assert_eq!(selection_lines(&files, "src/a.rs", true, 11, "new();\n    mo"), Some((11, 12)));
        assert_eq!(selection_lines(&files, "src/a.rs", true, 12, "new();"), None, "one line");
        assert_eq!(selection_lines(&files, "src/a.rs", true, 12, "nothing\nlike it"), None);
        // A selection that starts on a deleted line: the added lines it reaches.
        assert_eq!(selection_lines(&files, "src/a.rs", true, 12, "old();\n    new();\n    mo"), Some((11, 12)));
        // From a context line, across the deleted one.
        assert_eq!(selection_lines(&files, "src/a.rs", true, 11, "{\n    old();\n    ne"), Some((10, 11)));
    }

    #[test]
    fn a_drag_across_sides_maps_onto_one_side() {
        let files = parse(PATCH);
        // Unified rows: 10/10 ` fn a() {`, old 11 `-old();`, new 11, new 12, 12/13 ` }`.
        // From the deleted line down to new line 12: the new side's 11-12.
        assert_eq!(span_on_side(&files, "src/a.rs", (false, 11), (true, 12), true), Some((11, 12)));
        // From the context line above down to the deleted line, on the old side.
        assert_eq!(span_on_side(&files, "src/a.rs", (true, 10), (false, 11), false), Some((10, 11)));
        // Same side works too, in either direction.
        assert_eq!(span_on_side(&files, "src/a.rs", (true, 13), (true, 11), true), Some((11, 13)));
        assert_eq!(span_on_side(&files, "src/a.rs", (false, 11), (true, 99), true), None);
    }

    #[test]
    fn comments_stay_within_one_hunk() {
        let two = format!("{PATCH}@@ -40,1 +41,1 @@\n-x\n+y\n");
        let files = parse(&two);
        assert!(in_one_hunk(&files, "src/a.rs", true, 10, 13));
        assert!(!in_one_hunk(&files, "src/a.rs", true, 13, 41));
        assert!(!in_one_hunk(&files, "src/a.rs", true, 14, 14), "not in the diff");
        assert!(in_one_hunk(&files, "src/a.rs", false, 40, 40));
    }

    #[test]
    fn tells_whether_an_anchor_is_on_the_diff() {
        // New side of src/a.rs: 10 context, 11-12 added, 13 context. rules.json only loses a line.
        let patch = format!(
            "{PATCH}diff --git a/web/rules.json b/web/rules.json\n--- a/web/rules.json\n+++ b/web/rules.json\n@@ -5,3 +5,2 @@\n a\n-b\n c\n"
        );
        let files = parse(&patch);
        assert_eq!(anchor(&files, "src/a.rs", 11, 11), Anchor::Changed);
        assert_eq!(anchor(&files, "src/a.rs", 13, 9), Anchor::Changed, "a range that takes in a change");
        assert_eq!(anchor(&files, "src/a.rs", 10, 10), Anchor::Context);
        assert_eq!(anchor(&files, "src/a.rs", 14, 40), Anchor::OutsideHunks);
        assert_eq!(anchor(&files, "a.rs", 12, 12), Anchor::Changed, "a path given without its folder");
        // A change that only deletes lines: the lines around it are where to comment.
        assert_eq!(anchor(&files, "web/rules.json", 6, 6), Anchor::Context);
        assert_eq!(anchor(&files, "router/index.tsx", 4, 4), Anchor::FileNotInDiff);
        assert!(Anchor::Context.in_diff());
        assert!(!Anchor::OutsideHunks.in_diff() && !Anchor::FileNotInDiff.in_diff());
    }

    #[test]
    fn an_exact_path_wins_over_a_longer_one_ending_with_it() {
        let patch = "diff --git a/x/a.rs b/x/a.rs\n--- a/x/a.rs\n+++ b/x/a.rs\n@@ -1,1 +1,1 @@\n-p\n+q\ndiff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,1 +1,1 @@\n-r\n+s\n";
        let files = parse(patch);
        assert_eq!(find_file(&files, "a.rs").map(|f| f.path.as_str()), Some("a.rs"));
        assert_eq!(find_file(&files, "x/a.rs").map(|f| f.path.as_str()), Some("x/a.rs"));
    }

    #[test]
    fn reads_the_code_of_selected_lines() {
        let files = parse(PATCH);
        assert_eq!(lines_text(&files, "src/a.rs", true, 12, 11), "    new();\n    more();");
        assert_eq!(lines_text(&files, "src/a.rs", false, 11, 11), "    old();");
        assert_eq!(lines_text(&files, "nope.rs", true, 1, 2), "");
    }

    #[test]
    fn finds_code_quoted_outside_the_diff() {
        let files = parse(PATCH);
        // A code block that re-indents lines 11-12 of the new side.
        assert_eq!(locate_code(&files, "new();\nmore();\n"), Some(("src/a.rs".into(), 11, 12)));
        // A drag that starts and ends mid-line, across the context line.
        assert_eq!(locate_code(&files, "a() {\n    new();\n    mo"), Some(("src/a.rs".into(), 10, 12)));
        // One short line is too little to tell code from prose.
        assert_eq!(locate_code(&files, "    more();  "), None);
        let long = "diff --git a/b.rs b/b.rs\n--- a/b.rs\n+++ b/b.rs\n@@ -1,1 +1,2 @@\n x\n+let total = items.iter().sum::<u32>();\n";
        let files = parse(long);
        assert_eq!(locate_code(&files, "let total = items.iter().sum::<u32>();"), Some(("b.rs".into(), 2, 2)));
        assert_eq!(locate_code(&files, "items.iter().sum::<u32>()"), Some(("b.rs".into(), 2, 2)), "part of a line");
        // Deleted lines aren't on the new side, and prose matches nothing.
        assert_eq!(locate_code(&parse(PATCH), "old();\nnew();"), None);
        assert_eq!(locate_code(&files, "This PR adds a total to the summary."), None);
        // Two places match: no telling which one was meant.
        let twice = format!("{long}@@ -9,1 +10,2 @@\n y\n+let total = items.iter().sum::<u32>();\n");
        assert_eq!(locate_code(&parse(&twice), "let total = items.iter().sum::<u32>();"), None);
    }
}
