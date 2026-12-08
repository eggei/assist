use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};

use crate::permissions::{AgentPermissions, RunKind};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Local clones to watch. Each is a path to a git repository.
    pub repos: Vec<PathBuf>,
    /// How often to look for new PRs and review requests.
    pub poll_minutes: u64,
    /// How often to check where the listed PRs stand (reviews, CI, new commits and
    /// comments), in seconds. Never below `source::status::MIN_SECONDS`; the app also keeps it
    /// above what GitHub's rate limit allows for the PRs it watches.
    pub status_seconds: u64,
    /// How often to look for merged PRs and delete what assist kept for them.
    pub cleanup_minutes: u64,
    /// The model behind Review Assist: the deep review of each PR head, and the questions
    /// the review session escalates to it. And the effort it runs at; empty leaves the
    /// CLI's default.
    #[serde(alias = "smart_model")]
    pub assist_model: String,
    pub assist_effort: String,
    /// The model that runs the per-PR review session (answers questions, proposes actions),
    /// and the effort it runs at.
    pub fast_model: String,
    pub fast_effort: String,
    /// Review a PR automatically when it asks for your review on GitHub (a direct request,
    /// not a team one). Nothing else is ever reviewed automatically.
    pub auto_review_requested: bool,
    /// Prefer `gh`. When false (or gh is missing / not logged in), PRs come from remote branches.
    pub use_gh: bool,
    /// Path or name of the Claude Code CLI.
    pub claude_bin: String,
    /// The terminal app "Open in Claude Code" uses, e.g. "Ghostty" or "iTerm". Empty picks
    /// the one that's running (Ghostty, then iTerm), else Terminal.
    pub terminal_app: String,
    /// A Claude run (a review, a question) that takes longer than this is stopped.
    pub agent_timeout_minutes: u64,
    /// What Claude may do in the runs you start (the review session, its escalations, the
    /// CI babysitter): `read_only`, `claude_code` or `full`, see `permissions.rs`. None until
    /// you pick one on the first launch; those runs are read-only meanwhile. Runs assist
    /// starts on its own are always read-only.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "crate::permissions::lenient")]
    pub agent_permissions: Option<AgentPermissions>,
    /// Edited prompt templates by key (see prompts.rs). Missing keys use the default.
    pub prompts: BTreeMap<String, String>,
    /// Keyboard shortcuts with keys other than their defaults, by name (see shortcuts.rs),
    /// e.g. `ask_session = "cmd-k"`. An empty value removes the shortcut.
    pub shortcuts: BTreeMap<String, String>,
    /// The project picked in the top right. None shows every watched repo.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_repo: Option<PathBuf>,
    /// How many reviews run at once while `limit_parallel_reviews` is on. The rest wait in
    /// the queue. At least 1.
    pub max_parallel_reviews: usize,
    /// Off starts every queued review right away, however many there are.
    pub limit_parallel_reviews: bool,
    /// A PR diff up to this size (in KB) goes into the review prompt. A bigger one is left
    /// for Review Assist to read with git in the worktree.
    pub max_inline_diff_kb: usize,
    /// Show around the MacBook notch (or at the top of the menu bar) how many PRs wait for
    /// your review and how many of yours are open.
    pub show_notch: bool,
    /// PRs hidden from the PR list, by key (see `PrInfo::key`). They wait in a folded
    /// "Hidden" section and don't count anywhere, the notch included.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub hidden_prs: BTreeSet<String>,
    /// Widths of the PR list, the review session panel and the Files tab's file list,
    /// as last dragged.
    pub sidebar_width: f32,
    pub session_width: f32,
    pub files_width: f32,
    /// Where the window was when assist last quit. None centers it on the main display.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowFrame>,
    /// Format of this file. A config written by a newer assist is used but never saved.
    pub format: u32,
    /// Settings this build doesn't know (written by a newer assist), kept when it saves.
    #[serde(flatten)]
    pub extra: toml::Table,
    #[serde(skip)]
    pub read_only: bool,
    /// Guidance learned from prompt feedback, by prompt key, appended when a prompt is sent.
    /// Lives in `guidance.json` (see `feedback`), not here. Development only.
    #[serde(skip)]
    pub guidance: BTreeMap<String, String>,
}

/// The window's position and size, in screen points.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowFrame {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Bump when a setting changes meaning in a way an older build would get wrong.
pub const FORMAT: u32 = 1;

