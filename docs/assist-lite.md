# assist lite

A menu bar and notch app that shows which pull requests are waiting on you. This is what it does and why. The code is in [`lite/`](../lite): the rules in `Sources/LiteCore`, with tests, and the app in `Sources/AssistLite`.

## What it shows

| Section | What puts something there | What takes it out |
|---|---|---|
| Waiting for your review | Someone asks you, by name, for a first review | You review it |
| Needs your attention | Someone asks you to review again | You review it |
| Needs your attention | Someone comments on a PR you reviewed | You open it, reply or review. The PR goes back to Reviewed |
| Needs your attention | Someone mentions you in an issue or PR | You open it or reply. It goes back to where it was (below) |
| Reviewed (collapsed) | You reviewed it and it is still open | It is merged or closed, or it needs you again |

- Two sections and Reviewed. The count is both sections together. A PR counts once.
- A row in "Needs your attention" says why in its first line, above the title, in orange with a small icon: "Dana mentioned you in a comment", "Re-review request", "New comment".
- Under the title: author, PR number, and a stack mark if it is in a stack. No repository, no time, no "2 of 3".
- **A commit never notifies.** It does not change the count, glow, or bring a PR back.
- Your own comments and comments from bots do not count.
- Review requests to a team do not count, as in assist.

### Acknowledging

Opening a comment or a mention from the list acknowledges it, at once. One click covers every unseen comment on that PR. Then it goes back to where it was:

| The PR | Where it goes |
|---|---|
| You reviewed it | Reviewed, on top, with its old state ("You approved") |
| It still waits for your first review | Waiting for your review |
| You never reviewed it and nobody asked you to, or it is an issue | Off the list |
| It is merged or closed | Off the list |

A review or re-review request is different: opening it only removes the dot. It stays until you review.

A newer comment or mention brings the PR back to "Needs your attention". A merged or closed PR leaves Reviewed at the next refresh.

### The orange dot

- Every new item gets an orange dot at the right end of its row: a review request, a re-review request, a comment, a mention. It means "you have not opened this yet".
- Opening the item (click or Enter) opens GitHub and removes the dot. A review request stays in the list; a comment or mention moves, as above. Opening the list does not remove dots.
- Something new on the same item brings the dot back.
- Replying or reviewing on GitHub also removes it. On first launch, what is already waiting gets no dot.

### Where a click goes

| Item | Opens |
|---|---|
| Review request, re-review request, reviewed PR | The PR page |
| New comment | That comment, not the top of the PR |
| Mention | The comment that mentions you; the issue or PR itself if you are mentioned in its description |

- With several unseen comments, it opens the oldest one.
- GitHub gives the address of each comment (`html_url`): `#issuecomment-…` for a comment, `#discussion_r…` for a comment on a line, `#pullrequestreview-…` for a review.

### Stacks

- All PRs of the stack are in the section: "Stack of 3", solid rail, every PR listed.
- The bottom PR of the stack is at the bottom, and the others sit on it in order.
- Some of them: "Part of a stack of 5 · 2 for you", dashed rail, only those PRs, in the same order.
- One of them: a normal row with the stack icon and "in a stack".
- Each section groups only its own PRs, so a full stack becomes a partial one as you review it.

## Indicator

- **Icon**: a basketball in a hoop, seen from above. Rim and net are white or black to suit the background; only the ball is orange (`#e06a2c`). On a 100-unit grid: rim radius 44, ball radius 28.
- **Nothing to check**: the hoop and the net, no ball and no number. The net follows a real one seen from above: each cord crosses its neighbors row by row and leaves an open ring. 8 hooks in the icon, 12 in the empty list, where it is faded to 30%.
- Signed out: the same empty hoop with "!".
- **At the notch** (setting, on by default): icon and number together, on the right. Nothing to check: the empty hoop alone, in a narrower tab.
- **In the menu bar** (setting off, or a Mac without a notch): the same as an icon.
- **Glow**: when something new arrives, soft light shows along the whole edge of the notch, about 2 pt thick at the ends and 10 pt in the middle. The swell stays in the middle. Only its outline moves, in small, uneven ripples, and the shades slide through it. They go from deep orange (`#d64e12`) outside to nearly white (`#fff7ee`) right at the edge, and the white is only a touch. The pattern never repeats. Keep it thin: 17 pt was too much. It keeps going until you open the list, by click or by shortcut, and stops early if you deal with everything new on GitHub. If the list is already open: about 7 s, then it stops. Reduce Motion: the light stays still. No glow on first launch.

## Keys

| Where | Key | Does |
|---|---|---|
| Anywhere in macOS | `⌃⌥⌘P` (can be changed) | Open or close the list |
| List | `↑` `↓` or `K` `J` | Move |
| List | `↵` | Open the PR or the comment on GitHub, close the list |
| List | `Space` | Open or close Reviewed |
| List | `⌘R` | Refresh now |
| List, Settings | `⌘,` | Switch between list and Settings |
| List, Settings | `esc` | Close, or back to the list |

