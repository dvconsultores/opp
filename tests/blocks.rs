//! Data block tests (spec US3): mask/keep/drop per field, rendered at markers.

mod common;

use common::{contains_ci, contract_example, placeholders, rendered_block};
use opp::{mask_request, restore_response, Position, Reason, Settings};
use serde_json::{json, Value};

fn mask(body: Value) -> opp::Masked {
    mask_request(body, &Settings::default()).expect("map should be accepted")
}

fn error(body: Value, settings: &Settings) -> opp::OppError {
    mask_request(body, settings).expect_err("map should be rejected")
}

fn content(masked: &opp::Masked, index: usize) -> &str {
    masked.body["messages"][index]["content"]
        .as_str()
        .expect("message content")
}

fn payroll() -> Value {
    json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "Rows: {{opp:data:payroll}}"}],
        "x-opp": {"data": {"payroll": {
            "fields": {
                "name": {"action": "mask", "type": "EMPLOYEE"},
                "salary": {"action": "keep"},
                "national_id": {"action": "drop"},
                "extra": {"action": "mask"}
            },
            "rows": [
                {"name": "Ana Ruiz", "salary": 5200, "national_id": "X-000-TEST", "extra": "note"}
            ]
        }}}
    })
}

#[test]
fn mask_keep_and_drop_are_applied_per_field() {
    let masked = mask(payroll());
    let block = rendered_block(content(&masked, 0));
    let row = &block[0];
    let name = row["name"].as_str().expect("name");
    assert!(name.starts_with("[EMPLOYEE_"), "unexpected name: {name}");
    assert_eq!(row["salary"], json!(5200));
    assert!(row.get("national_id").is_none(), "dropped field survived");
    let extra = row["extra"].as_str().expect("extra");
    assert!(
        extra.starts_with("[VALUE_"),
        "mask without type defaults to VALUE: {extra}"
    );
    assert!(!contains_ci(&masked.body, "ana ruiz"));
    assert!(!contains_ci(&masked.body, "x-000-test"));
}

#[test]
fn fields_keep_their_order() {
    let masked = mask(payroll());
    let text = content(&masked, 0);
    let name = text.find("\"name\"").expect("name field");
    let salary = text.find("\"salary\"").expect("salary field");
    let extra = text.find("\"extra\"").expect("extra field");
    assert!(
        name < salary && salary < extra,
        "field order changed: {text}"
    );
}

#[test]
fn strict_mode_rejects_an_undeclared_field() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "Rows: {{opp:data:b}}"}],
        "x-opp": {"data": {"b": {
            "fields": {"name": {"action": "mask"}},
            "rows": [{"name": "Ana Ruiz", "undeclared": "x"}]
        }}}
    });
    let err = error(
        body.clone(),
        &Settings {
            strict_fields: true,
        },
    );
    assert_eq!(err.reason, Reason::UndeclaredField);
    assert_eq!(err.position, Some(Position::BlockRow { block: 1, row: 1 }));

    // Default mode masks the same field instead.
    let masked = mask(body);
    let block = rendered_block(content(&masked, 0));
    assert!(block[0]["undeclared"]
        .as_str()
        .expect("undeclared")
        .starts_with("[VALUE_"));
}

#[test]
fn a_name_in_a_block_and_in_a_message_is_the_same_placeholder() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [
            {"role": "user", "content": "Ana Ruiz sent this: {{opp:data:b}}"}
        ],
        "x-opp": {
            "entities": [{"type": "EMPLOYEE", "value": "Ana Ruiz"}],
            "data": {"b": {
                "fields": {"name": {"action": "mask", "type": "EMPLOYEE"}},
                "rows": [{"name": "Ana Ruiz"}]
            }}
        }
    });
    let masked = mask(body);
    let text = content(&masked, 0);
    let block = rendered_block(text);
    let in_block = block[0]["name"].as_str().expect("name");
    assert!(text.starts_with(&format!("{in_block} sent this: ")));
}

