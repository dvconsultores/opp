//! Shared harness for the vault integration tests (spec 006, D4, D20).
//!
//! Every key, token and hash is generated at run time; nothing secret is written in
//! this file. Fixture values used by tests are obvious placeholders.

#![allow(dead_code)]

use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine as _;
use opp_vault::config::{Limits, LogLevel};
use opp_vault::keys::{Caller, MasterKey, MasterKeySource};
use opp_vault::logging::{JsonSubscriber, Sink};
use opp_vault::{AppState, RunningServer};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).expect("os randomness");
    bytes
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A caller generated for one test run: its name is its namespace.
#[derive(Clone)]
pub struct TestCaller {
    pub name: String,
    pub token: String,
}

impl TestCaller {
    /// A caller with a fresh random bearer token.
    pub fn generate(name: &str) -> Self {
        Self {
            name: name.to_string(),
            token: URL_SAFE_NO_PAD.encode(random::<32>()),
        }
    }

    /// SHA-256 of the token, as the configuration stores it.
    pub fn hash(&self) -> [u8; 32] {
        Sha256::digest(self.token.as_bytes()).into()
    }

    /// The hash as 64 lowercase hex characters.
    pub fn hash_hex(&self) -> String {
        hex(&self.hash())
    }
}

/// A master key generated for one test run.
#[derive(Clone)]
pub struct TestMasterKey {
    pub kid: String,
    bytes: [u8; 32],
}

impl TestMasterKey {
    /// A fresh random master key with a fresh random kid.
    pub fn generate() -> Self {
        Self {
            kid: hex(&random::<8>()),
            bytes: random::<32>(),
        }
    }

    /// The key as standard base64, as the configuration stores it.
    pub fn base64(&self) -> String {
        STANDARD.encode(self.bytes)
    }

    /// The key as lowercase hex, for leak scans.
    pub fn hex(&self) -> String {
        hex(&self.bytes)
    }

    /// The key as unpadded base64url, for leak scans.
    pub fn base64url(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.bytes)
    }

    fn master_key(&self) -> MasterKey {
        MasterKey::new(&self.kid, Zeroizing::new(self.bytes)).expect("generated kid is valid")
    }
}

/// A key source that counts every access, so a test can prove that a request did no
/// key work, and that can be told to panic, so a test can exercise the panic boundary.
pub struct SpyKeySource {
    keys: Vec<MasterKey>,
    active_kid: String,
    accesses: AtomicUsize,
    panic_message: Mutex<Option<String>>,
}

impl SpyKeySource {
    /// How many times the vault asked for the active kid or for a master key.
    pub fn accesses(&self) -> usize {
        self.accesses.load(Ordering::SeqCst)
    }

    /// Makes every later key lookup panic with `message`.
    pub fn panic_with(&self, message: &str) {
        *self.panic_message.lock().expect("panic message") = Some(message.to_string());
    }

    /// Stops panicking.
    pub fn stop_panicking(&self) {
        *self.panic_message.lock().expect("panic message") = None;
    }
}

impl MasterKeySource for SpyKeySource {
    fn active_kid(&self) -> &str {
        self.accesses.fetch_add(1, Ordering::SeqCst);
        &self.active_kid
    }

    fn master_key(&self, kid: &str) -> Option<&MasterKey> {
        self.accesses.fetch_add(1, Ordering::SeqCst);
        let message = self.panic_message.lock().expect("panic message").clone();
        if let Some(message) = message {
            panic!("{message}");
        }
        self.keys.iter().find(|key| key.kid() == kid)
    }
}

/// The limits of a test vault.
#[derive(Clone, Copy)]
pub struct VaultOptions {
    pub max_items: usize,
    pub max_value_bytes: usize,
    pub max_body_bytes: usize,
}

impl Default for VaultOptions {
    fn default() -> Self {
        let limits = Limits::default();
        Self {
            max_items: limits.max_items,
            max_value_bytes: limits.max_value_bytes,
            max_body_bytes: limits.max_body_bytes,
        }
    }
}

