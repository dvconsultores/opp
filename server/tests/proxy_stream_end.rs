//! T024: completed = [DONE] or all seen choices finished; held text always flushed.

mod common;

use std::time::{Duration, Instant};

use common::{capture, capture_lock, post_chat, Reply};
use serde_json::{json, Value};

fn body() -> Value {
    json!({"model": "deepseek-chat", "stream": true,
           "messages": [{"role": "user", "content": "hello"}],
           "x-opp": {"entities": [{"type": "EMPLOYEE", "value": "Ana Ruiz"}]}})
}

fn event(choice: Value) -> String {
    format!(
        "data: {}\n\n",
        json!({"id":"c","object":"chat.completion.chunk","created":1,"model":"m","choices":[choice]})
    )
}

fn content(choice: usize, text: &str, finish: Option<&str>) -> String {
    event(json!({"index": choice, "delta": {"content": text}, "finish_reason": finish}))
}

fn finish(choice: usize) -> String {
    event(json!({"index": choice, "delta": {}, "finish_reason": "stop"}))
}

async fn run(events: Vec<String>) -> (String, Option<Value>) {
    let capture = common::capture();
    let refs: Vec<&str> = events.iter().map(String::as_str).collect();
    let pair = common::start_pair(Reply::sse(&refs)).await;
    let mut response = post_chat(&pair.server, body(), &[]).await;
    let mut bytes = Vec::new();
    while let Ok(Some(chunk)) = response.chunk().await {
        bytes.extend_from_slice(&chunk);
    }
    let stream = String::from_utf8(bytes).expect("utf-8");
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let lines = capture.emitted();
        if let Some(line) = lines.into_iter().next() {
            let value: Value = serde_json::from_str(&line).expect("line");
            return (stream, Some(value));
        }
        if Instant::now() >= deadline {
            return (stream, None);
        }
        tokio::task::yield_now().await;
    }
}

fn content_of(stream: &str, choice: usize) -> String {
    let mut out = String::new();
    for line in stream.lines() {
        let Some(data) = line.strip_prefix("data: ") else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<Value>(data) else {
            continue;
        };
        if value["choices"][0]["index"].as_u64() != Some(choice as u64) {
            continue;
        }
        if let Some(text) = value["choices"][0]["delta"]["content"].as_str() {
            out.push_str(text);
        }
    }
    out
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn clean_end_after_all_choices_finished_is_200() {
    let _guard = capture_lock();
    let capture = capture();
    capture.clear();
    // Two choices, both finish; no [DONE]; a held tail ends the content.
    let events = vec![content(0, "Hi EMPLOYEE", None), finish(0), finish(1)];
    let (stream, line) = run(events).await;
    assert_eq!(content_of(&stream, 0), "Hi EMPLOYEE", "{stream}");
    let line = line.expect("log line");
    assert_eq!(line["status"], 200);
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn clean_end_with_unfinished_choice_is_502() {
    let _guard = capture_lock();
    let capture = capture();
    capture.clear();
    // Choice 0 finishes, choice 1 never does; a held tail ends the content.
    let events = vec![
        content(0, "Hi EMPLOYEE", None),
        finish(0),
        content(1, "x", None),
    ];
    let (stream, line) = run(events).await;
    assert_eq!(content_of(&stream, 0), "Hi EMPLOYEE", "{stream}");
    let line = line.expect("log line");
    assert_eq!(line["status"], 502);
}
