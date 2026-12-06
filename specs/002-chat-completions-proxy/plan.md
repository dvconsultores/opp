# Implementation Plan: Chat Completions Proxy

**Branch**: `002-chat-completions-proxy` | **Date**: 2026-12-06 | **Spec**:
[spec.md](./spec.md)

**Input**: Feature specification from `/specs/002-chat-completions-proxy/spec.md`

## Summary

Turn the `001-masking-core` library into the OPP HTTP service: a workspace that keeps the
001 crate as the masking core untouched (except the FR-008 marker fix) and adds a server
package with the chat endpoint (size limit → parse → stream check → mask → forward →
restore), the health endpoint, fixed 404/405 routing, environment-only configuration, a
header allowlist in both directions, a request-scoped mapping dropped on every path, and
one JSON log line per request written by a hand-made tracing subscriber that suppresses
library logs by construction.

## Technical Context

**Language/Version**: Rust stable, edition 2021

**Primary Dependencies**: axum 0.8, tokio 1 (`rt-multi-thread`, `macros`, `net`, `signal`,
`time`), reqwest 0.13 with `default-features = false` and feature `rustls` (aws-lc-rs provider, platform root store),
serde 1 (derive), serde_json 1, tracing 0.1. The 001 core keeps exactly serde_json,
zeroize and getrandom. No other runtime crate (no tower-http, uuid, url, anyhow).
`reqwest::Url` is used for URL parsing, so no direct `url` dependency.

**Storage**: N/A (memory only, as 001)

**Testing**: `cargo test` from the workspace root. Mock upstream and test client are
built with axum and reqwest, which are already runtime dependencies; tests use tokio's
test macros. No additional test-only crate is needed (`tower` is avoided by testing over
a real socket).

**Target Platform**: Linux server (container arrives in 004)

**Project Type**: workspace: library crate `opp` (the core, unchanged package) plus server
package `opp-server` whose binary is named `opp`. One shipped binary.

**Performance Goals**: SC-009 — for the 001 SC-006 workload sent through the service to a
mock upstream that replies at once, added time under 50 ms at p95.

**Constraints**: fail closed (nothing forwarded on rejection); size limits enforced before
parsing; timeout covers the whole upstream exchange; no payloads in logs; mapping dropped
and wiped on every path; one log line per request received, JSON object per line.

**Scale/Scope**: about 7 server source files and 9 integration test files; single
instance, no persistence, no state between requests.

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Status | Coverage |
|-----------|--------|----------|
| I. Declared identities never leave | PASS | Outbound leak tests against the mock upstream (D21): `no_declared_value_in_outbound_bytes` covers multi-turn history, tool arguments, containment, repetition and a data block; masking is done by the 001 core before any byte is sent (D6, D8). |
| II. Caller declares, OPP enforces | PASS | No detection is added; the server only transports the caller's map to the core (D6). |
| III. Default-deny and fail-closed | PASS | Rejections return fixed bodies, forward nothing and keep no mapping (D6, D7, D14): `streaming_rejected`, `oversized_body_rejected`, `invalid_json_rejected`, `marker_without_map_rejected`, plus every masking reason code. |
| IV. Names masked, numbers stay | PASS | Core behavior reused unchanged; the proxy never re-classifies fields (D6). |
| V. Untrackable placeholders | PASS | Core behavior reused unchanged; the server adds no identifier derived from values (D16 keeps request ids random). |
| VI. Stateless and memory-only | PASS | Mapping lives inside one request and is dropped and wiped on every path (D17, D18); no disk, no cache (FR-014). |
| VII. Nothing sensitive in logs or errors | PASS | The hand-made subscriber emits only OPP's own events (D3); the log schema has fixed keys (D17); errors carry fixed messages (D14). Named test: `no_payload_in_logs` (D21), plus `logs_never_contain_authorization`. |
| VIII. Faithful restore | PASS | 2xx replies restored by the core (D12); named test `response_is_restored`; non-2xx replies are relayed without restore (FR-012). |
| IX. Drop-in for any chat product | PASS | `POST /v1/chat/completions` with `x-opp` pass-through (D6); `Authorization` passed verbatim and no key held (D8). |
| X. Internal network only | PASS | Default bind `127.0.0.1:8080` (D4), non-loopback warning at startup (D19), exact `/healthz` body (D15), no authentication. |
| XI. Small and boring | PASS | Dependency list pinned in Technical Context and D2/D24; one binary (D1); `OPP_` variables only (D4); body limits enforced before parsing (D6). |
| XII. Honest claims | PASS | README update (FR-023) keeps the "what OPP protects and what it does not" section and makes no absolute claim. |
| XIII. Documentation is a deliverable | PASS | FR-023 adds curl/Python/Node examples, the full `OPP_` table and the status note. The Docker quickstart (item 3) and deployment section (item 8) stay in 004; the voice section (item 9) stays in 005, per the user's decisions. |
| XIV. Leak tests are the test suite's core | PASS | Named tests against the mock: `no_declared_value_in_outbound_bytes` (+ the five fixture variants), `tool_arguments_masked`, `contained_values_masked`, `repeated_values_masked`, `data_block_masked`, `no_payload_in_logs`, `concurrent_maps_do_not_mix`. |
| XV. Audio is relayed, never interpreted | N/A | No audio endpoint in this spec; audio relay is `005-audio-transcription`. |
| Non-goals | PASS | None touched: no authentication, no detection, no persistence, no routing/failover/caching/rate limiting, no telemetry. |

