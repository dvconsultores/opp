//! The streaming path (003 D2–D12): first-event gate, unfold body, restore, flush events.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;
use opp::{StreamField, StreamKey, StreamRestorer};
use reqwest::Response as UpstreamResponse;
use serde_json::{json, Value};

use crate::config::Settings;
use crate::error;
use crate::logging::{RequestLog, StreamHandover};
use crate::sse::{SseEvent, SseParser};
use crate::upstream;

/// The per-stream state owned by the response body (003 D2, D14).
pub struct StreamState {
    response: UpstreamResponse,
    parser: SseParser,
    restorer: StreamRestorer,
    masked: opp::Masked,
    log: Option<RequestLog>,
    emitted: usize,
    pending: VecDeque<Vec<u8>>,
    envelopes: BTreeMap<usize, Value>,
    seen: BTreeMap<usize, BTreeSet<StreamKey>>,
    timeout: Duration,
    max_event: usize,
    flushed: bool,
    done: bool,
    used: BTreeSet<usize>,
    finished: BTreeSet<usize>,
    end_status: u16,
}

/// The gate: send, validate the reply and wait for the first event (003 D4).
pub async fn start(
    client: &reqwest::Client,
    settings: &Settings,
    headers: &HeaderMap,
    payload: Vec<u8>,
    masked: opp::Masked,
    handover: &StreamHandover,
    req_bytes: usize,
) -> Response {
    let Some(endpoint) = settings.chat_endpoint() else {
        return error::fixed_response(error::UPSTREAM_UNREACHABLE);
    };
    let mut request = client
        .post(endpoint.clone())
        .header(header::CONTENT_TYPE, "application/json")
        .body(payload);
    if let Some(value) = headers.get(header::AUTHORIZATION) {
        request = request.header(header::AUTHORIZATION, value.clone());
    }
    let accept = headers
        .get(header::ACCEPT)
        .cloned()
        .unwrap_or_else(|| HeaderValue::from_static("application/json"));
    request = request.header(header::ACCEPT, accept);

    let response = match tokio::time::timeout(settings.upstream_timeout, request.send()).await {
        Err(_) => return error::fixed_response(error::UPSTREAM_TIMEOUT),
        Ok(Err(_)) => return error::fixed_response(error::UPSTREAM_UNREACHABLE),
        Ok(Ok(response)) => response,
    };
    let status = response.status();
    if !status.is_success() {
        let upstream_type = response.headers().get(header::CONTENT_TYPE).cloned();
        let bytes = match tokio::time::timeout(
            settings.upstream_timeout,
            upstream::read_body(response, settings.max_upstream_body_bytes),
        )
        .await
        {
            Err(_) => return error::fixed_response(error::UPSTREAM_TIMEOUT),
            Ok(Err(upstream::ReadError::TooLarge)) => {
                return error::fixed_response(error::UPSTREAM_BODY_TOO_LARGE)
            }
            Ok(Err(upstream::ReadError::Unreachable)) => {
                return error::fixed_response(error::UPSTREAM_UNREACHABLE)
            }
            Ok(Ok(bytes)) => bytes,
        };
        let mut reply = Response::new(Body::from(bytes));
        *reply.status_mut() = status;
        if let Some(value) = upstream_type {
            reply.headers_mut().insert(header::CONTENT_TYPE, value);
        }
        return reply;
    }
    let is_sse = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .eq_ignore_ascii_case("text/event-stream")
        });
    if !is_sse {
        return error::fixed_response(error::UPSTREAM_INVALID_RESPONSE);
    }

    let host = endpoint.host_str().map(str::to_string);
    let mut state = StreamState {
        response,
        parser: SseParser::default(),
        restorer: StreamRestorer::new(),
        masked,
        log: None,
        emitted: 0,
        pending: VecDeque::new(),
        envelopes: BTreeMap::new(),
        seen: BTreeMap::new(),
        timeout: settings.upstream_timeout,
        max_event: settings.max_upstream_body_bytes,
        flushed: false,
        done: false,
        used: BTreeSet::new(),
        finished: BTreeSet::new(),
        end_status: 200,
    };

    // Wait for the first event; any failure here is a 002 error before the first byte.
    loop {
        match tokio::time::timeout(settings.upstream_timeout, state.response.chunk()).await {
            Err(_) => return error::fixed_response(error::UPSTREAM_TIMEOUT),
            Ok(Err(_)) => return error::fixed_response(error::UPSTREAM_UNREACHABLE),
            Ok(Ok(None)) => return error::fixed_response(error::UPSTREAM_INVALID_RESPONSE),
            Ok(Ok(Some(chunk))) => {
                if state.parser.buffered() + chunk.len() > state.max_event {
                    return error::fixed_response(error::UPSTREAM_BODY_TOO_LARGE);
                }
                let events = state.parser.push(&chunk);
                for event in events {
                    state.handle_event(event);
                }
                if !state.pending.is_empty() {
                    break;
                }
            }
        }
    }

    let Some(mut log) = handover.take() else {
        return error::fixed_response(error::MASKING_FAILED);
    };
    log.set_req_bytes(req_bytes);
    log.set_counts(state.masked.counts);
    if let Some(host) = host {
        log.set_upstream_host(&host);
    }
    state.log = Some(log);

    let body = Body::from_stream(futures_util::stream::unfold(
        Some(state),
        |state| async move {
            let mut state = state?;
            state
                .next_frame()
                .await
                .map(|frame| (Ok::<Bytes, io::Error>(frame), Some(state)))
        },
    ));
    let mut response = Response::new(body);
    *response.status_mut() = StatusCode::OK;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream"),
    );
    response
}

