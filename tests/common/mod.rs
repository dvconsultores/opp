//! Synthetic fixtures and helpers shared by the integration tests.
//!
//! Every value here is invented. Nothing in this file is real personal or company data.

#![allow(dead_code)]

use serde_json::{json, Value};

pub const EMPLOYEE: &str = "Ana Ruiz";
pub const COMPANY: &str = "Lumen Foods";
pub const CLAIM_ID: &str = "X-000-TEST";

/// A multi-turn request where every role mentions the declared values, including inside
/// tool-call arguments. Synthetic.
pub fn multi_turn() -> Value {
    json!({
        "model": "deepseek-chat",
        "messages": [
            {"role": "system", "content": "You are a payroll assistant for Lumen Foods."},
            {"role": "user", "content": "Summarize Ana Ruiz's November payroll."},
            {"role": "assistant", "content": "Ana Ruiz earned 5200 in November.", "tool_calls": [
                {"id": "call_1", "type": "function", "function": {
                    "name": "lookup",
                    "arguments": "{\"employee\":\"Ana Ruiz\",\"company\":\"Lumen Foods\"}"
                }}
            ]},
            {"role": "tool", "tool_call_id": "call_1", "name": "lookup",
             "content": "Ana Ruiz is employed by Lumen Foods (claim X-000-TEST)."}
        ]
    })
}

/// The example request of contracts/x-opp.md, verbatim.
pub fn contract_example() -> Value {
    json!({
        "model": "deepseek-chat",
        "messages": [
            {"role": "system", "content": "You are a payroll assistant."},
            {"role": "user", "content": "Summarize this for Ana Ruiz: {{opp:data:payroll}}"}
        ],
        "x-opp": {
            "entities": [
                {"type": "EMPLOYEE", "value": "Ana Ruiz"},
                {"type": "COMPANY", "value": "Lumen Foods"}
            ],
            "data": {
                "payroll": {
                    "fields": {
                        "name": {"action": "mask", "type": "EMPLOYEE"},
                        "employer": {"action": "mask", "type": "COMPANY"},
                        "salary": {"action": "keep"},
                        "period": {"action": "keep"},
                        "national_id": {"action": "drop"}
                    },
                    "rows": [
                        {"name": "Ana Ruiz", "employer": "Lumen Foods", "salary": 5200,
                         "period": "2026-11", "national_id": "X-000-TEST"}
                    ]
                }
            }
        }
    })
}

/// True when the serialized body contains `needle`, ignoring letter case.
pub fn contains_ci(body: &Value, needle: &str) -> bool {
    let haystack = body.to_string().to_lowercase();
    haystack.contains(&needle.to_lowercase())
}

/// Every `[TYPE_n]`-shaped token found in the body's string values, in order, repeated.
pub fn placeholder_occurrences(body: &Value) -> Vec<String> {
    fn walk(value: &Value, out: &mut Vec<String>) {
        match value {
            Value::String(s) => collect(s, out),
            Value::Array(a) => a.iter().for_each(|v| walk(v, out)),
            Value::Object(o) => o.values().for_each(|v| walk(v, out)),
            _ => {}
        }
    }
    fn collect(s: &str, out: &mut Vec<String>) {
        let bytes = s.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'[' {
                let mut j = i + 1;
                while j < bytes.len()
                    && (bytes[j].is_ascii_uppercase()
                        || bytes[j].is_ascii_digit()
                        || bytes[j] == b'_')
                {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b']' && j > i + 2 {
                    out.push(s[i..=j].to_string());
                    i = j + 1;
                    continue;
                }
            }
            i += 1;
        }
    }
    let mut out = Vec::new();
    walk(body, &mut out);
    out
}

/// Distinct `[TYPE_n]` tokens in the body, sorted.
pub fn placeholders(body: &Value) -> Vec<String> {
    let mut out = placeholder_occurrences(body);
    out.sort();
    out.dedup();
    out
}

/// The single placeholder of a request that declares exactly one value.
pub fn single_placeholder(body: &Value) -> String {
    let all = placeholders(body);
    assert_eq!(
        all.len(),
        1,
        "expected exactly one placeholder, got {all:?}"
    );
    all.into_iter().next().expect("one placeholder")
}

/// Parses the JSON array rendered at a marker out of a masked message content.
///
/// Blocks are rendered as `[{...}, ...]`, so the first `[{` in the content starts it.
pub fn rendered_block(content: &str) -> Value {
    let start = content.find("[{").expect("rendered block in content");
    serde_json::from_str(&content[start..]).expect("rendered block is valid JSON")
}

/// Builds a body with two user messages and the given `x-opp`.
pub fn request_with(x_opp: Value) -> Value {
    json!({
        "model": "deepseek-chat",
        "messages": [
            {"role": "system", "content": "You are a helpful assistant."},
            {"role": "user", "content": "Please summarize the attached rows."}
        ],
        "x-opp": x_opp
    })
}
