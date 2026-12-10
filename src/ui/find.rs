//! The find bar, and the pieces the panes draw their text with so find matches show in it:
//! selectable text, Markdown views and diffs.

use gpui_kit::base::SelectableText;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{DiffLinePosition, DiffSide, DiffSpanHighlight, DiffState};
use gpui_kit::component::input::Input;
use gpui_kit::component::text::{RangeHighlight, TextView, TextViewState};
use gpui_kit::component::{Sizable as _, h_flex};
use gpui_kit::*;

use super::theme::*;
use crate::app::{MdView, Pane, Workspace};
use crate::diff::{DLine, LineKind};

/// Scrolls the container behind `handle` until `line` (in window coordinates) is in view.
pub(super) fn reveal_in(handle: ScrollHandle) -> impl Fn(Bounds<Pixels>, &mut Window, &mut App) + 'static {
    move |line, window, _| {
        let view = handle.bounds();
        // Some room around the match, so it isn't drawn against the edge.
        let margin = px(48.);
        let mut offset = handle.offset();
        if line.top() < view.top() {
            offset.y += view.top() - line.top() + margin;
        } else if line.bottom() > view.bottom() {
            offset.y -= line.bottom() - view.bottom() + margin;
        } else {
            return;
        }
        let max = handle.max_offset().y;
        offset.y = if offset.y > px(0.) {
            px(0.)
        } else if offset.y < -max {
            -max
        } else {
            offset.y
        };
        handle.set_offset(offset);
        window.on_next_frame(|window, _| window.refresh());
    }
}

/// Where a diff line is, and the key its text is searched under.
fn diff_line(prefix: &str, path: &str, l: &DLine) -> Option<(DiffLinePosition, String)> {
    let (side, line, tag) = match l.kind {
        LineKind::Removed => (DiffSide::Original, l.old?, 'o'),
        _ => (DiffSide::Modified, l.new?, 'm'),
    };
    Some((DiffLinePosition::new(path.to_string(), side, line), format!("{prefix}|{path}|{tag}|{line}")))
}

