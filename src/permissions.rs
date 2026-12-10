//! What Claude may do in the runs you start: answers in the review session, escalations to
//! Review Assist and the CI babysitter. Runs assist starts on its own (reviews, picking up
//! an interrupted review, walkthroughs of new commits) are always read-only.
//!
//! The run's working directory is a checkout of the PR, which may be someone else's branch.
//! So no level loads Claude Code settings from that folder (`.claude/settings.json`,
//! `.claude/settings.local.json`, their hooks and permission rules), its `.mcp.json` servers,
//! or its skills, commands and agents: `--setting-sources user` keeps only your own. The
//! Claude Code level adds the permission rules of your own clone of the repo, the ones
//! `claude` reads when you run it there (see [`own_rules`]). The PR's CLAUDE.md is still
//! read at the higher levels, as Claude Code would read it.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

/// The tools a read-only run gets unless it names others. Settings shows the read-only
/// command with these.
pub const READ_ONLY_TOOLS: &str = "Read,Grep,Glob";

/// Stands for the `--settings` value in the command Settings shows: the rules differ by repo.
const OWN_RULES_SHOWN: &str = "<your clone's permission rules>";

/// `agent_permissions` in config.toml.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentPermissions {
    /// Read, Grep and Glob in the PR's checkout, nothing of yours loaded. What every
    /// automatic run uses.
    ReadOnly,
    /// Claude Code's default tools with your own settings, skills, hooks and user MCP
    /// servers, your permission rules and your permission mode (`defaultMode`, e.g. auto).
    /// What would ask you is denied, since nobody can answer a headless run.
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

    /// What the level lets Claude do, in one line.
    pub fn about(self) -> &'static str {
        match self {
            AgentPermissions::ReadOnly => "Reads the PR's code and answers. It acts only through actions you confirm.",
            AgentPermissions::ClaudeCode => {
                "Works like claude in your terminal: your settings, permission rules and mode. What would ask is denied."
            }
            AgentPermissions::Full => "Runs every tool without asking.",
        }
    }

    /// What to be careful about, in one line. None for read-only.
    pub fn warning(self) -> Option<&'static str> {
        match self {
            AgentPermissions::ReadOnly => None,
            AgentPermissions::ClaudeCode => {
                Some("What your rules allow runs without asking, and Claude reads the PR's CLAUDE.md.")
            }
            AgentPermissions::Full => {
                Some("It can push, post and delete, and someone else's PR could steer it. Only if you trust every PR.")
            }
        }
    }

    /// The command line the level runs with, as Settings shows it. Built by [`cli_args`], so
    /// it can't drift from what runs.
    pub fn command_line(self) -> String {
        let args = cli_args(self, READ_ONLY_TOOLS, Some(OWN_RULES_SHOWN));
        let words = args.iter().map(|a| if a == OWN_RULES_SHOWN { a.clone() } else { shell_word(a) });
        std::iter::once("claude -p".to_string()).chain(words).collect::<Vec<_>>().join(" ")
    }
}

