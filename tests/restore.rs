//! Restore tests (spec US2): a complete response uses the request's placeholders and
//! comes back with the real values, in every tolerated form.

mod common;

use common::single_placeholder;
use opp::{mask_request, restore_response, Settings};
use serde_json::{json, Value};

fn mask_one(value: &str) -> opp::Masked {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": format!("Hello {value}")}],
        "x-opp": {"entities": [{"type": "EMPLOYEE", "value": value}]}
    });
    mask_request(body, &Settings::default()).expect("map should be accepted")
}

fn placeholder_of(masked: &opp::Masked) -> String {
    single_placeholder(&masked.body)
}

/// `[TYPE_4821]` → ("TYPE", "4821").
fn split(placeholder: &str) -> (String, String) {
    let inner = placeholder
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .expect("bracketed placeholder");
    let (label, number) = inner.rsplit_once('_').expect("label and number");
    (label.to_string(), number.to_string())
}

fn response_with(content: &str) -> Value {
    json!({"choices": [{"message": {"role": "assistant", "content": content}}]})
}

fn content_of(response: &Value) -> &str {
    response["choices"][0]["message"]["content"]
        .as_str()
        .expect("content")
}

#[test]
fn exact_placeholder_is_restored() {
    let masked = mask_one("Ana Ruiz");
    let placeholder = placeholder_of(&masked);
    let mut response = response_with(&format!("Hi {placeholder}!"));
    let count = restore_response(&mut response, &masked.mapping);
    assert_eq!(count, 1);
    assert_eq!(content_of(&response), "Hi Ana Ruiz!");
}

#[test]
fn tolerated_forms_are_restored() {
    let masked = mask_one("Ana Ruiz");
    let placeholder = placeholder_of(&masked);
    let (label, number) = split(&placeholder);
    let forms = [
        placeholder.clone(),
        format!("[{label}_{number}]").to_lowercase(),
        format!("{label}_{number}"),
        format!("[{label} {number}]"),
        format!("[ {label}_{number} ]"),
        format!("[  {label} {number}  ]"),
    ];
    for form in forms {
        let mut response = response_with(&format!("Hi {form}!"));
        let count = restore_response(&mut response, &masked.mapping);
        assert_eq!(count, 1, "form {form:?} was not restored");
        assert_eq!(content_of(&response), "Hi Ana Ruiz!", "form {form:?}");
    }
}

#[test]
fn different_tokens_are_untouched() {
    let masked = mask_one("Ana Ruiz");
    let (label, number) = split(&placeholder_of(&masked));
    let number_value: u32 = number.parse().expect("number");
    let forms = [
        format!("[{label}{number}0]"),
        format!("{label}_{number}x"),
        format!("[{label}_{}]", number_value + 1),
        format!("x{label}_{number}"),
        format!("{label} {number}"),
    ];
    for form in forms {
        let mut response = response_with(&format!("Hi {form}!"));
        let count = restore_response(&mut response, &masked.mapping);
        assert_eq!(count, 0, "form {form:?} must not be restored");
        assert_eq!(content_of(&response), format!("Hi {form}!"));
    }
}

#[test]
fn placeholder_outside_the_mapping_is_untouched() {
    let masked = mask_one("Ana Ruiz");
    let mut response = response_with("Hi [COMPANY_5] and [EMPLOYEE_99999]!");
    let count = restore_response(&mut response, &masked.mapping);
    assert_eq!(count, 0);
    assert_eq!(
        content_of(&response),
        "Hi [COMPANY_5] and [EMPLOYEE_99999]!"
    );
}

#[test]
fn tool_arguments_with_quotes_backslashes_and_newlines_stay_valid_json() {
    let value = "An\"a \\ Ruiz\nX";
    let masked = mask_one(value);
    let placeholder = placeholder_of(&masked);
    let arguments = format!("{{\"name\":\"{placeholder}\",\"note\":\"ok\"}}");
    let mut response = json!({
        "choices": [{"message": {"role": "assistant", "content": null, "tool_calls": [
            {"id": "call_1", "type": "function", "function": {"name": "f", "arguments": arguments}}
        ]}}]
    });
    let count = restore_response(&mut response, &masked.mapping);
    assert_eq!(count, 1);
    let restored = response["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"]
        .as_str()
        .expect("arguments");
    let parsed: Value = serde_json::from_str(restored).expect("arguments must stay valid JSON");
    assert_eq!(parsed["name"].as_str().expect("name"), value);
    assert_eq!(parsed["note"].as_str().expect("note"), "ok");
}

#[test]
fn every_choice_is_restored() {
    let masked = mask_one("Ana Ruiz");
    let placeholder = placeholder_of(&masked);
    let mut response = json!({"choices": [
        {"message": {"role": "assistant", "content": format!("{placeholder} one")}},
        {"message": {"role": "assistant", "content": format!("two {placeholder}")}}
    ]});
    let count = restore_response(&mut response, &masked.mapping);
    assert_eq!(count, 2);
    assert_eq!(content_of(&response), "Ana Ruiz one");
    assert_eq!(
        response["choices"][1]["message"]["content"]
            .as_str()
            .expect("content"),
        "two Ana Ruiz"
    );
}

#[test]
fn nested_content_parts_are_restored() {
    let masked = mask_one("Ana Ruiz");
    let placeholder = placeholder_of(&masked);
    let mut response = json!({"choices": [{"message": {"role": "assistant", "content": [
        {"type": "text", "text": format!("part {placeholder}")}
    ]}}]});
    let count = restore_response(&mut response, &masked.mapping);
    assert_eq!(count, 1);
    assert_eq!(
        response["choices"][0]["message"]["content"][0]["text"]
            .as_str()
            .expect("text"),
        "part Ana Ruiz"
    );
}

#[test]
fn response_without_placeholders_is_unchanged() {
    let masked = mask_one("Ana Ruiz");
    let mut response = response_with("Nothing sensitive here.");
    let original = response.clone();
    let count = restore_response(&mut response, &masked.mapping);
    assert_eq!(count, 0);
    assert_eq!(response, original);
}

#[test]
fn every_occurrence_is_counted() {
    let masked = mask_one("Ana Ruiz");
    let placeholder = placeholder_of(&masked);
    let mut response = response_with(&format!(
        "{placeholder} and {placeholder} and {placeholder}"
    ));
    let count = restore_response(&mut response, &masked.mapping);
    assert_eq!(count, 3);
    assert_eq!(content_of(&response), "Ana Ruiz and Ana Ruiz and Ana Ruiz");
}

#[test]
fn body_without_choices_is_unchanged() {
    let masked = mask_one("Ana Ruiz");
    let mut body = json!({"error": {"message": "upstream said no"}});
    let original = body.clone();
    assert_eq!(restore_response(&mut body, &masked.mapping), 0);
    assert_eq!(body, original);
}
