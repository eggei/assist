# Security

## Reporting a vulnerability

Please don't open a public issue for a security problem. Report it privately from this
repository's **Security** tab, under **Report a vulnerability**.
You'll get a reply as soon as possible, and a fix or a plan within a few weeks.

## What assist touches

assist runs on your Mac with your own logins. It's worth knowing what it does with them:

- **GitHub token.** assist never stores a token. To download images from PR descriptions and
  comments, it reads one with `gh auth token` when needed and hands it to `curl` on stdin (never
  on the command line). It sends the token only to `github.com` and `*.githubusercontent.com`.
- **Claude runs.** Reviews run `claude -p` with only the `Read`, `Grep` and `Glob` tools, in a
  worktree assist makes for the PR, with your own settings, skills, hooks and MCP servers turned off.
  PR text and code are untrusted input. A review run can read files, but it can't run commands,
  edit files or reach the network.
- **Open in Claude Code.** This continues the session in your terminal as an ordinary Claude
  Code session with your own tools and permission prompts. Treat what the PR says with the same
  care as any code you didn't write.
- **Local data.** Records, diffs, worktrees and logs live in `~/.assist` (or `$ASSIST_HOME`).

## assist lite: security rules

assist lite, the menu bar and notch app in [`lite/`](lite), has its own rules. What this file says
about assist, such as where its token goes, is not about assist lite.

No change to assist lite may break these rules, and only the maintainer changes a rule. CI checks
them in two ways. Tests in [`lite/Tests`](lite/Tests) check what the code does, such as where a
request may go. [`script/check-lite-rules.sh`](script/check-lite-rules.sh) fails when the code uses
something on its list of what must never appear. The tests only see the code they call, and the
list only finds what it names, so together they catch common breaks but prove nothing.

1. **Chat never checks out a branch or runs anything from a PR.** It opens your checkout as it is and
   gives Claude the link.
2. **The GitHub token stays in memory and goes only to `api.github.com`.**
3. **It only reads from GitHub, never writes.** Your `gh` login can write to GitHub; assist lite only
   uses it to read. To check that in the code: `GitHub.swift` makes every request to the API in one
   function, `send`, as a plain `GET`, and the only `gh` command assist lite runs is `gh auth token`.
   The first of these finds nothing, the second every place that names `gh`:

   ```sh
   grep -rnE 'httpMethod|httpBody|upload' lite/Sources
   grep -rnw gh lite/Sources
   ```
4. **It contacts only GitHub, and has no analytics.** The API is `api.github.com`, and profile
   pictures come from `*.githubusercontent.com`. Your browser and `claude` make their own connections.
5. **No third-party packages.**
6. **It never watches your typing in other apps,** and never asks for Accessibility, Input Monitoring,
   Screen Recording or Full Disk Access.
