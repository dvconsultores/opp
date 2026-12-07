//! OPP's own log output (D3, D17).
//!
//! A hand-made `tracing::Subscriber` accepts only the exact target `opp`, so library
//! events never reach the sink by construction. Each accepted event carries a single
//! pre-serialized JSON string in its `line` field; the sink writes it as one line.

use std::io::Write;
use std::time::Instant;

use serde_json::{json, Value};
use tracing::field::{Field, Visit};
use tracing::level_filters::LevelFilter;
use tracing::span::{Attributes, Id, Record};
use tracing::subscriber::Interest;
use tracing::{Event, Level, Metadata, Subscriber};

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

/// The subscriber: accepts only the exact target `opp` at or below `max_level` (D3).
pub struct JsonSubscriber<S: Sink> {
    sink: S,
    max_level: LevelFilter,
}

impl<S: Sink> JsonSubscriber<S> {
    /// Creates a subscriber writing to `sink` and filtering at `max_level`.
    pub fn new(sink: S, max_level: LevelFilter) -> Self {
        Self { sink, max_level }
    }
}

impl<S: Sink + 'static> Subscriber for JsonSubscriber<S> {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.target() == "opp" && LevelFilter::from_level(*metadata.level()) <= self.max_level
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

/// Installs the production subscriber globally, at `level`.
pub fn init(level: LevelFilter) -> Result<(), tracing::subscriber::SetGlobalDefaultError> {
    tracing::subscriber::set_global_default(JsonSubscriber::new(StdoutSink, level))
}

/// Emits one OPP event carrying a pre-serialized JSON line.
pub fn log_line(level: Level, line: &str) {
    match level {
        Level::ERROR => {
            tracing::event!(target: "opp", Level::ERROR, { line = line }, "opp log line")
        }
        Level::WARN => tracing::event!(target: "opp", Level::WARN, { line = line }, "opp log line"),
        _ => tracing::event!(target: "opp", Level::INFO, { line = line }, "opp log line"),
    }
}

/// Per-request data the handler attaches to its response for the log line (D17).
#[derive(Clone, Debug, Default)]
pub struct RequestMeta {
    /// Request body bytes read from the caller.
    pub req_bytes: usize,
    /// Core counts, when masking ran.
    pub counts: Option<opp::Counts>,
    /// Upstream host, when a call was attempted.
    pub upstream_host: Option<String>,
}

/// The id used when id generation fails (A3); the request still gets one log line.
pub const FALLBACK_ID: &str = "0000000000000000";

/// 16 lowercase hex characters from 8 random bytes (D16); `None` on failure.
pub fn request_id() -> Option<String> {
    request_id_with(|bytes| getrandom::fill(bytes).is_ok())
}

/// The injectable part of [`request_id`]: the fill function decides success.
fn request_id_with(fill: impl FnOnce(&mut [u8]) -> bool) -> Option<String> {
    let mut bytes = [0u8; 8];
    if !fill(&mut bytes) {
        return None;
    }
    let mut id = String::with_capacity(16);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(id, "{byte:02x}");
    }
    Some(id)
}

/// The request-log slot a streaming handler takes over (003 D3).
#[derive(Clone)]
pub struct StreamHandover(pub std::sync::Arc<std::sync::Mutex<Option<RequestLog>>>);

impl StreamHandover {
    /// Takes the guard; `None` once the stream body owns it.
    pub fn take(&self) -> Option<RequestLog> {
        self.0.lock().ok()?.take()
    }
}

/// The fixed non-loopback warning message (contracts/http.md, FR-022).
pub const NON_LOOPBACK_WARNING: &str = "OPP is bound to a non-loopback address. OPP must not be exposed to the public internet: run it on a private network behind a reverse proxy that handles TLS and access control.";

fn level_name(level: LevelFilter) -> &'static str {
    match level {
        LevelFilter::ERROR => "error",
        LevelFilter::WARN => "warn",
        _ => "info",
    }
}

/// The startup line (D19, contracts/http.md).
pub fn startup_line(
    bind: &std::net::SocketAddr,
    upstream_host: &str,
    transcription_host: Option<&str>,
    level: LevelFilter,
) -> String {
    let mut line = json!({
        "event": "startup",
        "bind": bind.to_string(),
        "upstream_host": upstream_host,
        "log_level": level_name(level),
    });
    if let Some(host) = transcription_host {
        line["transcription_host"] = json!(host);
    }
    line.to_string()
}

