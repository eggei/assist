//! The draft replies and comments the review session proposes in its answers (see
//! `reply_drafts`): cards in the chat where you edit the text and post it where it goes.
//!
//! On someone else's PR a posted card joins your pending review on GitHub, like a comment
//! written in Files, and goes out when you submit the review. On your own PR, which has no
//! review in assist, it's posted right away.

use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::*;

use super::*;
use crate::actions;
use crate::reply_drafts::{Proposal, Target};
use crate::source::pending;

/// The cards' editors and the posts on their way.
#[derive(Default)]
pub struct ReplyCardsUi {
    /// Editors by `<pr>|<card id>`.
    inputs: HashMap<String, Entity<TextareaState>>,
    /// Cards being posted, by the same key.
    posting: HashSet<String>,
}

impl ReplyCardsUi {
    pub fn posting(&self, key: &str, id: &str) -> bool {
        self.posting.contains(&format!("{key}|{id}"))
    }

    pub(super) fn forget(&mut self, key: &str) {
        let prefix = format!("{key}|");
        self.inputs.retain(|k, _| !k.starts_with(&prefix));
        self.posting.retain(|k| !k.starts_with(&prefix));
    }
}

/// Where a card's draft goes, as the card says it, and the place to jump to, if any.
pub struct CardTarget {
    pub label: String,
    pub jump: Option<(String, usize)>,
}

