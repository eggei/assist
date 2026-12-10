//! Keyboard shortcuts: the named actions assist offers, their default key combinations, and
//! the overrides kept in config.toml's `[shortcuts]` table. Pure, so it is tested here; the
//! keymap and the actions themselves live in `app::shortcuts`.

use std::collections::BTreeMap;
use std::fmt;

/// An action you can run from the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Shortcut {
    /// Approve the PR from the Review tab, after a confirmation.
    Approve,
    /// Focus the review session's box, quoting any selected text.
    AskSession,
    /// Ask what the review session's box holds in Claude Code in the terminal.
    AskInClaudeCode,
    /// Get the latest on the open PR from GitHub, like the refresh button in its header.
    RefreshPr,
    /// Review the open PR again from the start, like Re-review in its right-click menu.
    ReReview,
    /// Open the PR on GitHub in the browser.
    OpenOnGithub,
    /// Select the next PR in the PR list.
    NextPr,
    /// Select the previous PR in the PR list.
    PreviousPr,
}

/// Where a shortcut works. Two shortcuts on the same keys clash only where both work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Anywhere in the window, outside text boxes that use the same keys.
    Window,
    /// Anywhere in the PR view.
    PrView,
    /// Anywhere in the Review tab, its text boxes included.
    ReviewTab,
    /// While typing in the review session's box.
    SessionInput,
}

impl Scope {
    fn overlaps(self, other: Scope) -> bool {
        let wide = |s: Scope| matches!(s, Scope::Window | Scope::PrView);
        self == other || wide(self) || wide(other)
    }
}

impl Shortcut {
    pub const ALL: [Shortcut; 8] = [
        Shortcut::Approve,
        Shortcut::AskSession,
        Shortcut::AskInClaudeCode,
        Shortcut::RefreshPr,
        Shortcut::ReReview,
        Shortcut::OpenOnGithub,
        Shortcut::NextPr,
        Shortcut::PreviousPr,
    ];

    /// The name in config.toml's `[shortcuts]` table.
    pub fn id(self) -> &'static str {
        match self {
            Shortcut::Approve => "approve",
            Shortcut::AskSession => "ask_session",
            Shortcut::AskInClaudeCode => "ask_in_claude_code",
            Shortcut::RefreshPr => "refresh_pr",
            Shortcut::ReReview => "re_review",
            Shortcut::OpenOnGithub => "open_on_github",
            Shortcut::NextPr => "next_pr",
            Shortcut::PreviousPr => "previous_pr",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Shortcut::Approve => "Approve",
            Shortcut::AskSession => "Ask the review session",
            Shortcut::AskInClaudeCode => "Ask in Claude Code",
            Shortcut::RefreshPr => "Refresh the PR",
            Shortcut::ReReview => "Review again",
            Shortcut::OpenOnGithub => "Open on GitHub",
            Shortcut::NextPr => "Next PR",
            Shortcut::PreviousPr => "Previous PR",
        }
    }

    /// When it works and what it does, for the Settings view.
    pub fn about(self) -> &'static str {
        match self {
            Shortcut::Approve => {
                "In the Review tab, even while typing: asks to approve the PR, like the Approve \
                 button. Enter confirms, Esc cancels."
            }
            Shortcut::AskSession => {
                "Anywhere in a PR: puts the cursor in the review session's box, with any text you \
                 selected quoted in it."
            }
            Shortcut::AskInClaudeCode => {
                "In the review session's box: asks it in Claude Code, like the Claude Code button."
            }
            Shortcut::RefreshPr => {
                "Anywhere in a PR: gets the latest on it from GitHub (reviews, CI, new commits, \
                 comments, the description), like the refresh button next to its title."
            }
            Shortcut::ReReview => {
                "Anywhere in a PR: reviews it again from the start, like Re-review in the PR \
                 list's right-click menu. Before its first review, reviews it."
            }
            Shortcut::OpenOnGithub => "Anywhere in a PR: opens it on GitHub in your browser.",
            Shortcut::NextPr => "Anywhere but a text box: selects the PR below the open one in the PR list.",
            Shortcut::PreviousPr => "Anywhere but a text box: selects the PR above the open one in the PR list.",
        }
    }

    pub fn scope(self) -> Scope {
        match self {
            Shortcut::Approve => Scope::ReviewTab,
            Shortcut::AskSession | Shortcut::RefreshPr | Shortcut::ReReview | Shortcut::OpenOnGithub => Scope::PrView,
            Shortcut::AskInClaudeCode => Scope::SessionInput,
            Shortcut::NextPr | Shortcut::PreviousPr => Scope::Window,
        }
    }

    pub fn default_combo(self) -> Combo {
        let (cmd, shift, key) = match self {
            Shortcut::Approve | Shortcut::AskInClaudeCode => (true, false, "enter"),
            Shortcut::AskSession => (true, true, "c"),
            Shortcut::RefreshPr => (true, false, "r"),
            Shortcut::ReReview => (true, true, "r"),
            Shortcut::OpenOnGithub => (true, true, "o"),
            Shortcut::NextPr => (false, true, "down"),
            Shortcut::PreviousPr => (false, true, "up"),
        };
        Combo { cmd, ctrl: false, alt: false, shift, key: key.into() }
    }
}

