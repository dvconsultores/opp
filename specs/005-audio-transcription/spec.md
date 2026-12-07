# Feature Specification: Audio transcription relay

**Feature Branch**: `005-audio-transcription`

**Created**: 2026-12-06

**Status**: Draft

**Input**: User description: "005-audio-transcription: relay OpenAI-compatible audio transcription through OPP, so a product with voice input keeps OPP as its single exit point. OPP interprets nothing in the audio (Principle XV)."

## Clarifications

### Session 2026-12-06

- Q: What happens to the `prompt` form field? → A: it passes through unchanged with the
  rest of the multipart body (OPP doesn't parse it). The README voice section warns that
  every form field, including `prompt`, reaches the transcription provider unmasked, so
  names should not go into `prompt` when the provider is external.
- Q: Which credential goes to the transcription service? → A: OPP NEVER forwards the
  caller's `Authorization` to the transcription upstream. If the caller sends
  `X-OPP-Transcription-Authorization`, its value is sent as `Authorization`; otherwise no
  `Authorization` is sent. OPP holds no keys. On the chat endpoint, this header is
  dropped like any other non-allowlisted header.
- Q: How long does OPP wait for a transcription? → A: a new variable,
  `OPP_TRANSCRIPTION_TIMEOUT_SECS` (default 300), covering the whole exchange, as in 002.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - One exit point for chat and voice (Priority: P1)

A product with voice input records audio, sends it to OPP's `POST /v1/audio/transcriptions`
as an OpenAI-compatible multipart request, and gets the provider's transcript back. OPP
forwards the request bytes unchanged to the separately configured transcription upstream
and relays the reply unchanged; it never parses the audio and never touches the chat
upstream. The caller then sends the transcript through the chat endpoint with its map,
where OPP masks it like any typed message.

**Why this priority**: this is the last planned endpooint; without it a voice product
needs a second exit point and loses OPP's single-exit guarantee.

**Independent Test**: with a chat mock and a transcription mock configured, send a
multipart transcription request; the transcription mock receives the identical bytes, the
chat mock records zero requests, and the caller receives the mock's reply unchanged.

**Acceptance Scenarios**:

1. **Given** a configured transcription upstream and audio bytes, **When** the caller
   posts a multipart transcription request, **Then** the upstream receives exactly the
   caller's bytes with the caller's multipart `Content-Type` (boundary included).
2. **Given** the upstream answers JSON or text, **When** OPP relays it, **Then** the
   caller receives the same status and body; headers are `Content-Type` plus framing.
3. **Given** the request, **When** the logs are inspected, **Then** there is one fixed log
   line with the transcription host and no audio bytes, transcript text or form fields.

---

### User Story 2 - Safe defaults when transcription is not configured (Priority: P2)

An operator who only wants chat leaves the transcription upstream unset. OPP answers the
transcription endpoint with 503 and a fixed error, sends nothing anywhere, and never falls
back to the chat upstream. When the transcription host is external, the operator sees one
startup warning and the README says the audio reaches that provider unmasked.

**Why this priority**: a misconfigured or external provider is the main privacy footgun;
the default must fail closed.

**Independent Test**: run without the transcription variable; the endpoint returns 503 and
both mocks record zero requests. Configure a public host; the startup warning appears once.

**Acceptance Scenarios**:

1. **Given** no transcription upstream, **When** a transcription request arrives, **Then**
   the reply is 503 `transcription_not_configured` and neither mock records a request.
2. **Given** an external transcription host, **When** OPP starts, **Then** it logs one
   warning whose text is pinned in the contract.

---

### User Story 3 - Limits, failures and disconnects (Priority: P3)

Large audio, an unreachable or slow provider, a bad reply, or a caller hanging up are
handled exactly like the chat endpoint: fixed errors before anything is sent, a cancelled
upstream call and one log line on disconnect.

**Why this priority**: audio is large and slow; without limits and cancellation the relay
becomes an easy memory and resource problem.

**Independent Test**: audio exactly at the limit is accepted and one byte over is 413;
a disconnected caller closes the upstream connection; a 2xx `text/event-stream` reply is
502.

**Acceptance Scenarios**:

1. **Given** audio exactly at `OPP_MAX_AUDIO_BYTES`, **When** it is sent, **Then** it is
   relayed; one byte over is 413 `audio_too_large`.
2. **Given** the caller disconnects while waiting, **When** the disconnect happens, **Then**
   the upstream call is cancelled and one log line with status 499 is written.
3. **Given** a 2xx reply with `Content-Type: text/event-stream`, **When** it arrives,
   **Then** OPP answers 502 `upstream_invalid_response`.

---

### Edge Cases

- A `prompt` form field (often names for spelling) passes through unchanged and reaches
  the provider; the README warns against putting names in it (FR-011).
- The caller's chat `Authorization` is never forwarded; only
  `X-OPP-Transcription-Authorization` becomes the transcription `Authorization` (FR-012).
- The timeout is `OPP_TRANSCRIPTION_TIMEOUT_SECS` (default 300), whole exchange (FR-013).
- Audio exactly at the limit and one byte over.
- Multipart boundary variations are not OPP's concern: the body is opaque bytes.
- Non-2xx replies are relayed unchanged; oversized replies are 502 `upstream_body_too_large`.
- The transcript is never masked or restored; there is no map on audio requests, and OPP
  does not chain transcription and chat.
- The compose example with a local Whisper service is deferred by the user; the README
  explains how to point OPP at any local OpenAI-compatible transcription server instead.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: OPP MUST serve `POST /v1/audio/transcriptions` and forward the request body
  bytes unchanged, with the caller's multipart `Content-Type` (boundary included), to
  `{OPP_TRANSCRIPTION_BASE_URL}/audio/transcriptions`.
- **FR-002**: `OPP_TRANSCRIPTION_BASE_URL` MUST be separate from the chat upstream and
  have no default. When unset, the endpoint MUST return 503 with the fixed code
  `transcription_not_configured` and send nothing anywhere; OPP MUST NEVER fall back to
  the chat upstream.
- **FR-003**: The URL rules MUST be 002's D5 (https, or http only for an internal host; no
  user info, query or fragment). When the host is not internal, OPP MUST log one startup
  warning and the README MUST state that the audio, including names spoken in it, reaches
  that provider unmasked.
