//! The vault's own log output (D16, contracts/http.md).
//!
//! A hand-made `tracing::Subscriber` accepts only the exact target [`TARGET`], so
//! library events never reach the sink by construction. Each accepted event carries a
//! single pre-serialized JSON string in its `line` field; the sink writes it as one
//! line. The request line is written key by key from a fixed allowlist: there is no
//! generic "log this value" path.

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use tracing::field::{Field, Visit};
use tracing::level_filters::LevelFilter;
use tracing::span::{Attributes, Id, Record};
use tracing::subscriber::Interest;
use tracing::{Event, Level, Metadata, Subscriber};

use crate::config::LogLevel;

/// The only `tracing` target the subscriber accepts.
pub const TARGET: &str = "opp_vault";

/// Where log lines go.
pub trait Sink: Send + Sync {
    /// Writes one line, without a newline.
    fn write_line(&self, line: &str);
}

/// The production sink: stdout, one line at a time.
pub struct StdoutSink;

impl Sink for StdoutSink {
    fn write_line(&self, line: &str) {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{line}");
    }
}

/// The subscriber: accepts only the exact target [`TARGET`] at or below `max_level`.
pub struct JsonSubscriber<S: Sink> {
    sink: S,
    max_level: LevelFilter,
}

impl<S: Sink> JsonSubscriber<S> {
    /// Creates a subscriber writing to `sink` and filtering at `level`.
    pub fn new(sink: S, level: LogLevel) -> Self {
        Self {
            sink,
            max_level: level_filter(level),
        }
    }
}

fn level_filter(level: LogLevel) -> LevelFilter {
    match level {
        LogLevel::Error => LevelFilter::ERROR,
        LogLevel::Warn => LevelFilter::WARN,
        LogLevel::Info => LevelFilter::INFO,
    }
}

impl<S: Sink + 'static> Subscriber for JsonSubscriber<S> {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.target() == TARGET && LevelFilter::from_level(*metadata.level()) <= self.max_level
    }

    fn register_callsite(&self, metadata: &'static Metadata<'static>) -> Interest {
        if self.enabled(metadata) {
            Interest::always()
        } else {
            Interest::never()
        }
    }

    fn new_span(&self, _attributes: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut visitor = LineVisitor::default();
        event.record(&mut visitor);
        if let Some(line) = visitor.line {
            self.sink.write_line(&line);
        }
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}

    fn max_level_hint(&self) -> Option<LevelFilter> {
        Some(self.max_level)
    }
}

#[derive(Default)]
struct LineVisitor {
    line: Option<String>,
}

impl Visit for LineVisitor {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "line" {
            self.line = Some(value.to_string());
        }
    }

    fn record_debug(&mut self, _field: &Field, _value: &dyn std::fmt::Debug) {}
}

/// Installs the production subscriber globally, at `level`. `RUST_LOG` is not read.
pub fn init(level: LogLevel) -> Result<(), tracing::subscriber::SetGlobalDefaultError> {
    tracing::subscriber::set_global_default(JsonSubscriber::new(StdoutSink, level))
}

/// Emits one vault event carrying a pre-serialized JSON line.
pub fn log_line(level: Level, line: &str) {
    match level {
        Level::ERROR => {
            tracing::event!(target: TARGET, Level::ERROR, { line = line }, "opp-vault log line")
        }
        Level::WARN => {
            tracing::event!(target: TARGET, Level::WARN, { line = line }, "opp-vault log line")
        }
        _ => tracing::event!(target: TARGET, Level::INFO, { line = line }, "opp-vault log line"),
    }
}

/// Replaces the panic hook with one that prints nothing: no payload, no location, no
/// backtrace (D16). A caught handler panic is recorded only by its request log line.
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|_| {}));
}

/// The id used when id generation fails; the request still gets one log line.
pub const FALLBACK_ID: &str = "0000000000000000";

/// 16 lowercase hex characters from 8 random bytes; `None` on a randomness failure.
pub fn request_id() -> Option<String> {
    request_id_with(|bytes| getrandom::fill(bytes).is_ok())
}

/// The injectable part of [`request_id`]: the fill function decides success.
fn request_id_with(fill: impl FnOnce(&mut [u8]) -> bool) -> Option<String> {
    let mut bytes = [0u8; 8];
    if !fill(&mut bytes) {
        return None;
    }
    Some(hex(&bytes))
}

/// Lowercase hex of `bytes`.
pub(crate) fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from(DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    out
}

