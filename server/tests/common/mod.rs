//! Mock upstream and test client shared by the server integration tests (D20, D21).

#![allow(dead_code)]

use std::sync::{Arc, Mutex};

use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri};
use axum::response::Response;
use axum::Router;

/// One request as the mock upstream received it.
#[derive(Clone, Debug)]
pub struct Captured {
    /// Request method.
    pub method: String,
    /// Request target (path and query).
    pub uri: String,
    /// Every header, lowercased names, as received.
    pub headers: Vec<(String, String)>,
    /// Request body bytes as received.
    pub body: Vec<u8>,
}

impl Captured {
    /// The value of a header, if present.
    pub fn header(&self, name: &str) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        self.headers
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| v.as_str())
    }

    /// True when `needle` appears anywhere in the request line, a header name, a
    /// header value or the body, ignoring letter case.
    pub fn contains_ci(&self, needle: &str) -> bool {
        let needle = needle.to_lowercase();
        if self.method.to_lowercase().contains(&needle) || self.uri.to_lowercase().contains(&needle)
        {
            return true;
        }
        for (name, value) in &self.headers {
            if name.to_lowercase().contains(&needle) || value.to_lowercase().contains(&needle) {
                return true;
            }
        }
        String::from_utf8_lossy(&self.body)
            .to_lowercase()
            .contains(&needle)
    }
}

/// What the mock should answer.
#[derive(Clone)]
pub struct Reply {
    /// Status code.
    pub status: u16,
    /// Body bytes.
    pub body: Vec<u8>,
    /// Optional `Content-Type`.
    pub content_type: Option<String>,
    /// Extra response headers.
    pub extra_headers: Vec<(String, String)>,
    /// When true, the masked last user message is echoed as the assistant content.
    pub echo_masked_message: bool,
    /// When true, the mock holds the reply until `MockUpstream::release` (D20).
    pub hold: bool,
}

impl Default for Reply {
    fn default() -> Self {
        Self {
            status: 200,
            body: br#"{"choices":[]}"#.to_vec(),
            content_type: Some("application/json".to_string()),
            extra_headers: Vec::new(),
            echo_masked_message: false,
            hold: false,
        }
    }
}

impl Reply {
    /// A 200 reply with a JSON body.
    pub fn json(body: &str) -> Self {
        Self {
            body: body.as_bytes().to_vec(),
            ..Self::default()
        }
    }

    /// A reply that echoes the masked user message back (D20 concurrency).
    pub fn echo() -> Self {
        Self {
            echo_masked_message: true,
            ..Self::default()
        }
    }

    /// A reply with a given status and body.
    pub fn status(code: u16, body: &str) -> Self {
        Self {
            status: code,
            body: body.as_bytes().to_vec(),
            ..Self::default()
        }
    }
}

/// Mock upstream state.
#[derive(Clone)]
pub struct MockState {
    /// Requests received so far.
    pub captured: Arc<Mutex<Vec<Captured>>>,
    /// Current reply script.
    pub reply: Arc<Mutex<Reply>>,
    /// Set by `MockUpstream::release`; held replies proceed once true.
    pub released: Arc<std::sync::atomic::AtomicBool>,
}

impl Default for MockState {
    fn default() -> Self {
        Self {
            captured: Arc::new(Mutex::new(Vec::new())),
            reply: Arc::new(Mutex::new(Reply::default())),
            released: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }
}

/// A local mock upstream (D20).
pub struct MockUpstream {
    /// Base URL, for `OPP_UPSTREAM_BASE_URL`.
    pub url: String,
    /// Shared state, for assertions.
    pub state: MockState,
    handle: tokio::task::JoinHandle<()>,
}

impl MockUpstream {
    /// Starts the mock on `127.0.0.1:0`.
    pub async fn start(reply: Reply) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("mock bind");
        let addr = listener.local_addr().expect("mock addr");
        let state = MockState {
            reply: Arc::new(Mutex::new(reply)),
            ..MockState::default()
        };
        let router = Router::new().fallback(handle).with_state(state.clone());
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        Self {
            url: format!("http://127.0.0.1:{}", addr.port()),
            state,
            handle,
        }
    }

    /// Everything received so far.
    pub fn captured(&self) -> Vec<Captured> {
        self.state.captured.lock().expect("captured").clone()
    }

    /// Replaces the reply script.
    pub fn set_reply(&self, reply: Reply) {
        *self.state.reply.lock().expect("reply") = reply;
    }

    /// Stops the mock.
    pub fn abort(&self) {
        self.handle.abort();
    }

    /// Lets every held reply proceed.
    pub fn release(&self) {
        self.state
            .released
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Waits (bounded by `timeout`) until `count` requests were captured.
    pub async fn wait_for_captured(&self, count: usize, timeout: std::time::Duration) -> bool {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            if self.captured().len() >= count {
                return true;
            }
            if std::time::Instant::now() >= deadline {
                return false;
            }
            tokio::task::yield_now().await;
        }
    }
}

