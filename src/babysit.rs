//! Babysit: keeps CI on your own PR green. Nothing waits on CI: each status check (see
//! `sync::apply_status`) hands the PR's head and CI to [`Babysit::on_status`], which says
//! whether to wait, start a fix attempt or stop. A fix attempt is a headless Claude run in a
//! checkout of its own (see `Workspace::babysit_attempt`); what it did comes back through
//! [`Babysit::on_attempt_done`]. Pure, so the rules can be tested without a window or a network.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::model::Ci;
use crate::source::status::PrState;

/// Fix attempts before babysit gives up and leaves CI to you.
pub const MAX_ATTEMPTS: u32 = 5;

/// How long babysit waits for GitHub to show CI on what an attempt did (a pushed commit, or
/// re-run checks) before it trusts what the status check says again.
pub fn grace() -> Duration {
    Duration::minutes(15)
}

/// Babysit on one PR, saved in its record so it carries on after a restart.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Babysit {
    pub started_at: DateTime<Utc>,
    /// Fix attempts started so far.
    #[serde(default)]
    pub attempts: u32,
    /// An attempt is running.
    #[serde(default)]
    pub fixing: bool,
    /// The head babysit started on and every commit it pushed. Any other head means you
    /// pushed yourself.
    #[serde(default)]
    pub ours: Vec<String>,
    /// The head the last attempt left (the commit it pushed, or the one whose checks it
    /// re-ran), until CI on it has been seen running or done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect_since: Option<DateTime<Utc>>,
    /// CI on `expect` was seen running since the attempt.
    #[serde(default)]
    pub restarted: bool,
    /// The Claude session the attempts run in: the first starts it, later ones resume it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    /// What the last attempt said it found and did.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// Why it stopped. None while it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<End>,
}

/// Why babysit stopped.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum End {
    Green,
    Merged,
    Closed,
    /// The head moved to a commit babysit didn't push.
    UserPushed,
    /// [`MAX_ATTEMPTS`] attempts, and CI still fails.
    Cap,
    /// What Claude wasn't allowed to run, one line each.
    Denied(Vec<String>),
    /// You clicked Stop.
    Stopped,
    /// Claude found a failure it shouldn't fix on its own; what it said.
    NeedsYou(String),
    /// The attempt couldn't run or push; why.
    Failed(String),
}

/// What a status check asks of the app.
#[derive(Debug, PartialEq)]
pub enum Step {
    Nothing,
    /// Start fix attempt number `attempts`.
    Fix,
    /// Babysit just stopped: stop an attempt that runs.
    End,
}

/// How a fix attempt ended.
#[derive(Debug)]
pub enum Attempt {
    /// It committed a fix and assist pushed it: the new head.
    Pushed {
        head: String,
        summary: String,
    },
    /// It re-ran failed checks on `head` without a change (a flaky test, an outage).
    Reran {
        head: String,
        summary: String,
    },
    /// The fix needs you: a decision, or a failure it couldn't find.
    GaveUp(String),
    /// The branch on GitHub moved while it worked.
    Moved,
    Denied(Vec<String>),
    Failed(String),
    /// Stopped by you, or by babysit ending.
    Canceled,
}

impl Babysit {
    pub fn start(head: &str, now: DateTime<Utc>) -> Self {
        Babysit { started_at: now, ours: vec![head.to_string()], ..Default::default() }
    }

    pub fn active(&self) -> bool {
        self.ended.is_none()
    }

    /// Folds in what a status check found: the PR's state, its head and CI on the head.
    pub fn on_status(&mut self, state: PrState, head: &str, ci: Option<Ci>, now: DateTime<Utc>) -> Step {
        if self.ended.is_some() {
            return Step::Nothing;
        }
        let end = match state {
            PrState::Merged => Some(End::Merged),
            PrState::Closed => Some(End::Closed),
            PrState::Open if !self.ours.iter().any(|h| h == head) => Some(End::UserPushed),
            PrState::Open => None,
        };
        if let Some(end) = end {
            return self.end(end);
        }
        if self.fixing {
            return Step::Nothing;
        }
        if let Some(expect) = self.expect.clone() {
            let waited = self.expect_since.is_some_and(|t| now - t >= grace());
            if head == expect {
                match ci {
                    Some(Ci::Pending) | None => self.restarted = true,
                    Some(Ci::Failing) if self.restarted || waited => {}
                    Some(Ci::Passing) => {}
                    // Still the result from before the attempt: GitHub hasn't started CI again.
                    Some(Ci::Failing) => return Step::Nothing,
                }
            } else if !waited {
                // GitHub doesn't show the pushed commit yet.
                return Step::Nothing;
            }
            if ci != Some(Ci::Pending) {
                self.expect = None;
                self.expect_since = None;
            }
        }
        match ci {
            Some(Ci::Passing) => self.end(End::Green),
            // Running, or no checks yet: wait.
            Some(Ci::Pending) | None => Step::Nothing,
            Some(Ci::Failing) if self.attempts >= MAX_ATTEMPTS => self.end(End::Cap),
            Some(Ci::Failing) => {
                self.attempts += 1;
                self.fixing = true;
                Step::Fix
            }
        }
    }