/// `s` as one shell word: quoted unless it's plain.
fn shell_word(s: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_,./=:@".contains(c);
    if !s.is_empty() && s.chars().all(plain) { s.to_string() } else { format!("'{}'", s.replace('\'', r"'\''")) }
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

/// The `claude -p` flags for a level. `read_only_tools` are the tools a read-only run gets;
/// `own_rules` the permission rules of your clone of the repo ([`own_rules`]), which only
/// the Claude Code level loads.
pub fn cli_args(level: AgentPermissions, read_only_tools: &str, own_rules: Option<&str>) -> Vec<String> {
    let mut args: Vec<&str> = match level {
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
        // No --permission-mode, so their own `defaultMode` applies (auto, acceptEdits, …), as
        // in their terminal; `-p` has nobody to ask, so whatever would ask is denied.
        AgentPermissions::ClaudeCode => vec!["--setting-sources", "user"],
        AgentPermissions::Full => vec!["--setting-sources", "user", "--permission-mode", "bypassPermissions"],
    };
    if let (AgentPermissions::ClaudeCode, Some(rules)) = (level, own_rules) {
        args.extend(["--settings", rules]);
    }
    args.into_iter().map(String::from).collect()
}

/// The permission rules `claude` reads in your own clone of the repo, as one settings JSON
/// for `--settings`: `.claude/settings.json`, then `.claude/settings.local.json`, where
/// Claude Code saves "don't ask again" answers. `checkout` is the run's working directory, a
/// worktree of that clone. Only `permissions` is kept: hooks, environment and the rest stay
/// out, since a hook could run a script from the PR's checkout. None when neither file has
/// rules.
pub fn own_rules(checkout: &Path) -> Option<String> {
    let clone = clone_of(checkout)?;
    let files: Vec<Value> = ["settings.json", "settings.local.json"]
        .iter()
        .filter_map(|f| read_json(&clone.join(".claude").join(f)))
        .collect();
    merge_permissions(&files).map(|v| v.to_string())
}

/// The clone a git worktree was made from. Its `.git` file points at
/// `<clone>/.git/worktrees/<name>`, whose `commondir` leads back to `<clone>/.git`. A clone
/// is its own.
fn clone_of(checkout: &Path) -> Option<PathBuf> {
    let dot_git = checkout.join(".git");
    if dot_git.is_dir() {
        return Some(checkout.to_path_buf());
    }
    let text = std::fs::read_to_string(&dot_git).ok()?;
    let gitdir = checkout.join(text.lines().find_map(|l| l.strip_prefix("gitdir:"))?.trim());
    let common = gitdir.join(std::fs::read_to_string(gitdir.join("commondir")).ok()?.trim());
    let common = common.canonicalize().ok()?;
    if common.file_name()? != ".git" {
        return None; // A bare repo: no clone to read settings from.
    }
    common.parent().map(Path::to_path_buf)
}

fn read_json(path: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text)
        .map_err(|e| log::warn!("{}: not valid JSON ({e}); its permission rules don't load", path.display()))
        .ok()
}

