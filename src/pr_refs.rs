//! Pull requests that Claude's answers refer to: `#123`, `owner/repo#123`, and bare GitHub
//! URLs of the chat's own repo's PRs. The chat draws each as a link to the PR (see
//! `app::pr_refs`), so hovering shows its title and a click opens it.

use std::ops::Range;

use markdown::mdast::Node;

/// A pull request on GitHub.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PrRef {
    /// `owner/name`.
    pub repo: String,
    pub number: u64,
}

impl PrRef {
    pub fn url(&self) -> String {
        format!("https://github.com/{}/pull/{}", self.repo, self.number)
    }

    /// The PR a GitHub PR URL points to: `https://github.com/owner/name/pull/123`, with
    /// nothing after the number but a slash. A link to a PR's files or to one comment isn't
    /// a link to the PR.
    pub fn from_url(url: &str) -> Option<PrRef> {
        let rest = url.strip_prefix("https://github.com/").or_else(|| url.strip_prefix("http://github.com/"))?;
        let rest = rest.strip_suffix('/').unwrap_or(rest);
        let mut parts = rest.split('/');
        let (owner, name, pull, number) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
        if parts.next().is_some() || pull != "pull" || !is_owner(owner) || !is_repo(name) {
            return None;
        }
        Some(PrRef { repo: format!("{owner}/{name}"), number: number_of(number)? })
    }

    /// How the chat names it: `#123` in `here`, the chat's repo, else `owner/name#123`.
    pub fn label(&self, here: &str) -> String {
        if self.repo == here { format!("#{}", self.number) } else { format!("{}#{}", self.repo, self.number) }
    }
}

/// A PR reference in Markdown text: the bytes it takes up, and the PR.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub range: Range<usize>,
    pub pr: PrRef,
}

/// The PR references in the Markdown `text` of a chat about a PR of `repo` (`owner/name`).
/// Code, headings, links and HTML are left alone, and so are hex colors (`#fff`,
/// `color: #333`) and words like `#123abc`. A bare URL counts when it's a PR of `repo`.
pub fn find(text: &str, repo: &str) -> Vec<Found> {
    let Ok(root) = markdown::to_mdast(text, &markdown::ParseOptions::gfm()) else { return Vec::new() };
    let mut out = Vec::new();
    walk(&root, text, repo, &mut out);
    out.sort_by_key(|f| f.range.start);
    out
}

/// `text` with each PR reference [`find`] finds made a Markdown link to the PR.
pub fn link(text: &str, repo: &str) -> String {
    let found = find(text, repo);
    if found.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len() + found.len() * 40);
    let mut at = 0;
    for f in found {
        out.push_str(&text[at..f.range.start]);
        out.push_str(&format!("[{}]({})", f.pr.label(repo), f.pr.url()));
        at = f.range.end;
    }
    out.push_str(&text[at..]);
    out
}

fn walk(node: &Node, text: &str, repo: &str, out: &mut Vec<Found>) {
    match node {
        Node::Text(_) => {
            if let Some(range) = span(node) {
                scan(text, range, repo, out);
            }
        }
        // A bare URL (GitHub makes it a link) of one of the repo's PRs.
        Node::Link(link) => {
            let Some(range) = span(node) else { return };
            let source = text[range.clone()].trim_start_matches('<').trim_end_matches('>');
            if source == link.url
                && let Some(pr) = PrRef::from_url(&link.url)
                && pr.repo == repo
            {
                out.push(Found { range, pr });
            }
        }
        Node::Heading(_)
        | Node::Code(_)
        | Node::InlineCode(_)
        | Node::Html(_)
        | Node::LinkReference(_)
        | Node::Image(_)
        | Node::ImageReference(_)
        | Node::Definition(_)
        | Node::FootnoteDefinition(_)
        | Node::Math(_)
        | Node::InlineMath(_) => {}
        _ => {
            for child in node.children().into_iter().flatten() {
                walk(child, text, repo, out);
            }
        }
    }
}

fn span(node: &Node) -> Option<Range<usize>> {
    let p = node.position()?;
    Some(p.start.offset..p.end.offset)
}

