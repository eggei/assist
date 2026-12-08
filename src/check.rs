//! `assist --check <pr-key-or-number> [assist-model]`: runs the review pipeline once without the UI.
//! Handy to check the agent plumbing end to end. Does not change the stored record.

use anyhow::{Context as _, Result, anyhow};

use crate::config::Config;
use crate::{agent, source, store};

pub fn run(args: &[String]) -> Result<()> {
    let want = args.first().ok_or_else(|| anyhow!("usage: assist --check <pr-key-or-number> [assist-model]"))?;
    let mut cfg = Config::load()?;
    cfg.guidance = crate::feedback::Store::load().all_current();
    if let Some(m) = args.get(1) {
        cfg.assist_model = m.clone();
    }
    let mut rec = store::load_all()
        .into_iter()
        .find(|r| &r.info.key() == want || r.info.number.map(|n| n.to_string()).as_ref() == Some(want))
        .context("PR not found; open the app once so it lists PRs")?;
    println!("PR {} {}", rec.info.label(), rec.info.title);

    let diff = source::diff(&rec.info, true)?;
    let wt = source::worktree(&rec.info, &rec.info.head_sha)?;
    println!("diff {} bytes, worktree {}", diff.len(), wt.display());
    let path = store::diff_cache(&rec.info.key(), &rec.info.head_sha);
    let comments = agent::format_author_comments(&source::author_comments(&rec.info));
    println!("author comments:\n{comments}");
    let review = agent::review(&cfg, &rec.info, &diff, &path, &comments, &wt, &uuid::Uuid::new_v4().to_string())?;
    println!("\n== review (${:.3}) ==\ntitle: {}\noverall: {}\nitems:", review.cost_usd, review.title, review.overall);
    let files = crate::diff::parse(&diff);
    for it in &review.walkthrough {
        let at = crate::diff::anchor(&files, &it.file, it.line_start, it.line_end);
        let warn = if it.kind.is_finding() && !at.in_diff() { "  <- not commentable" } else { "" };
        println!(
            "  {} [{}] {}:{}-{} {} ({}){warn}",
            it.id,
            it.kind.label(),
            it.file,
            it.line_start,
            it.line_end,
            it.title,
            at.label()
        );
    }
    println!("summary: {} words", review.agent_summary.split_whitespace().count());
    for n in &review.author_notes {
        println!("author note: {n}");
    }
    let assist_sid = review.assist_session_id.clone();
    rec.review = Some(review);

    let sid = uuid::Uuid::new_v4().to_string();
    // How many times the answer so far changed while it was written.
    let mut streamed = 0;
    let a = agent::ask_session(
        &cfg,
        &rec,
        &sid,
        false,
        &wt,
        "What is the riskiest part of this PR? Also resolve W1, I've checked it.",
        &mut |_| streamed += 1,
    )?;
    println!(
        "\n== session turn 1 (${:.3}, streamed in {streamed} steps) ==\n{}\nescalate: {:?}\nactions: {:?}",
        a.cost,
        a.answer,
        a.escalate,
        a.actions.iter().map(|x| x.describe()).collect::<Vec<_>>()
    );

    let a = agent::ask_session(
        &cfg,
        &rec,
        &sid,
        true,
        &wt,
        "Escalate this one to Review Assist, do not answer it yourself: which callers of the changed code did the review check?",
        &mut |_| {},
    )?;
    println!("\n== session turn 2 (${:.3}) ==\n{}\nescalate: {:?}", a.cost, a.answer, a.escalate);
    if !a.escalate.is_empty() {
        let res = agent::ask_assist(&cfg, &assist_sid, &wt, &a.escalate, &mut |_| {})?;
        println!("\n== Review Assist answer (${:.3}) ==\n{}", res.cost, res.text);
    }
    println!("\nResume the session: cd {} && claude --resume {sid}", wt.display());
    Ok(())
}
