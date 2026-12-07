# Audio transcription contract

Adds to 002's contract; everything not mentioned here behaves as in 002.

## `POST /v1/audio/transcriptions`

- Forwarded bytes: the caller's body, unchanged, with the caller's multipart
  `Content-Type` (boundary included). Media type compared case-insensitively; a missing
  boundary → 400 `invalid_audio_request` and nothing is forwarded.
- Headers toward the upstream: `Authorization` only from
  `X-OPP-Transcription-Authorization`; `Content-Type` the caller's; `Accept` the caller's,
  otherwise `*/*`. Nothing else.
- Target: `{OPP_TRANSCRIPTION_BASE_URL}/audio/transcriptions`; unset → 503
  `transcription_not_configured`, nothing sent, never the chat upstream.
- Limits: `OPP_MAX_AUDIO_BYTES` while reading (413 `audio_too_large`);
  `OPP_TRANSCRIPTION_TIMEOUT_SECS` over the whole exchange.
- Reply: status, body and the upstream `Content-Type` are relayed; a 2xx
  `text/event-stream` is 502 `upstream_invalid_response`; non-2xx relayed as in 002.

## Fixed errors

| Situation | Status | Code | Message |
|---|---|---|---|
| transcription upstream unset | 503 | `transcription_not_configured` | `audio transcription is not configured` |
| audio over `OPP_MAX_AUDIO_BYTES` | 413 | `audio_too_large` | `audio exceeds the configured limit` |
| not multipart form-data with a boundary | 400 | `invalid_audio_request` | `audio requests must be multipart form-data with a boundary` |

Failure codes are 002's (`upstream_unreachable`, `upstream_timeout`,
`upstream_body_too_large`) with the 002 messages.

## Startup

The startup line gains `transcription_host` (host only, when configured). When the host is
external by D5's rule, one warning line follows:

```json
{"event":"external_transcription_warning","message":"OPP is configured to send audio to an external transcription host. Audio, including names spoken in it, reaches that provider unmasked."}
```

## Logs

One 002-style line per request (`id`, `status`, `ms`, `req_bytes`, `res_bytes`,
`upstream_host` = the transcription host); never audio bytes, transcript text, form fields
or credentials.
