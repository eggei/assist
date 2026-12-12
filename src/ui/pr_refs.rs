//! PR numbers in Claude's answers, drawn as links (see `crate::pr_refs` and
//! `app::pr_refs`): hovering one shows "#123 · title", with its author and state, and a
//! click opens it in assist when assist lists it, otherwise on GitHub.

use gpui_kit::component::text::TextView;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::v_flex;
use gpui_kit::*;

use super::theme::*;
use crate::app::{Lookup, PrRefs, PrSummary};
use crate::pr_refs::PrRef;

/// Gives the links in `view` the PR tooltip and click. Links to anything but a PR show
/// where they go and open in the browser, as before. `here` is the chat's repo
/// (`owner/name`), whose PRs go by their number alone.
pub(super) fn pr_links(view: TextView, here: &str) -> TextView {
    let here = here.to_string();
    // Cmd-click opens it on GitHub even when assist lists it.
    view.on_link_click(|url, e, _, cx| if e.modifiers().platform { cx.open_url(url) } else { PrRefs::open(url, cx) })
        .link_tooltip(move |url, window, cx| {
            let Some(pr) = PrRef::from_url(url) else { return Tooltip::new(url.clone()).build(window, cx) };
            // Hovering is what asks gh about a PR assist doesn't list, once.
            PrRefs::lookup(&pr, true, cx);
            let here = here.clone();
            Tooltip::element(move |_, cx| pr_tip(&pr, &here, cx)).build(window, cx)
        })
}

/// The hover card's lines: "#123 · 5th of 11" (its place in its stack, when assist knows
/// it), the title, "by author · state", and where its review stands.
pub(super) fn tip_lines(pr: &PrRef, here: &str, lookup: &Lookup) -> TipLines {
    let name = pr.label(here);
    match lookup {
        Lookup::Loading => TipLines { head: name, title: "Loading…".into(), ..Default::default() },
        Lookup::Failed => TipLines { head: name, title: "Couldn't load its title".into(), ..Default::default() },
        Lookup::Found(PrSummary { title, author, state, place, review }) => {
            let by = if author.is_empty() { state.clone() } else { format!("by {author} · {state}") };
            let head = match place {
                Some(place) => format!("{name} · {place}"),
                None => name,
            };
            TipLines { head, title: title.clone(), by: Some(by), review: review.clone() }
        }
    }
}

#[derive(Debug, Default, PartialEq)]
pub(super) struct TipLines {
    pub head: String,
    pub title: String,
    pub by: Option<String>,
    pub review: Option<String>,
}

fn pr_tip(pr: &PrRef, here: &str, cx: &mut App) -> impl IntoElement + use<> {
    let p = Pal::new(cx);
    let lines = tip_lines(pr, here, &PrRefs::lookup(pr, false, cx));
    let listed = lines.review.is_some();
    v_flex()
        .max_w(px(380.))
        .py_1()
        .gap(px(6.))
        .child(div().text_xs().text_color(p.muted).child(lines.head))
        .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(p.fg).child(lines.title))
        .children(lines.by.map(|b| div().text_xs().text_color(p.muted).child(b)))
        .children(lines.review.map(|r| div().text_xs().text_color(p.body).child(r)))
        .child(div().text_xs().text_color(p.faint).child(if listed {
            "Click opens it here · ⌘-click on GitHub"
        } else {
            "Click opens it on GitHub"
        }))
}

#[cfg(test)]
mod tests {
    use super::{Lookup, PrRef, PrSummary, TipLines, tip_lines};

    #[test]
    fn the_hover_card_names_the_pr_its_place_and_its_review() {
        let pr = PrRef { repo: "acme/shop".into(), number: 12 };
        assert_eq!(
            tip_lines(&pr, "acme/shop", &Lookup::Loading),
            TipLines { head: "#12".into(), title: "Loading…".into(), ..Default::default() }
        );
        let found = |place: Option<&str>, review: Option<&str>| {
            Lookup::Found(PrSummary {
                title: "Fix it".into(),
                author: "ann".into(),
                state: "Open".into(),
                place: place.map(String::from),
                review: review.map(String::from),
            })
        };
        assert_eq!(
            tip_lines(&pr, "acme/shop", &found(None, None)),
            TipLines { head: "#12".into(), title: "Fix it".into(), by: Some("by ann · Open".into()), review: None }
        );
        assert_eq!(tip_lines(&pr, "other/repo", &found(None, None)).head, "acme/shop#12");
        let stacked = tip_lines(&pr, "acme/shop", &found(Some("5th of 11"), Some("Reviewed, no findings")));
        assert_eq!(stacked.head, "#12 · 5th of 11");
        assert_eq!(stacked.review.as_deref(), Some("Reviewed, no findings"));
    }
}