/// The fixed non-loopback warning message (contracts/http.md).
pub const NON_LOOPBACK_WARNING: &str = "OPP vault is bound to a non-loopback address. The vault must not be exposed to the public internet: run it on a private network behind a reverse proxy that handles TLS and access control.";

/// Appends `"key":` (with a leading comma unless first) to a JSON object under construction.
fn push_key(out: &mut String, key: &str) {
    if !out.ends_with('{') {
        out.push(',');
    }
    out.push('"');
    out.push_str(key);
    out.push_str("\":");
}

/// Appends a JSON string value, escaped by `serde_json`.
fn push_string(out: &mut String, value: &str) {
    match serde_json::to_string(value) {
        Ok(encoded) => out.push_str(&encoded),
        Err(_) => out.push_str("\"\""),
    }
}

/// The startup line: `{"event":"startup","bind":"<addr>","log_level":"<level>"}`.
pub fn startup_line(bind: &std::net::SocketAddr, level: LogLevel) -> String {
    let mut line = String::from("{");
    push_key(&mut line, "event");
    push_string(&mut line, "startup");
    push_key(&mut line, "bind");
    push_string(&mut line, &bind.to_string());
    push_key(&mut line, "log_level");
    push_string(&mut line, level.name());
    line.push('}');
    line
}

/// The non-loopback warning line.
pub fn warning_line() -> String {
    let mut line = String::from("{");
    push_key(&mut line, "event");
    push_string(&mut line, "non_loopback_warning");
    push_key(&mut line, "message");
    push_string(&mut line, NON_LOOPBACK_WARNING);
    line.push('}');
    line
}

/// The endpoint label of a request log line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Endpoint {
    /// `/v1/vault/keys`
    Keys,
    /// `/v1/vault/keys/rewrap`
    Rewrap,
    /// `/v1/vault/seal`
    Seal,
    /// `/v1/vault/open`
    Open,
    /// `/v1/vault/token`
    Token,
    /// `/healthz`
    Healthz,
    /// Any other path.
    Unknown,
}

impl Endpoint {
    /// The endpoint for a request path.
    pub fn from_path(path: &str) -> Self {
        match path {
            "/v1/vault/keys" => Self::Keys,
            "/v1/vault/keys/rewrap" => Self::Rewrap,
            "/v1/vault/seal" => Self::Seal,
            "/v1/vault/open" => Self::Open,
            "/v1/vault/token" => Self::Token,
            "/healthz" => Self::Healthz,
            _ => Self::Unknown,
        }
    }

    /// The label written to the log.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Keys => "keys",
            Self::Rewrap => "keys/rewrap",
            Self::Seal => "seal",
            Self::Open => "open",
            Self::Token => "token",
            Self::Healthz => "healthz",
            Self::Unknown => "unknown",
        }
    }
}

/// One request's log line (data-model.md `RequestLog`). Only the allowlisted keys exist
/// as fields; nothing else can be written.
pub struct RequestLog {
    id: String,
    endpoint: Endpoint,
    started: Instant,
    caller: Option<String>,
    tenant: Option<String>,
    fields: Option<Vec<String>>,
    items: Option<usize>,
    req_bytes: usize,
    kid: Option<String>,
}

impl RequestLog {
    /// Starts the clock for a request.
    pub fn new(id: String, endpoint: Endpoint) -> Self {
        Self {
            id,
            endpoint,
            started: Instant::now(),
            caller: None,
            tenant: None,
            fields: None,
            items: None,
            req_bytes: 0,
            kid: None,
        }
    }

    /// The authenticated caller name.
    pub fn set_caller(&mut self, caller: &str) {
        self.caller = Some(caller.to_string());
    }

    /// The validated tenant.
    pub fn set_tenant(&mut self, tenant: &str) {
        self.tenant = Some(tenant.to_string());
    }

    /// The distinct validated field labels, in first-appearance order.
    pub fn set_fields(&mut self, fields: Vec<String>) {
        self.fields = Some(fields);
    }

    /// The number of items in a parsed batch.
    pub fn set_items(&mut self, items: usize) {
        self.items = Some(items);
    }

    /// Body bytes read, or the declared length of an unread or rejected body.
    pub fn set_req_bytes(&mut self, bytes: usize) {
        self.req_bytes = bytes;
    }

    /// The kid of the loaded master key actually used.
    pub fn set_kid(&mut self, kid: &str) {
        self.kid = Some(kid.to_string());
    }