impl Default for Config {
    fn default() -> Self {
        Self {
            repos: Vec::new(),
            poll_minutes: 5,
            status_seconds: crate::source::status::DEFAULT_SECONDS,
            cleanup_minutes: 60,
            assist_model: "opus".into(),
            assist_effort: "high".into(),
            fast_model: "opus".into(),
            fast_effort: "low".into(),
            auto_review_requested: true,
            use_gh: true,
            claude_bin: "claude".into(),
            terminal_app: String::new(),
            agent_permissions: None,
            agent_timeout_minutes: 60,
            prompts: BTreeMap::new(),
            shortcuts: BTreeMap::new(),
            active_repo: None,
            max_parallel_reviews: 2,
            limit_parallel_reviews: true,
            max_inline_diff_kb: 350,
            show_notch: true,
            hidden_prs: BTreeSet::new(),
            sidebar_width: 300.,
            session_width: 400.,
            files_width: 260.,
            window: None,
            format: FORMAT,
            extra: toml::Table::new(),
            read_only: false,
            guidance: BTreeMap::new(),
        }
    }
}

fn label(model: &str, effort: &str) -> String {
    match effort.trim() {
        "" => model.to_string(),
        e => format!("{model} · {e}"),
    }
}

pub fn home() -> PathBuf {
    if let Ok(p) = std::env::var("ASSIST_HOME") {
        return PathBuf::from(p);
    }
    dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).join(".assist")
}

pub fn config_path() -> PathBuf {
    home().join("config.toml")
}

impl Config {
    /// The review session's model as shown in the UI, e.g. "opus · low".
    pub fn fast_label(&self) -> String {
        label(&self.fast_model, &self.fast_effort)
    }

    /// Review Assist's model as shown in the UI, e.g. "opus · high".
    pub fn assist_label(&self) -> String {
        label(&self.assist_model, &self.assist_effort)
    }

    /// The permission level a run of this kind gets.
    pub fn permissions_for(&self, kind: RunKind) -> AgentPermissions {
        kind.level(self.agent_permissions)
    }

    /// How many reviews may run at once. None starts every queued review right away.
    pub fn review_limit(&self) -> Option<usize> {
        self.limit_parallel_reviews.then_some(self.max_parallel_reviews)
    }

    /// A hand-edited interval below the fixed floor would risk GitHub's rate limit.
    fn clamp_status_seconds(&mut self) {
        self.status_seconds = self.status_seconds.max(crate::source::status::MIN_SECONDS);
    }

    /// The session used to run on Haiku. A config saved then still says so: run it on Opus
    /// at low effort instead.
    fn retire_haiku(&mut self) {
        if self.fast_model.eq_ignore_ascii_case("haiku") {
            self.fast_model = "opus".into();
            self.fast_effort = "low".into();
        }
    }

    pub fn load() -> Result<Self> {
        let path = config_path();
        if !path.exists() {
            let cfg = Config::default();
            cfg.save()?;
            return Ok(cfg);
        }
        let text = std::fs::read_to_string(&path)?;
        let mut cfg: Config = toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
        // Settings older builds had. The review now writes the PR's title and description itself.
        cfg.extra.remove("title_prompt");
        cfg.prompts.retain(|k, _| k != "title" && k != "rewrite_title");
        cfg.max_parallel_reviews = cfg.max_parallel_reviews.max(1);
        cfg.clamp_status_seconds();
        cfg.retire_haiku();
        if cfg.format > FORMAT {
            cfg.read_only = true;
        } else {
            cfg.format = FORMAT;
        }
        Ok(cfg)
    }

