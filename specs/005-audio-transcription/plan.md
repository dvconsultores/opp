# Implementation Plan: Audio transcription relay

**Branch**: `005-audio-transcription` | **Date**: 2026-12-06 | **Spec**: [spec.md](spec.md)

## Summary

Add `POST /v1/audio/transcriptions`: forward the caller's multipart bytes unchanged to a
separately configured transcription upstream, relay the reply unchanged, and add the
configuration, errors, logs, timeout, shutdown deadline and documentation around it. OPP
interprets nothing in the audio; the compose/Whisper service stays deferred.

## Technical Context

Rust 1.100.1; server crate unchanged except new config fields, one route and one module;
no new runtime dependency (the multipart body stays opaque bytes). Verification uses two
local mocks (chat and transcription); no real upstream API.

## Constitution Check

| Principle | Status | How |
|---|---|---|
| I–VI, VII, VIII, IX, X, XII, XIII, XIV | PASS | No state change; the audio route adds no map; logs keep the 002 schema with no payload; examples stay internal; docs updated; tests assert no audio in logs and no chat-mock requests. |
| XI. Small and boring | PASS | No new dependency; one route. |
| XV. Audio is relayed, never interpreted | **PARTIAL (deferred by the user)** | The endpoint, separate upstream, fail-closed 503, external-host warning, memory-only limit and transcript-not-masked rule are covered; the local Whisper compose service is deferred until the user requests it (FR-009). |
| Non-goals | PASS | No transcription interpretation, no chaining, no streaming transcription. |

No CRITICAL/HIGH issues; the XV deferral is recorded in the spec (FR-009) and here.

## Pinned Decisions

**D1. Route and pass-through.** `POST /v1/audio/transcriptions`; the body is read as bytes
and forwarded unchanged with the caller's `Content-Type` (multipart with boundary
required; otherwise 400 `invalid_audio_request` and nothing is forwarded).

**D2. Headers toward transcription.** `Authorization` only from
`X-OPP-Transcription-Authorization` (never the caller's own `Authorization`); `Content-Type`
exactly the caller's; `Accept` the caller's, otherwise `*/*`; nothing else.

**D3. Configuration.** `OPP_TRANSCRIPTION_BASE_URL` (no default; when unset → 503
`transcription_not_configured` and nothing sent; never falls back to chat); D5 URL rules;
`OPP_MAX_AUDIO_BYTES` (default 26214400); `OPP_TRANSCRIPTION_TIMEOUT_SECS` (default 300,
whole exchange).

**D4. Body limits.** Route-specific: `OPP_MAX_AUDIO_BYTES` on the audio route,
`OPP_MAX_BODY_BYTES` on chat.

**D5. Reply.** Relay status, body and the upstream `Content-Type`; a 2xx
`text/event-stream` → 502 `upstream_invalid_response`; non-2xx relayed as in 002.

**D6. Errors.** New fixed codes/messages in `contracts/http.md`:
`transcription_not_configured` 503 "audio transcription is not configured";
`audio_too_large` 413 "audio exceeds the configured limit";
`invalid_audio_request` 400 "audio requests must be multipart form-data with a boundary".
Failure codes as 002.

**D7. Logs and startup.** One 002-style line per request with
`upstream_host = transcription_host`; never audio/transcript/form fields/credentials.
The startup line gains `transcription_host` (host only, when configured). External host →
one pinned warning in `contracts/http.md`.

**D8. Shutdown.** Deadline = max(`OPP_UPSTREAM_TIMEOUT_SECS`,
`OPP_TRANSCRIPTION_TIMEOUT_SECS`) + 5 s; update 002's assumption and the README.

**D9. Tests (XIV).** Two mocks; chat mock zero in every audio test; bytes and
`Content-Type` equality; `chat_key_never_reaches_transcription` (with and without the
X-OPP header); `audio_bytes_forwarded_unchanged`; `no_audio_or_transcript_in_logs`
(distinctive audio pattern, transcript text and prompt value); limit at and one byte over;
not configured → 503 with zero requests; timeout; disconnect; shutdown with an in-flight
transcription.

**D10. README.** Voice section: local OpenAI-compatible server examples, full flow
(audio → transcript → chat with the map), the XV warning including every form field
(notably `prompt`), the external-provider warning, the new config table rows, the new
error codes; status updated. Compose/Whisper and Actions deferred, not added.

**D11. No new dependency.** If one seems needed, stop and ask.
