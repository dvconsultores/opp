<!--
Sync Impact Report (temporary review material; remove before committing)

Version change: 1.1.0 → 2.0.0
Bump rationale: MAJOR. Principle X is redefined (the masking proxy keeps no built-in
authentication; the vault requires caller authentication except on /healthz), two
non-goals are redefined and three are added, and new Principle XVI (keys separated by
caller, tenant and field) is added. No existing protection in Principles I or VII is
weakened.

Modified principles:
- V. Untrackable placeholders: extended — vault ciphertexts and tokens are a different
  artefact, never used as placeholders or sent to an AI upstream.
- VI. Stateless and memory-only: extended — the vault is also stateless and stores no
  data keys, ciphertexts, tokens or tenants; the caller stores the wrapped data key and
  sends it with every request; the master key is the only long-lived secret.
- X. Internal network only, no built-in authentication → X. Internal network only;
  authenticated vault: redefined — the masking proxy keeps no built-in authentication;
  the vault requires caller authentication on every endpoint except /healthz and still
  runs on a private network only.
- XI. Small and boring: extended — the vault is a second binary in the same workspace,
  with its cryptographic dependencies listed and justified in the 006 plan.
- XII. Honest claims: extended — what the vault does and does not protect, key loss and
  unavailability.
- VII. Nothing sensitive in logs or errors: extended (NON-NEGOTIABLE, not weakened) —
  the vault's permitted log metadata (endpoint, caller name, tenant, distinct field
  labels, item count, body size, timing, status, error code, kid used) is added to the
  allowlist; vault values, ciphertexts, tokens, wrapped keys, master or data keys are
  added to what is never logged.
- XIII. Documentation is a deliverable: extended — new README item 10 (vault section).
- XIV. Leak tests are the test suite's core: extended — vault required tests.
- I, II, III, IV, VIII, IX, XV: unchanged.

Added principles:
- XVI. Keys are separated by caller, tenant and field.

Modified sections:
- What OPP is: new paragraph on the field vault, a separate binary that encrypts,
  decrypts and tokenises single values with one data key per tenant.
- Non-Goals: "Authentication or authorization of any kind" replaced by "Authentication
  on the masking proxy; user-level authorization anywhere"; persistence non-goal now
  includes storage of data keys; three vault exclusions added (SQL computation on
  encrypted values, order-preserving/prefix/substring search, key management service).
- Development Workflow: planned spec 006-field-vault added.

Removed sections: none.

Governance: the semantic versioning policy and compliance-review paragraphs are kept
unchanged from 1.0.0/1.1.0.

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

OPP also ships a field vault, a separate binary that encrypts, decrypts and tokenises
single values for a calling backend, with one data key per tenant. The masking proxy and
the vault share a repository and principles, not a process.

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

Vault ciphertexts and tokens are a different artefact and are never used as placeholders
or sent to an AI upstream.

### VI. Stateless and memory-only

OPP has no database, no cache, no session store, and writes nothing to disk. The mapping
between placeholders and real values exists only in memory for the duration of one
request and is zeroized when the request ends. Multi-turn chat works because the caller
resends the map with each request, not because OPP remembers anything.

The vault is also stateless. It stores no data keys, ciphertexts, tokens or tenants. The
caller stores the wrapped data key and sends it with every request. The only long-lived
secret is the master key, read from configuration at start.

### VII. Nothing sensitive in logs or errors (NON-NEGOTIABLE)

Logs contain only: request id, timing, status code, counts (messages, entities, fields),
sizes, and upstream host; for the vault also endpoint, caller name, tenant, distinct
field labels, item count, error code and `kid` used. Request bodies, response bodies,
map values, audio, transcripts, vault values, ciphertexts, tokens, wrapped keys, master
or data keys, and headers carrying credentials are never logged at any log level. Error
responses never echo input values.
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

### X. Internal network only; authenticated vault

The masking proxy keeps no built-in authentication. The vault **requires** caller
authentication on every endpoint except `/healthz`, and still must run on a private
network only.

