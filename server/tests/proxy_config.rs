//! US4: configuration and startup. G2 lands here now; T016 adds the rest.

mod common;

use std::process::{Command, Stdio};

#[tokio::test]
#[ignore = "enabled by T017"]
async fn proxy_env_vars_are_ignored() {
    let mock = common::MockUpstream::start(common::Reply::json(r#"{"choices":[]}"#)).await;
    let port = free_port();
    let mut child = Command::new(env!("CARGO_BIN_EXE_opp"))
        .env("OPP_BIND", format!("127.0.0.1:{port}"))
        .env("OPP_UPSTREAM_BASE_URL", &mock.url)
        .env("HTTP_PROXY", "http://127.0.0.1:1")
        .env("HTTPS_PROXY", "http://127.0.0.1:1")
        .env("ALL_PROXY", "http://127.0.0.1:1")
        .env("http_proxy", "http://127.0.0.1:1")
        .env("https_proxy", "http://127.0.0.1:1")
        .env("all_proxy", "http://127.0.0.1:1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn opp");
    let addr = format!("127.0.0.1:{port}");
    wait_for_port(&addr).await;

    let body = r#"{"model":"deepseek-chat","messages":[{"role":"user","content":"hello"}]}"#;
    let response = common::client()
        .post(format!("http://{addr}/v1/chat/completions"))
        .header("content-type", "application/json")
        .body(body)
        .send()
        .await
        .expect("send");
    assert_eq!(response.status().as_u16(), 200);
    assert_eq!(
        mock.captured().len(),
        1,
        "a proxy environment variable diverted the upstream call"
    );

    let _ = child.kill();
    let _ = child.wait();
}

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    listener.local_addr().expect("addr").port()
}

async fn wait_for_port(addr: &str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        if tokio::net::TcpStream::connect(addr).await.is_ok() {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "opp did not start on {addr}"
        );
        tokio::task::yield_now().await;
    }
}
