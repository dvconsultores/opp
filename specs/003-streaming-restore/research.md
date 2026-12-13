# Research

## R1. How to build an incremental response body with the pinned crates

- **Decision**: `futures-util 0.3` in the server only, `default-features = false`, no
  features, used with `futures_util::stream::unfold` and `axum::body::Body::from_stream`.
- **Rationale**: axum 0.8.9 exposes no way to build an incremental body without a
  `Stream`: `Body::from_stream` requires `futures_core::stream::TryStream`, and a custom
  `HttpBody` cannot be written because `Frame` is not re-exported. `futures-util` is
  already in the tree through axum, and `unfold` with an async closure is a few lines.
- **Verified features**: with `default-features = false` and no feature list, a scratch
  test compiled `futures_util::stream::unfold` plus `Body::from_stream` (zero features).
- **Evidence (compiler errors from the probes, later removed from the tree)**:

  ```text
  error[E0277]: the trait bound
  `std::iter::Empty<Result<axum::body::Bytes, std::io::Error>>:
  futures_core::stream::TryStream` is not satisfied
    --> Body::from_stream(...)
  error[E0432]: unresolved import `axum::body::Frame`
    --> use axum::body::{Body, Bytes, Frame, HttpBody};
    = note: no `Frame` in `body`
  error[E0433]: cannot find `http_body` in `axum`
    --> impl axum::http_body::Body for Probe
  ```

- **Also verified**: reqwest's `bytes_stream()` needs the `stream` feature (not enabled;
  002's D2 pins `features = ["rustls"]`), while `Response::chunk()` is ungated — the
  unfold uses `chunk()`.
- **Alternatives considered**: `http-body` (custom `HttpBody`, more hand-written state);
  reqwest `stream` + `futures-util` (an extra feature for no gain); tokio channel + task
  (cancellation would race the receiver instead of depending on drop).

## R2. Core `StreamRestorer`

- **Decision**: a new public core type (`src/stream.rs`) built from `&Mapping`; `feed`
  returns safe text, `flush` drains one key, `flush_all` drains all. It reuses 001's
  tolerant matching and placeholder grammar; it never exposes mapping values except
  through the restored text.
- **Rationale**: the restore rule must be shared by streaming and non-streaming
  requests; doing it in the core keeps the server free of masking knowledge and makes the
  exhaustive split tests unit tests rather than integration tests.
- **Split correctness**: `feed` holds the longest suffix that could still be the start of
  a tolerant placeholder (bounded by 128 bytes, D9). The concatenation of `feed`+`flush`
  output equals `restore_response` on the concatenated input (property tested at every
  split position).
- **Alternatives**: restore in the server (duplicates tolerant matching); per-event full
  buffer (breaks streaming and memory bounds).

## R3. Synthetic flush event

- **Decision**: when a trigger has no field for held text, emit one `data:` event per
  held key before the trigger, copying the last envelope for that choice and carrying
  only the held text in the same field (shape in `contracts/http.md`).
- **Rationale**: the OpenAI stream requires the caller to see deltas in the right field;
  inventing a new field would break clients.
- **Alternatives**: append held text to the next fragment (not possible at `[DONE]` or
  end of stream); drop the tail (violates FR-005).

## R4. Log handover

- **Decision**: the middleware owns the guard until the handler takes it from a request
  extension slot; after the response the middleware takes whatever is left. `None` means
  the body owns it.
- **Rationale**: the log must be written when the stream ends, not when the handler
  returns; the slot is the only shared point between middleware and handler in axum 0.8
  without changing the router shape.
- **Alternatives**: the handler creates the guard (loses the middleware's status/size
  bookkeeping and the 002 parity for fallbacks); a response extension marker only
  (cannot carry the guard before the response is built).

## R5. SSE parsing

- **Decision**: a small byte-level parser; `\n`, `\r\n`, `\r`; multi-line `data:` joined
  with `\n`; blank line ends an event; other lines kept verbatim.
- **Rationale**: the event text is needed for restore, and the raw bytes are needed for
  byte-for-byte forwarding of unchanged events (001 D7(a) rule).
- **Alternatives**: a crate (not allowed); splitting only on `\n` (misses `\r`).

## R6. Timeouts and size limits

- **Decision**: per-event size limit and per-gap timeout, as clarified; the first-event
  wait is timed from sending the request.
- **Rationale**: a total budget would cut long legitimate replies; an idle model should
  time out, a busy one should not.
- **Alternatives**: total deadline (rejected by the clarification); no timeout (hangs).

## R7. Back-pressure

- **Decision**: `unfold` polls `Response::chunk()` only when the caller consumes the next
  frame; the parser buffer holds at most one event plus its lines.
- **Rationale**: no unbounded queue; the caller's pace limits the upstream read.
- **Alternatives**: channel + task (a queue to bound, cancellation by racing).

## R8. Cancellation by drop

- **Decision**: the unfold state owns the response, the restorer, the `Masked` value and
  the guard; dropping the body drops all four. The `Response` drop closes the upstream
  connection, `Masked` wipes, `RequestLog`'s `Drop` emits 499.
- **Rationale**: no abort handles or task lifetimes; the test
  `disconnect_mid_stream_cancels_upstream` proves it with channels and no sleeps.
- **Alternatives**: abort a spawned task (same effect, more machinery).

## R9. Stream latency

- **Decision**: an ignored release test measures per-event added latency (event sent by
  the mock to the caller reading it); p95 under 5 ms.
- **Rationale**: SC-007; a stream must not add noticeable delay per token.
- **Alternatives**: throughput test (less meaningful for a relay).