No violations. Complexity Tracking is empty; the workspace and the hand-made subscriber
are justified in D1 and D3.

## Pinned Decisions

**D1. Crate layout.** The root package stays `opp` (the 001 core) and keeps exactly
serde_json, zeroize and getrandom. The root `Cargo.toml` gains a `[workspace]` table with
`members = ["server"]` and `resolver = "2"`; nothing else in it changes. A new package
`server/` (name `opp-server`) depends on `opp = { path = ".." }` and declares
`[[bin]] name = "opp"`. Reason: the core's dependency set stays provable, 001's files do
not move, and there is still exactly one shipped binary. `cargo build` at the root builds
both; the binary runs from `server/`.

**D2. Server stack and features.** axum 0.8; tokio 1 with `rt-multi-thread`, `macros`,
`net`, `signal`, `time`; reqwest 0.13 with `default-features = false` and feature
`rustls` only (the `stream` feature is not needed: `Response::chunk()` is not gated by it;
see D11). HTTP/1.1 only: no `http2`, `charset`, `system-proxy` or `default-tls`, so no
`h2` in the tree. serde 1 with `derive`; serde_json 1; tracing 0.1. No other runtime
crate. `reqwest::Url` is the URL parser. Test code uses the same crates plus tokio test
macros and `log` (see D22). The 001 core's dependencies are untouched.

Verified against the pinned tree on 2026-12-06 (cargo tree / crate sources):
`rustls` selects `__rustls-aws-lc-rs`, so the provider is aws-lc-rs; `aws-lc-sys`
0.47.0 ships `CMakeLists.txt`, so the build stage needs cmake and a C compiler.
No cmake-free provider is reachable through reqwest 0.13's own features:
`rustls-no-provider` exists, but it requires the application to install a provider through
a direct `rustls` dependency, which Principle XI does not allow. The user accepted the
build-time toolchain for 004's build stage.

Root store: `rustls` also enables `dep:rustls-platform-verifier`; on Linux it loads the
system store through `rustls-native-certs` 0.8.5
(`rustls-platform-verifier-0.7.1/src/verification/others.rs:92`). **For 004**: the image
must ship CA certificates (copy the distribution's ca-certificates bundle into the
distroless image); without them, every https upstream fails with `upstream_unreachable`.

**D3. Log subscriber — decision for the user.** Recommended: a hand-made
`tracing::Subscriber` in `server/src/logging.rs` (~120 lines): `enabled()` returns true
only when the level is at most `OPP_LOG_LEVEL` and `metadata.target()` starts with `"opp"`;
all span methods are no-ops; `event()` writes the event's single `line` field (a
pre-serialized JSON string) plus a newline to stdout. Alternative: `tracing-subscriber`
0.3 with its `json` feature, which would need a written justification (one new direct
crate plus transitive crates, replacing ~120 lines of code we cannot otherwise test in
isolation). **Approved by the user on 2026-12-06; do not add `tracing-subscriber`.** The
binary installs no `log` logger and no `tracing-log` bridge, so records from libraries
that log through `log` (reqwest, rustls, rustls-platform-verifier) are dropped by
construction. Tests verify both paths (D22).

