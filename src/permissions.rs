//! What Claude may do in the runs you start: answers in the review session, escalations to
//! Review Assist and the CI babysitter. Runs assist starts on its own (reviews, picking up
//! an interrupted review, walkthroughs of new commits) are always read-only.
//!
//! The run's working directory is a checkout of the PR, which may be someone else's branch.
//! So no level loads Claude Code settings from that folder (`.claude/settings.json`,
//! `.claude/settings.local.json`, their hooks and permission rules), its `.mcp.json` servers,
//! or its skills, commands and agents: `--setting-sources user` keeps only your own. The
//! PR's CLAUDE.md is still read at the higher levels, as Claude Code would read it.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// `agent_permissions` in config.toml.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentPermissions {
    /// Read, Grep and Glob in the PR's checkout, nothing of yours loaded. What every
    /// automatic run uses.
    ReadOnly,
    /// Claude Code's default tools with your own settings, skills, hooks and user MCP
    /// servers. Only what your permission rules allow runs; everything else is denied.
    ClaudeCode,
    /// Every tool runs without asking (`bypassPermissions`), still with only your settings.
    Full,
}

impl AgentPermissions {
    pub const ALL: [AgentPermissions; 3] =
        [AgentPermissions::ReadOnly, AgentPermissions::ClaudeCode, AgentPermissions::Full];

    pub fn label(self) -> &'static str {
        match self {
            AgentPermissions::ReadOnly => "Read-only",
            AgentPermissions::ClaudeCode => "Your Claude Code permissions (recommended)",
            AgentPermissions::Full => "Full access",
        }
    }

    /// The value in config.toml.
    pub fn key(self) -> &'static str {
        match self {
            AgentPermissions::ReadOnly => "read_only",
            AgentPermissions::ClaudeCode => "claude_code",
            AgentPermissions::Full => "full",
        }
    }

    /// What the level lets Claude do.
    pub fn about(self) -> &'static str {
        match self {
            AgentPermissions::ReadOnly => {
                "Claude reads the PR's code and answers. It can't run commands, change files or use your \
                 skills and MCP servers. It acts only through what it proposes in the chat (comments, \
                 reviews, title and description), and you confirm each one. For anything more, continue \
                 in Claude Code."
            }
            AgentPermissions::ClaudeCode => {
                "Claude works like Claude Code in your terminal, with assist's context on the PR. It has \
                 the default tools and your own settings, skills, hooks and user MCP servers. Only what \
                 your Claude Code permission rules already allow runs; anything else is denied, and the \
                 chat shows what was denied with a button to continue in Claude Code."
            }
            AgentPermissions::Full => {
                "Claude runs every tool without asking: shell commands, file edits, git pushes, gh, your \
                 MCP servers. It still loads only your own settings."
            }
        }
    }

    /// What to be careful about. None for read-only.
    pub fn warning(self) -> Option<&'static str> {
        match self {
            AgentPermissions::ReadOnly => None,
            AgentPermissions::ClaudeCode => Some(
                "Anything your allow rules cover runs without a prompt, in a checkout of the PR. Settings, \
                 hooks and MCP servers from the PR's branch never load, but Claude does read its CLAUDE.md, \
                 which someone else may have written.",
            ),
            AgentPermissions::Full => Some(
                "Nothing asks first. Claude can push, post on GitHub, delete files and reach anything your \
                 account can, and text in someone else's PR (code, comments, CLAUDE.md) could steer it. \
                 Use it only if you trust every PR you open in assist.",
            ),
        }
    }
}

/// Reads `agent_permissions`. A value this build doesn't know counts as not set, so assist
/// stays read-only and asks again instead of refusing the whole config.
pub fn lenient<'de, D: Deserializer<'de>>(d: D) -> Result<Option<AgentPermissions>, D::Error> {
    let v = Option::<String>::deserialize(d)?;
    Ok(v.and_then(|s| {
        let level = AgentPermissions::ALL.into_iter().find(|l| l.key() == s.trim());
        if level.is_none() {
            log::warn!(
                "config.toml: agent_permissions = {s:?} isn't read_only, claude_code or full; staying read-only"
            );
        }
        level
    }))
}

/// Who started a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunKind {
    /// assist on its own: reviews, picking one up after a restart, walkthroughs of new
    /// commits. Always read-only.
    Automatic,
    /// You: a question in the review session, its escalation to Review Assist, the CI
    /// babysitter. Runs at the level you picked.
    User,
}

impl RunKind {
    /// The level a run of this kind gets. Read-only until you pick one.
    pub fn level(self, picked: Option<AgentPermissions>) -> AgentPermissions {
        match self {
            RunKind::Automatic => AgentPermissions::ReadOnly,
            RunKind::User => picked.unwrap_or(AgentPermissions::ReadOnly),
        }
    }
}

/// The `claude -p` flags for a level. `read_only_tools` are the tools a read-only run gets.
pub fn cli_args(level: AgentPermissions, read_only_tools: &str) -> Vec<String> {
    let args: Vec<&str> = match level {
        // Nothing of the user's loads either: cheaper and predictable.
        AgentPermissions::ReadOnly => vec![
            "--safe-mode",
            "--strict-mcp-config",
            "--setting-sources",
            "",
            "--tools",
            read_only_tools,
            "--permission-mode",
            "dontAsk",
        ],
        // The user's settings only: never the project or local settings of the PR checkout.
        AgentPermissions::ClaudeCode => vec!["--setting-sources", "user", "--permission-mode", "dontAsk"],
        AgentPermissions::Full => vec!["--setting-sources", "user", "--permission-mode", "bypassPermissions"],
    };
    args.into_iter().map(String::from).collect()
}