- Only `⌃⌥⌘P` is global. The others work only while the list is open.
- Register it with `RegisterEventHotKey`: no Accessibility permission needed.
- macOS does not use `⌃⌥⌘P` itself.
- A new shortcut needs at least two modifiers, one of them `⌃` or `⌘`. Compare it with `CopySymbolicHotKeys` and refuse the ones macOS uses. `RegisterEventHotKey` does not report a clash: it accepted `⌘Space` in the test.
- The list is a non-activating `NSPanel` that takes the keys while open and gives them back on close.
- Hints sit next to what they do: footer, Reviewed row, Refresh, Settings, selected row.
- Quitting has no key: a red **Quit** button sits at the bottom right of the list and of Settings.

## Settings

Show the count at the notch; glow when something new arrives; a button that shows the glow for 7 seconds, to see it without waiting for news; the shortcut; the list of keys; open at login; GitHub account.

## Refresh: every 30 seconds

Also on wake, on `⌘R`, and when the network returns.

**Do not use GraphQL for the 30 s loop.** GitHub keeps separate hourly counters, and `gh pr` and assist mostly spend the GraphQL one. Use the others:

| Request | Counter | Cost, measured 2026-12-12 |
|---|---|---|
| Three REST searches (`GET /search/issues`) | Search: 30 a minute | 6 a minute; GraphQL and REST unchanged |
| Comments, reviews and events of one changed PR, over REST | REST: 5,000 an hour | 1 per request, 0 if unchanged (ETag, answer 304) |
| `/notifications`, once a minute | REST | 0 if unchanged |
| The same over GraphQL, for comparison | GraphQL: 5,000 points an hour | 120 an hour for the light query, 4,080 for everything |

There is no daily limit in GitHub's docs; the counters start again every hour.

1. Every 30 s, run the searches: `user-review-requested:@me`, `reviewed-by:@me -author:@me`, `mentions:@me`.
2. Fetch details only for items whose `updated_at` moved, always with the saved ETag, one request after another.
3. Compare comments, review requests and mentions with what was last seen. A commit also moves `updated_at`, but it only causes a fetch, never a notification.
4. Once a minute, read `/notifications`: a mention already read on GitHub loses its dot. GitHub asks for 60 s between calls there (`X-Poll-Interval`).
5. Read the `X-RateLimit-*` headers. If one counter runs low, slow down by itself, and obey `Retry-After`.

**A refresh never empties the list.** The rows, the selection and the scroll position stay, and only the refresh icon turns. Changes go in when the answer arrives. "Nothing waiting" stays up too while it refreshes.

The gray placeholder rows are only for the first check after sign-in, when there is no list yet. The last list is saved on this Mac, so a restart shows it right away.

When limited or offline, keep the last list, dim the count, and say how old it is.

After you review, one search can list the old request for a moment longer. A request only counts when something happened on the PR after your last review.

## Sign-in

Signing in does not change the limits: GitHub counts personal tokens, OAuth apps and GitHub Apps that act for you together, per user. What avoids the limit is the refresh above.

The GitHub CLI login (`gh auth token`), read at launch and after a 401, is the only way in for now. "Sign in with GitHub" (an OAuth app with device flow) can come later, if people without `gh` want the app.

## Stack

Swift 6, SwiftUI in AppKit windows: `NSStatusItem` for the icon, a borderless `NSPanel` at the notch, `SMAppService` for login. The notch comes from `NSScreen.safeAreaInsets` and `auxiliaryTopLeftArea` / `auxiliaryTopRightArea`. No third-party packages.

The glow is worked out point by point in a small bitmap, 20 times a second. Blurring shapes with SwiftUI looked the same and took twice the work.

The open list casts a large, soft shadow, strongest below it. It is a window of its own behind the list, under the menu bar, and clicks go through it.

`assist-lite --pictures folder` draws every state with made-up PRs into PNG files, to check a change to the looks. `ASSIST_LITE_HOME` moves the saved list, to try the app without touching yours.

## With assist

- Two apps in one repository: `lite/` is a Swift package, assist stays in Rust. Neither needs the other to build, install or run.
- assist lite opens at login: it is most useful while assist is closed.
- The count at the notch is assist lite's alone; assist shows nothing there.
- Later: an `assist://` link, so a row can offer "Open in assist".

## Decided by default, easy to change

- First launch: comments and mentions from the last 7 days are listed, without a dot. Older ones are left alone.
- Reading a mention or comment on GitHub acknowledges it too, as GitHub's own inbox tells.
- Quoted text and code do not count as a mention.
- Enter closes the list, because the browser takes over.
