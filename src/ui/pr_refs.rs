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
    view.on_link_click(|url, _, _, cx| PrRefs::open(url, cx)).link_tooltip(move |url, window, cx| {
        let Some(pr) = PrRef::from_url(url) else { return Tooltip::new(url.clone()).build(window, cx) };
        // Hovering is what asks gh about a PR assist doesn't list, once.
        PrRefs::lookup(&pr, true, cx);
        let here = here.clone();
        Tooltip::element(move |_, cx| pr_tip(&pr, &here, cx)).build(window, cx)
    })
}

/// The tooltip's text: "#123 · title", then "by author · state" under it.
pub(super) fn tip_lines(pr: &PrRef, here: &str, lookup: &Lookup) -> (String, Option<String>) {
    let name = pr.label(here);
    match lookup {
        Lookup::Loading => (format!("{name} · Loading…"), None),
        Lookup::Failed => (format!("{name} · Couldn't load its title"), None),
        Lookup::Found(PrSummary { title, author, state }) => {
            let by = if author.is_empty() { state.clone() } else { format!("by {author} · {state}") };
            (format!("{name} · {title}"), Some(by))
        }
    }
}

fn pr_tip(pr: &PrRef, here: &str, cx: &mut App) -> impl IntoElement + use<> {
    let p = Pal::new(cx);
    let (head, by) = tip_lines(pr, here, &PrRefs::lookup(pr, false, cx));
    v_flex()
        .max_w(px(420.))
        .py_0p5()
        .child(div().child(head))
        .children(by.map(|b| div().text_xs().text_color(p.muted).child(b)))
}

#[cfg(test)]
mod tests {
    use super::{Lookup, PrRef, PrSummary, tip_lines};

    #[test]
    fn the_tooltip_names_the_pr_and_its_title() {
        let pr = PrRef { repo: "acme/shop".into(), number: 12 };
        assert_eq!(tip_lines(&pr, "acme/shop", &Lookup::Loading), ("#12 · Loading…".into(), None));
        let found = Lookup::Found(PrSummary { title: "Fix it".into(), author: "ann".into(), state: "Open".into() });
        assert_eq!(tip_lines(&pr, "acme/shop", &found), ("#12 · Fix it".into(), Some("by ann · Open".into())));
        assert_eq!(tip_lines(&pr, "other/repo", &found).0, "acme/shop#12 · Fix it");
    }
}
