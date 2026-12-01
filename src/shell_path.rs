//! An app opened from Finder or the Dock starts with the bare system PATH, which misses
//! gh, claude and Homebrew's git. assist takes PATH from your login shell instead, the way
//! a terminal would see it.

use std::io::IsTerminal as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const MARK: &str = "__assist_path__";

/// Call first thing in `main`, before any thread starts: it changes the process environment.
/// Returns what it did, for the log.
pub fn adopt() -> Option<String> {
    if std::io::stdin().is_terminal() {
        return None; // Started from a terminal, which already has the user's PATH.
    }
    let found = from_login_shell();
    let mut dirs: Vec<PathBuf> = match &found {
        Ok(p) => std::env::split_paths(p).collect(),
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
        Ok(_) => "PATH taken from the login shell".to_string(),
        Err(e) => format!("couldn't read PATH from the login shell ({e}); using the usual places"),
    })
}

fn from_login_shell() -> Result<String, String> {
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    // Output goes to a file, not a pipe: reading a pipe while waiting would need a thread.
    let out_path = std::env::temp_dir().join(format!("assist-path-{}", std::process::id()));
    let out = std::fs::File::create(&out_path).map_err(|e| e.to_string())?;
    // Interactive and login, so both .zprofile and .zshrc are read.
    let mut child = Command::new(&shell)
        .args(["-l", "-i", "-c", &format!("printf '{MARK}%s{MARK}' \"$PATH\"")])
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

/// The PATH between the marks; anything the shell's startup files print around it is ignored.
fn parse(text: &str) -> Option<String> {
    let start = text.find(MARK)? + MARK.len();
    let end = start + text[start..].find(MARK)?;
    let path = &text[start..end];
    (!path.is_empty()).then(|| path.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_path_among_startup_noise() {
        let text = format!("Welcome!\n{MARK}/opt/homebrew/bin:/usr/bin{MARK}\nbye");
        assert_eq!(parse(&text).as_deref(), Some("/opt/homebrew/bin:/usr/bin"));
        assert_eq!(parse("nothing here"), None);
        assert_eq!(parse(&format!("{MARK}{MARK}")), None);
    }
}
