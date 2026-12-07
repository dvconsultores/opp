//! 005 T004/T004b: audio relay, two mocks, and the no-audio-in-logs leak test.

mod common;

use std::time::Duration;

use common::{capture, capture_lock, MockUpstream, Reply};
use opp_server::{RunningServer, Settings};
use serde_json::Value;

const CONTENT_TYPE: &str = "multipart/form-data; boundary=opp-boundary-xyz";

fn audio_body(pattern: &[u8], prompt: &str) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(
        b"--opp-boundary-xyz\r\nContent-Disposition: form-data; name=\"model\"\r\n\r\nwhisper-1\r\n",
    );
    body.extend_from_slice(
        format!(
            "--opp-boundary-xyz\r\nContent-Disposition: form-data; name=\"prompt\"\r\n\r\n{prompt}\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(
        b"--opp-boundary-xyz\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.wav\"\r\nContent-Type: audio/wav\r\n\r\n",
    );
    body.extend_from_slice(pattern);
    body.extend_from_slice(b"\r\n--opp-boundary-xyz--\r\n");
    body
}

async fn start_pair_audio(
    transcript_reply: Reply,
    settings: impl FnOnce(&mut Settings),
) -> (MockUpstream, MockUpstream, RunningServer) {
    let chat = MockUpstream::start(Reply::json(r#"{"choices":[]}"#)).await;
    let transcription = MockUpstream::start(transcript_reply).await;
    let mut config = Settings {
        upstream_base_url: chat.url.clone(),
        transcription_base_url: Some(transcription.url.clone()),
        bind: "127.0.0.1:0".parse().expect("bind"),
        ..Settings::default()
    };
    settings(&mut config);
    let server = opp_server::start(config).await.expect("start");
    (chat, transcription, server)
}

async fn post_audio(
    server: &RunningServer,
    body: Vec<u8>,
    headers: &[(&str, &str)],
) -> reqwest::Response {
    let mut request = common::client()
        .post(common::url(server, "/v1/audio/transcriptions"))
        .header("content-type", CONTENT_TYPE);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    request.body(body).send().await.expect("send")
}

fn assert_chat_zero(chat: &MockUpstream) {
    assert!(
        chat.captured().is_empty(),
        "the chat upstream received an audio request"
    );
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn not_configured_503_and_zero_requests() {
    let _guard = capture_lock();
    let _capture = capture();
    _capture.clear();
    let chat = MockUpstream::start(Reply::json("{}")).await;
    let transcription = MockUpstream::start(Reply::json("{}")).await;
    let settings = Settings {
        upstream_base_url: chat.url.clone(),
        bind: "127.0.0.1:0".parse().expect("bind"),
        ..Settings::default()
    };
    let server = opp_server::start(settings).await.expect("start");
    let response = post_audio(&server, audio_body(b"RIFF", "p"), &[]).await;
    assert_eq!(response.status().as_u16(), 503);
    let bytes = response.bytes().await.expect("body");
    let value: Value = serde_json::from_slice(&bytes).expect("json");
    assert_eq!(value["error"]["code"], "transcription_not_configured");
    assert!(chat.captured().is_empty());
    assert!(transcription.captured().is_empty());
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn invalid_content_type_400() {
    let _guard = capture_lock();
    let _capture = capture();
    _capture.clear();
    let (chat, transcription, server) = start_pair_audio(Reply::json("{}"), |_| {}).await;
    let response = common::client()
        .post(common::url(&server, "/v1/audio/transcriptions"))
        .header("content-type", "application/json")
        .body(audio_body(b"RIFF", "p"))
        .send()
        .await
        .expect("send");
    assert_eq!(response.status().as_u16(), 400);
    let bytes = response.bytes().await.expect("body");
    let value: Value = serde_json::from_slice(&bytes).expect("json");
    assert_eq!(value["error"]["code"], "invalid_audio_request");
    assert_chat_zero(&chat);
    assert!(transcription.captured().is_empty());
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn audio_bytes_forwarded_unchanged() {
    let _guard = capture_lock();
    let _capture = capture();
    _capture.clear();
    let reply = Reply {
        content_type: Some("application/json".to_string()),
        ..Reply::json(r#"{"text":"hi"}"#)
    };
    let (chat, transcription, server) = start_pair_audio(reply, |_| {}).await;
    let body = audio_body(b"RIFF-DISTINCT-AUDIO-PATTERN-0001", "prompt");
    let response = post_audio(&server, body.clone(), &[]).await;
    assert_eq!(response.status().as_u16(), 200);
    let captured = transcription.captured();
    assert_eq!(captured.len(), 1);
    assert_eq!(captured[0].body, body);
    assert_eq!(captured[0].header("content-type"), Some(CONTENT_TYPE));
    assert_chat_zero(&chat);
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn chat_key_never_reaches_transcription() {
    let _guard = capture_lock();
    let _capture = capture();
    _capture.clear();
    let (chat, transcription, server) =
        start_pair_audio(Reply::json(r#"{"text":"hi"}"#), |_| {}).await;
    let response = post_audio(
        &server,
        audio_body(b"RIFF", "p"),
        &[
            ("authorization", "Bearer chat-key-test"),
            ("x-opp-transcription-authorization", "Bearer stt-key-test"),
        ],
    )
    .await;
    assert_eq!(response.status().as_u16(), 200);
    let captured = transcription.captured();
    assert_eq!(
        captured[0].header("authorization"),
        Some("Bearer stt-key-test")
    );
    assert!(!captured[0].contains_ci("chat-key-test"));
    assert_chat_zero(&chat);

    let response = post_audio(
        &server,
        audio_body(b"RIFF", "p"),
        &[("authorization", "Bearer chat-key-test")],
    )
    .await;
    assert_eq!(response.status().as_u16(), 200);
    let captured = transcription.captured();
    assert_eq!(captured[1].header("authorization"), None);
    assert!(!captured[1].contains_ci("chat-key-test"));
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn size_limit_at_and_one_over() {
    let _guard = capture_lock();
    let _capture = capture();
    _capture.clear();
    let (chat, transcription, server) =
        start_pair_audio(Reply::json(r#"{"text":"hi"}"#), |settings| {
            settings.max_audio_bytes = 400;
        })
        .await;
    let base = audio_body(b"", "p").len();
    assert!(base < 400);
    let at_limit = audio_body(&vec![b'A'; 400 - base], "p");
    assert_eq!(at_limit.len(), 400);
    let response = post_audio(&server, at_limit, &[]).await;
    assert_eq!(response.status().as_u16(), 200);
    assert_eq!(transcription.captured().len(), 1);

    let over = audio_body(&vec![b'A'; 401 - base], "p");
    let response = post_audio(&server, over, &[]).await;
    assert_eq!(response.status().as_u16(), 413);
    let bytes = response.bytes().await.expect("body");
    let value: Value = serde_json::from_slice(&bytes).expect("json");
    assert_eq!(value["error"]["code"], "audio_too_large");
    assert_eq!(transcription.captured().len(), 1);
    assert_chat_zero(&chat);
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn timeout_is_504() {
    let _guard = capture_lock();
    let _capture = capture();
    _capture.clear();
    let mut reply = Reply::json("{}");
    reply.hold = true;
    let (chat, transcription, server) = start_pair_audio(reply, |settings| {
        settings.transcription_timeout = Duration::from_secs(1);
    })
    .await;
    let response = post_audio(&server, audio_body(b"RIFF", "p"), &[]).await;
    assert_eq!(response.status().as_u16(), 504);
    assert_chat_zero(&chat);
    assert_eq!(transcription.captured().len(), 1);
    transcription.release();
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn no_audio_or_transcript_in_logs() {
    let _guard = capture_lock();
    let logs = capture();
    logs.clear();
    let mut reply = Reply::json(r#"{"text":"TRANSCRIPT-SECRET-TEXT"}"#);
    reply.content_type = Some("text/plain".to_string());
    reply.body = b"TRANSCRIPT-SECRET-TEXT".to_vec();
    let (chat, _transcription, server) = start_pair_audio(reply, |_| {}).await;
    let pattern = b"RIFF-DISTINCT-AUDIO-PATTERN-0001";
    let prompt = "PROMPT-SECRET-VALUE";
    let body = audio_body(pattern, prompt);
    let response = post_audio(
        &server,
        body,
        &[
            ("authorization", "Bearer chat-key-test"),
            ("x-opp-transcription-authorization", "Bearer stt-key-test"),
        ],
    )
    .await;
    assert_eq!(response.status().as_u16(), 200);
    let lines = logs.emitted();
    assert_eq!(lines.len(), 1, "{lines:?}");
    let text = lines[0].clone();
    for leaked in [
        "RIFF-DISTINCT-AUDIO-PATTERN",
        "TRANSCRIPT-SECRET-TEXT",
        "PROMPT-SECRET-VALUE",
        "chat-key-test",
        "stt-key-test",
    ] {
        assert!(!text.contains(leaked), "{leaked} reached the log: {text}");
    }
    let value: Value = serde_json::from_str(&text).expect("line");
    for key in ["messages", "entities", "blocks", "fields", "rows"] {
        assert!(value.get(key).is_none(), "counts leaked: {text}");
    }
    assert!(value.get("upstream_host").is_some());
    assert_chat_zero(&chat);
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn disconnect_mid_transcription_cancels_upstream() {
    use std::time::Instant;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let _guard = capture_lock();
    let logs = capture();
    logs.clear();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let (closed_tx, closed_rx) = std::sync::mpsc::channel::<()>();
    let (started_tx, started_rx) = std::sync::mpsc::channel::<()>();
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
        let _ = started_tx.send(());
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
    let settings = Settings {
        upstream_base_url: "http://127.0.0.1:1".to_string(),
        transcription_base_url: Some(format!("http://127.0.0.1:{port}")),
        bind: "127.0.0.1:0".parse().expect("bind"),
        ..Settings::default()
    };
    let server = opp_server::start(settings).await.expect("start");
    let mut client = tokio::net::TcpStream::connect(server.addr)
        .await
        .expect("connect");
    let body = audio_body(b"RIFF", "p");
    let request = format!(
        "POST /v1/audio/transcriptions HTTP/1.1\r\nHost: opp\r\nContent-Type: {CONTENT_TYPE}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let mut request = request.into_bytes();
    request.extend_from_slice(&body);
    client.write_all(&request).await.expect("write");
    // Wait until the transcription mock has the request, then disconnect.
    let started =
        tokio::task::spawn_blocking(move || started_rx.recv_timeout(Duration::from_secs(5)))
            .await
            .expect("join");
    assert!(started.is_ok(), "the transcription mock was not reached");
    drop(client);
    let closed =
        tokio::task::spawn_blocking(move || closed_rx.recv_timeout(Duration::from_secs(5)))
            .await
            .expect("join");
    assert!(closed.is_ok(), "the transcription mock did not see a close");
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let lines = logs.emitted();
        if lines.iter().any(|line| line.contains("\"status\":499")) {
            break;
        }
        assert!(Instant::now() < deadline, "no 499 line: {lines:?}");
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn multipart_content_type_is_case_insensitive() {
    let _guard = capture_lock();
    let (chat, transcription, server) =
        start_pair_audio(Reply::json(r#"{"text":"hi"}"#), |_| {}).await;
    let mut request = common::client()
        .post(common::url(&server, "/v1/audio/transcriptions"))
        .header(
            "content-type",
            "Multipart/Form-Data; boundary=opp-boundary-xyz",
        )
        .body(audio_body(b"RIFF", "p"));
    let response = request.send().await.expect("send");
    assert_eq!(response.status().as_u16(), 200);
    assert_eq!(transcription.captured().len(), 1);
    assert_chat_zero(&chat);
    let _ = request;
}
