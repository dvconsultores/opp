//! Leak tests (constitution XIV): after masking, no declared value appears anywhere in
//! the complete masked request.

mod common;

use common::{contains_ci, multi_turn, single_placeholder, COMPANY, EMPLOYEE};
use opp::{mask_request, restore_response, Settings};
use serde_json::{json, Value};

fn mask(body: Value) -> opp::Masked {
    mask_request(body, &Settings::default()).expect("map should be accepted")
}

fn with_entities(body: Value, entities: Value) -> Value {
    let mut body = body;
    body["x-opp"] = json!({ "entities": entities });
    body
}

#[test]
fn every_role_is_masked() {
    let masked = mask(with_entities(
        multi_turn(),
        json!([
            {"type": "EMPLOYEE", "value": EMPLOYEE},
            {"type": "COMPANY", "value": COMPANY}
        ]),
    ));
    assert!(
        !contains_ci(&masked.body, EMPLOYEE),
        "employee value leaked"
    );
    assert!(!contains_ci(&masked.body, COMPANY), "company value leaked");
    for (index, message) in masked.body["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .enumerate()
    {
        let text = message["content"].as_str().unwrap_or_default();
        assert!(
            text.contains('['),
            "message {index} has no placeholder: {text:?}"
        );
    }
    // One value, one placeholder throughout the request.
    let all = common::placeholder_occurrences(&masked.body);
    let employee_tokens: Vec<&String> =
        all.iter().filter(|p| p.starts_with("[EMPLOYEE_")).collect();
    assert!(!employee_tokens.is_empty());
    assert!(
        employee_tokens.iter().all(|p| *p == employee_tokens[0]),
        "employee used more than one placeholder: {employee_tokens:?}"
    );
}

#[test]
fn tool_call_arguments_are_masked_and_still_valid_json() {
    let masked = mask(with_entities(
        multi_turn(),
        json!([
            {"type": "EMPLOYEE", "value": EMPLOYEE},
            {"type": "COMPANY", "value": COMPANY}
        ]),
    ));
    let arguments = masked.body["messages"][2]["tool_calls"][0]["function"]["arguments"]
        .as_str()
        .expect("arguments is a string");
    let parsed: Value = serde_json::from_str(arguments).expect("arguments must stay valid JSON");
    let employee = parsed["employee"].as_str().expect("employee field");
    assert!(
        employee.starts_with("[EMPLOYEE_") && employee.ends_with(']'),
        "unexpected argument value: {employee:?}"
    );
    assert!(!contains_ci(&masked.body, EMPLOYEE));
    assert!(!contains_ci(&masked.body, COMPANY));
}

#[test]
fn escaped_forms_in_tool_arguments_are_masked() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [
            {"role": "user", "content": "José Álvarez called."},
            {"role": "assistant", "content": null, "tool_calls": [{
                "id": "call_1", "type": "function", "function": {
                    "name": "find",
                    "arguments": "{\"name\":\"Jos\\u00e9 \\u00c1lvarez\"}"
                }
            }]}
        ],
        "x-opp": {"entities": [{"type": "EMPLOYEE", "value": "José Álvarez"}]}
    });
    let masked = mask(body);
    assert!(!contains_ci(&masked.body, "josé álvarez"));
    let arguments = masked.body["messages"][1]["tool_calls"][0]["function"]["arguments"]
        .as_str()
        .expect("arguments");
    assert!(
        !arguments.contains("Jos") && !arguments.contains("\\u00e9"),
        "escaped value survived: {arguments}"
    );
    let parsed: Value = serde_json::from_str(arguments).expect("arguments must stay valid JSON");
    assert!(parsed["name"]
        .as_str()
        .expect("name")
        .starts_with("[EMPLOYEE_"));
}

#[test]
fn containment_uses_the_longer_value() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "Ana Ruiz Consulting sent this."}],
        "x-opp": {"entities": [
            {"type": "EMPLOYEE", "value": "Ana Ruiz"},
            {"type": "COMPANY", "value": "Ana Ruiz Consulting"}
        ]}
    });
    let masked = mask(body);
    assert!(!contains_ci(&masked.body, "ana ruiz"));
    assert!(!contains_ci(&masked.body, "consulting"));
    let content = masked.body["messages"][0]["content"]
        .as_str()
        .expect("content");
    let token = single_placeholder(&masked.body);
    assert_eq!(content, format!("{token} sent this."));
    assert!(token.starts_with("[COMPANY_"), "unexpected token: {token}");
}

#[test]
fn partial_overlap_leaves_no_fragment() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "Ana Ruiz Corp"}],
        "x-opp": {"entities": [
            {"type": "EMPLOYEE", "value": "Ana Ruiz"},
            {"type": "COMPANY", "value": "Ruiz Corp"}
        ]}
    });
    let masked = mask(body);
    assert!(!contains_ci(&masked.body, "ana ruiz"));
    assert!(!contains_ci(&masked.body, "ruiz corp"));
    assert!(!contains_ci(&masked.body, "ruiz"));
}

