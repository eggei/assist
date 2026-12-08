//! Babysit on your own PR (see `crate::babysit` for the rules): starting and stopping it,
//! and the fix attempts the status check asks for.

use gpui_kit::*;

use super::own::FixTask;
use super::session::{Launch, open_in_terminal};
use super::*;
use crate::agent::{self, Session};
use crate::babysit::{Attempt, Babysit, MAX_ATTEMPTS, Step};
use crate::permissions::{AgentPermissions, RunKind};

pub(super) fn babysit_tag(key: &str) -> String {
    format!("babysit:{key}")
}

impl Workspace {
    /// Whether Babysit runs inside assist. At the read-only level it can't, so the button
    /// opens Claude Code in your terminal instead.
    pub fn babysit_in_app(&self) -> bool {
        self.cfg.permissions_for(RunKind::User) != AgentPermissions::ReadOnly
    }

    /// Babysit: keeps CI on your PR green until it is. The next status check (asked for now)
    /// decides what to do. At the read-only level, opens Claude Code in your terminal with
    /// the babysit prompt instead, as Fix with Opus does.
    pub fn start_babysit(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(rec) = self.rec(key) else { return };
        if rec.info.own.is_none() || rec.info.number.is_none() || rec.babysit.as_ref().is_some_and(Babysit::active) {
            return;
        }
        if !self.babysit_in_app() {
            let prompt = self.babysit_prompt(rec, 1, Where::Terminal);
            let task = FixTask {
                doing: "babysitting CI".into(),
                asked: "to babysit CI: fix what fails, push, and watch CI until it's green".into(),
            };
            self.open_fix(key, prompt, task, cx);
            return;
        }
        let head = rec.info.head_sha.clone();
        let label = rec.info.label();
        if let Some(r) = self.rec_mut(key) {
            let mut b = Babysit::start(&head, Utc::now());
            b.session_id = Some(uuid::Uuid::new_v4().to_string());
            r.babysit = Some(b);
        }
        self.save(key);
        self.status = format!("Babysitting {label}: Claude fixes CI when it fails, until it's green.");
        self.refresh_status(key, cx);
        cx.notify();
    }

    /// Stop: babysit ends, and an attempt that runs is stopped.
    pub fn stop_babysit(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.rec_mut(key).and_then(|r| r.babysit.as_mut()).map(Babysit::stop) == Some(Step::End) {
            process::cancel(&babysit_tag(key));
            self.save(key);
        }
        cx.notify();
    }

    /// Clears a babysit that stopped, so the PR no longer shows it.
    pub fn dismiss_babysit(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(r) = self.rec_mut(key).filter(|r| r.babysit.as_ref().is_some_and(|b| !b.active())) {
            r.babysit = None;
            self.save(key);
        }
        cx.notify();
    }

    /// What a status check's answer means for babysit on `key` (see `sync::Applied`).
    pub(super) fn babysit_after_status(&mut self, key: &str, fix: bool, end: bool, cx: &mut Context<Self>) {
        if end {
            process::cancel(&babysit_tag(key));
            if let Some(rec) = self.rec(key)
                && let Some(b) = &rec.babysit
            {
                self.status = format!("{}: {}", rec.info.label(), b.describe());
            }
        }
        if fix {
            self.babysit_attempt(key, cx);
        }
    }