#[test]
fn a_value_seen_later_under_a_different_type_reuses_the_first_placeholder() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "Rows: {{opp:data:b}}"}],
        "x-opp": {"data": {"b": {
            "fields": {
                "a": {"action": "mask", "type": "EMPLOYEE"},
                "b": {"action": "mask", "type": "COMPANY"}
            },
            "rows": [{"a": "Ana Ruiz", "b": "Ana Ruiz"}]
        }}}
    });
    let masked = mask(body);
    let block = rendered_block(content(&masked, 0));
    let first = block[0]["a"].as_str().expect("a");
    assert_eq!(first, block[0]["b"].as_str().expect("b"));
    assert!(
        first.starts_with("[EMPLOYEE_"),
        "first declaration wins: {first}"
    );
}

#[test]
fn numbers_and_booleans_are_masked_as_text() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "Rows: {{opp:data:b}}"}],
        "x-opp": {"data": {"b": {
            "fields": {
                "n": {"action": "mask"},
                "f": {"action": "mask"}
            },
            "rows": [{"n": 5200, "f": true}]
        }}}
    });
    let masked = mask(body);
    let block = rendered_block(content(&masked, 0));
    assert!(block[0]["n"].as_str().expect("n").starts_with("[VALUE_"));
    assert!(block[0]["f"].as_str().expect("f").starts_with("[VALUE_"));
}

#[test]
fn null_and_empty_fields_are_copied_unchanged() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "Rows: {{opp:data:b}}"}],
        "x-opp": {"data": {"b": {
            "fields": {
                "e": {"action": "mask"},
                "w": {"action": "mask"},
                "z": {"action": "mask"}
            },
            "rows": [{"e": "", "w": "   ", "z": null}]
        }}}
    });
    let masked = mask(body);
    let block = rendered_block(content(&masked, 0));
    assert_eq!(block[0]["e"], json!(""));
    assert_eq!(block[0]["w"], json!("   "));
    assert_eq!(block[0]["z"], Value::Null);
}

#[test]
fn a_kept_string_still_has_its_declared_values_masked() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "Rows: {{opp:data:b}}"}],
        "x-opp": {
            "entities": [{"type": "EMPLOYEE", "value": "Ana Ruiz"}],
            "data": {"b": {
                "fields": {"note": {"action": "keep"}},
                "rows": [{"note": "Ana Ruiz called"}]
            }}
        }
    });
    let masked = mask(body);
    let block = rendered_block(content(&masked, 0));
    let note = block[0]["note"].as_str().expect("note");
    assert!(
        note.starts_with("[EMPLOYEE_"),
        "kept value not masked: {note}"
    );
    assert!(note.ends_with(" called"));
}

#[test]
fn the_same_marker_twice_renders_the_same_block() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [
            {"role": "user", "content": "First {{opp:data:b}}"},
            {"role": "user", "content": "Second {{opp:data:b}}"}
        ],
        "x-opp": {"data": {"b": {
            "fields": {"name": {"action": "mask"}},
            "rows": [{"name": "Ana Ruiz"}]
        }}}
    });
    let masked = mask(body);
    let first = rendered_block(content(&masked, 0));
    let second = rendered_block(content(&masked, 1));
    assert_eq!(first, second);
    assert_eq!(content(&masked, 0), format!("First {first}"));
    assert_eq!(content(&masked, 1), format!("Second {second}"));
}

#[test]
fn an_unreferenced_block_is_not_sent() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "no marker here"}],
        "x-opp": {"data": {"b": {
            "fields": {"name": {"action": "mask"}},
            "rows": [{"name": "Ana Ruiz"}]
        }}}
    });
    let masked = mask(body);
    assert!(placeholders(&masked.body).is_empty());
    assert!(!contains_ci(&masked.body, "ana ruiz"));
    assert_eq!(content(&masked, 0), "no marker here");
}

#[test]
fn an_unknown_block_is_rejected_with_the_message_position() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [
            {"role": "system", "content": "You are helpful."},
            {"role": "user", "content": "Rows: {{opp:data:missing}}"}
        ],
        "x-opp": {"entities": [{"type": "EMPLOYEE", "value": "Ana Ruiz"}]}
    });
    let err = error(body, &Settings::default());
    assert_eq!(err.reason, Reason::UnknownBlock);
    assert_eq!(err.position, Some(Position::Message(2)));
}