**D4. Configuration.** `server/src/config.rs`, `Settings::from_env() -> Result<Settings,
ConfigError>`; `ConfigError { variable: &'static str, reason: &'static str }` renders as
`opp: invalid value for <VAR>: <reason>` on stderr and exits 2. Missing variable → default;
empty string → invalid. Parsing: `SocketAddr` for `OPP_BIND`; `u64 > 0` for the byte
limits; integer seconds > 0 for the timeout; exactly `true`/`false` for
`OPP_STRICT_FIELDS`; exactly `error`/`warn`/`info` for `OPP_LOG_LEVEL`; URL by D5. A
message never contains the value.

**D5. Upstream URL rules.** `https` is always accepted. `http` is accepted only when the
host is: an IPv4 loopback (127/8), an IPv4 private address (10/8, 172.16/12, 192.168/16),
link-local (169.254/16), `::1`, an IPv6 unique-local (first byte `& 0xfe == 0xfc`,
fc00::/7) or link-local (fe80::/10), or a single-label hostname (non-empty, no `.`, for
example `vllm` or `localhost`). User info, a query or a fragment is rejected. Checks use
the URL text only; no DNS. `std`'s IPv6 unique-local/link-local helpers are unstable, so
the checks are written from octets and segments. The base URL may carry a path (for
example `https://api.openai.com/v1`); the request target is `{base}/chat/completions`
with one trailing slash normalized.

**D6. Request pipeline (fixed order).** request id → read body bytes under the limit →
parse JSON → `stream` check → `mask_request` → forward → restore/relay → response →
log. The handler takes `Result<Bytes, BytesRejection>`; the router is wrapped in
`DefaultBodyLimit::max(OPP_MAX_BODY_BYTES)`; a rejection with status 413 becomes
`body_too_large`, any other extraction error becomes `invalid_json`. The JSON root is
parsed with `serde_json::from_slice::<Value>`; a parse error is `invalid_json`.
`stream` is rejected only when the top-level value is the boolean `true`.

**D7. Masking errors.** `OppError.reason.status()`, `.code()` and `.message()` from the
core; `position` rendered with `Position`'s `Display` into the string field; body built by
D14. Nothing is forwarded.

**D8. Forwarding.** One `reqwest::Client` lives in the app state, built at startup with
`redirect(redirect::Policy::none())` and no client-level timeout (D9 owns the deadline).
Body bytes are `serde_json::to_vec(&masked.body)`. Outbound headers: `Authorization`
copied verbatim when present, `Content-Type: application/json`, `Accept` copied when
present. `Accept` is the caller's value when present, otherwise `application/json`, so
reqwest's vacant-header default never applies. No other header is sent.

Verified 2026-12-06: reqwest seeds `accept: */*` into the client defaults
(`client.rs:285`) and applies them at execute time into vacant request headers
(`client.rs:2631–2637`); `default_headers` only merges (`client.rs:1172–1176`). No public
API removes the seeded default, so the upstream request carries `accept: */*` when the
caller sent none — this conflicts with FR-015 and is an open question for the user. The
client also sets `.no_proxy()`, so proxy environment variables are ignored.

**D9. Timeout.** `tokio::time::timeout(OPP_UPSTREAM_TIMEOUT_SECS, exchange)` wraps the
whole exchange: send, response headers and reading the body to the end. Elapsed → 504
`upstream_timeout`. A connect or IO failure → 502 `upstream_unreachable`. Redirects are
not followed; a 3xx reply is a non-2xx reply and is relayed (D12).

