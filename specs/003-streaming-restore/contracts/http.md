# Streaming contract

This document adds streaming to 002's contract; everything not mentioned here behaves as
in `specs/002-chat-completions-proxy/contracts/http.md`.

## `POST /v1/chat/completions` with `"stream": true`

- The request is masked in full before anything is sent, exactly as a non-streaming
  request; `stream` is passed through as `true`.
- A `"stream": true` request is no longer rejected with `streaming_not_supported`.

### Response headers (toward the caller)

`Content-Type: text/event-stream`, plus the framing headers the HTTP layer adds
(`content-length` is generally absent for a stream; `date` may be present). Nothing else
copied from the upstream.

### Events

- Every SSE event is relayed to the caller as it arrives.
- Restored fields: `choices[].delta.content`, `choices[].delta.reasoning_content`,
  `choices[].delta.refusal`, `choices[].delta.tool_calls[].function.arguments`. Values
  inserted into `function.arguments` are JSON-escaped as inside a JSON string (without the
  surrounding quotes); the other fields get plain text.
- Every other JSON field, and every non-data line (comments, `event:`, `id:`, `retry:`),
  passes through unchanged.
- An event whose text fields restore to the same text is forwarded byte for byte; an
  event is re-serialized only when restore changed something.
- An event whose data is not JSON passes through unchanged (restore cannot apply inside
  it; documented limitation).
- A placeholder not in this request's mapping passes through untouched, even when split
  across events.
- A placeholder split across events is restored across events: the concatenated output
  equals the non-streaming restore. The hold-back tail is capped at 128 bytes per key; the
  oldest bytes are sent unrestored if the cap would be exceeded.
- Held text is flushed when the next fragment for that key arrives, when that choice
  reports `finish_reason`, and at `[DONE]` or end of stream, whichever comes first. Held
  text is never dropped or sent twice.

### Synthetic flush event

When held text must be flushed and the trigger has no field for it (`finish_reason` with
an empty delta, `[DONE]`, end of stream), OPP emits one `data:` event per held key before
the trigger. It copies the last seen envelope for that choice (`id`, `object`, `created`,
`model`) and carries only the held text in the same field.

Example (choice 0 held `Ana Ruiz` in `content`; the trigger was a `finish_reason` event):

```json
{"id":"chatcmpl-abc","object":"chat.completion.chunk","created":1730000000,"model":"deepseek-chat","choices":[{"index":0,"delta":{"content":"Ana Ruiz"},"finish_reason":null}]}
```

For `Arguments`, the same shape carries
`"delta":{"tool_calls":[{"index":0,"function":{"arguments":"Ana Ruiz"}}]}`. Flush events
come in the order: choice index, then `content`, `reasoning_content`, `refusal`,
`tool_calls` by index.

### Parser

Line endings `\n`, `\r\n` and `\r`; multi-line `data:` lines are joined with `\n`; a blank
line ends the event; comments and other fields pass through.

### Limits and timeouts

- `OPP_MAX_UPSTREAM_BODY_BYTES` applies per event (all of its lines together); there is no
  total budget.
- `OPP_UPSTREAM_TIMEOUT_SECS` applies to the wait for the first event and to every gap
  between events; there is no total deadline.

| Situation | Before the first byte | After the first byte |
|---|---|---|
| timeout | 504 `upstream_timeout` | stream ends (held text flushed first) |
| event over the limit | 502 `upstream_body_too_large` | stream ends |
| upstream unreachable / IO error | 502 `upstream_unreachable` | stream ends |
| 2xx without `Content-Type: text/event-stream` | 502 `upstream_invalid_response` | — |
| event data not JSON | passes through unchanged (FR-008) | passes through unchanged |
| 2xx reply that is not a well-formed SSE event stream | 502 `upstream_invalid_response` | stream ends |
| non-2xx upstream | relayed as in 002 | — |

After the first byte, a failure closes the stream after flushing safe held text and never
adds an error event containing input.

### Caller disconnect

Dropping the body drops the upstream request (connection closes), wipes the mapping and
logs status 499.

## Log line

Exactly one D17 line per streaming request, written when the stream ends: `id`,
`status`, `ms`, `req_bytes`, `res_bytes` (bytes actually written to the caller),
`upstream_host` and the five counts when masking ran. No event content. The HTTP status
line is always 200; the log `status` records the outcome:

| Outcome | Log status |
|---|---|
| completed: `[DONE]` arrived, or a clean end where every choice seen reported a non-null `finish_reason` | 200 |
| clean end with at least one choice seen that never reported `finish_reason` | 502 |
| caller disconnected mid-stream | 499 |
| ended after the first byte by an upstream failure, an oversized event or an invalid stream | 502 |
| ended after the first byte by a timeout | 504 |

## Core API contract (`src/stream.rs`)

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

The restorer holds only held tails (upstream text), never mapping values, so the caller
owns the mapping and passes it on every call; a stream state can own both without
borrowing itself.

- `feed` returns restored text safe to send now; `flush` returns the held tail;
  `flush_all` returns every tail in D1 order.
- For one key, all outputs concatenated equal, byte for byte, the plain-text restore of
  the concatenated input for `Content`, `ReasoningContent` and `Refusal`.
- For `Arguments`, the concatenated output parses as JSON equal to the JSON of 001's
  non-streaming restore result for that arguments string (001 re-serializes, so
  whitespace may differ). When the upstream's concatenated arguments are not valid JSON,
  the output equals the plain-text restore with restored values JSON-escaped.
- `Arguments` mode JSON-escapes inserted values; the concatenated arguments stay valid
  JSON whenever the upstream's were.
- The tail cap is 128 bytes; the restorer never exposes mapping values except through the
  returned text; `Debug` prints counts only.
