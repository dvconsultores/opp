# Feature Specification: Streaming restore

**Feature Branch**: `003-streaming-restore`

**Created**: 2026-12-06

**Status**: Draft

**Input**: User description: "003-streaming-restore: support `"stream": true` on POST /v1/chat/completions. 002 rejects it with `streaming_not_supported`; this spec replaces that rejection. Masking is unchanged: the request is masked in full before anything is sent. OPP forwards the request with `stream: true` and relays the upstream's Server-Sent Events as they arrive, restoring this request's placeholders inside each event's text fields, including placeholders split across events, and logs one line when the stream ends."

## Clarifications

### Session 2026-12-06

- Q: What ends a slow stream? → A: `OPP_UPSTREAM_TIMEOUT_SECS` applies to the wait for
  the first event (from sending the request) AND to every gap between events. There is
  no total deadline and no new variable. Before the first byte reaches the caller, a
  timeout is 504 `upstream_timeout` (as in 002); after that, it ends the stream (FR-010).
- Q: How does `OPP_MAX_UPSTREAM_BODY_BYTES` apply to a stream? → A: per event only: no
  single event (all of its lines together) may exceed it. There is no total budget, and
  OPP never holds the whole stream in memory. Before the first byte it is 502
  `upstream_body_too_large`; after that, it ends the stream.
- Q: What are the hold-back cap and the oversized-event rule? → A: the hold-back tail is
  capped at 128 bytes per field. If the tail would grow past the cap, the oldest bytes
  are sent unrestored (a placeholder with absurd spacing is then not restored; nothing
  is leaked). An event over the size limit ends the stream as above. No new variable.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Live, restored answers (Priority: P1)

A backend sends a chat request with `"stream": true`. OPP masks the request as it does
today, forwards it, and relays the upstream's Server-Sent Events to the caller as they
arrive, with the caller's real values restored in the assistant's text as it streams. When
the model emits a placeholder in pieces across several events, the caller still receives
the value once, in order, and never sees a broken placeholder.

**Why this priority**: this is the whole feature: without a restored live stream, streaming
callers cannot use OPP at all and keep falling back to the 002 rejection.

**Independent Test**: against a mock upstream that streams scripted events containing a
placeholder split across two or three events, the caller concatenates the streamed text
and compares it with the non-streaming restore of the same reply.

**Acceptance Scenarios**:

1. **Given** a streaming request with a declared value, **When** the upstream streams
   events whose `delta.content` contains the value's placeholder, **Then** the caller
   receives the value in its place, as the events arrive.
2. **Given** a placeholder split at any byte position across two events, **When** OPP
   relays them, **Then** the caller's concatenated output equals the non-streaming restore
   and no fragment of the placeholder is ever visible to the caller.
3. **Given** three events that together contain one placeholder, **When** they arrive,
   **Then** the caller still receives exactly one restored value, in order, with no byte
   dropped or repeated.
4. **Given** tolerant placeholder forms (changed case, missing brackets, added spaces) that
   001 restores, **When** they are split across events, **Then** they are restored too.
5. **Given** a placeholder that is not in this request's mapping, **When** it is split
   across events, **Then** it passes through untouched.

---

### User Story 2 - Streamed tool calls and multiple choices (Priority: P2)

A backend streams a reply that asks the model to call tools, or asks for several choices.
OPP restores values inside streamed tool-call argument fragments, JSON-escaped so the
concatenated arguments stay valid JSON, and keeps every choice and every tool call
independent, including when they are interleaved.

**Why this priority**: tool-calling streams are common in production and are the part most
likely to corrupt JSON; multiple choices and interleaving test the isolation of the
hold-back logic.

**Independent Test**: a scripted stream with two choices and interleaved tool calls,
including a value with quotes, backslashes and non-ASCII characters; the concatenated
arguments for each tool call parse as JSON and contain the real value.

**Acceptance Scenarios**:

1. **Given** a streamed `delta.tool_calls[].function.arguments` containing a placeholder,
   **When** OPP relays it, **Then** the value is inserted JSON-escaped and the concatenated
   arguments parse as valid JSON.
2. **Given** two choices whose deltas arrive alternately, **When** OPP relays them,
   **Then** each choice's held text is flushed only by its own fragments, its own
   `finish_reason`, or the end of the stream.
3. **Given** several tool calls in one choice, **When** their argument fragments are
   interleaved, **Then** each call's text is held and restored independently.

---

### User Story 3 - A stream that fails or is cut off (Priority: P3)

A caller streams a reply; the upstream times out, returns an error, closes early, or the
caller disconnects. OPP behaves exactly as in 002 while nothing has been sent yet, and once
the stream has started it ends the stream without inventing content or leaking input into
an error event. Exactly one log line records the request when the stream is over.

