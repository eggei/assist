//! The composer and your draft review comments, drawn under the lines they belong to in
//! Files and in walkthrough snippets. Both diffs build them here, so they look and act the same.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{Diff, DiffDecoration, DiffLineRange, DiffSide, DiffState};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::theme::*;
use crate::app::{Composer, ComposerPlace, Workspace};
use crate::model::*;
use crate::source::{PrComment, Thread};

pub(super) fn side(lines: &LineRef) -> DiffSide {
    if lines.modified { DiffSide::Modified } else { DiffSide::Original }
}

pub(super) fn range(lines: &LineRef) -> DiffLineRange {
    DiffLineRange::new(lines.path.clone(), side(lines), lines.start, lines.end)
}

/// Wraps a diff so + can read what was picked in it: the selection as each press begins
/// and ends, the rows a drag crossed, and a drag that began on +.
pub(super) fn pick_area(
    ws: &WeakEntity<Workspace>,
    key: &str,
    place: ComposerPlace,
    state: &Entity<DiffState>,
    area: Stateful<Div>,
    diff: Diff,
) -> Stateful<Div> {
    let (w_down, s_down, w_taken, w_up, s_up) = (ws.clone(), state.clone(), ws.clone(), ws.clone(), state.clone());
    let (w_hover, s_hover, key) = (ws.clone(), state.clone(), key.to_string());
    area.capture_any_mouse_down(move |e, _, cx| {
        let _ = w_down.update(cx, |ws, cx| ws.diff_pressed(&s_down, e.position.y, cx));
    })
    .on_any_mouse_down(move |_, _, cx| {
        let _ = w_taken.update(cx, |ws, _| ws.diff_press_taken());
    })
    .capture_any_mouse_up(move |e, window, cx| {
        let _ = w_up.update(cx, |ws, cx| ws.diff_released(&key, &place, &s_up, e.position.y, window, cx));
    })
    .child(diff.on_line_hover(move |at, _, cx| {
        let _ = w_hover.update(cx, |ws, cx| ws.hover_row(&s_hover, at, cx));
    }))
}

/// Line backgrounds: the composer's lines in the accent color, draft comments' lines faintly.
pub(super) fn decorations(p: &Pal, composer: Option<&LineRef>, drafts: &[DraftComment]) -> Vec<DiffDecoration> {
    let on_lines = drafts.iter().filter(|d| !d.lines.is_file() && d.reply_to.is_none());
    let mut out: Vec<DiffDecoration> =
        on_lines.map(|d| DiffDecoration::new(range(&d.lines)).with_background(p.yellow.opacity(0.10))).collect();
    if let Some(l) = composer.filter(|l| !l.is_file()) {
        out.push(DiffDecoration::new(range(l)).with_background(p.accent.opacity(0.18)));
    }
    out
}

/// What opens under lines you pick: write a review comment or ask the review session.
pub(super) fn composer_card(p: &Pal, ws: &WeakEntity<Workspace>, c: &Composer) -> AnyElement {
    let (w_add, w_ask, w_close, w_cc) = (ws.clone(), ws.clone(), ws.clone(), ws.clone());
    let blocked = c.blocked.is_some();
    let enter_adds = c.enter_adds();
    v_flex()
        .id("composer")
        .mx_2()
        .my_1()
        .p_2()
        .gap_2()
        .rounded(px(6.))
        .border_1()
        .border_color(p.border)
        .bg(p.elevated)
        .child(
            h_flex()
                .gap_2()
                .text_xs()
                .child(div().flex_1().text_color(p.muted).child(if c.editing.is_some() {
                    format!("Editing your comment on {}", c.lines.place())
                } else if c.lines.is_file() {
                    format!("Comment on the whole file {}", c.lines.place())
                } else {
                    c.lines.place()
                }))
                .child(Button::new("composer-close").icon(gpui_kit::assets::IconName::X).xsmall().ghost().tooltip("Close").on_click(
                    move |_, window, cx| {
                        w_close.update(cx, |ws, cx| ws.close_composer(window, cx)).ok();
                    },
                )),
        )
        .child(Textarea::new(&c.input))
        .when_some(c.blocked.clone().filter(|_| !c.own), |d, why| d.child(div().text_xs().text_color(p.yellow).child(why)))
        .child(
            h_flex()
                .gap_1()
                // Your own PR has no Review tab to send review comments from.
                .when(!c.own || c.editing.is_some(), |d| d.child(
                    Button::new("composer-add")
                        .label(if c.editing.is_some() { "Update comment" } else { "Add review comment" })
                        .xsmall()
                        .primary()
                        .disabled(blocked)
                        .tooltip("Goes on your pending review on GitHub (only you see it) and out with your review")
                        .when(enter_adds, |b| b.child(fixed_keycap("enter")))
                        .on_click(move |_, window, cx| {
                            w_add.update(cx, |ws, cx| ws.composer_add_comment(window, cx)).ok();
                        }),
                ))
                .when(c.editing.is_none(), |d| {
                    d.child(
                        Button::new("composer-ask")
                            .label("Ask the session")
                            .xsmall()
                            .ghost()
                            .tooltip("Sends the text and these lines to the review session on the right")
                            .when(!enter_adds, |b| b.child(fixed_keycap("enter")))
                            .on_click(move |_, window, cx| {
                                w_ask.update(cx, |ws, cx| ws.composer_ask(window, cx)).ok();
                            }),
                    )
                    .child(
                        Button::new("composer-claude-code")
                            .icon(gpui_kit::assets::IconName::SquareTerminal)
                            .label("Ask in Claude Code")
                            .xsmall()
                            .ghost()
                            .tooltip("Asks in Claude Code in your terminal, with these lines: the same session, with your skills and tools")
                            .on_click(move |_, window, cx| {
                                w_cc.update(cx, |ws, cx| ws.composer_ask_in_claude_code(window, cx)).ok();
                            }),
                    )
                }),
        )
        .into_any_element()
}