/// The external-transcription warning line (005 D7, pinned text).
pub fn transcription_warning_line() -> String {
    json!({
        "event": "external_transcription_warning",
        "message": "OPP is configured to send audio to an external transcription host. Audio, including names spoken in it, reaches that provider unmasked."
    })
    .to_string()
}

/// The non-loopback warning line (D19, FR-022).
pub fn warning_line() -> String {
    json!({"event": "non_loopback_warning", "message": NON_LOOPBACK_WARNING}).to_string()
}

/// One request's log line. `finish` emits; dropping without finishing emits status 499
/// (the caller disconnected; D17, D18).
pub struct RequestLog {
    id: String,
    started: Instant,
    status: Option<u16>,
    req_bytes: usize,
    res_bytes: usize,
    upstream_host: Option<String>,
    counts: Option<opp::Counts>,
    emitted: bool,
}

impl RequestLog {
    /// Starts the clock for a request id (D16).
    pub fn new(id: String) -> Self {
        Self {
            id,
            started: Instant::now(),
            status: None,
            req_bytes: 0,
            res_bytes: 0,
            upstream_host: None,
            counts: None,
            emitted: false,
        }
    }

    /// The request id, for tests to filter lines.
    pub fn request_id(&self) -> &str {
        &self.id
    }

    /// Records the number of bytes read from the caller.
    pub fn set_req_bytes(&mut self, bytes: usize) {
        self.req_bytes = bytes;
    }

    /// Records the number of bytes written to the caller.
    pub fn set_res_bytes(&mut self, bytes: usize) {
        self.res_bytes = bytes;
    }

    /// Records the upstream host, when a call was attempted.
    pub fn set_upstream_host(&mut self, host: &str) {
        self.upstream_host = Some(host.to_string());
    }

    /// Records the core's counts, when masking ran.
    pub fn set_counts(&mut self, counts: opp::Counts) {
        self.counts = Some(counts);
    }

    /// Finishes the request with `status` and emits the line.
    pub fn finish(&mut self, status: u16) {
        self.status = Some(status);
        self.emit();
    }

    fn line(&self) -> String {
        let mut map = serde_json::Map::new();
        map.insert("id".to_string(), json!(self.id));
        map.insert("status".to_string(), json!(self.status.unwrap_or(499)));
        map.insert(
            "ms".to_string(),
            json!(u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)),
        );
        map.insert("req_bytes".to_string(), json!(self.req_bytes));
        map.insert("res_bytes".to_string(), json!(self.res_bytes));
        if let Some(host) = &self.upstream_host {
            map.insert("upstream_host".to_string(), json!(host));
        }
        if let Some(counts) = &self.counts {
            map.insert("messages".to_string(), json!(counts.messages));
            map.insert("entities".to_string(), json!(counts.entities));
            map.insert("blocks".to_string(), json!(counts.blocks));
            map.insert("fields".to_string(), json!(counts.fields));
            map.insert("rows".to_string(), json!(counts.rows));
        }
        serde_json::to_string(&Value::Object(map)).unwrap_or_default()
    }

    fn emit(&mut self) {
        if self.emitted {
            return;
        }
        self.emitted = true;
        log_line(Level::INFO, &self.line());
    }
}

impl Drop for RequestLog {
    fn drop(&mut self) {
        if self.status.is_none() {
            self.status = Some(499);
        }
        self.emit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct MemorySink {
        lines: Arc<Mutex<Vec<String>>>,
    }

    impl Sink for MemorySink {
        fn write_line(&self, line: &str) {
            self.lines.lock().expect("lines").push(line.to_string());
        }
    }

    impl MemorySink {
        fn lines(&self) -> Vec<String> {
            self.lines.lock().expect("lines").clone()
        }
    }

    fn with_capture(f: impl FnOnce()) -> Vec<String> {
        let sink = MemorySink::default();
        tracing::subscriber::with_default(JsonSubscriber::new(sink.clone(), LevelFilter::TRACE), f);
        sink.lines()
    }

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
    }

