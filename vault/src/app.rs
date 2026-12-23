//! Request handling: the boundary, routing, authentication, the body limit and the
//! five vault endpoints (D9, D10, D13, D15, D16).
//!
//! The order is fixed and explicit in [`route`]: route and method, authentication, body
//! read under the limit, strict parse, complete structural validation, cryptographic
//! work. The vault keeps nothing between requests: the state holds only the master-key
//! source, the configured callers and the limits.

use std::panic::AssertUnwindSafe;
use std::sync::Arc;

use axum::body::{Body, HttpBody as _};
use axum::extract::Request;
use axum::http::{header, HeaderMap, HeaderValue, Method};
use axum::response::Response;
use futures_util::{FutureExt as _, StreamExt as _};
use zeroize::Zeroizing;

use crate::config::{Config, Limits};
use crate::crypto::{self, CryptoError};
use crate::error::{ErrorCode, VaultError};
use crate::keys::{Caller, EnvKeySource, MasterKeySource};
use crate::logging::{Endpoint, LogSlot, RequestLog, FALLBACK_ID};
use crate::request::{self, Rejected};

/// Shared state of the vault: no tenant, data key, ciphertext or token is ever in it.
#[derive(Clone)]
pub struct AppState {
    keys: Arc<dyn MasterKeySource>,
    callers: Arc<Vec<Caller>>,
    limits: Limits,
}

impl AppState {
    /// Builds the state from a key source, the callers and the limits.
    pub fn new(keys: Arc<dyn MasterKeySource>, callers: Vec<Caller>, limits: Limits) -> Self {
        Self {
            keys,
            callers: Arc::new(callers),
            limits,
        }
    }

    /// Builds the state from validated configuration, with the environment key source.
    /// `None` when the active kid is not loaded (configuration validation prevents it).
    pub fn from_config(config: Config) -> Option<Self> {
        let source = EnvKeySource::new(config.master_keys, &config.active_kid)?;
        Some(Self::new(Arc::new(source), config.callers, config.limits))
    }
}

/// Handles one request: assigns the request id, contains a panic as the fixed 500
/// `internal`, and emits exactly one request log line.
pub async fn handle(state: &AppState, request: Request) -> Response {
    let id = crate::logging::request_id();
    let id_failed = id.is_none();
    let endpoint = Endpoint::from_path(request.uri().path());
    let slot = LogSlot::new(RequestLog::new(
        id.unwrap_or_else(|| FALLBACK_ID.to_string()),
        endpoint,
    ));
    let response = if id_failed {
        VaultError::Internal.response()
    } else {
        match AssertUnwindSafe(route(state, request, endpoint, &slot))
            .catch_unwind()
            .await
        {
            Ok(response) => response,
            Err(payload) => {
                // The payload is discarded unseen; even its destructor is contained.
                let _ = std::panic::catch_unwind(AssertUnwindSafe(move || drop(payload)));
                VaultError::Internal.response()
            }
        }
    };
    let res_bytes = usize::try_from(response.body().size_hint().exact().unwrap_or(0)).unwrap_or(0);
    let error = response.extensions().get::<ErrorCode>().map(|code| code.0);
    slot.finish(response.status().as_u16(), res_bytes, error);
    response
}

fn declared_length(headers: &HeaderMap) -> usize {
    headers
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0)
}

fn json_response(body: Vec<u8>) -> Response {
    let mut response = Response::new(Body::from(body));
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    response
}

