//! US3: stream failures, limits, disconnect and logs (003 T013–T015).

mod common;

use std::time::{Duration, Instant};

use common::{capture, capture_lock, post_chat, Reply};
use serde_json::{json, Value};

fn stream_body(content: &str) -> Value {
    json!({
        "model": "deepseek-chat", "stream": true,
        "messages": [{"role": "user", "content": content}],
        "x-opp": {"entities": [{"type": "EMPLOYEE", "value": "Ana Ruiz"}]}
    })
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn non_sse_2xx_is_invalid() {
    let _guard = capture_lock();
    let capture = capture();
    capture.clear();
    let pair = common::start_pair(Reply::json(r#"{"choices":[]}"#)).await;
    let response = post_chat(&pair.server, stream_body("hello"), &[]).await;
    assert_eq!(response.status().as_u16(), 502);
    let bytes = response.bytes().await.expect("body");
    let value: Value = serde_json::from_slice(&bytes).expect("json");
    assert_eq!(value["error"]["code"], "upstream_invalid_response");
    let lines = capture.emitted();
    assert_eq!(lines.len(), 1, "{lines:?}");
    let line: Value = serde_json::from_str(&lines[0]).expect("line");
    assert_eq!(line["status"], 502);
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn timeout_before_first_event_is_504() {
    let _guard = capture_lock();
    let capture = capture();
    capture.clear();
    let mut reply = Reply::json("{}");
    reply.hold = true;
    let settings = opp_server::Settings {
        upstream_timeout: Duration::from_secs(1),
        ..opp_server::Settings::default()
    };
    let pair = common::start_pair_with(settings, reply).await;
    let response = post_chat(&pair.server, stream_body("hello"), &[]).await;
    assert_eq!(response.status().as_u16(), 504);
    let bytes = response.bytes().await.expect("body");
    let value: Value = serde_json::from_slice(&bytes).expect("json");
    assert_eq!(value["error"]["code"], "upstream_timeout");
    let lines = capture.emitted();
    assert_eq!(lines.len(), 1, "{lines:?}");
    let line: Value = serde_json::from_str(&lines[0]).expect("line");
    assert_eq!(line["status"], 504);
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn success_logs_one_line_without_payload() {
    let _guard = capture_lock();
    let capture = capture();
    capture.clear();
    let reply = Reply::sse_from_body(|value: &Value| {
        let content = value["messages"][0]["content"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        vec![
            format!(
                "data: {}\n\n",
                json!({"id":"c","object":"chat.completion.chunk","created":1,"model":"m","choices":[{"index":0,"delta":{"content":content},"finish_reason":null}]})
            ),
            "data: [DONE]\n\n".to_string(),
        ]
    });
    let pair = common::start_pair(reply).await;
    let mut response = post_chat(&pair.server, stream_body("Hi Ana Ruiz"), &[]).await;
    assert_eq!(response.status().as_u16(), 200);
    let mut bytes = Vec::new();
    while let Ok(Some(chunk)) = response.chunk().await {
        bytes.extend_from_slice(&chunk);
        if String::from_utf8_lossy(&bytes).contains("data: [DONE]") {
            break;
        }
    }
    let stream = String::from_utf8(bytes).expect("utf-8");
    assert!(stream.contains("Hi Ana Ruiz"), "{stream}");
    let lines = capture.emitted();
    assert_eq!(lines.len(), 1, "{lines:?}");
    let line: Value = serde_json::from_str(&lines[0]).expect("line");
    assert_eq!(line["status"], 200);
    let text = lines[0].to_lowercase();
    assert!(!text.contains("ana ruiz"), "{lines:?}");
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn disconnect_mid_stream_cancels_upstream_and_logs_499() {
    use std::sync::mpsc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let _guard = capture_lock();
    let capture = capture();
    capture.clear();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let (closed_tx, closed_rx) = mpsc::channel::<()>();
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.expect("accept");
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 1024];
        loop {
            let read = stream.read(&mut chunk).await.unwrap_or(0);
            if read == 0 {
                break;
            }
            buffer.extend_from_slice(&chunk[..read]);
            if buffer.windows(4).any(|window| window == b"\r\n\r\n") {
                break;
            }
        }
        let event = "data: {\"id\":\"c\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hi\"},\"finish_reason\":null}]}\n\n";
        let _ = stream
            .write_all(
                format!("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\n{event}")
                    .as_bytes(),
            )
            .await;
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match tokio::time::timeout(Duration::from_millis(200), stream.read(&mut chunk)).await {
                Ok(Ok(0)) => {
                    let _ = closed_tx.send(());
                    return;
                }
                Ok(Ok(_)) => continue,
                _ => {}
            }
            if Instant::now() >= deadline {
                return;
            }
        }
    });
    let settings = opp_server::Settings {
        upstream_base_url: format!("http://127.0.0.1:{port}"),
        bind: "127.0.0.1:0".parse().expect("bind"),
        ..opp_server::Settings::default()
    };
    let server = opp_server::start(settings).await.expect("start");
    let mut client = tokio::net::TcpStream::connect(server.addr)
        .await
        .expect("connect");
    let body = serde_json::to_string(&stream_body("hi")).expect("body");
    let request = format!("POST /v1/chat/completions HTTP/1.1\r\nHost: opp\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
    client.write_all(request.as_bytes()).await.expect("write");
    let mut received = Vec::new();
    let mut chunk = [0u8; 1024];
    while !String::from_utf8_lossy(&received).contains("hi") {
        let read = tokio::time::timeout(Duration::from_secs(5), client.read(&mut chunk))
            .await
            .expect("event 1")
            .expect("read");
        assert!(read > 0, "connection closed before the first event");
        received.extend_from_slice(&chunk[..read]);
    }
    drop(client);
    let closed =
        tokio::task::spawn_blocking(move || closed_rx.recv_timeout(Duration::from_secs(5)))
            .await
            .expect("join");
    assert!(closed.is_ok(), "the mock did not see its connection close");
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let lines = capture.emitted();
        if lines.iter().any(|line| line.contains("\"status\":499")) {
            break;
        }
        assert!(Instant::now() < deadline, "no 499 line: {lines:?}");
        tokio::task::yield_now().await;
    }
}

async fn raw_mock(stream_once: bool, hold_after: bool) -> u16 {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = listener.local_addr().expect("addr").port();
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.expect("accept");
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 1024];
        loop {
            let read = stream.read(&mut chunk).await.unwrap_or(0);
            if read == 0 {
                break;
            }
            buffer.extend_from_slice(&chunk[..read]);
            if buffer.windows(4).any(|window| window == b"\r\n\r\n") {
                break;
            }
        }
        let event = "data: {\"id\":\"c\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"first\"},\"finish_reason\":null}]}\n\n";
        let _ = stream
            .write_all(
                format!("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\n{event}")
                    .as_bytes(),
            )
            .await;
        if stream_once {
            drop(stream);
            return;
        }
        if hold_after {
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    });
    port
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn close_after_event_one_logs_502() {
    let _guard = capture_lock();
    let capture = capture();
    capture.clear();
    let port = raw_mock(true, false).await;
    let settings = opp_server::Settings {
        upstream_base_url: format!("http://127.0.0.1:{port}"),
        bind: "127.0.0.1:0".parse().expect("bind"),
        ..opp_server::Settings::default()
    };
    let server = opp_server::start(settings).await.expect("start");
    let mut response = post_chat(&server, stream_body("hello"), &[]).await;
    assert_eq!(response.status().as_u16(), 200);
    let mut bytes = Vec::new();
    while let Ok(Some(chunk)) = response.chunk().await {
        bytes.extend_from_slice(&chunk);
    }
    let stream = String::from_utf8_lossy(&bytes).to_string();
    assert!(stream.contains("first"), "{stream}");
    assert!(
        !stream.contains("\"error\""),
        "an error event was added: {stream}"
    );
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(line) = capture.emitted().into_iter().next() {
            let value: Value = serde_json::from_str(&line).expect("line");
            assert_eq!(value["status"], 502);
            break;
        }
        assert!(Instant::now() < deadline, "no log line");
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn timeout_after_event_one_logs_504() {
    let _guard = capture_lock();
    let capture = capture();
    capture.clear();
    let port = raw_mock(false, true).await;
    let settings = opp_server::Settings {
        upstream_base_url: format!("http://127.0.0.1:{port}"),
        bind: "127.0.0.1:0".parse().expect("bind"),
        upstream_timeout: Duration::from_secs(1),
        ..opp_server::Settings::default()
    };
    let server = opp_server::start(settings).await.expect("start");
    let mut response = post_chat(&server, stream_body("hello"), &[]).await;
    let mut bytes = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match tokio::time::timeout(Duration::from_secs(5), response.chunk()).await {
            Ok(Ok(Some(chunk))) => bytes.extend_from_slice(&chunk),
            Ok(Ok(None)) | Ok(Err(_)) => break,
            Err(_) => panic!("the stream did not end"),
        }
        if Instant::now() >= deadline {
            panic!("the stream did not end");
        }
    }
    assert!(!String::from_utf8_lossy(&bytes).contains("\"error\""));
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let lines = capture.emitted();
        if let Some(line) = lines.into_iter().next() {
            let value: Value = serde_json::from_str(&line).expect("line");
            assert_eq!(value["status"], 504);
            break;
        }
        assert!(Instant::now() < deadline, "no log line");
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn oversized_event_after_event_one_logs_502() {
    let _guard = capture_lock();
    let capture = capture();
    capture.clear();
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = listener.local_addr().expect("addr").port();
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.expect("accept");
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 1024];
        loop {
            let read = stream.read(&mut chunk).await.unwrap_or(0);
            if read == 0 {
                break;
            }
            buffer.extend_from_slice(&chunk[..read]);
            if buffer.windows(4).any(|window| window == b"\r\n\r\n") {
                break;
            }
        }
        let first = "data: {\"id\":\"c\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"first\"},\"finish_reason\":null}]}\n\n";
        let _ = stream
            .write_all(
                format!("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\n{first}")
                    .as_bytes(),
            )
            .await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        let huge = format!("data: {}\n\n", "x".repeat(300));
        let _ = stream.write_all(huge.as_bytes()).await;
    });
    let settings = opp_server::Settings {
        upstream_base_url: format!("http://127.0.0.1:{port}"),
        bind: "127.0.0.1:0".parse().expect("bind"),
        max_upstream_body_bytes: 256,
        ..opp_server::Settings::default()
    };
    let server = opp_server::start(settings).await.expect("start");
    let mut response = post_chat(&server, stream_body("hello"), &[]).await;
    let mut bytes = Vec::new();
    while let Ok(Some(chunk)) = response.chunk().await {
        bytes.extend_from_slice(&chunk);
    }
    let stream = String::from_utf8_lossy(&bytes).to_string();
    assert!(stream.contains("first"), "{stream}");
    assert!(!stream.contains("\"error\""), "{stream}");
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let lines = capture.emitted();
        if let Some(line) = lines.into_iter().next() {
            let value: Value = serde_json::from_str(&line).expect("line");
            assert_eq!(value["status"], 502);
            break;
        }
        assert!(Instant::now() < deadline, "no log line");
        tokio::task::yield_now().await;
    }
}
