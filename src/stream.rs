//! Reads `claude -p --output-format stream-json --verbose --include-partial-messages` as it
//! runs, so an answer shows while it's written.
//!
//! The output is one JSON event per line. Text arrives as `text_delta`s. With
//! `--json-schema`, the answer is the input of a `StructuredOutput` tool call, which arrives
//! as pieces of JSON (`input_json_delta`): [`FieldReader`] decodes one string field of it
//! from those pieces. The last line is the `result`, the same object `--output-format json`
//! prints.

use serde_json::Value;

/// Follows one run's events: the answer so far, and the result at the end.
pub struct Reader {
    /// The structured output's field to show; None shows the assistant's text.
    field: Option<&'static str>,
    /// The content block being shown, in the current message.
    block: Option<u64>,
    fields: FieldReader,
    text: String,
    result: Option<Value>,
}

impl Reader {
    pub fn new(field: Option<&'static str>) -> Self {
        Reader {
            field,
            block: None,
            fields: FieldReader::new(field.unwrap_or_default()),
            text: String::new(),
            result: None,
        }
    }

    /// Takes one line of output. Returns the answer so far when it changed.
    pub fn line(&mut self, line: &str) -> Option<&str> {
        let v: Value = serde_json::from_str(line).ok()?;
        match v.get("type").and_then(Value::as_str) {
            Some("result") => {
                self.result = Some(v);
                None
            }
            // Events of a subagent carry the tool call that started it.
            Some("stream_event") if v.get("parent_tool_use_id").is_none_or(Value::is_null) => {
                let before = self.text.len();
                let changed = self.event(v.get("event")?);
                (changed || self.text.len() != before).then_some(self.text.as_str())
            }
            _ => None,
        }
    }

