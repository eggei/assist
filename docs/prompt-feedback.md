# Prompt feedback (development only)

A tool for tuning assist's prompts before release. It comes out once the default prompts are settled; see [Removing it](#removing-it).

## Using it

Every block of text an agent wrote has a small **feedback** link next to it: the verdict, the title and description, the author's notes, each walkthrough item, the briefing, and each answer in the review session chat.

1. Optionally, highlight the part of the block you mean. Pressing **feedback** keeps the highlight and quotes it. Without a highlight, the feedback is about the whole block.
2. Say what would be better there and why, then press **Send feedback**.
3. An improver run on the Review Assist model (`assist_model`) works out why the prompt led the agent to write that text, then does one of two things:
   - **apply**: it makes a small change (usually one bullet) to that prompt's *guidance*. The card under the block says what it changed and has **Undo**.
   - **hold**: the feedback looks like a one-off (this PR's facts, ordinary variance, too little to go on). It stays in the log, and every later improver run sees it, so a pattern across several pieces of feedback can still lead to a change.

Changes apply from the next run of that prompt. The current PR's text is never rewritten; re-review the PR to see the effect.

## Guidance

Guidance is kept apart from the prompt templates. It is a short Markdown list per prompt, appended after the template whenever the prompt is sent (`Config::render_prompt`). The templates themselves, and your edits to them in `config.toml`, stay untouched.

Open **Prompts**, pick Review Assist, Review session, Escalation or Advise, and switch to **Guidance**:

- the guidance as it is sent now, which you can edit by hand (**Save as new version**);
- **Versions**: every change, newest first, with what changed and why. **Restore** makes any earlier version current again, as a new version, so nothing is lost. `v0` is no guidance;
- **Feedback**: what you said about this prompt's answers, what the improver did, and its diagnosis of why the prompt produced the text.

A prompt that has guidance shows a **guided** chip in the list.

Everything is saved in `~/.assist/guidance.json` (or under `ASSIST_HOME`).

## Cost

Each piece of feedback costs one fresh improver run. It sees the prompt templates, the current guidance, the feedback log, the block and the PR's review result, but not the diff. It may glance at the PR's code in the review's worktree. On Sonnet a run costs about $0.04; on Opus it costs more. It counts toward the cost shown in the app.

To check the improver against the real CLI: `cargo test live_improver -- --ignored --nocapture` (runs once on Sonnet).

## Baking guidance into the defaults

When a prompt's guidance has settled, fold it into that prompt's `default` in `src/prompts.rs`, rewording it to fit the template, and restore `v0` for that prompt.

## Removing it

The feature is isolated so it comes out cleanly:

- delete `src/feedback.rs`, `src/app/feedback.rs`, `src/ui/feedback.rs` and this file, and their `mod` lines in `src/main.rs`, `src/app/mod.rs` and `src/ui/mod.rs`;
- `src/config.rs`: the `guidance` field;
- `src/prompts.rs`: the `with_guidance` call in `render_prompt`;
- `src/agent.rs`: `pr_header` can go back to private;
- `src/check.rs` and `Workspace::new` (`src/app/mod.rs`): the lines that load guidance, and the `fb` field;
- `src/ui/pr_view.rs` and `src/ui/session.rs`: the `feedback_button` and `feedback_card` calls, and the `verdict-text` debug selector;
- `src/ui/prompt_editor.rs`: the `guided` chip, `guidance_switch`, and the `guidance` flag around the template editor.

`grep -rn "feedback\|guidance" src` should then find nothing related.