/// A thread GitHub has on a whole file, under the file's header in Files: who said what.
/// Replying happens in the Overview's Conversation.
pub(super) fn file_thread(p: &Pal, t: &Thread) -> AnyElement {
    let note = |c: &PrComment| {
        v_flex()
            .gap_0p5()
            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(p.fg).child(c.author.clone()))
            .child(TextView::markdown(sid(format!("file-note-{}", c.id)), c.body.clone()).selectable(true))
    };
    v_flex()
        .id(sid(format!("file-thread-{}", t.root.id)))
        .mx_2()
        .my_1()
        .p_2()
        .gap_2()
        .rounded(px(4.))
        .border_l_2()
        .border_color(p.border)
        .bg(p.elevated)
        .when(t.resolved, |d| d.child(state("resolved", p.muted)))
        .child(note(&t.root))
        .children(t.replies.iter().map(|r| note(r).pl_3()))
        .into_any_element()
}

/// Where a draft comment stands with GitHub: on your pending review there, not there yet,
/// or refused (and why).
pub(super) fn sync_state(p: &Pal, d: &DraftComment) -> (Div, Option<Div>) {
    if !d.error.is_empty() {
        let why = div().text_xs().text_color(p.red).child(format!("Not on GitHub: {}", short(&d.error, 300)));
        return (state("not on GitHub", p.red), Some(why));
    }
    if d.needs_push() { (state("saving", p.muted), None) } else { (state("pending", p.yellow), None) }
}

/// A review comment on your pending review, waiting to go out with it. A reply can't be
/// edited here (it isn't on the diff's lines), only removed.
pub(super) fn draft_card(
    p: &Pal,
    ws: &WeakEntity<Workspace>,
    key: &str,
    d: &DraftComment,
    place: ComposerPlace,
    show_place: bool,
) -> AnyElement {
    let (w_edit, w_rm) = (ws.clone(), ws.clone());
    let (k_edit, id_edit, k_rm, id_rm) = (key.to_string(), d.id.clone(), key.to_string(), d.id.clone());
    let (badge, why) = sync_state(p, d);
    let what = match (&d.reply_to, d.lines.is_file()) {
        (Some(_), _) => format!("Your {}", d.place().replacen("Reply", "reply", 1)),
        (None, true) if show_place => format!("Your comment on the file {}", d.lines.place()),
        (None, true) => "Your comment on the file".to_string(),
        (None, false) if show_place => format!("Your comment on {}", d.lines.place()),
        (None, false) => "Your comment".to_string(),
    };
    v_flex()
        .id(sid(format!("draft-{}", d.id)))
        .mx_2()
        .my_1()
        .p_2()
        .gap_1()
        .rounded(px(4.))
        .border_l_2()
        .border_color(p.yellow)
        .bg(p.elevated)
        .child(
            h_flex()
                .gap_2()
                .text_xs()
                .child(badge)
                .child(div().flex_1().min_w_0().truncate().text_color(p.muted).child(what))
                .when(d.reply_to.is_none(), |r| {
                    r.child(Button::new(sid(format!("draft-edit-{}", d.id))).label("Edit").xsmall().ghost().on_click(
                        move |_, window, cx| {
                            w_edit
                                .update(cx, |ws, cx| {
                                    ws.edit_draft_comment(&k_edit, &id_edit, place.clone(), window, cx)
                                })
                                .ok();
                        },
                    ))
                })
                .child(Button::new(sid(format!("draft-rm-{}", d.id))).label("Remove").xsmall().ghost().on_click(
                    move |_, window, cx| {
                        w_rm.update(cx, |ws, cx| ws.remove_draft_comment(&k_rm, &id_rm, window, cx)).ok();
                    },
                )),
        )
        .child(TextView::markdown(sid(format!("draft-body-{}", d.id)), d.body.clone()).selectable(true))
        .when_some(why, |c, w| c.child(w))
        .into_any_element()
}