**Why this priority**: failures and disconnects are the paths where data leaks or streams
hang; they are lower priority than the happy path but must be covered before release.

**Independent Test**: a mock upstream that stalls, returns non-2xx, sends a partial event
and closes, or holds the stream while the caller disconnects; assert status, log line and
that no declared value appears anywhere.

**Acceptance Scenarios**:

1. **Given** a non-2xx, unreachable or timed-out upstream before the first event,
   **When** the request is made, **Then** the caller receives 002's error status and body
   and no stream is started.
2. **Given** the stream has started, **When** the upstream fails or closes early,
   **Then** the stream ends (connection closed) and no error event containing input is
   added.
3. **Given** a caller disconnecting mid-stream, **When** the disconnect happens, **Then**
   the upstream call is cancelled at once, the mapping is dropped and wiped, and one log
   line with status 499 is written.
4. **Given** logs at the most verbose level during a stream, **When** the test inspects
   every line, **Then** no declared value and no Authorization token appears.
5. **Given** the upstream sends an event whose data is not JSON, **When** OPP relays it,
   **Then** the event passes through unchanged and the documented limitation applies.

---

### Edge Cases

- A placeholder split across more than three events, including events with empty or
  whitespace-only text fragments.
- The hold-back tail is flushed when that choice reports `finish_reason`, when `[DONE]`
  arrives, or when the stream ends without `[DONE]`; whichever comes first.
- A choice reports `finish_reason` while another choice is still streaming.
- Interleaved `content`, `reasoning_content`, `refusal` and tool-call arguments.
- A value that contains quotes, backslashes or non-ASCII characters restored into streamed
  arguments.
- A placeholder not in the mapping, split across events, passes through untouched.
- Comment lines, `event:`, `id:`, `retry:` and `data: [DONE]` pass through unchanged.
- An event whose data is not JSON, or JSON without the expected fields, passes through.
- The upstream ends the stream without `[DONE]`; any held text is flushed first.
- A failure after the first byte has been sent ends the stream without an error event.
- Caller disconnect mid-stream cancels the upstream call.
- An event (all of its lines together) exceeds `OPP_MAX_UPSTREAM_BODY_BYTES`: before the
  first byte it is 502 `upstream_body_too_large`; after it, the stream ends.
- A hold-back tail would grow past 128 bytes: the oldest bytes are sent unrestored and the
  absurdly spaced placeholder is not restored; nothing leaks.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: `POST /v1/chat/completions` MUST accept `"stream": true`, mask the request
  in full before anything is sent, and forward it with `stream: true`. The 002
  `streaming_not_supported` rejection no longer applies to `stream: true`.
- **FR-002**: OPP MUST relay the upstream's Server-Sent Events to the caller as they
  arrive. Every non-data line (comments, `event:`, `id:`, `retry:`), the `data: [DONE]`
  sentinel, and every field outside the restored text fields MUST pass through
  unchanged.
- **FR-003**: OPP MUST restore this request's placeholders inside each event's
  `choices[].delta.content`, `choices[].delta.reasoning_content`,
  `choices[].delta.refusal` and `choices[].delta.tool_calls[].function.arguments`.
- **FR-004**: For every choice index and restored field (and tool-call index for
  arguments) OPP MUST keep a hold-back tail: the shortest suffix that could still be the
  start of a placeholder of this request. Text before the tail MUST be restored and sent
  at once; the tail MUST be sent when the next fragment arrives, when that choice reports
  `finish_reason`, or at `[DONE]` / end of stream, whichever comes first.
- **FR-005**: Held text MUST never be dropped or sent twice: the caller's output
  concatenated per field MUST equal 001's non-streaming `restore_response` applied to the
  concatenated input.
- **FR-006**: A value restored inside `function.arguments` MUST be inserted JSON-escaped
  (as inside a JSON string, without surrounding quotes); values restored into `content`,
  `reasoning_content` and `refusal` MUST be inserted as plain text.
- **FR-007**: Tolerant placeholder forms that 001 restores MUST also be restored when
  split across events. A placeholder not in this request's mapping MUST pass through
  untouched.
- **FR-008**: An event whose data is not JSON MUST pass through unchanged; the
  limitation MUST be documented.
- **FR-009**: The response toward the caller MUST carry `Content-Type: text/event-stream`
  plus framing headers only, copying nothing else from the upstream.
- **FR-010**: While no byte has been sent, a non-2xx upstream reply, an unreachable or
  timed-out upstream, an invalid reply and the 002 size limits MUST behave as in 002.
  After the first byte has been sent, a failure MUST end the stream (connection closed
  after flushing what is safe) and MUST NOT add an error event containing input.
