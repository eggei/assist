# UI sweep: the Refined direction

This is the spec for a visual sweep of assist's UI. It keeps every feature and every
interaction as it is and changes how the screens look and read: text hierarchy, color,
containers and copy. An agent should be able to do the whole sweep from this file.

Reference design: the frames "Revised · A1 · Understand" and "Revised · A2 · Walk through a
finding" on the "Concepts · three directions" page of the Figma file
<https://www.figma.com/design/CBdDgbWrrMmwXJ5KIZ1G5M/assist?node-id=37-827>. The Figma
frames are a direction, not a pixel spec. Where they show something the app doesn't have
(numbered steps with a "Submit" step, a suggested fix line), follow this file instead.

## Goal

A reviewer should see, on each screen, where they are, the one decision that matters and
the one action to take next. Everything else steps back.

## Rules

Every rule below comes from one question: does this element tell the reader something about
state, or guide them to the next action? If not, remove it.

1. **Color means state.** Red: an issue, a failure, changes requested. Yellow: a risk, a
   warning, something stale. Green: approved, passed, done. Blue: only for questions. Nothing
   else gets color. No tinted backgrounds or colored borders for decoration.
2. **The accent is not decoration.** `p.accent` is near-white in dark mode and near-black in
   light mode. Use it only through gpui-kit's `primary()` buttons, the active tab underline
   and the focus marker on the focused walkthrough item. Never as a tinted frame, a tinted
   background, a chat bubble, a link color or a label color.
3. **One primary button per screen.** Other buttons are ghost or outline. Danger stays
   danger.
4. **Headings are sentence case.** No uppercase labels (`VERDICT`, `NEEDS ATTENTION`,
   `FROM THE AUTHOR`). A section heading is `text_sm`, `SEMIBOLD`, `p.fg`.
5. **State is text, not pills.** Replace chips (colored pill backgrounds) with a short,
   colored, medium-weight word. Show a state only when it isn't the default. A PR that is
   simply waiting needs no label.
6. **Space and dividers separate content, not boxes.** Remove bordered cards that only group
   text (the verdict card, the "What this PR does" card, the author-notes box, the own-PR
   card). Keep borders only around things that are a different kind of object: code and
   diffs, text inputs, popovers and menus, and draft comments (which you edit or remove).
   Never put a box inside a box.
7. **The copy is about the reviewer's task, not how assist works.** No commit hashes, model
   names, "worktree", per-review cost or internal agent names in running text, except where
   noted below.
8. **No decorative glyphs.** Status glyphs (`○ ◌ ● ! ✓`) in the PR list go. Keep `▸`/`▾` on
   toggles and `↗` on in-app links that jump to a file.
9. **Icons only where they save reading** (Lucide, through `gpui_kit::assets::IconName`): a
   button that leaves the app (an external-link icon for GitHub, a terminal icon for Claude
   Code), icon-only controls everyone knows (refresh, previous/next, close) with a tooltip,
   and menu items. Never as decoration beside a label that already says it.

## Tokens (`src/ui/theme.rs`)

Change the shared helpers first; most of the sweep follows from them.

- `Pal`: keep every field. Add `faint: t.muted_foreground.opacity(0.7)` for the third text
  level (counts, timestamps, separators). Text levels are then `fg` (titles, headings,
  primary content), `muted` (body text that supports, meta lines) and `faint`.
- Replace `section_label` with `heading(p, text)`: `text_sm`, `FontWeight::SEMIBOLD`,
  `p.fg`, sentence case. Callers pass sentence-case text. `review_tab.rs` has its own
  `section_label`; remove it and use the shared one.
- Add `state(text, color) -> Div`: `text_xs`, `FontWeight::MEDIUM`, `text_color(color)`, no
  background, no padding. This replaces `chip` for status words.
- `chip`: delete it once no caller is left. If one caller really needs a pill (none should),
  keep it and say why in a comment.
- `repo_header`: drop `.to_uppercase()`. Keep it `text_xs`, `SEMIBOLD`, `p.muted`.
- `kind_color`: Issue `red`, Risk `yellow`, Question `blue`, Step `muted`, Note `muted`.
  Steps are not a state, so they lose the accent.

Spacing scale, applied across the views:

- Between sections of a pane: `gap_6` (24 px).
- Heading to its content: `gap_2` (8 px).
- Inside a list: `gap_1` to `gap_2`.
- Pane padding stays `p_4`. Readable text columns get `max_w(px(720.))` so paragraphs don't
  run the full width of a wide window.

