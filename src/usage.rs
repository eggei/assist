//! The tokens assist's Claude runs used since launch, for the status bar.
//!
//! Every `claude -p` run ends with a result that counts its tokens; `agent` adds each one
//! here, so runs of every kind count once, wherever their answer goes.

use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

/// One run's tokens, or a running total.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
    /// Written to the prompt cache.
    pub cache_write: u64,
    /// Read back from the prompt cache.
    pub cache_read: u64,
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
            return models.values().fold(Tokens::default(), |t, m| Tokens {
                input: t.input + n(m, "inputTokens"),
                output: t.output + n(m, "outputTokens"),
                cache_write: t.cache_write + n(m, "cacheCreationInputTokens"),
                cache_read: t.cache_read + n(m, "cacheReadInputTokens"),
            });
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

static INPUT: AtomicU64 = AtomicU64::new(0);
static OUTPUT: AtomicU64 = AtomicU64::new(0);
static CACHE_WRITE: AtomicU64 = AtomicU64::new(0);
static CACHE_READ: AtomicU64 = AtomicU64::new(0);

/// Counts a finished run.
pub fn add(t: Tokens) {
    INPUT.fetch_add(t.input, Ordering::Relaxed);
    OUTPUT.fetch_add(t.output, Ordering::Relaxed);
    CACHE_WRITE.fetch_add(t.cache_write, Ordering::Relaxed);
    CACHE_READ.fetch_add(t.cache_read, Ordering::Relaxed);
}

/// Everything counted since launch.
pub fn since_launch() -> Tokens {
    Tokens {
        input: INPUT.load(Ordering::Relaxed),
        output: OUTPUT.load(Ordering::Relaxed),
        cache_write: CACHE_WRITE.load(Ordering::Relaxed),
        cache_read: CACHE_READ.load(Ordering::Relaxed),
    }
}

/// A token count, short: 950, 12.3K, 4.56M, 1.20B.
pub fn short(n: u64) -> String {
    let f = n as f64;
    match n {
        0..1_000 => n.to_string(),
        1_000..1_000_000 => trim(format!("{:.1}", f / 1e3)) + "K",
        1_000_000..1_000_000_000 => trim(format!("{:.2}", f / 1e6)) + "M",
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
    fn formats() {
        let shorts: Vec<String> =
            [0, 950, 1_000, 12_345, 999_949, 4_560_000, 12_000_000, 1_200_000_000].map(short).into();
        assert_eq!(shorts, ["0", "950", "1K", "12.3K", "999.9K", "4.56M", "12M", "1.2B"]);
        assert_eq!(grouped(1_234_567), "1,234,567");
        assert_eq!(grouped(999), "999");
    }
}
