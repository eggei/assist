//! The tokens assist's Claude runs used: since launch, and by day, kept in `usage.json` so
//! today's and the last week's totals survive a restart.
//!
//! Every `claude -p` run ends with a result that counts its tokens; `agent` adds each one
//! here, so runs of every kind count once, wherever their answer goes. Claude's own usage
//! pages can't tell assist's runs from the rest, so this is where to see assist's share.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};

use chrono::{Days, Local, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One run's tokens, or a running total.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
    /// Written to the prompt cache.
    pub cache_write: u64,
    /// Read back from the prompt cache.
    pub cache_read: u64,
}

impl std::ops::AddAssign for Tokens {
    fn add_assign(&mut self, t: Tokens) {
        self.input += t.input;
        self.output += t.output;
        self.cache_write += t.cache_write;
        self.cache_read += t.cache_read;
    }
}

impl Tokens {
    pub fn total(&self) -> u64 {
        self.input + self.output + self.cache_write + self.cache_read
    }

    /// A run's tokens from its `result`: summed over `modelUsage`, which also counts the
    /// helper models and subagents a run used, else the main model's `usage`.
    pub fn from_result(model_usage: Option<&Value>, usage: Option<&Value>) -> Tokens {
        let n = |v: &Value, k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
        if let Some(models) = model_usage.and_then(Value::as_object).filter(|m| !m.is_empty()) {
            let mut t = Tokens::default();
            for m in models.values() {
                t += Tokens {
                    input: n(m, "inputTokens"),
                    output: n(m, "outputTokens"),
                    cache_write: n(m, "cacheCreationInputTokens"),
                    cache_read: n(m, "cacheReadInputTokens"),
                };
            }
            return t;
        }
        let Some(u) = usage else { return Tokens::default() };
        Tokens {
            input: n(u, "input_tokens"),
            output: n(u, "output_tokens"),
            cache_write: n(u, "cache_creation_input_tokens"),
            cache_read: n(u, "cache_read_input_tokens"),
        }
    }
}

/// How many days of totals `usage.json` keeps.
const KEEP_DAYS: u64 = 90;

/// Tokens by local calendar day.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Ledger {
    #[serde(default)]
    days: BTreeMap<NaiveDate, Tokens>,
}

impl Ledger {
    fn add(&mut self, day: NaiveDate, t: Tokens) {
        *self.days.entry(day).or_default() += t;
        if let Some(oldest) = day.checked_sub_days(Days::new(KEEP_DAYS - 1)) {
            self.days.retain(|d, _| *d >= oldest);
        }
    }

    /// The `n` days ending with `day`, `day` included.
    fn last_days(&self, day: NaiveDate, n: u64) -> Tokens {
        let first = day.checked_sub_days(Days::new(n.saturating_sub(1))).unwrap_or(NaiveDate::MIN);
        let mut t = Tokens::default();
        for v in self.days.range(first..=day).map(|(_, v)| v) {
            t += *v;
        }
        t
    }
}

struct State {
    launch: Tokens,
    ledger: Ledger,
}

static STATE: LazyLock<Mutex<State>> =
    LazyLock::new(|| Mutex::new(State { launch: Tokens::default(), ledger: load() }));

fn path() -> PathBuf {
    crate::config::home().join("usage.json")
}

fn load() -> Ledger {
    // Tests count tokens too, and mustn't touch the real file.
    if cfg!(test) {
        return Ledger::default();
    }
    match std::fs::read_to_string(path()) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
            log::warn!("starting a new token count: {} didn't parse: {e}", path().display());
            Ledger::default()
        }),
        Err(_) => Ledger::default(),
    }
}

fn save(ledger: &Ledger) {
    if cfg!(test) {
        return;
    }
    let write = || -> anyhow::Result<()> {
        let path = path();
        std::fs::create_dir_all(crate::config::home())?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(ledger)?)?;
        std::fs::rename(tmp, path)?;
        Ok(())
    };
    if let Err(e) = write() {
        log::warn!("couldn't save the token count: {e:#}");
    }
}