impl StreamState {
    /// One frame, or `None` when the stream is over (the guard has then logged).
    async fn next_frame(&mut self) -> Option<Bytes> {
        loop {
            if let Some(frame) = self.pending.pop_front() {
                self.emitted += frame.len();
                return Some(Bytes::from(frame));
            }
            if self.flushed {
                if let Some(log) = self.log.as_mut() {
                    log.set_res_bytes(self.emitted);
                    log.finish(self.end_status);
                }
                return None;
            }
            match tokio::time::timeout(self.timeout, self.response.chunk()).await {
                Err(_) => {
                    self.end_status = 504;
                    self.flush_all();
                }
                Ok(Err(_)) => {
                    self.end_status = 502;
                    self.flush_all();
                }
                Ok(Ok(None)) => {
                    // Completed: [DONE], or every choice seen reported finish_reason.
                    let all_finished = self.used.iter().all(|index| self.finished.contains(index));
                    self.end_status = if self.done || all_finished { 200 } else { 502 };
                    self.flush_all();
                }
                Ok(Ok(Some(chunk))) => {
                    if self.parser.buffered() + chunk.len() > self.max_event {
                        self.end_status = 502;
                        self.flush_all();
                        continue;
                    }
                    let events = self.parser.push(&chunk);
                    for event in events {
                        self.handle_event(event);
                    }
                }
            }
        }
    }

    fn flush_all(&mut self) {
        if self.flushed {
            return;
        }
        let keys: Vec<StreamKey> = self.seen.values().flatten().copied().collect();
        let mut frames = self.flush_keys(keys);
        self.pending
            .append(&mut VecDeque::from(std::mem::take(&mut frames)));
        self.flushed = true;
    }

    fn flush_keys(&mut self, keys: Vec<StreamKey>) -> Vec<Vec<u8>> {
        let mut ordered: Vec<StreamKey> = keys;
        ordered.sort();
        ordered.dedup();
        let mut frames = Vec::new();
        for key in ordered {
            for set in self.seen.values_mut() {
                set.remove(&key);
            }
            let text = self.restorer.flush(&self.masked.mapping, key);
            if text.is_empty() {
                continue;
            }
            let envelope = self.envelopes.get(&key.choice).cloned().unwrap_or_default();
            frames.push(synthetic_event(&envelope, key, &text));
        }
        frames
    }

    fn handle_event(&mut self, event: SseEvent) {
        let Some(data) = event.data.as_deref() else {
            self.pending.push_back(event.raw);
            return;
        };
        if data.trim() == "[DONE]" {
            self.done = true;
            let keys: Vec<StreamKey> = self.seen.values().flatten().copied().collect();
            for frame in self.flush_keys(keys) {
                self.pending.push_back(frame);
            }
            self.pending.push_back(event.raw);
            self.flushed = true;
            return;
        }
        let Ok(mut value) = serde_json::from_str::<Value>(data) else {
            self.pending.push_back(event.raw);
            return;
        };
        let envelope = value.clone();
        let Some(choices) = value.get_mut("choices").and_then(Value::as_array_mut) else {
            self.pending.push_back(event.raw);
            return;
        };
        let mut changed = false;
        let mut flush_frames: Vec<Vec<u8>> = Vec::new();
        for choice in choices.iter_mut() {
            let index = choice
                .get("index")
                .and_then(Value::as_u64)
                .unwrap_or_default() as usize;
            self.envelopes.insert(index, envelope.clone());
            let finish = choice
                .get("finish_reason")
                .is_some_and(|reason| !reason.is_null());
            self.used.insert(index);
            if finish {
                self.finished.insert(index);
            }
            if let Some(delta) = choice.get_mut("delta") {
                changed |= self.feed_delta(index, delta);
            }
            if finish {
                let keys: Vec<StreamKey> = self
                    .seen
                    .remove(&index)
                    .map(|set| set.into_iter().collect())
                    .unwrap_or_default();
                for key in keys {
                    let flushed = self.restorer.flush(&self.masked.mapping, key);
                    if flushed.is_empty() {
                        continue;
                    }
                    if attach_flush(choice, key, &flushed) {
                        changed = true;
                    } else {
                        let envelope = self.envelopes.get(&index).cloned().unwrap_or_default();
                        flush_frames.push(synthetic_event(&envelope, key, &flushed));
                    }
                }
            }
        }
        for frame in flush_frames {
            self.pending.push_back(frame);
        }
        if changed {
            self.pending.push_back(encode(&value));
        } else {
            self.pending.push_back(event.raw);
        }
    }