    /// The finished line, with keys in the contract's order.
    pub fn line(&self, status: u16, res_bytes: usize, error: Option<&'static str>) -> String {
        let mut line = String::with_capacity(192);
        line.push('{');
        push_key(&mut line, "id");
        push_string(&mut line, &self.id);
        push_key(&mut line, "endpoint");
        push_string(&mut line, self.endpoint.label());
        if let Some(caller) = &self.caller {
            push_key(&mut line, "caller");
            push_string(&mut line, caller);
        }
        if let Some(tenant) = &self.tenant {
            push_key(&mut line, "tenant");
            push_string(&mut line, tenant);
        }
        if let Some(fields) = &self.fields {
            push_key(&mut line, "fields");
            line.push('[');
            for (index, field) in fields.iter().enumerate() {
                if index > 0 {
                    line.push(',');
                }
                push_string(&mut line, field);
            }
            line.push(']');
        }
        if let Some(items) = self.items {
            push_key(&mut line, "items");
            line.push_str(&items.to_string());
        }
        push_key(&mut line, "req_bytes");
        line.push_str(&self.req_bytes.to_string());
        push_key(&mut line, "res_bytes");
        line.push_str(&res_bytes.to_string());
        push_key(&mut line, "ms");
        line.push_str(&self.started.elapsed().as_millis().to_string());
        push_key(&mut line, "status");
        line.push_str(&status.to_string());
        if let Some(error) = error {
            push_key(&mut line, "error");
            push_string(&mut line, error);
        }
        if let Some(kid) = &self.kid {
            push_key(&mut line, "kid");
            push_string(&mut line, kid);
        }
        line.push('}');
        line
    }
}

/// The request-log slot shared between the request boundary and the handler.
#[derive(Clone)]
pub struct LogSlot(Arc<Mutex<RequestLog>>);

impl LogSlot {
    /// Wraps a new request log.
    pub fn new(log: RequestLog) -> Self {
        Self(Arc::new(Mutex::new(log)))
    }

    /// Updates the log. A lock poisoned by a handler panic still holds only allowlisted
    /// metadata, so it is used as it is.
    pub fn update(&self, f: impl FnOnce(&mut RequestLog)) {
        let mut guard = match self.0.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        f(&mut guard);
    }

    /// Emits the request line at `info`.
    pub fn finish(&self, status: u16, res_bytes: usize, error: Option<&'static str>) {
        let line = {
            let guard = match self.0.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            guard.line(status, res_bytes, error)
        };
        log_line(Level::INFO, &line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[derive(Clone, Default)]
    struct MemorySink {
        lines: Arc<Mutex<Vec<String>>>,
    }

    impl Sink for MemorySink {
        fn write_line(&self, line: &str) {
            self.lines.lock().expect("lines").push(line.to_string());
        }
    }

    fn with_capture(level: LogLevel, f: impl FnOnce()) -> Vec<String> {
        let sink = MemorySink::default();
        tracing::subscriber::with_default(JsonSubscriber::new(sink.clone(), level), f);
        let lines = sink.lines.lock().expect("lines").clone();
        lines
    }

    const ALLOWED: [&str; 12] = [
        "id",
        "endpoint",
        "caller",
        "tenant",
        "fields",
        "items",
        "req_bytes",
        "res_bytes",
        "ms",
        "status",
        "error",
        "kid",
    ];

    #[test]
    fn a_failed_id_source_yields_none() {
        assert_eq!(request_id_with(|_| false), None);
    }

    #[test]
    fn the_id_is_sixteen_lowercase_hex() {
        let id = request_id_with(|bytes| {
            bytes.fill(0xab);
            true
        })
        .expect("id");
        assert_eq!(id, "abababababababab");
        assert_eq!(request_id().expect("id").len(), 16);
    }

    #[test]
    fn a_minimal_line_has_only_the_always_present_keys() {
        let log = RequestLog::new(FALLBACK_ID.to_string(), Endpoint::Unknown);
        let value: Value =
            serde_json::from_str(&log.line(404, 54, Some("not_found"))).expect("json");
        let object = value.as_object().expect("object");
        let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "endpoint",
                "error",
                "id",
                "ms",
                "req_bytes",
                "res_bytes",
                "status"
            ]
        );
        assert_eq!(value["id"], "0000000000000000");
        assert_eq!(value["endpoint"], "unknown");
        assert_eq!(value["status"], 404);
        assert_eq!(value["error"], "not_found");
        assert_eq!(value["res_bytes"], 54);
    }

