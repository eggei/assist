# assist lite

A menu bar and notch app that shows which pull requests are waiting on you, and what is new on your own. This is what it does and why. The code is in [`lite/`](../lite): the rules in `Sources/LiteCore`, with tests, and the app in `Sources/AssistLite`.

## Two tabs

| Tab | Key | Shows | Its orange number |
|---|---|---|---|
| Reviews | `⌘1` | Other people's PRs, and issues that mention you | Everything that waits on you |
| Mine | `⌘2` | Your own open PRs | Those with news |

- One number at the notch or in the menu bar: both together. One glow, for news on either tab.
- Each number stands behind the name of its tab. At zero there is none.
- The list opens on the tab you were last on, also after a restart. The numbers say when there is news on the other one.
- Each tab remembers its selected row while the list is open.
- Your own PRs are only on Mine, also when someone mentions you there.

### Repositories

- On both tabs the PRs stand under their repository, with how many there are. The repositories are in the order of their names, so news never moves them around.
- Inside one: first the rows with something that happened, newest first, then the rest with stacks together.
- A click on the heading folds it, and so does `Space`, `↵` or `←` while the cursor is on it. Each tab has its own folds, and they stay until you open them again, also after a restart.
- Folding hides rows, nothing else: the count, the glow and the dots stay as they are. A folded heading shows "2 new" and an orange dot, in line with the dots of the rows, while there are rows with a dot in it.
- The list opens with the first row selected, or the first heading if everything is folded.

### Pin and move the list

- The pin in the header, or `⌘P`, keeps the list open whatever you do: a click elsewhere, another app, opening a PR, `esc`, `⌘W`, or the shortcut. The shortcut, the notch and the icon in the menu bar then only bring it to the front and give it the keys. The lists of keys leave out `esc` and `⌘W` while it is pinned.
- The pin is an outline while it is off, and filled on a gray square while it is on. A pinned list also has an x at the top right: one click unpins and closes it. Nothing else closes a pinned list, except quitting the app.
- A click on the pin again unpins it and leaves it where it is. After that it closes as always.
- Pinned or not, you can move the list by its header or by any empty part. A row, a button or the list you scroll does what it always does. The header moves it from its buttons too, because little else may be left on the screen.
- Over the left or right edge it keeps its width, and 120 pt of it stay on the screen. Towards the bottom it gets shorter and scrolls, down to 220 pt, which is the header, one row and the footer. Further up it gets its height back. It never goes over the menu bar.
- It keeps its top left corner when its content changes, and grows downwards. It also stays where it opened when the number in the indicator changes or goes away. The next time it opens, it is centered again.
- An unpinned list opens under the notch again the next time. A pinned one opens in its place when the app starts, without taking the keys. If that screen is gone, it goes to the nearest place on one that is there.
- It is on every Space and over full-screen apps, in the same place. Pinned, it is above the windows of other apps, but below the menu bar, the Dock and the dialogs of macOS.
- Pinning takes in no news. A dot leaves only when you open or clear its row, also on a list that is open all day.

## Reviews

| Group | What puts something there | What takes it out |
|---|---|---|
| Waiting for your review | Someone asks you, by name, for a first review | You review it |
| Needs your attention | Someone asks you to review again | You review it |
| Needs your attention | Someone comments on a PR you reviewed | You open it, reply or review. The PR goes back to Reviewed |
| Needs your attention | Someone mentions you in an issue or PR | You open it or reply. It goes back to where it was (below) |
| Reviewed (collapsed) | You reviewed it and it is still open | It is merged or closed, or it needs you again |
| Reviewed, on top | You snoozed it | The time is over, or you wake it |

- The first two groups have no heading of their own: in each repository, what needs your attention is on top, and what waits for your review follows. The tab's number is both together. A PR counts once.
- Reviewed is one section at the bottom, for all repositories.
- A row that needs your attention says why in its first line, above the title, in orange with a small icon: "Dana mentioned you in a comment", "Re-review request", "New comment".
- Under the title: author, PR number, and a stack mark if it is in a stack. No repository, no time, no "2 of 3".
- **A commit never notifies.** It does not change the count, glow, or bring a PR back.
- Your own comments and comments from bots do not count.
- Review requests to a team do not count, as in assist.
- "Reviewed" means a submitted review. A draft review you never submitted does not count, so a request on that PR stays a first review request.