**D10. FR-008 core fix (001 crate, test first).** In `mask()`, when `x-opp` is absent:
walk the body strings with the root-only `messages` rule of F7; the first `{{opp:data:`
with a closing `}}` is a marker. Under root message `k` → `Err(OppError::at(UnknownBlock,
Message(k)))`; under any other key → `Err(OppError::new(UnknownBlock))`; no marker or an
unterminated `{{opp:data:` → `Ok` with the body unchanged (no mapping, counts as today).
New core test file `tests/marker_without_map.rs`:
`marker_in_message_rejected_with_position`, `marker_in_tool_arguments_rejected_with_position`,
`marker_under_other_key_rejected_without_position`, `unterminated_marker_is_plain_text`,
`no_marker_body_unchanged`.

**D11. Upstream body reading.** Read with `Response::chunk()` in a loop into a `Vec<u8>`
with a running count; the first byte over `OPP_MAX_UPSTREAM_BODY_BYTES` stops reading and
returns 502 `upstream_body_too_large`. The limit applies before classification, so a huge
non-2xx body is also 502 (confirmed by the user on 2026-12-06). Verified: `chunk()` is
available without the `stream` feature
(`reqwest-0.13.5/src/async_impl/response.rs:310`; `bytes_stream` is the gated one, at
line 349), so `stream` is dropped from D2/D24.

**D12. Reply classification.** `status.is_success()`: parse the accumulated bytes as
`Value`; a parse error → 502 `upstream_invalid_response`; `restore_response(&mut value,
&mapping)`; serialize; respond with the upstream status and `Content-Type:
application/json`. Non-2xx: relay the status and the bytes unchanged, copying the
upstream `Content-Type` when present, nothing added, no restore.

**D13. Response headers.** Only `Content-Type` is copied to the caller. Framing headers
(`content-length`, `transfer-encoding`) are written by the HTTP layer and are not upstream
headers; nothing else is copied (cookies, rate-limit headers, `Server`, dates).

Verified 2026-12-06: a restored reply reaches the caller with exactly `content-type`,
`content-length` and a hyper-generated `date`; the upstream's distinctive `date`,
`server`, `set-cookie` and rate-limit headers do not pass through.

**D14. Error bodies.** Shape from `specs/001-masking-core/contracts/x-opp.md`:
`{"error":{"type":"opp_error","code":…,"message":…,"position":…}}`, `position` omitted
when absent, fixed messages listed in contracts/http.md. 404/405 use the same shape
(`not_found`, `method_not_allowed`). No body echoes input.

**D15. Routing.** `POST /v1/chat/completions`; `GET /healthz` returns exactly the bytes
`{"status":"ok"}` with `application/json`; a fallback returns 404 for an unknown path and
405 for a known path with a wrong method (both fixed bodies from D14). `HEAD` and
`OPTIONS` are wrong methods for known paths. The 404 and 405 fallbacks also emit the one
D17 log line, without counts and without `upstream_host`.

**D16. Request id.** 8 bytes from `getrandom::fill`, 16 lowercase hex characters,
generated before the body is read and never derived from input. If `getrandom` fails the
request is rejected with 500 `masking_failed` (the only 500) and nothing is forwarded.

**D17. Log line.** One JSON object per line on stdout, exactly once per received request,
keys and presence:

| Key | Type | Presence |
|-----|------|----------|
| `id` | string (16 hex) | always |
| `status` | number (499 for a disconnect) | always |
| `ms` | number (integer milliseconds) | always |
| `req_bytes` | number (bytes read; 0 when none) | always |
| `res_bytes` | number (bytes written; 0 when none) | always |
| `upstream_host` | string (host only, no port or path) | only when an upstream call was attempted |
| `messages`, `entities`, `blocks`, `fields`, `rows` | numbers | only when masking ran |

No other keys, ever. The line is built by a `RequestLog` guard: `finish(status)` sets the
status; `Drop` emits with 499 when `finish` was never called (disconnect).

