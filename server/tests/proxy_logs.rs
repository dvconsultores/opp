//! US6: exactly one fixed-log line per request, no payload (T020/T021).

mod common;

use std::collections::BTreeSet;

use common::{capture, capture_lock, post_chat, post_raw, start_pair_with, Reply};
use opp_server::Settings;
use serde_json::json;

const LINE_KEYS: [&str; 11] = [
    "id",
    "status",
    "ms",
    "req_bytes",
    "res_bytes",
    "upstream_host",
    "messages",
    "entities",
    "blocks",
    "fields",
    "rows",
];

fn parse_lines(lines: &[String]) -> Vec<serde_json::Value> {
    lines
        .iter()
        .map(|line| serde_json::from_str(line).expect("log line is JSON"))
        .collect()
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn no_payload_in_logs() {
    let _guard = capture_lock();
    let capture = capture();
    capture.clear();

    // Success, every rejection class, and the 404/405 fallbacks.
    let pair = common::start_pair(Reply::echo()).await;
    let success = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "Hello Ana Ruiz"}],
        "x-opp": {"entities": [{"type": "EMPLOYEE", "value": "Ana Ruiz"}]}
    });
    let response = post_chat(
        &pair.server,
        success,
        &[("authorization", "Bearer super-secret-token-xyz")],
    )
    .await;
    assert_eq!(response.status().as_u16(), 200);

    assert_eq!(
        post_raw(&pair.server, b"not json".to_vec(), &[])
            .await
            .status()
            .as_u16(),
        400
    );
    let marker = json!({"messages": [{"role": "user", "content": "Rows: {{opp:data:payroll}}"}]});
    assert_eq!(
        post_chat(&pair.server, marker, &[]).await.status().as_u16(),
        400
    );

    assert_eq!(
        common::client()
            .get(common::url(&pair.server, "/nope"))
            .send()
            .await
            .expect("send")
            .status()
            .as_u16(),
        404
    );
    assert_eq!(
        common::client()
            .post(common::url(&pair.server, "/healthz"))
            .send()
            .await
            .expect("send")
            .status()
            .as_u16(),
        405
    );

    // Oversized body (413), on a server with a small limit.
    let settings = Settings {
        max_body_bytes: 64,
        ..Settings::default()
    };
    let limited = start_pair_with(settings, Reply::json(r#"{"choices":[]}"#)).await;
    let big =
        serde_json::to_vec(&json!({"messages": [{"role": "user", "content": "x".repeat(200)}]}))
            .expect("serialize");
    assert_eq!(
        post_raw(&limited.server, big, &[]).await.status().as_u16(),
        413
    );

    let lines = capture.emitted();
    assert_eq!(lines.len(), 6, "expected one line per request: {lines:#?}");
    let values = parse_lines(&lines);
    for value in &values {
        for key in value.as_object().expect("object").keys() {
            assert!(LINE_KEYS.contains(&key.as_str()), "unexpected key {key}");
        }
        assert!(value["id"].as_str().is_some_and(|id| id.len() == 16));
        assert!(value["status"].is_u64());
        assert!(value["ms"].is_u64());
        assert!(value["req_bytes"].is_u64());
        assert!(value["res_bytes"].is_u64());
    }
    let statuses: BTreeSet<u64> = values
        .iter()
        .map(|value| value["status"].as_u64().expect("status"))
        .collect();
    assert_eq!(
        statuses,
        [200, 400, 404, 405, 413]
            .into_iter()
            .collect::<BTreeSet<_>>()
    );

    let text = lines.join("\n").to_lowercase();
    for leaked in [
        "ana ruiz",
        "super-secret-token",
        "bearer",
        "hello",
        "payroll",
    ] {
        assert!(!text.contains(leaked), "{leaked} reached the logs: {text}");
    }

    // A real axum event was attempted and none of it reached the sink.
    let attempted = capture.attempted();
    assert!(
        attempted.iter().any(|event| event.starts_with("axum")),
        "no axum event was attempted: {attempted:?}"
    );
    assert!(!text.contains("axum"), "{text}");

    // A real reqwest record (connection debug) was captured by the test logger and never
    // reached the sink.
    let records = capture.records();
    assert!(
        records.iter().any(|record| record.contains("reqwest")),
        "no reqwest record: {records:?}"
    );
    for record in records {
        assert!(!lines.iter().any(|line| line.contains(&record)), "{record}");
    }

    // The synthetic hyper event is attempted, never emitted.
    tracing::event!(target: "hyper", tracing::Level::TRACE, "synthetic library noise");
    assert!(capture
        .attempted()
        .iter()
        .any(|event| event.starts_with("hyper")));
    assert_eq!(capture.emitted().len(), 6);
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn logs_never_contain_authorization() {
    let _guard = capture_lock();
    let capture = capture();
    capture.clear();
    let pair = common::start_pair(Reply::json(r#"{"choices":[]}"#)).await;
    let body = json!({"messages": [{"role": "user", "content": "hello"}]});
    let response = post_chat(
        &pair.server,
        body,
        &[("authorization", "Bearer super-secret-token-xyz")],
    )
    .await;
    assert_eq!(response.status().as_u16(), 200);
    let text = capture.emitted().join("\n").to_lowercase();
    assert!(!text.contains("super-secret-token"));
    assert!(!text.contains("authorization"));
    assert!(!text.contains("bearer"));
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn one_line_per_request_received() {
    let _guard = capture_lock();
    let capture = capture();
    capture.clear();
    let pair = common::start_pair(Reply::json(r#"{"choices":[]}"#)).await;
    for _ in 0..3 {
        let body = json!({"messages": [{"role": "user", "content": "hello"}]});
        assert_eq!(
            post_chat(&pair.server, body, &[]).await.status().as_u16(),
            200
        );
    }
    assert_eq!(
        common::client()
            .get(common::url(&pair.server, "/nope"))
            .send()
            .await
            .expect("send")
            .status()
            .as_u16(),
        404
    );
    assert_eq!(
        common::client()
            .get(common::url(&pair.server, "/v1/chat/completions"))
            .send()
            .await
            .expect("send")
            .status()
            .as_u16(),
        405
    );
    let lines = capture.emitted();
    assert_eq!(lines.len(), 5, "{lines:#?}");
    let values = parse_lines(&lines);
    let statuses: Vec<u64> = values
        .iter()
        .map(|v| v["status"].as_u64().expect("status"))
        .collect();
    assert_eq!(statuses.iter().filter(|s| **s == 200).count(), 3);
    assert!(statuses.contains(&404));
    assert!(statuses.contains(&405));
    // Success lines carry counts and the upstream host; fallbacks carry neither.
    for value in &values {
        if value["status"] == 200 {
            assert!(value.get("messages").is_some());
            assert!(value.get("upstream_host").is_some());
        } else {
            assert!(value.get("messages").is_none());
            assert!(value.get("upstream_host").is_none());
        }
    }
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn no_payload_in_logs_during_stream() {
    let _guard = capture_lock();
    let capture = capture();
    capture.clear();
    let reply = common::Reply::sse_from_body(|value: &serde_json::Value| {
        let content = value["messages"][1]["content"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let arguments = value["messages"][2]["tool_calls"][0]["function"]["arguments"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let split = content.len() / 2;
        let split = (0..=split)
            .rev()
            .find(|i| content.is_char_boundary(*i))
            .unwrap_or(0);
        let a_split = arguments.len() / 2;
        let a_split = (0..=a_split)
            .rev()
            .find(|i| arguments.is_char_boundary(*i))
            .unwrap_or(0);
        vec![
            stream_event(
                &json!({"index":0,"delta":{"content":&content[..split]},"finish_reason":null}),
            ),
            stream_event(
                &json!({"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":&arguments[..a_split]}}]},"finish_reason":null}),
            ),
            stream_event(
                &json!({"index":0,"delta":{"content":&content[split..]},"finish_reason":null}),
            ),
            stream_event(
                &json!({"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":&arguments[a_split..]}}]},"finish_reason":null}),
            ),
            stream_event(&json!({"index":0,"delta":{},"finish_reason":"stop"})),
            "data: [DONE]\n\n".to_string(),
        ]
    });
    let pair = common::start_pair(reply).await;
    let body = json!({
        "model": "deepseek-chat", "stream": true,
        "messages": [
            {"role": "system", "content": "You are helpful."},
            {"role": "user", "content": "Hi Ana Ruiz"},
            {"role": "assistant", "content": null, "tool_calls": [{
                "id": "c", "type": "function",
                "function": {"name": "lookup", "arguments": "{\"note\":\"Ana Ruiz\"}"}
            }]}
        ],
        "x-opp": {"entities": [{"type": "EMPLOYEE", "value": "Ana Ruiz"}]}
    });
    let mut response = post_chat(
        &pair.server,
        body,
        &[("authorization", "Bearer super-secret-token-xyz")],
    )
    .await;
    let mut bytes = Vec::new();
    while let Ok(Some(chunk)) = response.chunk().await {
        bytes.extend_from_slice(&chunk);
        if String::from_utf8_lossy(&bytes).contains("data: [DONE]") {
            break;
        }
    }
    let stream = String::from_utf8_lossy(&bytes);
    assert!(stream.contains("Ana Ruiz"), "{stream}");
    let lines = capture.emitted();
    assert_eq!(lines.len(), 1, "{lines:?}");
    let line: serde_json::Value = serde_json::from_str(&lines[0]).expect("line");
    assert_eq!(line["status"], 200);
    let text = lines[0].to_lowercase();
    for leaked in [
        "ana ruiz",
        "super-secret",
        "authorization",
        "data:",
        "choices",
    ] {
        assert!(!text.contains(leaked), "{leaked} reached the log: {text}");
    }
}

fn stream_event(choice: &serde_json::Value) -> String {
    format!(
        "data: {}\n\n",
        json!({"id":"c","object":"chat.completion.chunk","created":1,"model":"m","choices":[choice]})
    )
}