### Acknowledging

Opening a comment or a mention from the list acknowledges it, at once. Clearing it does the same without opening it. One click covers every unseen comment on that PR. Then it goes back to where it was:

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
- Clearing the item removes the dot without opening GitHub.
- Something new on the same item brings the dot back.
- Replying or reviewing on GitHub also removes it. On first launch, what is already waiting gets no dot.

## Mine

- In each repository, those with news come first, newest on top. Each says what happened above its title.
- The rest follows, with stacks together as on Reviews.
- A mark in front, instead of a face, shows the news or where the PR stands. The same in words follows the number, unless the line above the title says it already.

| News | Says | Color | Opens |
|---|---|---|---|
| Changes requested | "Tomas asked for changes" | Red | The review |
| CI finished and failed | "Checks failed" | Red | The PR's checks |
| The branch cannot be merged | "Conflicts with main", or the branch it merges into | Red | The PR |
| Approval | "Lena approved" | Green | The review |
| Mention | "Dana mentioned you in a comment" | Orange | The comment |
| Comment, or a review without a verdict | "New comment from Priya" | Orange | The oldest new comment |

- With several, the row shows the first of this table. Opening the PR once takes all of them in: the dot and the count go, and the PR moves to the rest.
- Your own comment or reply answers every review and comment before it. Reading the PR in GitHub's inbox does too.
- A commit is never news. Comments and reviews by bots are not either.
- Failed checks are news only when all CI runs of the commit are finished: one failed job says nothing while others still run. They are news once per result, and leave by themselves when a new run starts. Conflicts are news until they are solved, then again if they come back.
- What happened before assist lite first looked at your PRs is no news.

**Where a PR stands**, the first that fits: Draft, Changes requested, Checks failed, Conflicts with main, Ready to merge, Waiting for Priya and Omar, Approved, Checks running, No reviewer yet.

- "Ready to merge" is GitHub's own answer (`mergeable_state` is `clean`), and no review you asked for is missing unless someone approved.
- Each person's last approval or request for changes counts. Asking them again makes it "Waiting for" them.

### Where a click goes on Reviews

| Item | Opens |
|---|---|
| Review request, re-review request, reviewed PR | The PR page |
| New comment | That comment, not the top of the PR |
| Mention | The comment that mentions you; the issue or PR itself if you are mentioned in its description |

- With several unseen comments, it opens the oldest one.
- GitHub gives the address of each comment (`html_url`): `#issuecomment-…` for a comment, `#discussion_r…` for a comment on a line, `#pullrequestreview-…` for a review.

### Stacks

- All PRs of the stack are in the group: "Stack of 3", solid rail, every PR listed.
- The bottom PR of the stack is at the bottom, and the others sit on it in order.
- Some of them: "Part of a stack of 5 · 2 for you", dashed rail, only those PRs, in the same order.
- One of them: a normal row with the stack icon and "in a stack".
- Only PRs of the same group stand together, so a full stack becomes a partial one as you review it.
- Next to "Stack of 3" is the number GitHub gives the stack. A click anywhere on that line, or `⇧↵` on one of its rows, opens the stack on GitHub. That takes in no news and removes no dot.
- PRs that only build on each other's branches, without a stack on GitHub, are shown the same way but have no number.

## Row actions

Right-click a row, with two fingers or with Control, or press `⌘.` on the selected row, to see what you can do with it. From top to bottom:

| Entry | Key | When |
|---|---|---|
| **Open on GitHub**, or **Open the comment**, or **Open the mention** | `↵` | Always. The same as a click on the row |
| **Chat**, or **Resume Chat** | `⌘↵` | Always |
| **Snooze 24 hours**, or **Wake now** on a snoozed row | `⌘⌫` | Reviews only, the rows of Reviewed too |
| **Clear news** | `⌫` | Always, but dimmed if the row has nothing new |
| **Copy link** | `⌘C` | Always, below a line |
| **Open stack #12** | `⇧↵` | Only if GitHub has the PR in a stack |
| **Select**, or **Unselect** on a selected row | `⌘→`, `⌘←` | Always, below a line. Select is dimmed while rows of another repository are selected |