/// Everything that defines a test vault. Reusing the keys and callers of one vault in
/// another models a restart with a different configuration (rotation tests).
#[derive(Clone)]
pub struct VaultSpec {
    pub master_keys: Vec<TestMasterKey>,
    pub active_kid: String,
    pub callers: Vec<TestCaller>,
    pub options: VaultOptions,
}

impl VaultSpec {
    /// One fresh master key and two fresh callers, `caller-a` and `caller-b`.
    pub fn generate() -> Self {
        let key = TestMasterKey::generate();
        Self {
            active_kid: key.kid.clone(),
            master_keys: vec![key],
            callers: vec![
                TestCaller::generate("caller-a"),
                TestCaller::generate("caller-b"),
            ],
            options: VaultOptions::default(),
        }
    }
}

/// A vault serving on `127.0.0.1:0` inside the test process.
pub struct TestVault {
    pub callers: Vec<TestCaller>,
    pub master_keys: Vec<TestMasterKey>,
    pub addr: SocketAddr,
    pub spy: Arc<SpyKeySource>,
    state: AppState,
    server: RunningServer,
    client: reqwest::Client,
}

impl Drop for TestVault {
    fn drop(&mut self) {
        self.server.abort();
    }
}

/// Starts a vault with one generated master key, two generated callers and the default
/// limits.
pub async fn start_vault() -> TestVault {
    start_vault_spec(VaultSpec::generate()).await
}

/// Starts a vault with generated keys and callers and the given limits.
pub async fn start_vault_with(options: VaultOptions) -> TestVault {
    let mut spec = VaultSpec::generate();
    spec.options = options;
    start_vault_spec(spec).await
}

/// Starts a vault from an explicit specification.
pub async fn start_vault_spec(spec: VaultSpec) -> TestVault {
    let spy = Arc::new(SpyKeySource {
        keys: spec
            .master_keys
            .iter()
            .map(TestMasterKey::master_key)
            .collect(),
        active_kid: spec.active_kid.clone(),
        accesses: AtomicUsize::new(0),
        panic_message: Mutex::new(None),
    });
    let callers = spec
        .callers
        .iter()
        .map(|caller| Caller::new(&caller.name, caller.hash()))
        .collect();
    let limits = Limits {
        max_items: spec.options.max_items,
        max_value_bytes: spec.options.max_value_bytes,
        max_body_bytes: spec.options.max_body_bytes,
    };
    let state = AppState::new(spy.clone(), callers, limits);
    let server = opp_vault::start(SocketAddr::from(([127, 0, 0, 1], 0)), state.clone())
        .await
        .expect("bind 127.0.0.1:0");
    let client = reqwest::Client::builder()
        .no_proxy()
        .build()
        .expect("test client");
    TestVault {
        callers: spec.callers,
        master_keys: spec.master_keys,
        addr: server.addr,
        spy,
        state,
        server,
        client,
    }
}

impl TestVault {
    fn url(&self, path: &str) -> String {
        format!("http://{}{}", self.addr, path)
    }

    async fn send(&self, request: reqwest::RequestBuilder) -> (u16, String) {
        let response = request.send().await.expect("vault response");
        let status = response.status().as_u16();
        let body = response.text().await.expect("response body");
        (status, body)
    }

    /// JSON POST with `Authorization: Bearer <token>` when `token` is `Some`.
    pub async fn post(
        &self,
        path: &str,
        token: Option<&str>,
        body: &serde_json::Value,
    ) -> (u16, String) {
        let authorization = token.map(|token| format!("Bearer {token}"));
        self.post_raw(
            path,
            authorization.as_deref(),
            serde_json::to_vec(body).expect("request json"),
        )
        .await
    }

