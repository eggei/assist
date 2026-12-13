# Future work

Ideas that were decided on but not built yet.

## CI babysitter: what's left

**Babysit** is built (`src/babysit.rs` for the rules, `src/app/babysit.rs` for the runs, README "Babysit"). The earlier open points are settled: it pushes with the permission level you picked (assist does the push, never with force), stops after 5 attempts, and stops when the branch moves to a commit it didn't push. Still open:

- Review comments. The babysit skill it's based on also works through new comments and unresolved review threads; babysit only keeps CI green.
- Conflicts with the base branch. A PR that conflicts often has no CI to fix; babysit waits instead of rebasing.
- PRs from forks. Babysit only pushes to a branch on `origin`, so it stops on a PR from a fork.
- A head with no checks at all counts as "waiting for CI" until you stop it.
- Telling you it's done when you aren't looking at assist, for example with a notification.

## New-commit checker for approved PRs

Approved PRs fold into the collapsed **Approved** section at the bottom of the PR list (`PrInfo::is_approved`, `src/ui/sidebar.rs`). They shouldn't stay hidden when they change after approval.

When an approved PR gets new commits (its head moves past the commit you approved, or past the reviewed head, see `PrRecord::is_stale`), a "new commit checker" agent should read only what changed since then. If it finds something you should know about (a behavior change, a risky edit, anything beyond a rebase, a typo fix or a small follow-up to review comments), the PR moves back up into the main list, the "needs your attention" part. The row says why, for example "new commits: changes the retry logic". Otherwise the PR stays folded away.

Open points:

- Which commit counts as "approved": your own approval's commit, from `latestReviews` (needs the review's `commit` field), or the head Review Assist reviewed.
- The checker's prompt and output schema: probably a short verdict, a `needs_attention` flag and one line for the row. It could reuse the Review Assist session (cheap, since it already knows the PR) or run on the fast model against `git diff <approved>..<head>`. The walkthrough of new commits already does the reading: `source::delta` finds what changed (a range-diff after a rebase), and `agent::walk_new_commits` resumes the Review Assist session or starts a fresh one. A checker could add its flag to that run's schema and read it from the `Round`.
- Where its result lives (`PrRecord`), and clearing it once you've looked at the PR again.