- The right-click selects the row. The menu is for that row, even if the list changes behind it.
- The list stays open behind the menu. A click elsewhere or `esc` closes the menu alone.
- A repository has no menu.
- `⌘.` opens the menu below the selected row, after scrolling to it. On a repository it does nothing.
- The keys work without the menu. While it is open, `↑` `↓` or `J` `K` and `↵` choose an entry, `esc` closes the menu alone, and macOS keeps `⌫` and `⌘⌫` to itself. `J` and `K` move as in the list: they never jump to an entry by its first letter, and the list behind does not move.
- VoiceOver offers the same entries as actions of the row.
- It is the menu of macOS, so it looks and behaves like the ones in other apps.
- On a row that is one of several selected rows, the menu is for all of them: **Open 3 PRs**, **Chat about 3 PRs**, **Snooze 3 PRs, 24 hours** (Reviews only; **Wake 3 PRs** if all are snoozed), **Clear news on 2 PRs** (only those with news count; dimmed if none has any), **Copy 3 links**, **Open stack #12** if all of them are in that stack, then **Unselect** and **Unselect all**. On a row that is not selected it is the menu of that row alone.
- **Unselect all** shows no key in the menu: `esc` closes the menu first.
- It replaced swiping, decided on 2026-12-14. Chat, Snooze and Clear were buttons behind a row that you swiped aside. A row had room for one on each side, and nothing showed that they were there. The menu lists everything, with its key. A row no longer moves, and scrolling is all macOS.

### Chat

- Opens a terminal in your local checkout of the PR's repository and starts `claude` and tells it to wait, so nothing happens before you ask: `Context only. Reply "OK" and wait for my instructions.`, then the link of the PR and, if GitHub has it in a stack, `It is part of the stack #12.`
- The checkout is one of the repositories assist watches, found by its git remotes. If assist does not have it, assist lite asks where it is and remembers the folder. If it is gone later, it asks again.
- Once a PR has a chat, the menu says **Resume Chat**. If its window is still open, that window comes to the front. If not, `claude --resume` goes on with the same session, in the folder it started in.
- Settings can name another command. It gets the same text as its last argument. assist lite cannot resume those, so the menu says Resume Chat only while the window is open.
- The list closes, unless it is pinned, because the terminal takes over. If the terminal does not open, the list comes back and says why, with a button to Settings.
- **Terminal**: "Automatic" is the app that opens scripts on your Mac. You can pick another app, or write your own command: the chat goes where it says `{chat}`, or at the end.
- In Ghostty a chat is a new tab of the front window, or a window if there is none. In other terminals it is whatever they do with a script, mostly a window: opening a tab would take separate code for each app.
- Ghostty is told to open the chat through AppleScript, and Terminal and iTerm to bring its window back, so macOS asks once if assist lite may control them. Other apps open the script as a file.

### Snooze

- The PR moves to the top of Reviewed for 24 hours, with "Snoozed, 23h left". Settings offers 4, 8 and 24 hours, 2 and 3 days, and a week; the choice counts for the next snooze.
- A snoozed PR does not count, glow or show a dot, whatever happens on it.
- When the time is over it goes back to where it was, with a dot, and glows, unless you reviewed it meanwhile. "Wake now" puts it back at once, as it was and without a glow.
- It covers one PR, not its stack. When that PR is merged or closed, it leaves the list. Opening the PR does not end it.

### Clear

- Takes in the news of a row as if you had opened it: a comment or a mention leaves "Needs your attention", your own PR moves to the rest, and a review request only loses its dot.
- Something new brings the row back.

### Undo

- After a snooze or a clear, the footer says what happened, with **Undo** (`⌘Z`), for 8 seconds: "Snoozed for 24 hours", "News cleared", or with several rows "3 PRs snoozed for 24h" and "News on 2 PRs cleared".
- It puts back those PRs alone, and only what is still as the action left it. News that came meanwhile stays news.
- The list goes back too: the tab, the cursor and the selected rows.
- It is for the last snooze or clear only. Waking, opening, copying or chatting takes the offer away.

## Indicator