    /// Raw body bytes and an optional verbatim `Authorization` header value.
    pub async fn post_raw(
        &self,
        path: &str,
        authorization: Option<&str>,
        body: Vec<u8>,
    ) -> (u16, String) {
        let mut request = self
            .client
            .post(self.url(path))
            .header("content-type", "application/json")
            .body(body);
        if let Some(value) = authorization {
            request = request.header("authorization", value);
        }
        self.send(request).await
    }

    /// Any method, no body.
    pub async fn request(&self, method: &str, path: &str, token: Option<&str>) -> (u16, String) {
        let method = reqwest::Method::from_bytes(method.as_bytes()).expect("method");
        let mut request = self.client.request(method, self.url(path));
        if let Some(token) = token {
            request = request.header("authorization", format!("Bearer {token}"));
        }
        self.send(request).await
    }

    /// The `Content-Type` of a response to a request with no body.
    pub async fn content_type(&self, method: &str, path: &str) -> Option<String> {
        let method = reqwest::Method::from_bytes(method.as_bytes()).expect("method");
        let response = self
            .client
            .request(method, self.url(path))
            .send()
            .await
            .expect("vault response");
        response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .map(str::to_string)
    }

    /// `POST /v1/vault/keys` for this caller and tenant; returns the wrapped key text.
    pub async fn new_key(&self, caller: &TestCaller, tenant: &str) -> String {
        let (status, body) = self
            .post(
                "/v1/vault/keys",
                Some(&caller.token),
                &serde_json::json!({ "tenant": tenant }),
            )
            .await;
        assert_eq!(status, 200, "keys request failed");
        let value: serde_json::Value = serde_json::from_str(&body).expect("keys response json");
        value["wrapped_key"]
            .as_str()
            .expect("wrapped_key")
            .to_string()
    }

    /// Runs one request through the vault inside the process, without a socket.
    pub async fn call_in_process(&self, path: &str, token: &str, body: Vec<u8>) -> (u16, Vec<u8>) {
        let request = axum::http::Request::builder()
            .method("POST")
            .uri(path)
            .header("authorization", format!("Bearer {token}"))
            .header("content-length", body.len())
            .body(axum::body::Body::from(body))
            .expect("request");
        let response = opp_vault::handle(&self.state, request).await;
        let status = response.status().as_u16();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("response body");
        (status, bytes.to_vec())
    }
}

/// Fresh valid `OPP_VAULT_*` values, as `opp-vault keygen` would produce them.
pub struct GeneratedConfig {
    pub master_keys: String,
    pub active_kid: String,
    pub callers: String,
    pub bearer_token: String,
}

/// Generates a valid configuration: one master key, one caller.
pub fn generated_config() -> GeneratedConfig {
    let key = TestMasterKey::generate();
    let caller = TestCaller::generate(&format!("caller-{}", hex(&random::<4>())));
    GeneratedConfig {
        master_keys: format!("{}:{}", key.kid, key.base64()),
        active_kid: key.kid,
        callers: format!("{}:{}", caller.name, caller.hash_hex()),
        bearer_token: caller.token,
    }
}

#[derive(Clone)]
struct CaptureSink(Arc<Mutex<Vec<String>>>);

impl Sink for CaptureSink {
    fn write_line(&self, line: &str) {
        self.0.lock().expect("log lines").push(line.to_string());
    }
}

/// Log lines emitted by the vault in this test binary.
pub struct Capture {
    lines: Arc<Mutex<Vec<String>>>,
}

impl Capture {
    /// Every line captured so far.
    pub fn lines(&self) -> Vec<String> {
        self.lines.lock().expect("log lines").clone()
    }
}

static CAPTURE: OnceLock<Capture> = OnceLock::new();

/// Installs the vault's own subscriber, at `info` (its most verbose level), writing to
/// an in-memory sink. Call it before the first request of a test that reads logs.
pub fn capture() -> &'static Capture {
    CAPTURE.get_or_init(|| {
        let lines = Arc::new(Mutex::new(Vec::new()));
        tracing::subscriber::set_global_default(JsonSubscriber::new(
            CaptureSink(lines.clone()),
            LogLevel::Info,
        ))
        .expect("the capture subscriber is the only global subscriber");
        Capture { lines }
    })
}

