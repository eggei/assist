//! PR numbers in Claude's answers (found by `crate::pr_refs`): what hovering one shows, and
//! where a click goes. A PR assist lists answers from its own data. Any other is looked up
//! with gh once, when first hovered, and kept in memory until assist quits.

use std::collections::HashMap;

use anyhow::Result;
use futures::future::LocalBoxFuture;
use gpui_kit::*;
use serde::Deserialize;

use super::Workspace;
use crate::pr_refs::PrRef;
use crate::{process, source};

/// What hovering a PR reference shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrSummary {
    pub title: String,
    pub author: String,
    /// "Open", "Draft", "Merged" or "Closed".
    pub state: String,
    /// Its place in its stack, e.g. "5th of 11", for a PR assist lists in a stack.
    pub place: Option<String>,
    /// Where its review stands, e.g. "Reviewed, no findings", for a PR assist lists.
    pub review: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lookup {
    Loading,
    Found(PrSummary),
    Failed,
}

/// Titles of PRs assist doesn't list, as gh gave them.
pub struct PrTitles {
    pub known: HashMap<PrRef, Lookup>,
    /// Looks a PR up; gh, except in tests.
    fetch: Fetch,
}

/// Looks a PR up: gh on a job thread, except in tests.
type Fetch = fn(PrRef) -> LocalBoxFuture<'static, Result<PrSummary>>;

