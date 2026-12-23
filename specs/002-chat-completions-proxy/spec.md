# Feature Specification: Chat Completions Proxy

**Feature Branch**: `002-chat-completions-proxy`

**Created**: 2026-12-06

**Status**: Draft

**Input**: User description: "002-chat-completions-proxy: turn the 001 masking core into a small HTTP service. POST /v1/chat/completions limits the body size, parses JSON, masks with the 001 core, forwards to the configured upstream, restores the response and returns it. GET /healthz returns exactly {"status":"ok"}. Configuration only through OPP_ variables. Header allowlist in both directions. Fixed error bodies. Logs carry counts, never payloads."

## Scope

This spec turns the masking core of `001-masking-core` into the small HTTP service OPP
is meant to be: one chat endpoint, one health endpoint, a request-scoped mapping, an
upstream it forwards to, and the configuration, logging and documentation that go with
it.

The masking rules, the `x-opp` map, placeholder format, reason codes and the error body
format are defined by `001-masking-core` and are reused unchanged except for the one
core behavior named in FR-008 (a marker in a request without `x-opp` must be rejected;
the 001 data model already requires that and the core currently returns early).

Out of scope: streaming (`003-streaming-restore`), container image and compose example
(`004-docker-and-readme`), audio relay (`005-audio-transcription`), and any
authentication, retries, caching or rate limiting (constitution Non-Goals).

"Caller" means the backend application that sends chat requests to OPP. "Upstream" means
the OpenAI-compatible API OPP forwards to.

## Clarifications

### Session 2026-12-06

