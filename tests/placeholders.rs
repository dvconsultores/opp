//! Placeholder tests (spec US4, SC-004): numbers are random per request and cannot be
//! tracked across requests.

mod common;

use std::collections::HashSet;

use common::{placeholder_occurrences, single_placeholder};
use opp::{mask_request, restore_response, Settings};
use serde_json::{json, Value};

fn mask(body: Value) -> opp::Masked {
    mask_request(body, &Settings::default()).expect("map should be accepted")
}

/// A one-message request that mentions every value, one entity per value.
fn request(values: &[&str]) -> Value {
    let entities: Vec<Value> = values
        .iter()
        .map(|v| json!({"type": "EMPLOYEE", "value": v}))
        .collect();
    json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": values.join(" and ")}],
        "x-opp": {"entities": entities}
    })
}

fn number_of(token: &str) -> u32 {
    token
        .trim_start_matches('[')
        .trim_end_matches(']')
        .rsplit_once('_')
        .expect("label and number")
        .1
        .parse()
        .expect("number")
}

#[test]
fn the_same_value_repeats_its_placeholder_in_under_one_percent_of_pairs() {
    let body = request(&["Ana Ruiz"]);
    let mut previous: Option<String> = None;
    let mut pairs = 0usize;
    let mut repeats = 0usize;
    let mut distinct: HashSet<String> = HashSet::new();
    for _ in 0..1_000 {
        let placeholder = single_placeholder(&mask(body.clone()).body);
        distinct.insert(placeholder.clone());
        if let Some(prev) = &previous {
            pairs += 1;
            if *prev == placeholder {
                repeats += 1;
            }
        }
        previous = Some(placeholder);
    }
    assert!(distinct.len() > 1, "numbering did not vary between runs");
    assert!(
        repeats * 100 <= pairs,
        "{repeats} repeats in {pairs} pairs exceeds 1%"
    );
}

#[test]
fn two_values_of_one_type_get_different_placeholders() {
    let masked = mask(request(&["Ana Ruiz", "Bo Lin"]));
    let tokens = placeholder_occurrences(&masked.body);
    assert_eq!(tokens.len(), 2);
    assert_ne!(tokens[0], tokens[1]);
}

#[test]
fn placeholder_like_text_is_never_generated_and_survives_restore() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user",
            "content": "Ana Ruiz see [EMPLOYEE_7] [employee_8] EMPLOYEE_9"}],
        "x-opp": {"entities": [{"type": "EMPLOYEE", "value": "Ana Ruiz"}]}
    });
    for _ in 0..200 {
        let masked = mask(body.clone());
        let content = masked.body["messages"][0]["content"]
            .as_str()
            .expect("content");
        let first = content.split_whitespace().next().expect("placeholder");
        let number = number_of(first);
        assert!(
            !(7..=9).contains(&number),
            "reserved number assigned: {first}"
        );
        for literal in ["[EMPLOYEE_7]", "[employee_8]", "EMPLOYEE_9"] {
            assert!(content.contains(literal), "{literal} was rewritten");
        }
        // Restore leaves the literals untouched.
        let mut response = json!({"choices": [{"message": {
            "content": "[EMPLOYEE_7] [employee_8] EMPLOYEE_9"
        }}]});
        let count = restore_response(&mut response, &masked.mapping);
        assert_eq!(count, 0);
        assert_eq!(
            response["choices"][0]["message"]["content"]
                .as_str()
                .expect("content"),
            "[EMPLOYEE_7] [employee_8] EMPLOYEE_9"
        );
    }
}

#[test]
fn numbers_do_not_follow_declaration_order() {
    let body = request(&["Ana Ruiz", "Bo Lin"]);
    let mut first_smaller = 0usize;
    for _ in 0..200 {
        let masked = mask(body.clone());
        let tokens = placeholder_occurrences(&masked.body);
        assert_eq!(tokens.len(), 2);
        if number_of(&tokens[0]) < number_of(&tokens[1]) {
            first_smaller += 1;
        }
    }
    assert!(
        first_smaller < 200,
        "the first declared value always had the smallest number"
    );
    assert!(
        first_smaller > 0,
        "the first declared value never had the smallest number"
    );
}
