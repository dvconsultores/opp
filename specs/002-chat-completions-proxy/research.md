# Research: Chat Completions Proxy

Versions checked on 2026-12-06 with `cargo search` and `cargo tree` in a scratch
project: axum 0.8.9, tokio 1.54.1, reqwest 0.13.5, serde 1.0.229, tracing 0.1.44,
tracing-core 0.1.36, hyper 1.13.0, rustls 0.23.48, rustls-platform-verifier 0.7.1,
rustls-native-certs 0.8.5, log 0.4.35. reqwest 0.13 has no `rustls-tls` feature; TLS comes
from `rustls` (aws-lc-rs provider, platform root store). `h2` is absent because `http2`
is off.

## R1. Crate layout

- **Decision**: workspace; root package `opp` stays the core with exactly serde_json,
  zeroize and getrandom; new member `server/` (`opp-server`, binary `opp`) depends on the
  core by path.
- **Rationale**: the core's dependency set stays provable; 001's files do not move; one
  shipped binary.
- **Alternatives considered**: one crate with a binary (core package would carry the
  server's dependencies, so "the core keeps exactly three dependencies" could no longer be
  enforced); moving the core into `crates/opp-core` (renames and rewrites 001's paths for
  no gain).

## R2. JSON log lines without a new dependency

- **Decision**: hand-made `tracing::Subscriber` that accepts only targets starting with
  `"opp"` and writes a pre-serialized JSON string carried in one event field.
- **Rationale**: zero new runtime dependencies (Principle XI), library logs suppressed by
  construction, schema owned in one place.
- **Alternatives considered**: `tracing-subscriber` 0.3 with `json` (standard, but a new
  direct dependency plus transitives; rejected by the user on 2026-12-06).
- **Verified**: tracing 0.1.44 exposes `subscriber::Interest` but no
  `subscriber::set_max_level` (docs list only `set_default`, `set_global_default`,
  `with_default`), so tests force callsite interest with `register_callsite` returning
  `Interest::always()`. Under the pinned features, `axum`'s `tracing` feature is on and
  `axum::serve` emits `trace!("connection … accepted")`; `hyper`'s `tracing` feature is
  off; `reqwest`, `rustls` and `rustls-platform-verifier` log through `log`; `h2` is
  absent; tokio's `tracing` feature is off. The production binary installs no `log`
  logger and no bridge, so the `log` records are dropped.

## R3. Request body limit with a fixed error body

- **Decision**: `DefaultBodyLimit::max(OPP_MAX_BODY_BYTES)` on the router and the handler
  receives `Result<Bytes, BytesRejection>`; a 413 rejection becomes `body_too_large`, any
  other extraction failure becomes `invalid_json`.
- **Rationale**: axum built-in limit, enforced while reading and before parsing (XI, FR-005),
  while still producing OPP's own error body instead of axum's default text.
- **Alternatives considered**: reading the body by hand (more code, same result); a custom
  extractor (unnecessary); `tower-http` (a new runtime crate, not allowed).

## R4. Upstream reply size limit

- **Decision**: `Response::chunk()` in a loop with a running count; stop at the limit.
- **Rationale**: `Response::bytes()` reads without a bound; `chunk()` streams without the
  `stream` feature (verified in reqwest 0.13.5 `src/async_impl/response.rs:310`; only
  `bytes_stream` is gated, line 349), so no extra feature is needed.
- **Alternatives considered**: `bytes_stream()` with the `stream` feature (unnecessary);
  checking only `Content-Length` (missing on chunked replies); `http_body_util` (new
  crate).

## R5. Timeout over the whole exchange

- **Decision**: `tokio::time::timeout` around send + body read; the reqwest client has no
  own timeout.
- **Rationale**: FR-013 defines the deadline as connecting through the last byte; a
  client-level connect/read timeout would fire per phase and split the classification.
- **Alternatives considered**: reqwest `.timeout()` (does not cover streaming reads the way
  FR-013 defines it); per-phase timeouts (more states, harder to test).

## R6. Upstream URL validation without new dependencies

- **Decision**: parse with `reqwest::Url`; allow `https` always; allow `http` only for
  internal hosts (loopback, 10/8, 172.16/12, 192.168/16, link-local, `::1`, fc00::/7,
  IPv6 link-local, or a single-label hostname); reject user info, query and fragment; no
  DNS.
- **Rationale**: `reqwest` re-exports `url`, so no direct `url` dependency; std's
  `Ipv6Addr::is_unique_local`/`is_unicast_link_local` are unstable, so the octet/segment
  checks are written explicitly.