/// Route and method, then authentication, then the body, then the endpoint.
async fn route(state: &AppState, request: Request, endpoint: Endpoint, slot: &LogSlot) -> Response {
    let declared = declared_length(request.headers());
    slot.update(|log| log.set_req_bytes(declared));
    match endpoint {
        Endpoint::Unknown => return VaultError::NotFound.response(),
        Endpoint::Healthz => {
            if request.method() != Method::GET {
                return VaultError::MethodNotAllowed.response();
            }
            return json_response(br#"{"status":"ok"}"#.to_vec());
        }
        _ => {}
    }
    if request.method() != Method::POST {
        return VaultError::MethodNotAllowed.response();
    }

    // Authentication comes before the body is read and before any key is touched.
    let caller = {
        let headers: Vec<&[u8]> = request
            .headers()
            .get_all(header::AUTHORIZATION)
            .iter()
            .map(HeaderValue::as_bytes)
            .collect();
        crate::auth::authenticate(&state.callers, &headers)
    };
    let Some(caller) = caller else {
        return VaultError::Unauthorized.response();
    };
    // The namespace is the authenticated caller's configured name and nothing else.
    let namespace = caller.name();
    slot.update(|log| log.set_caller(namespace));

    let body = match read_body(request.into_body(), declared, state.limits.max_body_bytes).await {
        Ok(body) => body,
        Err(error) => return error.response(),
    };
    slot.update(|log| log.set_req_bytes(body.len()));

    match process(state, endpoint, namespace, &body, slot) {
        Ok(body) => json_response(body),
        Err(error) => error.response(),
    }
}

/// Reads the body into a zeroizing buffer, refusing it as soon as it is over `max`.
async fn read_body(
    body: Body,
    declared: usize,
    max: usize,
) -> Result<Zeroizing<Vec<u8>>, VaultError> {
    if declared > max {
        return Err(VaultError::TooLarge);
    }
    let mut buffer = Zeroizing::new(Vec::with_capacity(declared));
    let mut stream = body.into_data_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| VaultError::InvalidRequest)?;
        if chunk.len() > max - buffer.len() {
            return Err(VaultError::TooLarge);
        }
        append(&mut buffer, &chunk);
    }
    Ok(buffer)
}

/// Appends without leaving an unwiped copy behind when the buffer has to grow.
fn append(buffer: &mut Zeroizing<Vec<u8>>, chunk: &[u8]) {
    let needed = buffer.len() + chunk.len();
    if needed > buffer.capacity() {
        let mut grown = Zeroizing::new(Vec::with_capacity(
            needed.max(buffer.capacity().saturating_mul(2)),
        ));
        grown.extend_from_slice(buffer);
        // The old buffer is wiped when it is replaced.
        *buffer = grown;
    }
    buffer.extend_from_slice(chunk);
}

/// Records what the log may hold about a rejected request and returns the fixed 400.
fn reject(slot: &LogSlot, rejected: Rejected) -> VaultError {
    slot.update(|log| {
        if let Some(tenant) = &rejected.tenant {
            log.set_tenant(tenant);
        }
        if let Some(items) = rejected.items {
            log.set_items(items);
        }
    });
    VaultError::InvalidRequest
}

/// Maps a failure on a batch endpoint: `item` is the 1-based index of the failing item.
fn at_item(error: CryptoError, item: usize) -> VaultError {
    match error {
        CryptoError::CannotOpen => VaultError::CannotOpen { item: Some(item) },
        CryptoError::Internal => VaultError::Internal,
    }
}

/// Maps a failure on an endpoint that is not a batch.
fn no_item(error: CryptoError) -> VaultError {
    match error {
        CryptoError::CannotOpen => VaultError::CannotOpen { item: None },
        CryptoError::Internal => VaultError::Internal,
    }
}

fn to_json<T: serde::Serialize>(value: &T, capacity: usize) -> Result<Vec<u8>, VaultError> {
    let mut body = Vec::with_capacity(capacity);
    serde_json::to_writer(&mut body, value).map_err(|_| VaultError::Internal)?;
    Ok(body)
}

fn log_batch<'a>(
    slot: &LogSlot,
    tenant: &str,
    items: usize,
    fields: impl Iterator<Item = &'a str>,
) {
    let fields = request::distinct_fields(fields);
    slot.update(|log| {
        log.set_tenant(tenant);
        log.set_items(items);
        log.set_fields(fields);
    });
}

