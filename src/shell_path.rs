//! An app opened from Finder or the Dock starts with the bare system PATH, which misses
//! gh, claude and Homebrew's git. assist takes PATH from your login shell instead, the way
//! a terminal would see it. It takes `CLAUDE_CONFIG_DIR` too when your shell sets one, so
//! `claude` reads the same settings, permission rules and login as in your terminal.

use std::io::IsTerminal as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const MARK: &str = "__assist_path__";

/// What assist takes from the login shell.
#[derive(Debug, PartialEq)]
struct ShellEnv {
    path: String,
    /// Empty when the shell doesn't set it.
    claude_config_dir: String,
}

/// Call first thing in `main`, before any thread starts: it changes the process environment.
/// Returns what it did, for the log.
pub fn adopt() -> Option<String> {
    if std::io::stdin().is_terminal() {
        return None; // Started from a terminal, which already has the user's PATH.
    }
    let found = from_login_shell();
    let mut dirs: Vec<PathBuf> = match &found {
        Ok(env) => std::env::split_paths(&env.path).collect(),
        Err(_) => std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect(),
    };
    // Where the tools usually live, in case the shell didn't say.
    let home = dirs::home_dir().unwrap_or_default();
    for extra in [
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
        home.join(".local/bin"),
        home.join(".claude/local"),
    ] {
        if extra.is_dir() && !dirs.contains(&extra) {
            dirs.push(extra);
        }
    }
    let joined = std::env::join_paths(&dirs).ok()?;
    // SAFETY: called before any other thread exists, so nothing reads the environment meanwhile.
    unsafe { std::env::set_var("PATH", &joined) };
    Some(match found {
        Ok(env) => {
            let mut note = "PATH taken from the login shell".to_string();
            if !env.claude_config_dir.is_empty() && std::env::var_os("CLAUDE_CONFIG_DIR").is_none() {
                // SAFETY: as above.
                unsafe { std::env::set_var("CLAUDE_CONFIG_DIR", &env.claude_config_dir) };
                note.push_str(&format!(", and CLAUDE_CONFIG_DIR ({})", env.claude_config_dir));
            }
            note
        }
        Err(e) => format!("couldn't read PATH from the login shell ({e}); using the usual places"),
    })
}

fn from_login_shell() -> Result<ShellEnv, String> {
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    // Output goes to a file, not a pipe: reading a pipe while waiting would need a thread.
    let out_path = std::env::temp_dir().join(format!("assist-path-{}", std::process::id()));
    let out = std::fs::File::create(&out_path).map_err(|e| e.to_string())?;
    // Interactive and login, so both .zprofile and .zshrc are read.
    let mut child = Command::new(&shell)
        .args(["-l", "-i", "-c", &format!("printf '{MARK}%s{MARK}%s{MARK}' \"$PATH\" \"$CLAUDE_CONFIG_DIR\"")])
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("starting {shell}: {e}"))?;
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Ok(s),
            Ok(None) if start.elapsed() > Duration::from_secs(5) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(format!("{shell} took longer than 5 seconds"));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => break Err(e.to_string()),
        }
    };
    let text = std::fs::read_to_string(&out_path).unwrap_or_default();
    let _ = std::fs::remove_file(&out_path);
    status?;
    parse(&text).ok_or_else(|| format!("{shell} didn't print a PATH"))
}

/// The values between the marks; anything the shell's startup files print around them is ignored.
fn parse(text: &str) -> Option<ShellEnv> {
    let start = text.find(MARK)? + MARK.len();
    let mut parts = text[start..].split(MARK);
    let (path, config_dir) = (parts.next()?, parts.next()?);
    parts.next()?; // The closing mark.
    (!path.is_empty()).then(|| ShellEnv { path: path.to_string(), claude_config_dir: config_dir.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_path_among_startup_noise() {
        let text = format!("Welcome!\n{MARK}/opt/homebrew/bin:/usr/bin{MARK}{MARK}\nbye");
        let env = parse(&text).unwrap();
        assert_eq!(env.path, "/opt/homebrew/bin:/usr/bin");
        assert_eq!(env.claude_config_dir, "");
        assert_eq!(parse("nothing here"), None);
        assert_eq!(parse(&format!("{MARK}{MARK}{MARK}")), None);
        assert_eq!(parse(&format!("{MARK}/usr/bin{MARK}/Users/me/.claude-work")), None, "cut off");
    }

    #[test]
    fn takes_the_claude_config_dir_your_shell_sets() {
        let env = parse(&format!("{MARK}/usr/bin{MARK}/Users/me/.claude-work{MARK}")).unwrap();
        assert_eq!(env.claude_config_dir, "/Users/me/.claude-work");
    }
}