impl Workspace {
    /// The editor of a card, made once, holding the text as you left it (or as proposed).
    pub fn reply_card_input(
        &mut self,
        key: &str,
        id: &str,
        proposed: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TextareaState> {
        let k = format!("{key}|{id}");
        if let Some(i) = self.reply_cards.inputs.get(&k) {
            return i.clone();
        }
        let edited = self.rec(key).and_then(|r| r.reply_cards.get(id)).map(|c| c.body.clone()).unwrap_or_default();
        let text = if edited.is_empty() { proposed.to_string() } else { edited };
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 12).default_value(text));
        let (pr, card, proposed) = (key.to_string(), id.to_string(), proposed.to_string());
        let sub = cx.subscribe_in(&input, window, move |this, input, ev: &InputEvent, _, cx| match ev {
            InputEvent::Change => {
                let text = input.read(cx).value().to_string();
                if let Some(r) = this.rec_mut(&pr) {
                    let c = r.reply_cards.entry(card.clone()).or_default();
                    c.body = if text == proposed { String::new() } else { text };
                    r.kept = true;
                }
            }
            InputEvent::Blur => this.save(&pr),
            _ => {}
        });
        self.subs.push(sub);
        self.reply_cards.inputs.insert(k, input.clone());
        input
    }

    /// What a card says about where its draft goes: who it answers and where, from the
    /// PR's conversation when it has loaded.
    pub fn reply_card_target(&self, key: &str, target: &Target) -> CardTarget {
        match target {
            Target::Reply(id) => {
                let Some(c) = self.conversation_comment(key, id) else {
                    return CardTarget { label: format!("Reply to comment {id}"), jump: None };
                };
                match &c.code {
                    Some(code) if code.start > 0 && !code.outdated => CardTarget {
                        label: format!("Reply to @{} on {}", c.author, code.place()),
                        jump: Some((code.path.clone(), code.start)),
                    },
                    Some(code) => {
                        CardTarget { label: format!("Reply to @{} on {}", c.author, code.place()), jump: None }
                    }
                    None => CardTarget { label: format!("Reply to @{} on the conversation", c.author), jump: None },
                }
            }
            Target::Lines(l) => {
                CardTarget { label: format!("New comment on {}", l.place()), jump: Some((l.path.clone(), l.start)) }
            }
            Target::File(path) => {
                CardTarget { label: format!("Comment on the file {path}"), jump: Some((path.clone(), 1)) }
            }
        }
    }

    /// The comment with GitHub id `id` in the PR's conversation, if it has loaded.
    fn conversation_comment(&self, key: &str, id: &str) -> Option<&source::PrComment> {
        let Some((_, Ok(conv))) = self.conversations.get(key) else { return None };
        conv.comments.iter().find(|c| c.id == id)
    }

    /// True when a card's draft is posted at once rather than going on your pending review:
    /// a reply to a comment on the conversation, which GitHub has no pending form of. (On
    /// your own PR every card posts at once.)
    pub fn card_posts_now(&self, key: &str, target: &Target) -> bool {
        let Target::Reply(id) = target else { return false };
        self.conversation_comment(key, id).is_some_and(|c| c.code.is_none())
    }

    /// Brings back a discarded card.
    pub fn restore_reply_card(&mut self, key: &str, id: &str, cx: &mut Context<Self>) {
        let Some(r) = self.rec_mut(key) else { return };
        if let Some(c) = r.reply_cards.get_mut(id) {
            c.state = CardState::Open;
        }
        self.save(key);
        cx.notify();
    }

    pub fn discard_reply_card(&mut self, key: &str, id: &str, cx: &mut Context<Self>) {
        let Some(r) = self.rec_mut(key) else { return };
        let c = r.reply_cards.entry(id.to_string()).or_default();
        c.state = CardState::Discarded;
        c.error.clear();
        r.kept = true;
        self.save(key);
        cx.notify();
    }

    /// Posts a card's text where its draft goes. See the module's note on where it lands.
    pub fn post_reply_card(&mut self, key: &str, id: &str, proposal: &Proposal, cx: &mut Context<Self>) {
        if self.reply_cards.posting(key, id) {
            return;
        }
        let k = format!("{key}|{id}");
        let body = match self.reply_cards.inputs.get(&k) {
            Some(i) => i.read(cx).value().trim().to_string(),
            None => proposal.body.clone(),
        };
        let res = if body.is_empty() {
            Err("Write something to post first.".to_string())
        } else {
            self.place_card(key, id, &proposal.target, body, cx)
        };
        if let Err(e) = res {
            self.card_failed(key, id, e);
        }
        cx.notify();
    }

    /// Puts the text on your pending review, or starts posting it right away.
    fn place_card(
        &mut self,
        key: &str,
        id: &str,
        target: &Target,
        body: String,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let rec = self.rec(key).ok_or("the PR is gone")?;
        if rec.info.source != SourceKind::Gh {
            return Err("This PR comes from a branch, not GitHub, so there is nowhere to post.".into());
        }
        let own = Self::is_mine(rec);
        match target {
            Target::Reply(cid) => {
                let Some((_, Ok(conv))) = self.conversations.get(key) else {
                    return Err("The PR's comments haven't loaded yet. Try again in a moment.".into());
                };
                let threads = conv.threads();
                let t = threads.iter().find(|t| t.comments().any(|c| &c.id == cid));
                let t = t.ok_or_else(|| format!("Comment {cid} isn't in the PR's conversation."))?;
                let answers = t.comments().find(|c| &c.id == cid).cloned().expect("found above");
                match (&t.root.code, own) {
                    (Some(code), false) => {
                        let lines = if code.start == 0 {
                            LineRef::file(code.path.clone())
                        } else {
                            LineRef {
                                path: code.path.clone(),
                                start: code.start,
                                end: code.end,
                                modified: true,
                                code: String::new(),
                            }
                        };
                        let mut c = DraftComment::new(lines, body, rec.info.head_sha.clone(), None);
                        c.reply_to = Some(ReplyTo { comment: t.root.id.clone(), author: t.root.author.clone() });
                        self.card_to_draft(key, id, c, cx);
                        Ok(())
                    }
                    _ => {
                        self.post_card_now(key, id, Post::Reply(answers, body), cx);
                        Ok(())
                    }
                }
            }
            Target::Lines(_) | Target::File(_) => {
                let asked = match target {
                    Target::Lines(l) => l.clone(),
                    Target::File(path) => LineRef::file(path.clone()),
                    Target::Reply(_) => unreachable!(),
                };
                let files = self.diffs.get(key).filter(|d| d.sha == rec.info.head_sha).map(|d| d.files.as_slice());
                let c = actions::new_comment(rec, &asked, &body, None, files).map_err(|e| capitalized(&e))?;
                if own {
                    self.post_card_now(key, id, Post::New(c), cx);
                } else {
                    self.card_to_draft(key, id, c, cx);
                }
                Ok(())
            }
        }
    }

    /// Adds a card's comment to your draft review, which puts it on your pending review.
    fn card_to_draft(&mut self, key: &str, id: &str, c: DraftComment, cx: &mut Context<Self>) {
        let Some(r) = self.rec_mut(key) else { return };
        let card = r.reply_cards.entry(id.to_string()).or_default();
        card.state = CardState::Pending;
        card.draft = Some(c.id.clone());
        card.error.clear();
        r.draft.comments.push(c);
        r.kept = true;
        self.save(key);
        self.status = "Added to your pending review on GitHub; it goes out when you submit your review".into();
        self.sync_draft(key, true, cx);
    }

    /// Posts a card's text on GitHub right away: your own PR, or a comment on the
    /// conversation, which has no pending form.
    fn post_card_now(&mut self, key: &str, id: &str, post: Post, cx: &mut Context<Self>) {
        let Some(rec) = self.rec(key) else { return };
        let (info, commit) = (rec.info.clone(), rec.info.head_sha.clone());
        let k = format!("{key}|{id}");
        self.reply_cards.posting.insert(k.clone());
        let (key, id) = (key.to_string(), id.to_string());
        cx.spawn(async move |this, cx| {
            let res = process::job(None, move || match post {
                Post::Reply(answers, body) if answers.code.is_some() => {
                    source::reply_in_thread(&info, &answers, &body).map(Some)
                }
                Post::Reply(answers, body) => source::reply_in_conversation(&info, &answers, &body).map(Some),
                Post::New(c) => pending::post_now(&info, &commit, &c).map(|_| None),
            })
            .await;
            this.update(cx, |this, cx| {
                this.reply_cards.posting.remove(&k);
                match res {
                    Ok(posted) => {
                        if let Some(r) = this.rec_mut(&key) {
                            let card = r.reply_cards.entry(id.clone()).or_default();
                            card.state = CardState::Posted;
                            card.error.clear();
                            r.kept = true;
                        }
                        this.save(&key);
                        if let (Some(p), Some((_, Ok(c)))) = (posted, this.conversations.get_mut(&key)) {
                            c.comments.push(p);
                            c.comments.sort_by_key(|c| c.at);
                        }
                        this.ensure_conversation(&key, true, cx);
                        this.after_speaking(&key, None, cx);
                    }
                    Err(e) => {
                        log::warn!("posting a drafted reply on {key}: {e:#}");
                        this.card_failed(&key, &id, format!("{e:#}"));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn card_failed(&mut self, key: &str, id: &str, why: String) {
        let Some(r) = self.rec_mut(key) else { return };
        let card = r.reply_cards.entry(id.to_string()).or_default();
        card.error = why;
        r.kept = true;
        self.save(key);
    }
}

/// What goes out right away.
enum Post {
    /// A reply to this comment, in its thread (or quoting it on the conversation).
    Reply(source::PrComment, String),
    /// A new comment on lines or a file, as a review of its own.
    New(DraftComment),
}

fn capitalized(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect::<String>() + ".",
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Instant;

    use gpui_kit::component::diff::{DiffFile, DiffState};
    use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext};

    use crate::app::{LoadedDiff, Workspace};
    use crate::diff;
    use crate::model::*;
    use crate::reply_drafts::{Proposal, Target};
    use crate::source::{CodeRef, Conversation, PrComment};

    const PATCH: &str = "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -10,3 +10,4 @@\n fn a() {\n-    old();\n+    new();\n+    more();\n }\n";

    /// Cards posted on someone else's PR join the draft review (and so the pending review
    /// on GitHub): a reply in ann's thread, and a new comment on a line. A line the diff
    /// doesn't show stays on the card with why.
    #[gpui::test]
    fn posted_cards_join_your_pending_review(cx: &mut TestAppContext) {
        let home = std::env::temp_dir().join(format!("assist-composer-test-{}", std::process::id()));
        // SAFETY: every test that sets ASSIST_HOME sets it to this same folder.
        unsafe { std::env::set_var("ASSIST_HOME", &home) };
        cx.update(gpui_kit::init);
        let slot: Rc<RefCell<Option<Entity<Workspace>>>> = Rc::default();
        let s2 = slot.clone();
        let window = cx.add_window(move |window, cx| {
            let ws = cx.new(|cx| Workspace::new(window, cx));
            *s2.borrow_mut() = Some(ws.clone());
            gpui_kit::base::Root::new(ws, window, cx)
        });
        let ws = slot.borrow().clone().unwrap();
        let cx = &mut VisualTestContext::from_window(window.into(), cx);

        let key = crate::actions::tests::info(11).key();
        let code = CodeRef { path: "src/a.rs".into(), start: 11, end: 11, outdated: false, hunk: String::new() };
        let root = PrComment {
            id: "42".into(),
            author: "ann".into(),
            body: "Why?".into(),
            code: Some(code),
            ..Default::default()
        };
        let reply = PrComment {
            id: "43".into(),
            author: "bob".into(),
            body: "Same question.".into(),
            in_reply_to: Some("42".into()),
            code: root.code.clone(),
            ..Default::default()
        };
        let card = |target, body: &str| Proposal { target, body: body.into() };
        cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                ws.prs.insert(key.clone(), PrRecord::new(crate::actions::tests::info(11)));
                let state = cx.new(|cx| DiffState::new(DiffFile::parse(PATCH).unwrap(), cx));
                ws.diffs.insert(key.clone(), LoadedDiff { sha: "a".repeat(40), files: diff::parse(PATCH), state });
                let conv = Conversation { comments: vec![root.clone(), reply.clone()], ..Default::default() };
                ws.conversations.insert(key.clone(), (Instant::now(), Ok(conv)));

                let t = ws.reply_card_target(&key, &Target::Reply("43".into()));
                assert_eq!((t.label.as_str(), t.jump), ("Reply to @bob on src/a.rs:11", Some(("src/a.rs".into(), 11))));
                // Answering bob's reply goes in the thread ann started.
                ws.post_reply_card(&key, "1-0", &card(Target::Reply("43".into()), "Fixed it."), cx);
                let line = LineRef { path: "a.rs".into(), start: 12, end: 12, modified: true, code: String::new() };
                ws.post_reply_card(&key, "1-1", &card(Target::Lines(line), "Nit."), cx);
                let off = LineRef { path: "src/a.rs".into(), start: 30, end: 30, modified: true, code: String::new() };
                ws.post_reply_card(&key, "1-2", &card(Target::Lines(off), "Here?"), cx);
                ws.post_reply_card(&key, "1-3", &card(Target::Reply("999".into()), "Who?"), cx);
                ws.discard_reply_card(&key, "1-4", cx);
            })
        });

        let rec = ws.read_with(cx, |ws, _| ws.rec(&key).unwrap().clone());
        let places: Vec<String> = rec.draft.comments.iter().map(DraftComment::place).collect();
        assert_eq!(places, ["Reply to ann on src/a.rs:11", "src/a.rs:12"]);
        assert_eq!(rec.draft.comments[0].reply_to.as_ref().unwrap().comment, "42");
        assert_eq!(rec.draft.comments[0].body, "Fixed it.");
        let cards = &rec.reply_cards;
        assert_eq!(cards["1-0"].state, CardState::Pending);
        assert_eq!(cards["1-0"].draft.as_ref(), Some(&rec.draft.comments[0].id));
        assert_eq!(cards["1-1"].state, CardState::Pending);
        assert_eq!(cards["1-2"].state, CardState::Open);
        assert!(cards["1-2"].error.contains("isn't in the diff"), "{}", cards["1-2"].error);
        assert!(cards["1-3"].error.contains("isn't in the PR's conversation"), "{}", cards["1-3"].error);
        assert_eq!(cards["1-4"].state, CardState::Discarded);

        // Kept with the PR, so a restart shows the cards as they were.
        let saved = serde_json::to_string(&rec).unwrap();
        let back: PrRecord = serde_json::from_str(&saved).unwrap();
        assert_eq!(&back.reply_cards, cards);

        // The chat draws an answer's drafts as cards, each with its editor.
        let answer = "For ann:\n```reply-draft\n{\"reply_to\": \"42\", \"body\": \"Fixed it.\"}\n```\nDone.";
        cx.update(|_, cx| {
            ws.update(cx, |ws, _| {
                ws.rec_mut(&key).unwrap().chat.push(ChatMsg::new(Role::Assistant, answer, None));
                ws.selected = Some(key.clone());
            })
        });
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        let editors = ws.read_with(cx, |ws, _| ws.reply_cards.inputs.len());
        assert_eq!(editors, 1);
    }
}
