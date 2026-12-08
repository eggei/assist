# assist

### $\color{red}\textit{It dishes the assist. You make the shot.}$

![The assist](docs/assist.gif)

assist is a pull request review assistant for macOS, written in Rust with GPUI. Claude reads each PR that asks for your review. It gives you a short verdict, the spots worth a look, and a clear title and description for the PR. It also opens a review session you can ask about the code. You make the call.

## Run

```sh
cargo run --release           # the first build takes a few minutes
script/bundle-mac.sh          # or build target/release/assist.app
script/bundle-mac.sh --install  # and copy it to /Applications
```

You need:

- Rust (stable)
- `git`
- the `claude` CLI, logged in. Reviews run through `claude -p`, so no API key is needed.
- `gh`, logged in. This is optional. Without it, assist treats remote branches that are ahead of the default branch as PRs.

When assist is opened from Finder or the Dock, it takes `PATH` from your login shell, so it finds `gh` and `claude` where your terminal does.

To add a repo, open the project picker at the top right, choose **Open project…** and pick a local clone. The picker switches between projects (or **All projects**) and removes the active one from assist. Every watched repo keeps being polled, so review requests reach you even for projects you aren't looking at.

Only one assist runs at a time. A second copy says so and quits.

To check the agent plumbing without the UI, run this on a PR the app keeps (one that asks for your review, or one you opened):

```sh
cargo run -- --check <pr-number> [assist-model]   # e.g. --check 123 sonnet (cheaper)
```

## Settings and data

Everything lives in `~/.assist`. Set `ASSIST_HOME` to use another folder.

| Path | Contents |
|---|---|
| `config.toml` | settings (below) |
| `prs/<key>.json` | one record per kept PR: review, walkthroughs of later commits, walkthrough state, chat, actions, draft review |
| `worktrees/<key>@<sha>` | detached worktree at the PR head, where the agents read code |
| `diffs/` | cached diffs |
| `images/` | downloaded images from descriptions and comments, and people's GitHub avatars (one per person, fetched again after a week) |
| `guidance.json` | prompt guidance learned from your feedback, with every version (development only, see [docs/prompt-feedback.md](docs/prompt-feedback.md)) |
| `logs/assist.log` | what assist did and what went wrong |

`config.toml` settings, with their defaults:

| Setting | Default | |
|---|---|---|
| `repos` | `[]` | local clones to watch |
| `poll_minutes` | 5 | how often to look for new PRs and review requests |
| `status_seconds` | 30 | how often to check where the listed PRs stand (reviews, CI, new commits and comments). One GraphQL request covers every PR of a project. Never below 15, and raised further when there are so many PRs that checks would use more than a quarter of GitHub's 5,000 points an hour; **Settings → PR status** shows the current minimum |
| `cleanup_minutes` | 60 | how often to look for merged PRs |
| `assist_model` | `opus` | Review Assist and escalations |
| `assist_effort` | `high` | Review Assist's effort: `low` to `max`, empty for the CLI's default |
| `fast_model` | `opus` | the review session (a config that says `haiku` runs on Opus instead) |
| `fast_effort` | `low` | the review session's effort: `low` to `max`, empty for the CLI's default |
| `auto_review_requested` | `true` | review PRs that ask for you automatically, and walk through new commits on ones already reviewed |
| `use_gh` | `true` | list PRs with gh; false uses remote branches |
| `claude_bin` | `claude` | path or name of the Claude Code CLI |
| `terminal_app` | `""` | terminal app for **Open in Claude Code**, e.g. `"Ghostty"` or `"iTerm"`; empty uses the one that's running (Ghostty, then iTerm), else Terminal |
| `agent_timeout_minutes` | 60 | stop a Claude run after this long |
| `max_parallel_reviews` | 2 | reviews that run at once; the rest wait in a queue |
| `limit_parallel_reviews` | `true` | false starts every queued review at once |
| `max_inline_diff_kb` | 350 | larger diffs are read from the worktree instead of the prompt |
| `show_notch` | `true` | show around the notch how many PRs wait for your review (left) and how many of yours are open (right) |
| `hidden_prs` | `[]` | PRs you hid from the list (**Hide** on a row, or right-click it); they wait under **Hidden** at the bottom and don't count in the notch |
| `[prompts]` | | edited prompts only |
| `[shortcuts]` | | keyboard shortcuts with other keys than their defaults (below) |

**Settings** at the top right sets how many reviews run at once, or turns the limit off, and shows the model and effort each role runs on.

### Keyboard shortcuts

In every chat and comment box, Enter sends and Shift+Enter starts a new line. The Review tab's final comment is the exception: Enter starts a new line there, since it goes out with your review.

| Shortcut | Name in `[shortcuts]` | Default | |
|---|---|---|---|
| Approve | `approve` | Cmd+Enter | in the Review tab's final comment, approves the PR like the Approve button |
| Ask the review session | `ask_session` | Cmd+Shift+C | anywhere in a PR, puts the cursor in the review session's box; text you selected first is quoted in the message |
| Ask in Claude Code | `ask_in_claude_code` | Cmd+Enter | in the review session's box, asks it in Claude Code like the Claude Code button |

**Settings** lists them: **Record** takes the next key combination you press (Esc cancels), **Remove** leaves a shortcut without keys, and **Reset** brings back its default. It also says when two shortcuts, or a shortcut and one of assist's fixed keys (Cmd+F, Cmd+C and the like), share keys where both work. Changes work right away. In `config.toml` a shortcut's keys are written like `ask_session = "alt-cmd-k"` (modifiers `cmd`, `ctrl`, `alt`, `shift`), and an empty value removes it:

```toml
[shortcuts]
ask_session = "alt-cmd-k"
approve = ""
```

Highlighting text in the Overview shows a small toolbar above it. **Ask** quotes the text in the review session's box, like Cmd+Shift+C. **Comment** (on someone else's GitHub PR) opens a line comment when the text is code from the diff, and otherwise quotes it in your review's final comment.

`worktrees/` and `diffs/` are excluded from Time Machine, since git can make them again. Work nobody is waiting on (polls, fetches, checkouts, reviews) runs at a low priority, so it doesn't slow down other apps.

assist also saves the active project, the panel widths and the window frame here. The theme follows the macOS light or dark appearance. Records and settings carry a format number: a file written by a newer assist is read but never overwritten, and settings this build doesn't know are kept.

## Development

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

CI (`.github/workflows/ci.yml`) runs these and the bundle script on macOS. The logic that decides what to keep, queue and forget (`src/sync.rs`) and how actions apply (`src/actions.rs`) is pure and tested; the views live in `src/ui/` and the window's state and work in `src/app/`.

## License

assist is licensed under the [Apache License, Version 2.0](LICENSE). See [NOTICE](NOTICE).

To report a security problem, see [SECURITY.md](SECURITY.md).

### Third-party licenses

The UI uses [gpui-kit](https://crates.io/crates/gpui-kit), which bundles `gpui-pre` (published GPUI) and `gpui-component`. Both are Apache-2.0.