/// Parses, validates in full, and only then does the cryptographic work. Any error
/// discards every result: the caller gets the fixed error body and nothing else.
fn process(
    state: &AppState,
    endpoint: Endpoint,
    namespace: &str,
    body: &[u8],
    slot: &LogSlot,
) -> Result<Vec<u8>, VaultError> {
    let source = state.keys.as_ref();
    match endpoint {
        Endpoint::Keys => {
            let request = request::parse_keys(body).map_err(|r| reject(slot, r))?;
            slot.update(|log| log.set_tenant(&request.tenant));
            let master = source
                .master_key(source.active_kid())
                .ok_or(VaultError::Internal)?;
            let key = crypto::generate_data_key().map_err(no_item)?;
            let wrapped =
                crypto::wrap(master, namespace, &request.tenant, &key).map_err(no_item)?;
            slot.update(|log| log.set_kid(master.kid()));
            to_json(
                &request::KeysResponse {
                    wrapped_key: &wrapped,
                },
                160,
            )
        }
        Endpoint::Rewrap => {
            let request = request::parse_rewrap(body).map_err(|r| reject(slot, r))?;
            slot.update(|log| log.set_tenant(&request.tenant));
            let (key, _) =
                crypto::unwrap_key(source, namespace, &request.tenant, &request.wrapped_key)
                    .map_err(no_item)?;
            let master = source
                .master_key(source.active_kid())
                .ok_or(VaultError::Internal)?;
            let wrapped =
                crypto::wrap(master, namespace, &request.tenant, &key).map_err(no_item)?;
            slot.update(|log| log.set_kid(master.kid()));
            to_json(
                &request::RewrapResponse {
                    wrapped_key: &wrapped,
                    kid: master.kid(),
                },
                200,
            )
        }
        Endpoint::Seal => {
            let request = request::parse_seal(body, &state.limits).map_err(|r| reject(slot, r))?;
            let tenant = request.tenant.as_str();
            log_batch(
                slot,
                tenant,
                request.items.len(),
                request.items.iter().map(|item| item.field.as_str()),
            );
            let (key, kid) = crypto::unwrap_key(source, namespace, tenant, &request.wrapped_key)
                .map_err(|e| at_item(e, 1))?;
            slot.update(|log| log.set_kid(kid));
            let mut items = Vec::with_capacity(request.items.len());
            let mut size = 16;
            for (index, item) in request.items.iter().enumerate() {
                let value = item.value.as_str();
                let ciphertext = crypto::seal(&key, namespace, tenant, &item.field, value)
                    .map_err(|e| at_item(e, index + 1))?;
                let token = if item.token {
                    let normalised = item.normalize.apply(value);
                    Some(
                        crypto::token(&key, namespace, &item.field, &normalised)
                            .map_err(|e| at_item(e, index + 1))?,
                    )
                } else {
                    None
                };
                size += ciphertext.len() + 80;
                items.push(request::SealResult { ciphertext, token });
            }
            to_json(&request::SealResponse { items }, size)
        }
        Endpoint::Open => {
            let request = request::parse_open(body, &state.limits).map_err(|r| reject(slot, r))?;
            let tenant = request.tenant.as_str();
            log_batch(
                slot,
                tenant,
                request.items.len(),
                request.items.iter().map(|item| item.field.as_str()),
            );
            let (key, kid) = crypto::unwrap_key(source, namespace, tenant, &request.wrapped_key)
                .map_err(|e| at_item(e, 1))?;
            slot.update(|log| log.set_kid(kid));
            // Opened values stay in zeroizing buffers; a failure drops all of them.
            let mut opened = Vec::with_capacity(request.items.len());
            let mut size = 16;
            for (index, item) in request.items.iter().enumerate() {
                let value = crypto::open(&key, namespace, tenant, &item.field, &item.ciphertext)
                    .map_err(|e| at_item(e, index + 1))?;
                size += value.as_str().len() + 16;
                opened.push(value);
            }
            let items = opened
                .iter()
                .map(|value| request::OpenResult {
                    value: value.as_str(),
                })
                .collect();
            to_json(&request::OpenResponse { items }, size)
        }
        Endpoint::Token => {
            let request = request::parse_token(body, &state.limits).map_err(|r| reject(slot, r))?;
            let tenant = request.tenant.as_str();
            log_batch(
                slot,
                tenant,
                request.items.len(),
                request.items.iter().map(|item| item.field.as_str()),
            );
            let (key, kid) = crypto::unwrap_key(source, namespace, tenant, &request.wrapped_key)
                .map_err(|e| at_item(e, 1))?;
            slot.update(|log| log.set_kid(kid));
            let mut items = Vec::with_capacity(request.items.len());
            for (index, item) in request.items.iter().enumerate() {
                let normalised = item.normalize.apply(item.value.as_str());
                let token = crypto::token(&key, namespace, &item.field, &normalised)
                    .map_err(|e| at_item(e, index + 1))?;
                items.push(request::TokenResult { token });
            }
            let size = 16 + items.len() * 64;
            to_json(&request::TokenResponse { items }, size)
        }
        Endpoint::Healthz | Endpoint::Unknown => Err(VaultError::Internal),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::LogLevel;
    use crate::keys::{MasterKey, KEY_LEN};
    use crate::logging::{JsonSubscriber, Sink};
    use sha2::{Digest, Sha256};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Mutex;

    /// A key source that counts accesses and can be told to panic.
    struct Spy {
        key: MasterKey,
        accesses: AtomicUsize,
        panic: AtomicBool,
    }

    impl MasterKeySource for Spy {
        fn active_kid(&self) -> &str {
            self.accesses.fetch_add(1, Ordering::SeqCst);
            self.key.kid()
        }

        fn master_key(&self, kid: &str) -> Option<&MasterKey> {
            self.accesses.fetch_add(1, Ordering::SeqCst);
            if self.panic.load(Ordering::SeqCst) {
                std::panic::resume_unwind(Box::new("PLACEHOLDER-PANIC-PAYLOAD".to_string()));
            }
            (kid == self.key.kid()).then_some(&self.key)
        }
    }

    #[derive(Clone, Default)]
    struct MemorySink(Arc<Mutex<Vec<String>>>);

    impl Sink for MemorySink {
        fn write_line(&self, line: &str) {
            self.0.lock().expect("lines").push(line.to_string());
        }
    }

    struct Fixture {
        state: AppState,
        spy: Arc<Spy>,
        token: String,
    }

    fn fixture(max_body_bytes: usize) -> Fixture {
        let mut key = Zeroizing::new([0u8; KEY_LEN]);
        getrandom::fill(key.as_mut_slice()).expect("random");
        let mut token_bytes = [0u8; 16];
        getrandom::fill(&mut token_bytes).expect("random");
        let token = crate::logging::hex(&token_bytes);
        let spy = Arc::new(Spy {
            key: MasterKey::new("kid1", key).expect("kid"),
            accesses: AtomicUsize::new(0),
            panic: AtomicBool::new(false),
        });
        let caller = Caller::new("caller-a", Sha256::digest(token.as_bytes()).into());
        let limits = Limits {
            max_body_bytes,
            ..Limits::default()
        };
        Fixture {
            state: AppState::new(spy.clone(), vec![caller], limits),
            spy,
            token,
        }
    }

    struct Reply {
        status: u16,
        content_type: Option<String>,
        body: String,
        lines: Vec<String>,
    }

    /// Runs one request on a current-thread runtime with the vault's subscriber capturing.
    fn call(
        fixture: &Fixture,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: &[u8],
    ) -> Reply {
        let sink = MemorySink::default();
        let subscriber = JsonSubscriber::new(sink.clone(), LogLevel::Info);
        let mut builder = Request::builder().method(method).uri(path);
        if let Some(token) = token {
            builder = builder.header("authorization", format!("Bearer {token}"));
        }
        let request = builder
            .header("content-length", body.len())
            .body(Body::from(body.to_vec()))
            .expect("request");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        let (status, content_type, body) = tracing::subscriber::with_default(subscriber, || {
            runtime.block_on(async {
                let response = handle(&fixture.state, request).await;
                let status = response.status().as_u16();
                let content_type = response
                    .headers()
                    .get(header::CONTENT_TYPE)
                    .and_then(|value| value.to_str().ok())
                    .map(str::to_string);
                let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
                    .await
                    .expect("body");
                (
                    status,
                    content_type,
                    String::from_utf8(bytes.to_vec()).expect("utf-8"),
                )
            })
        });
        let lines = sink.0.lock().expect("lines").clone();
        Reply {
            status,
            content_type,
            body,
            lines,
        }
    }

    fn line(reply: &Reply) -> serde_json::Value {
        assert_eq!(reply.lines.len(), 1, "exactly one log line per request");
        serde_json::from_str(&reply.lines[0]).expect("json line")
    }

    #[test]
    fn health_is_the_exact_body_without_credentials_or_key_work() {
        let fixture = fixture(1024);
        let reply = call(&fixture, "GET", "/healthz", None, b"");
        assert_eq!(reply.status, 200);
        assert_eq!(reply.body, r#"{"status":"ok"}"#);
        assert_eq!(reply.content_type.as_deref(), Some("application/json"));
        assert_eq!(fixture.spy.accesses.load(Ordering::SeqCst), 0);
        let log = line(&reply);
        assert_eq!(log["endpoint"], "healthz");
        assert_eq!(log["status"], 200);
        assert!(log.get("error").is_none());
        assert!(log.get("caller").is_none());
    }

    #[test]
    fn unknown_paths_and_wrong_methods_use_the_fixed_shape_without_key_work() {
        let fixture = fixture(1024);
        let cases = [
            ("GET", "/", 404, "not_found", "unknown"),
            ("POST", "/v1/vault", 404, "not_found", "unknown"),
            ("POST", "/v1/vault/seal/", 404, "not_found", "unknown"),
            ("POST", "/healthz/", 404, "not_found", "unknown"),
            ("POST", "/healthz", 405, "method_not_allowed", "healthz"),
            ("HEAD", "/healthz", 405, "method_not_allowed", "healthz"),
            ("OPTIONS", "/healthz", 405, "method_not_allowed", "healthz"),
            ("GET", "/v1/vault/keys", 405, "method_not_allowed", "keys"),
            ("HEAD", "/v1/vault/seal", 405, "method_not_allowed", "seal"),
            (
                "OPTIONS",
                "/v1/vault/open",
                405,
                "method_not_allowed",
                "open",
            ),
            ("PUT", "/v1/vault/token", 405, "method_not_allowed", "token"),
            (
                "DELETE",
                "/v1/vault/keys/rewrap",
                405,
                "method_not_allowed",
                "keys/rewrap",
            ),
        ];
        for (method, path, status, code, endpoint) in cases {
            for token in [None, Some(fixture.token.as_str())] {
                let reply = call(&fixture, method, path, token, b"");
                assert_eq!(reply.status, status, "{method} {path}");
                let expected = if status == 404 {
                    VaultError::NotFound.body()
                } else {
                    VaultError::MethodNotAllowed.body()
                };
                assert_eq!(reply.body, expected, "{method} {path}");
                assert_eq!(reply.content_type.as_deref(), Some("application/json"));
                let log = line(&reply);
                assert_eq!(log["error"], code);
                assert_eq!(log["endpoint"], endpoint);
                assert!(log.get("caller").is_none(), "no authentication on 404/405");
            }
        }
        assert_eq!(fixture.spy.accesses.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn authentication_comes_before_the_body_and_before_any_key() {
        let fixture = fixture(64);
        let oversized = vec![b'x'; 4096];
        for (token, body) in [
            (None, br#"{"tenant":"acme"}"#.as_slice()),
            (Some("not-the-token"), br#"{"tenant":"acme"}"#.as_slice()),
            (None, b"not json".as_slice()),
            (None, oversized.as_slice()),
        ] {
            let reply = call(&fixture, "POST", "/v1/vault/keys", token, body);
            assert_eq!(reply.status, 401);
            assert_eq!(reply.body, VaultError::Unauthorized.body());
            let log = line(&reply);
            assert_eq!(log["error"], "unauthorized");
            assert_eq!(
                log["req_bytes"],
                body.len(),
                "the declared length of the unread body"
            );
            assert!(log.get("caller").is_none());
            assert!(log.get("tenant").is_none());
            assert!(log.get("kid").is_none());
        }
        assert_eq!(fixture.spy.accesses.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_body_over_the_limit_is_413_before_parsing_and_before_any_key() {
        let fixture = fixture(64);
        let token = Some(fixture.token.as_str());
        let at_limit = format!("{{\"tenant\":\"{}\"}}", "a".repeat(64 - 13));
        assert_eq!(at_limit.len(), 64);
        let reply = call(
            &fixture,
            "POST",
            "/v1/vault/keys",
            token,
            at_limit.as_bytes(),
        );
        assert_eq!(reply.status, 200, "exactly at the limit is accepted");
        assert_eq!(line(&reply)["req_bytes"], 64);
        let before = fixture.spy.accesses.load(Ordering::SeqCst);

        for body in [format!("{at_limit} "), "x".repeat(65), "{".repeat(4096)] {
            let reply = call(&fixture, "POST", "/v1/vault/keys", token, body.as_bytes());
            assert_eq!(reply.status, 413);
            assert_eq!(reply.body, VaultError::TooLarge.body());
            let log = line(&reply);
            assert_eq!(log["error"], "too_large");
            assert_eq!(log["req_bytes"], body.len());
            assert_eq!(log["caller"], "caller-a");
            assert!(log.get("tenant").is_none());
        }
        assert_eq!(fixture.spy.accesses.load(Ordering::SeqCst), before);
    }

    #[test]
    fn a_streamed_body_over_the_limit_is_refused_while_reading() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        // No declared length: the limit is enforced on the bytes actually read.
        let over = runtime.block_on(read_body(Body::from(vec![b'x'; 65]), 0, 64));
        assert_eq!(over.err(), Some(VaultError::TooLarge));
        let exact = runtime.block_on(read_body(Body::from(vec![b'x'; 64]), 0, 64));
        assert_eq!(exact.map(|body| body.len()).ok(), Some(64));
        let declared = runtime.block_on(read_body(Body::empty(), 65, 64));
        assert_eq!(declared.err(), Some(VaultError::TooLarge));
    }

    #[test]
    fn appending_grows_the_buffer_and_keeps_the_content() {
        let mut buffer = Zeroizing::new(Vec::with_capacity(2));
        for chunk in [b"ab".as_slice(), b"cde", b"", b"fghijklmnop"] {
            append(&mut buffer, chunk);
        }
        assert_eq!(buffer.as_slice(), b"abcdefghijklmnop");
    }

    #[test]
    fn validation_fails_before_any_key_is_touched() {
        let fixture = fixture(4096);
        let token = Some(fixture.token.as_str());
        let cases: [(&str, &[u8]); 6] = [
            ("/v1/vault/keys", b"{"),
            ("/v1/vault/keys", br#"{"tenant":"not a tenant"}"#),
            ("/v1/vault/keys/rewrap", br#"{"tenant":"acme"}"#),
            ("/v1/vault/seal", br#"{"tenant":"acme","wrapped_key":"w","items":[]}"#),
            (
                "/v1/vault/open",
                br#"{"tenant":"acme","wrapped_key":"w","items":[{"field":"email"}]}"#,
            ),
            (
                "/v1/vault/token",
                br#"{"tenant":"acme","wrapped_key":"w","items":[{"field":"email","value":"x","normalize":"upper"}]}"#,
            ),
        ];
        for (path, body) in cases {
            let reply = call(&fixture, "POST", path, token, body);
            assert_eq!(reply.status, 400, "{path}");
            assert_eq!(reply.body, VaultError::InvalidRequest.body());
            let log = line(&reply);
            assert_eq!(log["error"], "invalid_request");
            assert!(log.get("kid").is_none());
            assert!(log.get("fields").is_none());
        }
        assert_eq!(fixture.spy.accesses.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_caught_panic_is_the_fixed_500_with_no_payload() {
        let fixture = fixture(4096);
        fixture.spy.panic.store(true, Ordering::SeqCst);
        let reply = call(
            &fixture,
            "POST",
            "/v1/vault/keys",
            Some(&fixture.token),
            br#"{"tenant":"acme"}"#,
        );
        assert_eq!(reply.status, 500);
        assert_eq!(reply.body, VaultError::Internal.body());
        assert_eq!(reply.content_type.as_deref(), Some("application/json"));
        let log = line(&reply);
        assert_eq!(log["status"], 500);
        assert_eq!(log["error"], "internal");
        assert!(!reply.lines[0].contains("PLACEHOLDER-PANIC-PAYLOAD"));
        assert!(!reply.body.contains("PLACEHOLDER-PANIC-PAYLOAD"));

        fixture.spy.panic.store(false, Ordering::SeqCst);
        let reply = call(
            &fixture,
            "POST",
            "/v1/vault/keys",
            Some(&fixture.token),
            br#"{"tenant":"acme"}"#,
        );
        assert_eq!(reply.status, 200, "the vault keeps serving");
    }

    #[test]
    fn a_successful_request_logs_the_allowed_metadata() {
        let fixture = fixture(4096);
        let reply = call(
            &fixture,
            "POST",
            "/v1/vault/keys",
            Some(&fixture.token),
            br#"{"tenant":"acme"}"#,
        );
        assert_eq!(reply.status, 200);
        assert_eq!(reply.content_type.as_deref(), Some("application/json"));
        let log = line(&reply);
        assert_eq!(log["endpoint"], "keys");
        assert_eq!(log["caller"], "caller-a");
        assert_eq!(log["tenant"], "acme");
        assert_eq!(log["kid"], "kid1");
        assert_eq!(log["req_bytes"], 17);
        assert_eq!(log["res_bytes"], reply.body.len());
        assert!(log.get("error").is_none());
        assert!(log.get("fields").is_none() && log.get("items").is_none());
    }
}