Light and dark: the app follows the system appearance (`Theme::sync_system_appearance`). Use
only `Pal` fields and theme tokens, never hex colors, and check both appearances. The one
place hex colors live is `apply_palette` in `theme.rs`: it sets the theme's tokens to the
Figma palette ("In a stack · v2") after every appearance sync. Views still read `Pal`.

## Inverted pyramid (supersedes the Overview, PR header and session notes below)

The Overview reads top-down and every section is less essential than the one above it, so
you can stop at any point. Understanding comes first, then what to check, then the decision.
Figma: "In a stack · v2" (V1 one PR, V2 two PRs, V3 the whole stack) and its notes frame.

Overview order (`render_overview`):

1. In a stack: "What does the whole stack do?" with the stack's name and "N PRs into base"
   on the right, the goal (`stack_goal`), a strip with one segment per PR in merge order
   (this PR lit; others colored by their review), a position line with no PR numbers
   ("7th of 11 · builds on the 6 PRs below it · 4 PRs build on it"), and the PR list, top
   first, folded for stacks of more than 3.
2. "What's this PR's part?" (in a stack) or "What does this PR do?": the lede (`part`, or
   `overall` for older reviews), then "N to look at ↓ · reviewed <day>" and the primary
   "Start walkthrough · N steps ⌘2" button.
3. Back after new commits: "Since your review" (yellow rule) when a round might change your
   review, with how to look at it; otherwise one quiet line: "There has been some activity
   on the PR since you reviewed last, but none needs your attention."
4. "How does it work?" (`how`, steps with file:line that open the file), "What does it
   touch?" (`touches`: architecture, folders, services), "What needs a look?" (open
   findings, click opens the walkthrough item), "Should it merge?" (`merge`).
5. A divider, then folds: Conversation, Briefing, Activity.

Author notes are not shown: the review reads them and puts what matters in the fields above.

Header: the title, then one meta line "author · #n · head → base" (plus remote status and
"reviewed an older head"), and two icon buttons, refresh and GitHub, with their keys in the
tooltips. Re-review lives in the PR row's right-click menu (Re-review ⇧⌘R, Refresh ⌘R, Open
on GitHub ⇧⌘O, Copy link, Mark as unseen).

PR numbers in the Overview and session are links (`p.link`). Hovering one shows its number,
its place in the stack, its title, author and review state; a click opens it in assist,
⌘-click on GitHub.

PR list: a stack's header line uses the stack's short name (`stack_name`); a row's number
moves onto the meta line after the author; a "⇧↑ ⇧↓ move between PRs" hint sits at the
bottom.

Review session: suggested questions when the chat is empty (stack-aware for stacked PRs)
and a "⇧⌘C quotes a selection" hint under the composer.

## Area by area

### PR list (`src/ui/sidebar.rs`)

- Header: "Pull requests" stays as is. The mode toggle stays. Refresh stays.
- `section_header`: sentence case and no color. "NEEDS ATTENTION 3" becomes a muted
  "Needs attention" with the count in `faint`. Same for "Waiting for your review" and
  "Nothing new". The fold toggle reads "▸ Reviewed 4" / "▸ Approved 2" in sentence case.
- Stacks (`render_group`): remove the accent frame, the accent background and the "STACK"
  label. Draw a quiet header line instead, `text_xs` `muted`: "Stack · 3 PRs · on main".
  Indent the stack's rows by 12 px and give the group a 1 px left rule in `p.border`. The
  rows go from the top of the stack down to the PR on the base branch, without position
  numbers.
- Rows (`render_pr_row`):
  - Remove the glyph column. The row starts with the author's GitHub avatar, a 16 px
    circle on the title's line, then the PR number in `faint`, then the title. The lines
    under the title start past the avatar. Until the picture loads (and for branches,
    which have no GitHub login) the circle shows the author's initial in `muted` on a
    faint tint derived from the login. The tint tells people apart; it is not a state.
    The PR header and each comment show their author's avatar the same way.
  - Keep the bold title for unseen PRs.
  - The meta line stays `text_xs` `muted`, one line, joined with " · ". Color only the
    exceptional parts, as separate spans: changes requested, review failed, CI failing in
    `red`; approved and ready to merge in `green`; "N to look at" and new comments in `fg`
    with medium weight. "Not reviewed", "queued" and "all items handled" stay plain muted.
  - The attention line ("news") is `fg` medium, or `red` when CI failed, instead of
    `p.accent`.
  - The "Review" button on not-reviewed rows stays ghost xsmall.

