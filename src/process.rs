//! Every external command assist runs (git, gh, claude) goes through here, so each one
//! - has a timeout,
//! - never waits on a prompt (credentials, confirmations),
//! - can be canceled with the job it belongs to,
//! - is stopped when assist quits.
//!
//! Jobs run on their own threads ([`job`]), not on GPUI's shared executor, because they
//! block for minutes at a time.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::io::{Read as _, Write as _};
use std::os::unix::process::CommandExt as _;
use std::process::{Command, Output, Stdio};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow};

/// The job was canceled by the user. Check with `err.is::<Canceled>()`.
#[derive(Debug)]
pub struct Canceled;

impl std::fmt::Display for Canceled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("canceled")
    }
}

impl std::error::Error for Canceled {}

pub fn is_canceled(e: &anyhow::Error) -> bool {
    e.is::<Canceled>()
}

#[derive(Default)]
struct Registry {
    /// Running process groups, with the job they belong to.
    running: HashMap<u32, Option<String>>,
    canceled: HashSet<String>,
}

static REGISTRY: LazyLock<Mutex<Registry>> = LazyLock::new(Default::default);

fn registry() -> std::sync::MutexGuard<'static, Registry> {
    REGISTRY.lock().unwrap_or_else(|e| e.into_inner())
}

thread_local! {
    static TAG: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn current_tag() -> Option<String> {
    TAG.with(|t| t.borrow().clone())
}

/// Runs `f` on a new thread. Commands it runs belong to `tag`, so [`cancel`] stops them.
/// Starting a job clears an earlier cancel of the same tag.
pub fn job<T: Send + 'static>(
    tag: Option<String>,
    f: impl FnOnce() -> T + Send + 'static,
) -> impl Future<Output = T> + 'static {
    if let Some(t) = &tag {
        registry().canceled.remove(t);
    }
    let (tx, rx) = futures::channel::oneshot::channel();
    std::thread::Builder::new()
        .name(tag.clone().unwrap_or_else(|| "assist-job".into()))
        .spawn(move || {
            TAG.with(|t| *t.borrow_mut() = tag);
            let _ = tx.send(f());
        })
        .expect("starting a job thread");
    async move { rx.await.expect("job thread panicked") }
}

/// Stops every command of `tag` now, and makes the job's later commands fail with [`Canceled`].
pub fn cancel(tag: &str) {
    let pids: Vec<u32> = {
        let mut r = registry();
        r.canceled.insert(tag.to_string());
        r.running.iter().filter(|(_, t)| t.as_deref() == Some(tag)).map(|(p, _)| *p).collect()
    };
    for pid in pids {
        kill_group(pid);
    }
}

/// True when the current job was canceled. For jobs that wait without running a command.
pub fn canceled() -> bool {
    current_tag().is_some_and(|t| registry().canceled.contains(&t))
}

/// Stops every command assist started. Called on quit.
pub fn kill_all() {
    let pids: Vec<u32> = registry().running.keys().copied().collect();
    for pid in pids {
        kill_group(pid);
    }
}

fn kill_group(pid: u32) {
    // Each command leads its own process group, so this also stops what it started.
    unsafe {
        libc::killpg(pid as libc::pid_t, libc::SIGTERM);
    }
}

/// Runs `cmd` to the end and returns its output, whatever its exit status.
/// Fails on timeout or cancel. `stdin` is written to the command's input.
pub fn output(mut cmd: Command, stdin: Option<&[u8]>, timeout: Duration) -> Result<Output> {
    let tag = current_tag();
    if tag.as_ref().is_some_and(|t| registry().canceled.contains(t)) {
        return Err(Canceled.into());
    }
    let program = cmd.get_program().to_string_lossy().into_owned();
    cmd.env("GIT_TERMINAL_PROMPT", "0").env("GH_PROMPT_DISABLED", "1").env("GCM_INTERACTIVE", "never");
    if std::env::var_os("GIT_SSH_COMMAND").is_none() {
        cmd.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
    }
    cmd.process_group(0)
        .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().with_context(|| format!("starting {program}"))?;
    let pid = child.id();
    registry().running.insert(pid, tag.clone());
    let _unregister = Unregister(pid);

    let writer = stdin.map(|data| {
        let mut pipe = child.stdin.take().expect("piped stdin");
        let data = data.to_vec();
        std::thread::spawn(move || {
            let _ = pipe.write_all(&data);
        })
    });
    let read = |mut pipe: Box<dyn std::io::Read + Send>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = pipe.read_to_end(&mut buf);
            buf
        })
    };
    let out = read(Box::new(child.stdout.take().expect("piped stdout")));
    let err = read(Box::new(child.stderr.take().expect("piped stderr")));

    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if tag.as_ref().is_some_and(|t| registry().canceled.contains(t)) {
            kill_group(pid);
            let _ = child.wait();
            return Err(Canceled.into());
        }
        if start.elapsed() > timeout {
            kill_group(pid);
            let _ = child.wait();
            return Err(anyhow!("{program} took longer than {} and was stopped", human(timeout)));
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    // A cancel can kill the command just before the loop above sees the flag.
    if tag.as_ref().is_some_and(|t| registry().canceled.contains(t)) {
        return Err(Canceled.into());
    }
    if let Some(w) = writer {
        let _ = w.join();
    }
    let stdout = out.join().unwrap_or_default();
    let stderr = err.join().unwrap_or_default();
    Ok(Output { status, stdout, stderr })
}

struct Unregister(u32);

impl Drop for Unregister {
    fn drop(&mut self) {
        registry().running.remove(&self.0);
    }
}

fn human(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 120 { format!("{} minutes", s / 60) } else { format!("{s} seconds") }
}

/// Sleeps for `d`, waking early (with [`Canceled`]) when the current job is canceled.
pub fn sleep(d: Duration) -> Result<()> {
    let end = Instant::now() + d;
    while Instant::now() < end {
        if canceled() {
            return Err(Canceled.into());
        }
        std::thread::sleep(Duration::from_millis(200).min(end - Instant::now()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block_on<T>(f: impl Future<Output = T>) -> T {
        futures::executor::block_on(f)
    }

    #[test]
    fn returns_output_and_feeds_stdin() {
        let out = output(Command::new("cat"), Some(b"hello"), Duration::from_secs(5)).unwrap();
        assert_eq!(out.stdout, b"hello");
        assert!(out.status.success());
    }

    #[test]
    fn stops_a_command_that_runs_too_long() {
        let mut cmd = Command::new("sleep");
        cmd.arg("5");
        let start = Instant::now();
        let err = output(cmd, None, Duration::from_millis(200)).unwrap_err();
        assert!(err.to_string().contains("took longer"), "{err}");
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn cancel_stops_the_jobs_command() {
        let tag = format!("test-{}", uuid::Uuid::new_v4());
        let fut = job(Some(tag.clone()), || {
            let mut cmd = Command::new("sleep");
            cmd.arg("5");
            output(cmd, None, Duration::from_secs(10))
        });
        std::thread::sleep(Duration::from_millis(300));
        let start = Instant::now();
        cancel(&tag);
        let err = block_on(fut).unwrap_err();
        assert!(is_canceled(&err));
        assert!(start.elapsed() < Duration::from_secs(2));
        // A new job with the same tag starts clean.
        let ok = block_on(job(Some(tag), || output(Command::new("true"), None, Duration::from_secs(5))));
        assert!(ok.is_ok());
    }
}
