//! Streaming restore (003): incremental placeholder restore with a hold-back tail.
//!
//! The restorer holds only held tails (upstream text), never mapping values; the caller
//! owns the mapping and passes it on every call. A tail is at most 128 bytes; when it
//! would grow past that, the oldest bytes are sent unrestored.

use std::collections::BTreeMap;
use std::fmt;

use crate::mapping::Mapping;
use crate::placeholder;

/// The streamed text fields that are restored (003 FR-003).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum StreamField {
    /// `choices[].delta.content`, plain text.
    Content,
    /// `choices[].delta.reasoning_content`, plain text.
    ReasoningContent,
    /// `choices[].delta.refusal`, plain text.
    Refusal,
    /// `choices[].delta.tool_calls[].function.arguments`, JSON-escaped.
    Arguments,
}

/// One streamed text field: choice index, field and tool-call index (003 D6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct StreamKey {
    /// `choices[].index`.
    pub choice: usize,
    /// Which field is being restored.
    pub field: StreamField,
    /// `delta.tool_calls[].index`; ignored for the three plain-text fields.
    pub tool_call: usize,
}

/// The maximum held tail, in bytes, per key (003 D9).
const TAIL_CAP: usize = 128;

/// Incremental restorer for one stream (003 D1).
#[derive(Default)]
pub struct StreamRestorer {
    tails: BTreeMap<StreamKey, String>,
}

impl fmt::Debug for StreamRestorer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "StreamRestorer({} held tails)", self.tails.len())
    }
}

impl StreamRestorer {
    /// Creates an empty restorer.
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds one fragment and returns the text that is safe to send now.
    pub fn feed(&mut self, mapping: &Mapping, key: StreamKey, fragment: &str) -> String {
        let tail = self.tails.entry(key).or_default();
        tail.push_str(fragment);
        let labels = labels(mapping);
        let mut hold = hold_from(tail, &labels);
        if tail.len().saturating_sub(hold) > TAIL_CAP {
            hold = tail.len() - TAIL_CAP;
        }
        let ready: String = tail.drain(..hold).collect();
        restore_segment(mapping, &ready, key.field == StreamField::Arguments)
    }

    /// Sends the held tail of one key, restored.
    pub fn flush(&mut self, mapping: &Mapping, key: StreamKey) -> String {
        match self.tails.remove(&key) {
            Some(tail) => restore_segment(mapping, &tail, key.field == StreamField::Arguments),
            None => String::new(),
        }
    }

    /// Sends every held tail in (choice, field, tool call) order, restored.
    pub fn flush_all(&mut self, mapping: &Mapping) -> Vec<(StreamKey, String)> {
        let keys: Vec<StreamKey> = self.tails.keys().copied().collect();
        keys.into_iter()
            .filter_map(|key| {
                let text = self.flush(mapping, key);
                if text.is_empty() {
                    None
                } else {
                    Some((key, text))
                }
            })
            .collect()
    }
}

fn labels(mapping: &Mapping) -> Vec<&str> {
    mapping.labels().iter().map(String::as_str).collect()
}

/// Restores every complete placeholder in `text`; escapes values in arguments mode.
fn restore_segment(mapping: &Mapping, text: &str, arguments: bool) -> String {
    let labels = labels(mapping);
    let found = placeholder::scan(text, &labels);
    if found.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    for m in found {
        let Some(entry) = mapping.find(labels[m.label], m.number) else {
            continue;
        };
        out.push_str(&text[last..m.start]);
        if arguments {
            push_json_escaped(&mut out, &entry.value);
        } else {
            out.push_str(&entry.value);
        }
        last = m.end;
    }
    out.push_str(&text[last..]);
    out
}

/// Writes `value` as it would appear inside a JSON string (no surrounding quotes).
fn push_json_escaped(out: &mut String, value: &str) {
    match serde_json::to_string(value) {
        Ok(quoted) if quoted.len() >= 2 => out.push_str(&quoted[1..quoted.len() - 1]),
        _ => out.push_str(value),
    }
}

/// The earliest suffix of `tail` that could still be extended into a placeholder.
fn hold_from(tail: &str, labels: &[&str]) -> usize {
    if tail.is_empty() {
        return 0;
    }
    let bytes = tail.as_bytes();
    for (start, &byte) in bytes.iter().enumerate() {
        if !tail.is_char_boundary(start) {
            continue;
        }
        if !(byte == b'[' || byte.is_ascii_alphanumeric() || byte == b'_') {
            continue;
        }
        if byte != b'[' {
            if let Some(previous) = tail[..start].chars().next_back() {
                if previous.is_ascii_alphanumeric() || previous == '_' {
                    continue;
                }
            }
        }
        if incomplete_placeholder(&tail[start..], labels) {
            return start;
        }
    }
    tail.len()
}

fn incomplete_placeholder(suffix: &str, labels: &[&str]) -> bool {
    if suffix.starts_with('[') {
        bracketed_incomplete(suffix, labels)
    } else {
        core_incomplete(suffix, labels)
    }
}

/// Could `suffix` (starting at a word boundary) still become a `TYPE_n` placeholder?
fn core_incomplete(suffix: &str, labels: &[&str]) -> bool {
    let bytes = suffix.as_bytes();
    for label in labels {
        let label_bytes = label.as_bytes();
        let shared = bytes.len().min(label_bytes.len());
        if shared == 0 || !bytes[..shared].eq_ignore_ascii_case(&label_bytes[..shared]) {
            continue;
        }
        if bytes.len() <= label_bytes.len() {
            return true;
        }
        if bytes.get(label_bytes.len()) != Some(&b'_') {
            continue;
        }
        let mut at = label_bytes.len() + 1;
        if bytes
            .get(at)
            .is_some_and(|byte| (b'1'..=b'9').contains(byte))
        {
            at += 1;
            while bytes.get(at).is_some_and(u8::is_ascii_digit) {
                at += 1;
            }
        }
        if at == bytes.len() {
            return true;
        }
    }
    false
}

/// Could `suffix` (starting with `[`) still become a bracketed placeholder? A closed
/// bracket is decisive, so a complete bracketed placeholder is not held.
fn bracketed_incomplete(suffix: &str, labels: &[&str]) -> bool {
    let bytes = suffix.as_bytes();
    let mut at = 1;
    while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
        at += 1;
    }
    if at >= bytes.len() {
        return true;
    }
    for label in labels {
        let label_bytes = label.as_bytes();
        let rest = &bytes[at..];
        let shared = rest.len().min(label_bytes.len());
        if shared == 0 || !rest[..shared].eq_ignore_ascii_case(&label_bytes[..shared]) {
            continue;
        }
        if rest.len() <= label_bytes.len() {
            return true;
        }
        let mut cursor = at + label_bytes.len();
        if bytes.get(cursor) == Some(&b'_') {
            cursor += 1;
        } else if bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
            while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
                cursor += 1;
            }
        } else {
            continue;
        }
        if bytes
            .get(cursor)
            .is_some_and(|byte| (b'1'..=b'9').contains(byte))
        {
            cursor += 1;
            while bytes.get(cursor).is_some_and(u8::is_ascii_digit) {
                cursor += 1;
            }
        }
        while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
            cursor += 1;
        }
        if cursor >= bytes.len() {
            return true;
        }
        if bytes[cursor] == b']' {
            return false;
        }
    }
    false
}