    #[test]
    fn the_fallback_line_has_zeros_and_500() {
        let lines = with_capture(|| {
            let mut log = RequestLog::new(FALLBACK_ID.to_string());
            log.finish(500);
        });
        let value: Value = serde_json::from_str(&lines[0]).expect("json line");
        assert_eq!(value["id"], "0000000000000000");
        assert_eq!(value["status"], 500);
    }

    #[test]
    fn the_line_has_the_contract_keys() {
        let lines = with_capture(|| {
            let mut log = RequestLog::new("0123456789abcdef".to_string());
            log.set_req_bytes(10);
            log.set_res_bytes(20);
            log.set_upstream_host("api.deepseek.com");
            log.set_counts(opp::Counts {
                messages: 2,
                entities: 1,
                blocks: 0,
                fields: 0,
                rows: 0,
            });
            log.finish(200);
        });
        assert_eq!(lines.len(), 1);
        let value: Value = serde_json::from_str(&lines[0]).expect("json line");
        assert_eq!(value["id"], "0123456789abcdef");
        assert_eq!(value["status"], 200);
        assert!(value["ms"].is_number());
        assert_eq!(value["req_bytes"], 10);
        assert_eq!(value["res_bytes"], 20);
        assert_eq!(value["upstream_host"], "api.deepseek.com");
        assert_eq!(value["messages"], 2);
        assert_eq!(value["entities"], 1);
        assert!(value.get("blocks").is_some());
    }

    #[test]
    fn dropping_without_finishing_logs_499() {
        let lines = with_capture(|| {
            let log = RequestLog::new("disconnect".to_string());
            drop(log);
        });
        assert_eq!(lines.len(), 1);
        let value: Value = serde_json::from_str(&lines[0]).expect("json line");
        assert_eq!(value["status"], 499);
        assert!(value.get("upstream_host").is_none());
        assert!(value.get("messages").is_none());
    }

    #[test]
    fn finish_twice_emits_once() {
        let lines = with_capture(|| {
            let mut log = RequestLog::new("once".to_string());
            log.finish(204);
            log.finish(204);
        });
        assert_eq!(lines.len(), 1);
    }

    #[test]
    fn library_targets_are_dropped() {
        let lines = with_capture(|| {
            tracing::event!(target: "axum::serve", Level::TRACE, "library noise");
            tracing::event!(target: "reqwest::connect", Level::DEBUG, "library noise");
            tracing::event!(
                target: "opportunity",
                Level::INFO,
                { line = "library noise" },
                "library noise"
            );
        });
        assert!(lines.is_empty(), "{lines:?}");
    }

    #[test]
    fn the_level_filter_is_respected() {
        let sink = MemorySink::default();
        tracing::subscriber::with_default(
            JsonSubscriber::new(sink.clone(), LevelFilter::ERROR),
            || {
                log_line(Level::INFO, "{\"event\":\"info\"}");
                log_line(Level::ERROR, "{\"event\":\"error\"}");
            },
        );
        let lines = sink.lines();
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("error"));
    }

    #[test]
    fn startup_and_warning_lines_match_the_contract() {
        let addr: std::net::SocketAddr = "127.0.0.1:8080".parse().expect("addr");
        let startup: Value = serde_json::from_str(&startup_line(
            &addr,
            "api.deepseek.com",
            Some("stt.example.com"),
            LevelFilter::INFO,
        ))
        .expect("startup json");
        assert_eq!(startup["event"], "startup");
        assert_eq!(startup["bind"], "127.0.0.1:8080");
        assert_eq!(startup["upstream_host"], "api.deepseek.com");
        assert_eq!(startup["transcription_host"], "stt.example.com");
        assert_eq!(startup["log_level"], "info");
        let warning: Value =
            serde_json::from_str(&transcription_warning_line()).expect("warning json");
        assert!(warning["message"]
            .as_str()
            .unwrap_or_default()
            .contains("unmasked"));
        let warning: Value = serde_json::from_str(&warning_line()).expect("warning json");
        assert_eq!(warning["event"], "non_loopback_warning");
        assert_eq!(warning["message"], NON_LOOPBACK_WARNING);
    }
}