#[test]
fn example_from_contract() {
    let masked = mask(contract_example());
    println!(
        "{}",
        serde_json::to_string_pretty(&masked.body).expect("serialize")
    );

    assert!(masked.body.get("x-opp").is_none());
    assert!(!contains_ci(&masked.body, "ana ruiz"));
    assert!(!contains_ci(&masked.body, "lumen foods"));
    assert!(!contains_ci(&masked.body, "x-000-test"));
    assert_eq!(content(&masked, 0), "You are a payroll assistant.");

    let text = content(&masked, 1);
    let block = rendered_block(text);
    let row = &block[0];
    let name = row["name"].as_str().expect("name");
    assert!(name.starts_with("[EMPLOYEE_"), "name: {name}");
    let employer = row["employer"].as_str().expect("employer");
    assert!(employer.starts_with("[COMPANY_"), "employer: {employer}");
    assert_eq!(row["salary"], json!(5200));
    assert_eq!(row["period"], json!("2026-11"));
    assert!(row.get("national_id").is_none());
    assert!(
        text.starts_with(&format!("Summarize this for {name}: ")),
        "message did not mask the name: {text}"
    );
    assert_eq!(masked.counts.blocks, 1);
    assert_eq!(masked.counts.fields, 5);
    assert_eq!(masked.counts.rows, 1);
}

/// A value with a double quote, a backslash, a line break and a non-ASCII character.
const SPECIAL: &str = "Ana \"Ana\" Ruiz\\\n Peña";
/// Kept text with the same kinds of characters, with no declared value inside.
const SPECIAL_FREE: &str = "dice \"hola\" \\ ola\n Zúñiga";

#[test]
fn special_characters_in_block_values_stay_well_formed() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "Rows: {{opp:data:b}}"}],
        "x-opp": {
            "entities": [{"type": "EMPLOYEE", "value": SPECIAL}],
            "data": {"b": {
                "fields": {
                    "name": {"action": "mask", "type": "EMPLOYEE"},
                    "note": {"action": "keep"},
                    "free": {"action": "keep"}
                },
                "rows": [{
                    "name": SPECIAL,
                    "note": format!("note {SPECIAL} end"),
                    "free": SPECIAL_FREE
                }]
            }}
        }
    });
    let masked = mask(body);
    // The rendered block is still valid JSON.
    let block = rendered_block(content(&masked, 0));
    let row = &block[0];
    let name = row["name"].as_str().expect("name");
    assert!(name.starts_with("[EMPLOYEE_"), "name: {name:?}");
    // The kept cell is the original apart from the masked declared value.
    assert_eq!(
        row["note"].as_str().expect("note"),
        format!("note {name} end")
    );
    // A kept cell with special characters and no declared value round-trips exactly.
    assert_eq!(row["free"].as_str().expect("free"), SPECIAL_FREE);
    // No declared value anywhere in the masked body.
    assert!(!contains_ci(&masked.body, "peña"));
    assert!(!contains_ci(&masked.body, "ruiz"));
}

#[test]
fn block_placeholders_are_restored() {
    let masked = mask(contract_example());
    let text = content(&masked, 1);
    let block = rendered_block(text);
    let name = block[0]["name"].as_str().expect("name").to_string();
    let employer = block[0]["employer"].as_str().expect("employer").to_string();
    // One placeholder is quoted exactly, the other in lowercase without brackets
    // (tolerant matching, plan D14).
    let lower_bracketless = employer
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_lowercase();
    let mut response = json!({
        "choices": [{"message": {"role": "assistant",
            "content": format!("{name} works at {lower_bracketless}.")}}]
    });
    let count = restore_response(&mut response, &masked.mapping);
    assert_eq!(count, 2);
    assert_eq!(
        response["choices"][0]["message"]["content"]
            .as_str()
            .expect("content"),
        "Ana Ruiz works at Lumen Foods."
    );
}

