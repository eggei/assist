//! Every external command assist runs (git, gh, claude) goes through here, so each one
//! - has a timeout,
//! - never waits on a prompt (credentials, confirmations),
//! - can be canceled with the job it belongs to,
//! - is stopped when assist quits,
//! - runs at the job's [`Priority`], so work nobody is waiting on doesn't slow down
//!   what you're doing in other apps.
//!
//! Jobs run on their own threads ([`job`]), not on GPUI's shared executor, because they
//! block for minutes at a time.

use std::cell::{Cell, RefCell};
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

/// How much of the machine a command may take from what you're doing in other apps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Priority {
    /// Work you're waiting on: a question, an action, opening a PR.
    #[default]
    Normal,
    /// A lower CPU priority and throttled disk use, with the network left alone: Claude's
    /// review runs, which take minutes and call the API all along.
    Low,
    /// macOS's background mode: efficiency cores, throttled disk and network. Polls,
    /// fetches, checkouts and cleanup, which nobody watches.
    Background,
}

thread_local! {
    static TAG: RefCell<Option<String>> = const { RefCell::new(None) };
    static PRIORITY: Cell<Priority> = const { Cell::new(Priority::Normal) };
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
    job_at(Priority::Normal, tag, f)
}

/// Like [`job`], with the job's commands running at `priority`.
pub fn job_at<T: Send + 'static>(
    priority: Priority,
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
            PRIORITY.with(|p| p.set(priority));
            let _ = tx.send(f());
        })
        .expect("starting a job thread");
    async move { rx.await.expect("job thread panicked") }
}

/// Runs `f` with the commands it starts at `priority`, then goes back to the job's own.
pub fn with_priority<T>(priority: Priority, f: impl FnOnce() -> T) -> T {
    let before = PRIORITY.with(|p| p.replace(priority));
    let out = f();
    PRIORITY.with(|p| p.set(before));
    out
}

/// Lowers the calling process to `priority`. Runs in the child between fork and exec, so it
/// makes system calls only. What the command starts inherits it.
fn lower(priority: Priority) {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn setiopolicy_np(iotype: libc::c_int, scope: libc::c_int, policy: libc::c_int) -> libc::c_int;
        }
        const IOPOL_TYPE_DISK: libc::c_int = 0;
        const IOPOL_SCOPE_PROCESS: libc::c_int = 0;
        const IOPOL_THROTTLE: libc::c_int = 3;
        // SAFETY: plain system calls on the calling process; failures leave it as it was.
        unsafe {
            match priority {
                Priority::Normal => {}
                Priority::Low => {
                    libc::setpriority(libc::PRIO_PROCESS, 0, 10);
                    setiopolicy_np(IOPOL_TYPE_DISK, IOPOL_SCOPE_PROCESS, IOPOL_THROTTLE);
                }
                Priority::Background => {
                    libc::setpriority(libc::PRIO_DARWIN_PROCESS, 0, libc::PRIO_DARWIN_BG);
                }
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let nice = match priority {
            Priority::Normal => return,
            Priority::Low => 10,
            Priority::Background => 19,
        };
        // SAFETY: a plain system call on the calling process.
        unsafe {
            libc::setpriority(libc::PRIO_PROCESS, 0, nice);
        }
    }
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
    let priority = PRIORITY.with(Cell::get);
    if priority != Priority::Normal {
        // SAFETY: `lower` only makes system calls, which is all a child may do before exec.
        unsafe {
            cmd.pre_exec(move || {
                lower(priority);
                Ok(())
            });
        }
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

    /// The niceness `ps` reports for a command run at `priority`.
    fn nice_at(priority: Priority) -> i32 {
        let out = block_on(job_at(priority, None, || {
            let mut cmd = Command::new("sh");
            cmd.args(["-c", "ps -o nice= -p $$"]);
            output(cmd, None, Duration::from_secs(5)).unwrap()
        }));
        String::from_utf8_lossy(&out.stdout).trim().parse().unwrap()
    }

    #[test]
    fn low_priority_commands_run_nicer() {
        // Relative to how nice the tests themselves run.
        // SAFETY: a plain system call.
        let base = unsafe { libc::getpriority(libc::PRIO_PROCESS, 0) };
        assert_eq!(nice_at(Priority::Normal), base);
        assert_eq!(nice_at(Priority::Low), base.max(10));
        // A job can lower one step and come back to its own priority.
        let (inner, after) = block_on(job(None, || {
            let nice = || {
                let mut cmd = Command::new("sh");
                cmd.args(["-c", "ps -o nice= -p $$"]);
                String::from_utf8_lossy(&output(cmd, None, Duration::from_secs(5)).unwrap().stdout).trim().to_string()
            };
            (with_priority(Priority::Low, nice), nice())
        }));
        assert_eq!((inner, after), (base.max(10).to_string(), base.to_string()));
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

    /// macOS puts a background process in the lowest scheduling band, which `ps` shows as 4.
    #[cfg(target_os = "macos")]
    #[test]
    fn background_commands_run_in_macos_background_mode() {
        let pri = |priority| {
            let out = block_on(job_at(priority, None, || {
                let mut cmd = Command::new("sh");
                cmd.args(["-c", "ps -o pri= -p $$"]);
                output(cmd, None, Duration::from_secs(5)).unwrap()
            }));
            String::from_utf8_lossy(&out.stdout).trim().parse::<i32>().unwrap()
        };
        assert_eq!(pri(Priority::Background), 4);
        assert!(pri(Priority::Normal) > 4);
    }
}