/// A key with the modifiers held down for it, e.g. Cmd+Shift+C.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Combo {
    pub cmd: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// The key as GPUI names it: a lowercase letter or digit, or a name such as `enter`.
    pub key: String,
}

const MODIFIER_KEYS: [&str; 12] =
    ["cmd", "command", "platform", "super", "ctrl", "control", "alt", "option", "shift", "fn", "function", "capslock"];

impl Combo {
    /// Reads a combination as config.toml writes it (`cmd-shift-c`). `+` also separates, and
    /// names are read without regard to case, so `Cmd+Shift+C` works too.
    pub fn parse(text: &str) -> Result<Combo, String> {
        let text = text.trim();
        let is_sep = |c: char| c == '-' || c == '+';
        // A combination ending in its separator twice (`cmd--`) is for the separator key itself.
        let (mods, key) = match text.char_indices().last() {
            Some((i, c)) if is_sep(c) && text[..i].ends_with(is_sep) => (&text[..i - 1], c.to_string()),
            _ => match text.rfind(is_sep) {
                Some(i) => (&text[..i], text[i + 1..].to_string()),
                None => ("", text.to_string()),
            },
        };
        let mut combo = Combo { cmd: false, ctrl: false, alt: false, shift: false, key: normalize_key(&key) };
        if combo.key.is_empty() {
            return Err(format!("“{text}” has no key"));
        }
        if MODIFIER_KEYS.contains(&combo.key.as_str()) {
            return Err(format!("“{text}” is only modifiers"));
        }
        for m in mods.split(is_sep).filter(|m| !m.is_empty()) {
            match m.to_ascii_lowercase().as_str() {
                "cmd" | "command" | "super" | "platform" | "meta" => combo.cmd = true,
                "ctrl" | "control" => combo.ctrl = true,
                "alt" | "option" | "opt" => combo.alt = true,
                "shift" => combo.shift = true,
                other => return Err(format!("“{other}” isn't a modifier")),
            }
        }
        Ok(combo)
    }

    /// Whether the combination can be a shortcut: it needs Cmd, Ctrl or Option (Shift alone
    /// just types), unless the key is a function key, or Shift is held with a key that
    /// doesn't type, such as an arrow.
    pub fn is_usable(&self) -> bool {
        self.cmd || self.ctrl || self.alt || is_function_key(&self.key) || (self.shift && is_navigation_key(&self.key))
    }

    /// As the Mac shows it in menus, e.g. ⇧⌘C: the modifiers in macOS's order (⌃⌥⇧⌘), then
    /// the key as a glyph (↵ ⎋ ⇥ ␣ ← → ↑ ↓) or uppercased. Settings, tooltips and the hints
    /// on buttons all show keys this way.
    pub fn symbols(&self) -> String {
        let mut out = String::new();
        for (on, sym) in [(self.ctrl, '⌃'), (self.alt, '⌥'), (self.shift, '⇧'), (self.cmd, '⌘')] {
            if on {
                out.push(sym);
            }
        }
        let key = match self.key.as_str() {
            "enter" => "↵".to_string(),
            "escape" => "⎋".to_string(),
            "tab" => "⇥".to_string(),
            "space" => "␣".to_string(),
            "backspace" => "⌫".to_string(),
            "delete" => "⌦".to_string(),
            "up" => "↑".to_string(),
            "down" => "↓".to_string(),
            "left" => "←".to_string(),
            "right" => "→".to_string(),
            "pageup" => "Page Up".to_string(),
            "pagedown" => "Page Down".to_string(),
            "home" => "Home".to_string(),
            "end" => "End".to_string(),
            k if k.chars().count() == 1 || is_function_key(k) => k.to_uppercase(),
            k => {
                let mut c = k.chars();
                c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
            }
        };
        out.push_str(&key);
        out
    }
}

