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
use std::io::{BufRead as _, Read as _, Write as _};
use std::os::unix::process::CommandExt as _;
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::mpsc::RecvTimeoutError;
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
pub fn output(cmd: Command, stdin: Option<&[u8]>, timeout: Duration) -> Result<Output> {
    let mut run = Running::start(cmd, stdin)?;
    let out = read_all(Box::new(run.child.stdout.take().expect("piped stdout")));
    let start = Instant::now();
    let status = loop {
        if let Some(status) = run.poll(start, timeout)? {
            break status;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let stderr = run.finish()?;
    let stdout = out.join().unwrap_or_default();
    Ok(Output { status, stdout, stderr })
}

/// Like [`output`], but hands each line of the command's output to `on_line` as it comes,
/// on the calling thread, without its line break. Returns the exit status and what the
/// command wrote to stderr.
pub fn lines(
    cmd: Command,
    stdin: Option<&[u8]>,
    timeout: Duration,
    mut on_line: impl FnMut(&str),
) -> Result<(ExitStatus, Vec<u8>)> {
    let mut run = Running::start(cmd, stdin)?;
    let stdout = run.child.stdout.take().expect("piped stdout");
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    // Whole lines only, so a character is never split between two reads.
    let reader = std::thread::spawn(move || {
        let mut stdout = std::io::BufReader::new(stdout);
        loop {
            let mut line = Vec::new();
            match stdout.read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            }
        }
    });
    let mut take = |line: Vec<u8>| {
        let line = String::from_utf8_lossy(&line);
        on_line(line.trim_end_matches(['\n', '\r']));
    };
    let start = Instant::now();
    let status = loop {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(line) => take(line),
            Err(RecvTimeoutError::Timeout) => {}
            // The output is closed but the command may still be running.
            Err(RecvTimeoutError::Disconnected) => std::thread::sleep(Duration::from_millis(50)),
        }
        if let Some(status) = run.poll(start, timeout)? {
            break status;
        }
    };
    let stderr = run.finish()?;
    let _ = reader.join();
    for line in rx.try_iter() {
        take(line);
    }
    Ok((status, stderr))
}

/// A started command: registered so [`cancel`] and [`kill_all`] can stop it, with its
/// input being written and its stderr being read.
struct Running {
    child: Child,
    pid: u32,
    tag: Option<String>,
    program: String,
    writer: Option<std::thread::JoinHandle<()>>,
    stderr: std::thread::JoinHandle<Vec<u8>>,
    _unregister: Unregister,
}

impl Running {
    fn start(mut cmd: Command, stdin: Option<&[u8]>) -> Result<Self> {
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
        let stderr = read_all(Box::new(child.stderr.take().expect("piped stderr")));
        Ok(Running { child, pid, tag, program, writer, stderr, _unregister })
    }

    fn canceled(&self) -> bool {
        self.tag.as_ref().is_some_and(|t| registry().canceled.contains(t))
    }

    /// The exit status once the command has ended. Stops it (and fails) on cancel or timeout.
    fn poll(&mut self, start: Instant, timeout: Duration) -> Result<Option<ExitStatus>> {
        if let Some(status) = self.child.try_wait()? {
            return Ok(Some(status));
        }
        if self.canceled() {
            kill_group(self.pid);
            let _ = self.child.wait();
            return Err(Canceled.into());
        }
        if start.elapsed() > timeout {
            kill_group(self.pid);
            let _ = self.child.wait();
            return Err(anyhow!("{} took longer than {} and was stopped", self.program, human(timeout)));
        }
        Ok(None)
    }

    /// After the command ended: what it wrote to stderr.
    fn finish(self) -> Result<Vec<u8>> {
        // A cancel can kill the command just before `poll` sees the flag.
        if self.canceled() {
            return Err(Canceled.into());
        }
        if let Some(w) = self.writer {
            let _ = w.join();
        }
        Ok(self.stderr.join().unwrap_or_default())
    }
}

fn read_all(mut pipe: Box<dyn std::io::Read + Send>) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = pipe.read_to_end(&mut buf);
        buf
    })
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
    fn hands_over_each_line_as_it_comes() {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "read x; echo \"$x\"; echo 'café 🎉'; sleep 1; printf 'last'; echo oops >&2"]);
        let start = Instant::now();
        let mut got = Vec::new();
        let (status, stderr) = lines(cmd, Some(b"first\n"), Duration::from_secs(5), |l| {
            got.push((l.to_string(), start.elapsed()));
        })
        .unwrap();
        assert!(status.success());
        assert_eq!(stderr, b"oops\n");
        let text: Vec<&str> = got.iter().map(|(l, _)| l.as_str()).collect();
        assert_eq!(text, ["first", "café 🎉", "last"]);
        assert!(got[1].1 < Duration::from_millis(800), "a line comes before the command ends: {got:?}");
    }

    #[test]
    fn stops_a_streaming_command_that_runs_too_long() {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "echo started; sleep 5"]);
        let mut got = Vec::new();
        let err = lines(cmd, None, Duration::from_millis(300), |l| got.push(l.to_string())).unwrap_err();
        assert!(err.to_string().contains("took longer"), "{err}");
        assert_eq!(got, ["started"]);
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
                // Generous: on a busy machine (a full `cargo test`, a build) macOS gives a
                // background process very little time, and even this `ps` can take seconds.
                output(cmd, None, Duration::from_secs(60)).unwrap()
            }));
            String::from_utf8_lossy(&out.stdout).trim().parse::<i32>().unwrap()
        };
        assert_eq!(pri(Priority::Background), 4);
        assert!(pri(Priority::Normal) > 4);
    }
}
