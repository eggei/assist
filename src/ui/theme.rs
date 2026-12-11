//! Colors and small building blocks shared by every view.

use gpui_kit::component::{ActiveTheme as _, Colorize as _};
use gpui_kit::*;

use crate::model::*;

#[derive(Clone, Copy)]
pub(super) struct Pal {
    pub bg: Hsla,
    pub panel: Hsla,
    pub elevated: Hsla,
    pub border: Hsla,
    pub fg: Hsla,
    pub muted: Hsla,
    /// The third text level, below `muted`: counts, timestamps, separators.
    pub faint: Hsla,
    /// Near-white in dark mode, near-black in light mode. Only for gpui-kit's primary
    /// buttons and a few state markers, never as decoration.
    pub accent: Hsla,
    pub red: Hsla,
    pub green: Hsla,
    pub yellow: Hsla,
    pub blue: Hsla,
    pub hover: Hsla,
    pub selected: Hsla,
    /// Behind every find match, and behind the current one.
    pub find: Hsla,
    pub find_current: Hsla,
    /// Body text: a step of a list, the detail of a finding. Between `fg` and `muted`.
    pub body: Hsla,
    /// A PR number that opens that PR.
    pub link: Hsla,
}

impl Pal {
    pub fn new(cx: &App) -> Self {
        let t = cx.theme();
        Self {
            bg: t.background,
            panel: t.sidebar,
            elevated: t.secondary,
            border: t.border,
            fg: t.foreground,
            muted: t.muted_foreground,
            faint: t.muted_foreground.opacity(0.7),
            accent: t.primary,
            red: t.red,
            green: t.green,
            yellow: t.yellow,
            blue: t.blue,
            hover: t.list_hover,
            selected: t.list_active,
            find: t.yellow.opacity(0.3),
            find_current: t.yellow.mix(t.red, 0.5).opacity(0.6),
            body: if t.is_dark() { rgb(0xc4c4c9).into() } else { t.foreground.mix(t.muted_foreground, 0.75) },
            link: t.link,
        }
    }
}

/// The dark palette from the design (Figma "Inverted pyramid · in a stack · v2"): a
/// near-black window, a slightly lighter sidebar, title bar and review session, quiet
/// borders, three text levels and one link blue. Applied over gpui-kit's dark theme each
/// time the appearance syncs, because a sync reloads the theme's own colors. Light mode
/// keeps gpui-kit's colors, with only the link blue made to match.
pub(crate) fn apply_palette(cx: &mut App) {
    gpui_kit::component::Theme::update(cx, |t| {
        if !t.is_dark() {
            t.link = rgb(0x2f6fd6).into();
            t.link_hover = t.link;
            return;
        }
        let c = |hex: u32| -> Hsla { rgb(hex).into() };
        let (bg, panel, field, border) = (c(0x161618), c(0x1b1b1e), c(0x242428), c(0x2c2c31));
        let (fg, muted) = (c(0xededef), c(0x94949b));
        let (popup, hover, active) = (c(0x1f1f23), c(0x222226), c(0x26262b));
        t.background = bg;
        t.foreground = fg;
        t.muted_foreground = muted;
        t.border = border;
        t.window_border = c(0x34343a);
        t.sidebar = panel;
        t.sidebar_border = border;
        t.sidebar_foreground = fg;
        t.title_bar = panel;
        t.title_bar_border = border;
        t.tab_bar = bg;
        t.tab = bg;
        t.tab_active = bg;
        t.tab_active_foreground = fg;
        t.tab_foreground = muted;
        t.status_bar = panel;
        t.status_bar_border = border;
        t.secondary = field;
        t.secondary_hover = c(0x2a2a2f);
        t.secondary_active = c(0x2e2e34);
        t.secondary_foreground = fg;
        t.muted = field;
        t.input = border;
        t.colors.list = bg;
        t.list_hover = hover;
        t.list_active = active;
        t.list_active_border = active;
        t.list_even = bg;
        t.list_head = panel;
        t.popover = popup;
        t.popover_foreground = fg;
        t.accent = c(0x2e2e34);
        t.accent_foreground = fg;
        t.primary = fg;
        t.primary_hover = c(0xffffff);
        t.primary_active = c(0xd9d9dc);
        t.primary_foreground = bg;
        t.button_primary = fg;
        t.button_primary_hover = c(0xffffff);
        t.button_primary_active = c(0xd9d9dc);
        t.button_primary_foreground = bg;
        t.link = c(0x7aa7f0);
        t.link_hover = c(0x9bbdf4);
        t.link_active = c(0x7aa7f0);
        t.red = c(0xec6a6a);
        t.danger = t.red;
        t.green = c(0x5fb87a);
        t.success = t.green;
        t.yellow = c(0xe2b35c);
        t.warning = t.yellow;
        t.blue = c(0x7aa7f0);
        t.scrollbar_thumb = c(0x34343a);
        t.scrollbar_thumb_hover = c(0x44444b);
    });
}