    #[test]
    fn a_full_line_has_every_allowed_key_in_contract_order() {
        let mut log = RequestLog::new("0123456789abcdef".to_string(), Endpoint::Seal);
        log.set_caller("caller-01234567");
        log.set_tenant("acme");
        log.set_fields(vec!["national_id".to_string(), "email".to_string()]);
        log.set_items(2);
        log.set_req_bytes(231);
        log.set_kid("0123456789abcdef");
        let line = log.line(200, 196, None);
        let value: Value = serde_json::from_str(&line).expect("json");
        for key in value.as_object().expect("object").keys() {
            assert!(ALLOWED.contains(&key.as_str()), "unexpected key");
        }
        assert!(value.get("error").is_none());
        assert_eq!(value["fields"], serde_json::json!(["national_id", "email"]));
        assert_eq!(value["items"], 2);
        assert_eq!(value["kid"], "0123456789abcdef");
        let ms = value["ms"].as_u64().expect("ms");
        let expected = format!(
            "{{\"id\":\"0123456789abcdef\",\"endpoint\":\"seal\",\"caller\":\"caller-01234567\",\"tenant\":\"acme\",\"fields\":[\"national_id\",\"email\"],\"items\":2,\"req_bytes\":231,\"res_bytes\":196,\"ms\":{ms},\"status\":200,\"kid\":\"0123456789abcdef\"}}"
        );
        assert_eq!(line, expected);
    }

    #[test]
    fn endpoints_map_from_paths() {
        let table = [
            ("/v1/vault/keys", "keys"),
            ("/v1/vault/keys/rewrap", "keys/rewrap"),
            ("/v1/vault/seal", "seal"),
            ("/v1/vault/open", "open"),
            ("/v1/vault/token", "token"),
            ("/healthz", "healthz"),
            ("/v1/vault/seal/", "unknown"),
            ("/", "unknown"),
        ];
        for (path, label) in table {
            assert_eq!(Endpoint::from_path(path).label(), label);
        }
    }

    #[test]
    fn startup_and_warning_lines_are_the_fixed_text() {
        let bind: std::net::SocketAddr = "127.0.0.1:8090".parse().expect("addr");
        assert_eq!(
            startup_line(&bind, LogLevel::Info),
            r#"{"event":"startup","bind":"127.0.0.1:8090","log_level":"info"}"#
        );
        assert_eq!(
            warning_line(),
            r#"{"event":"non_loopback_warning","message":"OPP vault is bound to a non-loopback address. The vault must not be exposed to the public internet: run it on a private network behind a reverse proxy that handles TLS and access control."}"#
        );
    }

    #[test]
    fn library_targets_never_reach_the_sink() {
        let lines = with_capture(LogLevel::Info, || {
            tracing::event!(target: "hyper", Level::ERROR, { line = "library line" }, "x");
            tracing::event!(target: "opp", Level::ERROR, { line = "proxy line" }, "x");
            tracing::error!(line = "module-path target");
            log_line(Level::INFO, "vault line");
        });
        assert_eq!(lines, ["vault line"]);
    }

    #[test]
    fn only_the_line_field_is_written() {
        let lines = with_capture(LogLevel::Info, || {
            tracing::event!(target: TARGET, Level::INFO, { other = "not written" }, "message text");
            tracing::event!(target: TARGET, Level::INFO, { line = ?"debug form" }, "x");
        });
        assert!(lines.is_empty());
    }

    #[test]
    fn levels_filter_as_configured() {
        let emit = || {
            log_line(Level::ERROR, "e");
            log_line(Level::WARN, "w");
            log_line(Level::INFO, "i");
        };
        assert_eq!(with_capture(LogLevel::Error, emit), ["e"]);
        assert_eq!(with_capture(LogLevel::Warn, emit), ["e", "w"]);
        assert_eq!(with_capture(LogLevel::Info, emit), ["e", "w", "i"]);
    }

    #[test]
    fn the_slot_emits_one_line_and_survives_a_poisoned_lock() {
        let lines = with_capture(LogLevel::Info, || {
            let slot = LogSlot::new(RequestLog::new(
                "0123456789abcdef".to_string(),
                Endpoint::Open,
            ));
            let inner = slot.clone();
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                inner.update(|_| std::panic::resume_unwind(Box::new(())));
            }));
            slot.update(|log| log.set_items(3));
            slot.finish(500, 55, Some("internal"));
        });
        assert_eq!(lines.len(), 1);
        let value: Value = serde_json::from_str(&lines[0]).expect("json");
        assert_eq!(value["status"], 500);
        assert_eq!(value["error"], "internal");
        assert_eq!(value["items"], 3);
    }
}
