//! US1: the live restored stream (003 T007).

mod common;

use std::time::Duration;

use common::{post_chat, Reply};
use futures_util::StreamExt;
use serde_json::{json, Value};

fn stream_body(content: &str) -> Value {
    json!({
        "model": "deepseek-chat",
        "stream": true,
        "messages": [{"role": "user", "content": content}],
        "x-opp": {"entities": [{"type": "EMPLOYEE", "value": "Ana Ruiz"}]}
    })
}

async fn collect_stream(response: reqwest::Response) -> String {
    assert_eq!(response.status().as_u16(), 200);
    assert_eq!(
        response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok()),
        Some("text/event-stream")
    );
    let mut response = response;
    let mut bytes = Vec::new();
    while let Ok(Some(chunk)) = response.chunk().await {
        bytes.extend_from_slice(&chunk);
        if String::from_utf8_lossy(&bytes).contains("data: [DONE]") {
            break;
        }
    }
    String::from_utf8(bytes).expect("utf-8 stream")
}

fn delta_content(stream: &str) -> String {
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

fn event(text: &str) -> String {
    format!("data: {}\n\n", text)
}

#[tokio::test]
async fn stream_restores_content() {
    let chunk = event(
        r#"{"id":"c1","object":"chat.completion.chunk","created":1,"model":"m","choices":[{"index":0,"delta":{"content":"Hi "},"finish_reason":null}]}"#,
    );
    let pair = common::start_pair(Reply::sse(&[&chunk])).await;
    let response = post_chat(&pair.server, stream_body("Hi Ana Ruiz"), &[]).await;
    let stream = collect_stream(response).await;
    assert_eq!(delta_content(&stream), "Hi ", "{stream}");
}

#[tokio::test]
async fn stream_split_at_every_position_content() {
    let contents = "Hi Ana Ruiz done.";
    let placeholder_len = {
        let pair = common::start_pair(Reply::json("{}")).await;
        common::post_chat(&pair.server, stream_body(contents), &[]).await;
        let captured = pair.mock.captured();
        let value: Value = serde_json::from_slice(&captured[0].body).expect("json");
        value["messages"][0]["content"]
            .as_str()
            .expect("content")
            .len()
    };
    for position in 0..=placeholder_len {
        let pair = common::start_pair(Reply::sse_split(vec![position])).await;
        let response = post_chat(&pair.server, stream_body(contents), &[]).await;
        let stream = collect_stream(response).await;
        let assembled = delta_content(&stream);
        assert_eq!(assembled, contents, "split at {position}: {stream}");
    }
}

#[tokio::test]
async fn unknown_placeholder_passes_through_split() {
    let chunks = [
        event(
            r#"{"id":"c","object":"chat.completion.chunk","created":1,"model":"m","choices":[{"index":0,"delta":{"content":"[ACME_"},"finish_reason":null}]}"#,
        ),
        event(
            r#"{"id":"c","object":"chat.completion.chunk","created":1,"model":"m","choices":[{"index":0,"delta":{"content":"9] done"},"finish_reason":null}]}"#,
        ),
        "data: [DONE]\n\n".to_string(),
    ];
    let pair = common::start_pair(Reply::sse(&[
        chunks[0].as_str(),
        chunks[1].as_str(),
        chunks[2].as_str(),
    ]))
    .await;
    let response = post_chat(&pair.server, stream_body("hello"), &[]).await;
    let stream = collect_stream(response).await;
    assert_eq!(delta_content(&stream), "[ACME_9] done");
}

#[tokio::test]
async fn events_reach_caller_before_upstream_finishes() {
    use std::sync::mpsc::{channel, Receiver};
    use std::sync::{Arc, Mutex};

    let (release_tx, release_rx) = channel::<()>();
    let release_rx: Arc<Mutex<Receiver<()>>> = Arc::new(Mutex::new(release_rx));
    // Dedicated streaming mock: event 1, wait for release, event 2 + [DONE].
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let mock = tokio::spawn(async move {
        let app = axum::Router::new()
            .fallback(axum::routing::any(move || {
                let release_rx = release_rx.clone();
                async move {
                    let first = "data: {\"id\":\"c\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Hi \"},\"finish_reason\":null}]}\n\n".to_string();
                    let second = "data: {\"id\":\"c\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Ana Ruiz\"},\"finish_reason\":null}]}\n\ndata: [DONE]\n\n".to_string();
                    let gate = axum::body::Body::from_stream(
                        futures_util::stream::iter(vec![Ok::<_, std::io::Error>(axum::body::Bytes::from(first))])
                            .chain(futures_util::stream::once(async move {
                                let released = tokio::task::spawn_blocking(move || {
                                    release_rx.lock().expect("rx").recv_timeout(std::time::Duration::from_secs(10))
                                })
                                .await
                                .expect("join");
                                let _ = released;
                                Ok::<_, std::io::Error>(axum::body::Bytes::from(second))
                            })),
                    );
                    axum::response::Response::builder()
                        .status(200)
                        .header("content-type", "text/event-stream")
                        .body(gate)
                        .expect("response")
                }
            }))
            .with_state(());
        axum::serve(listener, app).await.expect("serve");
    });
    let settings = opp_server::Settings {
        upstream_base_url: format!("http://127.0.0.1:{port}"),
        bind: "127.0.0.1:0".parse().expect("bind"),
        ..opp_server::Settings::default()
    };
    let server = opp_server::start(settings).await.expect("start");
    let mut response = post_chat(&server, stream_body("hi"), &[]).await;
    assert_eq!(response.status().as_u16(), 200);
    // Event 1 must arrive before the mock is released.
    let mut first = Vec::new();
    while !String::from_utf8_lossy(&first).contains("Hi ") {
        match tokio::time::timeout(Duration::from_secs(5), response.chunk()).await {
            Ok(Ok(Some(chunk))) => first.extend_from_slice(&chunk),
            other => panic!("event 1 did not arrive: {other:?}"),
        }
    }
    release_tx.send(()).expect("release");
    let mut rest = Vec::new();
    while !String::from_utf8_lossy(&rest).contains("Ana Ruiz") {
        match tokio::time::timeout(Duration::from_secs(5), response.chunk()).await {
            Ok(Ok(Some(chunk))) => rest.extend_from_slice(&chunk),
            other => panic!("event 2 did not arrive: {other:?}"),
        }
    }
    let assembled = String::from_utf8_lossy(&first).to_string() + &String::from_utf8_lossy(&rest);
    assert_eq!(delta_content(&assembled), "Hi Ana Ruiz");
    mock.abort();
}