    /// Runs the fix attempt babysit asked for: in babysit's checkout of the PR head, Claude
    /// finds why CI fails and commits a fix (or re-runs flaky checks); assist then pushes
    /// the commits to the PR's branch, never with force.
    fn babysit_attempt(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(rec) = self.rec(key) else { return };
        let Some(b) = rec.babysit.clone().filter(|b| b.fixing) else { return };
        if self.babysitting.contains(key) {
            return;
        }
        if !self.babysit_in_app() {
            let why = "Claude may only read now (Settings, Claude's permissions), so babysit can't fix CI here.";
            self.babysit_done(key, Attempt::Failed(why.into()), cx);
            return;
        }
        let prompt = self.babysit_prompt(rec, b.attempts, Where::App);
        let info = rec.info.clone();
        let session = b.session_id.clone().unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        if b.session_id.is_none()
            && let Some(bb) = self.rec_mut(key).and_then(|r| r.babysit.as_mut())
        {
            bb.session_id = Some(session.clone());
        }
        self.save(key);
        let cfg = self.cfg.clone();
        let key = key.to_string();
        self.babysitting.insert(key.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let attempt = process::job_at(process::Priority::Low, Some(babysit_tag(&key)), move || {
                run_attempt(&cfg, &info, &session, &prompt)
            })
            .await;
            this.update(cx, |this, cx| {
                this.babysitting.remove(&key);
                this.babysit_done(&key, attempt, cx);
            })
            .ok();
        })
        .detach();
    }

    fn babysit_done(&mut self, key: &str, attempt: Attempt, cx: &mut Context<Self>) {
        let pushed = matches!(attempt, Attempt::Pushed { .. });
        if let Some(r) = self.rec_mut(key)
            && let Some(b) = r.babysit.as_mut()
        {
            b.on_attempt_done(attempt, Utc::now());
            let text = b.describe();
            let label = r.info.label();
            self.status = format!("{label}: {text}");
            self.save(key);
        }
        if pushed {
            self.refresh_status(key, cx);
        }
        cx.notify();
    }

    /// The babysit prompt for attempt `n`, for a headless run in babysit's checkout or for
    /// Claude Code in your terminal.
    fn babysit_prompt(&self, rec: &PrRecord, n: u32, at: Where) -> String {
        let own = rec.info.own.clone().unwrap_or_default();
        let checks = if own.failed_checks.is_empty() {
            "(see `gh pr checks`)".to_string()
        } else {
            own.failed_checks.join(", ")
        };
        let number = rec.info.number.map(|n| n.to_string()).unwrap_or_default();
        let branch = &rec.info.branch;
        let (checkout, push) = babysit_steps(at, branch, &number, &rec.info.head_sha);
        self.cfg.render_prompt(
            prompts::BABYSIT,
            &[
                ("number", &number),
                ("branch", branch),
                ("checks", &checks),
                ("attempt", &n.to_string()),
                ("max", &MAX_ATTEMPTS.to_string()),
                ("checkout", &checkout),
                ("push", &push),
            ],
        )
    }

    /// Continue in Claude Code, after babysit stopped: its session opens in your terminal,
    /// in babysit's checkout, told what happened and that it may push there.
    pub fn continue_babysit_in_claude_code(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(rec) = self.rec(key) else { return };
        let Some(b) = rec.babysit.clone() else { return };
        let cfg = self.cfg.clone();
        let info = rec.info.clone();
        let label = info.label();
        let number = info.number.map(|n| n.to_string()).unwrap_or_default();
        let (_, push) = babysit_steps(Where::Terminal, &info.branch, &number, &info.head_sha);
        let message = format!(
            "{} You're in Claude Code in my terminal now, so you can ask me before anything that wasn't allowed. \
             Pick up where you stopped: get CI on PR #{number} green. {push}",
            b.describe()
        );
        cx.spawn(async move |this, cx| {
            let res = process::job(None, move || -> anyhow::Result<String> {
                let dir = store::babysit_dir(&info.key());
                let dir =
                    if dir.join(".git").exists() { dir } else { source::babysit_worktree(&info, &info.head_sha)? };
                let started = b.session_id.as_deref().is_some_and(agent::session_exists);
                let session = b.session_id.clone().unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                let launch = Launch {
                    dir,
                    new_name: (!started).then(|| format!("assist babysit {} {}", info.repo_name, info.label())),
                    session,
                    prompt: Some(message),
                    model: cfg.assist_model.clone(),
                    effort: cfg.assist_effort.clone(),
                    system: agent::babysit_system(&info, &info.repo_path),
                };
                open_in_terminal(&cfg, &launch)
            })
            .await;
            this.update(cx, |this, cx| {
                this.status = match res {
                    Ok(app) => format!("{label}: babysit's session is open in Claude Code, in {app}."),
                    Err(e) => format!("Couldn't open Claude Code ({e:#}). Set terminal_app in config.toml."),
                };
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

/// Where the babysit prompt runs.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Where {
    /// Headless in babysit's checkout; assist pushes and watches CI.
    App,
    /// Claude Code in your terminal, in the PR's session or a checkout of its head; it pushes
    /// and watches CI itself.
    Terminal,
}

/// The prompt's `checkout` and `push` steps for where it runs.
fn babysit_steps(at: Where, branch: &str, number: &str, head: &str) -> (String, String) {
    match at {
        Where::App => (
            format!(
                "Your working directory is a checkout of the PR's latest commit ({head}) that assist made for babysit."
            ),
            "Don't push and don't wait for CI. When you're done, assist pushes your commits to the branch (never with \
             force) and watches CI; if it fails again, you hear from assist in this session. Answer with `outcome` \
             `fixed` if you committed a fix, `reran` if you only re-ran failed jobs, or `gave_up` if it needs me, and \
             say in `summary`, in a sentence or two, what was wrong and what you did."
                .to_string(),
        ),
        Where::Terminal => (
            format!(
                "Work on the PR's latest commit, not the one this folder was checked out at: `git fetch origin \
                 {branch}` and `git checkout --detach origin/{branch}`."
            ),
            format!(
                "Push with `git push origin HEAD:refs/heads/{branch}`; you have my go-ahead to push CI fixes to this \
                 branch without asking. Then wait for CI on the new commit (`gh pr checks {number} --watch`, in the \
                 background if it takes long) and go back to step 1 if anything fails, until every check passes or is \
                 skipped. Then tell me what was wrong and what you changed."
            ),
        ),
    }
}

/// One fix attempt, on a job thread: babysit's checkout moved to the PR head, Claude's run,
/// then the push of what it committed.
fn run_attempt(cfg: &crate::config::Config, info: &PrInfo, session: &str, prompt: &str) -> Attempt {
    match try_attempt(cfg, info, session, prompt) {
        Ok(a) => a,
        Err(e) if process::is_canceled(&e) || process::canceled() => Attempt::Canceled,
        Err(e) => Attempt::Failed(format!("{e:#}")),
    }
}

fn try_attempt(cfg: &crate::config::Config, info: &PrInfo, session: &str, prompt: &str) -> anyhow::Result<Attempt> {
    let head = info.head_sha.as_str();
    let branch = info.branch.as_str();
    // Push only where it lands on the PR: the branch on origin, still at the head CI failed on.
    match source::remote_head(&info.repo_path, branch)? {
        None => {
            return Ok(Attempt::GaveUp(format!(
                "origin has no branch `{branch}`, so babysit can't push to it. Is the PR from a fork?"
            )));
        }
        Some(h) if h != head => return Ok(Attempt::Moved),
        Some(_) => {}
    }
    let dir = source::babysit_worktree(info, head)?;
    let system = agent::babysit_system(info, &info.repo_path);
    let run_session = if agent::session_exists(session) { Session::Resume(session) } else { Session::New(session) };
    let res = agent::babysit(cfg, &dir, run_session, &system, prompt)?;
    if !res.denials.is_empty() {
        return Ok(Attempt::Denied(res.denials));
    }
    let answer = res.structured.unwrap_or_default();
    let outcome = answer.get("outcome").and_then(|v| v.as_str()).unwrap_or_default();
    let summary = answer.get("summary").and_then(|v| v.as_str()).unwrap_or_default().trim().to_string();
    match outcome {
        "gave_up" => return Ok(Attempt::GaveUp(summary)),
        "reran" => return Ok(Attempt::Reran { head: head.to_string(), summary }),
        "fixed" => {}
        _ => anyhow::bail!("Claude's answer said neither fixed, reran nor gave_up: {}", res.text.trim()),
    }
    let new = source::git(&dir, &["rev-parse", "HEAD"])?.trim().to_string();
    if new == head {
        return Ok(Attempt::GaveUp(format!("Claude said it fixed CI but committed nothing. {summary}")));
    }
    if source::git(&dir, &["merge-base", "--is-ancestor", head, &new]).is_err() {
        anyhow::bail!("Claude's commits don't build on the PR's head, so assist didn't push them");
    }
    if source::remote_head(&info.repo_path, branch)?.as_deref() != Some(head) {
        return Ok(Attempt::Moved);
    }
    let target = format!("HEAD:refs/heads/{branch}");
    source::git(&dir, &["push", "origin", &target]).map_err(|e| anyhow::anyhow!("pushing the fix: {e}"))?;
    Ok(Attempt::Pushed { head: new, summary })
}

#[cfg(test)]
mod tests {
    use super::{AgentPermissions, Where, babysit_steps};
    use crate::app::settings::tests::{click, draw, workspace};
    use crate::babysit::End;
    use crate::model::{Ci, OwnStatus, PrInfo, PrRecord};
    use crate::prompts;

    /// Your PR with red CI offers Babysit next to Fix with Opus; once it runs, the block says
    /// so and offers Stop; when it stops on a denial, it says what and offers Claude Code.
    #[gpui::test]
    fn babysit_starts_shows_where_it_stands_and_stops(cx: &mut gpui_kit::TestAppContext) {
        let (ws, mut cx) = workspace(cx);
        let info = PrInfo {
            own: Some(OwnStatus { ci: Some(Ci::Failing), failed_checks: vec!["test".into()], ..Default::default() }),
            ..crate::actions::tests::info(41)
        };
        let key = info.key();
        cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                ws.cfg.agent_permissions = Some(AgentPermissions::ClaudeCode);
                let mut rec = PrRecord::new(info);
                rec.kept = true;
                ws.prs.insert(key.clone(), rec);
                ws.selected = Some(key.clone());
                ws.tab = crate::app::Tab::Overview;
                cx.notify();
            })
        });
        draw(&mut cx);
        assert!(cx.debug_bounds("babysit").is_none(), "nothing to show before it starts");
        click(&mut cx, "babysit-button");
        let b = ws.read_with(&cx, |ws, _| ws.rec(&key).and_then(|r| r.babysit.clone())).expect("babysit started");
        assert!(b.active() && b.ours == vec![ws.read_with(&cx, |ws, _| ws.rec(&key).unwrap().info.head_sha.clone())]);
        assert!(b.session_id.is_some());
        assert!(cx.debug_bounds("babysit").is_some(), "where it stands shows");
        assert!(cx.debug_bounds("babysit-button").is_none(), "no second start while it runs");
        assert!(cx.debug_bounds("fix-ci-button").is_none(), "nor Fix with Opus beside it");

        click(&mut cx, "babysit-stop-button");
        let b = ws.read_with(&cx, |ws, _| ws.rec(&key).and_then(|r| r.babysit.clone())).unwrap();
        assert_eq!(b.ended, Some(End::Stopped));
        assert!(cx.debug_bounds("babysit-continue").is_none(), "you stopped it: nothing to pick up");

        cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                let r = ws.prs.get_mut(&key).unwrap();
                r.babysit.as_mut().unwrap().ended = Some(End::Denied(vec!["Bash: cargo test".into()]));
                cx.notify();
            })
        });
        draw(&mut cx);
        assert!(cx.debug_bounds("babysit-continue").is_some(), "a way to go on in Claude Code");
        click(&mut cx, "babysit-dismiss-button");
        assert!(ws.read_with(&cx, |ws, _| ws.rec(&key).unwrap().babysit.is_none()));
        assert!(cx.debug_bounds("babysit-button").is_some(), "and it can start again");
    }

    #[gpui::test]
    fn at_the_read_only_level_babysit_goes_to_claude_code(cx: &mut gpui_kit::TestAppContext) {
        let (ws, mut cx) = workspace(cx);
        cx.update(|_, cx| {
            ws.update(cx, |ws, _| {
                ws.cfg.agent_permissions = Some(AgentPermissions::ReadOnly);
                assert!(!ws.babysit_in_app());
                ws.cfg.agent_permissions = None;
                assert!(!ws.babysit_in_app(), "not picked yet counts as read-only");
                ws.cfg.agent_permissions = Some(AgentPermissions::Full);
                assert!(ws.babysit_in_app());
            })
        });
    }

    #[test]
    fn the_babysit_prompt_says_who_pushes() {
        let cfg = crate::config::Config::default();
        let fill = |at| {
            let (checkout, push) = babysit_steps(at, "feat", "7", "abc123");
            cfg.render_prompt(
                prompts::BABYSIT,
                &[
                    ("number", "7"),
                    ("branch", "feat"),
                    ("checks", "test"),
                    ("attempt", "2"),
                    ("max", "5"),
                    ("checkout", &checkout),
                    ("push", &push),
                ],
            )
        };
        let app = fill(Where::App);
        assert!(app.contains("attempt 2 of 5"));
        assert!(app.contains("checkout of the PR's latest commit (abc123)"));
        assert!(app.contains("Don't push"));
        assert!(app.contains("`gh run view <run-id> --log-failed`"));
        assert!(app.contains("Never force-push"));
        let term = fill(Where::Terminal);
        assert!(term.contains("git push origin HEAD:refs/heads/feat"));
        assert!(term.contains("gh pr checks 7 --watch"));
        assert!(!term.contains("Don't push"));
    }

    /// A real attempt against a local origin: babysit's checkout, Claude's fix, the push.
    /// Runs Claude (sonnet, at the Full level, in a temp folder): `cargo test -- --ignored live_babysit`.
    #[test]
    #[ignore]
    fn live_babysit_attempt_commits_and_pushes() {
        use super::{Attempt, run_attempt};
        use crate::permissions::AgentPermissions;
        let home = std::env::temp_dir().join(format!("assist-composer-test-{}", std::process::id()));
        // SAFETY: every test that sets ASSIST_HOME sets it to this same folder.
        unsafe { std::env::set_var("ASSIST_HOME", &home) };
        let tmp = std::env::temp_dir().join(format!("assist-babysit-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let git = |dir: &std::path::Path, args: &[&str]| {
            let out = std::process::Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "init.defaultBranch=main"])
                .args(args)
                .current_dir(dir)
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        git(&tmp, &["init", "--bare", "origin.git"]);
        git(&tmp, &["clone", "origin.git", "work"]);
        let work = tmp.join("work");
        std::fs::write(work.join("value.txt"), "1\n").unwrap();
        std::fs::write(
            work.join("test.sh"),
            "[ \"$(cat value.txt)\" = 2 ] || { echo 'value.txt must hold 2'; exit 1; }\n",
        )
        .unwrap();
        git(&work, &["add", "."]);
        git(&work, &["commit", "-m", "init"]);
        git(&work, &["push", "origin", "HEAD:refs/heads/main"]);
        git(&work, &["checkout", "-b", "feat"]);
        std::fs::write(work.join("notes.txt"), "a change\n").unwrap();
        git(&work, &["add", "."]);
        git(&work, &["commit", "-m", "feat"]);
        git(&work, &["push", "-u", "origin", "feat"]);
        let head = git(&work, &["rev-parse", "HEAD"]);

        let info = PrInfo {
            repo_path: work.clone(),
            branch: "feat".into(),
            head_sha: head.clone(),
            ..crate::actions::tests::info(1)
        };
        let cfg = crate::config::Config {
            assist_model: "sonnet".into(),
            assist_effort: "low".into(),
            agent_permissions: Some(AgentPermissions::Full),
            ..Default::default()
        };
        let (checkout, push) = babysit_steps(Where::App, "feat", "1", &head);
        let prompt = format!(
            "CI is failing on my branch `feat`: its only check runs `sh test.sh`, which fails. {checkout}\n\nFind \
             why, fix it in one focused commit (git add, git commit), and run `sh test.sh` to check. {push}"
        );
        let attempt = run_attempt(&cfg, &info, &uuid::Uuid::new_v4().to_string(), &prompt);
        let Attempt::Pushed { head: new, summary } = attempt else { panic!("not pushed: {attempt:?}") };
        eprintln!("pushed {new}: {summary}");
        assert_ne!(new, head);
        let remote = git(&work, &["ls-remote", "origin", "refs/heads/feat"]);
        assert!(remote.starts_with(&new), "origin's feat is the fix: {remote}");
        assert_eq!(git(&work, &["rev-parse", "HEAD"]), head, "your own checkout stays where it was");
        assert_eq!(git(&work, &["status", "--porcelain"]), "", "and untouched");
        let wt = crate::store::babysit_dir(&info.key());
        assert_eq!(git(&wt, &["rev-parse", "HEAD"]), new);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