#[test]
fn mixed_case_is_masked() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "ANA RUIZ and Ana Ruiz"}],
        "x-opp": {"entities": [{"type": "EMPLOYEE", "value": "Ana Ruiz"}]}
    });
    let masked = mask(body);
    assert!(!contains_ci(&masked.body, "ana ruiz"));
    let content = masked.body["messages"][0]["content"]
        .as_str()
        .expect("content");
    let placeholder = single_placeholder(&masked.body);
    assert_eq!(content, format!("{placeholder} and {placeholder}"));
}

#[test]
fn repeated_value_uses_one_placeholder() {
    let mut messages = Vec::new();
    for _ in 0..5 {
        messages.push(json!({"role": "user", "content": "Ana Ruiz"}));
    }
    let body = json!({
        "model": "deepseek-chat",
        "messages": messages,
        "x-opp": {"entities": [{"type": "EMPLOYEE", "value": "Ana Ruiz"}]}
    });
    let masked = mask(body);
    let occurrences = common::placeholder_occurrences(&masked.body);
    assert_eq!(occurrences.len(), 5, "{occurrences:?}");
    assert!(occurrences.iter().all(|p| *p == occurrences[0]));
}

#[test]
fn short_value_is_replaced_inside_words() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "Alarms and Alphabet"}],
        "x-opp": {"entities": [{"type": "VALUE", "value": "Al"}]}
    });
    let masked = mask(body);
    let content = masked.body["messages"][0]["content"]
        .as_str()
        .expect("content");
    let placeholder = single_placeholder(&masked.body);
    assert_eq!(
        content,
        format!("{placeholder}arms and {placeholder}phabet")
    );
}

#[test]
fn no_x_opp_leaves_the_body_unchanged() {
    let body = multi_turn();
    let masked = mask(body.clone());
    assert_eq!(masked.body, body);
    assert!(masked.mapping.is_empty());
    assert_eq!(masked.counts.messages, 4);
}

#[test]
fn x_opp_is_never_sent() {
    let masked = mask(with_entities(
        multi_turn(),
        json!([{"type": "EMPLOYEE", "value": EMPLOYEE}]),
    ));
    assert!(masked.body.get("x-opp").is_none());
    assert!(!contains_ci(&masked.body, "x-opp"));
}

#[test]
fn declared_value_inside_a_property_name_fails() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "hello"}],
        "extras": {"Ana Ruiz": "note"},
        "x-opp": {"entities": [{"type": "EMPLOYEE", "value": "Ana Ruiz"}]}
    });
    let error = mask_request(body, &Settings::default()).expect_err("must fail closed");
    assert_eq!(error.reason, opp::Reason::MaskingFailed);
    assert_eq!(error.reason.status(), 500);
}

#[test]
fn value_equal_to_its_own_type_label_is_masked() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "EMPLOYEE is here"}],
        "x-opp": {"entities": [{"type": "EMPLOYEE", "value": "EMPLOYEE"}]}
    });
    let masked = mask(body);
    let placeholder = single_placeholder(&masked.body);
    assert_eq!(
        masked.body["messages"][0]["content"]
            .as_str()
            .expect("content"),
        format!("{placeholder} is here")
    );
}

#[test]
fn one_digit_value_is_masked() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "row 7 total"}],
        "x-opp": {"entities": [{"type": "VALUE", "value": "7"}]}
    });
    let masked = mask(body);
    let placeholder = single_placeholder(&masked.body);
    assert_eq!(
        masked.body["messages"][0]["content"]
            .as_str()
            .expect("content"),
        format!("row {placeholder} total")
    );
}

#[test]
fn block_cells_are_masked_and_dropped_cells_are_absent() {
    let mut rows = Vec::new();
    for i in 1..=20 {
        rows.push(json!({
            "name": format!("Person {i}"),
            "salary": 5000 + i,
            "national_id": format!("X-000-TEST-{i}")
        }));
    }
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "Rows: {{opp:data:payroll}}"}],
        "x-opp": {"data": {"payroll": {
            "fields": {
                "name": {"action": "mask", "type": "EMPLOYEE"},
                "salary": {"action": "keep"},
                "national_id": {"action": "drop"}
            },
            "rows": rows
        }}}
    });
    let masked = mask(body);
    for i in 1..=20 {
        assert!(
            !contains_ci(&masked.body, &format!("person {i}")),
            "masked cell value for person {i} leaked"
        );
        assert!(
            !contains_ci(&masked.body, &format!("x-000-test-{i}")),
            "dropped cell value for person {i} leaked"
        );
    }
    // Numbers the caller marked keep are still visible.
    let content = masked.body["messages"][0]["content"]
        .as_str()
        .expect("content");
    assert!(content.contains("\"salary\":5001"), "{content}");
}