/// Text the reader can select and copy (Cmd-C). Plain `div().child(text)` can't be selected.
pub(super) fn sel(id: impl Into<String>, text: impl Into<SharedString>) -> gpui_kit::base::SelectableText {
    gpui_kit::base::SelectableText::new(ElementId::Name(id.into().into()), text)
}

pub(super) fn sid(s: impl Into<String>) -> SharedString {
    SharedString::from(s.into())
}

pub(super) fn short(s: &str, n: usize) -> String {
    let s = s.trim().replace('\n', " ");
    if s.chars().count() > n { format!("{}…", s.chars().take(n).collect::<String>()) } else { s }
}

pub(super) fn kind_color(p: &Pal, kind: ItemKind) -> Hsla {
    match kind {
        ItemKind::Issue => p.red,
        ItemKind::Risk => p.yellow,
        ItemKind::Question => p.blue,
        // Steps and notes are not a state, so they get no color.
        ItemKind::Step | ItemKind::Note => p.muted,
    }
}

/// The item kind as a word to show: "Issue", "Risk", "Question", "Step", "Note".
pub(super) fn kind_word(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Issue => "Issue",
        ItemKind::Risk => "Risk",
        ItemKind::Question => "Question",
        ItemKind::Step => "Step",
        ItemKind::Note => "Note",
    }
}

/// A state as a short colored word, with no background and no padding. Show one only
/// when the state isn't the default.
pub(super) fn state(text: impl Into<SharedString>, color: Hsla) -> Div {
    div().flex_none().text_xs().font_weight(FontWeight::MEDIUM).text_color(color).child(text.into())
}

/// A section heading. Callers pass sentence-case text.
pub(super) fn heading(p: &Pal, text: impl Into<SharedString>) -> Div {
    div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(p.fg).child(text.into())
}

/// One part of a [`meta_line`]: plain text, or text with its own color and weight.
pub(super) enum Part {
    Plain(String),
    Marked(String, Hsla, FontWeight),
}

/// One line of parts joined with " · ", the separators in `faint`. It is a single run of
/// text, so the line truncates as a whole. The parent sets the base color and size.
pub(super) fn meta_line(p: &Pal, parts: Vec<Part>) -> StyledText {
    let mut text = String::new();
    let mut marks = Vec::new();
    for (i, part) in parts.into_iter().enumerate() {
        if i > 0 {
            let start = text.len();
            text.push_str(" · ");
            marks.push((start..text.len(), HighlightStyle { color: Some(p.faint), ..Default::default() }));
        }
        match part {
            Part::Plain(s) => text.push_str(&s),
            Part::Marked(s, color, weight) => {
                let start = text.len();
                text.push_str(&s);
                marks.push((
                    start..text.len(),
                    HighlightStyle { color: Some(color), font_weight: Some(weight), ..Default::default() },
                ));
            }
        }
    }
    StyledText::new(text).with_highlights(marks)
}

