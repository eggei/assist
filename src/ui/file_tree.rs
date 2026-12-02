//! The Files tab's list of changed files, laid out as a folder tree the way Zed's project
//! panel does it: folders first, then files, each alphabetical; a folder whose only child is
//! one folder shares its row with it (`app/javascript/router`).

use std::collections::{BTreeMap, HashSet};

/// One visible line of the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Row {
    /// How many folders up the line is nested.
    pub depth: usize,
    pub kind: RowKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum RowKind {
    /// A folder, or a chain of folders folded into one row.
    Dir {
        /// The full path of the deepest folder in the row. Folding state is kept under it.
        path: String,
        /// What the row reads: `router`, or `app/javascript/router` for a folded chain.
        label: String,
        expanded: bool,
        /// Every file under the folder, as indexes into the paths given to [`rows`].
        files: Vec<usize>,
    },
    File {
        /// Index into the paths given to [`rows`].
        index: usize,
        name: String,
    },
}

#[derive(Default)]
struct Node {
    dirs: BTreeMap<String, Node>,
    files: Vec<(String, usize)>,
}

impl Node {
    fn all_files(&self, out: &mut Vec<usize>) {
        for d in self.dirs.values() {
            d.all_files(out);
        }
        out.extend(self.files.iter().map(|(_, i)| *i));
    }
}

/// Case-insensitive, with the exact name breaking ties so the order is always the same.
fn order(name: &str) -> (String, &str) {
    (name.to_lowercase(), name)
}

/// The rows to draw for these file paths, skipping what is inside a folder in `collapsed`
/// (keyed by the folder's full path, as in [`RowKind::Dir::path`]).
pub(super) fn rows<S: AsRef<str>>(paths: &[S], collapsed: &HashSet<String>) -> Vec<Row> {
    let mut root = Node::default();
    for (index, path) in paths.iter().enumerate() {
        let path = path.as_ref();
        let mut parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        let name = parts.pop().unwrap_or(path);
        let mut node = &mut root;
        for part in parts {
            node = node.dirs.entry(part.to_string()).or_default();
        }
        node.files.push((name.to_string(), index));
    }
    let mut out = Vec::new();
    flatten(&root, 0, "", collapsed, &mut out);
    out
}