/// As config.toml and GPUI's keymap write it, e.g. `shift-cmd-c`.
impl fmt::Display for Combo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (on, name) in [(self.ctrl, "ctrl-"), (self.alt, "alt-"), (self.shift, "shift-"), (self.cmd, "cmd-")] {
            if on {
                f.write_str(name)?;
            }
        }
        f.write_str(&self.key)
    }
}

fn normalize_key(key: &str) -> String {
    let key = key.trim().to_lowercase();
    match key.as_str() {
        "return" => "enter".into(),
        "esc" => "escape".into(),
        _ => key,
    }
}

/// A key that moves rather than types.
fn is_navigation_key(key: &str) -> bool {
    matches!(key, "up" | "down" | "left" | "right" | "pageup" | "pagedown" | "home" | "end")
}

fn is_function_key(key: &str) -> bool {
    key.strip_prefix('f').is_some_and(|n| n.parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)))
}

/// What a shortcut's keys are, given config.toml's overrides. A shortcut without an override
/// has its default; an empty override removes it; one that doesn't parse is ignored.
pub fn binding(overrides: &BTreeMap<String, String>, s: Shortcut) -> Option<Combo> {
    match overrides.get(s.id()) {
        None => Some(s.default_combo()),
        Some(v) if v.trim().is_empty() => None,
        Some(v) => Some(Combo::parse(v).unwrap_or_else(|_| s.default_combo())),
    }
}

/// Every shortcut and its keys, in the order Settings lists them.
pub fn all(overrides: &BTreeMap<String, String>) -> Vec<(Shortcut, Option<Combo>)> {
    Shortcut::ALL.iter().map(|&s| (s, binding(overrides, s))).collect()
}

/// Gives a shortcut new keys, or none. Its default needs no override.
pub fn set(overrides: &mut BTreeMap<String, String>, s: Shortcut, combo: Option<Combo>) {
    match combo {
        Some(c) if c == s.default_combo() => {
            overrides.remove(s.id());
        }
        Some(c) => {
            overrides.insert(s.id().into(), c.to_string());
        }
        None => {
            overrides.insert(s.id().into(), String::new());
        }
    }
}

pub fn is_default(overrides: &BTreeMap<String, String>, s: Shortcut) -> bool {
    binding(overrides, s) == Some(s.default_combo())
}

/// Keys assist or the text boxes already use, everywhere.
const BUILT_IN: [(&str, &str); 14] = [
    ("cmd-q", "Quit"),
    ("cmd-1", "Overview tab"),
    ("cmd-2", "Walkthrough tab"),
    ("cmd-3", "Files tab"),
    ("cmd-4", "Review tab"),
    ("cmd-f", "Find"),
    ("cmd-g", "Find next"),
    ("shift-cmd-g", "Find previous"),
    ("cmd-c", "Copy"),
    ("cmd-x", "Cut"),
    ("cmd-v", "Paste"),
    ("cmd-a", "Select all"),
    ("cmd-z", "Undo"),
    ("shift-cmd-z", "Redo"),
];

/// Something else on a shortcut's keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Clash {
    /// Another shortcut that works in the same place.
    Shortcut(Shortcut),
    /// One of assist's fixed keys, by name.
    BuiltIn(&'static str),
}

impl Clash {
    pub fn describe(&self) -> String {
        match self {
            Clash::Shortcut(s) => s.label().to_string(),
            Clash::BuiltIn(name) => format!("{name} (built in)"),
        }
    }
}

