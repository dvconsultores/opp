//! US1: the synthetic flush event (003 T009).

mod common;

use common::{post_chat, Reply};
use serde_json::{json, Value};

fn stream_body(content: &str) -> Value {
    json!({
        "model": "deepseek-chat", "stream": true,
        "messages": [{"role": "user", "content": content}],
        "x-opp": {"entities": [{"type": "EMPLOYEE", "value": "Ana Ruiz"}]}
    })
}

fn delta_text(stream: &str) -> String {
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

fn event(content: &str) -> String {
    format!(
        "data: {}\n\n",
        json!({
            "id": "c", "object": "chat.completion.chunk", "created": 1, "model": "m",
            "choices": [{"index": 0, "delta": {"content": content}, "finish_reason": null}]
        })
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

fn prefix_reply(finish: bool, done: bool) -> Reply {
    Reply::sse_from_body(move |value: &Value| {
        let content = value["messages"][0]["content"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let prefix = &content[..6];
        let mut out = vec![event(prefix)];
        if finish {
            out.push(format!(
                "data: {}\n\n",
                json!({"id":"c","object":"chat.completion.chunk","created":1,"model":"m",
                       "choices":[{"index":0,"delta":{},"finish_reason":"stop"}]})
            ));
        }
        if done {
            out.push("data: [DONE]\n\n".to_string());
        }
        out
    })
}

async fn run(reply: Reply) -> String {
    let pair = common::start_pair(reply).await;
    let response = post_chat(&pair.server, stream_body("Hi Ana Ruiz done."), &[]).await;
    collect(response).await
}

#[tokio::test]
async fn flush_at_finish_reason() {
    let stream = run(prefix_reply(true, true)).await;
    // The held fragment is flushed once, before the finish trigger.
    assert_eq!(delta_text(&stream), "Hi [EM", "{stream}");
    let flush_at = stream.find("\"content\":\"[EM\"").expect("synthetic flush");
    let finish_at = stream
        .find("\"finish_reason\":\"stop\"")
        .expect("finish event");
    assert!(flush_at < finish_at, "{stream}");
}

#[tokio::test]
async fn flush_at_done() {
    let stream = run(prefix_reply(false, true)).await;
    assert_eq!(delta_text(&stream), "Hi [EM", "{stream}");
    let flush_at = stream.find("\"content\":\"[EM\"").expect("synthetic flush");
    let done_at = stream.find("data: [DONE]").expect("done");
    assert!(flush_at < done_at, "{stream}");
}

#[tokio::test]
async fn flush_at_end_without_done() {
    let stream = run(prefix_reply(false, false)).await;
    assert_eq!(delta_text(&stream), "Hi [EM", "{stream}");
}

#[tokio::test]
async fn unchanged_events_are_forwarded_byte_for_byte() {
    let raw = event("no placeholders here");
    let pair = common::start_pair(Reply::sse(&[&raw, "data: [DONE]\n\n"])).await;
    let response = post_chat(&pair.server, stream_body("hello"), &[]).await;
    let stream = collect(response).await;
    assert!(stream.starts_with(&raw), "{stream}");
}
