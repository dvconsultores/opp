//! US6: a client disconnect cancels the upstream call and logs 499 (T022/T023).

mod common;

use std::time::{Duration, Instant};

use common::{capture, capture_lock};
use opp_server::Settings;

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn client_disconnect_cancels_upstream() {
    let _guard = capture_lock();
    let capture = capture();
    capture.clear();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let (connected_tx, connected_rx) = std::sync::mpsc::channel::<()>();
    let (closed_tx, closed_rx) = std::sync::mpsc::channel::<()>();
    let mock = tokio::spawn(async move {
        use tokio::io::AsyncReadExt;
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
        connected_tx.send(()).expect("connected");
        loop {
            let read = stream.read(&mut chunk).await.unwrap_or(0);
            if read == 0 {
                break;
            }
        }
        closed_tx.send(()).expect("closed");
    });

    let settings = Settings {
        upstream_base_url: format!("http://127.0.0.1:{port}"),
        bind: "127.0.0.1:0".parse().expect("bind"),
        ..Settings::default()
    };
    let server = opp_server::start(settings).await.expect("start");

    use tokio::io::AsyncWriteExt;
    let mut client = tokio::net::TcpStream::connect(server.addr)
        .await
        .expect("connect opp");
    let body = r#"{"model":"deepseek-chat","messages":[{"role":"user","content":"hello"}]}"#;
    let request = format!(
        "POST /v1/chat/completions HTTP/1.1\r\nHost: opp\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    client
        .write_all(request.as_bytes())
        .await
        .expect("write request");

    // Wait until OPP reached the mock, then disconnect.
    tokio::task::spawn_blocking(move || connected_rx.recv_timeout(Duration::from_secs(5)))
        .await
        .expect("join")
        .expect("the mock was reached");
    drop(client);

    tokio::task::spawn_blocking(move || closed_rx.recv_timeout(Duration::from_secs(5)))
        .await
        .expect("join")
        .expect("the upstream request was cancelled");

    // One log line, status 499.
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let lines = capture.emitted();
        if lines.iter().any(|line| line.contains("\"status\":499")) {
            break;
        }
        assert!(Instant::now() < deadline, "no 499 line: {lines:?}");
        tokio::task::yield_now().await;
    }
    let _ = mock.await;
}