A ring with a dot of light in it, and the number beside it. On a 100-unit grid: ring radius 44 and line 8, dot radius 19, with a halo out to 40.

| State | Dot | Number |
|---|---|---|
| Something waits on you | Orange (`#e06a2c`), lighter in the middle | The count |
| Nothing waits | Green (`#2fb35c`) | None |
| GitHub cannot be reached, or asks to wait | Gray, no halo, and all of it dimmed | The last count, if there is one |
| GitHub CLI is missing or signed out | None | "!" |
| The first check is not done | None | None |

- **At the notch** (setting, on by default): on the left, black like the notch. It makes the notch 44 pt wider without a number, and 48 pt plus 9 pt per digit with one.
- **In the menu bar** (setting off, or a Mac without a notch): the same as an icon. The ring follows the color of the bar.
- The list hangs from the middle of the notch and the indicator together, and moves along when the number gets wider, until you move or pin it.
- The app icon is still the basketball in its hoop, and the empty list shows that hoop without the ball. The net follows a real one seen from above: each cord crosses its neighbors row by row and leaves an open ring.
- **Glow**: when something new arrives, soft light shows along the whole edge of the notch, about 2 pt thick at the ends and 10 pt in the middle. The swell stays in the middle. Only its outline moves, in small, uneven ripples, and the shades slide through it. They go from deep orange (`#d64e12`) outside to nearly white (`#fff7ee`) right at the edge, and the white is only a touch. The pattern never repeats. Keep it thin: 17 pt was too much. It keeps going until you open the list, by click or by shortcut, and stops early if you deal with everything new on GitHub. If you are in the list already: about 7 s, then it stops. A pinned list that does not have the keys counts as one you do not look at, so the glow goes on until you click it or press the shortcut. Reduce Motion: the light stays still. No glow on first launch.
### Selecting several rows

To open, chat about, snooze, clear or copy several PRs at once.

- `⌘→` selects the row under the cursor and `⌘←` unselects it. `⌘`-click selects a row or unselects it. `⇧`-click selects the rows from the cursor to the one clicked. A plain click still opens the row.
- `⇧↑` `⇧↓` select from the cursor up or down, as in macOS lists: they start from the row where the range began, and going back shrinks it. They stop at the first and last row of the repository; in Reviewed, at the rows next to each other in one repository. The plain arrows and `J` `K` move anywhere and leave the selection alone.
- A selected row has a small teal check on its top left corner, and a teal light spreads from it over the row and fades out softly. Each row has its own light, so selected rows next to each other stay apart. The cursor stays gray, under the light.
- All selected rows are in one repository, as a chat runs in the checkout of one repository. While you select, the other repositories are dimmed to half. Selecting a row of another one beeps, and the footer says what to do: "Unselect acme/api first".
- A bar under the list, above the footer, says "3 selected in acme/web", with **Unselect all** (`esc`), and the keys that work on a selection. On top it would push every row away from your pointer.
- `↵`, `⌫`, `⌘⌫` and `⌘.` act on all selected rows when the cursor is on one of them, as the menu does. Elsewhere they act on the row under the cursor.
- `⌘C` and `⌘↵` take the selection wherever the cursor is.
  - `⌘C` copies the links, one per line, and the footer says "3 links copied". The selection stays.
  - `⌘↵` opens one new chat with all the links, in the checkout of the repository: `Context only. Reply "OK" and wait for my instructions.`, then the links. Its window is called "3 PRs in acme/web". It is never resumed, and a chat about one of the PRs stays its own.
- After opening, chatting, snoozing or clearing several rows, nothing is selected.
- The first `esc` unselects all and the next one closes the list. A pinned list only unselects.
- Switching tabs or closing the list unselects all. Folding a repository, or closing Reviewed, unselects its rows. A PR that leaves the list on a refresh leaves the selection.

## Keys