/// Finds `#123` and `owner/name#123` in a run of plain text at `range` of `text`.
fn scan(text: &str, range: Range<usize>, repo: &str, out: &mut Vec<Found>) {
    let bytes = text.as_bytes();
    for (i, _) in text[range.clone()].match_indices('#') {
        let hash = range.start + i;
        let digits = bytes[hash + 1..range.end].iter().take_while(|b| b.is_ascii_digit()).count();
        let end = hash + 1 + digits;
        if digits == 0 || digits > 9 || bytes[hash + 1] == b'0' {
            continue;
        }
        // `#123abc`, `#12_3`, `#1.5`: a word or a number, not a PR.
        let next = bytes.get(end).copied().filter(|_| end < range.end);
        let after = bytes.get(end + 1).copied().filter(|_| end + 1 < range.end);
        if next.is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_')
            || (next == Some(b'.') && after.is_some_and(|b| b.is_ascii_digit()))
        {
            continue;
        }
        let Ok(number) = text[hash + 1..end].parse::<u64>() else { continue };
        let before = &text[range.start..hash];
        let (start, pr_repo) = match before.chars().next_back() {
            // An escape (`\#1`) ends the text before it.
            None if text[..hash].ends_with('\\') => continue,
            None => (hash, repo.to_string()),
            Some(c) if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') => {
                let Some((start, named)) = named_repo(before) else { continue };
                (range.start + start, named)
            }
            // Escaped (`\#1`), an HTML entity (`&#35;`), a path or anchor (`a/#1`, `##1`).
            Some('\\' | '&' | '/' | '#' | '@') => continue,
            Some(_) => (hash, repo.to_string()),
        };
        if pr_repo == repo && start == hash && (!repo.contains('/') || looks_like_color(before, next)) {
            continue;
        }
        out.push(Found { range: start..end, pr: PrRef { repo: pr_repo, number } });
    }
}

/// The `owner/name` that `before` ends with, and where it starts, when it stands on its own
/// (not inside a path or a URL).
fn named_repo(before: &str) -> Option<(usize, String)> {
    let b = before.as_bytes();
    let name_start =
        b.iter().rposition(|c| !(c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))).map_or(0, |i| i + 1);
    if name_start == 0 || b[name_start - 1] != b'/' {
        return None;
    }
    let slash = name_start - 1;
    let owner_start = b[..slash].iter().rposition(|c| !(c.is_ascii_alphanumeric() || *c == b'-')).map_or(0, |i| i + 1);
    let (owner, name) = (&before[owner_start..slash], &before[name_start..]);
    if !is_owner(owner) || !is_repo(name) {
        return None;
    }
    if owner_start > 0
        && (b[owner_start - 1].is_ascii_alphanumeric()
            || matches!(b[owner_start - 1], b'.' | b'/' | b'_' | b'@' | b':'))
    {
        return None;
    }
    Some((owner_start, format!("{owner}/{name}")))
}

/// A bare `#333` that is a hex color: written after a CSS property or an attribute
/// (`color: #333`, `fill="#333"`), or followed by `;`.
fn looks_like_color(before: &str, next: Option<u8>) -> bool {
    if next == Some(b';') {
        return true;
    }
    let s = before.trim_end().trim_end_matches(['"', '\'']).trim_end();
    let Some(s) = s.strip_suffix(':').or_else(|| s.strip_suffix('=')) else { return false };
    let word = s.trim_end().rsplit(|c: char| c.is_whitespace() || c == '{' || c == ';').next().unwrap_or("");
    !word.is_empty() && word.chars().all(|c| c.is_ascii_lowercase() || c == '-')
}

