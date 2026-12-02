//! A log file at `~/.assist/logs/assist.log`, so problems are visible when assist runs
//! from the Dock with no terminal. Also echoed to stderr.

use std::fs::{File, OpenOptions};
use std::io::{IsTerminal as _, Write as _};
use std::path::PathBuf;
use std::sync::Mutex;

use crate::config::home;

const MAX_BYTES: u64 = 5 * 1024 * 1024;

pub fn path() -> PathBuf {
    home().join("logs").join("assist.log")
}

struct Logger {
    file: Option<Mutex<File>>,
}

impl log::Log for Logger {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Info && m.target().starts_with("assist")
    }

    fn log(&self, r: &log::Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        let line = format!("{} {:<5} {}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), r.level(), r.args());
        eprint!("{line}");
        if let Some(f) = &self.file
            && let Ok(mut f) = f.lock()
        {
            let _ = f.write_all(line.as_bytes());
        }
    }

    fn flush(&self) {}
}

/// Starts logging. The previous file is kept as `assist.log.1` once it passes 5 MB.
pub fn init() {
    let path = path();
    let file = path.parent().and_then(|dir| std::fs::create_dir_all(dir).ok()).and_then(|_| {
        if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_BYTES) {
            let _ = std::fs::rename(&path, path.with_extension("log.1"));
        }
        OpenOptions::new().create(true).append(true).open(&path).ok()
    });
    let logger = Box::leak(Box::new(Logger { file: file.map(Mutex::new) }));
    if log::set_logger(logger).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
    // A panic closes assist; without this its message only reaches a terminal, if any.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log::error!("panic: {info}\n{}", std::backtrace::Backtrace::force_capture());
        default_hook(info);
    }));
}

/// Reports an error that stops assist before its window opens. Without a terminal
/// (started from the Dock) it shows a system alert, since stderr goes nowhere.
pub fn fatal(msg: &str) -> ! {
    eprintln!("assist: {msg}");
    if !std::io::stderr().is_terminal() {
        let script = format!(
            "display alert \"assist can't start\" message \"{}\"",
            msg.replace('\\', "\\\\").replace('"', "\\\"")
        );
        let _ = std::process::Command::new("osascript").args(["-e", &script]).status();
    }
    std::process::exit(1)
}