/// What Claude wasn't allowed to run, one line each, from the `permission_denials` of a
/// `claude -p` result: `[{"tool_name": "Bash", "tool_use_id": "…", "tool_input": {…}}]`.
/// The same call denied twice shows once.
pub fn denials(list: &[Value]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for d in list {
        let tool = d.get("tool_name").and_then(|t| t.as_str()).unwrap_or("a tool");
        let input = d.get("tool_input");
        let detail = ["command", "file_path", "notebook_path", "path", "url", "pattern"]
            .iter()
            .find_map(|k| input.and_then(|i| i.get(*k)).and_then(|v| v.as_str()))
            .map(|s| one_line(s, 160));
        let line = match detail {
            Some(d) if !d.is_empty() => format!("{tool}: {d}"),
            _ => tool.to_string(),
        };
        if !out.contains(&line) {
            out.push(line);
        }
    }
    out
}

fn one_line(s: &str, max: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() > max { format!("{}…", s.chars().take(max).collect::<String>()) } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn has_pair(args: &[String], flag: &str, value: &str) -> bool {
        args.windows(2).any(|w| w[0] == flag && w[1] == value)
    }

    #[test]
    fn read_only_loads_nothing_of_yours_and_gets_only_the_tools_it_names() {
        let args = cli_args(AgentPermissions::ReadOnly, "Read,Grep,Glob");
        assert!(args.contains(&"--safe-mode".into()) && args.contains(&"--strict-mcp-config".into()));
        assert!(has_pair(&args, "--setting-sources", ""));
        assert!(has_pair(&args, "--tools", "Read,Grep,Glob"));
        assert!(has_pair(&args, "--permission-mode", "dontAsk"));
    }

    #[test]
    fn the_higher_levels_load_only_your_own_settings() {
        for (level, mode) in [(AgentPermissions::ClaudeCode, "dontAsk"), (AgentPermissions::Full, "bypassPermissions")]
        {
            let args = cli_args(level, "Read,Grep,Glob");
            // Never "project" or "local": those come from the PR's checkout.
            assert!(has_pair(&args, "--setting-sources", "user"), "{level:?}: {args:?}");
            assert!(has_pair(&args, "--permission-mode", mode), "{level:?}: {args:?}");
            assert!(!args.iter().any(|a| a == "--tools" || a == "--safe-mode" || a == "--strict-mcp-config"));
            assert!(!args.iter().any(|a| a.contains("project") || a.contains("local")));
        }
    }

    #[test]
    fn automatic_runs_stay_read_only_and_yours_follow_the_level_you_picked() {
        use AgentPermissions::*;
        for picked in [None, Some(ReadOnly), Some(ClaudeCode), Some(Full)] {
            assert_eq!(RunKind::Automatic.level(picked), ReadOnly, "{picked:?}");
        }
        assert_eq!(RunKind::User.level(None), ReadOnly, "read-only until you pick");
        assert_eq!(RunKind::User.level(Some(ClaudeCode)), ClaudeCode);
        assert_eq!(RunKind::User.level(Some(Full)), Full);
    }

    #[test]
    fn reads_the_setting_and_treats_an_unknown_value_as_not_set() {
        #[derive(Deserialize)]
        struct C {
            #[serde(default, deserialize_with = "lenient")]
            agent_permissions: Option<AgentPermissions>,
        }
        let read = |t: &str| toml::from_str::<C>(t).unwrap().agent_permissions;
        assert_eq!(read(""), None);
        assert_eq!(read("agent_permissions = \"claude_code\""), Some(AgentPermissions::ClaudeCode));
        assert_eq!(read("agent_permissions = \"full\""), Some(AgentPermissions::Full));
        assert_eq!(read("agent_permissions = \"read_only\""), Some(AgentPermissions::ReadOnly));
        assert_eq!(read("agent_permissions = \"everything\""), None);
    }

    #[test]
    fn lists_what_was_denied_from_the_cli_result() {
        // As `claude -p` 2.1 reports them in its result.
        let list = json!([
            {"tool_name": "Bash", "tool_use_id": "toolu_1", "tool_input": {"command": "gh issue create --title 'Flaky test'\n  --body x", "description": "Create an issue"}},
            {"tool_name": "Edit", "tool_use_id": "toolu_2", "tool_input": {"file_path": "/w/src/a.rs", "old_string": "a", "new_string": "b"}},
            {"tool_name": "mcp__linear__create_issue", "tool_use_id": "toolu_3", "tool_input": {"title": "x"}},
            {"tool_name": "Bash", "tool_use_id": "toolu_4", "tool_input": {"command": "gh issue create --title 'Flaky test' --body x"}},
            {"tool_use_id": "toolu_5"}
        ]);
        assert_eq!(
            denials(list.as_array().unwrap()),
            vec![
                "Bash: gh issue create --title 'Flaky test' --body x".to_string(),
                "Edit: /w/src/a.rs".into(),
                "mcp__linear__create_issue".into(),
                "a tool".into(),
            ]
        );
        assert!(denials(&[]).is_empty());
    }
}