/// What else uses `s`'s keys where `s` works.
pub fn clashes(bound: &[(Shortcut, Option<Combo>)], s: Shortcut) -> Vec<Clash> {
    let Some(mine) = bound.iter().find(|(b, _)| *b == s).and_then(|(_, c)| c.as_ref()) else {
        return Vec::new();
    };
    let mut out: Vec<Clash> = bound
        .iter()
        .filter(|(o, c)| *o != s && c.as_ref() == Some(mine) && o.scope().overlaps(s.scope()))
        .map(|(o, _)| Clash::Shortcut(*o))
        .collect();
    out.extend(
        BUILT_IN.iter().filter(|(keys, _)| Combo::parse(keys).as_ref() == Ok(mine)).map(|(_, n)| Clash::BuiltIn(n)),
    );
    out
}

/// `text` as a Markdown quote.
pub fn quote(text: &str) -> String {
    let text = text.trim_matches(|c| c == '\n' || c == '\r').trim_end();
    text.lines()
        .map(|l| if l.trim().is_empty() { ">".to_string() } else { format!("> {l}") })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A message with `selection` quoted after what's already written, and an empty line after
/// the quote for the cursor.
pub fn with_quote(existing: &str, selection: &str) -> String {
    let head = existing.trim_end();
    let q = quote(selection);
    if head.is_empty() { format!("{q}\n\n") } else { format!("{head}\n\n{q}\n\n") }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(text: &str) -> Combo {
        Combo::parse(text).unwrap()
    }

    #[test]
    fn reads_and_writes_key_combinations() {
        let combo = c("cmd-shift-c");
        assert!(combo.cmd && combo.shift && !combo.ctrl && !combo.alt);
        assert_eq!(combo.key, "c");
        assert_eq!(combo.to_string(), "shift-cmd-c");
        assert_eq!(c(&combo.to_string()), combo, "round trip");
        assert_eq!(c("Cmd+Shift+C"), combo);
        assert_eq!(c("command-return"), c("cmd-enter"));
        assert_eq!(c("ctrl-alt--").key, "-");
        assert_eq!(c("cmd++").key, "+");
        assert_eq!(c("f5").to_string(), "f5");
        assert!(Combo::parse("").is_err());
        assert!(Combo::parse("cmd-shift").is_err(), "only modifiers");
        assert!(Combo::parse("hyper-k").is_err());
    }

    #[test]
    fn shows_combinations_the_way_macos_menus_do() {
        assert_eq!(c("cmd-shift-c").symbols(), "⇧⌘C");
        assert_eq!(c("cmd-enter").symbols(), "⌘↵");
        // Modifiers come in macOS's order, whatever order they're written in.
        assert_eq!(c("ctrl-alt-shift-cmd-k").symbols(), "⌃⌥⇧⌘K");
        assert_eq!(c("cmd-shift-alt-ctrl-k").symbols(), "⌃⌥⇧⌘K");
        assert_eq!(c("cmd-shift-o").symbols(), "⇧⌘O");
        assert_eq!(c("alt-cmd-k").symbols(), "⌥⌘K");
        // Special keys get their glyphs; a key on its own shows without modifiers.
        assert_eq!(c("enter").symbols(), "↵");
        assert_eq!(c("esc").symbols(), "⎋");
        assert_eq!(c("ctrl-tab").symbols(), "⌃⇥");
        assert_eq!(c("alt-space").symbols(), "⌥␣");
        assert_eq!(c("cmd-left").symbols(), "⌘←");
        assert_eq!(c("cmd-right").symbols(), "⌘→");
        assert_eq!(c("alt-up").symbols(), "⌥↑");
        assert_eq!(c("alt-down").symbols(), "⌥↓");
        assert_eq!(c("0").symbols(), "0");
        assert_eq!(c("alt-f12").symbols(), "⌥F12");
        assert_eq!(c("cmd-pageup").symbols(), "⌘Page Up");
    }

    #[test]
    fn a_shortcut_needs_a_modifier_that_does_not_just_type() {
        assert!(c("cmd-k").is_usable());
        assert!(c("alt-k").is_usable());
        assert!(c("f6").is_usable());
        assert!(!c("k").is_usable());
        assert!(!c("shift-k").is_usable());
        assert!(!c("enter").is_usable());
        // Shift with a key that doesn't type is enough.
        assert!(c("shift-down").is_usable());
        assert!(c("shift-pageup").is_usable());
        assert!(!c("down").is_usable(), "a bare arrow scrolls");
        assert!(!c("shift-enter").is_usable(), "a new line in a text box");
    }

    #[test]
    fn overrides_change_remove_and_reset_shortcuts() {
        let mut o = BTreeMap::new();
        assert_eq!(binding(&o, Shortcut::AskSession), Some(c("cmd-shift-c")));
        assert_eq!(binding(&o, Shortcut::OpenOnGithub), Some(c("cmd-shift-o")));
        assert_eq!(binding(&o, Shortcut::NextPr), Some(c("shift-down")));
        assert_eq!(binding(&o, Shortcut::PreviousPr), Some(c("shift-up")));
        assert_eq!(Shortcut::NextPr.default_combo().symbols(), "⇧↓");
        assert!(is_default(&o, Shortcut::AskSession));

        set(&mut o, Shortcut::AskSession, Some(c("cmd-k")));
        assert_eq!(o.get("ask_session").map(String::as_str), Some("cmd-k"));
        assert_eq!(binding(&o, Shortcut::AskSession), Some(c("cmd-k")));
        assert!(!is_default(&o, Shortcut::AskSession));

        set(&mut o, Shortcut::Approve, None);
        assert_eq!(binding(&o, Shortcut::Approve), None, "removed");

        // Setting the default again leaves nothing to save.
        set(&mut o, Shortcut::AskSession, Some(Shortcut::AskSession.default_combo()));
        assert!(!o.contains_key("ask_session"));

        // A value that doesn't parse keeps the default.
        o.insert("ask_in_claude_code".into(), "hyper-x".into());
        assert_eq!(binding(&o, Shortcut::AskInClaudeCode), Some(c("cmd-enter")));
    }

    #[test]
    fn overrides_round_trip_through_config_toml() {
        let mut cfg = crate::config::Config::default();
        set(&mut cfg.shortcuts, Shortcut::AskSession, Some(c("cmd-alt-k")));
        set(&mut cfg.shortcuts, Shortcut::Approve, None);
        let text = toml::to_string_pretty(&cfg).unwrap();
        assert!(text.contains("[shortcuts]"), "{text}");
        let back: crate::config::Config = toml::from_str(&text).unwrap();
        assert_eq!(binding(&back.shortcuts, Shortcut::AskSession), Some(c("cmd-alt-k")));
        assert_eq!(binding(&back.shortcuts, Shortcut::Approve), None);
        assert_eq!(binding(&back.shortcuts, Shortcut::AskInClaudeCode), Some(c("cmd-enter")));
        assert!(back.extra.is_empty());
    }

    #[test]
    fn clashes_are_found_only_where_both_shortcuts_work() {
        let o = BTreeMap::new();
        // The defaults: Approve and Ask in Claude Code share Cmd+Enter, in different boxes.
        let bound = all(&o);
        for s in Shortcut::ALL {
            assert_eq!(clashes(&bound, s), Vec::new(), "{s:?}");
        }

        // Ask the review session works everywhere, so it clashes with both.
        let mut o = BTreeMap::new();
        set(&mut o, Shortcut::AskSession, Some(c("cmd-enter")));
        let bound = all(&o);
        assert_eq!(
            clashes(&bound, Shortcut::AskSession),
            vec![Clash::Shortcut(Shortcut::Approve), Clash::Shortcut(Shortcut::AskInClaudeCode)]
        );
        assert_eq!(clashes(&bound, Shortcut::Approve), vec![Clash::Shortcut(Shortcut::AskSession)]);

        // Assist's own keys.
        set(&mut o, Shortcut::AskSession, Some(c("cmd-f")));
        assert_eq!(clashes(&all(&o), Shortcut::AskSession), vec![Clash::BuiltIn("Find")]);

        // A removed shortcut clashes with nothing.
        set(&mut o, Shortcut::AskSession, None);
        assert_eq!(clashes(&all(&o), Shortcut::AskSession), Vec::new());
    }

    #[test]
    fn selected_text_is_quoted_before_the_cursor() {
        assert_eq!(quote("one\n\ntwo\n"), "> one\n>\n> two");
        assert_eq!(with_quote("", "let x = 1;"), "> let x = 1;\n\n");
        assert_eq!(with_quote("Why?  \n", "\nlet x = 1;\n"), "Why?\n\n> let x = 1;\n\n");
        assert_eq!(quote("    indented()"), ">     indented()", "code keeps its indent");
    }
}