The masking proxy performs no authentication and issues or validates no tokens. It is
designed to run on a private network, reached only by trusted backends, behind a reverse
proxy that handles TLS and access control. It MUST NOT be exposed to the public
internet. The default bind address is not public, the Docker examples publish no public
port, and the README states this warning in its first screen. The vault accepts only
authenticated callers and is likewise designed for a private network behind a reverse
proxy that handles TLS and access control; its default bind address is not public and
its compose example publishes no port. `GET /healthz` returns only `{"status":"ok"}` and
needs no authentication.

### XI. Small and boring

- Language: Rust (stable). The masking proxy is one binary; the vault is a second binary
  (`opp-vault`) in the same workspace. Its cryptographic dependencies are listed and
  justified in the 006 plan.
- Dependencies: `axum`, `tokio`, `reqwest` (rustls), `serde`/`serde_json`, `zeroize`,
  `tracing`, plus test-only crates; the vault adds `chacha20poly1305`, `hmac`, `sha2`,
  `hkdf`, `subtle` and `base64` (justified in the 006 plan) and no OpenSSL. Adding any
  other runtime dependency requires a written justification in the spec that introduces
  it.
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

For the vault, the documentation MUST state in plain language what it protects (sealed
values in a leaked database, a stolen backup, or a direct database session, because the
master key is not there) and what it does not: a caller whose credential is stolen (it
can ask the vault to open values); anyone holding both the master key and a database
copy; values the caller did not seal, and amounts or dates left readable so the database
can compute on them; and the equality leak of tokens (two rows with the same token in
the same tenant and field hold the same value). It MUST also state that if every copy of
a master key is lost, every value sealed under it is unrecoverable, and that if the vault
is down the caller cannot read or write sealed fields.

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
10. A field vault section: what it is, a quickstart with `keygen`, curl examples for all
    five endpoints, the configuration table, key rotation steps, and what the vault
    protects and does not protect (Principle XII).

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

Every vault spec MUST include tests for: round trip (ASCII, accented text, emoji, empty
string and a 64 KB value); key separation by namespace, tenant and field (wrong tenant,
field or namespace, tampered or truncated ciphertext, unknown `kid`, bad format);
byte-identical error bodies for all `cannot_open` causes apart from `item`; deterministic
tokens per namespace, tenant, field and normalised value with table-driven tests for
every normalise mode; master key rotation and rewrap; authentication rejection with no
cryptographic work; fail-closed batches with no partial results; item, value and body
limits; startup validation; performance targets measured inside the process; and a leak
test asserting that logs and error bodies contain no value, ciphertext, token, wrapped
key, key or bearer token.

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

### XVI. Keys are separated by caller, tenant and field

A ciphertext or token produced for one caller namespace, tenant and field MUST NOT open
or match under another. Decryption failures are indistinguishable from each other in the
response.

## Non-Goals

These are out of scope. A spec that adds one of them requires a constitution amendment
first.

- Authentication on the masking proxy; user-level authorization anywhere (JWT, API
  keys, mTLS).
- Automatic detection of sensitive data (NER, regex PII scanners, ML models).
- Running a speech model inside the OPP process, or masking audio content.
- Text-to-speech. Spoken answers contain restored real values and belong on the user's
  device.
- Encryption of the in-memory mapping, post-quantum cryptography, blockchain.
- Persistence, sessions, or cross-request memory, including storage of data keys.
- Model routing, failover, caching, or rate limiting (the reverse proxy's job).
- Encrypting amounts or any value the caller must compute on in SQL.
- Order-preserving, prefix or substring search over encrypted values.
- A key management service: the vault consumes a master key, it does not manage
  hardware or cloud key stores in this spec.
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
6. `006-field-vault`: field vault binary, tenant data keys, seal/open/search token.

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

**Version**: 2.0.0 | **Ratified**: 2026-12-06 | **Last Amended**: 2026-12-22
