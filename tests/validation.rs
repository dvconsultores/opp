//! Validation tests (spec US5): every invalid map is rejected with a fixed reason and a
//! position, no masked request is produced, and no error text contains input.

mod common;

use opp::{mask_request, restore_response, OppError, Position, Reason, Settings};
use serde_json::{json, Value};

/// Sentinels: they must never appear in an error or a debug output.
const VALUE: &str = "ZZVALUEZZ";
const FIELD: &str = "ZZFIELDZZ";
const TEXT: &str = "ZZTEXTZZ";
const BLOCK: &str = "ZZBLOCKZZ";

fn body(x_opp: Value) -> Value {
    json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": TEXT}],
        "x-opp": x_opp
    })
}

fn check(
    body: Value,
    settings: &Settings,
    expected: Reason,
    position: Option<Position>,
) -> OppError {
    let err = mask_request(body, settings).expect_err("map should be rejected");
    assert_eq!(err.reason, expected);
    assert_eq!(err.position, position);
    assert_eq!(
        err.reason.status(),
        if expected == Reason::MaskingFailed {
            500
        } else {
            400
        }
    );
    // Constitution VII: no value, field name or message text in the error, in Display or
    // in Debug.
    let text = format!("{err} {err:?}").to_lowercase();
    for sentinel in [VALUE, FIELD, TEXT, BLOCK, "ZZMISSING"] {
        assert!(
            !text.contains(&sentinel.to_lowercase()),
            "{sentinel} leaked into {text:?}"
        );
    }
    err
}

fn reject(x_opp: Value, expected: Reason, position: Option<Position>) {
    check(body(x_opp), &Settings::default(), expected, position);
}

fn reject_strict(x_opp: Value, expected: Reason, position: Option<Position>) {
    check(
        body(x_opp),
        &Settings {
            strict_fields: true,
        },
        expected,
        position,
    );
}

fn block(fields: Value, rows: Value) -> Value {
    json!({"data": {BLOCK: {"fields": fields, "rows": rows}}})
}

#[test]
fn invalid_map_rules() {
    reject(json!([]), Reason::InvalidMap, None);
    reject(json!({"extra": 1}), Reason::InvalidMap, None);
    reject(json!({"entities": 1}), Reason::InvalidMap, None);
    reject(
        json!({"entities": [VALUE]}),
        Reason::InvalidMap,
        Some(Position::Entity(1)),
    );
    reject(
        json!({"entities": [{"type": "EMPLOYEE"}]}),
        Reason::InvalidMap,
        Some(Position::Entity(1)),
    );
    reject(
        json!({"entities": [{"type": "EMPLOYEE", "value": VALUE, "extra": 1}]}),
        Reason::InvalidMap,
        Some(Position::Entity(1)),
    );
    reject(json!({"data": []}), Reason::InvalidMap, None);
    reject(
        json!({"data": {BLOCK: 1}}),
        Reason::InvalidMap,
        Some(Position::Block(1)),
    );
    reject(
        json!({"data": {BLOCK: {"fields": {}}}}),
        Reason::InvalidMap,
        Some(Position::Block(1)),
    );
    reject(
        block(json!({FIELD: 1}), json!([])),
        Reason::InvalidMap,
        Some(Position::BlockField { block: 1, field: 1 }),
    );
    reject(
        block(json!({FIELD: {"action": 1}}), json!([])),
        Reason::InvalidMap,
        Some(Position::BlockField { block: 1, field: 1 }),
    );
    reject(
        block(
            json!({FIELD: {"action": "keep", "type": "EMPLOYEE"}}),
            json!([]),
        ),
        Reason::InvalidMap,
        Some(Position::BlockField { block: 1, field: 1 }),
    );
    reject(
        block(json!({}), json!([VALUE])),
        Reason::InvalidMap,
        Some(Position::BlockRow { block: 1, row: 1 }),
    );
}

#[test]
fn unknown_action_is_rejected() {
    reject(
        block(json!({FIELD: {"action": "rename"}}), json!([])),
        Reason::UnknownAction,
        Some(Position::BlockField { block: 1, field: 1 }),
    );
}

#[test]
fn invalid_type_labels_are_rejected() {
    reject(
        json!({"entities": [{"type": "employee", "value": VALUE}]}),
        Reason::InvalidType,
        Some(Position::Entity(1)),
    );
    reject(
        block(
            json!({FIELD: {"action": "mask", "type": "bad type"}}),
            json!([]),
        ),
        Reason::InvalidType,
        Some(Position::BlockField { block: 1, field: 1 }),
    );
}

#[test]
fn empty_values_are_rejected() {
    reject(
        json!({"entities": [{"type": "EMPLOYEE", "value": ""}]}),
        Reason::EmptyValue,
        Some(Position::Entity(1)),
    );
    reject(
        json!({"entities": [{"type": "EMPLOYEE", "value": "   "}]}),
        Reason::EmptyValue,
        Some(Position::Entity(1)),
    );
}

#[test]
fn conflicting_entities_are_rejected() {
    reject(
        json!({"entities": [
            {"type": "EMPLOYEE", "value": VALUE},
            {"type": "COMPANY", "value": "zzvaluezz"}
        ]}),
        Reason::ConflictingEntity,
        Some(Position::Entity(2)),
    );
}

