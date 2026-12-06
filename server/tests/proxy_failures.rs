//! US2 and US3: rejections never forward, upstream failures are classified (T012, T014).

mod common;

use std::time::Duration;

use common::{post_chat, post_raw, response_json, start_pair_with, Reply};
use opp_server::Settings;
use serde_json::json;

fn body() -> serde_json::Value {
    json!({"model": "deepseek-chat", "messages": [{"role": "user", "content": "hello"}]})
}

fn assert_fixed(value: &serde_json::Value, code: &str) {
    assert_eq!(value["error"]["type"], "opp_error");
    assert_eq!(value["error"]["code"], code, "{value}");
}

fn assert_no_echo(value: &serde_json::Value) {
    let text = value.to_string().to_lowercase();
    assert!(!text.contains("hello"), "the error echoed input: {text}");
}

#[tokio::test]
async fn streaming_rejected() {
    let pair = common::start_pair(Reply::json(r#"{"choices":[]}"#)).await;
    let mut body = body();
    body["stream"] = json!(true);
    let response = post_chat(&pair.server, body, &[]).await;
    assert_eq!(response.status().as_u16(), 400);
    let value = response_json(response).await;
    assert_fixed(&value, "streaming_not_supported");
    assert_no_echo(&value);
    assert!(
        pair.mock.captured().is_empty(),
        "a rejected request was forwarded"
    );
}

#[tokio::test]
async fn invalid_json_rejected() {
    let pair = common::start_pair(Reply::json(r#"{"choices":[]}"#)).await;
    let response = post_raw(&pair.server, b"not json".to_vec(), &[]).await;
    assert_eq!(response.status().as_u16(), 400);
    let value = response_json(response).await;
    assert_fixed(&value, "invalid_json");
    assert!(pair.mock.captured().is_empty());
}

#[tokio::test]
async fn oversized_body_rejected() {
    let settings = Settings {
        max_body_bytes: 64,
        ..Settings::default()
    };
    let pair = start_pair_with(settings, Reply::json(r#"{"choices":[]}"#)).await;
    let bytes = serde_json::to_vec(&body()).expect("serialize");
    assert!(bytes.len() > 64);
    let response = post_raw(&pair.server, bytes, &[]).await;
    assert_eq!(response.status().as_u16(), 413);
    let value = response_json(response).await;
    assert_fixed(&value, "body_too_large");
    assert!(pair.mock.captured().is_empty());
}

#[tokio::test]
async fn body_exactly_at_limit_is_accepted() {
    let bytes = serde_json::to_vec(&body()).expect("serialize");
    let settings = Settings {
        max_body_bytes: bytes.len(),
        ..Settings::default()
    };
    let pair = start_pair_with(settings, Reply::json(r#"{"choices":[]}"#)).await;
    let response = post_raw(&pair.server, bytes, &[]).await;
    assert_eq!(response.status().as_u16(), 200);
    assert_eq!(pair.mock.captured().len(), 1);
}

#[tokio::test]
async fn body_one_byte_over_limit_is_rejected() {
    let mut bytes = serde_json::to_vec(&body()).expect("serialize");
    let settings = Settings {
        max_body_bytes: bytes.len(),
        ..Settings::default()
    };
    let pair = start_pair_with(settings, Reply::json(r#"{"choices":[]}"#)).await;
    bytes.push(b' ');
    let response = post_raw(&pair.server, bytes, &[]).await;
    assert_eq!(response.status().as_u16(), 413);
    let value = response_json(response).await;
    assert_fixed(&value, "body_too_large");
    assert!(pair.mock.captured().is_empty());
}

#[tokio::test]
async fn marker_without_map_rejected() {
    let pair = common::start_pair(Reply::json(r#"{"choices":[]}"#)).await;
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "Rows: {{opp:data:payroll}}"}]
    });
    let response = post_chat(&pair.server, body, &[]).await;
    assert_eq!(response.status().as_u16(), 400);
    let value = response_json(response).await;
    assert_fixed(&value, "unknown_block");
    assert_eq!(value["error"]["position"], "message 1");
    assert!(pair.mock.captured().is_empty());
}

#[tokio::test]
async fn upstream_unreachable() {
    let port = common::free_port();
    let settings = Settings {
        upstream_base_url: format!("http://127.0.0.1:{port}"),
        bind: "127.0.0.1:0".parse().expect("bind"),
        ..Settings::default()
    };
    let server = opp_server::start(settings).await.expect("start");
    let response = post_chat(&server, body(), &[]).await;
    assert_eq!(response.status().as_u16(), 502);
    let value = response_json(response).await;
    assert_fixed(&value, "upstream_unreachable");
    assert_no_echo(&value);
}

#[tokio::test]
async fn upstream_timeout() {
    let mut reply = Reply::json(r#"{"choices":[]}"#);
    reply.hold = true;
    let settings = Settings {
        upstream_timeout: Duration::from_secs(1),
        ..Settings::default()
    };
    let pair = start_pair_with(settings, reply).await;
    let started = std::time::Instant::now();
    let response =
        tokio::time::timeout(Duration::from_secs(5), post_chat(&pair.server, body(), &[]))
            .await
            .expect("the request must not hang");
    assert_eq!(response.status().as_u16(), 504);
    assert!(started.elapsed() < Duration::from_secs(4));
    let value = response_json(response).await;
    assert_fixed(&value, "upstream_timeout");
    assert_no_echo(&value);
    pair.mock.release();
}

#[tokio::test]
async fn upstream_invalid_response() {
    let pair = common::start_pair(Reply::json("not json")).await;
    let response = post_chat(&pair.server, body(), &[]).await;
    assert_eq!(response.status().as_u16(), 502);
    let value = response_json(response).await;
    assert_fixed(&value, "upstream_invalid_response");
}

#[tokio::test]
async fn upstream_body_too_large() {
    let mut reply = Reply::json("{}");
    reply.body = vec![b'x'; 4096];
    let settings = Settings {
        max_upstream_body_bytes: 64,
        ..Settings::default()
    };
    let pair = start_pair_with(settings, reply).await;
    let response = post_chat(&pair.server, body(), &[]).await;
    assert_eq!(response.status().as_u16(), 502);
    let value = response_json(response).await;
    assert_fixed(&value, "upstream_body_too_large");
    assert!(pair.mock.captured().len() <= 1);
}

#[tokio::test]
async fn non_2xx_relayed() {
    let mut reply = Reply::status(429, "rate limited");
    reply.content_type = Some("text/plain".to_string());
    let pair = common::start_pair(reply).await;
    let response = post_chat(&pair.server, body(), &[]).await;
    assert_eq!(response.status().as_u16(), 429);
    assert_eq!(
        response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok()),
        Some("text/plain")
    );
    let bytes = response.bytes().await.expect("body");
    assert_eq!(bytes.as_ref(), b"rate limited");
}

#[tokio::test]
async fn mid_body_close_is_unreachable() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let mock = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.expect("accept");
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 1024];
        loop {
            let read = stream.read(&mut chunk).await.expect("read");
            if read == 0 {
                break;
            }
            buffer.extend_from_slice(&chunk[..read]);
            if buffer.windows(4).any(|window| window == b"\r\n\r\n") {
                break;
            }
        }
        stream
            .write_all(
                b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 100\r\n\r\n{\"choices\":",
            )
            .await
            .expect("write partial");
        drop(stream);
    });
    let settings = Settings {
        upstream_base_url: format!("http://127.0.0.1:{port}"),
        bind: "127.0.0.1:0".parse().expect("bind"),
        ..Settings::default()
    };
    let server = opp_server::start(settings).await.expect("start");
    let response = post_chat(&server, body(), &[]).await;
    assert_eq!(response.status().as_u16(), 502);
    let value = response_json(response).await;
    assert_fixed(&value, "upstream_unreachable");
    let _ = mock.await;
}
