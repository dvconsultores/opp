# Data Model: Streaming restore

## Core (new public API, `src/stream.rs`)

### `StreamField`

| Variant | Meaning | Insertion mode |
|---|---|---|
| `Content` | `choices[].delta.content` | plain text |
| `ReasoningContent` | `choices[].delta.reasoning_content` | plain text |
| `Refusal` | `choices[].delta.refusal` | plain text |
| `Arguments` | `choices[].delta.tool_calls[].function.arguments` | JSON-escaped (as inside a JSON string, no quotes) |

### `StreamKey`

| Field | Type | Rule |
|---|---|---|
| `choice` | `usize` | `choices[].index` |
| `field` | `StreamField` | one of the four |
| `tool_call` | `usize` | `delta.tool_calls[].index`; ignored for the non-argument fields |

Ordering for `flush_all`: choice index ascending, then field order `Content`,
`ReasoningContent`, `Refusal`, `Arguments`, then tool-call index ascending.

### `StreamRestorer`

| Member | Type | Rule |
|---|---|---|
| `tails` | one held suffix per `StreamKey` | upstream text only; at most 128 bytes each (D9) |

Methods:

- `new() -> StreamRestorer` (and `Default`).
- `feed(&Mapping, key, fragment) -> String`: append the fragment to the key's tail,
  take the longest suffix that could still start a tolerant placeholder, restore
  everything before it and return that text. If the tail would exceed 128 bytes, send the
  oldest bytes unrestored first so the cap holds.
- `flush(&Mapping, key) -> String`: restore and return the held tail (empty when none).
- `flush_all(&Mapping) -> Vec<(StreamKey, String)>`: every non-empty held tail in the
  order above.

The restorer never stores mapping values; it holds only upstream text and receives the
mapping per call, so a stream state can own both.

Invariants: for one key, the concatenation of all `feed` outputs and the final `flush`
output is byte-equal to the plain-text restore of the concatenated input for `Content`,
`ReasoningContent` and `Refusal`; for `Arguments` it parses as JSON equal to 001's
non-streaming restore result (whitespace may differ), and equals the plain-text restore
with JSON-escaped values when the upstream arguments are not valid JSON.

`Debug` prints the mapping's counts only (like `Mapping`).

## Server (internal)

### `SseEvent`

| Field | Type | Rule |
|---|---|---|
| `raw` | `Vec<u8>` | the event's original bytes, terminator included |
| `data` | `Option<String>` | multi-line `data:` joined with `\n`; `None` when the event has none |
| `lines` | see parser | non-data lines kept verbatim for re-emission |

### `StreamState`

| Field | Type | Rule |
|---|---|---|
| `response` | `reqwest::Response` | owns the upstream connection |
| `restorer` | `core::StreamRestorer` | per request |
| `masked` | `Masked` | the mapping, alive until the stream ends |
| `log` | `RequestLog` | owns the one line |
| `emitted` | `usize` | bytes written to the caller (for `res_bytes`) |

Validation rules: one event at a time; the first event is gated (D4); no total budget;
no queue.

### `StreamHandover`

| Field | Type | Rule |
|---|---|---|
| `slot` | `Arc<Mutex<Option<RequestLog>>>` | inserted by the middleware; taken by the stream handler |

## State transitions

```text
request -> masked -> gate (status/type/first event) -> stream body
  gate failure -> 002 error response, guard stays in the slot, middleware logs it
  stream body -> frames -> end: flush tails, finish(200)
  stream body dropped -> guard/log dropped (499), masked dropped (wipe), response dropped
                        (upstream connection closes)
```