### Title bar and status bar (`src/ui/mod.rs`)

No change, apart from using `faint` for the status bar separators if any are added. The
tokens assist's Claude runs used since launch stay in the status bar, with the breakdown on hover.

### PR header (`render_header` in `src/ui/pr_view.rs`)

- First row: the PR label (`#482`) in `muted`, the title `text_lg` `SEMIBOLD`, then the
  buttons. "GitHub ↗" becomes "Open on GitHub ↗", ghost.
- Meta line: `{author} wants to merge {branch} into {base}`, then the stack description and
  remote status. Remove `head {sha}` and the "GitHub" source word. Show "branch (git only)"
  only for git-only PRs.
- Replace the chips: remote status becomes `state(...)` (green when you approved, red when
  you requested changes, otherwise plain muted text); the stack description becomes plain
  muted text; "reviewed an older head" becomes a yellow `state`.
- The reviewing notice becomes "Reviewing. This usually takes a few minutes." in `muted`
  (no model name, no worktree).
- The failure line stays red.

### Tab bar (`render_center`)

- The active tab's underline uses `p.fg`, not `p.accent`. The active label is `fg` medium;
  inactive ones are `muted`.
- Number the tabs to show the order of the flow: "1 Overview", "2 Walkthrough", "3 Files",
  "4 Review". The number is a separate `faint` span. On your own PR (no Review tab) the
  numbers stop at 3.
- Counts stay, in `faint`, as a separate span after the label.
- Drop the panel background on the tab bar, so the header and tabs read as one block above
  the content. Keep the bottom border.

### Overview (`render_overview`)

Not reviewed yet:

- Replace the card with: a `muted` line "Not reviewed yet." and the primary "Review this PR"
  button. Remove the sentence about Review Assist reading the PR in a worktree.
- "DESCRIPTION" becomes the heading "Description", with no card around it.

Reviewed:

- The verdict block has no card and no "VERDICT" label. Order: the verdict text
  (`text_base`, line height 1.5, `fg`), then one meta line, then the primary button.
- The meta line replaces the stats row: "1 issue · 2 risks · 1 question · 7 files, +214 −131".
  The issue count is a red `state`, risks yellow, questions blue; the files part is muted.
  No dots. Separators are `faint`.
- The call-to-action button stays primary with the same labels. It is the only primary
  button on the Overview, so the own-PR card's buttons (below) must not also be primary when
  a review exists.
- Author notes (`render_author_notes`): remove the yellow background, the yellow border and
  the yellow uppercase label. Use the heading "From the author" and render the notes as a
  quote with a 2 px left rule in `p.border` and 12 px left padding.
- "WHAT THIS PR DOES" becomes the heading "What this PR does", with no card. Keep the
  "Author's title: …" line, muted.
- "CONVERSATION" becomes the heading "Conversation".
- The briefing toggle reads "▸ Briefing for the review session", muted.
- "ACTIVITY" becomes the heading "Activity". Each entry's status chip becomes a `state`:
  pending yellow, done green, rejected muted, failed red.
- The footer line becomes "Reviewed {date}". Remove the head SHA and the review cost.
- Put a 1 px divider (`p.border`) between the verdict block and the rest, and `gap_6`
  between sections.

### Your own PR / reviewed news (`src/ui/own.rs`)

- Remove the accent border and the accent background from both cards. The block becomes a
  section like any other: heading "What's new" or "Your PR", then its content.
- State and CI chips become `state` words next to the heading, colored as now.
- `primary()` stays only on the one action that matters most when there is news (for
  example "Fix with Opus" when CI failed, or merge). When the PR also has an Assist review,
  the Overview's walkthrough button is primary and these become outline or ghost. Use
  judgment and keep one primary per screen.

### Walkthrough (`render_walkthrough`, `render_item`, `render_folded_item`)

- The summary line stays (it explains the order). The stale chip becomes a yellow `state`.
- Items lose their card. Each item is a block separated from the next by a 1 px divider
  and `gap_4` of space. The focused item gets a 2 px left rule in `p.fg`; other items get a
  2 px transparent rule, so the text doesn't shift.
- Item header: the number in `faint`, the kind as a colored `state` word ("Issue",
  "Risk", "Question" colored; "Step" and "Note" muted), the title `SEMIBOLD`. "not in the
  diff" becomes a yellow `state`. The status chip ("resolved", "seen", "dismissed") becomes
  a muted `state`.