- Q: Should OPP accept a plain-http upstream URL? → A: https is required, except for internal hosts: loopback, private addresses (10/8, 172.16/12, 192.168/16, 127/8, ::1, fc00::/7, link-local) or a single-label hostname (no dot, e.g. `vllm`). Any other http URL stops startup (FR-021 message, names the variable only). Also reject a URL that has user info, a query or a fragment. Decide from the URL text only; no DNS lookup.
- Q: How is log verbosity controlled? → A: a new variable `OPP_LOG_LEVEL` (`error`|`warn`|`info`, default `info`; add it to FR-020's table). Only OPP's own events are emitted. Logs from libraries are always suppressed, and `RUST_LOG` and any other non-`OPP_` setting are ignored. Output is one JSON object per line. FR-026's "most verbose level" means `info` plus forcing every library's maximum level internally during the test, to prove they stay suppressed.
- Q: When the caller disconnects while OPP waits on the upstream, is the upstream call cancelled? → A: yes. The outbound request is aborted immediately, the mapping is dropped and wiped, and status 499 is logged. A test asserts that the mock upstream sees its connection closed before it replies.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - A chat request goes through masked and comes back restored (Priority: P1)

A caller changes its base URL to OPP and keeps sending ordinary chat requests, adding the
`x-opp` map. OPP masks the request, forwards the masked body to the upstream's
`/chat/completions`, restores the placeholders in the reply, and returns the reply. The
caller's `Authorization` travels through unchanged; all other headers are dropped on the
way out and on the way back except `Content-Type` and the status.

**Why this priority**: This is the product. Without it the service does nothing.

**Independent Test**: With a mock upstream capturing the request, send a request with a
declared value in history and in tool-call arguments; the captured bytes contain no
declared value, and the caller receives the upstream reply with real values restored.

**Acceptance Scenarios**:

1. **Given** a request with declared values in several messages and tool-call arguments,
   **When** the caller posts it, **Then** the upstream receives a masked body with no
   `x-opp` and no declared value, and the caller receives the reply with the real values.
2. **Given** a caller that sends cookies, forwarding headers and a custom header,
   **When** the request is forwarded, **Then** the upstream receives only `Authorization`,
   `Content-Type` and `Accept`, and the caller receives only `Content-Type` and the
   status.
3. **Given** a request with data blocks, **When** it is forwarded, **Then** the rendered
   blocks appear at their markers in the masked body and the values of dropped fields do
   not appear anywhere.
4. **Given** a request without `x-opp`, **When** it is forwarded, **Then** the upstream
   receives the body unchanged and the reply is returned without restore.
5. **Given** two requests in sequence, **When** each ends, **Then** the mapping of the
   first exists no longer, in memory or on disk.

---

### User Story 2 - Rejected requests are never forwarded (Priority: P1)

A caller sends something OPP cannot safely handle: a streaming request, an oversized
body, invalid JSON, a malformed map, or a marker with no map. OPP rejects it with a fixed
status and code, forwards nothing, and the error body echoes none of the input.

**Why this priority**: Constitution I and III make fail-closed behavior mandatory before
anything is forwarded.

**Independent Test**: For each rejected case, the mock upstream records zero requests and
the error body contains no fixture value.

**Acceptance Scenarios**:

1. **Given** `"stream": true`, **When** the request arrives, **Then** OPP returns 400
   `streaming_not_supported` and the upstream receives nothing.
2. **Given** a body larger than the configured limit, **When** it arrives, **Then** OPP
   returns 413 `body_too_large` and the upstream receives nothing.
3. **Given** a body that is not valid JSON, **When** it arrives, **Then** OPP returns 400
   `invalid_json` and the upstream receives nothing.
4. **Given** an invalid `x-opp` map, **When** it arrives, **Then** OPP returns the core's
   reason code and status with the 001 error body format, and the upstream receives
   nothing.
5. **Given** a request without `x-opp` whose text contains `{{opp:data:NAME}}`, **When**
   it arrives, **Then** OPP returns 400 `unknown_block` and the upstream receives nothing.
6. **Given** any rejection, **When** the caller reads the body, **Then** it contains only
   a fixed code, a fixed message and an optional position — no value, no field name, no
   message text.

---

### User Story 3 - Upstream failures are classified, never echoed (Priority: P1)

The upstream refuses, fails, hangs, answers with something that is not a JSON reply, or
answers with a body too large to hold. OPP classifies the failure with a fixed status and
code, or relays the upstream's own error unchanged, and adds nothing.

**Why this priority**: A proxy that hides upstream failures is unusable; one that echoes
upstream error details can leak what the upstream was told.

**Independent Test**: Each failure is provoked against the mock and the caller receives
the expected status and fixed code, with no overlap with input values.

**Acceptance Scenarios**:

1. **Given** the upstream answers non-2xx, **When** OPP gets it, **Then** the caller
   receives that status and body unchanged, with no restore and nothing added.
2. **Given** the upstream cannot be reached, **When** the attempt fails, **Then** OPP
   returns 502 `upstream_unreachable`.
3. **Given** the upstream does not answer within the timeout, **When** the deadline
   passes, **Then** OPP returns 504 `upstream_timeout`.
4. **Given** a 2xx reply that is not valid JSON, **When** OPP reads it, **Then** OPP
   returns 502 `upstream_invalid_response`.
5. **Given** a reply larger than the configured upstream limit, **When** it is read,
   **Then** OPP stops reading and returns 502 `upstream_body_too_large`.

---

### User Story 4 - One place to configure, and a refusal to start wrong (Priority: P2)

An operator configures OPP only through `OPP_` environment variables. Defaults work out
of the box for a local, private deployment. A bad value stops startup with a message that
names the variable and never prints its value. Binding to a non-loopback address prints
one warning about the internal-network rule.

**Why this priority**: Misconfiguration is the most likely way to expose or break the
service; Principle X and XI require explicit, predictable behavior.

**Independent Test**: Start with each variable valid, then invalid; the process starts and
reports the expected effective values, then exits non-zero naming the variable.

**Acceptance Scenarios**:

1. **Given** no environment variables, **When** OPP starts, **Then** it listens on
   `127.0.0.1:8080` and would forward to `https://api.deepseek.com`.
2. **Given** an invalid value for any `OPP_` variable, **When** OPP starts, **Then** it
   exits non-zero with a message that names the variable and not its value.
3. **Given** a non-loopback bind address, **When** OPP starts, **Then** it prints exactly
   one warning repeating the internal-network rule.
4. **Given** `OPP_STRICT_FIELDS=true`, **When** a row has an undeclared field, **Then**
   the core's strict rejection is returned as in 001.

---

### User Story 5 - Health and routing are boring (Priority: P2)

A load balancer or a human checks `GET /healthz`. Any other path is a 404, and a wrong
method on a known path is a 405. All three bodies are fixed.

**Why this priority**: Needed for operation, but nothing else depends on it.

**Independent Test**: Probe each path and method and compare the exact body.

**Acceptance Scenarios**:

1. **Given** `GET /healthz`, **When** it arrives, **Then** the body is exactly
   `{"status":"ok"}`.
2. **Given** an unknown path, **When** it arrives, **Then** OPP returns 404 with the fixed
   body and code `not_found`.
3. **Given** `GET /v1/chat/completions` or `POST /healthz`, **When** it arrives, **Then**
   OPP returns 405 with the fixed body and code `method_not_allowed`.

---

### User Story 6 - Logs say what happened, never what was said (Priority: P2)

An operator reads one line per request: request id, timing, status, the core's counts,
sizes and the upstream host. No body, no value, no credential header, no error detail —
at any log level.

**Why this priority**: Constitution VII is non-negotiable, and the log line is how
operators see the service without seeing the data.

**Independent Test**: At `OPP_LOG_LEVEL=info` with every library's maximum level forced
during the test, run a full request and every error path; the captured logs contain no
fixture value and no `Authorization` value.

**Acceptance Scenarios**:

1. **Given** a successful request, **When** it ends, **Then** exactly one line is logged
   with the allowed fields only.
2. **Given** a rejected or failed request, **When** it ends, **Then** exactly one line is
   logged with the allowed fields only, and the error detail is not logged.
3. **Given** any log level, **When** a request carries a declared value and an
   `Authorization` header, **Then** neither appears in the logs.
4. **Given** the caller disconnects mid-request, **When** the request ends, **Then** the
   mapping is dropped and wiped and one line is logged.

---

### Edge Cases

- A body exactly at the configured limit is accepted; one byte over is rejected.
- An empty body, whitespace only, or invalid UTF-8 is invalid JSON.
- A JSON body whose root is not an object is forwarded as the core returns it unchanged.
- `"stream": true` is rejected only when the top-level `stream` is the boolean `true`;
  other values are forwarded.
- A 2xx reply with an empty body is not valid JSON, so it becomes
  `upstream_invalid_response`.
- A 3xx upstream reply is relayed like any non-2xx reply; redirects are not followed.
- A non-2xx reply larger than `OPP_MAX_UPSTREAM_BODY_BYTES` is not relayed: it becomes 502
  `upstream_body_too_large`.
- A missing `Authorization` is forwarded as missing; the upstream's 401 is relayed.
- Duplicate allowlisted headers are forwarded as a single value.
- The upstream base URL with or without a trailing slash produces the same target path.
- A response with no `Content-Type` is returned with `application/json` when OPP restored
  it; a relayed non-2xx reply keeps the upstream's `Content-Type` when it has one.
- The client disconnects while the upstream is working: OPP aborts the upstream call
  immediately, the mock upstream sees its connection closed before it replies, the
  mapping is dropped and wiped, and the request is logged with status 499.
- An `http` upstream URL is accepted only for an internal host (loopback, a private
  address, `::1`, fc00::/7, link-local, or a single-label hostname); any other `http`
  URL stops startup, as does a URL with user info, a query or a fragment.
- Two concurrent requests carry different maps: values never cross between replies.
- The upstream answers 2xx with JSON that contains placeholders OPP did not create: they
  are left untouched, as in 001.
- A declared value hidden beyond the masking depth makes the request fail closed with the
  core's `masking_failed`, as in 001.

## Requirements *(mandatory)*

### Functional Requirements

**Endpoints and routing**

- **FR-001**: OPP MUST expose `POST /v1/chat/completions`, `GET /healthz`, and nothing
  else.
- **FR-002**: `GET /healthz` MUST return 200 with the exact body `{"status":"ok"}` and
  `Content-Type: application/json`.
- **FR-003**: An unknown path MUST return 404 with a fixed body and code `not_found`; a
  known path with a wrong method MUST return 405 with a fixed body and code
  `method_not_allowed`.
- **FR-004**: Every error response MUST use the 001 error body format
  (`{"error":{"type":"opp_error","code":…,"message":…,"position":…}}`), with a fixed
  message and no `position` for proxy-level errors. No error body may echo input.

**Request acceptance (in this order: size, parse, stream, mask, forward)**

- **FR-005**: OPP MUST enforce the request body limit while reading the body, before
  parsing. A body larger than the limit MUST return 413 `body_too_large` and nothing MUST
  be forwarded.
- **FR-006**: A body that is not valid JSON (including invalid UTF-8) MUST return 400
  `invalid_json` and nothing MUST be forwarded.
- **FR-007**: A body whose top-level `stream` is the boolean `true` MUST return 400
  `streaming_not_supported` and nothing MUST be forwarded.
- **FR-008**: A request without `x-opp` MUST be forwarded unchanged. If any of its strings
  contains a `{{opp:data:NAME}}` marker, OPP MUST return 400 `unknown_block` and forward
  nothing. (The 001 data model already requires this; the core's early return for a
  missing `x-opp` must be fixed as part of this spec.)
- **FR-009**: Masking MUST use the 001 core. Its reason codes and statuses MUST be
  returned unchanged with the 001 error body format, and nothing MUST be forwarded when
  masking fails.

**Forwarding and restore**

- **FR-010**: The masked body MUST be forwarded to
  `{OPP_UPSTREAM_BASE_URL}/chat/completions`, with one trailing slash on the base URL
  normalized.
- **FR-011**: A 2xx reply that is valid JSON MUST be restored with the 001 core and
  returned to the caller with its status, `Content-Type: application/json`, and the
  restored body.
- **FR-012**: A non-2xx reply MUST be relayed with its status and body unchanged (subject
  to FR-013's size limit): no restore, nothing added, no code added.
- **FR-013**: An unreachable upstream MUST return 502 `upstream_unreachable`; a timeout
  MUST return 504 `upstream_timeout` (the timeout covers the whole upstream exchange,
  from connecting to the last byte of the reply); a 2xx reply that is not valid JSON MUST
  return 502 `upstream_invalid_response`; a reply larger than
  `OPP_MAX_UPSTREAM_BODY_BYTES` MUST return 502 `upstream_body_too_large`.
- **FR-014**: OPP MUST NOT retry, MUST NOT follow redirects, and MUST NOT cache.

**Headers**

- **FR-015**: Toward the upstream, OPP MUST send only `Authorization` (unchanged, when the
  caller sent one), `Content-Type: application/json` (OPP re-serializes the body) and
  `Accept` (the caller's value when present, otherwise `application/json`). Every other
  request header MUST be dropped, including cookies and forwarding headers.
- **FR-016**: Toward the caller, OPP MUST return only the status code and `Content-Type`.
  Every other upstream response header MUST be dropped, including cookies and rate-limit
  headers.

**Lifetime and logs**

- **FR-017**: The placeholder mapping MUST exist only for the duration of one request and
  MUST be dropped and wiped on every path: success, rejection, upstream failure and client
  disconnect. When the caller disconnects while OPP waits for the upstream, OPP MUST abort
  the upstream call immediately, drop and wipe the mapping, and log status 499.
- **FR-018**: OPP MUST write exactly one log line per request it receives — including
  rejected requests, 404s, 405s and oversized bodies — with only: request id, timing,
  status, the core's counts when masking ran (messages, entities, blocks, fields, rows),
  request size, response size and upstream host. Each line is one JSON object. Only OPP's
  own events are emitted: logs from libraries are always suppressed, and `RUST_LOG` and
  any other non-`OPP_` setting are ignored. OPP MUST NOT log bodies, map values, field
  names, headers carrying credentials, or error details, at any level. A disconnected
  request is logged with status 499.
- **FR-019**: The request id MUST be generated by OPP for each request, opaque, unrelated
  to any input, and used only in the log line.

**Configuration**

- **FR-020**: OPP MUST be configured only through these variables, with these defaults:

  | Variable | Default | Meaning |
  |----------|---------|---------|
  | `OPP_UPSTREAM_BASE_URL` | `https://api.deepseek.com` | Base URL of the OpenAI-compatible chat upstream |
  | `OPP_BIND` | `127.0.0.1:8080` | Address OPP listens on |
  | `OPP_MAX_BODY_BYTES` | `1048576` (1 MiB) | Largest accepted request body |
  | `OPP_MAX_UPSTREAM_BODY_BYTES` | `8388608` (8 MiB) | Largest accepted upstream reply |
  | `OPP_UPSTREAM_TIMEOUT_SECS` | `120` | Deadline for one upstream call |
  | `OPP_STRICT_FIELDS` | `false` | Passed to the core as strict mode for data-block fields |
  | `OPP_LOG_LEVEL` | `info` | Verbosity of OPP's own events: `error`, `warn` or `info`; library logs are always suppressed |

- **FR-021**: An invalid value for any `OPP_` variable MUST stop startup with a non-zero
  exit and a message that names the variable and never prints its value. For
  `OPP_UPSTREAM_BASE_URL`, `https` is required, except for internal hosts — loopback,
  private addresses (10/8, 172.16/12, 192.168/16, 127/8, `::1`, fc00::/7, link-local) or
  a single-label hostname (no dot, for example `vllm`) — which may use `http`. A URL with
  user info, a query or a fragment is invalid. The decision uses the URL text only; OPP
  performs no DNS lookup.
- **FR-022**: When `OPP_BIND` is not a loopback address, OPP MUST log exactly one startup
  warning repeating the internal-network rule.

**Documentation**

- **FR-023**: The README MUST gain: curl, Python and Node integration examples; the
  configuration table of every `OPP_` variable (including `OPP_LOG_LEVEL`); a note that
  the upstream base URL must include the API's version path when the provider needs one
  (for example `https://api.openai.com/v1`, but `https://api.deepseek.com` as is),
  because OPP appends `/chat/completions`; and an updated status note saying the server
  exists and that streaming, the Docker quickstart and audio come later. The Docker
  quickstart and the deployment section stay in `004`.

**Required verification (constitution XIV)**

- **FR-024**: Tests against a local mock upstream MUST assert that the outbound bytes
  contain no declared value, for: multi-turn history, tool-call arguments, values that
  contain other values, repeated values, and a data block.
- **FR-025**: A test MUST assert that the caller receives the reply restored.
- **FR-026**: A no-payload-in-logs test MUST capture logs at `OPP_LOG_LEVEL=info` while
  forcing every library's maximum level internally during the test (to prove they stay
  suppressed), during a full request and every error path, and assert that no fixture
  value and no `Authorization` value appears.
- **FR-027**: A concurrency test MUST run many requests with different maps and assert
  that no reply contains another request's values.
- **FR-028**: For `stream: true`, an oversized body, invalid JSON, every upstream failure
  in FR-013, and a marker without `x-opp`: tests MUST assert that nothing was forwarded
  and that no response echoes input.
- **FR-029**: A test MUST assert that a caller disconnect while OPP waits for the upstream
  aborts the upstream call: the mock upstream sees its connection closed before it
  replies, the mapping is dropped, and status 499 is logged.

### Key Entities

- **Request**: The caller's HTTP request: body bytes, allowlisted headers, size.
- **Masked request**: The body the upstream receives: no `x-opp`, no declared values,
  blocks rendered at markers.
- **Mapping**: The request-scoped, in-memory pairing of placeholders and real values,
  created and wiped inside one request.
- **Upstream reply**: Status, body bytes and `Content-Type` from the chat upstream.
- **Restored reply**: The upstream reply with this request's placeholders replaced.
- **Log line**: One JSON object per request: id, timing, status, the counts when masking
  ran, sizes and upstream host.
- **Configuration**: The validated `OPP_` values, fixed for the process lifetime.
- **Mock upstream**: The test-only server that records what OPP sends and scripts replies.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: In the leak test set (multi-turn, tool-call arguments, containment,
  repetition, data block), the bytes captured by the mock upstream contain zero declared
  values, in 100% of cases.
- **SC-002**: For replies that use the request's placeholders, the caller receives the
  restored reply identical to the reply the upstream would have written with the real
  values, in 100% of cases.
- **SC-003**: At `OPP_LOG_LEVEL=info`, with every library's maximum level forced during
  the test, captured logs contain zero fixture values and zero `Authorization` values
  across the full request and every error path.
- **SC-004**: With 50 concurrent requests carrying different maps, zero replies contain
  another request's values.
- **SC-005**: Every rejected or failed request causes zero requests at the mock upstream
  and returns a fixed body with zero characters of input.
- **SC-006**: Exactly one log line is produced per request received — including
  rejections, 404s, 405s, oversized bodies and disconnects — with only the fields FR-018
  allows.
- **SC-007**: An invalid `OPP_` value stops startup with a non-zero exit and a message
  naming the variable; the value never appears.
- **SC-008**: A developer can make a first proxied chat request with the README's curl
  example in under five minutes.
- **SC-009**: For the 001 SC-006 workload (50 messages, 200 declared values, a 1,000-row
  block) sent through the service to a mock upstream that replies at once, OPP's added
  time stays under 50 ms at the 95th percentile on the reference machine.

## Assumptions

- The pinned decisions above are the user's; the choices below are defaults chosen in
  their absence.
- **Code names and defaults confirmed by the user on 2026-12-06**: `body_too_large`
  (413), `invalid_json` (400), `upstream_body_too_large` (502), `not_found` (404),
  `method_not_allowed` (405); 1 MiB request body, 8 MiB upstream reply, 120 s timeout,
  strict mode off. Status 499 is used only in logs for a disconnected request.
- **Default sizes and timeout**: 1 MiB request body (chat requests are text; data blocks
  are the largest part), 8 MiB upstream reply (long answers plus rendered blocks), 120 s
  timeout (non-streaming completions can take a minute). `OPP_STRICT_FIELDS` defaults to
  `false` because strict mode is off by default in the constitution.
- **Header details**: `Content-Type` toward the upstream is always `application/json`;
  `Accept` is the caller's value when present, otherwise `application/json`; duplicate
  allowlisted headers are forwarded as a single value. Relayed non-2xx replies keep the upstream's `Content-Type` when it has
  one.
- **Error body shape**: reused from `specs/001-masking-core/contracts/x-opp.md`; messages
  are fixed per code. Proxy-level codes have no `position`.
- **Request id**: generated per request (opaque), never taken from a caller header.
- **Shutdown**: on SIGTERM, OPP stops accepting connections, lets in-flight requests
  finish for up to `OPP_UPSTREAM_TIMEOUT_SECS` plus 5 seconds, then exits 0 regardless.
  (Clarified 2026-12-06; before: "for up to `OPP_UPSTREAM_TIMEOUT_SECS`, then exits 0".)
- **The core fix for FR-008** is implemented as part of this spec's work; no 001 document
  changes because `data-model.md` already requires the rejection.
- **No new runtime dependency** is expected beyond the stack Principle XI names. If the
  implementation turns out to need one, it is an open question for the user, not a spec
  change.
- **`OPTIONS` and `HEAD`** are not special-cased: they are wrong methods for the known
  paths and get 405.
- **Testing** uses a local mock upstream; no real API is contacted and no API key is used.
- The README stays honest (XII): it says what the service protects and what it does not,
  and states the internal-network rule in its first screen.

## Out of Scope

- Streaming responses (`003-streaming-restore`).
- Docker image, compose example and deployment section (`004-docker-and-readme`).
- Audio transcription relay (`005-audio-transcription`).
- Authentication, authorization, retries, caching, rate limiting, telemetry (Non-Goals).
