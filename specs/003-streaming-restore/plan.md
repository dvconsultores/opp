# Implementation Plan: Streaming restore

**Branch**: `003-streaming-restore` | **Date**: 2026-12-06 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/003-streaming-restore/spec.md`

## Summary

Add `"stream": true` support to `POST /v1/chat/completions`. Masking is unchanged: the
request is masked in full before anything is sent. A new core type, `StreamRestorer`,
restores placeholders incrementally, holding back the shortest suffix that could still
begin a placeholder of this request, and JSON-escaping values inserted into streamed
tool-call arguments. The server relays the upstream Server-Sent Events as they arrive,
relays unchanged events byte for byte, and synthesizes one flush event when held text has
no field to travel in. The request's log line and mapping move into the response body, so
a stream logs once when it ends and a disconnect drops the upstream call, wipes the
mapping and logs 499. All 002 behavior for non-streaming requests is preserved.

## Technical Context

**Language/Version**: Rust stable 1.100.1, edition 2021 (workspace: root `opp` core and
`server/` package `opp-server`).

**Primary Dependencies**: 002's pinned set (D24) plus `futures-util 0.3` in the server
only, with `default-features = false` and no extra features (verified: `stream::unfold`
and `Body::from_stream` compile with zero features). The core keeps exactly serde_json,
zeroize and getrandom.

**Storage**: none; the mapping lives in memory for one request (spec FR-013).

**Testing**: `cargo test`; in-process server, mock upstream with scripted SSE chunks;
an ignored release perf test for per-event latency.

**Target Platform**: same as 002: one Linux binary behind a private network.

**Project Type**: single binary + core library.

**Performance Goals**: per-event added latency p95 under 5 ms in release (SC-007).

**Constraints**: constitution 1.1.0; Principle XI (no new runtime crate beyond the
approved `futures-util`); the 002 contract for non-streaming requests is unchanged.

**Scale/Scope**: one stream per request, no queueing; back-pressure by polling the
upstream only when the caller consumes the next event.

## Constitution Check

| Principle | Status | How this plan satisfies it |
|---|---|---|
| I. Stateless | PASS | No server state between requests; the mapping is request-scoped (FR-013). |
| II. Memory-only mapping | PASS | `Masked` moves into the stream state and is dropped and wiped at stream end or disconnect (D14). |
| III. No disk | PASS | No storage; nothing written. |
| IV. OPP's own errors | PASS | Stream failures end the stream; no upstream text is copied into an error (D10). |
| V. Untrackable placeholders | PASS | Restore uses 001's placeholders and mapping unchanged. |
| VI. Stateless and memory-only | PASS | No cache; the log line is the only artifact. |
| VII. Nothing sensitive in logs | PASS | Named tests `no_payload_in_logs_stream`, `logs_never_contain_stream_payload` (D15). |
| VIII. Faithful restore | PASS | `StreamRestorer` + named tests `stream_split_at_every_position` (content and arguments), `stream_tolerant_forms_split`, `stream_arguments_escape` (exhaustive split coverage, D15). |
| IX. Drop-in | PASS | Same endpoint; streaming is the standard OpenAI shape; Authorization passed through unchanged. |
| X. Internal network only | PASS | No change to bind, warning or health. |
| XI. Small and boring | PASS | One new approved crate (`futures-util`, already in the tree); no hand-written async, no channels, no tasks. |
| XII. Honest claims | PASS | README streaming section states the non-JSON-event limitation (D16). |
| XIII. Documentation | PASS | README section and contract updated (D16). |
| XIV. Leak tests | PASS | `no_declared_value_in_streamed_outbound_bytes` and the split tests run against the mock; named in D15. |
| XV. Audio | N/A | No audio endpoint in this feature. |

No violations; Complexity Tracking carries the `futures-util` justification.

## Project Structure

### Documentation

```text
specs/003-streaming-restore/
├── spec.md
├── plan.md               # this file
├── research.md           # R1–R9
├── data-model.md         # StreamRestorer, StreamKey, StreamState, handover
├── contracts/http.md     # endpoints, headers, SSE, flush event, core API, log line
├── quickstart.md
├── tasks.md
└── checklists/requirements.md
```

### Source

```text
src/stream.rs             # StreamRestorer (new public core API; no new dependency)
src/lib.rs                # pub mod stream; re-export
server/src/sse.rs         # hand-written SSE parser (bytes -> events)
server/src/stream.rs      # unfold state, first-event gate, flush events, log handover
server/src/chat.rs        # stream branch; 002 path unchanged
server/src/app.rs         # middleware: request log slot, handover
server/src/logging.rs     # RequestLog ownership; StreamHandover type
server/tests/proxy_stream_*.rs
```

## Pinned Decisions

**D1. Core API.** A new public module `src/stream.rs` in the core:

```rust
pub enum StreamField { Content, ReasoningContent, Refusal, Arguments }
pub struct StreamKey { pub choice: usize, pub field: StreamField, pub tool_call: usize }
#[derive(Default)]
pub struct StreamRestorer { /* held tails only */ }
impl StreamRestorer {
    pub fn new() -> Self;
    pub fn feed(&mut self, mapping: &Mapping, key: StreamKey, fragment: &str) -> String;
    pub fn flush(&mut self, mapping: &Mapping, key: StreamKey) -> String;
    pub fn flush_all(&mut self, mapping: &Mapping) -> Vec<(StreamKey, String)>;
}
```

The restorer holds only held tails (upstream text), never mapping values, so the stream
state can own both the mapping and the restorer. Equality property per mode is in
`contracts/http.md`: byte-equal for the three plain-text fields, JSON-equal for
`Arguments`.

`feed` returns the restored text that is safe to send now (possibly empty); `flush`
returns the held tail restored; `flush_all` returns every remaining held text in
deterministic order (choice, then Content, ReasoningContent, Refusal, Arguments, then
tool-call index). `Arguments` mode JSON-escapes inserted values as inside a JSON string
without quotes. Matching is 001's tolerant matching. `Debug` prints counts only. This
extends 001's public API; the contract is in `contracts/http.md`.

**D2. Transport.** `futures_util::stream::unfold` + `axum::body::Body::from_stream`. The
unfold state owns the reqwest `Response`, the parser buffer, the `StreamRestorer`, the
`Masked` value and the `RequestLog` guard. The closure awaits `Response::chunk()` only
when the next frame is polled, so back-pressure is natural. No spawned task, no channel,
no queue.

**D3. Middleware handover.** The middleware creates the `RequestLog`, puts it in a request
extension slot (an `Arc<Mutex<Option<RequestLog>>>`), and runs the request. After the
response it takes the slot:
- `Some(log)` → a non-stream or pre-stream path: exactly 002's behavior (metadata from
  the response extensions, `res_bytes`, `finish(status)`).
- `None` → the stream handler took the guard; the middleware writes no line and
  changes nothing else.

**D4. First-event gate.** The handler validates the upstream status (2xx) and
`Content-Type: text/event-stream`, then waits for the first complete event under
`OPP_UPSTREAM_TIMEOUT_SECS` and the per-event size limit. Any failure there returns the
002 error (504/502/…) before the caller receives a byte, and the guard stays in the
slot. Only then does the handler take the log, build the stream body and return 200. This
keeps FR-014's "before the first byte" semantics possible with HTTP.

**D5. SSE parser.** Hand-written in `server/src/sse.rs`: line endings `\n`, `\r\n`, `\r`;
multi-line `data:` joined with `\n`; blank line ends an event; comments and other fields
(`event:`, `id:`, `retry:`) pass through. Events are kept as their original bytes plus
their parsed data, so an event is forwarded byte-for-byte when restore changes nothing
(001's D7(a) rule).

**D6. Restored fields and keys.** `choices[].delta.content`,
`choices[].delta.reasoning_content`, `choices[].delta.refusal` and
`choices[].delta.tool_calls[].function.arguments`; keys are per choice index, field and
tool-call index. All other fields and all non-data lines pass through unchanged.

**D7. Synthetic flush event.** When held text must be flushed and the trigger has no
field for it (`finish_reason` with an empty delta, `[DONE]`, end of stream), OPP emits one
`data:` event per choice/field/tool-call that has held text, in D1's order, before the
trigger. It copies the last seen envelope for that choice (`id`, `object`, `created`,
`model`), and carries only the held text in the same field; the exact JSON shape and an
example are in `contracts/http.md`.

**D8. Limits and timeouts.** `OPP_MAX_UPSTREAM_BODY_BYTES` applies per event (all of its
lines together); `OPP_UPSTREAM_TIMEOUT_SECS` applies to the wait for the first event and
to every inter-event gap. No total budget, no total deadline, no new variable. Before the
first byte these are 002 errors (502 `upstream_body_too_large`, 504 `upstream_timeout`);
after it they end the stream (after flushing safe held text).

**D9. Hold-back cap.** The tail is capped at 128 bytes per key; when it would grow past
the cap the oldest bytes are sent unrestored. Nothing leaks and 001's guarantee is
untouched for placeholders within 128 bytes.

**D10. Non-SSE 2xx.** A 2xx upstream reply whose `Content-Type` is not
`text/event-stream` is 502 `upstream_invalid_response` at the gate (before the first
byte). After the first byte, a malformed event does not add an error event: it is
forwarded unchanged if not JSON, or ends the stream if it cannot be parsed safely.

**D11. Response headers.** `Content-Type: text/event-stream` plus framing headers only;
nothing else is copied from the upstream.

**D12. Logs.** Exactly one D17 line per request, emitted when the stream ends.
`req_bytes`, counts and `upstream_host` are set when the handler takes the guard;
`res_bytes` is counted as frames are emitted. No event content is logged. The HTTP status
line is always 200; the log status records the outcome: 200 completed (`[DONE]`, or a
clean end with every choice seen finished), 499 caller disconnect (guard `Drop`), 502 an
upstream failure / oversized event / invalid stream after the first byte or a clean end
with an unfinished choice, 504 timeout after the first byte (contract table). Held text is
flushed in every case before the stream closes.

**D13. Dependencies.** 002's D24 plus `futures-util 0.3` in the server only, with
`default-features = false` and no features (verified: `stream::unfold` compiles). The
core dependency set is unchanged. `http-body`, reqwest `stream` and any channel/task
transport are rejected (Complexity Tracking, R1).

**D14. Cancellation by drop.** The unfold state owns the response, the restorer, the
`Masked` value and the guard; dropping the body drops all four: the upstream connection
closes, the mapping is wiped and the guard logs 499. No abort handles, no racing.

**D15. Tests (constitution XIV/VIII/VII).** Named tests: `stream_split_at_every_position`
(content and arguments, two and three chunks), `stream_tolerant_forms_split`,
`stream_arguments_escape`, `stream_multiple_choices_and_tool_calls`,
`stream_flush_at_finish_reason`, `stream_flush_at_done`, `stream_flush_at_end_without_done`,
`events_reach_caller_before_upstream_finishes`, `disconnect_mid_stream_cancels_upstream`,
`no_payload_in_logs_stream`, `logs_never_contain_stream_payload`,
`no_declared_value_in_streamed_outbound_bytes`, `unknown_placeholder_passes_through`,
`non_json_event_passes_through`.

**D16. Documentation.** README gains a streaming section (usage, on-the-fly restore, the
non-JSON-event limitation) and the status note (Docker 004, audio 005).

## Complexity Tracking

| Choice | Why | Rejected alternative |
|---|---|---|
| `futures-util 0.3` (server only) | Needed to build an incremental response body (`Body::from_stream` requires a `TryStream`; axum 0.8.9 does not re-export what a hand-written body needs). It is already in the dependency tree through axum, so it adds no new code to the build. | `http-body` (more hand-written code, also a new direct crate); reqwest `stream` (not needed); channel + spawned task (cancellation would depend on racing the receiver instead of on drop). |