impl Workspace {
    pub(super) fn render_find_bar(&self, p: &Pal, pane: Pane, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.finder.is_open(pane) {
            return None;
        }
        let label = self.finder.label();
        let none = label.is_some() && !self.finder.has_results();
        Some(
            h_flex()
                .px_2()
                .py_1()
                .gap_1()
                .border_b_1()
                .border_color(p.border)
                .bg(p.panel)
                .child(div().flex_1().min_w_0().child(Input::new(&self.finder.input).small()))
                .child(
                    div()
                        .flex_none()
                        .min_w(px(64.))
                        .text_xs()
                        .text_color(if none { p.red } else { p.muted })
                        .child(label.unwrap_or_default()),
                )
                .child(
                    Button::new("find-prev")
                        .icon(gpui_kit::assets::IconName::ChevronUp)
                        .xsmall()
                        .ghost()
                        .tooltip("Previous match (Shift+Enter, Cmd+Shift+G)")
                        .child(fixed_keycap("shift-cmd-g"))
                        .on_click(cx.listener(|this, _, _, cx| this.find_step(false, cx))),
                )
                .child(
                    Button::new("find-next")
                        .icon(gpui_kit::assets::IconName::ChevronDown)
                        .xsmall()
                        .ghost()
                        .tooltip("Next match (Enter, Cmd+G)")
                        .child(fixed_keycap("cmd-g"))
                        .on_click(cx.listener(|this, _, _, cx| this.find_step(true, cx))),
                )
                .child(
                    Button::new("find-close")
                        .icon(gpui_kit::assets::IconName::X)
                        .xsmall()
                        .ghost()
                        .tooltip("Close (Esc)")
                        .child(fixed_keycap("escape"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_find(window, cx);
                        })),
                )
                .into_any_element(),
        )
    }

    /// Like [`sel`], with the find matches in it highlighted, scrolling `scroll` to the
    /// current one when it is new.
    pub(super) fn find_sel(
        &mut self,
        p: &Pal,
        pane: Pane,
        scroll: &ScrollHandle,
        id: String,
        text: impl Into<SharedString>,
    ) -> SelectableText {
        let text: SharedString = text.into();
        let hits = self.finder.text(pane, &id, &text);
        let reveal = self.finder.take_reveal(pane, &id);
        let mut el = sel(id, text);
        if !hits.is_empty() {
            el = el.highlights(hits.into_iter().map(|(r, current)| {
                let bg = if current { p.find_current } else { p.find };
                (r, HighlightStyle { background_color: Some(bg), ..Default::default() })
            }));
        }
        if let Some(r) = reveal {
            el = el.reveal_range(r).on_reveal(reveal_in(scroll.clone()));
        }
        el
    }

    /// A selectable Markdown view of `text`, with the find matches in it highlighted,
    /// scrolling `scroll` to the current one when it is new.
    pub(super) fn md_view(
        &mut self,
        p: &Pal,
        pane: Pane,
        scroll: &ScrollHandle,
        id: SharedString,
        text: &str,
        cx: &mut Context<Self>,
    ) -> TextView {
        self.md_view_in(p, pane, scroll, id, text, None, cx)
    }

    /// Like [`Self::md_view`], for Claude's answers in a chat about a PR of `repo`
    /// (`owner/name`): PR numbers in it are links that show the PR's title on hover and
    /// open it in assist when it's listed (see `pr_refs`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn md_view_with_prs(
        &mut self,
        p: &Pal,
        pane: Pane,
        scroll: &ScrollHandle,
        id: SharedString,
        text: &str,
        repo: &str,
        cx: &mut Context<Self>,
    ) -> TextView {
        super::pr_refs::pr_links(self.md_view_in(p, pane, scroll, id, text, Some(repo), cx), repo)
    }

    #[allow(clippy::too_many_arguments)]
    fn md_view_in(
        &mut self,
        p: &Pal,
        pane: Pane,
        scroll: &ScrollHandle,
        id: SharedString,
        text: &str,
        repo: Option<&str>,
        cx: &mut Context<Self>,
    ) -> TextView {
        // The view keeps its parsed Markdown: only a changed text is linked and parsed again.
        let shown = |text: &str| match repo {
            Some(repo) => crate::pr_refs::link(text, repo),
            None => text.to_string(),
        };
        let f = &mut self.finder;
        f.md_used.insert(id.clone());
        let view = f.md.entry(id.clone()).or_insert_with(|| MdView {
            state: cx.new(|cx| TextViewState::markdown(&shown(text), cx)),
            text: text.to_string(),
            pane,
            applied: Vec::new(),
        });
        if view.text != text {
            view.text = text.to_string();
            let shown = shown(text);
            view.state.update(cx, |s, cx| s.set_text(&shown, cx));
        }
        let state = view.state.clone();
        let hits = if f.is_open(pane) {
            let rendered = state.read(cx).rendered_text();
            f.text(pane, &id, rendered.as_str())
        } else {
            Vec::new()
        };
        let reveal = f.take_reveal(pane, &id);
        let view = f.md.get_mut(&id).expect("inserted above");
        if view.applied != hits {
            let marks: Vec<RangeHighlight> = hits
                .iter()
                .map(|(r, current)| RangeHighlight::new(r.clone(), if *current { p.find_current } else { p.find }))
                .collect();
            state.update(cx, |s, cx| {
                if marks.is_empty() {
                    s.clear_range_highlights(cx);
                } else if let Err(e) = s.set_range_highlights(marks, cx) {
                    log::debug!("find highlights in {id}: {e:?}");
                }
            });
            view.applied = hits;
        }
        if let Some(r) = reveal {
            state.update(cx, |s, cx| {
                let _ = s.reveal_range(r, cx);
            });
        }
        TextView::new(&state).selectable(true).on_reveal(reveal_in(scroll.clone()))
    }

    /// Find highlights for the PR's diff in the Files tab, scrolling it to the current match
    /// when it is new.
    pub(super) fn find_in_diff(&mut self, p: &Pal, key: &str, cx: &mut Context<Self>) -> Vec<DiffSpanHighlight> {
        let f = &mut self.finder;
        let Some(d) = self.diffs.get(key).filter(|_| f.is_open(Pane::Main)) else { return Vec::new() };
        let mut spans = Vec::new();
        let mut reveal = None;
        for file in &d.files {
            for l in file.hunks.iter().flat_map(|h| &h.lines) {
                let Some((pos, k)) = diff_line("d", &file.path, l) else { continue };
                spans.extend(line_spans(p, f.text(Pane::Main, &k, &l.text), &pos, l));
                if f.take_reveal(Pane::Main, &k).is_some() {
                    reveal = Some(pos);
                }
            }
        }
        if let Some(pos) = reveal {
            if let Some(t) = self.sticky_headers.get(key) {
                t.borrow_mut().jumped_to_path(d.state.read(cx).files(), pos.path());
            }
            d.state.update(cx, |s, cx| s.scroll_to_line(pos, cx));
        }
        spans
    }

    /// Find highlights for a walkthrough item's snippet (the `ix`th item), scrolling the
    /// walkthrough to it when it holds the current match.
    pub(super) fn find_in_snippet(
        &mut self,
        p: &Pal,
        key: &str,
        ix: usize,
        item: &crate::model::WalkItem,
        state: &Entity<DiffState>,
        cx: &mut Context<Self>,
    ) -> Vec<DiffSpanHighlight> {
        let f = &mut self.finder;
        let Some(d) = self.diffs.get(key).filter(|_| f.is_open(Pane::Main)) else { return Vec::new() };
        let Some(path) = d.files.iter().find(|f| f.path == item.file || f.path.ends_with(&item.file)).map(|f| &f.path)
        else {
            return Vec::new();
        };
        let mut spans = Vec::new();
        let mut reveal = None;
        for l in crate::app::snippet_lines(&d.files, item) {
            let Some((pos, k)) = diff_line(&format!("s|{}", item.id), path, &l) else { continue };
            spans.extend(line_spans(p, f.text(Pane::Main, &k, &l.text), &pos, &l));
            if f.take_reveal(Pane::Main, &k).is_some() {
                reveal = Some(pos);
            }
        }
        if let Some(pos) = reveal {
            // The summary line comes before the items.
            f.walk_scroll.scroll_to_item(ix + 1);
            state.update(cx, |s, cx| s.scroll_to_line(pos, cx));
        }
        spans
    }
}

/// Span highlights for a diff line's matches. A context line shows on both sides.
fn line_spans(
    p: &Pal,
    hits: Vec<(std::ops::Range<usize>, bool)>,
    pos: &DiffLinePosition,
    l: &DLine,
) -> Vec<DiffSpanHighlight> {
    let mut out = Vec::new();
    for (r, current) in hits {
        let bg = if current { p.find_current } else { p.find };
        out.push(DiffSpanHighlight::new(pos.clone(), r.clone()).with_background(bg));
        if let (LineKind::Context, Some(old)) = (l.kind, l.old) {
            let other = DiffLinePosition::new(pos.path().clone(), DiffSide::Original, old);
            out.push(DiffSpanHighlight::new(other, r).with_background(bg));
        }
    }
    out
}