**D18. Disconnect detection and cancellation.** Production code does not peek at the
socket: hyper drops the request future when the peer closes, which runs `RequestLog`'s
`Drop` (emits 499), drops `Masked` (mapping wiped by 001) and drops the reqwest future
(the upstream connection is closed, aborting the call). Deterministic test (D21): a raw
`TcpListener` mock reads the request head, signals "connected" on a `oneshot`, then awaits
EOF without replying; the test client sends a request, waits for "connected", closes its
socket, and then awaits "closed" from the mock under a 5 s timeout and asserts the
captured log line for that request id has `status: 499`. All synchronization is
channels/EOF; no sleeps. If `client_disconnect_cancels_upstream` fails, stop and report;
do not work around it.

**D19. Startup and shutdown.** Validate settings, build state, bind the listener, then log
one info JSON line (pinned in contracts/http.md). When the bind address is not loopback,
log one warn JSON line whose `message` is the exact text in contracts/http.md. Serve with
`axum::serve(...).with_graceful_shutdown(sigterm())`: SIGTERM stops accepting, in-flight
requests finish for up to `OPP_UPSTREAM_TIMEOUT_SECS` plus 5 seconds, then exit 0
regardless (a watchdog task performs the hard exit; narrowed 2026-12-06). Configuration errors
print to stderr and exit 2; the core library path keeps its no-I/O rule.

**D20. Mock upstream and client (tests).** Mock: an axum app on `127.0.0.1:0` recording
each request (`headers`, `body`) in an `Arc<Mutex<Vec<Captured>>>` and replying from a
script (status, bytes, `Content-Type`, optional delay, optional "hold until released").
For the concurrency test the mock echoes the masked user message it received back as the
assistant content, so each reply carries that request's own placeholders. Disconnect
test: a raw `TcpListener` as described in D18. Client: a `reqwest::Client` pointed at
OPP's bound address; each test starts OPP on `127.0.0.1:0` and reads the actual port.