- **Alternatives considered**: a `url` dependency (not allowed); parsing host strings by
  hand from the raw text (loses IPv6 bracket handling).

## R7. Disconnect cancellation

- **Decision**: no socket peeking in production; hyper drops the request future when the
  peer closes, which drops the `RequestLog` guard (499), the `Masked` mapping (wiped by
  001) and the reqwest future (upstream connection closed). The test proves it with a raw
  `TcpListener` mock that signals when it sees EOF before replying.
- **Rationale**: FR-017/Q3 need the upstream call aborted and the mapping wiped without
  introducing a second source of truth; drop semantics do both.
- **Alternatives considered**: a `select!` against a "connection closed" signal (hyper does
  not expose one to the handler); polling the socket (flaky).
- **Accepted by the user on 2026-12-06**: if `client_disconnect_cancels_upstream` fails,
  stop and report; do not work around it.

## R8. Graceful shutdown

- **Decision**: `axum::serve(...).with_graceful_shutdown` on SIGTERM (tokio `signal`).
- **Rationale**: FR-022/SIGTERM assumption: stop accepting, let in-flight requests finish
  bounded by the upstream timeout, exit 0.
- **Alternatives considered**: immediate exit (would drop in-flight mappings mid-response).

## R9. JSON log lines, one object per line

- **Decision**: OPP events carry a single `line` field holding the serialized JSON; the
  subscriber appends a newline. Startup events use the same mechanism.
- **Rationale**: one object per line, stable schema, no formatting inside the handler.
- **Alternatives considered**: formatting JSON at the subscriber from structured fields
  (more subscriber code, same output).
- **Test design**: the capturing subscriber keeps an `attempted` buffer (every event) and
  an `emitted` buffer (events passing the production filter). It installs a capturing
  `log` logger (dev-dependency, already a transitive crate) so the `log` path is proven
  exercised, while production installs neither a logger nor a bridge. A synthetic
  `target: "hyper"` event proves the filter; the axum trace event proves a real library
  target reaches `attempted`.

## R10. Request id

- **Decision**: 8 bytes from `getrandom::fill` → 16 lowercase hex characters.
- **Rationale**: core dependency already present, fixed length, opaque; getrandom failure
  fails closed with 500 `masking_failed` (the only 500).
- **Alternatives considered**: a `uuid` dependency (not allowed); a counter (linkable
  across requests, violates V's spirit).

## R11. TLS provider and root store

- **Decision**: reqwest's `rustls` feature only: aws-lc-rs provider and
  `rustls-platform-verifier`, which on Linux loads the system store through
  `rustls-native-certs` 0.8.5
  (`rustls-platform-verifier-0.7.1/src/verification/others.rs:92`).
- **Rationale**: no cmake-free provider is reachable through reqwest 0.13's features;
  `rustls-no-provider` would require the application to install a provider through a
  direct `rustls` dependency, which Principle XI does not allow. Native-tls would pull
  OpenSSL.
- **Consequences**: the build stage needs cmake and a C compiler (`aws-lc-sys` 0.47.0
  ships `CMakeLists.txt`); the runtime image must ship CA certificates (note for 004),
  otherwise every https upstream fails with `upstream_unreachable`.

## R12. reqwest default headers and proxy environment

- **Verified 2026-12-06**: `ClientBuilder::new` seeds `accept: */*`
  (`reqwest-0.13.5/src/async_impl/client.rs:285`); `default_headers` merges into that map
  (`:1172–1176`); at execute time the defaults are inserted into vacant request headers
  (`:2631–2637`). No public API removes the seeded default, so an outbound request carries
  `accept: */*` unless the caller sent an `Accept` — a conflict with FR-015, pending the
  user's decision.
- **Proxy environment**: `ClientBuilder::no_proxy()` (`client.rs:1436`) exists and is
  used, so `HTTP_PROXY`/`HTTPS_PROXY`/`ALL_PROXY` (and lowercase variants) cannot divert
  the upstream call. G2's test proves it from T017 onwards.
- **Alternatives considered**: `default_headers(HeaderMap::new())` (does not remove the
  seed); removing the header from a built `Request` before `Client::execute` (execute
  re-inserts it into the now-vacant entry); a direct `hyper` client (new dependency,
  requires approval).
- **Resolution (user decision, 2026-12-06)**: OPP always sets `Accept` explicitly — the
  caller's value when present, otherwise `application/json` — so the library default
  never applies. FR-015, contracts/http.md, plan D8 and the G1 test were amended.

