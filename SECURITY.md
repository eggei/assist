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