#[test]
fn a_marker_inside_a_block_cell_stays_literal() {
    // Pinned behavior (data-model.md, Marker): markers are expanded only in strings of
    // the request body; text inside data block cells is rendered as is.
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "Rows: {{opp:data:b}}"}],
        "x-opp": {"data": {"b": {
            "fields": {"cell": {"action": "keep"}},
            "rows": [{"cell": "{{opp:data:b}}"}]
        }}}
    });
    let masked = mask_request(body, &Settings::default()).expect("must be Ok");
    assert_eq!(
        masked.body["messages"][0]["content"]
            .as_str()
            .expect("content"),
        r#"Rows: [{"cell":"{{opp:data:b}}"}]"#
    );
}

#[test]
fn a_masked_number_does_not_touch_other_text() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user",
            "content": "34 items were processed. Rows: {{opp:data:b}}"}],
        "x-opp": {"data": {"b": {
            "fields": {"salary": {"action": "keep"}, "period": {"action": "keep"}},
            "rows": [{"age": 34, "salary": 3400, "period": "2026-11-34"}]
        }}}
    });
    let masked = mask(body);
    let text = content(&masked, 0);
    assert!(text.starts_with("34 items were processed."), "{text}");
    let block = rendered_block(text);
    let row = &block[0];
    let age = row["age"].as_str().expect("age");
    assert!(age.starts_with("[VALUE_"), "age: {age:?}");
    assert_eq!(row["salary"], json!(3400));
    assert_eq!(row["period"], json!("2026-11-34"));
}

#[test]
fn a_masked_boolean_next_to_a_kept_boolean_is_ok() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "Rows: {{opp:data:b}}"}],
        "x-opp": {"data": {"b": {
            "fields": {"kept": {"action": "keep"}},
            "rows": [{"flag": true, "kept": true}]
        }}}
    });
    let masked = mask(body);
    let block = rendered_block(content(&masked, 0));
    let flag = block[0]["flag"].as_str().expect("flag");
    assert!(flag.starts_with("[VALUE_"), "flag: {flag:?}");
    assert_eq!(block[0]["kept"], json!(true));
}

#[test]
fn masked_numbers_are_still_restored() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "Rows: {{opp:data:b}}"}],
        "x-opp": {"data": {"b": {
            "fields": {"salary": {"action": "keep"}},
            "rows": [{"age": 34, "salary": 3400}]
        }}}
    });
    let masked = mask(body);
    let block = rendered_block(content(&masked, 0));
    let age = block[0]["age"].as_str().expect("age").to_string();
    let mut response = json!({"choices": [{"message": {"content": format!("{age} items")}}]});
    let count = restore_response(&mut response, &masked.mapping);
    assert_eq!(count, 1);
    assert_eq!(
        response["choices"][0]["message"]["content"]
            .as_str()
            .expect("content"),
        "34 items"
    );
}

#[test]
fn a_messages_key_inside_tool_arguments_does_not_change_the_position() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [
            {"role": "system", "content": "You are helpful."},
            {"role": "user", "content": "hello"},
            {"role": "assistant", "content": null, "tool_calls": [{
                "id": "c", "type": "function", "function": {
                    "name": "f",
                    "arguments": "{\"messages\":[\"one\",\"{{opp:data:nope}}\"]}"
                }
            }]}
        ],
        "x-opp": {"entities": [{"type": "EMPLOYEE", "value": "Ana Ruiz"}]}
    });
    let err = mask_request(body, &Settings::default()).expect_err("must be rejected");
    assert_eq!(err.reason, Reason::UnknownBlock);
    assert_eq!(err.position, Some(Position::Message(3)));
}

#[test]
fn a_masked_string_upgrades_an_earlier_cell_only_number() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "34 items. Rows: {{opp:data:b}}"}],
        "x-opp": {"data": {"b": {
            "fields": {"n": {"action": "mask"}, "s": {"action": "mask"}},
            "rows": [{"n": 34}, {"s": "34"}]
        }}}
    });
    let masked = mask(body);
    let text = content(&masked, 0);
    // The later string cell makes "34" matched everywhere, so the message is masked.
    assert!(text.starts_with("[VALUE_"), "{text}");
    let block = rendered_block(text);
    let first = block[0]["n"].as_str().expect("n");
    let second = block[1]["s"].as_str().expect("s");
    assert_eq!(first, second);
    assert!(first.starts_with("[VALUE_"), "{first}");
}
