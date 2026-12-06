//! FR-008: a request without `x-opp` that carries a data marker must be rejected with
//! `unknown_block`, because the marker names a block the caller did not declare.

use opp::{mask_request, Position, Reason, Settings};
use serde_json::{json, Value};

fn mask(body: Value) -> Result<opp::Masked, opp::OppError> {
    mask_request(body, &Settings::default())
}

fn rejected_position(body: Value) -> Option<Position> {
    let err = mask(body).expect_err("a marker without x-opp must be rejected");
    assert_eq!(err.reason, Reason::UnknownBlock);
    err.position
}

#[test]
fn marker_in_message_rejected_with_position() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [
            {"role": "system", "content": "You are helpful."},
            {"role": "user", "content": "Rows: {{opp:data:payroll}}"}
        ]
    });
    assert_eq!(rejected_position(body), Some(Position::Message(2)));
}

#[test]
fn marker_in_tool_arguments_rejected_with_position() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [
            {"role": "system", "content": "You are helpful."},
            {"role": "user", "content": "hello"},
            {"role": "assistant", "content": null, "tool_calls": [{
                "id": "call_1", "type": "function", "function": {
                    "name": "rows",
                    "arguments": "{\"block\":\"{{opp:data:payroll}}\"}"
                }
            }]}
        ]
    });
    assert_eq!(rejected_position(body), Some(Position::Message(3)));
}

#[test]
fn marker_under_other_key_rejected_without_position() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "hello"}],
        "extras": {"note": "see {{opp:data:payroll}}"}
    });
    assert_eq!(rejected_position(body), None);
}

#[test]
fn unterminated_marker_is_plain_text() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "see {{opp:data:payroll"}]
    });
    let masked = mask(body.clone()).expect("an unterminated marker is plain text");
    assert_eq!(masked.body, body);
}

#[test]
fn no_marker_body_unchanged() {
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "no markers here"}]
    });
    let masked = mask(body.clone()).expect("nothing to reject");
    assert_eq!(masked.body, body);
    assert!(masked.mapping.is_empty());
}