/// Counts a finished run, today.
pub fn add(t: Tokens) {
    let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
    s.launch += t;
    s.ledger.add(Local::now().date_naive(), t);
    save(&s.ledger);
}

/// The totals the status bar shows.
pub struct Summary {
    pub launch: Tokens,
    pub today: Tokens,
    /// Today and the six days before it.
    pub week: Tokens,
}

pub fn summary() -> Summary {
    let s = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let today = Local::now().date_naive();
    Summary { launch: s.launch, today: s.ledger.last_days(today, 1), week: s.ledger.last_days(today, 7) }
}

/// A token count, short: 950, 12.3K, 4.56M, 1.20B.
pub fn short(n: u64) -> String {
    let f = n as f64;
    match n {
        0..1_000 => n.to_string(),
        1_000..999_950 => trim(format!("{:.1}", f / 1e3)) + "K",
        999_950..999_995_000 => trim(format!("{:.2}", f / 1e6)) + "M",
        _ => trim(format!("{:.2}", f / 1e9)) + "B",
    }
}

/// Drops a trailing ".0" or ".00", so 12.0K reads 12K.
fn trim(s: String) -> String {
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

/// A token count with thousands separators: 1,234,567.
pub fn grouped(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sums_every_model() {
        let models = json!({
            "claude-opus-5-5": {"inputTokens": 10, "outputTokens": 20, "cacheCreationInputTokens": 30, "cacheReadInputTokens": 40},
            "claude-haiku-5-5": {"inputTokens": 1, "outputTokens": 2, "cacheCreationInputTokens": 3, "cacheReadInputTokens": 4},
        });
        let t = Tokens::from_result(Some(&models), Some(&json!({"input_tokens": 999})));
        assert_eq!(t, Tokens { input: 11, output: 22, cache_write: 33, cache_read: 44 });
        assert_eq!(t.total(), 110);
    }

    #[test]
    fn falls_back_to_usage() {
        let usage = json!({"input_tokens": 2, "output_tokens": 41, "cache_creation_input_tokens": 2951, "cache_read_input_tokens": 3224});
        let t = Tokens::from_result(Some(&json!({})), Some(&usage));
        assert_eq!(t, Tokens { input: 2, output: 41, cache_write: 2951, cache_read: 3224 });
        assert_eq!(Tokens::from_result(None, None), Tokens::default());
    }

    #[test]
    fn ledger_sums_days_and_forgets_old_ones() {
        let d = |s: &str| s.parse::<NaiveDate>().unwrap();
        let t = |n| Tokens { input: n, ..Tokens::default() };
        let mut l = Ledger::default();
        l.add(d("2026-12-01"), t(1));
        l.add(d("2026-12-02"), t(10));
        l.add(d("2026-12-08"), t(100));
        l.add(d("2026-12-08"), t(1000));
        assert_eq!(l.last_days(d("2026-12-08"), 1).total(), 1100);
        // The week ending on the 8th starts on the 2nd.
        assert_eq!(l.last_days(d("2026-12-08"), 7).total(), 1110);
        let back: Ledger = serde_json::from_str(&serde_json::to_string(&l).unwrap()).unwrap();
        assert_eq!(back.last_days(d("2026-12-08"), 8).total(), 1111);
        l.add(d("2027-03-02"), t(5));
        assert_eq!(l.days.keys().next(), Some(&d("2026-12-08")), "days older than 90 are dropped");
    }

    #[test]
    fn formats() {
        let shorts: Vec<String> =
            [0, 950, 1_000, 12_345, 999_949, 999_950, 4_560_000, 12_000_000, 1_200_000_000].map(short).into();
        assert_eq!(shorts, ["0", "950", "1K", "12.3K", "999.9K", "1M", "4.56M", "12M", "1.2B"]);
        assert_eq!(grouped(1_234_567), "1,234,567");
        assert_eq!(grouped(999), "999");
    }
}