    /// Folds in how a fix attempt ended.
    pub fn on_attempt_done(&mut self, attempt: Attempt, now: DateTime<Utc>) {
        self.fixing = false;
        if self.ended.is_some() {
            return;
        }
        match attempt {
            Attempt::Pushed { head, summary } => {
                if !self.ours.contains(&head) {
                    self.ours.push(head.clone());
                }
                self.wait_for(head, summary, now);
            }
            Attempt::Reran { head, summary } => self.wait_for(head, summary, now),
            Attempt::GaveUp(summary) => {
                self.end(End::NeedsYou(summary));
            }
            Attempt::Moved => {
                self.end(End::UserPushed);
            }
            Attempt::Denied(d) => {
                self.end(End::Denied(d));
            }
            Attempt::Failed(e) => {
                self.end(End::Failed(e));
            }
            Attempt::Canceled => {}
        }
    }

    /// You clicked Stop.
    pub fn stop(&mut self) -> Step {
        if self.ended.is_some() {
            return Step::Nothing;
        }
        self.end(End::Stopped)
    }

    /// After a restart: an attempt that ran when assist quit was stopped with it. It still
    /// counts; the next status check starts another if CI still fails. `pushed` is the head
    /// of babysit's checkout, which it may have pushed before assist quit.
    pub fn recover(&mut self, pushed: Option<String>) {
        if !self.fixing {
            return;
        }
        self.fixing = false;
        if let Some(h) = pushed.filter(|h| !self.ours.contains(h)) {
            self.ours.push(h);
        }
    }

    fn wait_for(&mut self, head: String, summary: String, now: DateTime<Utc>) {
        self.expect = Some(head);
        self.expect_since = Some(now);
        self.restarted = false;
        self.note = summary;
    }

    fn end(&mut self, end: End) -> Step {
        self.ended = Some(end);
        self.expect = None;
        self.expect_since = None;
        Step::End
    }

    /// Where it stands, for the block on the PR's Overview.
    pub fn describe(&self) -> String {
        let attempt = |n: u32| format!("attempt {n} of {MAX_ATTEMPTS}");
        match &self.ended {
            None if self.fixing => format!("Babysitting · {} · fixing CI", attempt(self.attempts)),
            None if self.attempts == 0 => "Babysitting · waiting for CI".into(),
            None => format!("Babysitting · {} · waiting for CI", attempt(self.attempts)),
            Some(End::Green) => "CI is green, babysit done.".into(),
            Some(End::Merged) => "The PR was merged, babysit done.".into(),
            Some(End::Closed) => "The PR was closed, so babysit stopped.".into(),
            Some(End::UserPushed) => "You pushed to the branch, so babysit stopped and left CI to you.".into(),
            Some(End::Cap) => format!("Babysit stopped after {MAX_ATTEMPTS} attempts and CI still fails. Over to you."),
            Some(End::Denied(_)) => "Babysit stopped: Claude wasn't allowed to run what it needed.".into(),
            Some(End::Stopped) => "You stopped babysit.".into(),
            Some(End::NeedsYou(why)) => format!("Babysit stopped, the fix needs you: {why}"),
            Some(End::Failed(why)) => format!("Babysit stopped: {why}"),
        }
    }

    /// A few words for the PR's row in the list. None once it's over and nothing is left to say.
    pub fn short(&self) -> Option<String> {
        Some(match &self.ended {
            None if self.fixing => format!("babysitting · fixing CI ({}/{MAX_ATTEMPTS})", self.attempts),
            None => "babysitting".into(),
            Some(End::Green | End::Merged) => "babysit done".into(),
            Some(End::Stopped | End::Closed) => return None,
            Some(_) => "babysit stopped".into(),
        })
    }

