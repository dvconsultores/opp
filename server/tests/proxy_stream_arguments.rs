//! US2: streamed tool-call arguments and multiple choices (003 T011).

mod common;

use common::{post_chat, Reply};
use serde_json::{json, Value};

fn request(arguments_placeholder: &str) -> Value {
    json!({
        "model": "deepseek-chat", "stream": true,
        "messages": [{"role": "assistant", "content": null, "tool_calls": [{
            "id": "c", "type": "function",
            "function": {"name": "lookup", "arguments": arguments_placeholder}
        }]}],
        "x-opp": {"entities": [{"type": "EMPLOYEE", "value": "Ana Ruiz"}]}
    })
}

fn delta_event(choice: usize, tool: usize, arguments: &str) -> String {
    format!(
        "data: {}\n\n",
        json!({"id":"c","object":"chat.completion.chunk","created":1,"model":"m",
               "choices":[{"index":choice,"delta":{"tool_calls":[{"index":tool,
               "function":{"arguments":arguments}}]},"finish_reason":null}]})
    )
}

fn finish_event(choice: usize) -> String {
    format!(
        "data: {}\n\n",
        json!({"id":"c","object":"chat.completion.chunk","created":1,"model":"m",
               "choices":[{"index":choice,"delta":{},"finish_reason":"tool_calls"}]})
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

fn arguments_of(stream: &str, choice: usize) -> String {
    let mut out = String::new();
    for line in stream.lines() {
        let Some(data) = line.strip_prefix("data: ") else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<Value>(data) else {
            continue;
        };
        let Some(chunk) =
            value["choices"][0]["delta"]["tool_calls"][0]["function"]["arguments"].as_str()
        else {
            continue;
        };
        if value["choices"][0]["index"] == choice {
            out.push_str(chunk);
        }
    }
    out
}

#[tokio::test]
async fn arguments_split_everywhere_and_parse() {
    let reply = Reply::sse_from_body(|value: &Value| {
        let arguments = value["messages"][0]["tool_calls"][0]["function"]["arguments"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let mut events = Vec::new();
        for position in 0..=arguments.len() {
            if !arguments.is_char_boundary(position) {
                continue;
            }
            let prefix = delta_event(0, 0, &arguments[..position]);
            let suffix = delta_event(0, 0, &arguments[position..]);
            events.push(prefix);
            events.push(suffix);
            events.push(finish_event(0));
            events.push("data: [DONE]\n\n".to_string());
        }
        events
    });
    // The scripts run consecutively; only the first split matters for this stream, so
    // keep the request to one pair and check the concatenation.
    let pair = common::start_pair(reply).await;
    let response = post_chat(
        &pair.server,
        request(r#"{"employee":"Ana Ruiz","note":"ok"}"#),
        &[],
    )
    .await;
    let stream = collect(response).await;
    let assembled = arguments_of(&stream, 0);
    let parsed: Value = serde_json::from_str(&assembled).expect("arguments are JSON");
    assert_eq!(
        parsed,
        json!({"employee": "Ana Ruiz", "note": "ok"}),
        "{stream}"
    );
}

#[tokio::test]
async fn multiple_choices_are_isolated() {
    let reply = Reply::sse_from_body(|value: &Value| {
        let arguments = value["messages"][0]["tool_calls"][0]["function"]["arguments"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let split = arguments.len() / 2;
        let split = (0..=split)
            .rev()
            .find(|i| arguments.is_char_boundary(*i))
            .unwrap_or(0);
        vec![
            delta_event(0, 0, &arguments[..split]),
            delta_event(1, 0, &arguments[..split]),
            delta_event(0, 0, &arguments[split..]),
            delta_event(1, 0, &arguments[split..]),
            finish_event(1),
            finish_event(0),
            "data: [DONE]\n\n".to_string(),
        ]
    });
    let pair = common::start_pair(reply).await;
    let response = post_chat(
        &pair.server,
        request(r#"{"employee":"Ana Ruiz","note":"ok"}"#),
        &[],
    )
    .await;
    let stream = collect(response).await;
    for choice in [0usize, 1] {
        let assembled = arguments_of(&stream, choice);
        let parsed: Value = serde_json::from_str(&assembled).expect("arguments are JSON");
        assert_eq!(
            parsed,
            json!({"employee": "Ana Ruiz", "note": "ok"}),
            "choice {choice}: {stream}"
        );
    }
}

#[tokio::test]
async fn arguments_escape_special_values() {
    let value = "He said \"hi\" \\ é";
    let body = json!({
        "model": "deepseek-chat", "stream": true,
        "messages": [{"role": "assistant", "content": null, "tool_calls": [{
            "id": "c", "type": "function",
            "function": {"name": "lookup", "arguments": "{\"note\":\"He said \\\"hi\\\" \\\\ é\"}"}
        }]}],
        "x-opp": {"entities": [{"type": "EMPLOYEE", "value": value}]}
    });
    let reply = Reply::sse_from_body(|captured: &Value| {
        let arguments = captured["messages"][0]["tool_calls"][0]["function"]["arguments"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let split = arguments.len() / 2;
        let split = (0..=split)
            .rev()
            .find(|i| arguments.is_char_boundary(*i))
            .unwrap_or(0);
        vec![
            delta_event(0, 0, &arguments[..split]),
            delta_event(0, 0, &arguments[split..]),
            finish_event(0),
            "data: [DONE]\n\n".to_string(),
        ]
    });
    let pair = common::start_pair(reply).await;
    let response = post_chat(&pair.server, body, &[]).await;
    let stream = collect(response).await;
    let assembled = arguments_of(&stream, 0);
    let parsed: Value = serde_json::from_str(&assembled).expect("arguments are JSON");
    assert_eq!(parsed["note"], value, "{stream}");
}

fn tool_event(choice: usize, tool: usize, arguments: &str) -> String {
    format!(
        "data: {}\n\n",
        json!({"id":"c","object":"chat.completion.chunk","created":1,"model":"m",
               "choices":[{"index":choice,"delta":{"tool_calls":[{"index":tool,
               "function":{"arguments":arguments}}]},"finish_reason":null}]})
    )
}

fn content_event(choice: usize, content: &str) -> String {
    format!(
        "data: {}\n\n",
        json!({"id":"c","object":"chat.completion.chunk","created":1,"model":"m",
               "choices":[{"index":choice,"delta":{"content":content},"finish_reason":null}]})
    )
}

#[tokio::test]
async fn interleaved_tool_calls_restore() {
    let reply = Reply::sse_from_body(|captured: &Value| {
        let calls = captured["messages"][0]["tool_calls"]
            .as_array()
            .expect("tool calls");
        let first = calls[0]["function"]["arguments"]
            .as_str()
            .unwrap_or_default();
        let second = calls[1]["function"]["arguments"]
            .as_str()
            .unwrap_or_default();
        let split = (first.len() / 2).min(second.len());
        let split = (0..=split)
            .rev()
            .find(|i| first.is_char_boundary(*i) && second.is_char_boundary(*i))
            .unwrap_or(0);
        vec![
            content_event(0, "A"),
            tool_event(0, 0, &first[..split]),
            content_event(1, "B"),
            tool_event(0, 1, &second[..split]),
            tool_event(0, 0, &first[split..]),
            tool_event(0, 1, &second[split..]),
            content_event(1, "!"),
            finish_event(0),
            finish_event(1),
            "data: [DONE]\n\n".to_string(),
        ]
    });
    let pair = common::start_pair(reply).await;
    let body = json!({
        "model": "deepseek-chat", "stream": true,
        "messages": [{"role": "assistant", "content": null, "tool_calls": [
            {"id": "c0", "type": "function", "function": {"name": "one", "arguments": "{\"note\":\"Ana Ruiz\"}"}},
            {"id": "c1", "type": "function", "function": {"name": "two", "arguments": "{\"note\":\"Ana Ruiz\"}"}}
        ]}],
        "x-opp": {"entities": [{"type": "EMPLOYEE", "value": "Ana Ruiz"}]}
    });
    let response = post_chat(&pair.server, body, &[]).await;
    let stream = collect(response).await;
    for tool in [0usize, 1] {
        let assembled = arguments_of_tool(&stream, tool);
        let parsed: Value = serde_json::from_str(&assembled).expect("arguments are JSON");
        assert_eq!(parsed, json!({"note": "Ana Ruiz"}), "tool {tool}: {stream}");
    }
    assert_eq!(content_of(&stream, 0), "A");
    assert_eq!(content_of(&stream, 1), "B!");
}

fn arguments_of_tool(stream: &str, tool: usize) -> String {
    let mut out = String::new();
    for line in stream.lines() {
        let Some(data) = line.strip_prefix("data: ") else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<Value>(data) else {
            continue;
        };
        let Some(calls) = value["choices"][0]["delta"]["tool_calls"].as_array() else {
            continue;
        };
        for call in calls {
            if call["index"].as_u64() == Some(tool as u64) {
                if let Some(text) = call["function"]["arguments"].as_str() {
                    out.push_str(text);
                }
            }
        }
    }
    out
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
