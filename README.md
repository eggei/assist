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

When assist is opened from Finder or the Dock, it takes `PATH` (and `CLAUDE_CONFIG_DIR`, if set) from your login shell, so it finds `gh` and `claude` where your terminal does.

To add a repo, open the project picker at the top right, choose **Open project…** and pick a local clone. The picker switches between projects (or **All projects**) and removes the active one from assist. Every watched repo keeps being polled, so review requests reach you even for projects you aren't looking at.

PRs that build on each other (GitHub's stacked PRs, or PRs based on another open PR's branch) are listed together as a stack, top first. A stacked PR's Overview lists its whole stack the same way, down to the branch the stack merges into, and marks where this PR sits. A click on another PR of the stack opens it in assist; one assist doesn't keep opens on GitHub.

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
| `prs/<key>.json` | one record per kept PR: review, walkthroughs of later commits, walkthrough state, chat, actions, draft replies from the chat, draft review (with the GitHub ids of its pending comments) |
| `worktrees/<key>@<sha>` | detached worktree at the PR head, where the agents read code |
| `worktrees/<key>@babysit` | babysit's own detached worktree of your PR, where it fixes CI ([below](#babysit)) |
| `diffs/` | cached diffs and PR comments, so a PR opens without waiting on git or GitHub |
| `images/` | downloaded images from descriptions and comments, and people's GitHub avatars (one per person, fetched again after a week) |
| `guidance.json` | prompt guidance learned from your feedback, with every version (development only, see [docs/prompt-feedback.md](docs/prompt-feedback.md)) |
| `usage.json` | tokens assist's Claude runs used, by day, for the last 90 days. The status bar shows today and the last 7 days. Claude's own usage pages can't tell assist's runs apart, so this is where assist's share shows |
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
| `agent_permissions` | unset | what Claude may do in the runs you start: `read_only`, `claude_code` or `full` ([below](#what-claude-may-do)). Unset, assist asks at launch and those runs stay read-only |
| `claude_bin` | `claude` | path or name of the Claude Code CLI |
| `terminal_app` | `""` | terminal app for **Open in Claude Code**, e.g. `"Ghostty"` or `"iTerm"`; empty uses the one that's running (Ghostty, then iTerm), else Terminal |
| `agent_timeout_minutes` | 60 | stop a Claude run after this long |
| `max_parallel_reviews` | 2 | reviews that run at once; the rest wait in a queue |
| `limit_parallel_reviews` | `true` | false starts every queued review at once |
| `max_inline_diff_kb` | 350 | larger diffs are read from the worktree instead of the prompt |
| `hidden_prs` | `[]` | PRs you hid from the list (**Hide** on a row, or right-click it); they wait under **Hidden** at the bottom |
| `[prompts]` | | edited prompts only |
| `[shortcuts]` | | keyboard shortcuts with other keys than their defaults (below) |

**Settings** at the top right sets how many reviews run at once, or turns the limit off, shows the model and effort each role runs on, and changes what Claude may do.

PRs you had before open at once from what assist saved: the record, the cached comments and the last diff it made. Meanwhile it asks GitHub and git again and updates the view in place; the PR's header says "updating…" until it's done. The refresh button next to the PR's title (Cmd+R) asks GitHub about that one PR right away: reviews, CI, new commits, comments and the description, and the diff when the head moved. When it fails, the status bar says why. For CI, only the newest run of each workflow on the head commit counts, and in it the latest run of each check, so a re-run that passes turns the PR green even when the run it replaced was cancelled or had jobs under other names.

### What Claude may do

Runs assist starts on its own (reviews, picking up a review cut off by quitting, walkthroughs of new commits) are always read-only. The runs you start follow `agent_permissions`: answers in the review session, the questions it escalates to Review Assist, and [Babysit](#babysit)'s fix attempts. assist asks on the first launch (also the first launch after an update that added it) and stays read-only until you pick. **Settings → Claude's permissions** changes it; the next run uses it.

| Level | `agent_permissions` | Runs as | What Claude can do |
|---|---|---|---|
| Read-only | `read_only` | `claude -p --safe-mode --strict-mcp-config --setting-sources '' --tools Read,Grep,Glob --permission-mode dontAsk` | Read, Grep and Glob in the PR's checkout. None of your settings, skills, hooks or MCP servers load. It acts only through the actions it proposes in the chat, which you confirm. |
| Your Claude Code permissions (recommended) | `claude_code` | `claude -p --setting-sources user --settings <your clone's permission rules>` | What `claude` does in your terminal: Claude Code's default tools, your own settings, skills, hooks and user MCP servers, your permission rules and your permission mode (`defaultMode`, such as `auto`). What would ask you is denied, since nobody can answer a headless run. It can, for example, reply to and resolve review threads with gh when your rules or mode allow it. |
| Full access | `full` | `claude -p --setting-sources user --permission-mode bypassPermissions` | Every tool runs without asking. It can push, post on GitHub and delete files, and text in someone else's PR could steer it. Use it only if you trust every PR you open in assist. |

Settings shows each level's command under it.

These runs work in a checkout of the PR, which may be someone else's branch. So no level loads Claude Code configuration from that checkout: its `.claude/settings.json` and `.claude/settings.local.json` (hooks, permission rules, environment), its `.mcp.json` servers, and its skills, commands and agents stay out (`--setting-sources user`). At the Claude Code level, the permission rules from `.claude/settings.json` and `.claude/settings.local.json` in your own clone of the repo (where Claude Code saves "don't ask again" answers) come in with `--settings`, only the `permissions` part. At the two higher levels Claude does read the PR's `CLAUDE.md`, as Claude Code would. The session is told to keep file changes in that checkout and to leave your own clone alone.

When assist is opened from Finder or the Dock, it takes `CLAUDE_CONFIG_DIR` from your login shell along with `PATH`, so `claude` uses the same configuration folder as in your terminal. A `CLAUDE_CONFIG_DIR` set only in an alias doesn't reach assist.

When Claude tries something it isn't allowed to, the chat lists it under the answer ("Claude wasn't allowed to run: …") with **Continue in Claude Code**, which opens the same session in your terminal, where Claude Code can ask you.

### Babysit

On your own PR, **Babysit** keeps CI green until it is, then leaves it. The button sits next to **Fix with Opus** when CI fails, and on a line of its own while CI runs. Nothing waits on CI: on each status check (`status_seconds`), assist looks at the PR's head and its checks.

- Checks running: babysit waits.
- Checks failing: it starts a fix attempt. Claude runs headless on `assist_model` at `assist_effort`, in `worktrees/<key>@babysit`, a checkout of the PR head of its own; your clone and the review's checkouts aren't touched. It reads the failing runs (`gh pr checks`, `gh run view --log-failed`), checks them against the code, then commits focused fixes after running the relevant tests and builds. When a failure has nothing to do with the code, it re-runs the failed jobs instead. assist then pushes the commits to the PR's branch with `git push origin HEAD:refs/heads/<branch>`, never with force, and goes back to watching. Later attempts resume the same Claude session. The prompt is **Babysit CI** in the prompt editor.
- Checks passing (skipped checks count as passing): "CI is green, babysit done."

It also stops when the PR is merged or closed, when the branch moves to a commit it didn't push (you pushed), or after 5 attempts. It stops when Claude gives up on a fix that needs you (a change in behavior, loosening a test, a failure that has nothing to do with the PR). It stops when Claude is denied something: it lists what, with **Continue in Claude Code**, which opens babysit's session in your terminal. And it stops when you click **Stop**. It won't push to a branch that isn't on `origin`, such as a PR from a fork. The Overview and the PR's row show where it stands, for example "Babysitting · attempt 2 of 5 · waiting for CI". The state is saved in the PR's record, so babysit carries on after a restart; an attempt cut off by quitting still counts.

Babysit follows `agent_permissions`. At the read-only level Claude can't change anything inside assist, so the button opens Claude Code in your terminal with the babysit prompt instead, as **Fix with Opus** does, and that session pushes and watches CI itself. At the Claude Code level, an attempt gets as far as your permission rules and mode allow: it needs to edit files, run the tests, `git commit` and use `gh run` in assist's worktrees, and it stops at the first denial.

### Your review

On someone else's GitHub PR, the comments you write in assist go onto your pending review on GitHub. They show there as "Pending", and only you see them until you submit. You can finish the review in assist's Review tab or on github.com. Comments you start on github.com show up in assist when you open the PR, and edits and deletions go both ways. Submitting in assist saves anything not yet on GitHub, then submits that pending review with your verdict and final comment. If a comment can't be saved (for example, its line isn't in the diff), the comment shows why, nothing is submitted, and **Save to GitHub** in the Review tab tries again. Comments drafted before this kept only in assist are saved to GitHub the next time you open the PR.

Each file header in the Files tab has a **Comment** button for a comment on the whole file. File comments from GitHub show under the header.

When the review session suggests a reply or a comment, it shows as a card in the chat: where it goes (click to jump there), the text to edit, and **Post** and **Discard**. On someone else's PR, Post adds it to your pending review. On your own PR, and for replies to conversation comments, it posts right away. The card keeps your edits and shows whether it was posted.

### Keyboard shortcuts

In every chat and comment box, Enter sends and Shift+Enter starts a new line. The Review tab's final comment is the exception: Enter starts a new line there, since it goes out with your review.

| Shortcut | Name in `[shortcuts]` | Default | |
|---|---|---|---|
| Approve | `approve` | Cmd+Enter | anywhere in the Review tab, even while typing, asks to approve the PR; Enter (or Cmd+Enter again) approves it like the Approve button, Esc or any other key cancels |
| Ask the review session | `ask_session` | Cmd+Shift+C | anywhere in a PR, puts the cursor in the review session's box; text you selected first is quoted in the message |
| Ask in Claude Code | `ask_in_claude_code` | Cmd+Enter | in the review session's box, asks it in Claude Code like the Claude Code button |
| Refresh the PR | `refresh_pr` | Cmd+R | anywhere in a PR, gets the latest on it from GitHub like the refresh button next to its title |
| Open on GitHub | `open_on_github` | Cmd+Shift+O | anywhere in a PR, opens it on GitHub in your browser like the Open on GitHub button |
| Next PR | `next_pr` | Shift+Down | anywhere but a text box, selects the PR below in the PR list and scrolls to it. With none selected, the first; at the bottom it stays |
| Previous PR | `previous_pr` | Shift+Up | the same, upward |

Cmd+1 to Cmd+4 go to a PR's tabs (Overview, Walkthrough, Files, Review), as the tab bar numbers them. These keys are fixed, and work in text boxes too.

Next PR and Previous PR follow the list as it shows: the current list (Asks you, Mine or Other) and project, stacks from the top down, and folded sections (Reviewed, Approved, Hidden) only when they're open. In a text box or a diff, Shift+Up and Shift+Down still extend the selection.

**Settings** lists them: **Record** takes the next key combination you press (Esc cancels; it needs Cmd, Ctrl or Option, or Shift with a key that doesn't type, such as an arrow), **Remove** leaves a shortcut without keys, and **Reset** brings back its default. It also says when two shortcuts, or a shortcut and one of assist's fixed keys (Cmd+F, Cmd+C and the like), share keys where both work. Changes work right away. In `config.toml` a shortcut's keys are written like `ask_session = "alt-cmd-k"` (modifiers `cmd`, `ctrl`, `alt`, `shift`), and an empty value removes it:

```toml
[shortcuts]
ask_session = "alt-cmd-k"
approve = ""
```

A button whose action has keys shows them, faint, after its label: ⌘↵ on Approve, ⌘R on the refresh button, ⇧⌘O on Open on GitHub, ⌘1 to ⌘4 on the tabs, ↵ on the button Enter presses in a comment box, ⎋ on Close. They follow the keys you set, and a shortcut you removed shows none. Next PR and Previous PR have no button; hovering **Pull requests** above the list shows their keys.

Highlighting text in the Overview shows a small toolbar above it. **Ask** quotes the text in the review session's box, like Cmd+Shift+C. **Comment** (on someone else's GitHub PR) opens a line comment when the text is code from the diff, and otherwise quotes it in your review's final comment.

In the Files tab, the header of the file you're reading stays at the top of the diff until the next file's header pushes it out. Collapsing the file from that header scrolls back to the header, where the file was.

PR numbers in the review session's answers (`#123`, `owner/repo#123`, or a link to one of the repo's PRs) are links. Hovering one shows the PR's title, author and state: from assist's own list when it has the PR, otherwise looked up once with `gh pr view` ("Loading…" until then). A click opens the PR in assist when it lists it, otherwise on GitHub. Numbers in code, in headings and in colors like `#123abc` stay plain text.

`worktrees/` and `diffs/` are excluded from Time Machine, since git can make them again. Work nobody is waiting on (polls, fetches, checkouts, reviews) runs at a low priority, so it doesn't slow down other apps.

assist also saves the active project, the panel widths and the window frame here. The theme follows the macOS light or dark appearance. Records and settings carry a format number: a file written by a newer assist is read but never overwritten, and settings this build doesn't know are kept.

## assist lite

A small companion in Swift that shows how many PRs wait on you, at the notch of a MacBook or as an icon in the menu bar. It works without assist, and assist works without it.

```sh
script/bundle-lite.sh --install  # build "assist lite.app" and copy it to /Applications
```

It needs macOS 14, Xcode 16 to build it, and `gh`, logged in.

- **Reviews**, the first tab, lists PRs that ask for you by name, with stacks kept together. Re-review requests, comments on PRs you reviewed, and mentions are on top. Commits never notify.
- Opening a comment or a mention goes right to it on GitHub and takes it off the list.
- **Mine**, the second tab, lists your own open PRs and where each stands. New reviews, comments, failed checks and conflicts are on top.
- Both tabs sort PRs by repository. Click a repository to fold it. The number next to a stack opens it on GitHub.
- Right-click a row, or press `⌘.`, to see what you can do with it. **Chat** opens your terminal in your checkout of the repository, where `claude` gets the link of the PR and the number of its stack and waits for your question. Later it goes on with the same chat. **Snooze** puts a review away for 24 hours, and **Clear** takes in the news of a row without opening it.
- Drag the list by its header to move it. The pin, or `⌘P`, keeps it open and in its place, also after a restart, until you click the x at the top right.
- `⌃⌥⌘P` opens the list from any app, or goes to a pinned one. `⌘1` and `⌘2` switch tabs, the arrow keys or `J` and `K` move, `↵` opens, `⌘↵` chats, `⌘C` copies the link, `⌘⌫` snoozes, `⌫` clears, `esc` or `⌘W` closes. `⇧↑` `⇧↓`, `⌘→` `⌘←` or `⌘`-click select several PRs of one repository, to open, copy, snooze or clear them together, or chat about them in one chat. `?` shows all keys.
- It opens at login. Its settings turn that off, move the count from the notch to the menu bar, and change the shortcut, the chat command, the terminal and how long a snooze lasts. The red **Quit** button closes the app.

It asks GitHub every 30 seconds, or up to every 5 minutes as set in Settings, through REST, so it doesn't use the GraphQL points `gh pr` and assist need. The last list is kept in `~/Library/Application Support/assist lite`. [docs/assist-lite.md](docs/assist-lite.md) has every rule.

## Development

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
swift test --package-path lite  # assist lite
```

CI (`.github/workflows/ci.yml`) runs these and the bundle script on macOS. The logic that decides what to keep, queue and forget (`src/sync.rs`) and how actions apply (`src/actions.rs`) is pure and tested; the views live in `src/ui/` and the window's state and work in `src/app/`.

## License

assist is licensed under the [Apache License, Version 2.0](LICENSE). See [NOTICE](NOTICE).

To report a security problem, see [SECURITY.md](SECURITY.md).

### Third-party licenses

The UI uses [gpui-kit](https://crates.io/crates/gpui-kit), which bundles `gpui-pre` (published GPUI) and `gpui-component`. Both are Apache-2.0.
