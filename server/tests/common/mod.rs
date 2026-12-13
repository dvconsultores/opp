//! Mock upstream and test client shared by the server integration tests (D20, D21).

#![allow(dead_code)]

use std::sync::{Arc, Mutex};

use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri};
use axum::response::Response;
use axum::Router;

/// Builder for scripted SSE events from the captured request body.
pub type SseBuilder = Arc<dyn Fn(&serde_json::Value) -> Vec<String> + Send + Sync>;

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
    /// Scripted SSE chunks; when set, the mock streams them with `text/event-stream`.
    pub sse: Option<Vec<Vec<u8>>>,
    /// Split positions for the captured masked user message, streamed as deltas.
    pub sse_split: Option<Vec<usize>>,
    /// Events built from the captured request body (raw SSE text chunks).
    pub sse_from_body: Option<SseBuilder>,
    /// Raw events appended after `sse_split`, before `[DONE]`.
    pub sse_after: Option<Vec<String>>,
    /// Whether `sse_split` appends `[DONE]`.
    pub sse_done: bool,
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
            sse: None,
            sse_split: None,
            sse_from_body: None,
            sse_after: None,
            sse_done: true,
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

    /// A reply that streams the captured masked user message split at `positions`.
    pub fn sse_split(positions: Vec<usize>) -> Self {
        Self {
            content_type: Some("text/event-stream".to_string()),
            sse_split: Some(positions),
            ..Self::default()
        }
    }

    /// A reply whose events are built from the captured request body.
    pub fn sse_from_body(
        build: impl Fn(&serde_json::Value) -> Vec<String> + Send + Sync + 'static,
    ) -> Self {
        Self {
            content_type: Some("text/event-stream".to_string()),
            sse_from_body: Some(Arc::new(build)),
            ..Self::default()
        }
    }

    /// A reply that streams the given complete SSE events (raw text, e.g. "data: x\n\n").
    pub fn sse(events: &[&str]) -> Self {
        Self {
            content_type: Some("text/event-stream".to_string()),
            sse: Some(
                events
                    .iter()
                    .map(|event| event.as_bytes().to_vec())
                    .collect(),
            ),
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
    if let Some(positions) = reply.sse_split.clone() {
        let value: serde_json::Value = serde_json::from_slice(&captured.body).unwrap_or_default();
        let content = value["messages"]
            .as_array()
            .and_then(|messages| messages.last())
            .and_then(|message| message["content"].as_str())
            .unwrap_or_default()
            .to_string();
        let mut sorted = positions;
        sorted.sort_unstable();
        sorted.dedup();
        let mut chunks = Vec::new();
        let mut last = 0usize;
        for position in sorted {
            if position <= last || position > content.len() || !content.is_char_boundary(position) {
                continue;
            }
            chunks.push(content[last..position].to_string());
            last = position;
        }
        chunks.push(content[last..].to_string());
        let mut events = Vec::new();
        for chunk in chunks {
            let event = serde_json::json!({
                "id": "c", "object": "chat.completion.chunk", "created": 1, "model": "m",
                "choices": [{"index": 0, "delta": {"content": chunk}, "finish_reason": null}]
            });
            events.push(format!("data: {}\n\n", event).into_bytes());
        }
        for raw in reply.sse_after.clone().unwrap_or_default() {
            events.push(raw.into_bytes());
        }
        if reply.sse_done {
            events.push(b"data: [DONE]\n\n".to_vec());
        }
        let stream = futures_util::stream::iter(
            events
                .into_iter()
                .map(|chunk| Ok::<Bytes, std::io::Error>(Bytes::from(chunk))),
        );
        let mut response = Response::new(Body::from_stream(stream));
        if let Ok(value) = HeaderValue::try_from("text/event-stream") {
            response
                .headers_mut()
                .insert(axum::http::header::CONTENT_TYPE, value);
        }
        return response;
    }
    if let Some(build) = reply.sse_from_body.clone() {
        let value: serde_json::Value = serde_json::from_slice(&captured.body).unwrap_or_default();
        let chunks: Vec<Vec<u8>> = build(&value).into_iter().map(String::into_bytes).collect();
        let stream = futures_util::stream::iter(
            chunks
                .into_iter()
                .map(|chunk| Ok::<Bytes, std::io::Error>(Bytes::from(chunk))),
        );
        let mut response = Response::new(Body::from_stream(stream));
        if let Ok(value) = HeaderValue::try_from("text/event-stream") {
            response
                .headers_mut()
                .insert(axum::http::header::CONTENT_TYPE, value);
        }
        return response;
    }
    if let Some(chunks) = reply.sse.clone() {
        let stream = futures_util::stream::iter(
            chunks
                .into_iter()
                .map(|chunk| Ok::<Bytes, std::io::Error>(Bytes::from(chunk))),
        );
        let body = Body::from_stream(stream);
        let mut response = Response::new(body);
        if let Some(content_type) = reply.content_type {
            if let Ok(value) = HeaderValue::try_from(content_type.as_str()) {
                response
                    .headers_mut()
                    .insert(axum::http::header::CONTENT_TYPE, value);
            }
        }
        return response;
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

// ===== D22 log capture (T020/T022) =====

use std::sync::OnceLock;

/// Captured log activity: what the subscriber attempted, what it emitted, and what the
/// test-only `log` logger saw.
#[derive(Clone)]
pub struct Capture {
    /// Every event the subscriber saw, `target:level`.
    pub attempted: Arc<Mutex<Vec<String>>>,
    /// Every OPP log line (the `line` field), as JSON text.
    pub emitted: Arc<Mutex<Vec<String>>>,
    /// Every record from the test-only `log` logger.
    pub records: Arc<Mutex<Vec<String>>>,
}

impl Capture {
    /// Clears the three buffers.
    pub fn clear(&self) {
        self.attempted.lock().expect("attempted").clear();
        self.emitted.lock().expect("emitted").clear();
        self.records.lock().expect("records").clear();
    }

    /// Events the subscriber attempted, `target:level`.
    pub fn attempted(&self) -> Vec<String> {
        self.attempted.lock().expect("attempted").clone()
    }

    /// OPP lines emitted.
    pub fn emitted(&self) -> Vec<String> {
        self.emitted.lock().expect("emitted").clone()
    }

    /// Records from the test `log` logger.
    pub fn records(&self) -> Vec<String> {
        self.records.lock().expect("records").clone()
    }
}

static CAPTURE: OnceLock<Capture> = OnceLock::new();
static LOG_RECORDS: OnceLock<Arc<Mutex<Vec<String>>>> = OnceLock::new();

struct CapturingLogger;

static LOGGER: CapturingLogger = CapturingLogger;

impl log::Log for CapturingLogger {
    fn enabled(&self, _metadata: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        if let Some(records) = LOG_RECORDS.get() {
            records.lock().expect("records").push(format!(
                "{}:{}:{}",
                record.target(),
                record.level(),
                record.args()
            ));
        }
    }

    fn flush(&self) {}
}

struct CapturingSubscriber {
    capture: Capture,
}

impl tracing::Subscriber for CapturingSubscriber {
    fn enabled(&self, _metadata: &tracing::Metadata<'_>) -> bool {
        true
    }

    fn register_callsite(
        &self,
        _metadata: &'static tracing::Metadata<'static>,
    ) -> tracing::subscriber::Interest {
        tracing::subscriber::Interest::always()
    }

    fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        let metadata = event.metadata();
        self.capture
            .attempted
            .lock()
            .expect("attempted")
            .push(format!("{}:{}", metadata.target(), metadata.level()));
        if !metadata.target().starts_with("opp") {
            return;
        }
        let mut visitor = LineCapture::default();
        event.record(&mut visitor);
        if let Some(line) = visitor.line {
            self.capture.emitted.lock().expect("emitted").push(line);
        }
    }

    fn enter(&self, _span: &tracing::span::Id) {}

    fn exit(&self, _span: &tracing::span::Id) {}

    fn max_level_hint(&self) -> Option<tracing::level_filters::LevelFilter> {
        Some(tracing::level_filters::LevelFilter::TRACE)
    }
}

#[derive(Default)]
struct LineCapture {
    line: Option<String>,
}

impl tracing::field::Visit for LineCapture {
    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        if field.name() == "line" {
            self.line = Some(value.to_string());
        }
    }

    fn record_debug(&mut self, _field: &tracing::field::Field, _value: &dyn std::fmt::Debug) {}
}

/// Installs the capturing subscriber (interest always) and the test `log` logger once.
pub fn capture() -> &'static Capture {
    CAPTURE.get_or_init(|| {
        let capture = Capture {
            attempted: Arc::new(Mutex::new(Vec::new())),
            emitted: Arc::new(Mutex::new(Vec::new())),
            records: Arc::new(Mutex::new(Vec::new())),
        };
        let _ = tracing::subscriber::set_global_default(CapturingSubscriber {
            capture: capture.clone(),
        });
        let _ = LOG_RECORDS.set(capture.records.clone());
        let _ = log::set_logger(&LOGGER);
        log::set_max_level(log::LevelFilter::Trace);
        capture
    })
}

/// Serializes tests that share the global capture buffers.
pub fn capture_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