#[test]
fn declared_value_inside_a_block_field_name_fails() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "Rows: {{opp:data:b}}"}],
        "x-opp": {
            "entities": [{"type": "EMPLOYEE", "value": "Ana Ruiz"}],
            "data": {"b": {
                "fields": {"Ana Ruiz": {"action": "keep"}},
                "rows": [{"Ana Ruiz": "note"}]
            }}
        }
    });
    let error = mask_request(body, &Settings::default()).expect_err("must fail closed");
    assert_eq!(error.reason, opp::Reason::MaskingFailed);
}

#[test]
#[ignore]
fn perf_mask_and_restore() {
    use std::time::Instant;

    // SC-006: 50 messages, 200 declared values, 1,000-row data block.
    let mut entities = Vec::new();
    for i in 1..=200 {
        entities.push(json!({"type": "EMPLOYEE", "value": format!("Person {i}")}));
    }
    let mut rows = Vec::new();
    for i in 1..=1_000 {
        rows.push(json!({
            "name": format!("Person {}", (i % 200) + 1),
            "salary": 1_000 + i,
            "note": "ok"
        }));
    }
    let mut messages = Vec::new();
    for i in 1..=50 {
        let who = (i % 200) + 1;
        let content = if i == 1 {
            format!("Person {who} said hello. Rows: {{{{opp:data:payroll}}}}")
        } else {
            format!("Person {who} said hello again.")
        };
        messages.push(json!({"role": "user", "content": content}));
    }
    let body = json!({
        "model": "deepseek-chat",
        "messages": messages,
        "x-opp": {
            "entities": entities,
            "data": {"payroll": {
                "fields": {
                    "name": {"action": "mask", "type": "EMPLOYEE"},
                    "salary": {"action": "keep"},
                    "note": {"action": "keep"}
                },
                "rows": rows
            }}
        }
    });

    let start = Instant::now();
    let masked = mask_request(body, &Settings::default()).expect("valid map");
    let first = masked.body["messages"][1]["content"]
        .as_str()
        .expect("content")
        .split_whitespace()
        .next()
        .expect("placeholder")
        .to_string();
    let mut response = json!({"choices": [{"message": {
        "role": "assistant",
        "content": format!("{first} and {first} are fine.")
    }}]});
    let restored = restore_response(&mut response, &masked.mapping);
    let elapsed = start.elapsed();
    assert_eq!(restored, 2, "restore did not replace the placeholders");
    println!(
        "perf: mask+restore {:?} (messages {}, entities {}, blocks {}, fields {}, rows {}, restored {})",
        elapsed,
        masked.counts.messages,
        masked.counts.entities,
        masked.counts.blocks,
        masked.counts.fields,
        masked.counts.rows,
        restored
    );
    assert!(
        elapsed.as_millis() < 50,
        "mask+restore took {elapsed:?}, over 50 ms"
    );
}

/// True when `needle` appears anywhere once every nested JSON string is fully decoded.
fn leaks_after_full_decode(value: &Value, needle: &str) -> bool {
    match value {
        Value::String(s) => {
            if s.to_lowercase().contains(&needle.to_lowercase()) {
                return true;
            }
            if let Ok(parsed) = serde_json::from_str::<Value>(s) {
                if parsed.is_object() || parsed.is_array() {
                    return leaks_after_full_decode(&parsed, needle);
                }
            }
            false
        }
        Value::Array(items) => items
            .iter()
            .any(|item| leaks_after_full_decode(item, needle)),
        Value::Object(map) => map.values().any(|v| leaks_after_full_decode(v, needle)),
        _ => false,
    }
}

/// Wraps `doc` in `levels` JSON string layers, so its escapes are re-escaped at each one.
fn nested_arguments(doc: &str, levels: usize) -> String {
    let mut text = doc.to_string();
    for _ in 0..levels {
        text = json!({"a": text}).to_string();
    }
    text
}

fn assert_escaped_value_fails_closed(value: &str, escaped_doc: &str, levels: usize) {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [
            {"role": "user", "content": "hello"},
            {"role": "assistant", "content": null, "tool_calls": [{
                "id": "c", "type": "function", "function": {
                    "name": "f",
                    "arguments": nested_arguments(escaped_doc, levels)
                }
            }]}
        ],
        "x-opp": {"entities": [{"type": "EMPLOYEE", "value": value}]}
    });
    match mask_request(body, &Settings::default()) {
        Err(err) => assert_eq!(err.reason, opp::Reason::MaskingFailed),
        Ok(masked) => assert!(
            !leaks_after_full_decode(&masked.body, value),
            "value {value:?} leaked beyond the masking depth ({levels} levels)"
        ),
    }
}

#[test]
fn escaped_value_beyond_the_masking_depth_fails_closed() {
    // Non-ASCII written with JSON escapes, and ASCII with an embedded quote.
    let non_ascii = "José Peña";
    let non_ascii_doc = "{\"v\":\"Jos\\u00e9 Pe\\u00f1a\"}";
    let quoted = "He said \"hi\"";
    let quoted_doc = json!({"v": quoted}).to_string();
    for levels in [5usize, 6] {
        assert_escaped_value_fails_closed(non_ascii, non_ascii_doc, levels);
        assert_escaped_value_fails_closed(quoted, &quoted_doc, levels);
    }
}