impl PrTitles {
    /// Starts looking `pr` up, unless it is known or on its way.
    pub fn want(&mut self, pr: &PrRef, cx: &mut Context<Self>) {
        if self.known.contains_key(pr) {
            return;
        }
        self.known.insert(pr.clone(), Lookup::Loading);
        let (pr, fetch) = (pr.clone(), self.fetch);
        cx.spawn(async move |this, cx| {
            let lookup = match fetch(pr.clone()).await {
                Ok(s) => Lookup::Found(s),
                Err(e) => {
                    log::warn!("looking up {}#{}: {e:#}", pr.repo, pr.number);
                    Lookup::Failed
                }
            };
            this.update(cx, |this, cx| {
                this.known.insert(pr, lookup);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

/// The window's PR references: the workspace, for the PRs it lists and to open them, and
/// the titles looked up. Link handlers in Markdown views reach it as a global.
pub struct PrRefs {
    pub ws: WeakEntity<Workspace>,
    pub titles: Entity<PrTitles>,
}

impl Global for PrRefs {}

impl PrRefs {
    pub fn install(cx: &mut Context<Workspace>) {
        let fetch: Fetch = if cfg!(test) {
            |_| Box::pin(async { anyhow::bail!("no gh in tests") })
        } else {
            |pr| Box::pin(process::job(None, move || gh_summary(&pr)))
        };
        let titles = cx.new(|_| PrTitles { known: HashMap::new(), fetch });
        cx.set_global(PrRefs { ws: cx.weak_entity(), titles });
    }

    /// What to show for `pr`: from the PRs assist lists, else as looked up. Starts the
    /// lookup when `look_up` is set and it hasn't started.
    pub fn lookup(pr: &PrRef, look_up: bool, cx: &mut App) -> Lookup {
        let Some(refs) = cx.try_global::<PrRefs>() else { return Lookup::Failed };
        let (ws, titles) = (refs.ws.clone(), refs.titles.clone());
        if let Some(s) = ws.upgrade().and_then(|ws| ws.read(cx).known_pr(pr)) {
            return Lookup::Found(s);
        }
        if look_up {
            titles.update(cx, |t, cx| t.want(pr, cx));
        }
        titles.read(cx).known.get(pr).cloned().unwrap_or(Lookup::Loading)
    }

    /// Opens the PR at `url` in assist when it lists it, otherwise in the browser.
    pub fn open(url: &str, cx: &mut App) {
        let ws = cx.try_global::<PrRefs>().map(|r| r.ws.clone());
        if let (Some(pr), Some(ws)) = (PrRef::from_url(url), ws.and_then(|w| w.upgrade()))
            && ws.update(cx, |ws, cx| ws.open_pr_ref(&pr, cx))
        {
            return;
        }
        cx.open_url(url);
    }
}

impl Workspace {
    /// The listed PR `pr` points to, if any.
    fn pr_key(&self, pr: &PrRef) -> Option<String> {
        self.prs
            .iter()
            .find(|(_, r)| r.info.number == Some(pr.number) && r.info.repo_name == pr.repo)
            .map(|(k, _)| k.clone())
    }

    /// What hovering `pr` shows, when assist lists it.
    pub fn known_pr(&self, pr: &PrRef) -> Option<PrSummary> {
        let r = self.rec(&self.pr_key(pr)?)?;
        let state = if r.closed {
            "Closed"
        } else if r.info.is_draft {
            "Draft"
        } else {
            "Open"
        };
        let place = r
            .info
            .stack
            .as_ref()
            .filter(|s| s.position > 0 && s.size > 1)
            .map(|s| format!("{} of {}", crate::model::ordinal(s.position), s.size));
        Some(PrSummary {
            title: r.info.title.clone(),
            author: r.info.author.clone(),
            state: state.into(),
            place,
            review: Some(r.review_state()),
        })
    }

    /// Opens `pr` when assist lists it. False if it doesn't.
    pub fn open_pr_ref(&mut self, pr: &PrRef, cx: &mut Context<Self>) -> bool {
        let Some(key) = self.pr_key(pr) else { return false };
        // A PR of another project than the one shown: show every project, so it's in the list.
        let repo = self.rec(&key).map(|r| r.info.repo_path.clone());
        if self.cfg.active_repo.is_some() && self.cfg.active_repo != repo {
            self.set_active_repo(None, cx);
        }
        self.select(key, cx);
        true
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GhView {
    title: String,
    state: String,
    #[serde(default)]
    is_draft: bool,
    author: Option<GhAuthor>,
}

#[derive(Deserialize)]
struct GhAuthor {
    login: String,
}

fn gh_summary(pr: &PrRef) -> Result<PrSummary> {
    let number = pr.number.to_string();
    let dir = dirs::home_dir().unwrap_or_else(std::env::temp_dir);
    let out =
        source::run("gh", &["pr", "view", &number, "--repo", &pr.repo, "--json", "title,state,author,isDraft"], &dir)?;
    Ok(summary_of(serde_json::from_str(&out)?))
}

fn summary_of(v: GhView) -> PrSummary {
    let state = match v.state.as_str() {
        "MERGED" => "Merged",
        "CLOSED" => "Closed",
        _ if v.is_draft => "Draft",
        _ => "Open",
    };
    PrSummary {
        title: v.title,
        author: v.author.map(|a| a.login).unwrap_or_default(),
        state: state.into(),
        place: None,
        review: None,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use anyhow::Result;
    use futures::future::LocalBoxFuture;
    use gpui_kit::{AppContext as _, TestAppContext};

    use super::{GhView, Lookup, PrSummary, PrTitles, summary_of};
    use crate::pr_refs::PrRef;

    static LOOKUPS: AtomicUsize = AtomicUsize::new(0);

    /// Answers when the test runs its tasks, counting the lookups.
    fn counted(pr: PrRef) -> LocalBoxFuture<'static, Result<PrSummary>> {
        LOOKUPS.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            Ok(PrSummary {
                title: format!("PR {}", pr.number),
                author: "ann".into(),
                state: "Open".into(),
                place: None,
                review: None,
            })
        })
    }

    /// Hovering again, while the lookup runs or after, doesn't ask gh again.
    #[gpui::test]
    fn looks_each_pr_up_once(cx: &mut TestAppContext) {
        let titles = cx.new(|_| PrTitles { known: HashMap::new(), fetch: counted });
        let pr = PrRef { repo: "o/r".into(), number: 5 };
        let now = |cx: &mut TestAppContext| titles.read_with(cx, |t, _| t.known.get(&pr).cloned());
        titles.update(cx, |t, cx| {
            t.want(&pr, cx);
            t.want(&pr, cx);
        });
        assert_eq!(now(cx), Some(Lookup::Loading));
        cx.run_until_parked();
        let found =
            PrSummary { title: "PR 5".into(), author: "ann".into(), state: "Open".into(), place: None, review: None };
        assert_eq!(now(cx), Some(Lookup::Found(found)));
        titles.update(cx, |t, cx| t.want(&pr, cx));
        assert_eq!(LOOKUPS.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn reads_what_gh_says() {
        let v: GhView = serde_json::from_str(
            r#"{"author":{"id":"x","is_bot":false,"login":"ann","name":"Ann"},"isDraft":false,"state":"MERGED","title":"Fix it"}"#,
        )
        .unwrap();
        assert_eq!(
            summary_of(v),
            PrSummary {
                title: "Fix it".into(),
                author: "ann".into(),
                state: "Merged".into(),
                place: None,
                review: None
            }
        );
        let v: GhView = serde_json::from_str(r#"{"author":null,"isDraft":true,"state":"OPEN","title":"t"}"#).unwrap();
        assert_eq!(summary_of(v).state, "Draft");
    }
}