- The jump link: `{file}:{line} ↗` in the mono font, `muted`, `fg` and underlined on hover.
  Drop the words "jump to file" (the tooltip can say it). Keep the order reason after it in
  `faint`.
- The code snippet keeps its border (it is code).
- The answer box keeps `p.elevated` (it is a different speaker's content).
- Handled items: keep the reduced opacity and the strikethrough title.
- Folded items: no border, no panel background. One line with hover background:
  number, kind word at reduced opacity, struck-through title, status word, `▸`.

### Files (`render_files`)

- Comment counts in the tree lose the blue chip: plain `faint` numbers.
- The "selected" dot uses `p.fg` instead of `p.accent`.
- The item chip on findings shown in the file view (`chip(it.id, kind_color)`) becomes a
  colored `state` word with the id.

### Review tab (`src/ui/review_tab.rs`)

- "Your review" becomes a heading. "now: approved" becomes a `state` next to it, colored as
  now.
- "LINE COMMENTS · n" becomes the heading "Line comments" with the count in `faint`.
- Draft comment cards keep their border (you edit and remove them). The location link
  becomes muted mono text with `↗`, `fg` and underlined on hover, not accent.
- "written on an older commit" becomes a yellow `state`.
- "FINAL COMMENT" becomes the heading "Final comment".
- The submit buttons keep their variants (Approve primary, Request changes danger, Comment
  ghost).
- The footer becomes "Everything above goes out as one GitHub review." Remove the commit
  SHA. The yellow note about new commits stays.

### Draft comments and composer (`src/ui/comments.rs`)

- The composer card's border becomes `p.border`.
- "pending" becomes a yellow `state`.
- The line highlight for drafted lines (`p.accent.opacity(0.18)`) may stay: it marks state
  on the code.

### Review session (`src/ui/session.rs`)

- Header: "Review session" only. Remove the "{model} · escalates to Review Assist"
  subtitle.
- "Open in Claude Code" becomes outline (it is not the pane's main action). "Copy cmd"
  stays ghost.
- The empty state becomes: "Ask anything about this PR. It can also act on it, for example
  “approve with a short note” or “resolve W2”."
- User messages: the bubble background becomes `p.elevated` instead of
  `p.accent.opacity(0.18)`.
- Assistant messages: the speaker label reads "Assist" instead of the model label.
- Review Assist messages: remove the yellow border. The label reads "Review Assist" in
  `muted`, and the message gets a 2 px left rule in `p.border` to mark the different
  speaker.
- Proposed actions: the border becomes `p.border` for pending actions and stays red for
  failed ones. "Proposed action · needs your OK" stays. "Confirm" stays primary: inside the
  session pane it is the action to take.
- The busy line ("thinking…") becomes `muted` instead of yellow.

### Settings and the prompt editor (`src/ui/settings.rs`, `src/ui/prompt_editor.rs`)

- Uppercase section labels become sentence-case headings: "Reviews", "Values", and the
  prompt group names "Review", "Questions", "Your PRs".
- The "edited" and "unsaved" chips become `state` words (yellow and `fg`).
- The selected prompt's accent border becomes `p.fg`.
- The `{{var}}` names keep a distinct color, but use `p.blue` (or mono `fg`) instead of
  `p.accent`.

## Out of scope

- No new features, no removed features, no behavior or state changes. Click targets,
  keyboard shortcuts, scroll behavior, find highlighting and selection all keep working.
- No new dependencies.
- `src/ui/feedback.rs`, the "guided" chip and other parts of the inline prompt-feedback
  feature: leave them as they are. That feature is development-only and will be removed
  before release, so it doesn't get polished.
- `src/ui/find.rs` and `src/ui/images.rs`: no change, except where they call a helper that
  this sweep renames.
- Keep every `debug_selector` and element id; tests depend on them.
- Don't change the window layout, the panel widths or the tab set.

## Acceptance

- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` pass.
- `grep -rn "to_uppercase" src/ui` finds nothing.
- `grep -rn "chip(" src/ui` finds nothing outside the inline feedback feature, or each
  remaining use has a comment saying why.
- `grep -rn "p.accent" src/ui` finds only the uses allowed by rule 2 (active tab underline,
  focus marker, drafted-line highlight) and the feedback feature.
- No uppercase string literals are used as headings in `src/ui`.
- If you can run the app (`cargo run`), check the Overview, Walkthrough, Files, Review and
  the session pane in both light and dark appearance. If you can't, say so in the PR.