**D21. Test files and names.** `server/tests/common/mod.rs` (mock, client, log capture,
`Settings` builder); `proxy_leak.rs`: `no_declared_value_in_outbound_bytes` (asserts the
request line, every header the mock received and the received body),
`multi_turn_history_masked`, `tool_arguments_masked`, `contained_values_masked`,
`repeated_values_masked`, `data_block_masked`,
`declared_value_in_custom_header_is_dropped` (a declared value in a custom request header
never reaches the upstream); `proxy_restore.rs`: `response_is_restored`;
`proxy_logs.rs`: `no_payload_in_logs`, `logs_never_contain_authorization`,
`one_line_per_request_received`; `proxy_concurrency.rs`: `concurrent_maps_do_not_mix`
(50 requests; the mock echoes each masked user message, and every reply must contain its
own real values and no other request's values or placeholders); `proxy_failures.rs`: `streaming_rejected`, `oversized_body_rejected`,
`invalid_json_rejected`, `marker_without_map_rejected`, `upstream_unreachable`,
`upstream_timeout`, `upstream_invalid_response`, `upstream_body_too_large`,
`non_2xx_relayed`; `proxy_headers.rs`: `header_allowlist_both_directions`;
`proxy_disconnect.rs`: `client_disconnect_cancels_upstream`; `proxy_config.rs`:
`defaults_apply`, `invalid_config_exits`, `non_loopback_warning`; `proxy_routing.rs`:
`healthz_exact_body`, `unknown_path_404`, `wrong_method_405`.

**D22. Log capture in tests (both logging paths).** Verified 2026-12-06: tracing 0.1.44
has no `subscriber::set_max_level` (docs list only `set_default`, `set_global_default`,
`with_default`); `tracing::subscriber::Interest` is public, so callsite interest is forced
by the capturing subscriber's `register_callsite` returning `Interest::always()`.
Under the pinned features, `axum`'s `tracing` feature is enabled and `axum::serve` emits
`trace!("connection … accepted")`; `hyper`'s `tracing` feature is off; `reqwest`,
`rustls` and `rustls-platform-verifier` log through `log`; `h2` is absent; tokio's
`tracing` feature is off.

The test installs one capturing subscriber (global, via `std::sync::Once`) with two
buffers: `attempted` receives every event that reaches it, and `emitted` receives only the
events that pass the production filter (target starting with `opp` and level at most
`OPP_LOG_LEVEL`). It also installs a capturing `log` logger (dev-dependency `log`, already
a transitive dependency; test-only per XI) to prove the `log` path is exercised, while the
production binary installs no logger and no bridge, so those records are dropped.

Assertions in `no_payload_in_logs`: `emitted` contains only `opp` targets and no fixture
value or `Authorization` value; `attempted` contains at least one real `axum`-target event
during a full request (the serve trace) and none of those axum events reach `emitted`; the
capturing `log` logger at `Trace` records at least one `reqwest` or `rustls` record during
a full request, while `emitted` contains none of it — proving both library paths are
exercised and dropped; a synthetic event with `target: "hyper"` appears in `attempted`
but not in `emitted`, as a second proof of the filter.

**D23. Strict mode.** `OPP_STRICT_FIELDS` maps unchanged to the core's
`Settings.strict_fields`; strict behavior stays 001's (`undeclared_field`).

**D24. Dependencies, pinned.** axum `0.8`; tokio `1` (`rt-multi-thread`, `macros`, `net`,
`signal`, `time`); reqwest `0.13` (`default-features = false`, feature `rustls`
only); serde `1` (`derive`); serde_json `1`; tracing `0.1`; and `getrandom` `0.4` for
request ids (justified in R3; already in the tree via the core). Core: serde_json
(`preserve_order`), zeroize, getrandom — unchanged. Any other runtime crate (including
`tower-http`, `uuid`, `url`, `anyhow`, `tracing-subscriber`) would need a written
justification and the user's approval; none is used. The `tracing-subscriber` question is
open (D3).

## Project Structure

### Documentation (this feature)

```text
specs/002-chat-completions-proxy/
├── plan.md
├── research.md
├── data-model.md
├── contracts/http.md     # routes, statuses, codes, headers, bodies, OPP_ variables
├── quickstart.md
├── checklists/requirements.md
└── spec.md
```

### Source Code (repository root)

```text
Cargo.toml                 # workspace root + 001 core package (deps unchanged)
src/                       # 001 core (unchanged except D10)
tests/                     # 001 tests (+ marker_without_map.rs from D10)
server/
├── Cargo.toml             # opp-server, [[bin]] name = "opp"
├── src/
│   ├── main.rs            # startup, bind, warning, serve, graceful shutdown (D4, D19)
│   ├── config.rs          # Settings::from_env, URL rules (D4, D5)
│   ├── app.rs             # router, AppState, handlers (D15)
│   ├── chat.rs            # pipeline: limits, parse, stream, mask, state (D6, D7)
│   ├── upstream.rs        # reqwest client, exchange, limit, classification (D8, D9, D11, D12)
│   ├── error.rs           # proxy codes, fixed messages, error bodies (D14)
│   └── logging.rs         # hand-made subscriber, RequestLog, JSON schema (D3, D17, D18)
└── tests/
    ├── common/mod.rs
    ├── proxy_leak.rs
    ├── proxy_restore.rs
    ├── proxy_logs.rs
    ├── proxy_concurrency.rs
    ├── proxy_failures.rs
    ├── proxy_headers.rs
    ├── proxy_disconnect.rs
    ├── proxy_config.rs
    └── proxy_routing.rs
```

**Structure Decision**: workspace with the existing root package as the core plus one
server package (D1), so the core's dependency set stays exactly serde_json, zeroize and
getrandom while a single binary ships.

## Complexity Tracking

No constitution violations. Two choices carry a short justification:

| Choice | Why needed | Simpler alternative rejected because |
|--------|------------|--------------------------------------|
| Workspace instead of one crate | Keeps the core's dependency set exactly serde_json/zeroize/getrandom, as XI and 001 require | A single crate would give the core package the server's dependencies, so its minimal set could no longer be stated or enforced |
| Hand-made tracing subscriber | Emits only OPP's events and owns the JSON schema with no new runtime dependency | `tracing-subscriber` adds a direct dependency that XI would require us to justify (rejected by the user on 2026-12-06) |
| Server calls `getrandom` directly for request ids | Same crate the 001 core already uses and the tree already contains; adds no dependency; a failure fails closed with 500 `masking_failed` | A counter or time-based id would be linkable across requests (against V's intent), and a `uuid` crate is not allowed |
