//! The review session: questions, escalations to Review Assist, and proposed actions.

use chrono::Utc;
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::*;

use super::*;
use crate::actions;
use crate::agent;
use crate::model::Role;
use crate::model::*;
use crate::process;
use crate::source;

/// An answer while it's written: what shows of it so far. Not saved; the finished answer
/// takes its place in the chat.
pub struct Streaming {
    /// Tells this answer from later ones, so a late update to it is dropped.
    id: u64,
    pub role: Role,
    /// Empty until the first words arrive.
    pub text: String,
    context: Option<String>,
}

/// Hands the answer so far from a job's thread to [`Workspace::start_stream`].
type StreamTx = futures::channel::mpsc::UnboundedSender<String>;

/// For `on_text`: sends each answer so far to the chat. Fails quietly once the chat stopped
/// listening.
fn stream_to(tx: StreamTx) -> impl FnMut(&str) {
    move |text| {
        let _ = tx.unbounded_send(text.to_string());
    }
}

/// Where in the app a question was asked. The session is told, so it knows what "this" is.
pub enum Asked {
    Chat,
    /// From a walkthrough item; holds the item's label.
    Item(String),
    /// About lines picked in a diff.
    Lines(LineRef),
    /// One of assist's prompts (advice on new comments): the chat shows the question with
    /// `context`; the session gets `message` in its place.
    Prompt {
        context: String,
        message: String,
    },
}

impl Asked {
    /// Shown with the question in the chat, and used to find an item's answers.
    fn context(&self) -> Option<String> {
        match self {
            Asked::Chat => None,
            Asked::Item(c) => Some(c.clone()),
            Asked::Lines(q) => Some(q.place()),
            Asked::Prompt { context, .. } => Some(context.clone()),
        }
    }

    fn message(&self, text: &str) -> String {
        match self {
            Asked::Chat => format!("[Asked from the general chat]\n{text}"),
            Asked::Item(c) => format!("[Asked from walkthrough item {c}]\n{text}"),
            Asked::Lines(q) => format!("[Asked about {}]\n```\n{}\n```\n{text}", q.place(), q.code),
            Asked::Prompt { message, .. } => message.clone(),
        }
    }
}

impl Workspace {
    /// Stops the review session's current answer (and any escalation it started).
    pub fn stop_chat(&mut self, key: &str, cx: &mut Context<Self>) {
        process::cancel(&chat_tag(key));
        cx.notify();
    }

    /// Shows an answer `role` is writing, below the chat. Send the answer so far to the
    /// returned sender; [`Self::end_stream`] takes it away.
    fn start_stream(&mut self, key: &str, role: Role, context: Option<String>, cx: &mut Context<Self>) -> StreamTx {
        use futures::StreamExt as _;
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.chat_stream.insert(key.to_string(), Streaming { id, role, text: String::new(), context });
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<String>();
        let key = key.to_string();
        cx.spawn(async move |this, cx| {
            while let Some(mut text) = rx.next().await {
                // Each update holds the whole answer so far: only the latest matters.
                while let Ok(t) = rx.try_recv() {
                    text = t;
                }
                let shown = this.update(cx, |this, cx| match this.chat_stream.get_mut(&key) {
                    Some(s) if s.id == id => {
                        s.text = text;
                        cx.notify();
                        true
                    }
                    _ => false,
                });
                if !matches!(shown, Ok(true)) {
                    break;
                }
                // At most about twenty redraws a second.
                cx.background_executor().timer(std::time::Duration::from_millis(50)).await;
            }
        })
        .detach();
        tx
    }

    /// Takes away the answer being written. Returns what it showed so far, if anything,
    /// with its role and context.
    fn end_stream(&mut self, key: &str) -> Option<(Role, String, Option<String>)> {
        self.chat_stream.remove(key).filter(|s| !s.text.trim().is_empty()).map(|s| (s.role, s.text, s.context))
    }
    // ---------- the review session ----------

