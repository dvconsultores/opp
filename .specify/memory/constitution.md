<!--
Sync Impact Report (temporary review material; remove before committing)

Version change: 1.0.0 → 1.1.0
Bump rationale: MINOR. New Principle XV, four principles extended, one section
extended, Non-Goals narrowed, README item 9 added and planned spec 005 added. No
principle was removed or redefined.

Modified principles:
- VII. Nothing sensitive in logs or errors: extended (NON-NEGOTIABLE, not weakened) —
  "sizes" added to the log allowlist; "audio, transcripts" added to what is never
  logged.
- XII. Honest claims: extended — "audio sent to an external transcription service"
  added to what OPP does not protect.
- XIII. Documentation is a deliverable: extended — new README item 9 (voice section).
- XIV. Leak tests are the test suite's core: extended — audio tests must prove audio
  goes only to the configured transcription upstream and that neither audio nor
  transcript appears in logs.
- I–VI, VIII–XI: unchanged.

Added principles:
- XV. Audio is relayed, never interpreted.

Modified sections:
- What OPP is: new paragraph on relaying audio transcription requests to an
  operator-chosen speech-to-text service.
- Non-Goals: "Audio or voice processing" replaced by narrower items (no speech model in
  the OPP process, no masking of audio content, no text-to-speech).
- Development Workflow: planned spec 005-audio-transcription added.

Removed sections: none.

Governance: the semantic versioning policy and the compliance-review paragraphs added in
1.0.0 are kept from 1.0.0, confirmed by the user on 2026-12-06.

Note on VII: the supplied text also adds "sizes" to the log allowlist, beyond the delta
summary. It is installed as supplied.

Intentional bracket tokens kept: `[TYPE_n]`, `[EMPLOYEE_3]`, `[COMPANY_1]` in
Principle V are the placeholder format being specified, not unfilled template slots.

Follow-up TODOs: none.
-->

# OPP (OpenPrivacyProxy) Constitution

## What OPP is

OPP is a small, stateless backend service that sits between any chat product and any
OpenAI-compatible AI API. The calling application tells OPP which values are sensitive
(the map). OPP replaces those values with placeholders before the request leaves the
network, forwards the masked request upstream, and puts the real values back in the
response.

OPP also relays audio transcription requests to a speech-to-text service chosen by the
operator, so that a product with voice input can keep OPP as its single exit point.

OPP is generic. It knows nothing about payroll, sales, or any specific domain. The caller
defines the entity types and the values.

OPP is open source and available to anyone. It is not offered as a product: there is no
hosted version, no support commitment, and no roadmap promise.

## Core Principles

### I. Declared identities never leave (NON-NEGOTIABLE)

Every value the caller declares as sensitive MUST be replaced before a single byte is
sent upstream. Masking applies to the entire outbound request: every message of every
role (system, user, assistant, tool), tool-call arguments, and any structured data block.
Conversation history resent by the caller is masked again on every request.

### II. The caller declares, OPP enforces

OPP does not guess. It performs no entity detection, no NER, and loads no ML model. The
map of sensitive values and their types comes from the caller on every request. This
keeps behavior deterministic, testable, and auditable. The consequence is stated openly
in the documentation: a sensitive value the caller did not declare is not masked.

### III. Default-deny and fail-closed

In a structured data block, every field MUST have a declared action: `mask`, `keep`, or
`drop`. A field with no declared action is masked (default) or the request is rejected
(strict mode, configurable). Unknown actions or malformed maps are rejected with 400.
On any internal error during masking, nothing is forwarded upstream.

### IV. Names and descriptions are masked; numbers stay

Masking targets identifying text: names of people and companies, descriptions, product
names, free-text labels, and identifiers. Amounts, quantities, percentages, and periods
(month, year, dates) stay visible by default so the model can reason about them.
Identifiers the model does not need SHOULD be dropped instead of masked. The caller can
override any default per field.

### V. Untrackable placeholders

Placeholders are typed and readable: `[TYPE_n]`, for example `[EMPLOYEE_3]` or
`[COMPANY_1]`. The type label is defined by the caller. Rules:

- The same value gets the same placeholder everywhere inside one request.
- Numbering is randomized per request. The same value MUST NOT map to a stable
  placeholder across requests.
- Placeholders are never derived from the value (no hashes, no encodings, no encryption
  of the value). A placeholder carries no information about what it replaces.

### VI. Stateless and memory-only

OPP has no database, no cache, no session store, and writes nothing to disk. The mapping
between placeholders and real values exists only in memory for the duration of one
request and is zeroized when the request ends. Multi-turn chat works because the caller
resends the map with each request, not because OPP remembers anything.

### VII. Nothing sensitive in logs or errors (NON-NEGOTIABLE)

Logs contain only: request id, timing, status code, counts (messages, entities, fields),
sizes, and upstream host. Request bodies, response bodies, map values, audio, transcripts,
and headers carrying credentials are never logged at any log level. Error responses never echo input values.
An automated test MUST verify this.

### VIII. Faithful restore

Placeholders in the upstream response are replaced with the real values before the
response reaches the caller, in message content and in tool-call arguments.

- Matching is tolerant of common model alterations (changed case, missing brackets,
  added spaces).
- A placeholder that is not in the request's mapping is left untouched. OPP never
  invents a value.
- Streaming responses (SSE) are restored correctly even when a placeholder is split
  across chunks.

### IX. Drop-in for any chat product

OPP exposes the OpenAI Chat Completions interface (`POST /v1/chat/completions`). A client
integrates by changing its base URL and adding one extension object (`x-opp`) with the
map. Every other field passes through unchanged. The upstream base URL is configuration;
DeepSeek is the documented default, and any OpenAI-compatible API works. The caller's
`Authorization` header is passed through to the upstream, so OPP holds no API keys by
default.

