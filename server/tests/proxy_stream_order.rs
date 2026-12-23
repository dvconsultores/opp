//! S1: a finish event that carries the field must keep its own order.

mod common;

use common::{post_chat, Reply};
use serde_json::{json, Value};

fn body() -> Value {
    json!({"model": "deepseek-chat", "stream": true,
           "messages": [{"role": "user", "content": "hello"}],
           "x-opp": {"entities": [{"type": "EMPLOYEE", "value": "Ana Ruiz"}]}})
}

fn delta(event: Value) -> String {
    format!("data: {}\n\n", event)
}

fn content_event(content: &str, finish: Option<&str>) -> String {
    delta(
        json!({"id":"c","object":"chat.completion.chunk","created":1,"model":"m",
        "choices":[{"index":0,"delta":{"content":content},"finish_reason":finish}]}),
    )
}

fn arguments_event(arguments: &str, finish: Option<&str>) -> String {
    delta(
        json!({"id":"c","object":"chat.completion.chunk","created":1,"model":"m",
        "choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":arguments}}]},"finish_reason":finish}]}),
    )
}

async fn collect(mut response: reqwest::Response) -> String {
    let mut bytes = Vec::new();
    while let Ok(Some(chunk)) = response.chunk().await {
        bytes.extend_from_slice(&chunk);
        if String::from_utf8_lossy(&bytes).contains("data: [DONE]") {
            break;
        }
    }
    String::from_utf8(bytes).expect("utf-8")
}

fn text(stream: &str) -> String {
    let mut out = String::new();
    for line in stream.lines() {
        let Some(data) = line.strip_prefix("data: ") else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<Value>(data) else {
            continue;
        };
        if let Some(text) = value["choices"][0]["delta"]["content"].as_str() {
            out.push_str(text);
        }
    }
    out
}

fn arguments(stream: &str) -> String {
    let mut out = String::new();
    for line in stream.lines() {
        let Some(data) = line.strip_prefix("data: ") else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<Value>(data) else {
            continue;
        };
        if let Some(text) =
            value["choices"][0]["delta"]["tool_calls"][0]["function"]["arguments"].as_str()
        {
            out.push_str(text);
        }
    }
    out
}

async fn run(events: Vec<String>) -> String {
    let refs: Vec<&str> = events.iter().map(String::as_str).collect();
    let pair = common::start_pair(Reply::sse(&refs)).await;
    let response = post_chat(&pair.server, body(), &[]).await;
    collect(response).await
}

#[tokio::test]
async fn finish_event_with_partial_placeholder_keeps_order() {
    let events = vec![
        content_event("Hi EMPLOYEE", Some("stop")),
        "data: [DONE]\n\n".to_string(),
    ];
    let stream = run(events).await;
    assert_eq!(text(&stream), "Hi EMPLOYEE", "{stream}");
}

#[tokio::test]
async fn finish_event_with_partial_arguments_keeps_order() {
    let events = vec![
        arguments_event("X EMPL", Some("stop")),
        "data: [DONE]\n\n".to_string(),
    ];
    let stream = run(events).await;
    assert_eq!(arguments(&stream), "X EMPL", "{stream}");
}

#[tokio::test]
async fn prefix_completed_in_a_later_event_restores() {
    let reply = Reply::sse_from_body(|value: &Value| {
        let content = value["messages"][0]["content"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let split = (0..content.len().min(6))
            .rev()
            .find(|i| content.is_char_boundary(*i))
            .unwrap_or(0);
        vec![
            content_event(&content[..split], None),
            content_event(&content[split..], Some("stop")),
            "data: [DONE]\n\n".to_string(),
        ]
    });
    let pair = common::start_pair(reply).await;
    let response = post_chat(&pair.server, body(), &[]).await;
    let stream = collect(response).await;
    assert_eq!(text(&stream), "hello", "{stream}");
}