fn flatten(node: &Node, depth: usize, prefix: &str, collapsed: &HashSet<String>, out: &mut Vec<Row>) {
    let mut dirs: Vec<(&String, &Node)> = node.dirs.iter().collect();
    dirs.sort_by(|a, b| order(a.0).cmp(&order(b.0)));
    for (name, mut dir) in dirs {
        let mut label = name.clone();
        // Fold a folder holding nothing but one folder into the same row.
        while dir.files.is_empty() && dir.dirs.len() == 1 {
            let (child_name, child) = dir.dirs.iter().next().expect("one folder");
            label = format!("{label}/{child_name}");
            dir = child;
        }
        let path = if prefix.is_empty() { label.clone() } else { format!("{prefix}/{label}") };
        let expanded = !collapsed.contains(&path);
        let mut files = Vec::new();
        dir.all_files(&mut files);
        out.push(Row { depth, kind: RowKind::Dir { path: path.clone(), label, expanded, files } });
        if expanded {
            flatten(dir, depth + 1, &path, collapsed, out);
        }
    }
    let mut files: Vec<&(String, usize)> = node.files.iter().collect();
    files.sort_by(|a, b| order(&a.0).cmp(&order(&b.0)));
    for (name, index) in files {
        out.push(Row { depth, kind: RowKind::File { index: *index, name: name.clone() } });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tree as text: two spaces per level, folders marked with their state.
    fn draw(paths: &[&str], collapsed: &[&str]) -> Vec<String> {
        let collapsed: HashSet<String> = collapsed.iter().map(|s| s.to_string()).collect();
        rows(paths, &collapsed)
            .into_iter()
            .map(|r| {
                let pad = "  ".repeat(r.depth);
                match r.kind {
                    RowKind::Dir { label, expanded, .. } => {
                        format!("{pad}{} {label}", if expanded { "v" } else { ">" })
                    }
                    RowKind::File { name, .. } => format!("{pad}{name}"),
                }
            })
            .collect()
    }

    #[test]
    fn nests_by_path_with_folders_first_then_files() {
        let paths = ["src/main.rs", "README.md", "src/ui/view.rs", "src/app.rs", "Cargo.toml", "docs/a.md"];
        assert_eq!(
            draw(&paths, &[]),
            ["v docs", "  a.md", "v src", "  v ui", "    view.rs", "  app.rs", "  main.rs", "Cargo.toml", "README.md",]
        );
    }

    #[test]
    fn sorts_case_insensitively() {
        let paths = ["b.rs", "A.rs", "a2.rs", "Zeta/x", "alpha/y"];
        assert_eq!(draw(&paths, &[]), ["v alpha", "  y", "v Zeta", "  x", "A.rs", "a2.rs", "b.rs"]);
    }

    #[test]
    fn folds_chains_of_single_folders() {
        let paths = ["app/javascript/router/index.ts", "app/javascript/router/routes.ts"];
        assert_eq!(draw(&paths, &[]), ["v app/javascript/router", "  index.ts", "  routes.ts"]);
    }

    #[test]
    fn stops_folding_where_a_folder_has_more_than_one_child() {
        let paths = ["app/javascript/router/index.ts", "app/javascript/store/index.ts", "app/models/user.rb"];
        assert_eq!(
            draw(&paths, &[]),
            [
                "v app",
                "  v javascript",
                "    v router",
                "      index.ts",
                "    v store",
                "      index.ts",
                "  v models",
                "    user.rb",
            ]
        );
        // A folder holding a file and a folder doesn't fold either.
        assert_eq!(draw(&["a/b/c.rs", "a/d.rs"], &[]), ["v a", "  v b", "    c.rs", "  d.rs"]);
        // Folding resumes further down.
        assert_eq!(draw(&["a/x.rs", "a/b/c/d.rs"], &[]), ["v a", "  v b/c", "    d.rs", "  x.rs"]);
    }

    #[test]
    fn collapsed_folders_hide_their_contents_but_list_their_files() {
        let paths = ["src/ui/a.rs", "src/ui/deep/b.rs", "src/c.rs", "top.rs"];
        assert_eq!(draw(&paths, &["src/ui"]), ["v src", "  > ui", "  c.rs", "top.rs"]);
        let collapsed: HashSet<String> = ["src/ui".to_string()].into();
        let ui = rows(&paths, &collapsed)
            .into_iter()
            .find_map(|r| match r.kind {
                RowKind::Dir { path, mut files, .. } if path == "src/ui" => {
                    files.sort();
                    Some(files)
                }
                _ => None,
            })
            .expect("ui row");
        assert_eq!(ui, [0, 1]);
        assert_eq!(draw(&paths, &["src"]), ["> src", "top.rs"]);
    }

    #[test]
    fn a_folded_chain_collapses_under_its_full_path() {
        let paths = ["app/javascript/router/index.ts", "lib/x.rs"];
        let r = rows(&paths, &HashSet::new());
        assert!(matches!(&r[0].kind, RowKind::Dir { path, .. } if path == "app/javascript/router"));
        assert_eq!(draw(&paths, &["app/javascript/router"]), ["> app/javascript/router", "v lib", "  x.rs"]);
    }

    #[test]
    fn file_rows_point_back_at_their_path() {
        let paths = ["z/b.rs", "a.rs"];
        let indexes: Vec<usize> = rows(&paths, &HashSet::new())
            .into_iter()
            .filter_map(|r| match r.kind {
                RowKind::File { index, .. } => Some(index),
                RowKind::Dir { .. } => None,
            })
            .collect();
        assert_eq!(indexes, [0, 1]);
    }

    #[test]
    fn a_file_and_a_folder_can_share_a_name() {
        // A file replaced by a folder shows up as both in one diff.
        assert_eq!(draw(&["a", "a/b.rs"], &[]), ["v a", "  b.rs", "a"]);
    }
}