| Where | Key | Does |
|---|---|---|
| Anywhere in macOS | `⌃⌥⌘P` (can be changed) | Open or close the list; go to it if it is pinned |
| List | `↑` `↓` or `K` `J` | Move |
| List | `↵` | Open the PR or the comment on GitHub, close the list unless it is pinned |
| List | `⌘↵` | Chat about the PR, or resume its chat; with rows selected, one new chat about all of them |
| List | `⇧↵` | Open the stack of the PR on GitHub, close the list unless it is pinned |
| List | `⌘C` | Copy the link of the PR, or of all selected PRs |
| Reviews | `⌘⌫` | Snooze the PR, or wake it |
| List | `⌘.` | Open the menu of the row |
| List | `⌫` | Clear the news of the row |
| List | `⌘Z` | Undo the last snooze or clear, while the footer offers it |
| List | `⇧↑` `⇧↓` | Select the rows above or below, in the same repository |
| List | `⌘→` `⌘←` | Select the row, or unselect it |
| List | `⌘`-click, `⇧`-click | Select a row or unselect it; select the rows up to it |
| List, on a repository | `Space`, `←` `→` | Fold the repository, or open it again |
| List, on a repository | `↵` | The same |
| List | `⌘1` `⌘2` | Go to Reviews or Mine |
| Reviews, not on a repository | `Space` | Open or close Reviewed |
| List | `⌘R` | Refresh now |
| List | `?` | Show or hide the keys in the footer |
| List, Settings | `⌘,` | Switch between list and Settings |
| List, Settings | `⌘P` | Pin the list, or unpin it |
| List, Settings | `esc` | Unselect all if rows are selected; else close the list unless it is pinned; in Settings, back to the list |
| List, Settings | `⌘W` | Close the list unless it is pinned |

- Only `⌃⌥⌘P` is global. The others work only while the list has the keys.
- Register it with `RegisterEventHotKey`: no Accessibility permission needed.
- macOS does not use `⌃⌥⌘P` itself.
- A new shortcut needs at least two modifiers, one of them `⌃` or `⌘`. Compare it with `CopySymbolicHotKeys` and refuse the ones macOS uses. `RegisterEventHotKey` does not report a clash: it accepted `⌘Space` in the test.
- The list is a non-activating `NSPanel` that takes the keys when it opens and gives them back on close. Pinned, it loses them to what you click, and takes them again on a click or the shortcut.
- The footer only says "`?` to see shortcuts". `?` or a click on it lists all keys there, until you press it again or close the list. Each key keeps its place. What the selected row cannot do is dimmed.
- `⌘C` says "Link copied" in the footer for two seconds. On a heading it does nothing, and the clipboard stays as it was, unless rows are selected.
- `←` `→` only fold on a heading. On a row they do nothing, since `⌘←` `⌘→` select.
- `Space` on a heading folds it or opens it again, like a click. Anywhere else it opens or closes Reviewed. Reviewed is no stop of the arrow keys.
- The arrow keys stop at the headings too.
- Once a key has moved the cursor, it has a thin ring, so you find it again. The mouse shows where it is itself, so the ring goes when you point at a row.
- Every button takes clicks over 40 pt of height, also where it looks smaller.
- Other hints sit next to what they do: tabs, Reviewed row, selected row. The icons of the pin, Refresh and Settings turn into their keys while `⌘` is held.
- Quitting has no key: a red **Quit** button sits at the bottom right of the list and of Settings.

## Settings

On a Mac with a notch: show the count at the notch, glow when something new arrives, and a button that shows the glow for 7 seconds, to see it without waiting for news. A Mac without a notch leaves these out, and they stay as they were for a screen with one. Then the shortcut; the chat command; the terminal; how long a snooze lasts; the list of keys; open at login; how often to check GitHub; GitHub account. On a small screen it scrolls.

## Refresh: every 30 seconds

Or every 1, 2 or 5 minutes, as chosen in Settings. Never faster than 30 s: four searches a check, and GitHub allows 30 a minute. A new choice counts at once, from the last check. Also on wake, on `⌘R`, and when the network returns.

When one counter runs low, the wait is 2 minutes, or the chosen one if that is longer. A failed check tries again after 10 s while the last good check is less than the interval and 45 s ago; after that the list says it is old. So a long interval alone never makes it look old.

**Do not use GraphQL for the refresh loop.** GitHub keeps separate hourly counters, and `gh pr` and assist mostly spend the GraphQL one. Use the others:

