//! US4: configuration and startup (T016), plus G2.

mod common;

use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

struct Opp {
    child: std::process::Child,
    lines: Receiver<String>,
}

impl Opp {
    fn spawn(env: &[(&str, String)]) -> Self {
        use std::io::BufRead;
        let mut command = Command::new(env!("CARGO_BIN_EXE_opp"));
        for (name, value) in env {
            command.env(name, value);
        }
        let mut child = command
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn opp");
        let stdout = child.stdout.take().expect("stdout");
        let (sender, lines) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stdout)
                .lines()
                .map_while(Result::ok)
            {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        Self { child, lines }
    }

    async fn next_line(&self, timeout: Duration) -> Option<String> {
        let deadline = Instant::now() + timeout;
        loop {
            match self.lines.try_recv() {
                Ok(line) => return Some(line),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => return None,
            }
            if Instant::now() >= deadline {
                return None;
            }
            tokio::task::yield_now().await;
        }
    }

    fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[tokio::test]
async fn defaults_apply() {
    let port = free_port();
    let mut opp = Opp::spawn(&[("OPP_BIND", format!("127.0.0.1:{port}"))]);
    let line = opp
        .next_line(Duration::from_secs(5))
        .await
        .expect("startup line");
    let value: serde_json::Value = serde_json::from_str(&line).expect("startup json");
    assert_eq!(value["event"], "startup");
    assert_eq!(value["upstream_host"], "api.deepseek.com");
    assert_eq!(value["log_level"], "info");
    assert!(
        value["bind"]
            .as_str()
            .unwrap_or_default()
            .ends_with(&port.to_string()),
        "{line}"
    );
    opp.kill();
}

#[tokio::test]
async fn invalid_config_exits() {
    let port = free_port();
    let mut child = Command::new(env!("CARGO_BIN_EXE_opp"))
        .env("OPP_BIND", format!("127.0.0.1:{port}"))
        .env("OPP_MAX_BODY_BYTES", "zero")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn opp");
    let mut stderr = child.stderr.take().expect("stderr");
    let status = tokio::task::spawn_blocking(move || {
        use std::io::Read;
        let status = child.wait().expect("wait");
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        (status, text)
    })
    .await
    .expect("join");
    assert_eq!(status.0.code(), Some(2), "stderr: {}", status.1);
    assert!(status.1.contains("OPP_MAX_BODY_BYTES"), "{}", status.1);
    assert!(!status.1.contains("zero"), "the value leaked: {}", status.1);
}

#[tokio::test]
async fn non_loopback_warning() {
    let port = free_port();
    let mut opp = Opp::spawn(&[("OPP_BIND", format!("0.0.0.0:{port}"))]);
    let startup = opp
        .next_line(Duration::from_secs(5))
        .await
        .expect("startup line");
    assert!(startup.contains("\"event\":\"startup\""), "{startup}");
    let warning = opp
        .next_line(Duration::from_secs(5))
        .await
        .expect("warning line");
    assert!(warning.contains("non_loopback_warning"), "{warning}");
    assert!(
        warning.contains("must not be exposed to the public internet"),
        "{warning}"
    );
    opp.kill();
}

#[tokio::test]
async fn sigterm_exits_zero() {
    let opp = Opp::spawn(&[("OPP_BIND", "127.0.0.1:0".to_string())]);
    let startup = opp
        .next_line(Duration::from_secs(5))
        .await
        .expect("startup line");
    assert!(startup.contains("\"event\":\"startup\""), "{startup}");
    let pid = opp.child.id().to_string();
    let kill = Command::new("kill")
        .args(["-TERM", &pid])
        .status()
        .expect("send SIGTERM");
    assert!(kill.success());
    let exit = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::task::spawn_blocking(move || {
            let mut child = opp.child;
            child.wait().ok().and_then(|status| status.code())
        }),
    )
    .await
    .expect("exit within 5 s")
    .expect("join");
    assert_eq!(exit, Some(0), "SIGTERM must exit 0");
}