    fn feed_delta(&mut self, choice: usize, delta: &mut Value) -> bool {
        let mut changed = false;
        for (name, field) in [
            ("content", StreamField::Content),
            ("reasoning_content", StreamField::ReasoningContent),
            ("refusal", StreamField::Refusal),
        ] {
            let key = StreamKey {
                choice,
                field,
                tool_call: 0,
            };
            if let Some(Value::String(text)) = delta.get_mut(name) {
                let out = self.restorer.feed(&self.masked.mapping, key, text);
                if out != *text {
                    *text = out;
                    changed = true;
                }
                self.seen.entry(choice).or_default().insert(key);
            }
        }
        if let Some(tool_calls) = delta.get_mut("tool_calls").and_then(Value::as_array_mut) {
            for tool_call in tool_calls.iter_mut() {
                let tool = tool_call
                    .get("index")
                    .and_then(Value::as_u64)
                    .unwrap_or_default() as usize;
                let key = StreamKey {
                    choice,
                    field: StreamField::Arguments,
                    tool_call: tool,
                };
                let Some(function) = tool_call.get_mut("function") else {
                    continue;
                };
                if let Some(Value::String(text)) = function.get_mut("arguments") {
                    let out = self.restorer.feed(&self.masked.mapping, key, text);
                    if out != *text {
                        *text = out;
                        changed = true;
                    }
                    self.seen.entry(choice).or_default().insert(key);
                }
            }
        }
        changed
    }
}

/// Appends a flushed tail to the field the finish event already carries (S1).
fn attach_flush(choice: &mut Value, key: StreamKey, flushed: &str) -> bool {
    let Some(delta) = choice.get_mut("delta") else {
        return false;
    };
    let name = match key.field {
        StreamField::Content => "content",
        StreamField::ReasoningContent => "reasoning_content",
        StreamField::Refusal => "refusal",
        StreamField::Arguments => {
            let Some(tool_calls) = delta.get_mut("tool_calls").and_then(Value::as_array_mut) else {
                return false;
            };
            for tool_call in tool_calls.iter_mut() {
                if tool_call.get("index").and_then(Value::as_u64) != Some(key.tool_call as u64) {
                    continue;
                }
                let Some(function) = tool_call.get_mut("function") else {
                    continue;
                };
                if let Some(Value::String(text)) = function.get_mut("arguments") {
                    text.push_str(flushed);
                    return true;
                }
            }
            return false;
        }
    };
    if let Some(Value::String(text)) = delta.get_mut(name) {
        text.push_str(flushed);
        return true;
    }
    false
}

/// Builds one synthetic flush event (003 D7).
fn synthetic_event(envelope: &Value, key: StreamKey, text: &str) -> Vec<u8> {
    let mut event = serde_json::Map::new();
    for name in ["id", "object", "created", "model"] {
        if let Some(value) = envelope.get(name) {
            event.insert(name.to_string(), value.clone());
        }
    }
    let mut delta = serde_json::Map::new();
    match key.field {
        StreamField::Content => {
            delta.insert("content".to_string(), json!(text));
        }
        StreamField::ReasoningContent => {
            delta.insert("reasoning_content".to_string(), json!(text));
        }
        StreamField::Refusal => {
            delta.insert("refusal".to_string(), json!(text));
        }
        StreamField::Arguments => {
            let mut function = serde_json::Map::new();
            function.insert("arguments".to_string(), json!(text));
            let mut tool_call = serde_json::Map::new();
            tool_call.insert("index".to_string(), json!(key.tool_call));
            tool_call.insert("function".to_string(), Value::Object(function));
            delta.insert(
                "tool_calls".to_string(),
                Value::Array(vec![Value::Object(tool_call)]),
            );
        }
    }
    let choice = json!({"index": key.choice, "delta": Value::Object(delta), "finish_reason": null});
    event.insert("choices".to_string(), Value::Array(vec![choice]));
    encode(&Value::Object(event))
}

fn encode(value: &Value) -> Vec<u8> {
    format!(
        "data: {}\n\n",
        serde_json::to_string(value).unwrap_or_default()
    )
    .into_bytes()
}