- **FR-011**: Logs MUST remain exactly one fixed-format log line per request (002's
  schema), written when the stream ends; no event content is logged. The log status
  records the outcome: 200 completed (`[DONE]`, or a clean end with every choice seen
  finished), 499 caller disconnect, 502 an upstream failure, an oversized event, an
  invalid stream after the first byte, or a clean end with an unfinished choice, 504 a
  timeout after the first byte (the HTTP status line stays 200). Held text is flushed
  before the stream closes in every case.
- **FR-012**: A caller disconnect mid-stream MUST cancel the upstream call at once and
  drop and wipe the mapping.
- **FR-013**: The mapping MUST live until the stream ends, then be dropped and wiped.
- **FR-014**: `OPP_UPSTREAM_TIMEOUT_SECS` MUST apply to the wait for the first event
  (from sending the request) and to every gap between events. There MUST be no total
  deadline and no new variable. Before the first byte reaches the caller, a timeout is
  504 `upstream_timeout` (as in 002); after it, FR-010 applies.
- **FR-015**: `OPP_MAX_UPSTREAM_BODY_BYTES` MUST apply per event: no single event (all
  of its lines together) may exceed it. There MUST be no total budget, and OPP MUST never
  hold the whole stream in memory. Before the first byte, an oversized event is 502
  `upstream_body_too_large`; after it, FR-010 applies.
- **FR-016**: The hold-back tail MUST be capped at 128 bytes per field. If the tail would
  grow past the cap, the oldest bytes MUST be sent unrestored: a placeholder with absurd
  spacing is then not restored and nothing leaks. An event over the size limit ends the
  stream as FR-015 says. There MUST be no new variable.
- **FR-017**: The README MUST gain a streaming section: how to use it, that the stream is
  restored on the fly, and the non-JSON-event limitation; the status note MUST be updated
  (Docker 004, audio 005).
- **FR-018**: The spec MUST make no absolute claim about what streaming protects: masking
  is unchanged, so it covers exactly what 002 covers, and the documented limitations stay
  true.

### Key Entities *(include if data involved)*

- **Stream event**: one Server-Sent Event from the upstream; its data may be JSON with
  `choices[].delta` fields or anything else (passed through).
- **Hold-back tail**: per choice index, per restored field and per tool-call index; the
  shortest unflushed suffix that could still begin a placeholder of this request.
- **Request mapping**: the 001 mapping for one request, alive until the stream ends.
- **Restored text fields**: `delta.content`, `delta.reasoning_content`, `delta.refusal`,
  `delta.tool_calls[].function.arguments`.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: For a placeholder split at every possible byte position across two events,
  and at every pair of positions across three events, in content and in tool-call
  arguments, the caller's concatenated output equals the non-streaming restore in 100% of
  cases (two test suites, no exceptions).
- **SC-002**: Across every streaming test, the bytes sent to the upstream contain no
  declared value (masking is unchanged).
- **SC-003**: One log line per streaming request (including 404/405 and body-limit
  rejections, which are already logged), a disconnect mid-stream logs status 499 exactly
  once, and a stream that ends after the first byte through a failure or a timeout logs
  502 or 504 respectively.
- **SC-004**: With logging at its most verbose level, no declared value and no
  Authorization token appears in any log line during a stream.
- **SC-005**: A caller disconnect mid-stream is observed by the mock upstream as a closed
  connection before it would have replied.
- **SC-006**: The README documents streaming usage, on-the-fly restore and the non-JSON
  event limitation; the status note names Docker 004 and audio 005 as planned.
- **SC-007**: Per-event added latency: in a release build, the p95 of the time between a
  scripted event leaving the mock and the caller reading it through OPP is under 5 ms
  over 100 events.

## Assumptions

- 002's behavior is the baseline: masking, header allowlist, error bodies, the D17 log
  line, 499 on disconnect, the mapping lifetime, and the whole-exchange deadline apply
  unchanged unless this spec says otherwise.
- The upstream speaks OpenAI-compatible SSE: lines end with `\n` or `\r\n`, `data:`
  lines carry the event payload, and `data: [DONE]` ends the stream.
- The restored text fields are the four named in FR-003; all other fields pass through.
- A placeholder is recognized by the same tolerant matching as 001, unchanged.
- The stream is relayed event by event, so the caller sees the model's pace; OPP does not
  buffer the whole stream before replying. There is no total byte budget and no total
  deadline; the timeout and size limits are enforced per event, as clarified above.
- This feature is chat streaming only: Docker and audio stay out of scope.