#[tokio::test]
async fn proxy_env_vars_are_ignored() {
    let mock = common::MockUpstream::start(common::Reply::json(r#"{"choices":[]}"#)).await;
    let port = free_port();
    let mut opp = Opp::spawn(&[
        ("OPP_BIND", format!("127.0.0.1:{port}")),
        ("OPP_UPSTREAM_BASE_URL", mock.url.clone()),
        ("HTTP_PROXY", "http://127.0.0.1:1".to_string()),
        ("HTTPS_PROXY", "http://127.0.0.1:1".to_string()),
        ("ALL_PROXY", "http://127.0.0.1:1".to_string()),
        ("http_proxy", "http://127.0.0.1:1".to_string()),
        ("https_proxy", "http://127.0.0.1:1".to_string()),
        ("all_proxy", "http://127.0.0.1:1".to_string()),
    ]);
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
    opp.kill();
}

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    listener.local_addr().expect("addr").port()
}

async fn wait_for_port(addr: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if tokio::net::TcpStream::connect(addr).await.is_ok() {
            return;
        }
        assert!(Instant::now() < deadline, "opp did not start on {addr}");
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn bind_failure_is_reported() {
    // Occupy a port so OPP cannot bind to it.
    let occupied = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = occupied.local_addr().expect("addr").port();
    let mut child = Command::new(env!("CARGO_BIN_EXE_opp"))
        .env("OPP_BIND", format!("127.0.0.1:{port}"))
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn opp");
    let mut stderr = child.stderr.take().expect("stderr");
    let status = tokio::task::spawn_blocking(move || {
        use std::io::Read;
        let status = child.wait().expect("wait");
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        (status, text)
    })
    .await
    .expect("join");
    drop(occupied);
    assert_eq!(status.0.code(), Some(1), "stderr: {}", status.1);
    assert_eq!(status.1, "opp: cannot listen on OPP_BIND\n", "stderr");
}

#[tokio::test]
async fn sigterm_with_stalled_client_exits_in_time() {
    let opp = Opp::spawn(&[
        ("OPP_BIND", "127.0.0.1:0".to_string()),
        ("OPP_UPSTREAM_TIMEOUT_SECS", "1".to_string()),
        ("OPP_TRANSCRIPTION_TIMEOUT_SECS", "1".to_string()),
    ]);
    let startup = opp
        .next_line(Duration::from_secs(5))
        .await
        .expect("startup line");
    let value: serde_json::Value = serde_json::from_str(&startup).expect("startup json");
    let bind = value["bind"].as_str().expect("bind").to_string();

    // A client that sends headers and half the body, then stalls.
    use tokio::io::AsyncWriteExt;
    let mut stream = tokio::net::TcpStream::connect(&bind)
        .await
        .expect("connect opp");
    let head = "POST /v1/chat/completions HTTP/1.1\r\nHost: opp\r\nContent-Type: application/json\r\nContent-Length: 100\r\n\r\n{\"messages\":";
    stream.write_all(head.as_bytes()).await.expect("write head");

    let pid = opp.child.id().to_string();
    let kill = Command::new("kill")
        .args(["-TERM", &pid])
        .status()
        .expect("send SIGTERM");
    assert!(kill.success());
    let started = Instant::now();
    let exit = tokio::time::timeout(
        Duration::from_secs(8),
        tokio::task::spawn_blocking(move || {
            let mut child = opp.child;
            child.wait().ok().and_then(|status| status.code())
        }),
    )
    .await
    .expect("exit within 1 + 5 + 2 s")
    .expect("join");
    assert_eq!(exit, Some(0));
    assert!(started.elapsed() <= Duration::from_secs(8));
    drop(stream);
}

#[cfg(unix)]
#[tokio::test]
async fn non_utf8_config_value_stops_startup() {
    use std::os::unix::ffi::OsStrExt;

    let unreadable = std::ffi::OsStr::from_bytes(b"\xff\xfe");
    let mut child = Command::new(env!("CARGO_BIN_EXE_opp"))
        .env("OPP_BIND", "127.0.0.1:0")
        .env("OPP_UPSTREAM_BASE_URL", unreadable)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn opp");
    let mut stderr = child.stderr.take().expect("stderr");
    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(status) = child.try_wait().expect("try_wait") {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            panic!("opp kept running: an unreadable value was treated as absent");
        }
        tokio::task::yield_now().await;
    };
    use std::io::Read;
    let mut text = String::new();
    let _ = stderr.read_to_string(&mut text);
    assert_eq!(status.code(), Some(2), "stderr: {text}");
    assert!(text.contains("OPP_UPSTREAM_BASE_URL"), "{text}");
    assert!(text.is_ascii(), "stderr must be valid text: {text}");
    assert!(!text.contains("OPP_BIND"), "{text}");
}

#[tokio::test]
async fn external_transcription_warning_once() {
    let mut opp = Opp::spawn(&[
        ("OPP_BIND", "127.0.0.1:0".to_string()),
        (
            "OPP_TRANSCRIPTION_BASE_URL",
            "https://stt.example.com".to_string(),
        ),
    ]);
    let startup = opp
        .next_line(Duration::from_secs(5))
        .await
        .expect("startup line");
    let value: serde_json::Value = serde_json::from_str(&startup).expect("startup json");
    assert_eq!(value["transcription_host"], "stt.example.com");
    let warning = opp
        .next_line(Duration::from_secs(5))
        .await
        .expect("warning line");
    assert!(warning.contains("external transcription host"), "{warning}");
    assert!(
        warning.contains("unmasked"),
        "the warning must say the audio is unmasked: {warning}"
    );
    assert!(
        opp.next_line(Duration::from_secs(1)).await.is_none(),
        "the warning appeared more than once"
    );
    opp.kill();
}

#[tokio::test]
async fn internal_transcription_has_no_warning() {
    let mut opp = Opp::spawn(&[
        ("OPP_BIND", "127.0.0.1:0".to_string()),
        (
            "OPP_TRANSCRIPTION_BASE_URL",
            "http://127.0.0.1:9".to_string(),
        ),
    ]);
    let startup = opp
        .next_line(Duration::from_secs(5))
        .await
        .expect("startup line");
    let value: serde_json::Value = serde_json::from_str(&startup).expect("startup json");
    assert_eq!(value["transcription_host"], "127.0.0.1");
    assert!(
        opp.next_line(Duration::from_secs(1)).await.is_none(),
        "an internal host must not warn"
    );
    opp.kill();
}

#[tokio::test]
async fn sigterm_with_in_flight_transcription_exits_in_time() {
    let mut reply = common::Reply::json("{}");
    reply.hold = true;
    let mock = common::MockUpstream::start(reply).await;
    let opp = Opp::spawn(&[
        ("OPP_BIND", "127.0.0.1:0".to_string()),
        ("OPP_TRANSCRIPTION_BASE_URL", mock.url.clone()),
        ("OPP_UPSTREAM_TIMEOUT_SECS", "1".to_string()),
        ("OPP_TRANSCRIPTION_TIMEOUT_SECS", "3".to_string()),
    ]);
    let startup = opp
        .next_line(Duration::from_secs(5))
        .await
        .expect("startup line");
    let value: serde_json::Value = serde_json::from_str(&startup).expect("startup json");
    let bind = value["bind"].as_str().expect("bind").to_string();
    let body =
        b"--B\r\nContent-Disposition: form-data; name=\"file\"\r\n\r\nx\r\n--B--\r\n".to_vec();
    let endpoint = format!("http://{bind}/v1/audio/transcriptions");
    let client = common::client();
    let request = tokio::spawn(async move {
        client
            .post(endpoint)
            .header("content-type", "multipart/form-data; boundary=B")
            .body(body)
            .send()
            .await
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while mock.captured().is_empty() {
        assert!(Instant::now() < deadline, "the mock was not reached");
        tokio::task::yield_now().await;
    }
    let pid = opp.child.id().to_string();
    let kill = Command::new("kill")
        .args(["-TERM", &pid])
        .status()
        .expect("SIGTERM");
    assert!(kill.success());
    let started = Instant::now();
    let exit = tokio::time::timeout(
        Duration::from_secs(10),
        tokio::task::spawn_blocking(move || {
            let mut child = opp.child;
            child.wait().ok().and_then(|status| status.code())
        }),
    )
    .await
    .expect("exit within 3 + 5 + 2 s")
    .expect("join");
    assert_eq!(exit, Some(0));
    assert!(started.elapsed() <= Duration::from_secs(10));
    mock.release();
    let _ = request.await;
}
