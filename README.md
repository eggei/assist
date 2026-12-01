# assist

*It assists, you take the shot.*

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

## Reading a PR

A PR opens on the **Overview**, a one-minute read. Before Review Assist has read it, the Overview shows the author's description and a Review button. After the review it shows:

1. **Verdict.** Review Assist's take in a few sentences, with counts of open issues, risks and questions, the files touched, and one button for the next step: start the walkthrough, or open the files when the walkthrough is empty.
2. **From the author.** Notes, warnings and questions the author left for reviewers, quoted word for word from the description or from their comments on the PR.
3. **What this PR does.** The title and description Review Assist wrote, with the author's title for comparison. The author's notes stay at the top of the description.

On your own PR, a card at the top of the Overview says where it stands and what changed since you last looked (see **Your own PRs** below). It offers **Fix with Opus** while CI fails and **Merge…** once CI passes.

Either way, the PR's conversation on GitHub follows: comments, reviews and line comments from everyone, newest first. The header shows where the PR stands on GitHub (your latest review, or the PR's review decision), refreshed when you open it.

Images in the description and comments are downloaded with your `gh` login, since GitHub keeps uploads to private repos behind it, and shown as previews. Click one to open it over the window: it opens fitted, and you can zoom with the buttons, a pinch or `+` `−`. Press `0` to fit it again and `1` for actual size, or click the image to switch between the two. Scroll to pan, and press Esc or click outside it to close.

The **Walkthrough** takes you through how the change works. It follows the core flow from where the new behavior starts to its effect, in the order the code runs rather than file order, each stop with its code. It covers only the steps you need to follow that flow, not every change. Issues, risks and open questions sit where they happen along the way. Mark a step **Got it** and resolve, dismiss or ask about each finding. Only findings count as "to look at", and a PR with nothing to flag is a good result.

**Files** shows the whole diff with syntax highlighting. Drag the edge of the file list to make it wider or narrower; assist remembers the width.

To comment on code in Files or in a walkthrough snippet, press **+** on the first line and drag to the last, as on GitHub. You can also drag over line numbers (or select the code) and then press **+**. A drag over code that crosses from deleted lines into added ones (or back) picks every row it crossed. A composer opens under the lines:

- **Add review comment** keeps the comment in your draft review. It shows under its lines, where you can edit or remove it. GitHub takes a comment only on lines within one hunk, so a range that spans hunks can't be commented on. Your own PRs don't have it: there you only ask.
- **Ask the session** sends the lines and your question to the review session instead.
- **Ask in Claude Code** sends them to the same session in your terminal (see below).
- **×** closes the composer and clears the selection.

The **Review** tab is GitHub's "Finish your review". It lists your line comments, takes a final comment, and submits everything as one review: **Comment**, **Request changes** or **Approve**. Request changes needs a final comment. Your own PRs have no Review tab, since you don't review your own work. Drafts are kept with the PR until you submit, even across restarts. If GitHub refuses the review, its reason shows in the tab and nothing is lost.

All text in the app can be selected and copied with Cmd-C.

## How it works