    /// Writes the file atomically (a crash mid-write leaves the old file in place).
    pub fn save(&self) -> Result<()> {
        if self.read_only {
            return Ok(());
        }
        std::fs::create_dir_all(home())?;
        let path = config_path();
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, toml::to_string_pretty(self)?)?;
        std::fs::rename(tmp, path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_reads_the_window_frame() {
        let frame = WindowFrame { x: 10., y: 20., width: 1200., height: 800. };
        let cfg = Config { window: Some(frame), ..Config::default() };
        let back: Config = toml::from_str(&toml::to_string_pretty(&cfg).unwrap()).unwrap();
        assert_eq!(back.window, Some(frame));
        assert_eq!(back.max_parallel_reviews, 2);
    }

    #[test]
    fn reviews_are_limited_to_two_at_once_unless_turned_off() {
        // A config from before the switch keeps its number and the limit.
        let old: Config = toml::from_str("max_parallel_reviews = 3\n").unwrap();
        assert_eq!(old.review_limit(), Some(3));
        assert_eq!(Config::default().review_limit(), Some(2));
        let off = Config { limit_parallel_reviews: false, ..Config::default() };
        let back: Config = toml::from_str(&toml::to_string_pretty(&off).unwrap()).unwrap();
        assert_eq!(back.review_limit(), None);
        assert_eq!(back.max_parallel_reviews, 2, "the number is kept for when the limit is back on");
    }

    #[test]
    fn keeps_settings_it_does_not_know() {
        let text = "repos = []\nnew_setting = 3\n\n[prompts]\nreview = \"x\"\n\n[future_table]\na = 1\n";
        let cfg: Config = toml::from_str(text).unwrap();
        let back: Config = toml::from_str(&toml::to_string_pretty(&cfg).unwrap()).unwrap();
        assert_eq!(back.extra.get("new_setting").and_then(|v| v.as_integer()), Some(3));
        assert!(back.extra.get("future_table").is_some());
        assert_eq!(back.prompts.get("review").map(String::as_str), Some("x"));
    }

    #[test]
    fn saves_and_reads_hidden_prs() {
        let mut cfg = Config::default();
        assert!(!toml::to_string_pretty(&cfg).unwrap().contains("hidden_prs"), "nothing hidden, nothing written");
        cfg.hidden_prs.insert("o_r__pr-7".into());
        let back: Config = toml::from_str(&toml::to_string_pretty(&cfg).unwrap()).unwrap();
        assert!(back.hidden_prs.contains("o_r__pr-7"));
        assert!(back.extra.is_empty());
    }

    #[test]
    fn a_status_interval_below_the_floor_is_raised_to_it() {
        use crate::source::status::{DEFAULT_SECONDS, MIN_SECONDS};
        assert_eq!(Config::default().status_seconds, DEFAULT_SECONDS);
        let mut fast: Config = toml::from_str("status_seconds = 1\n").unwrap();
        fast.clamp_status_seconds();
        assert_eq!(fast.status_seconds, MIN_SECONDS);
        let mut slow: Config = toml::from_str("status_seconds = 120\n").unwrap();
        slow.clamp_status_seconds();
        assert_eq!(slow.status_seconds, 120);
    }

    #[test]
    fn review_assist_runs_on_opus_at_high_effort_unless_set() {
        let cfg = Config::default();
        assert_eq!(cfg.assist_label(), "opus · high");
        // A config saved before the setting existed gets the default.
        let old: Config = toml::from_str("assist_model = \"opus\"\nfast_effort = \"low\"\n").unwrap();
        assert_eq!(old.assist_effort, "high");
        let cli_default: Config = toml::from_str("assist_model = \"sonnet\"\nassist_effort = \"\"\n").unwrap();
        assert_eq!(cli_default.assist_label(), "sonnet");
    }

    #[test]
    fn the_permission_level_is_unset_until_picked_and_round_trips() {
        let cfg = Config::default();
        assert_eq!(cfg.agent_permissions, None);
        assert!(!toml::to_string_pretty(&cfg).unwrap().contains("agent_permissions"));
        assert_eq!(cfg.permissions_for(RunKind::User), AgentPermissions::ReadOnly);
        let picked = Config { agent_permissions: Some(AgentPermissions::ClaudeCode), ..Config::default() };
        let text = toml::to_string_pretty(&picked).unwrap();
        assert!(text.contains("agent_permissions = \"claude_code\""), "{text}");
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.permissions_for(RunKind::User), AgentPermissions::ClaudeCode);
        assert_eq!(back.permissions_for(RunKind::Automatic), AgentPermissions::ReadOnly);
        assert!(back.extra.is_empty());
    }

    #[test]
    fn reads_the_old_model_setting() {
        let cfg: Config = toml::from_str("smart_model = \"sonnet\"\n").unwrap();
        assert_eq!(cfg.assist_model, "sonnet");
        assert!(cfg.extra.is_empty());
    }

    #[test]
    fn a_config_saved_with_haiku_runs_the_session_on_opus_at_low_effort() {
        let mut cfg: Config = toml::from_str("fast_model = \"haiku\"\n").unwrap();
        cfg.retire_haiku();
        assert_eq!((cfg.fast_model.as_str(), cfg.fast_effort.as_str()), ("opus", "low"));
        assert_eq!(cfg.fast_label(), "opus · low");
        let mut chosen: Config = toml::from_str("fast_model = \"sonnet\"\nfast_effort = \"\"\n").unwrap();
        chosen.retire_haiku();
        assert_eq!(chosen.fast_label(), "sonnet");
    }
}