    /// Returns true when the answer changed.
    fn event(&mut self, ev: &Value) -> bool {
        let index = ev.get("index").and_then(Value::as_u64);
        match ev.get("type").and_then(Value::as_str) {
            // Block indexes count from 0 again in each message.
            Some("message_start") => self.block = None,
            Some("content_block_start") => {
                let block = ev.get("content_block");
                let kind = block.and_then(|b| b.get("type")).and_then(Value::as_str);
                let name = block.and_then(|b| b.get("name")).and_then(Value::as_str);
                let shown = match self.field {
                    Some(field) if kind == Some("tool_use") && name == Some("StructuredOutput") => {
                        // A new try (after one the schema rejected) starts over.
                        self.fields = FieldReader::new(field);
                        true
                    }
                    None => kind == Some("text"),
                    _ => false,
                };
                if shown {
                    self.block = index;
                    let had = !self.text.is_empty();
                    self.text.clear();
                    return had;
                }
            }
            Some("content_block_delta") if index.is_some() && index == self.block => {
                let delta = ev.get("delta");
                let kind = delta.and_then(|d| d.get("type")).and_then(Value::as_str);
                let piece = |k: &str| delta.and_then(|d| d.get(k)).and_then(Value::as_str).unwrap_or_default();
                match (self.field, kind) {
                    (Some(_), Some("input_json_delta")) => {
                        if self.fields.push(piece("partial_json")) {
                            self.text.clone_from(&self.fields.value);
                            return true;
                        }
                    }
                    (None, Some("text_delta")) => {
                        self.text.push_str(piece("text"));
                        return !piece("text").is_empty();
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        false
    }

    /// The run's `result` event, if it got that far.
    pub fn result(self) -> Option<Value> {
        self.result
    }
}

/// Decodes one top-level string field of a JSON object that arrives in pieces, as far as
/// it has come. Pieces may end anywhere, even inside an escape.
pub struct FieldReader {
    field: &'static str,
    /// How deep in objects and arrays: 1 is the top-level object.
    depth: u32,
    at: At,
    /// The top-level key last read.
    key: String,
    /// After the colon of a top-level key, until the comma.
    in_value: bool,
    escape: Escape,
    /// A `\uXXXX` high surrogate waiting for its low half.
    high: Option<u32>,
    /// The field's text so far.
    pub value: String,
    done: bool,
}

#[derive(PartialEq)]
enum At {
    Between,
    Key,
    Field,
    /// Any other string, read only to find where it ends.
    OtherString,
}

enum Escape {
    No,
    Backslash,
    Unicode(String),
}

impl FieldReader {
    pub fn new(field: &'static str) -> Self {
        FieldReader {
            field,
            depth: 0,
            at: At::Between,
            key: String::new(),
            in_value: false,
            escape: Escape::No,
            high: None,
            value: String::new(),
            done: false,
        }
    }

    /// Takes the next piece. Returns true when the field's text grew.
    pub fn push(&mut self, piece: &str) -> bool {
        let before = self.value.len();
        for c in piece.chars() {
            if self.at == At::Between {
                self.between(c);
            } else {
                self.in_string(c);
            }
        }
        self.value.len() != before
    }

    fn between(&mut self, c: char) {
        match c {
            '{' | '[' => self.depth += 1,
            '}' | ']' => self.depth = self.depth.saturating_sub(1),
            ':' if self.depth == 1 => self.in_value = true,
            ',' if self.depth == 1 => self.in_value = false,
            '"' if self.depth == 1 && !self.in_value => {
                self.key.clear();
                self.at = At::Key;
            }
            '"' if self.depth == 1 && self.key == self.field && !self.done => self.at = At::Field,
            '"' => self.at = At::OtherString,
            _ => {}
        }
    }

    fn in_string(&mut self, c: char) {
        match std::mem::replace(&mut self.escape, Escape::No) {
            Escape::No => match c {
                '\\' => self.escape = Escape::Backslash,
                '"' => {
                    self.lone_high();
                    if self.at == At::Field {
                        self.done = true;
                    }
                    self.at = At::Between;
                }
                c => self.emit(c),
            },
            Escape::Backslash => match c {
                'u' => self.escape = Escape::Unicode(String::new()),
                'n' => self.emit('\n'),
                't' => self.emit('\t'),
                'r' => self.emit('\r'),
                'b' => self.emit('\u{8}'),
                'f' => self.emit('\u{c}'),
                // `\"`, `\\`, `\/`, and anything invalid as itself.
                c => self.emit(c),
            },
            Escape::Unicode(mut hex) => {
                hex.push(c);
                if hex.len() < 4 {
                    self.escape = Escape::Unicode(hex);
                    return;
                }
                let Ok(code) = u32::from_str_radix(&hex, 16) else {
                    self.emit(char::REPLACEMENT_CHARACTER);
                    return;
                };
                match (self.high.take(), code) {
                    (high, 0xD800..=0xDBFF) => {
                        if high.is_some() {
                            self.push_char(char::REPLACEMENT_CHARACTER);
                        }
                        self.high = Some(code);
                    }
                    (Some(high), 0xDC00..=0xDFFF) => {
                        let c = char::from_u32(0x10000 + ((high - 0xD800) << 10) + (code - 0xDC00));
                        self.push_char(c.unwrap_or(char::REPLACEMENT_CHARACTER));
                    }
                    (None, code) => self.push_char(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER)),
                    (Some(_), code) => {
                        self.push_char(char::REPLACEMENT_CHARACTER);
                        self.push_char(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER));
                    }
                }
            }
        }
    }

    /// A character of the string, after any `\u` high surrogate left without its pair.
    fn emit(&mut self, c: char) {
        self.lone_high();
        self.push_char(c);
    }

    fn lone_high(&mut self) {
        if self.high.take().is_some() {
            self.push_char(char::REPLACEMENT_CHARACTER);
        }
    }

    fn push_char(&mut self, c: char) {
        match self.at {
            At::Key => self.key.push(c),
            At::Field => self.value.push(c),
            At::Between | At::OtherString => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A real run with the session's answer schema, on Haiku: thinking, then the answer as
    /// a `StructuredOutput` call in eleven pieces, then the result.
    const STRUCTURED: &str = include_str!("fixtures/stream-structured.jsonl");
    /// A real run without a schema: the answer as text.
    const TEXT: &str = include_str!("fixtures/stream-text.jsonl");

    fn read(fixture: &str, field: Option<&'static str>) -> (Vec<String>, Option<Value>) {
        let mut r = Reader::new(field);
        let shown = fixture.lines().filter_map(|l| r.line(l).map(str::to_string)).collect();
        (shown, r.result())
    }

    #[test]
    fn streams_the_answer_field_of_a_structured_run() {
        let (shown, result) = read(STRUCTURED, Some("answer"));
        let result = result.expect("a result");
        let last = result.pointer("/structured_output/answer").and_then(Value::as_str).unwrap();
        assert_eq!(shown.last().map(String::as_str), Some(last));
        assert!(last.contains("\"hello\"") && last.contains('\n') && last.contains('\\') && last.contains('🎉'));
        // It grew piece by piece, and each step extends the one before.
        assert!(shown.len() >= 5, "{shown:?}");
        assert!(shown.windows(2).all(|w| w[1].starts_with(&w[0]) && w[1].len() > w[0].len()), "{shown:?}");
        // Nothing past the answer field shows.
        assert_eq!(shown.first().map(String::as_str), Some("The barista at the café said \""));
    }

    #[test]
    fn streams_the_text_of_a_run_without_a_schema() {
        let (shown, result) = read(TEXT, None);
        let last = result.unwrap()["result"].as_str().unwrap().to_string();
        assert_eq!(shown.last(), Some(&last));
        assert!(shown.len() > 5);
    }

    #[test]
    fn a_structured_run_shows_no_text_and_a_text_run_no_tool_input() {
        let (shown, _) = read(TEXT, Some("answer"));
        assert!(shown.is_empty());
        let (shown, _) = read(STRUCTURED, None);
        assert!(shown.is_empty());
    }

    /// Every way to cut the fixture's JSON into two pieces gives the same answer.
    #[test]
    fn pieces_may_end_anywhere() {
        let json = r#"{"actions": [{"body": "x\"answer\": \"no\"", "kind": "comment"}], "answer": "a \"q\" \\ \/ \n\t café 🎉 ✓ done", "escalate": ""}"#;
        let want = "a \"q\" \\ / \n\t café 🎉 ✓ done";
        for cut in (0..=json.len()).filter(|&i| json.is_char_boundary(i)) {
            let mut f = FieldReader::new("answer");
            f.push(&json[..cut]);
            assert!(want.starts_with(&f.value), "cut at {cut}: {:?}", f.value);
            f.push(&json[cut..]);
            assert_eq!(f.value, want, "cut at {cut}");
        }
        let mut f = FieldReader::new("answer");
        for c in json.chars() {
            f.push(&c.to_string());
        }
        assert_eq!(f.value, want);
    }

    #[test]
    fn odd_escapes_become_replacement_characters() {
        let mut f = FieldReader::new("answer");
        f.push(r#"{"answer": "\ud83c x \udf89 \u00zz \ud83c🎉 \ud83c"}"#);
        assert_eq!(f.value, "\u{FFFD} x \u{FFFD} \u{FFFD} \u{FFFD}🎉 \u{FFFD}");
    }

    #[test]
    fn only_the_top_level_field_counts() {
        let mut f = FieldReader::new("answer");
        f.push(r#"{"nested": {"answer": "inner"}, "list": ["answer", "x"], "answer": "outer", "answer": "again"}"#);
        assert_eq!(f.value, "outer");
    }

    #[test]
    fn a_retried_structured_output_starts_over() {
        let ev =
            |e: Value| json_line(serde_json::json!({"type": "stream_event", "parent_tool_use_id": null, "event": e}));
        let start = ev(
            serde_json::json!({"type": "content_block_start", "index": 0, "content_block": {"type": "tool_use", "name": "StructuredOutput"}}),
        );
        let delta = |s: &str| {
            ev(
                serde_json::json!({"type": "content_block_delta", "index": 0, "delta": {"type": "input_json_delta", "partial_json": s}}),
            )
        };
        let sub = json_line(serde_json::json!({"type": "stream_event", "parent_tool_use_id": "toolu_1", "event":
            {"type": "content_block_delta", "index": 0, "delta": {"type": "input_json_delta", "partial_json": "zzz"}}}));
        let mut r = Reader::new(Some("answer"));
        assert_eq!(r.line(&start), None);
        assert_eq!(r.line(&delta(r#"{"answer": "first"#)), Some("first"));
        assert_eq!(r.line(&sub), None, "a subagent's events don't show");
        assert_eq!(r.line(&ev(serde_json::json!({"type": "message_start"}))), None);
        assert_eq!(r.line(&delta("ignored")), None, "a block of the last message");
        assert_eq!(r.line(&start), Some(""), "the next try clears what showed");
        assert_eq!(r.line(&delta(r#"{"answer": "second"}"#)), Some("second"));
        assert_eq!(r.line("not json"), None);
    }

    fn json_line(v: Value) -> String {
        v.to_string()
    }
}