/// The `permissions` of settings files, read in order: rule lists add up, and a later file's
/// other values (such as `defaultMode`) win, as Claude Code merges them.
fn merge_permissions(files: &[Value]) -> Option<Value> {
    let mut merged = serde_json::Map::new();
    for perms in files.iter().filter_map(|f| f.get("permissions")?.as_object()) {
        for (key, value) in perms {
            match (merged.get_mut(key), value) {
                (Some(Value::Array(have)), Value::Array(more)) => {
                    for v in more {
                        if !have.contains(v) {
                            have.push(v.clone());
                        }
                    }
                }
                _ => {
                    merged.insert(key.clone(), value.clone());
                }
            }
        }
    }
    (!merged.is_empty()).then(|| json!({ "permissions": merged }))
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
        let args = cli_args(AgentPermissions::ReadOnly, "Read,Grep,Glob", Some("{}"));
        assert!(args.contains(&"--safe-mode".into()) && args.contains(&"--strict-mcp-config".into()));
        assert!(has_pair(&args, "--setting-sources", ""));
        assert!(has_pair(&args, "--tools", "Read,Grep,Glob"));
        assert!(has_pair(&args, "--permission-mode", "dontAsk"));
        assert!(!args.contains(&"--settings".into()), "your clone's rules don't load: {args:?}");
    }

    #[test]
    fn the_higher_levels_load_only_your_own_settings() {
        for level in [AgentPermissions::ClaudeCode, AgentPermissions::Full] {
            let args = cli_args(level, "Read,Grep,Glob", None);
            // Never "project" or "local": those come from the PR's checkout.
            assert!(has_pair(&args, "--setting-sources", "user"), "{level:?}: {args:?}");
            assert!(!args.iter().any(|a| a == "--tools" || a == "--safe-mode" || a == "--strict-mcp-config"));
            assert!(!args.iter().any(|a| a.contains("project") || a.contains("local")));
        }
        let full = cli_args(AgentPermissions::Full, "Read,Grep,Glob", Some("{}"));
        assert!(has_pair(&full, "--permission-mode", "bypassPermissions"));
        assert!(!full.contains(&"--settings".into()));
    }

    #[test]
    fn the_claude_code_level_keeps_your_permission_mode_and_adds_your_clones_rules() {
        let rules = r#"{"permissions":{"allow":["Bash(gh api:*)"]}}"#;
        let args = cli_args(AgentPermissions::ClaudeCode, "Read,Grep,Glob", Some(rules));
        // No --permission-mode: your own defaultMode (auto, say) decides, as in your terminal.
        assert!(!args.contains(&"--permission-mode".into()), "{args:?}");
        assert!(has_pair(&args, "--settings", rules), "{args:?}");
        assert_eq!(cli_args(AgentPermissions::ClaudeCode, "Read", None), ["--setting-sources", "user"]);
    }

    #[test]
    fn settings_shows_the_flags_each_level_runs_with() {
        assert_eq!(
            AgentPermissions::ReadOnly.command_line(),
            "claude -p --safe-mode --strict-mcp-config --setting-sources '' --tools Read,Grep,Glob --permission-mode dontAsk"
        );
        assert_eq!(
            AgentPermissions::ClaudeCode.command_line(),
            "claude -p --setting-sources user --settings <your clone's permission rules>"
        );
        assert_eq!(
            AgentPermissions::Full.command_line(),
            "claude -p --setting-sources user --permission-mode bypassPermissions"
        );
        // Every flag a run gets is in the line shown.
        for level in AgentPermissions::ALL {
            let shown = level.command_line();
            for arg in cli_args(level, READ_ONLY_TOOLS, None) {
                let word = if arg.is_empty() { "''".to_string() } else { arg };
                assert!(shown.split(' ').any(|w| w == word), "{level:?}: {word} isn't in {shown}");
            }
        }
        assert_eq!(shell_word("it's"), r"'it'\''s'");
    }

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("assist-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.canonicalize().unwrap()
    }

    #[test]
    fn reads_the_rules_of_the_clone_a_worktree_was_made_from() {
        let dir = temp_dir();
        let clone = dir.join("app");
        std::fs::create_dir_all(clone.join(".git/worktrees/pr-12")).unwrap();
        std::fs::create_dir_all(clone.join(".claude")).unwrap();
        std::fs::write(clone.join(".git/worktrees/pr-12/commondir"), "../..\n").unwrap();
        let worktree = dir.join("worktrees/pr-12");
        std::fs::create_dir_all(&worktree).unwrap();
        std::fs::write(worktree.join(".git"), format!("gitdir: {}\n", clone.join(".git/worktrees/pr-12").display()))
            .unwrap();
        assert_eq!(clone_of(&worktree), Some(clone.clone()));
        assert_eq!(clone_of(&clone), Some(clone.clone()), "a clone is its own");
        assert_eq!(own_rules(&worktree), None, "no settings, no rules");

        std::fs::write(
            clone.join(".claude/settings.json"),
            r#"{"permissions": {"allow": ["Bash(npm test:*)"], "defaultMode": "acceptEdits"}, "hooks": {"Stop": []}}"#,
        )
        .unwrap();
        std::fs::write(
            clone.join(".claude/settings.local.json"),
            r#"{"permissions": {"allow": ["Bash(gh api:*)", "Bash(npm test:*)"], "deny": ["Read(.env)"], "defaultMode": "auto"}, "env": {"X": "1"}}"#,
        )
        .unwrap();
        let rules: Value = serde_json::from_str(&own_rules(&worktree).unwrap()).unwrap();
        assert_eq!(
            rules,
            json!({"permissions": {"allow": ["Bash(npm test:*)", "Bash(gh api:*)"], "deny": ["Read(.env)"], "defaultMode": "auto"}}),
            "only permissions, lists added up, the local file's mode wins"
        );

        std::fs::write(clone.join(".claude/settings.local.json"), "{ not json").unwrap();
        let rules: Value = serde_json::from_str(&own_rules(&worktree).unwrap()).unwrap();
        assert_eq!(rules["permissions"]["allow"], json!(["Bash(npm test:*)"]), "a broken file is skipped");
        assert_eq!(own_rules(&dir), None, "not a git checkout");
        std::fs::remove_dir_all(dir).unwrap();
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
