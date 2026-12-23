//! US1 leak tests (constitution XIV): the bytes the mock upstream receives must contain
//! no declared value, in the request line, every header or the body.

mod common;

use common::{captured_json, post_chat};
use serde_json::{json, Value};

#[tokio::test]
async fn no_declared_value_in_outbound_bytes() {
    let pair = common::start_pair(common::Reply::json(r#"{"choices":[]}"#)).await;
    let body = json!({
        "model": "deepseek-chat",
        "messages": [
            {"role": "system", "content": "You are a payroll assistant for Lumen Foods."},
            {"role": "user", "content": "Summarize Ana Ruiz for November."},
            {"role": "assistant", "content": "Ana Ruiz earned 5200.", "tool_calls": [{
                "id": "call_1", "type": "function", "function": {
                    "name": "lookup",
                    "arguments": "{\"employee\":\"Ana Ruiz\",\"company\":\"Lumen Foods\"}"
                }
            }]},
            {"role": "tool", "tool_call_id": "call_1", "name": "lookup",
             "content": "Ana Ruiz is employed by Lumen Foods."},
            {"role": "user", "content": "Rows: {{opp:data:payroll}}"}
        ],
        "x-opp": {
            "entities": [
                {"type": "EMPLOYEE", "value": "Ana Ruiz"},
                {"type": "COMPANY", "value": "Lumen Foods"}
            ],
            "data": {"payroll": {
                "fields": {
                    "name": {"action": "mask", "type": "EMPLOYEE"},
                    "employer": {"action": "mask", "type": "COMPANY"},
                    "salary": {"action": "keep"},
                    "national_id": {"action": "drop"}
                },
                "rows": [{"name": "Ana Ruiz", "employer": "Lumen Foods", "salary": 5200,
                          "national_id": "X-000-TEST"}]
            }}
        }
    });
    let response = post_chat(&pair.server, body, &[]).await;
    assert_eq!(response.status().as_u16(), 200);
    let captured = pair.mock.captured();
    assert_eq!(captured.len(), 1);
    for value in ["Ana Ruiz", "Lumen Foods", "X-000-TEST", "ana ruiz"] {
        assert!(
            !captured[0].contains_ci(value),
            "{value} leaked into the request line, a header or the body"
        );
    }
    let text = String::from_utf8_lossy(&captured[0].body);
    assert!(!text.contains("x-opp"), "x-opp reached the upstream");
    assert!(
        text.contains("[EMPLOYEE_"),
        "no employee placeholder: {text}"
    );
    assert!(text.contains("[COMPANY_"), "no company placeholder: {text}");
}

#[tokio::test]
async fn multi_turn_history_masked() {
    let pair = common::start_pair(common::Reply::json(r#"{"choices":[]}"#)).await;
    let body = json!({
        "model": "deepseek-chat",
        "messages": [
            {"role": "system", "content": "You know Ana Ruiz."},
            {"role": "user", "content": "Ana Ruiz asked about November."},
            {"role": "assistant", "content": "Ana Ruiz earned 5200."},
            {"role": "user", "content": "Thanks, and for ANA RUIZ again?"}
        ],
        "x-opp": {"entities": [{"type": "EMPLOYEE", "value": "Ana Ruiz"}]}
    });
    let response = post_chat(&pair.server, body, &[]).await;
    assert_eq!(response.status().as_u16(), 200);
    let captured = pair.mock.captured();
    assert_eq!(captured.len(), 1);
    assert!(!captured[0].contains_ci("Ana Ruiz"));
    let parsed = captured_json(&captured[0]);
    for message in parsed["messages"].as_array().expect("messages") {
        if let Some(content) = message["content"].as_str() {
            if content.contains("You know") || content.contains("asked") {
                assert!(content.contains("[EMPLOYEE_"), "{content}");
            }
        }
    }
}

#[tokio::test]
async fn tool_arguments_masked() {
    let pair = common::start_pair(common::Reply::json(r#"{"choices":[]}"#)).await;
    let body = json!({
        "model": "deepseek-chat",
        "messages": [
            {"role": "assistant", "content": null, "tool_calls": [{
                "id": "c", "type": "function", "function": {
                    "name": "lookup",
                    "arguments": "{\"employee\":\"Ana Ruiz\",\"note\":\"x\"}"
                }
            }]}
        ],
        "x-opp": {"entities": [{"type": "EMPLOYEE", "value": "Ana Ruiz"}]}
    });
    let response = post_chat(&pair.server, body, &[]).await;
    assert_eq!(response.status().as_u16(), 200);
    let captured = pair.mock.captured();
    assert!(!captured[0].contains_ci("Ana Ruiz"));
    let parsed = captured_json(&captured[0]);
    let arguments = parsed["messages"][0]["tool_calls"][0]["function"]["arguments"]
        .as_str()
        .expect("arguments");
    let arguments: Value = serde_json::from_str(arguments).expect("arguments are JSON");
    assert!(arguments["employee"]
        .as_str()
        .expect("employee")
        .starts_with("[EMPLOYEE_"));
}

#[tokio::test]
async fn contained_values_masked() {
    let pair = common::start_pair(common::Reply::json(r#"{"choices":[]}"#)).await;
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "Ana Ruiz Consulting sent this."}],
        "x-opp": {"entities": [
            {"type": "EMPLOYEE", "value": "Ana Ruiz"},
            {"type": "COMPANY", "value": "Ana Ruiz Consulting"}
        ]}
    });
    post_chat(&pair.server, body, &[]).await;
    let captured = pair.mock.captured();
    assert!(!captured[0].contains_ci("ana ruiz"));
    assert!(!captured[0].contains_ci("consulting"));
    assert!(String::from_utf8_lossy(&captured[0].body).contains("[COMPANY_"));
}

#[tokio::test]
async fn repeated_values_masked() {
    let pair = common::start_pair(common::Reply::json(r#"{"choices":[]}"#)).await;
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "ANA RUIZ and Ana Ruiz and ana ruiz"}],
        "x-opp": {"entities": [{"type": "EMPLOYEE", "value": "Ana Ruiz"}]}
    });
    post_chat(&pair.server, body, &[]).await;
    let captured = pair.mock.captured();
    assert!(!captured[0].contains_ci("ana ruiz"));
    let parsed = captured_json(&captured[0]);
    let content = parsed["messages"][0]["content"].as_str().expect("content");
    assert_eq!(content.matches("[EMPLOYEE_").count(), 3, "{content}");
}

#[tokio::test]
async fn data_block_masked() {
    let pair = common::start_pair(common::Reply::json(r#"{"choices":[]}"#)).await;
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "Rows: {{opp:data:payroll}}"}],
        "x-opp": {
            "entities": [
                {"type": "EMPLOYEE", "value": "Ana Ruiz"},
                {"type": "COMPANY", "value": "Lumen Foods"}
            ],
            "data": {"payroll": {
                "fields": {
                    "name": {"action": "mask", "type": "EMPLOYEE"},
                    "employer": {"action": "mask", "type": "COMPANY"},
                    "salary": {"action": "keep"},
                    "national_id": {"action": "drop"}
                },
                "rows": [{"name": "Ana Ruiz", "employer": "Lumen Foods", "salary": 5200,
                          "national_id": "X-000-TEST"}]
            }}
        }
    });
    post_chat(&pair.server, body, &[]).await;
    let captured = pair.mock.captured();
    assert!(!captured[0].contains_ci("Ana Ruiz"));
    assert!(!captured[0].contains_ci("Lumen Foods"));
    assert!(!captured[0].contains_ci("X-000-TEST"));
    let parsed = captured_json(&captured[0]);
    let content = parsed["messages"][0]["content"].as_str().expect("content");
    let block: Value = serde_json::from_str(&content[content.find("[{").expect("block")..])
        .expect("rendered block");
    assert_eq!(block[0]["salary"], json!(5200), "{content}");
    assert!(block[0]["name"]
        .as_str()
        .expect("name")
        .starts_with("[EMPLOYEE_"));
    assert!(block[0]["employer"]
        .as_str()
        .expect("employer")
        .starts_with("[COMPANY_"));
    assert!(block[0].get("national_id").is_none());
}

#[tokio::test]
async fn declared_value_in_custom_header_is_dropped() {
    let pair = common::start_pair(common::Reply::json(r#"{"choices":[]}"#)).await;
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "hello"}],
        "x-opp": {"entities": [{"type": "EMPLOYEE", "value": "Ana Ruiz"}]}
    });
    let response = post_chat(&pair.server, body, &[("x-trace", "Ana Ruiz")]).await;
    assert_eq!(response.status().as_u16(), 200);
    let captured = pair.mock.captured();
    assert_eq!(captured[0].header("x-trace"), None, "x-trace was forwarded");
    assert!(!captured[0].contains_ci("Ana Ruiz"));
}