| Request | Counter | Cost, measured 2026-12-12 |
|---|---|---|
| Four REST searches (`GET /search/issues`) | Search: 30 a minute | 8 a minute; GraphQL and REST unchanged |
| Comments, reviews and events of one changed PR, over REST | REST: 5,000 an hour | 1 per request, 0 if unchanged (ETag, answer 304) |
| `/notifications`, once a minute | REST | 0 if unchanged |
| The same over GraphQL, for comparison | GraphQL: 5,000 points an hour | 120 an hour for the light query, 4,080 for everything |

There is no daily limit in GitHub's docs; the counters start again every hour.

1. At each refresh, run the searches: `user-review-requested:@me`, `reviewed-by:@me -author:@me`, `mentions:@me`, `author:@me`.
2. Fetch details only for items whose `updated_at` moved, always with the saved ETag, at most four items at once.
3. For your own PRs, also read the PR, its check suites (one for each whole CI run) and its commit statuses. Checks and conflicts change without moving `updated_at`, so each quiet PR is asked again about every two minutes, a few per refresh, or at each refresh if that is slower. Unchanged answers cost nothing (ETag).
4. Compare comments, review requests and mentions with what was last seen. A commit also moves `updated_at`, but it only causes a fetch, never a notification.
5. Once a minute, or at each refresh if that is slower, read `/notifications`: a mention already read on GitHub loses its dot. GitHub asks for 60 s between calls there (`X-Poll-Interval`).
6. Read the `X-RateLimit-*` headers. If one counter runs low, slow down by itself, and obey `Retry-After`.

The age of the list and the refresh icon at the top right are one button, "18s ago" and the arrow: both refresh. Then come the pin, Settings and, while pinned, the x.

**A refresh never empties the list.** The rows, the selection and the scroll position stay, and only the refresh icon turns. Changes go in when the answer arrives. "Nothing waiting" stays up too while it refreshes.

The gray placeholder rows are only for the first check after sign-in, when there is no list yet. The last list is saved on this Mac, so a restart shows it right away.

When limited or offline, keep the last list, dim the count, and say how old it is.

After you review, one search can list the old request for a moment longer. A request only counts when something happened on the PR after your last review.

## Sign-in

Signing in does not change the limits: GitHub counts personal tokens, OAuth apps and GitHub Apps that act for you together, per user. What avoids the limit is the refresh above.

The GitHub CLI login (`gh auth token`), read at launch and after a 401, is the only way in for now. "Sign in with GitHub" (an OAuth app with device flow) can come later, if people without `gh` want the app.

## Motion

Things move to show what happened, and stay out of the way of your keys.

| What | How |
|---|---|
| A row, a stack or a repository leaves or comes in: snooze, clear, wake, undo, fold, Reviewed, a refresh | It fades first, so no text runs through other text. Then the rest closes up, in 0.22 s |
| The bar of a selection | Comes out from behind the footer |
| The check, the light and the dimming of a selection, the orange dot, what the footer says | A short fade |
| A count | The digits roll |
| Settings and back | The page slides in a few points, and the list goes to its new height |
| Opening by a click | A short fade and scale from the notch or the icon |
| Closing | A shorter fade. The keys go to the app below at once |
| A pressed button | Gives way a little. Rows do not |

- Nothing moves for the cursor, the tabs, the keys that show while `⌘` is held, the menus, or opening with the shortcut. You do those all day.
- Every movement starts from where things are, so the next key never waits for the last one.
- With Reduce Motion in System Settings, everything goes to its place at once.

## Stack

Swift 6, SwiftUI in AppKit windows: `NSStatusItem` for the icon, a borderless `NSPanel` at the notch, `SMAppService` for login. The notch comes from `NSScreen.safeAreaInsets` and `auxiliaryTopLeftArea` / `auxiliaryTopRightArea`. No third-party packages.

The glow is worked out point by point in a small bitmap, 20 times a second. Blurring shapes with SwiftUI looked the same and took twice the work.

The open list casts a large, soft shadow in three layers, strongest below it. It is a window of its own behind the list, under the menu bar, and clicks go through it. It follows the height of the list in every frame. The list is the same rounded shape wherever it stands, so nothing about it changes when you move it.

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
- Enter closes the list, unless it is pinned, because the browser takes over.
- A snooze is silent for a new mention or comment too.
- Chats start in the checkout as it is. The PR's branch is not checked out first.