    /// It stopped on something you should look at.
    pub fn needs_you(&self) -> bool {
        !matches!(self.ended, None | Some(End::Green | End::Merged | End::Stopped | End::Closed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPEN: PrState = PrState::Open;

    fn t(minutes: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(1_800_000_000, 0).unwrap() + Duration::minutes(minutes)
    }

    #[test]
    fn it_waits_while_ci_runs_and_is_done_when_green() {
        let mut b = Babysit::start("a", t(0));
        assert_eq!(b.on_status(OPEN, "a", Some(Ci::Pending), t(1)), Step::Nothing);
        assert_eq!(b.on_status(OPEN, "a", None, t(2)), Step::Nothing, "no checks yet");
        assert_eq!(b.describe(), "Babysitting · waiting for CI");
        assert_eq!(b.on_status(OPEN, "a", Some(Ci::Passing), t(3)), Step::End);
        assert_eq!(b.ended, Some(End::Green));
        assert_eq!(b.describe(), "CI is green, babysit done.");
        assert_eq!(b.attempts, 0);
        assert_eq!(b.on_status(OPEN, "a", Some(Ci::Failing), t(4)), Step::Nothing, "over is over");
    }

    #[test]
    fn red_ci_starts_an_attempt_and_waits_for_ci_on_what_it_pushed() {
        let mut b = Babysit::start("a", t(0));
        assert_eq!(b.on_status(OPEN, "a", Some(Ci::Failing), t(1)), Step::Fix);
        assert!(b.fixing);
        assert_eq!(b.describe(), "Babysitting · attempt 1 of 5 · fixing CI");
        assert_eq!(b.on_status(OPEN, "a", Some(Ci::Failing), t(2)), Step::Nothing, "one attempt at a time");

        b.on_attempt_done(Attempt::Pushed { head: "b".into(), summary: "fixed the lint".into() }, t(3));
        assert!(!b.fixing);
        assert_eq!(b.note, "fixed the lint");
        assert_eq!(b.describe(), "Babysitting · attempt 1 of 5 · waiting for CI");
        // GitHub still shows the old head and its red CI for a moment: not another attempt.
        assert_eq!(b.on_status(OPEN, "a", Some(Ci::Failing), t(4)), Step::Nothing);
        // Then the pushed commit, with CI running on it.
        assert_eq!(b.on_status(OPEN, "b", Some(Ci::Pending), t(5)), Step::Nothing);
        assert_eq!(b.on_status(OPEN, "b", Some(Ci::Passing), t(9)), Step::End);
        assert_eq!(b.ended, Some(End::Green));
    }

    #[test]
    fn red_again_after_the_fix_ran_starts_the_next_attempt() {
        let mut b = Babysit::start("a", t(0));
        b.on_status(OPEN, "a", Some(Ci::Failing), t(1));
        b.on_attempt_done(Attempt::Pushed { head: "b".into(), summary: String::new() }, t(2));
        assert_eq!(b.on_status(OPEN, "b", Some(Ci::Pending), t(3)), Step::Nothing);
        assert_eq!(b.on_status(OPEN, "b", Some(Ci::Failing), t(6)), Step::Fix);
        assert_eq!(b.attempts, 2);
    }

    #[test]
    fn re_run_checks_are_waited_for_until_they_run_or_the_grace_runs_out() {
        let mut b = Babysit::start("a", t(0));
        b.on_status(OPEN, "a", Some(Ci::Failing), t(1));
        b.on_attempt_done(Attempt::Reran { head: "a".into(), summary: "flaky".into() }, t(2));
        // The failure GitHub shows is the old one until the re-run starts.
        assert_eq!(b.on_status(OPEN, "a", Some(Ci::Failing), t(3)), Step::Nothing);
        // If the re-run is never seen running, the grace runs out and red counts again.
        assert_eq!(b.on_status(OPEN, "a", Some(Ci::Failing), t(2) + grace()), Step::Fix);
        assert_eq!(b.attempts, 2);
    }

    #[test]
    fn a_head_babysit_didnt_push_means_you_pushed() {
        let mut b = Babysit::start("a", t(0));
        assert_eq!(b.on_status(OPEN, "yours", Some(Ci::Failing), t(1)), Step::End);
        assert_eq!(b.ended, Some(End::UserPushed));

        // Also while an attempt runs: the app stops it.
        let mut b = Babysit::start("a", t(0));
        b.on_status(OPEN, "a", Some(Ci::Failing), t(1));
        assert_eq!(b.on_status(OPEN, "yours", Some(Ci::Pending), t(2)), Step::End);
        assert_eq!(b.ended, Some(End::UserPushed));
        b.on_attempt_done(Attempt::Canceled, t(3));
        assert!(!b.fixing);
        assert_eq!(b.ended, Some(End::UserPushed));

        // A branch that moved on GitHub while the attempt worked is the same.
        let mut b = Babysit::start("a", t(0));
        b.on_status(OPEN, "a", Some(Ci::Failing), t(1));
        b.on_attempt_done(Attempt::Moved, t(2));
        assert_eq!(b.ended, Some(End::UserPushed));
    }

    #[test]
    fn it_gives_up_after_five_attempts() {
        let mut b = Babysit::start("h0", t(0));
        for n in 1..=MAX_ATTEMPTS {
            let head = format!("h{}", n - 1);
            assert_eq!(b.on_status(OPEN, &head, Some(Ci::Failing), t(n as i64 * 10)), Step::Fix, "attempt {n}");
            b.on_attempt_done(Attempt::Pushed { head: format!("h{n}"), summary: String::new() }, t(n as i64 * 10 + 1));
            b.on_status(OPEN, &format!("h{n}"), Some(Ci::Pending), t(n as i64 * 10 + 2));
        }
        let last = format!("h{MAX_ATTEMPTS}");
        assert_eq!(b.on_status(OPEN, &last, Some(Ci::Failing), t(100)), Step::End);
        assert_eq!(b.ended, Some(End::Cap));
        assert_eq!(b.attempts, MAX_ATTEMPTS);
        assert!(b.needs_you());
    }

    #[test]
    fn a_denial_stops_it_with_what_was_denied() {
        let mut b = Babysit::start("a", t(0));
        b.on_status(OPEN, "a", Some(Ci::Failing), t(1));
        b.on_attempt_done(Attempt::Denied(vec!["Bash: cargo test".into()]), t(2));
        assert_eq!(b.ended, Some(End::Denied(vec!["Bash: cargo test".into()])));
        assert!(b.needs_you());
        assert_eq!(b.short().as_deref(), Some("babysit stopped"));
    }

    #[test]
    fn a_fix_that_needs_you_or_fails_stops_it() {
        let mut b = Babysit::start("a", t(0));
        b.on_status(OPEN, "a", Some(Ci::Failing), t(1));
        b.on_attempt_done(Attempt::GaveUp("the test checks a behavior you changed".into()), t(2));
        assert_eq!(b.describe(), "Babysit stopped, the fix needs you: the test checks a behavior you changed");

        let mut b = Babysit::start("a", t(0));
        b.on_status(OPEN, "a", Some(Ci::Failing), t(1));
        b.on_attempt_done(Attempt::Failed("push rejected".into()), t(2));
        assert_eq!(b.ended, Some(End::Failed("push rejected".into())));
    }

    #[test]
    fn merged_closed_or_stopped_ends_it() {
        let mut b = Babysit::start("a", t(0));
        assert_eq!(b.on_status(PrState::Merged, "a", Some(Ci::Passing), t(1)), Step::End);
        assert_eq!(b.ended, Some(End::Merged));

        let mut b = Babysit::start("a", t(0));
        assert_eq!(b.on_status(PrState::Closed, "a", None, t(1)), Step::End);
        assert_eq!(b.ended, Some(End::Closed));
        assert_eq!(b.short(), None);

        let mut b = Babysit::start("a", t(0));
        b.on_status(OPEN, "a", Some(Ci::Failing), t(1));
        assert_eq!(b.stop(), Step::End);
        assert_eq!(b.ended, Some(End::Stopped));
        assert_eq!(b.stop(), Step::Nothing);
        assert!(!b.needs_you());
    }

    #[test]
    fn after_a_restart_an_interrupted_attempt_counts_and_its_push_is_babysits() {
        let mut b = Babysit::start("a", t(0));
        b.on_status(OPEN, "a", Some(Ci::Failing), t(1));
        let saved: Babysit = serde_json::from_str(&serde_json::to_string(&b).unwrap()).unwrap();
        assert_eq!(saved, b);
        let mut b = saved;
        b.recover(Some("b".into()));
        assert!(!b.fixing);
        assert_eq!(b.attempts, 1);
        assert_eq!(b.on_status(OPEN, "b", Some(Ci::Failing), t(5)), Step::Fix, "not your push");
        assert_eq!(b.attempts, 2);
    }
}