async fn handle(
    State(state): State<MockState>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let captured = Captured {
        method: method.to_string(),
        uri: uri.to_string(),
        headers: headers
            .iter()
            .map(|(name, value)| {
                (
                    name.as_str().to_string(),
                    String::from_utf8_lossy(value.as_bytes()).to_string(),
                )
            })
            .collect(),
        body: body.to_vec(),
    };
    state
        .captured
        .lock()
        .expect("captured")
        .push(captured.clone());
    let reply = state.reply.lock().expect("reply").clone();
    if reply.hold {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !state.released.load(std::sync::atomic::Ordering::SeqCst) {
            if std::time::Instant::now() >= deadline {
                break;
            }
            tokio::task::yield_now().await;
        }
    }
    let body = if reply.echo_masked_message {
        echo_masked_message(&captured.body)
    } else {
        reply.body
    };
    let mut response = Response::new(Body::from(body));
    *response.status_mut() = StatusCode::from_u16(reply.status).unwrap_or(StatusCode::OK);
    if let Some(content_type) = reply.content_type {
        if let Ok(value) = HeaderValue::try_from(content_type.as_str()) {
            response
                .headers_mut()
                .insert(axum::http::header::CONTENT_TYPE, value);
        }
    }
    for (name, value) in reply.extra_headers {
        if let (Ok(name), Ok(value)) = (
            HeaderName::try_from(name.as_str()),
            HeaderValue::try_from(value.as_str()),
        ) {
            response.headers_mut().insert(name, value);
        }
    }
    response
}

fn echo_masked_message(body: &[u8]) -> Vec<u8> {
    let value: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
    let content = value
        .get("messages")
        .and_then(|messages| messages.as_array())
        .and_then(|messages| messages.last())
        .and_then(|message| message.get("content"))
        .and_then(|content| content.as_str())
        .unwrap_or_default();
    serde_json::json!({"choices": [{"message": {"role": "assistant", "content": content}}]})
        .to_string()
        .into_bytes()
}

/// A plain test client.
pub fn client() -> reqwest::Client {
    reqwest::Client::new()
}

/// A URL for OPP itself.
pub fn url(server: &opp_server::RunningServer, path: &str) -> String {
    format!("http://{}{}", server.addr, path)
}

/// OPP plus its mock upstream.
pub struct TestServer {
    /// The mock upstream.
    pub mock: MockUpstream,
    /// OPP itself.
    pub server: opp_server::RunningServer,
}

/// Starts a mock upstream and OPP pointed at it, both on `127.0.0.1:0`.
pub async fn start_pair(reply: Reply) -> TestServer {
    let mock = MockUpstream::start(reply).await;
    let settings = opp_server::Settings {
        upstream_base_url: mock.url.clone(),
        bind: "127.0.0.1:0".parse().expect("bind"),
        ..opp_server::Settings::default()
    };
    let server = opp_server::start(settings).await.expect("start opp");
    TestServer { mock, server }
}

/// Sends a chat body to OPP with optional extra headers.
pub async fn post_chat(
    server: &opp_server::RunningServer,
    body: serde_json::Value,
    headers: &[(&str, &str)],
) -> reqwest::Response {
    let payload = serde_json::to_vec(&body).expect("serialize body");
    let mut request = client()
        .post(url(server, "/v1/chat/completions"))
        .header("content-type", "application/json")
        .body(payload);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    request.send().await.expect("send to opp")
}

/// Sends raw bytes to the chat endpoint.
pub async fn post_raw(
    server: &opp_server::RunningServer,
    body: Vec<u8>,
    headers: &[(&str, &str)],
) -> reqwest::Response {
    let mut request = client()
        .post(url(server, "/v1/chat/completions"))
        .header("content-type", "application/json")
        .body(body);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    request.send().await.expect("send to opp")
}

/// Sends a chat request over a raw TCP socket with no `Accept` header, and returns the
/// status line of OPP's reply. The connection is closed after the reply (`Connection:
/// close`), which OPP drops.
pub async fn post_without_accept(server: &opp_server::RunningServer, body: &str) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::TcpStream::connect(server.addr)
        .await
        .expect("connect opp");
    let request = format!(
        "POST /v1/chat/completions HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nAuthorization: Bearer t\r\nConnection: close\r\n\r\n{}",
        server.addr,
        body.len(),
        body
    );
    stream
        .write_all(request.as_bytes())
        .await
        .expect("write request");
    let mut response = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        let read = stream.read(&mut chunk).await.expect("read response");
        if read == 0 {
            break;
        }
        response.extend_from_slice(&chunk[..read]);
        if response.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
    }
    String::from_utf8_lossy(&response).to_string()
}

/// The outbound body the mock received, as JSON.
pub fn captured_json(captured: &Captured) -> serde_json::Value {
    serde_json::from_slice(&captured.body).expect("outbound body is JSON")
}

/// The assistant content of a chat response.
pub fn assistant_content(response: &serde_json::Value) -> &str {
    response["choices"][0]["message"]["content"]
        .as_str()
        .expect("assistant content")
}

/// Starts a mock upstream and OPP with custom settings (upstream and bind overridden).
pub async fn start_pair_with(mut settings: opp_server::Settings, reply: Reply) -> TestServer {
    let mock = MockUpstream::start(reply).await;
    settings.upstream_base_url = mock.url.clone();
    settings.bind = "127.0.0.1:0".parse().expect("bind");
    let server = opp_server::start(settings).await.expect("start opp");
    TestServer { mock, server }
}

/// A response body parsed as JSON.
pub async fn response_json(response: reqwest::Response) -> serde_json::Value {
    let bytes = response.bytes().await.expect("response bytes");
    serde_json::from_slice(&bytes).expect("response json")
}

/// A port that was free a moment ago (used to point OPP at a closed port).
pub fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    listener.local_addr().expect("addr").port()
}