### X. Internal network only, no built-in authentication

OPP performs no authentication and issues or validates no tokens. It is designed to run
on a private network, reached only by trusted backends, behind a reverse proxy that
handles TLS and access control. OPP MUST NOT be exposed to the public internet. The
default bind address is not public, the Docker examples publish no public port, and the
README states this warning in its first screen. `GET /healthz` returns only
`{"status":"ok"}`.

### XI. Small and boring

- Language: Rust (stable). One binary.
- Dependencies: `axum`, `tokio`, `reqwest` (rustls), `serde`/`serde_json`, `zeroize`,
  `tracing`, plus test-only crates. Adding any other runtime dependency requires a
  written justification in the spec that introduces it.
- Delivery: Docker image on a distroless base, non-root user, read-only filesystem,
  plus a `docker-compose.yml` example. Configuration only through environment variables
  with the `OPP_` prefix.
- Request size limits are configurable and enforced before parsing.

### XII. Honest claims

OPP performs pseudonymization, not anonymization. The documentation MUST say, in plain
language, what OPP protects (declared names, descriptions, identifiers) and what it does
not (amounts, patterns, undeclared values, audio sent to an external transcription
service, anything the caller sends around OPP). No
text in the repository may claim that "your data never leaves" or equivalent.

### XIII. Documentation is a deliverable

The README is part of the definition of done for every spec that changes behavior.
It MUST contain:

1. What OPP is, in three sentences, and the internal-network warning.
2. A before/after example showing a real request and what the upstream receives.
3. A five-minute quickstart with Docker.
4. Integration examples: curl, Python, and Node.
5. The `x-opp` map reference with every field and action.
6. A configuration table of every `OPP_` variable.
7. A "What OPP protects and what it does not" section.
8. A deployment section showing OPP behind a reverse proxy on a private network.
9. A voice section: how to enable the local transcription service, the full voice flow
   (audio, transcript, masked chat request), and the warning from Principle XV.

The repository also contains `LICENSE` (Apache-2.0), `SECURITY.md`, and
`CONTRIBUTING.md`.

### XIV. Leak tests are the test suite's core

Every spec that touches masking, forwarding, or restore MUST include tests that run
against a mock upstream and assert that no declared value appears anywhere in the
outbound bytes. Required coverage: multi-turn history, tool-call arguments, values that
contain other values, repeated values, streaming restore across chunk boundaries, and
the no-payload-in-logs check. Audio tests MUST assert that audio is sent only to the
configured transcription upstream, never to the chat upstream, and that neither audio
nor transcript appears in logs.

### XV. Audio is relayed, never interpreted

OPP exposes the OpenAI-compatible `POST /v1/audio/transcriptions` endpoint and forwards
the audio to the transcription upstream set in configuration. OPP runs no speech model
itself and cannot mask anything inside audio.

- The transcription upstream is configured separately from the chat upstream. If it is
  not configured, the endpoint returns an error; OPP MUST NOT fall back to the chat
  upstream.
- Audio is protected only when the transcription upstream runs inside the operator's
  network. The repository ships an optional local Whisper service in the compose example
  for this purpose.
- When the transcription upstream is an external host, OPP logs a warning at startup,
  and the README states that the audio, including any names spoken in it, reaches that
  provider unmasked.
- Audio is held in memory only, never written to disk, and subject to its own size
  limit.
- The transcript is returned to the caller as plain text. The caller sends it through
  the chat endpoint with the map, where it is masked like any typed message.

## Non-Goals

These are out of scope. A spec that adds one of them requires a constitution amendment
first.

- Authentication or authorization of any kind (JWT, API keys, mTLS).
- Automatic detection of sensitive data (NER, regex PII scanners, ML models).
- Running a speech model inside the OPP process, or masking audio content.
- Text-to-speech. Spoken answers contain restored real values and belong on the user's
  device.
- Encryption of the in-memory mapping, post-quantum cryptography, blockchain.
- Persistence, sessions, or cross-request memory.
- Model routing, failover, caching, or rate limiting (the reverse proxy's job).
- Telemetry of any kind.

## Development Workflow

- All work follows the full Spec Kit lifecycle. One feature per spec.
- Spec files are named `NNN-name` with the number first (for example
  `001-masking-core`).
- Minimum modification: a spec changes only what it needs.
- No stack changes without a constitution amendment.
- The public contract (the `x-opp` object, placeholder format, error codes) changes only
  through a spec, and the README is updated in the same change.

Planned first specs:

1. `001-masking-core`: map format, mask/keep/drop, placeholder generation, restore.
2. `002-chat-completions-proxy`: HTTP endpoint, upstream forwarding, errors, limits.
3. `003-streaming-restore`: SSE support.
4. `004-docker-and-readme`: image, compose example, full README.
5. `005-audio-transcription`: transcription relay endpoint, optional local Whisper
   service in the compose example, voice section in the README.

## Governance

This constitution overrides any other practice in the repository. Amendments are made
through a pull request that states the reason, updates the version, and updates any
affected documentation. Principles I and VII cannot be weakened by amendment.

Versioning of this document follows semantic versioning: MAJOR for removing or
redefining a principle or non-goal, MINOR for adding a principle or section or materially
expanding one, PATCH for clarifications and wording fixes.

Compliance is reviewed twice: every plan MUST pass a Constitution Check against these
principles before implementation starts, and every pull request review MUST confirm the
change still complies.

**Version**: 1.1.0 | **Ratified**: 2026-12-06 | **Last Amended**: 2026-12-06