/// A pill-shaped label. Kept only for the development-only prompt feedback feature
/// (`feedback.rs` and the "guided" marker in the prompt editor), which is removed before
/// release. Everything else shows state with [`state`].
pub(super) fn chip(text: impl Into<SharedString>, color: Hsla) -> Div {
    div().px_1p5().rounded(px(3.)).text_xs().text_color(color).bg(color.opacity(0.12)).child(text.into())
}

pub(super) fn repo_header(p: &Pal, name: &str) -> Div {
    div().px_3().pt_3().pb_1().text_xs().text_color(p.muted).font_weight(FontWeight::SEMIBOLD).child(name.to_string())
}

/// The keys of a button's shortcut, after its label, e.g. "⌘↵". Small and in the button's
/// own text color, faded, so it reads like a muted label whatever the button's variant
/// (on a primary button a muted gray would be hard to read). Give it the keys as
/// [`Combo::symbols`](crate::shortcuts::Combo::symbols) writes them; [`fixed_keycap`] and
/// `Workspace::keycap` do that for you.
pub(super) fn keycap(symbols: impl Into<SharedString>) -> Div {
    let symbols = symbols.into();
    let name = format!("keys-{symbols}");
    div()
        .debug_selector(move || name)
        .flex_none()
        .text_xs()
        .font_weight(FontWeight::NORMAL)
        .opacity(0.55)
        .child(symbols)
}

/// [`keycap`] for one of assist's fixed keys, written as GPUI's keymap writes it
/// (`cmd-g`, `escape`, `enter`).
pub(super) fn fixed_keycap(keys: &str) -> Div {
    keycap(crate::shortcuts::Combo::parse(keys).map(|c| c.symbols()).unwrap_or_else(|_| keys.to_string()))
}

/// The old small label. Kept only for the development-only prompt feedback feature
/// (`feedback.rs`), which is removed before release. Everything else uses [`heading`].
pub(super) fn section_label(p: &Pal, text: &'static str) -> Div {
    div().text_xs().text_color(p.muted).font_weight(FontWeight::SEMIBOLD).child(text)
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::text::TextView;
    use gpui_kit::component::v_flex;
    use gpui_kit::{
        AppContext as _, Context, FocusHandle, InteractiveElement as _, IntoElement, Modifiers, MouseButton,
        ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, TestAppContext, VisualTestContext,
        Window, div, point, px,
    };

    use super::sel;

    /// Text laid out the way the PR view does it: in a scrolling column, inside a card that
    /// reacts to clicks, under the app's root (which mounts the selection layer).
    struct Card(FocusHandle);

    impl Render for Card {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            // Like the workspace: focusable, so Cmd-C has a path to the root's copy handler.
            v_flex().id("col").track_focus(&self.0).size_full().overflow_y_scroll().child(
                v_flex()
                    .id("card")
                    .w(px(400.))
                    .on_click(|_, _, _| {})
                    .child(div().h(px(30.)).child(sel("plain", "alpha beta")))
                    .child(div().h(px(60.)).child(TextView::markdown("md", "gamma delta").selectable(true))),
            )
        }
    }

    fn drag(cx: &mut VisualTestContext, y: f32) -> String {
        cx.simulate_mouse_down(point(px(1.), px(y)), MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(point(px(390.), px(y)), Some(MouseButton::Left), Modifiers::default());
        cx.simulate_mouse_up(point(px(390.), px(y)), MouseButton::Left, Modifiers::default());
        cx.update(|window, cx| {
            let _ = window.draw(cx);
            gpui_kit::base::TextSelection::selected_text(window, cx).to_string()
        })
    }

    #[gpui::test]
    fn text_in_cards_can_be_selected(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let window = cx.add_window(|window, cx| {
            let view = cx.new(|cx| Card(cx.focus_handle()));
            let focus = view.read(cx).0.clone();
            window.focus(&focus, cx);
            gpui_kit::base::Root::new(view, window, cx)
        });
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        assert_eq!(drag(cx, 12.), "alpha beta");
        // Cmd-C on macOS, Ctrl-C elsewhere.
        cx.simulate_keystrokes("secondary-c");
        assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("alpha beta"));
        assert!(drag(cx, 42.).contains("gamma delta"));
    }
}