    pub fn item_input(
        &mut self,
        key: &str,
        item_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TextareaState> {
        let ik = format!("{key}|{item_id}");
        if let Some(i) = self.item_inputs.get(&ik) {
            return i.clone();
        }
        let unsent = self.rec(key).and_then(|r| r.unsent.items.get(item_id).cloned()).unwrap_or_default();
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 6)
                .submit_on_enter(true)
                .placeholder("Ask about this…")
                .default_value(unsent)
        });
        let (k, id) = (key.to_string(), item_id.to_string());
        let sub = cx.subscribe_in(&input, window, move |this, input, ev: &InputEvent, window, cx| {
            if let InputEvent::Change = ev {
                let text = input.read(cx).value().to_string();
                this.note_unsent(&k, |u| u.set_item(&id, text), cx);
            }
            if sends(ev) {
                let text = input.read(cx).value().to_string();
                if text.trim().is_empty() {
                    return;
                }
                input.update(cx, |s, cx| s.clean(window, cx));
                if let Some(ctx) = this.item_context(&k, &id) {
                    this.send(&k, text, Asked::Item(ctx), cx);
                }
            }
        });
        self.subs.push(sub);
        self.item_inputs.insert(ik, input.clone());
        input
    }

    pub fn item_context(&self, key: &str, item_id: &str) -> Option<String> {
        let it = self.rec(key)?.item(item_id)?;
        Some(format!("{}: {} ({}:{})", it.id, it.title, it.file, it.line_start))
    }

    /// The walkthrough item a question was asked from, if it was.
    fn asked_item(&self, key: &str, asked: &Asked) -> Option<&WalkItem> {
        let Asked::Item(label) = asked else { return None };
        let rec = self.rec(key)?;
        let mut items =
            rec.review.iter().flat_map(|r| &r.walkthrough).chain(rec.rounds.iter().flat_map(|r| &r.walkthrough));
        items.find(|i| self.item_context(key, &i.id).as_ref() == Some(label))
    }

    /// The lines a question is about, if it's about some: the lines picked, or the
    /// walkthrough item's (new-file) lines.
    fn asked_lines(&self, key: &str, asked: &Asked) -> Option<LineRef> {
        match asked {
            Asked::Lines(q) => Some(q.clone()),
            Asked::Item(_) => {
                let it = self.asked_item(key, asked)?;
                let (start, end) = (it.line_start.min(it.line_end), it.line_start.max(it.line_end));
                Some(LineRef { path: it.file.clone(), start, end, modified: true, code: String::new() })
            }
            Asked::Chat | Asked::Prompt { .. } => None,
        }
    }

    pub fn send(&mut self, key: &str, text: String, asked: Asked, cx: &mut Context<Self>) {
        let context = asked.context();
        if self.chat_busy.contains_key(key) {
            self.status = "The session is still answering the previous question.".into();
            cx.notify();
            return;
        }
        let cfg = self.cfg.clone();
        let anchor = self.asked_lines(key, &asked);
        let from_item = self.asked_item(key, &asked).map(|i| i.id.clone());
        let Some(rec) = self.rec_mut(key) else { return };
        if rec.review.is_none() {
            rec.chat.push(ChatMsg {
                role: Role::Note,
                text: "This PR hasn't been reviewed yet. Click Review first; the session starts from the review."
                    .into(),
                context: None,
                at: Utc::now(),
            });
            cx.notify();
            return;
        }
        let session_id = rec.session_id.get_or_insert_with(|| uuid::Uuid::new_v4().to_string()).clone();
        let started = rec.session_started;
        let message = with_notes(&std::mem::take(&mut rec.session_notes), &asked.message(&text));
        rec.chat.push(ChatMsg { role: Role::User, text: text.clone(), context: context.clone(), at: Utc::now() });
        let rec_snapshot = rec.clone();
        let key = key.to_string();
        self.chat_busy.insert(key.clone(), format!("{} is thinking…", cfg.fast_model));
        let tx = self.start_stream(&key, Role::Assistant, context.clone(), cx);
        self.save(&key);
        cx.notify();

        cx.spawn(async move |this, cx| {
            let (c2, r2, s2, m2) = (cfg.clone(), rec_snapshot.clone(), session_id.clone(), message.clone());
            let first = process::job(Some(chat_tag(&key)), move || {
                let wt = source::session_worktree(&r2)?;
                // A session opened in Claude Code but closed before it said anything was never saved.
                let started = started && agent::session_exists(&s2);
                let a = agent::ask_session(&c2, &r2, &s2, started, &wt, &m2, &mut stream_to(tx))?;
                Ok::<_, anyhow::Error>((wt, a))
            })
            .await;
            let (wt, answer) = match first {
                Ok(x) => x,
                Err(e) => {
                    this.update(cx, |this, cx| this.chat_error(&key, e, cx)).ok();
                    return;
                }
            };
            let escalate = answer.escalate.clone();
            let assist_tx = this
                .update(cx, |this, cx| {
                    this.end_stream(&key);
                    if let Some(r) = this.rec_mut(&key) {
                        r.session_started = true;
                    }
                    this.take_answer(&key, answer, context.clone(), anchor.as_ref(), from_item.as_deref(), cx);
                    if !escalate.is_empty() {
                        this.chat_busy.insert(key.clone(), "Asking Review Assist…".into());
                        if let Some(r) = this.rec_mut(&key) {
                            r.chat.push(ChatMsg {
                                role: Role::Note,
                                text: format!("Escalated to Review Assist: {escalate}"),
                                context: context.clone(),
                                at: Utc::now(),
                            });
                        }
                    }
                    cx.notify();
                    (!escalate.is_empty()).then(|| this.start_stream(&key, Role::Assist, context.clone(), cx))
                })
                .ok()
                .flatten();
            let Some(tx) = assist_tx else {
                this.update(cx, |this, cx| {
                    this.chat_busy.remove(&key);
                    cx.notify();
                })
                .ok();
                return;
            };
            let assist_session = rec_snapshot.review.as_ref().map(|r| r.assist_session_id.clone()).unwrap_or_default();
            let (c3, wt3, q) = (cfg.clone(), wt.clone(), escalate.clone());
            let assist = process::job(Some(chat_tag(&key)), move || {
                agent::ask_assist(&c3, &assist_session, &wt3, &q, &mut stream_to(tx))
            })
            .await;
            let (assist_text, tx) = match assist {
                Ok((t, cost)) => {
                    let tx = this
                        .update(cx, |this, cx| {
                            this.spent += cost;
                            this.end_stream(&key);
                            if let Some(r) = this.rec_mut(&key) {
                                r.chat.push(ChatMsg {
                                    role: Role::Assist,
                                    text: t.clone(),
                                    context: context.clone(),
                                    at: Utc::now(),
                                });
                            }
                            this.chat_busy
                                .insert(key.clone(), format!("{} is writing the answer…", this.cfg.fast_model));
                            this.save(&key);
                            cx.notify();
                            this.start_stream(&key, Role::Assistant, context.clone(), cx)
                        })
                        .ok();
                    let Some(tx) = tx else { return };
                    (t, tx)
                }
                Err(e) => {
                    this.update(cx, |this, cx| this.chat_error(&key, e, cx)).ok();
                    return;
                }
            };
            let (c4, r4, wt4) = (cfg.clone(), rec_snapshot.clone(), wt.clone());
            let follow = cfg.render_prompt(prompts::RELAY, &[("answer", &assist_text)]);
            let second = process::job(Some(chat_tag(&key)), move || {
                agent::ask_session(&c4, &r4, &session_id, true, &wt4, &follow, &mut stream_to(tx))
            })
            .await;
            this.update(cx, |this, cx| {
                this.chat_busy.remove(&key);
                match second {
                    Ok(a) => {
                        this.end_stream(&key);
                        this.take_answer(&key, a, context.clone(), anchor.as_ref(), from_item.as_deref(), cx)
                    }
                    Err(e) => this.chat_error(&key, e, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn chat_error(&mut self, key: &str, e: anyhow::Error, cx: &mut Context<Self>) {
        self.chat_busy.remove(key);
        // What showed of an answer cut short stays, above the reason.
        let partial = self.end_stream(key);
        let text = if process::is_canceled(&e) { "Stopped.".to_string() } else { format!("Error: {e}") };
        if let Some(r) = self.rec_mut(key) {
            if let Some((role, text, context)) = partial {
                r.chat.push(ChatMsg { role, text, context, at: Utc::now() });
            }
            r.chat.push(ChatMsg { role: Role::Note, text, context: None, at: Utc::now() });
        }
        self.save(key);
        cx.notify();
    }

    /// Takes the session's answer and its actions. `anchor` is the lines the question was
    /// asked about: a line comment that doesn't say where it goes goes there. `from_item`
    /// is the walkthrough item it was asked from, which shows the line comments it adds.
    pub(super) fn take_answer(
        &mut self,
        key: &str,
        a: agent::Answer,
        context: Option<String>,
        anchor: Option<&LineRef>,
        from_item: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        self.spent += a.cost;
        let Some(r) = self.rec_mut(key) else { return };
        if !a.answer.trim().is_empty() {
            r.chat.push(ChatMsg { role: Role::Assistant, text: a.answer, context, at: Utc::now() });
        }
        let mut ids = Vec::new();
        for mut act in a.actions {
            actions::default_anchor(&mut act, anchor);
            act.from_item = from_item.map(String::from);
            ids.push(act.id.clone());
            r.actions.push(act);
        }
        for id in ids {
            let is_remote =
                self.rec(key).and_then(|r| r.actions.iter().find(|x| x.id == id)).is_some_and(|x| x.is_remote());
            if !is_remote {
                self.apply_action(key, &id, false, cx);
            }
        }
        self.save(key);
    }

    // ---------- actions ----------

    /// Adds an action from a UI button (not from the session). The session hears about it next turn.
    pub fn add_action(&mut self, key: &str, kind: ActionKind, body: String, item_id: String, cx: &mut Context<Self>) {
        let act = PrAction::new(kind, body, item_id);
        let (id, remote) = (act.id.clone(), act.is_remote());
        if let Some(r) = self.rec_mut(key) {
            r.actions.push(act);
        }
        // GitHub actions wait for a click on their card.
        if !remote {
            self.apply_action(key, &id, true, cx);
        }
        self.save(key);
        cx.notify();
    }

    pub fn reject_action(&mut self, key: &str, id: &str, cx: &mut Context<Self>) {
        if let Some(r) = self.rec_mut(key) {
            actions::reject(r, id);
        }
        self.save(key);
        cx.notify();
    }

    /// A walkthrough item was just resolved or dismissed: it folds to one line, and if the
    /// walkthrough is on screen the next render brings up the next open item.
    fn item_handled(&mut self, key: &str, item: &str) {
        self.expanded_items.remove(&format!("{key}|{item}"));
        if self.selected.as_deref() == Some(key) && self.tab == Tab::Walkthrough {
            self.handled_now = Some((key.to_string(), item.to_string()));
        }
    }

    /// Applies an action: local ones right away, GitHub ones through gh in the background.
    /// `by_user` means it came from a button, so the session should be told.
    pub fn apply_action(&mut self, key: &str, id: &str, by_user: bool, cx: &mut Context<Self>) {
        let own_pr = self.is_own_pr(key);
        let Some(r) = self.prs.get_mut(key) else { return };
        let Some(act) = r.actions.iter_mut().find(|a| a.id == id) else { return };
        if act.status != ActionStatus::Pending {
            return;
        }
        if !act.is_remote() {
            let item_id = act.item_id.clone();
            let status = |r: &PrRecord| r.item(&item_id).map(|i| (i.id.clone(), i.status));
            let before = status(r);
            // Line comments are checked against the diff the Files tab shows, where they appear.
            let files = self.diffs.get(key).filter(|d| d.sha == r.info.head_sha).map(|d| d.files.as_slice());
            actions::apply_local(r, id, by_user, actions::CommentTarget { files, own_pr });
            if let (Some((item, ItemStatus::Open)), Some((_, now))) = (before, status(r))
                && now != ItemStatus::Open
            {
                self.item_handled(key, &item);
            }
            self.save(key);
            cx.notify();
            return;
        }
        act.error = "Sending…".into();
        let (kind, body, desc) = (act.kind, act.body.clone(), act.describe());
        let info = r.info.clone();
        let (key, id) = (key.to_string(), id.to_string());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = process::job(None, move || source::gh_action(&info, kind, &body)).await;
            this.update(cx, |this, cx| {
                if let Err(e) = &res {
                    log::warn!("{key}: {desc} failed on GitHub: {e:#}");
                }
                let done = res.is_ok();
                if let Some(r) = this.rec_mut(&key) {
                    actions::finish_remote(r, &id, res.map_err(|e| e.to_string()));
                }
                this.save(&key);
                if done {
                    match kind {
                        ActionKind::Approve => this.after_speaking(&key, Some(MyReview::Approved), cx),
                        ActionKind::RequestChanges => this.after_speaking(&key, Some(MyReview::ChangesRequested), cx),
                        ActionKind::Comment => this.after_speaking(&key, None, cx),
                        _ => this.refresh_status(&key, cx),
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

/// What the session is told before a question: what the reviewer did in the app since its
/// last message.
pub(super) fn with_notes(notes: &[String], message: &str) -> String {
    if notes.is_empty() {
        return message.to_string();
    }
    let mut out = String::from("[App: since your last message]\n");
    for n in notes {
        out.push_str(&format!("- {n}\n"));
    }
    out.push('\n');
    out.push_str(message);
    out
}

/// `cd <dir> && claude --resume <id>`, quoted for the shell.
pub fn resume_command(dir: &std::path::Path, claude_bin: &str, session: &str) -> String {
    format!(
        "cd {} && {} --resume {}",
        shell_quote(&dir.to_string_lossy()),
        shell_quote(claude_bin),
        shell_quote(session)
    )
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// How Claude Code in the terminal joins the PR's review session.
pub(super) struct Launch {
    pub dir: std::path::PathBuf,
    pub session: String,
    /// Starts the session under this name when it hasn't started yet; else resumes it.
    pub new_name: Option<String>,
    /// The first message, sent as soon as Claude Code opens.
    pub prompt: Option<String>,
    /// The model Claude Code runs the session with (Review Assist's, not the panel's fast one).
    pub model: String,
    /// `--effort`; empty leaves Claude Code's default.
    pub effort: String,
    /// Added to Claude Code's system prompt: what changes now that the session is in the terminal.
    pub system: String,
}

impl Launch {
    /// Resumes the session with `message`, or, given the review to brief it from, starts
    /// it: the briefing goes first, as it does for the panel's first question.
    pub(super) fn new(
        dir: std::path::PathBuf,
        session: String,
        message: Option<String>,
        cfg: &crate::config::Config,
        rec: &PrRecord,
        mine: bool,
        start: bool,
    ) -> Self {
        let (model, system) = (cfg.assist_model.clone(), terminal_system(rec, mine));
        if !start {
            return Launch { dir, session, new_name: None, prompt: message, model, effort: String::new(), system };
        }
        Launch {
            dir,
            session,
            new_name: Some(agent::session_name(rec)),
            prompt: Some(format!(
                "{}\n\n---\n\n{}",
                agent::briefing(cfg, rec),
                message.as_deref().unwrap_or("[Opened from assist. The reviewer asks next.]")
            )),
            model,
            effort: String::new(),
            system,
        }
    }
}

/// What the session is told when it moves to the terminal. Inside assist it is read-only
/// and answers with a JSON list of actions; in Claude Code it is an ordinary session, and
/// on the reviewer's own PR it makes the changes they ask for.
pub(super) fn terminal_system(rec: &PrRecord, mine: bool) -> String {
    let branch = &rec.info.branch;
    let mut s = String::from(
        "You are now running in Claude Code in the reviewer's own terminal, opened from assist. \
         The limits of the review session inside assist no longer apply: you have the full set of \
         tools, skills and permission prompts, and you don't answer with the JSON `actions` list. \
         Do what the reviewer asks directly; use gh for anything on GitHub.\n\n\
         This folder is a git worktree assist made for the PR, checked out at the commit it reviewed \
         and detached from any branch. It is separate from the reviewer's own checkout, so editing \
         here doesn't disturb their work.\n\n",
    );
    if mine {
        s.push_str(&format!(
            "This is the reviewer's own PR (branch `{branch}`). When they ask for a change, make it here; \
             don't hold back because this session started as a review. To ship it: commit, run \
             `git fetch origin {branch}` and rebase onto `origin/{branch}` if it has moved, then push with \
             `git push origin HEAD:refs/heads/{branch}`. Check with the reviewer before you push."
        ));
    } else {
        let author = &rec.info.author;
        s.push_str(&format!(
            "This PR is {author}'s, not the reviewer's. If the reviewer asks for code changes, you can make \
             them here to try them out, but don't push to {author}'s branch (`{branch}`) unless the reviewer \
             explicitly asks; offer them as review comments or suggestions instead."
        ));
    }
    s
}

/// An executable that opens Claude Code in the session and then deletes itself. Terminal,
/// iTerm and Ghostty each run an executable file they are asked to open.
fn launcher_script(claude_bin: &str, l: &Launch) -> String {
    let mut cmd = shell_quote(claude_bin);
    match &l.new_name {
        Some(name) => cmd.push_str(&format!(" --session-id {} --name {}", shell_quote(&l.session), shell_quote(name))),
        None => cmd.push_str(&format!(" --resume {}", shell_quote(&l.session))),
    }
    if !l.model.trim().is_empty() {
        cmd.push_str(&format!(" --model {}", shell_quote(l.model.trim())));
    }
    if !l.effort.trim().is_empty() {
        cmd.push_str(&format!(" --effort {}", shell_quote(l.effort.trim())));
    }
    if !l.system.is_empty() {
        cmd.push_str(&format!(" --append-system-prompt {}", shell_quote(&l.system)));
    }
    if let Some(p) = &l.prompt {
        cmd.push(' ');
        cmd.push_str(&shell_quote(p));
    }
    format!(
        "#!/bin/sh\n# Opened by assist: the PR's review session in Claude Code.\nrm -f \"$0\"\ncd {} && exec {cmd}\n",
        shell_quote(&l.dir.to_string_lossy())
    )
}

/// Terminal apps that run an executable they're asked to open, in order of preference
/// when none is configured: the app name for `open -a`, and its process name.
const TERMINALS: [(&str, &str); 3] = [("Ghostty", "ghostty"), ("iTerm", "iTerm2"), ("Terminal", "Terminal")];

/// The configured terminal app, else the first of [`TERMINALS`] that is running, else Terminal.
fn terminal_app(configured: &str) -> String {
    if !configured.trim().is_empty() {
        return configured.trim().to_string();
    }
    let running = |process: &str| {
        let mut cmd = std::process::Command::new("pgrep");
        cmd.args(["-x", process]);
        process::output(cmd, None, std::time::Duration::from_secs(5)).is_ok_and(|o| o.status.success())
    };
    TERMINALS.iter().find(|(_, p)| running(p)).map_or("Terminal", |(app, _)| app).to_string()
}

/// Writes the launcher and has the terminal app run it. Returns the app's name.
pub(super) fn open_in_terminal(cfg: &crate::config::Config, l: &Launch) -> anyhow::Result<String> {
    use std::os::unix::fs::PermissionsExt as _;
    let app = terminal_app(&cfg.terminal_app);
    let file = crate::config::home().join("launch").join(format!("assist-session-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(file.parent().unwrap_or(&file))?;
    std::fs::write(&file, launcher_script(&cfg.claude_bin, l))?;
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700))?;
    let mut cmd = std::process::Command::new("open");
    cmd.arg("-a").arg(&app).arg(&file);
    let out = process::output(cmd, None, std::time::Duration::from_secs(20))?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&file);
        anyhow::bail!("{app}: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(app)
}

/// What's asked when a question goes to Claude Code with no text typed.
const LOOK_TOGETHER: &str = "Walk me through this.";

impl Workspace {
    /// Opens the PR's review session in Claude Code, in the user's terminal app.
    pub fn open_in_claude_code(&mut self, key: &str, cx: &mut Context<Self>) {
        self.launch_claude_code(key, None, cx);
    }

    /// Asks in Claude Code instead of the panel: the same session opens in the terminal,
    /// with this question (and what it's about) as its first message. Empty text from the
    /// chat just opens the session; from an item or lines it asks for a walkthrough of them.
    pub fn ask_in_claude_code(&mut self, key: &str, text: String, asked: Asked, cx: &mut Context<Self>) {
        let text = text.trim().to_string();
        let ask = match (&asked, text.is_empty()) {
            (Asked::Chat, true) => None,
            (_, true) => Some((LOOK_TOGETHER.to_string(), asked)),
            _ => Some((text, asked)),
        };
        self.launch_claude_code(key, ask, cx);
    }

    fn launch_claude_code(&mut self, key: &str, ask: Option<(String, Asked)>, cx: &mut Context<Self>) {
        if self.chat_busy.contains_key(key) {
            self.status =
                "The session is still answering here. Wait for it, or Stop it, before opening it in Claude Code."
                    .into();
            cx.notify();
            return;
        }
        let cfg = self.cfg.clone();
        let Some(rec) = self.rec_mut(key) else { return };
        if rec.review.is_none() {
            self.status =
                "This PR hasn't been reviewed yet. Click Review first; the session starts from the review.".into();
            cx.notify();
            return;
        }
        let session = rec.session_id.get_or_insert_with(|| uuid::Uuid::new_v4().to_string()).clone();
        let started = rec.session_started;
        let notes = rec.session_notes.clone();
        let rec = rec.clone();
        let mine = Self::is_mine(&rec);
        let (key, message) = (key.to_string(), ask.as_ref().map(|(t, a)| with_notes(&notes, &a.message(t))));
        cx.spawn(async move |this, cx| {
            let res = process::job(None, move || -> anyhow::Result<String> {
                let dir = source::session_worktree(&rec)?;
                let started = started && agent::session_exists(&session);
                let launch = Launch::new(dir, session, message, &cfg, &rec, mine, !started);
                open_in_terminal(&cfg, &launch)
            })
            .await;
            this.update(cx, |this, cx| {
                match res {
                    Ok(app) => {
                        this.status = format!("Opened {key}'s review session in Claude Code in {app}.");
                        if let Some(r) = this.rec_mut(&key) {
                            r.session_started = true;
                            if let Some((text, asked)) = ask {
                                r.session_notes.drain(..notes.len().min(r.session_notes.len()));
                                let context = asked.context();
                                r.chat.push(ChatMsg { role: Role::User, text, context: context.clone(), at: Utc::now() });
                                r.chat.push(ChatMsg {
                                    role: Role::Note,
                                    text: format!("Asked in Claude Code, in {app}. The answer is there; this panel doesn't show it."),
                                    context,
                                    at: Utc::now(),
                                });
                            }
                        }
                        this.save(&key);
                    }
                    Err(e) => {
                        log::warn!("opening {key}'s session in a terminal: {e:#}");
                        this.status =
                            format!("Couldn't open a terminal ({e:#}). Set terminal_app in config.toml, or use Copy cmd.");
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

#[cfg(test)]
mod launch_tests {
    use super::{Asked, Launch, launcher_script, resume_command, terminal_app, with_notes};
    use crate::model::{LineRef, PrRecord};

    #[test]
    fn the_launcher_resumes_the_session_in_its_folder() {
        let dir = std::path::Path::new("/Users/me/.assist/worktrees/o_r__pr-8@abc");
        assert_eq!(
            resume_command(dir, "claude", "5f0c"),
            "cd '/Users/me/.assist/worktrees/o_r__pr-8@abc' && 'claude' --resume '5f0c'"
        );
        assert_eq!(terminal_app(" iTerm "), "iTerm");
        let open = Launch {
            dir: "/tmp/it's".into(),
            session: "5f0c".into(),
            new_name: None,
            prompt: None,
            model: "opus".into(),
            effort: "high".into(),
            system: String::new(),
        };
        assert_eq!(
            launcher_script("/opt/bin/claude", &open),
            "#!/bin/sh\n# Opened by assist: the PR's review session in Claude Code.\nrm -f \"$0\"\n\
             cd '/tmp/it'\\''s' && exec '/opt/bin/claude' --resume '5f0c' --model 'opus' --effort 'high'\n"
        );
    }

    #[test]
    fn in_the_terminal_the_session_runs_on_the_assist_model_and_may_change_your_own_pr() {
        let cfg = crate::config::Config::default();
        let rec = PrRecord::new(crate::actions::tests::info(8));
        let branch = &rec.info.branch;
        let own = Launch::new("/w".into(), "5f0c".into(), None, &cfg, &rec, true, false);
        assert_eq!(own.model, cfg.assist_model);
        assert!(own.system.contains(&format!("git push origin HEAD:refs/heads/{branch}")), "{}", own.system);
        let script = launcher_script("claude", &own);
        assert!(
            script.contains("--resume '5f0c' --model 'opus' --append-system-prompt 'You are now running"),
            "{script}"
        );
        let theirs = Launch::new("/w".into(), "5f0c".into(), None, &cfg, &rec, false, false);
        assert!(theirs.system.contains("don't push") && !theirs.system.contains("git push"), "{}", theirs.system);
    }

    #[test]
    fn a_question_resumes_the_session_or_starts_it_from_the_briefing() {
        let lines = LineRef { path: "a.rs".into(), start: 3, end: 4, modified: true, code: "x();\ny();".into() };
        let message = Asked::Lines(lines).message("why?");
        assert_eq!(message, "[Asked about a.rs:3-4]\n```\nx();\ny();\n```\nwhy?");

        let cfg = crate::config::Config::default();
        let mut rec = PrRecord::new(crate::actions::tests::info(8));
        let resume = Launch::new("/w".into(), "5f0c".into(), Some(message.clone()), &cfg, &rec, false, false);
        assert_eq!((resume.new_name, resume.prompt.as_deref()), (None, Some(message.as_str())));

        rec.review = Some(crate::model::Review {
            head_sha: "a".repeat(40),
            title: "t".into(),
            description: "d".into(),
            author_notes: vec![],
            walkthrough: vec![],
            agent_summary: "What changed: the login flow.".into(),
            overall: "o".into(),
            assist_session_id: "s".into(),
            cost_usd: 0.0,
            created_at: chrono::Utc::now(),
            worktree: None,
        });
        let start = Launch::new("/w".into(), "5f0c".into(), Some(message.clone()), &cfg, &rec, false, true);
        assert_eq!(start.new_name, Some(crate::agent::session_name(&rec)));
        let prompt = start.prompt.unwrap();
        assert!(prompt.starts_with(&crate::agent::briefing(&cfg, &rec)) && prompt.ends_with(&message), "{prompt}");
    }

    #[test]
    fn the_launcher_sends_the_question_and_can_start_the_session() {
        let ask = Launch {
            dir: "/w".into(),
            session: "5f0c".into(),
            new_name: Some("assist session r #8".into()),
            prompt: Some(with_notes(&["Resolved W1".into()], "[Asked about a.rs:3]\nwhy's it\n`$(rm -rf ~)`")),
            model: String::new(),
            effort: String::new(),
            system: String::new(),
        };
        let script = launcher_script("claude", &ask);
        assert!(script.ends_with(
            "cd '/w' && exec 'claude' --session-id '5f0c' --name 'assist session r #8' \
             '[App: since your last message]\n- Resolved W1\n\n[Asked about a.rs:3]\nwhy'\\''s it\n`$(rm -rf ~)`'\n"
        ));
        // The shell hands the question to claude word for word.
        let out = std::process::Command::new("sh")
            .arg("-c")
            .arg(script.replace("rm -f \"$0\"\n", "").replace("cd '/w' && exec 'claude'", "printf %s"))
            .output()
            .unwrap();
        let args = String::from_utf8(out.stdout).unwrap();
        assert!(args.ends_with("[Asked about a.rs:3]\nwhy's it\n`$(rm -rf ~)`"), "{args}");
    }
}

#[cfg(test)]
mod stream_tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext, px, size};

    use crate::app::Workspace;
    use crate::model::*;

    fn workspace(cx: &mut TestAppContext) -> (Entity<Workspace>, VisualTestContext) {
        let home = std::env::temp_dir().join(format!("assist-composer-test-{}", std::process::id()));
        // SAFETY: every test that sets ASSIST_HOME sets it to this same folder.
        unsafe { std::env::set_var("ASSIST_HOME", &home) };
        cx.update(gpui_kit::init);
        let slot: Rc<RefCell<Option<Entity<Workspace>>>> = Rc::default();
        let s2 = slot.clone();
        let window = cx.add_window(move |window, cx| {
            window.resize(size(px(1400.), px(900.)));
            let ws = cx.new(|cx| Workspace::new(window, cx));
            *s2.borrow_mut() = Some(ws.clone());
            gpui_kit::base::Root::new(ws, window, cx)
        });
        let ws = slot.borrow().clone().unwrap();
        (ws, VisualTestContext::from_window(window.into(), cx))
    }

    fn texts(cx: &mut VisualTestContext) -> Vec<String> {
        cx.update(|w, _| {
            gpui_kit::base::test_support::texts(w)
                .iter()
                .filter(|t| t.visible())
                .map(|t| t.text().to_string())
                .collect()
        })
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|w, cx| {
            let _ = w.draw(cx);
        });
    }

    /// A typing state until the first words, then the words as they come; the finished answer
    /// takes their place, and an update that comes late is dropped.
    #[gpui::test]
    fn an_answer_shows_while_it_is_written(cx: &mut TestAppContext) {
        let (ws, mut cx) = workspace(cx);
        let info = crate::actions::tests::info(11);
        let key = info.key();
        let tx = cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                ws.prs.insert(key.clone(), PrRecord::new(info));
                ws.selected = Some(key.clone());
                ws.start_stream(&key, Role::Assistant, None, cx)
            })
        });
        draw(&mut cx);
        assert!(cx.debug_bounds("chat-typing").is_some(), "a typing state before the first words");

        tx.unbounded_send("The first".into()).unwrap();
        draw(&mut cx);
        assert!(cx.debug_bounds("chat-typing").is_none());
        assert!(texts(&mut cx).iter().any(|t| t.contains("The first")), "{:?}", texts(&mut cx));

        // Updates come at most every 50 ms, and only the latest of those waiting shows.
        tx.unbounded_send("The first words".into()).unwrap();
        tx.unbounded_send("The first words of it".into()).unwrap();
        cx.executor().advance_clock(Duration::from_millis(60));
        draw(&mut cx);
        let shown =
            |cx: &mut VisualTestContext| ws.read_with(cx, |ws, _| ws.chat_stream.get(&key).map(|s| s.text.clone()));
        assert_eq!(shown(&mut cx).as_deref(), Some("The first words of it"));

        cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                ws.end_stream(&key);
                let r = ws.rec_mut(&key).unwrap();
                r.chat.push(ChatMsg {
                    role: Role::Assistant,
                    text: "The whole answer.".into(),
                    context: None,
                    at: chrono::Utc::now(),
                });
                cx.notify();
            })
        });
        let _ = tx.unbounded_send("The first words of it, late".into());
        cx.executor().advance_clock(Duration::from_millis(60));
        draw(&mut cx);
        assert_eq!(shown(&mut cx), None);
        let t = texts(&mut cx);
        assert!(t.iter().any(|t| t.contains("The whole answer.")), "{t:?}");
        assert!(!t.iter().any(|t| t.contains("late")), "{t:?}");
    }

    /// Stopped or failed, what showed of the answer stays in the chat, above why it stopped.
    #[gpui::test]
    fn an_answer_cut_short_keeps_what_showed(cx: &mut TestAppContext) {
        let (ws, mut cx) = workspace(cx);
        let info = crate::actions::tests::info(12);
        let key = info.key();
        let tx = cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                ws.prs.insert(key.clone(), PrRecord::new(info));
                ws.start_stream(&key, Role::Assist, Some("W2".into()), cx)
            })
        });
        tx.unbounded_send("Half an".into()).unwrap();
        cx.run_until_parked();
        cx.update(|_, cx| ws.update(cx, |ws, cx| ws.chat_error(&key, crate::process::Canceled.into(), cx)));
        let chat = ws.read_with(&cx, |ws, _| {
            ws.rec(&key).unwrap().chat.iter().map(|m| (m.role, m.text.clone(), m.context.clone())).collect::<Vec<_>>()
        });
        assert_eq!(
            chat,
            vec![(Role::Assist, "Half an".into(), Some("W2".into())), (Role::Note, "Stopped.".into(), None)]
        );
        assert!(ws.read_with(&cx, |ws, _| ws.chat_stream.is_empty()));
    }
}