fn is_owner(s: &str) -> bool {
    !s.is_empty() && s.len() <= 39 && !s.starts_with('-') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn is_repo(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && s != "."
        && s != ".."
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

fn number_of(s: &str) -> Option<u64> {
    (!s.is_empty() && s.len() <= 9 && !s.starts_with('0') && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: &str = "acme/shop";

    /// Each reference found, as `(the text it covers, repo#number)`.
    fn refs(text: &str) -> Vec<(String, String)> {
        find(text, HERE)
            .into_iter()
            .map(|f| (text[f.range].to_string(), format!("{}#{}", f.pr.repo, f.pr.number)))
            .collect()
    }

    fn one(text: &str, covers: &str, pr: &str) {
        assert_eq!(refs(text), vec![(covers.to_string(), pr.to_string())], "in {text:?}");
    }

    fn none(text: &str) {
        assert_eq!(refs(text), vec![], "in {text:?}");
    }

    #[test]
    fn finds_numbers_of_the_chats_repo() {
        one("#1234", "#1234", "acme/shop#1234");
        one("See #12 for the fix.", "#12", "acme/shop#12");
        assert_eq!(refs("Fixed in #7, not #8.").len(), 2);
        assert_eq!(refs("(#7) and [#8] and #9: and #10.").len(), 4);
        one("**#42** is next", "#42", "acme/shop#42");
        one("- stacked on #5\n", "#5", "acme/shop#5");
        one("> quoting #6", "#6", "acme/shop#6");
        one("Related: #456", "#456", "acme/shop#456");
    }

    #[test]
    fn finds_other_repos_by_name() {
        one("Needs other-org/api.v2#77 first", "other-org/api.v2#77", "other-org/api.v2#77");
        one("acme/shop#3", "acme/shop#3", "acme/shop#3");
        one("(see a-b/c_d#9)", "a-b/c_d#9", "a-b/c_d#9");
        none("https://example.com/a/b#12");
        none("path/to/owner/repo#12");
        none("me@host/repo#12");
    }

    #[test]
    fn finds_bare_urls_of_the_repos_prs() {
        let text = "Opened https://github.com/acme/shop/pull/88 today.";
        one(text, "https://github.com/acme/shop/pull/88", "acme/shop#88");
        one("<https://github.com/acme/shop/pull/88>", "<https://github.com/acme/shop/pull/88>", "acme/shop#88");
        // Another repo's PR, a PR's files and a named link stay as they are.
        none("https://github.com/other/repo/pull/88");
        none("https://github.com/acme/shop/pull/88/files");
        none("https://github.com/acme/shop/pull/88#issuecomment-1");
        none("[the fix](https://github.com/acme/shop/pull/88)");
    }

    #[test]
    fn leaves_code_headings_and_links_alone() {
        none("`#123`");
        none("```\nfixes #123\n```");
        none("    #123 indented code");
        none("# Title");
        none("## Changes in #123");
        none("#Title");
        none("[#12](https://example.com)");
        none("<div>\n#12\n</div>");
        assert_eq!(refs("`#1` but #2"), vec![("#2".into(), "acme/shop#2".into())]);
    }

    #[test]
    fn leaves_colors_and_words_alone() {
        none("#123abc");
        none("#fff");
        none("#1e1e1e");
        none("color: #333");
        none("background-color:#999999;");
        none("fill=\"#333\"");
        none("#333;");
        none("#0");
        none("#007");
        none("#12_3");
        none("v#12");
        none("#1.5");
        none("issue##12");
        none("\\#12");
        none("&#35;12");
        none("#1234567890");
    }

    #[test]
    fn needs_an_owner_for_a_bare_number() {
        assert_eq!(find("#12", "shop"), vec![], "a repo without a GitHub owner has no URL");
        assert_eq!(find("acme/shop#12", "shop").len(), 1);
    }

    #[test]
    fn links_each_reference() {
        assert_eq!(
            link("See #12 and a/b#3 and https://github.com/acme/shop/pull/4.", HERE),
            "See [#12](https://github.com/acme/shop/pull/12) and [a/b#3](https://github.com/a/b/pull/3) and \
             [#4](https://github.com/acme/shop/pull/4)."
        );
        assert_eq!(link("**#5**", HERE), "**[#5](https://github.com/acme/shop/pull/5)**");
        assert_eq!(link("nothing here, `#5`", HERE), "nothing here, `#5`");
        // Multi-byte text around a reference.
        assert_eq!(link("é #6 ü", HERE), "é [#6](https://github.com/acme/shop/pull/6) ü");
    }

    #[test]
    fn reads_pr_urls() {
        let pr = |repo: &str, number| Some(PrRef { repo: repo.into(), number });
        assert_eq!(PrRef::from_url("https://github.com/acme/shop/pull/12"), pr("acme/shop", 12));
        assert_eq!(PrRef::from_url("https://github.com/acme/shop/pull/12/"), pr("acme/shop", 12));
        assert_eq!(PrRef::from_url("https://github.com/acme/shop/issues/12"), None);
        assert_eq!(PrRef::from_url("https://github.com/acme/shop/pull/12/files"), None);
        assert_eq!(PrRef::from_url("https://gitlab.com/acme/shop/pull/12"), None);
        assert_eq!(PrRef::from_url("https://github.com/acme/shop/pull/x"), None);
        let r = PrRef { repo: "acme/shop".into(), number: 12 };
        assert_eq!(PrRef::from_url(&r.url()), Some(r.clone()));
        assert_eq!(r.label(HERE), "#12");
        assert_eq!(r.label("other/repo"), "acme/shop#12");
    }
}