/// The fixed `cannot_open` body for a batch endpoint.
pub fn cannot_open_body(item: usize) -> String {
    format!(
        r#"{{"error":{{"code":"cannot_open","message":"value cannot be opened","item":{item}}}}}"#
    )
}

/// The fixed `cannot_open` body for `rewrap`, which is not a batch.
pub const CANNOT_OPEN_NO_ITEM: &str =
    r#"{"error":{"code":"cannot_open","message":"value cannot be opened"}}"#;
/// The fixed `invalid_request` body.
pub const INVALID_REQUEST: &str =
    r#"{"error":{"code":"invalid_request","message":"request is invalid"}}"#;
/// The fixed `unauthorized` body.
pub const UNAUTHORIZED: &str =
    r#"{"error":{"code":"unauthorized","message":"caller is not authorized"}}"#;
/// The fixed `internal` body.
pub const INTERNAL: &str = r#"{"error":{"code":"internal","message":"internal error"}}"#;

impl TestVault {
    /// Seals `(field, value)` pairs in one batch and returns the ciphertexts in order.
    pub async fn seal_values(
        &self,
        caller: &TestCaller,
        tenant: &str,
        wrapped_key: &str,
        pairs: &[(&str, &str)],
    ) -> Vec<String> {
        let items: Vec<serde_json::Value> = pairs
            .iter()
            .map(|(field, value)| serde_json::json!({"field": field, "value": value}))
            .collect();
        let (status, body) = self
            .post(
                "/v1/vault/seal",
                Some(&caller.token),
                &serde_json::json!({"tenant": tenant, "wrapped_key": wrapped_key, "items": items}),
            )
            .await;
        assert_eq!(status, 200, "seal request failed");
        let value: serde_json::Value = serde_json::from_str(&body).expect("seal response json");
        value["items"]
            .as_array()
            .expect("items")
            .iter()
            .map(|item| item["ciphertext"].as_str().expect("ciphertext").to_string())
            .collect()
    }

    /// Opens `(field, ciphertext)` pairs in one batch; returns the status and raw body.
    pub async fn open_raw(
        &self,
        caller: &TestCaller,
        tenant: &str,
        wrapped_key: &str,
        pairs: &[(&str, &str)],
    ) -> (u16, String) {
        let items: Vec<serde_json::Value> = pairs
            .iter()
            .map(
                |(field, ciphertext)| serde_json::json!({"field": field, "ciphertext": ciphertext}),
            )
            .collect();
        self.post(
            "/v1/vault/open",
            Some(&caller.token),
            &serde_json::json!({"tenant": tenant, "wrapped_key": wrapped_key, "items": items}),
        )
        .await
    }

    /// The token of one value; returns the status and raw body.
    pub async fn token_raw(
        &self,
        caller: &TestCaller,
        tenant: &str,
        wrapped_key: &str,
        field: &str,
        value: &str,
    ) -> (u16, String) {
        self.post(
            "/v1/vault/token",
            Some(&caller.token),
            &serde_json::json!({"tenant": tenant, "wrapped_key": wrapped_key,
                "items": [{"field": field, "value": value}]}),
        )
        .await
    }
}

/// The values of a successful open response, in order.
pub fn opened_values(body: &str) -> Vec<String> {
    let value: serde_json::Value = serde_json::from_str(body).expect("open response json");
    value["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["value"].as_str().expect("value").to_string())
        .collect()
}

/// Re-encodes the base64url payload after the last `.` of `text` through `change`.
pub fn alter_payload(text: &str, change: impl FnOnce(&mut Vec<u8>)) -> String {
    let (head, encoded) = text.rsplit_once('.').expect("versioned text");
    let mut payload = URL_SAFE_NO_PAD.decode(encoded).expect("base64url payload");
    change(&mut payload);
    format!("{head}.{}", URL_SAFE_NO_PAD.encode(payload))
}