- **FR-004**: Audio MUST be held in memory only, never written to disk, under
  `OPP_MAX_AUDIO_BYTES` (default 26214400, 25 MiB), enforced while reading; over the limit
  MUST be 413 `audio_too_large`.
- **FR-005**: The upstream reply MUST be relayed with its status and body unchanged under
  `OPP_MAX_UPSTREAM_BODY_BYTES`; toward the caller only `Content-Type` plus framing
  headers are sent. A 2xx `text/event-stream` reply MUST be 502
  `upstream_invalid_response` (streaming transcription is out of scope).
- **FR-006**: The transcript MUST NOT be masked or restored; audio requests carry no map,
  and OPP MUST NOT chain the transcription and chat calls.
- **FR-007**: Every request MUST produce exactly one 002-style log line (`id`, `status`,
  `ms`, `req_bytes`, `res_bytes`, `upstream_host` = the transcription host). Logs MUST
  NEVER contain audio bytes, transcript text, form-field values or credentials, at any
  level.
- **FR-008**: Failure codes MUST match 002 (`upstream_unreachable`, `upstream_timeout`,
  `upstream_body_too_large`) with fixed bodies; non-2xx replies are relayed unchanged.
- **FR-009**: The compose example and the local Whisper service are DEFERRED by the user
  and MUST NOT be added now; the README voice section MUST explain how to point OPP at any
  local OpenAI-compatible transcription server (one or two open-source examples named as
  examples only), the full voice flow (audio → transcript → chat request with the map) and
  Principle XV's warning.
- **FR-010**: Tests MUST use two mocks (chat and transcription): audio reaches ONLY the
  transcription mock and the chat mock records zero requests in every audio test; not
  configured → 503 and both mocks record zero; the bytes the transcription mock receives
  equal the bytes the caller sent; at the most verbose level logs contain no audio bytes
  (distinctive pattern), no transcript text and no form-field values; the size limit is
  tested at the limit and one byte over; a disconnect cancels the upstream call.
- **FR-011**: The `prompt` field MUST pass through unchanged with the rest of the
  multipart body (OPP does not parse it); the README voice section MUST warn that every
  form field, including `prompt`, reaches the transcription provider unmasked, and that
  names should not go into it when the provider is external.
- **FR-012**: OPP MUST NEVER forward the caller's `Authorization` to the transcription
  upstream. When the caller sends `X-OPP-Transcription-Authorization`, its value is sent
  as `Authorization`; otherwise no `Authorization` is sent. OPP holds no keys. On the chat
  endpoint, `X-OPP-Transcription-Authorization` is dropped like any other non-allowlisted
  header.
- **FR-013**: The transcription timeout MUST be a new variable,
  `OPP_TRANSCRIPTION_TIMEOUT_SECS` (default 300), covering the whole exchange, as in 002.
- **FR-014**: OPP MUST NOT parse the multipart body and MUST NOT add a multipart
  dependency; if a clarification requires parsing, that dependency becomes an explicit
  user decision.
- **FR-015**: No other new runtime dependency may be added.
- **FR-016**: README status MUST be updated for 005; the configuration table MUST list the
  new variables; the voice flow and the XV warning MUST be documented.
- **FR-017**: The tests MUST NOT call any real upstream API; both mocks are local.

### Key Entities *(include if data involved)*

- **Audio request**: opaque multipart bytes plus the caller's `Content-Type` and headers.
- **Transcription upstream**: separate configured base URL, https or internal http.
- **Transcript reply**: relayed status and body (JSON or text, per `response_format`).
- **Log line**: the 002 schema with the transcription host.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: In every audio test the transcription mock's received bytes equal the bytes
  the caller sent (100%), the chat mock records zero requests, and an unconfigured OPP
  makes both mocks record zero.
- **SC-002**: Audio exactly at `OPP_MAX_AUDIO_BYTES` is relayed; one byte over is 413
  `audio_too_large`.
- **SC-003**: With logging at its most verbose level, no audio byte pattern, transcript
  text or form-field value appears in any log line.
- **SC-004**: A 2xx `text/event-stream` reply is 502 `upstream_invalid_response`; non-2xx
  replies are relayed unchanged.
- **SC-005**: A caller disconnect cancels the upstream call and logs status 499 once.
- **SC-006**: The README documents the voice flow, the local-server option, the external
  provider warning and the deferred compose/Whisper item.

## Assumptions

- 002's error shape, header allowlist, log schema and limits are the baseline.
- `OPP_TRANSCRIPTION_BASE_URL` is a new variable; `OPP_MAX_AUDIO_BYTES` defaults to 25 MiB.
- The compose example with a local Whisper service and any GitHub Actions are deferred by
  the user and added when requested; their absence is deliberate.
- OPP adds no multipart dependency while the body stays opaque bytes.
- Audio is protected only when the transcription upstream runs inside the operator's
  network (Principle XV).
