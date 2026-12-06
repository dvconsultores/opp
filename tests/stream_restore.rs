//! 003 foundational: the StreamRestorer split property and modes.

use opp::{
    mask_request, restore_response, Mapping, Settings, StreamField, StreamKey, StreamRestorer,
};
use serde_json::{json, Value};

fn content_key() -> StreamKey {
    StreamKey {
        choice: 0,
        field: StreamField::Content,
        tool_call: 0,
    }
}

fn arguments_key() -> StreamKey {
    StreamKey {
        choice: 0,
        field: StreamField::Arguments,
        tool_call: 0,
    }
}

fn masked_value(value: &str) -> (Mapping, String) {
    let body = json!({
        "messages": [{"role": "user", "content": value}],
        "x-opp": {"entities": [{"type": "EMPLOYEE", "value": value}]}
    });
    let masked = mask_request(body, &Settings::default()).expect("valid request");
    let placeholder = masked.body["messages"][0]["content"]
        .as_str()
        .expect("content")
        .to_string();
    (masked.mapping, placeholder)
}

fn stream_restore(mapping: &Mapping, key: StreamKey, parts: &[String]) -> String {
    let mut restorer = StreamRestorer::new();
    let mut out = String::new();
    for part in parts {
        out.push_str(&restorer.feed(mapping, key, part));
    }
    out.push_str(&restorer.flush(mapping, key));
    out
}

fn two_chunk_splits(text: &str) -> Vec<Vec<String>> {
    (0..=text.len())
        .filter(|i| text.is_char_boundary(*i))
        .map(|i| vec![text[..i].to_string(), text[i..].to_string()])
        .collect()
}

fn three_chunk_splits(text: &str) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    let boundaries: Vec<usize> = (0..=text.len())
        .filter(|i| text.is_char_boundary(*i))
        .collect();
    for &i in &boundaries {
        for &j in &boundaries {
            if j < i {
                continue;
            }
            out.push(vec![
                text[..i].to_string(),
                text[i..j].to_string(),
                text[j..].to_string(),
            ]);
        }
    }
    out
}

#[test]
fn stream_split_at_every_position_content_two_chunks() {
    let (mapping, holder) = masked_value("Ana Ruiz");
    let masked = format!("Hi {holder} done.");
    let expected = "Hi Ana Ruiz done.";
    for parts in two_chunk_splits(&masked) {
        let out = stream_restore(&mapping, content_key(), &parts);
        assert_eq!(out, expected, "{parts:?}");
    }
}

#[test]
fn stream_split_at_every_pair_content_three_chunks() {
    let (mapping, holder) = masked_value("Ana Ruiz");
    let masked = format!("Hi {holder} done.");
    let expected = "Hi Ana Ruiz done.";
    for parts in three_chunk_splits(&masked) {
        let out = stream_restore(&mapping, content_key(), &parts);
        assert_eq!(out, expected, "{parts:?}");
    }
}

#[test]
fn stream_tolerant_forms_split() {
    let (mapping, holder) = masked_value("Ana Ruiz");
    let inner = holder.trim_start_matches('[').trim_end_matches(']');
    let (label, number) = inner.split_once('_').expect("placeholder parts");
    let forms = [
        holder.to_lowercase(),
        inner.to_string(),
        format!("[ {label}_{number} ]"),
        format!("[ {label} {number} ]"),
    ];
    for form in forms {
        let masked = format!("Hi {form} done.");
        let expected = "Hi Ana Ruiz done.";
        for parts in two_chunk_splits(&masked) {
            let out = stream_restore(&mapping, content_key(), &parts);
            assert_eq!(out, expected, "form {form:?} parts {parts:?}");
        }
    }
}

#[test]
fn unknown_placeholder_passes_through() {
    let (mapping, _) = masked_value("Ana Ruiz");
    let masked = "Hi [ACME_9] done.";
    for parts in two_chunk_splits(masked) {
        let out = stream_restore(&mapping, content_key(), &parts);
        assert_eq!(out, masked, "{parts:?}");
    }
}

#[test]
fn arguments_split_everywhere_and_match_non_streaming() {
    let (mapping, holder) = masked_value("Ana Ruiz");
    let arguments = format!("{{\"employee\":\"{holder}\",\"note\":\"ok\"}}");
    let expected = json!({"employee": "Ana Ruiz", "note": "ok"});
    for parts in two_chunk_splits(&arguments) {
        let out = stream_restore(&mapping, arguments_key(), &parts);
        let parsed: Value = serde_json::from_str(&out).expect("streamed arguments are JSON");
        assert_eq!(parsed, expected, "{parts:?}");
    }

    let mut response = json!({"choices": [{"message": {
        "role": "assistant",
        "content": null,
        "tool_calls": [{"id": "c", "type": "function", "function": {
            "name": "lookup",
            "arguments": arguments
        }}]
    }}]});
    let restored = restore_response(&mut response, &mapping);
    assert!(restored > 0);
    let restored = response["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"]
        .as_str()
        .expect("arguments");
    let parsed: Value = serde_json::from_str(restored).expect("restored JSON");
    assert_eq!(parsed, expected);
}

#[test]
fn arguments_escape_quotes_backslashes_and_non_ascii() {
    let value = "He said \"hi\" \\ é";
    let (mapping, holder) = masked_value(value);
    let arguments = format!("{{\"note\":\"{holder}\"}}");
    for parts in two_chunk_splits(&arguments) {
        let out = stream_restore(&mapping, arguments_key(), &parts);
        let parsed: Value = serde_json::from_str(&out).expect("streamed arguments are JSON");
        assert_eq!(parsed["note"], value, "{parts:?}");
    }
}

#[test]
fn tail_cap_flushes_unrestored_and_loses_nothing() {
    let (mapping, holder) = masked_value("Ana Ruiz");
    let inner = holder.trim_start_matches('[').trim_end_matches(']');
    let (label, number) = inner.split_once('_').expect("placeholder parts");
    // A placeholder with absurd spacing: longer than the 128-byte cap.
    let input = format!("[{label}_{}{number}]", " ".repeat(200));
    let parts = vec![input.clone()];
    let out = stream_restore(&mapping, content_key(), &parts);
    assert_eq!(out, input, "nothing lost or duplicated");
}

#[test]
fn flush_all_is_ordered_and_restores_each_key() {
    let (mapping, holder) = masked_value("Ana Ruiz");
    let mut restorer = StreamRestorer::new();
    let second = StreamKey {
        choice: 0,
        field: StreamField::Arguments,
        tool_call: 1,
    };
    let first = StreamKey {
        choice: 0,
        field: StreamField::Refusal,
        tool_call: 0,
    };
    // Held fragments only: a complete placeholder is restored by feed itself.
    restorer.feed(&mapping, second, &holder[..2]);
    restorer.feed(&mapping, first, &holder[..2]);
    let flushed = restorer.flush_all(&mapping);
    assert_eq!(flushed.len(), 2);
    assert!(
        flushed[0].0 < flushed[1].0,
        "order is choice, field, tool call"
    );
    for (_, text) in &flushed {
        // Only the fragment was fed, so the held text is that fragment, unrestored.
        assert_eq!(text, &holder[..2]);
    }
}

#[test]
fn debug_prints_counts_only() {
    let (mapping, holder) = masked_value("Ana Ruiz");
    let mut restorer = StreamRestorer::new();
    restorer.feed(&mapping, content_key(), &holder[..1]);
    let rendered = format!("{restorer:?}");
    assert!(!rendered.contains("Ana Ruiz"));
    assert!(!rendered.contains(&holder[..1]));
    assert!(rendered.contains("held tails"));
}