#[test]
fn nested_row_values_are_rejected() {
    reject(
        block(
            json!({FIELD: {"action": "keep"}}),
            json!([{FIELD: {"nested": 1}}]),
        ),
        Reason::InvalidFieldValue,
        Some(Position::BlockRow { block: 1, row: 1 }),
    );
    reject(
        block(json!({FIELD: {"action": "keep"}}), json!([{FIELD: [1, 2]}])),
        Reason::InvalidFieldValue,
        Some(Position::BlockRow { block: 1, row: 1 }),
    );
}

#[test]
fn unknown_block_markers_are_rejected() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [
            {"role": "system", "content": TEXT},
            {"role": "user", "content": "Rows: {{opp:data:ZZMISSING}}"}
        ],
        "x-opp": {"entities": [{"type": "EMPLOYEE", "value": VALUE}]}
    });
    check(
        body,
        &Settings::default(),
        Reason::UnknownBlock,
        Some(Position::Message(2)),
    );
}

#[test]
fn strict_mode_rejects_undeclared_fields() {
    reject_strict(
        block(
            json!({FIELD: {"action": "keep"}}),
            json!([{FIELD: VALUE, "zzother": 1}]),
        ),
        Reason::UndeclaredField,
        Some(Position::BlockRow { block: 1, row: 1 }),
    );
}

#[test]
fn a_declared_value_in_a_property_name_fails_closed() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": TEXT}],
        "zzvaluezz": "note",
        "x-opp": {"entities": [{"type": "EMPLOYEE", "value": VALUE}]}
    });
    let err = check(body, &Settings::default(), Reason::MaskingFailed, None);
    assert_eq!(err.reason.status(), 500);
}

#[test]
fn debug_outputs_carry_no_values() {
    let masked = mask_request(
        json!({
            "model": "deepseek-chat",
            "messages": [{"role": "user", "content": VALUE}],
            "x-opp": {"entities": [{"type": "EMPLOYEE", "value": VALUE}]}
        }),
        &Settings::default(),
    )
    .expect("valid map");
    let masked_debug = format!("{masked:?}");
    assert!(masked_debug.contains("counts"), "{masked_debug}");
    assert!(!masked_debug.to_lowercase().contains(&VALUE.to_lowercase()));
    let mapping_debug = format!("{:?}", masked.mapping);
    assert!(mapping_debug.contains("Mapping"), "{mapping_debug}");
    assert!(!mapping_debug.to_lowercase().contains(&VALUE.to_lowercase()));
}

/// A reason is "listed" when it is one of the fixed codes of data-model.md.
fn listed(reason: Reason) -> bool {
    matches!(
        reason,
        Reason::InvalidMap
            | Reason::UnknownAction
            | Reason::InvalidType
            | Reason::EmptyValue
            | Reason::ConflictingEntity
            | Reason::InvalidFieldValue
            | Reason::UnknownBlock
            | Reason::UndeclaredField
            | Reason::MaskingFailed
    )
}

#[test]
fn unusual_bodies_never_panic() {
    let mut bodies: Vec<Value> = vec![
        json!(null),
        json!(5),
        json!("text"),
        json!([1, 2, 3]),
        json!({"messages": "no"}),
        json!({"messages": [1, 2], "x-opp": {}}),
        json!({"messages": [], "x-opp": {"entities": null}}),
        json!({"messages": [], "x-opp": {"data": 5}}),
        json!({"messages": [{"role": "user", "content": ""}], "x-opp": {}}),
    ];
    // `x-opp` of every JSON type.
    for x in [json!(null), json!(true), json!(5), json!("s"), json!([])] {
        bodies.push(json!({"messages": [], "x-opp": x}));
    }
    // Deeply nested arrays.
    let mut nested = json!(0);
    for _ in 0..50 {
        nested = json!([nested]);
    }
    bodies.push(json!({"messages": [{"role": "user", "content": nested}]}));
    // Five levels of embedded JSON around a declared value.
    let mut embedded = json!({"v": VALUE}).to_string();
    for _ in 0..4 {
        embedded = json!({"v": embedded}).to_string();
    }
    bodies.push(json!({
        "messages": [{"role": "user", "content": embedded}],
        "x-opp": {"entities": [{"type": "EMPLOYEE", "value": VALUE}]}
    }));
    // A.4: a marker inside a kept cell.
    bodies.push(json!({
        "messages": [{"role": "user", "content": "Rows: {{opp:data:b}}"}],
        "x-opp": {"data": {"b": {
            "fields": {"c": {"action": "keep"}},
            "rows": [{"c": "{{opp:data:b}}"}]
        }}}
    }));

    for body in bodies {
        match mask_request(body, &Settings::default()) {
            Ok(masked) => {
                let mut response = json!({"choices": [{"message": {"content": "still fine"}}]});
                assert_eq!(restore_response(&mut response, &masked.mapping), 0);
            }
            Err(err) => assert!(listed(err.reason), "unexpected reason: {err:?}"),
        }
    }
}

/// Guards that the `common` fixture module is exercised here too.
#[test]
fn common_fixture_is_still_valid() {
    let masked = mask_request(common::multi_turn(), &Settings::default()).expect("no x-opp");
    assert_eq!(masked.counts.messages, 4);
}