- **Three lists.** Each PR is in one list only. By default the sidebar shows "Asks you": PRs that ask for your review, and open PRs you have reviewed (GitHub stops asking you once you review, but you still follow them until they're merged). Each poll makes three `gh pr list` calls per repo: `--search user-review-requested:@me`; `--search reviewed-by:@me`, which also brings their comments; and `--search author:@me` for your own PRs, which also brings their CI, review requests and comments. That way the PRs you follow are watched whatever list you're on. "Mine" lists your own PRs, and the toggle shows how many need you. "Other" lists every open PR the other two don't. Only then does assist run the full `gh pr list`, or, without gh, `git fetch` plus a branch scan. Each row shows the title and one line: author, where the review stands, and what changed.
- **PRs you reviewed.** In "Asks you", PRs you reviewed fold into a collapsed **Reviewed** section at the bottom, unless GitHub asks you to review them again. One comes back up under **NEEDS ATTENTION**, above the PRs **WAITING FOR YOUR REVIEW**, when someone else comments after your latest review or comment: in the PR's thread, in a review, or as a reply in a line thread. Open it and the Overview starts with **What's new**: those comments, each reply with the comment it answers. **Ask for advice** sends them to the review session, which says whether each one holds up, whether it resolves your comment, and drafts replies; the answer shows in the chat. Leaving the PR (or pressing **Got it**) folds it away again. It leaves the list once it's merged.
- **Approved PRs.** In "Other", PRs that GitHub counts as approved fold into a collapsed **Approved** section at the bottom. Click it to unfold. The PR you have open stays visible either way. (Later, new commits on an approved PR are meant to bring it back up when they matter; see `docs/future.md`.)
- **Stacked PRs.** PRs that build on each other are always listed together, in one framed block headed **STACK** and numbered from the bottom (the PR closest to the base branch) up. A stack moves under Approved only once all of it is approved, so it's never split. assist reads GitHub's stacked PRs (what `gh stack` makes) with one `gh api …/stacks` call per poll. PRs outside those stacks count as stacked when they're based on another open PR's branch. Without gh, a branch sits on the nearest other branch whose head it contains.
- **Your own PRs.** Each is in one state: **Idle**, **Waiting for review**, **New comments**, **Changes requested** or **Approved**. The row shows it with its CI. Your PR needs you when CI fails, someone else comments (bots count), the review decision moves to or from Approved or Changes requested, or CI passes. CI counts again for each new head commit. Such PRs go to the top of "Mine" under **NEEDS ATTENTION**, with the reason on the row, and the rest sit under **NOTHING NEW**. Open the PR and the Overview's card says what happened: the failing checks, the new comments themselves (with **Ask for advice**), the old and new review status, or that CI passed. Leaving the PR (or pressing **Got it**) marks it all as seen.
  - **Fix with Opus** opens the PR's session in Claude Code in your terminal, on Opus at high effort (see Open in Claude Code). It is asked to find why CI fails, fix it, push to the PR's branch and watch `gh pr checks --watch`, repeating until CI is green, and to stop and ask you before a judgment call. A PR without a review has no session yet, so a new one starts in a checkout of the PR head and isn't remembered. The button stays on the card while CI fails.
  - **Merge…** asks you to confirm and pick Squash, Merge or Rebase. It warns you when the PR isn't approved. It runs `gh pr merge --match-head-commit`, so nothing is merged if the branch moved since the card was shown. If GitHub refuses, its reason shows on the card.
- **What is kept on disk.** assist keeps a record, diffs and a worktree for PRs that ask for your review. It keeps a small record of your own PRs and the PRs you reviewed too, so it remembers what you have seen; their diffs and worktree come only once reviewed. Other PRs live in memory, even when you open them, and leave no trace when they drop off the list. They are reviewed only when you ask: press **Review** on the row (or in the PR). That, or commenting on the PR, keeps it on disk from then on. Text you typed and haven't sent stays with its PR: the chat box, each walkthrough item's Ask box and an open composer (with its lines). It's back when you return to the PR or restart assist, until you send it, add it or close the composer with ×.
- **Automatic reviews.** Only PRs that ask for your review are reviewed automatically. That means a direct GitHub review request to you; team requests don't count. A PR is reviewed when it first shows up asking, or when an existing PR starts asking. Turn this off with `auto_review_requested = false`. Any PR can be reviewed by hand with the Review button. Up to `max_parallel_reviews` reviews run at once; the rest wait in a queue.
- **Review Assist.** The assist model (Opus) reads the diff and the author's comments in a worktree at the PR head. It writes the verdict, the walkthrough, the PR's title and description, the author's notes, and a briefing for the review session. If assist quits mid-review, the review picks up from its Claude session on the next launch.
- **Review session.** Each PR has one session, run on Opus at low effort and seeded with the briefing. Questions from walkthrough items, from the composer and from the chat panel all go to it. Its answers render as Markdown, so ask for a map, a tree or a table and you get one.
- **Escalation.** When the session can't answer from the briefing, it escalates. assist resumes Review Assist's own session with the question and relays the answer back. Both answers appear in the chat.
- **Open in Claude Code.** Continues the same session in your terminal app, as an ordinary Claude Code session on the assist model (Opus): your own skills, tools, settings and permission prompts. Inside assist the session stays read-only and can't run skills; in the terminal it is told those limits are gone. On your own PR it makes the changes you ask for in the PR's worktree and, once you say so, pushes them to the PR's branch. On someone else's PR it can try changes locally but doesn't push to their branch unless you ask. assist uses the terminal that's running (Ghostty, then iTerm, else Terminal); set `terminal_app` to choose. The session remembers what you say in the terminal, but the chat panel doesn't show it. **Claude Code** next to the chat input and each walkthrough item's input, and **Ask in Claude Code** in the composer, open it with your question and what it's about (the item, or the lines and their code) as the first message; the chat notes that it was asked there. They work before the session has started too: it starts in the terminal from the briefing. The header button appears once the session has started. **Copy cmd** copies `cd <worktree> && claude --resume <id>` to run yourself.
- **Actions.** The session can return actions.
  - Local actions apply right away: resolve, dismiss or reopen a walkthrough item.
  - Actions that touch GitHub wait for your Confirm: approve, request changes, comment, set title, set description. They go out on their own; the line comments in your draft go out only from the Review tab.
  - Every result shows in the PR list, the item cards and the activity log. The session is told about each result on its next turn.
- **Prompts.** Click **Prompts** in the title bar to see every prompt assist sends to Claude and how they connect: Review Assist, then the briefing, then the review session, then the escalation and the relay. Advise on new comments, sent by Ask for advice, sits with the review session's prompts. Fix CI, the first message of Fix with Opus, sits under "Your PRs". Each prompt says when it is sent and which `{{values}}` it can use. You can edit and save them, or reset them to the default. Edits go into `[prompts]` in `config.toml`. If an edit drops a value assist needs (the diff, the question), assist adds it at the end. The output formats (JSON schemas) are fixed, because assist reads the answers by field name.
- **Cleanup.** Every `cleanup_minutes`, assist checks what happened to each kept PR that isn't in the current list. It also checks right away when a PR leaves the list. With plain git, it fetches the base branch and checks whether the head is in it and whether the branch still exists. The same pass deletes worktrees, diffs and `refs/assist/*` refs that no record owns. It skips anything changed in the last hour.
  - Merged: assist deletes its record, cached diffs, worktree, fetched ref, and the Claude sessions that ran in the worktree.
  - Closed without merging: hidden, but kept in case it reopens.
- **Time limits.** A Claude run that takes longer than `agent_timeout_minutes` is stopped. Reviews and questions can also be stopped by hand. git and gh calls have their own time limits and never wait for a password prompt.

## Settings and data

Everything lives in `~/.assist`. Set `ASSIST_HOME` to use another folder.

| Path | Contents |
|---|---|
| `config.toml` | settings (below) |
| `prs/<key>.json` | one record per kept PR: review, walkthrough state, chat, actions, draft review |
| `worktrees/<key>@<sha>` | detached worktree at the PR head, where the agents read code |
| `diffs/` | cached diffs |
| `images/` | downloaded images from descriptions and comments |
| `logs/assist.log` | what assist did and what went wrong |

`config.toml` settings, with their defaults:

| Setting | Default | |
|---|---|---|
| `repos` | `[]` | local clones to watch |
| `poll_minutes` | 5 | how often to check for PRs |
| `cleanup_minutes` | 60 | how often to look for merged PRs |
| `assist_model` | `opus` | Review Assist and escalations |
| `fast_model` | `opus` | the review session (a config that says `haiku` runs on Opus instead) |
| `fast_effort` | `low` | the review session's effort: `low` to `max`, empty for the CLI's default |
| `auto_review_requested` | `true` | review PRs that ask for you automatically |
| `use_gh` | `true` | list PRs with gh; false uses remote branches |
| `claude_bin` | `claude` | path or name of the Claude Code CLI |
| `terminal_app` | `""` | terminal app for **Open in Claude Code**, e.g. `"Ghostty"` or `"iTerm"`; empty uses the one that's running (Ghostty, then iTerm), else Terminal |
| `agent_timeout_minutes` | 60 | stop a Claude run after this long |
| `max_parallel_reviews` | 2 | reviews that run at once |
| `max_inline_diff_kb` | 350 | larger diffs are read from the worktree instead of the prompt |
| `[prompts]` | | edited prompts only |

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
