---

description: "Task list for 002-chat-completions-proxy"
---

# Tasks: Chat Completions Proxy

**Input**: Design documents from `/specs/002-chat-completions-proxy/`

**Prerequisites**: plan.md, spec.md, research.md, data-model.md, contracts/http.md,
quickstart.md

**Tests**: REQUIRED. Constitution XIV makes leak tests the core of the suite and every
request path has a named test in plan D21. In every story phase the test tasks come first
and must fail before their implementation task.

**Organization**: grouped by user story. "D5" etc. refer to Pinned Decisions in plan.md;
"R2" to research.md.

## Format: `[ID] [P?] [Story] Description`

- **[P]**: can run in parallel (different files, no dependency on an unfinished task)
- **[Story]**: US1–US6 from spec.md
- All fixture values in tests are synthetic.

## Rules for every task

- No dependency outside plan D24: axum, tokio, reqwest (rustls only), serde/serde_json,
  tracing; test-only `log`. No `tower-http`, `uuid`, `url`, `anyhow`,
  `tracing-subscriber` or any other runtime crate.
- No `unsafe`. No `unwrap`/`expect`/`panic!` on input in `src/` or `server/src/`.
- Nothing logged except the D17 line; the core keeps its no-I/O rule.
- A task is done when its DoD holds and `cargo fmt --check`,
  `cargo clippy --all-targets -- -D warnings` and `cargo test` pass.

---

## Phase 1: Setup (workspace and server skeleton)

- [x] T001 Create the workspace (D1, D24): add `[workspace] members = ["server"]`,
      `resolver = "2"` to the root `Cargo.toml` (package `opp` unchanged), create
      `server/Cargo.toml` (`opp-server`, `[[bin]] name = "opp"`, dependencies exactly
      `opp = { path = ".." }`, `axum = "0.8"`, tokio 1 with
      `rt-multi-thread`/`macros`/`net`/`signal`/`time`,
      `reqwest = { version = "0.13", default-features = false, features = ["rustls"] }`,
      `serde` 1 with `derive`, `serde_json = "1"`, `tracing = "0.1"`, dev-dependency
      `log = "0.4"`), and `server/src/main.rs` stub. DoD: `cargo build` builds both
      packages; `cargo tree -p opp` shows only serde_json/zeroize/getrandom; `cargo tree
      -p opp-server` shows no tower-http, uuid, url, anyhow or tracing-subscriber.
- [x] T002 [P] Create the server module skeleton (`config.rs`, `app.rs`, `chat.rs`,
      `upstream.rs`, `error.rs`, `logging.rs`) wired from `main.rs`, and
      `server/tests/common/mod.rs` with the mock upstream (axum on `127.0.0.1:0`,
      records headers/body, scripts replies, D20), the test client, a settings builder
      and the log capture primitives (D22). DoD: compiles; a smoke test starts the mock,
      sends one request with the client and sees it recorded.

---

## Phase 2: Foundational (blocking prerequisites)

- [x] T003 [P] Write the core tests for FR-008 in `tests/marker_without_map.rs` (D10):
      `marker_in_message_rejected_with_position`,
      `marker_in_tool_arguments_rejected_with_position`,
      `marker_under_other_key_rejected_without_position`,
      `unterminated_marker_is_plain_text`, `no_marker_body_unchanged`. DoD: tests
      compile and fail.
- [x] T004 Implement the FR-008 fix in `src/mask.rs` (D10): with `x-opp` absent, scan the
      body strings using the root-only `messages` rule; the first `{{opp:data:` with a
      closing `}}` yields `UnknownBlock` — `Message(k)` when under root message `k`,
      otherwise no position — and no marker returns the body unchanged. DoD: T003 passes;
      no other core file changes; the full core suite stays green.
- [x] T005 [P] Implement `server/src/config.rs` (D4, D5): `Settings::from_env` with every
      variable, default, empty-is-invalid, the URL rules and the error type rendered as
      `opp: invalid value for <VAR>: <reason>`; unit tests for each variable, the
      defaults and the URL matrix (https, internal http hosts, single-label host, user
      info, query, fragment). Implements `Configuration.upstream_base_url`,
      `Configuration.bind`, `Configuration.max_body_bytes`,
      `Configuration.max_upstream_body_bytes`, `Configuration.upstream_timeout_secs`,
      `Configuration.strict_fields` and `Configuration.log_level` from data-model.md.
      DoD: unit tests pass; a message never contains a value.
- [x] T006 [P] Implement `server/src/error.rs` (D14): the codes, statuses and fixed
      messages of contracts/http.md and the error-body builder; unit tests per code and
      per body shape. DoD: unit tests pass; bodies match the contract exactly.
- [x] T007 [P] Implement `server/src/logging.rs` (D3, D17): the hand-made
      `tracing::Subscriber` (enabled only for `opp` targets, JSON `line` field, one
      object per line) and the `RequestLog` guard (`finish(status)`, `Drop` emits 499);
      unit tests for the schema keys, target filtering and the guard. DoD: unit tests
      pass; a synthetic non-`opp` event is dropped. Emits the `Log line.id`,
      `Log line.status`, `Log line.ms`, `Log line.req_bytes` and `Log line.res_bytes`
      fields of data-model.md, plus `Log line.upstream_host` and the five
      `Log line.*` count fields when their presence rules allow.

**Checkpoint**: core fix in place, configuration, errors and logging ready.

---

## Phase 3: User Story 1 - Masked proxy (Priority: P1) 🎯 MVP

**Goal**: a valid chat request is masked, forwarded, restored and returned.

**Independent Test**: the mock upstream receives no declared value anywhere; the caller
receives the reply with real values.

- [x] T008 [P] [US1] Write `server/tests/proxy_leak.rs` (D21):
      `no_declared_value_in_outbound_bytes` (request line, every received header and the
      received body), `multi_turn_history_masked`, `tool_arguments_masked`,
      `contained_values_masked`, `repeated_values_masked`, `data_block_masked`,
      `declared_value_in_custom_header_is_dropped`. DoD: tests compile and fail.
- [x] T009 [P] [US1] Write `server/tests/proxy_headers.rs`
      (`header_allowlist_both_directions`) and `server/tests/proxy_restore.rs`
      (`response_is_restored`). DoD: tests compile and fail.
- [x] T010 [P] [US1] Write `server/tests/proxy_concurrency.rs`
      (`concurrent_maps_do_not_mix`): 50 concurrent requests with distinct maps; the mock
      echoes each masked user message; every reply must contain its own real values and
      no other request's values or placeholders. DoD: test compiles and fails.
- [x] T011 [US1] Implement the valid-request path: `chat.rs` (body bytes, JSON parse,
      `mask_request`), `upstream.rs` (client, target URL D5, allowlisted headers D8,
      2xx restore D12), `app.rs` (router, state, handler) and `main.rs` wiring (bind,
      serve). The `Masked` value is owned by the handler scope so the mapping is dropped
      and wiped when the request ends. DoD: T008–T010 pass.

**Checkpoint**: the masked proxy works end to end.

---

## Phase 4: User Story 2 - Rejected requests (Priority: P1)

**Goal**: nothing is forwarded when OPP rejects, and no body echoes input.

- [x] T012 [P] [US2] Write the rejection tests in `server/tests/proxy_failures.rs`:
      `streaming_rejected`, `oversized_body_rejected`, `invalid_json_rejected`,
      `marker_without_map_rejected`; each asserts the mock received zero requests and
      the body echoes nothing. DoD: tests compile and fail.
- [x] T013 [US2] Implement rejections in `chat.rs`/`app.rs` (D6): `DefaultBodyLimit` with
      the `BytesRejection` mapping (413 `body_too_large`, otherwise 400
      `invalid_json`), parse failure, `stream: true` (400 `streaming_not_supported`),
      masking errors from the core; fixed bodies (D14); nothing forwarded. DoD: T012
      passes.

---

## Phase 5: User Story 3 - Upstream failures (Priority: P1)

**Goal**: every upstream failure is classified or relayed, never echoed.

- [x] T014 [P] [US3] Write the upstream tests in `server/tests/proxy_failures.rs`:
      `upstream_unreachable`, `upstream_timeout`, `upstream_invalid_response`,
      `upstream_body_too_large`, `non_2xx_relayed`. DoD: tests compile and fail.
- [x] T015 [US3] Implement classification in `upstream.rs`/`chat.rs` (D9, D11, D12):
      timeout over the whole exchange (504), connect/IO (502), `chunk()` read with the
      running limit (502), 2xx invalid JSON (502), non-2xx relay; fixed bodies. DoD: T014
      passes.

---

## Phase 6: User Story 4 - Configuration and startup (Priority: P2)

**Goal**: environment-only configuration; a bad value stops startup; a non-loopback bind
warns once.

- [x] T016 [P] [US4] Write `server/tests/proxy_config.rs`: `defaults_apply`,
      `invalid_config_exits` (spawn `CARGO_BIN_EXE_opp` with a bad value; exit 2; stderr
      names the variable and never the value), `non_loopback_warning` (spawn on
      `0.0.0.0:0`; exactly one pinned warning line), and `sigterm_exits_zero` (spawn
      `CARGO_BIN_EXE_opp` on `127.0.0.1:0`, wait for the startup line on stdout, send
      SIGTERM with `std::process::Command::new("kill").args(["-TERM", &pid])`, and assert
      exit code 0 within 5 s; no new crate). DoD: tests compile and fail.
- [x] T017 [US4] Implement startup in `main.rs` (D4, D19): validate, print the config
      error to stderr and exit 2, bind, emit the startup info line, emit the pinned
      warning when the bind is not loopback, serve with SIGTERM graceful shutdown. DoD:
      T016 passes.

---

## Phase 7: User Story 5 - Health and routing (Priority: P2)

**Goal**: exact health body, 404 for unknown paths, 405 for wrong methods.

- [x] T018 [P] [US5] Write `server/tests/proxy_routing.rs`: `healthz_exact_body`,
      `unknown_path_404`, `wrong_method_405`. DoD: tests compile and fail.
- [x] T019 [US5] Implement routing and fallbacks in `app.rs` (D15): `/healthz` exact
      bytes, fallback 404, method 405 (including `HEAD`/`OPTIONS`). DoD: T018 passes.

---

## Phase 8: User Story 6 - Logs (Priority: P2)

**Goal**: one JSON line per request received, no payloads, disconnect cancels upstream.

- [ ] T020 [P] [US6] Write `server/tests/proxy_logs.rs` with the D22 capture
      infrastructure (capturing subscriber with `attempted`/`emitted` buffers via
      `register_callsite → Interest::always()`; a test-only capturing `log` logger at
      `Trace`) and the tests `no_payload_in_logs`, `logs_never_contain_authorization`,
      `one_line_per_request_received` (success, rejection, 404, 405, oversized). DoD:
      tests compile and fail. The tests assert that `attempted` contains at least one
      real `axum`-target event during a full request and that none of those axum events
      reach `emitted`; the synthetic `hyper`-target event remains a second check; the
      capturing `log` logger records at least one `reqwest` or `rustls` record during a
      full request, while the production sink (`emitted`) contains none of it and no
      fixture or `Authorization` value.
- [ ] T021 [US6] Complete the logging wiring so every request received produces exactly
      one D17 line (rejections, 404s, 405s, oversized bodies included) and only OPP
      events reach the sink. It emits the `Log line.*` fields of data-model.md with their
      presence rules (`Log line.upstream_host` only when an upstream call was attempted;
      the count fields only when masking ran). DoD: T020 passes.
- [ ] T022 [P] [US6] Write `server/tests/proxy_disconnect.rs`
      (`client_disconnect_cancels_upstream`) with the raw-TCP mock of D18 (request head
      read, `connected` signal, EOF await, `closed` signal; the client closes after
      `connected`). DoD: test compiles and fails.
- [ ] T023 [US6] Implement disconnect handling (D18): the `RequestLog` guard's `Drop`
      emits 499 and drops `Masked`; the reqwest future is dropped with the request. DoD:
      T022 passes. **If `client_disconnect_cancels_upstream` fails, stop and report; do
      not work around it.**

---

## Phase 9: Polish and cross-cutting concerns

- [ ] T024 [P] Update `README.md` (FR-023): curl, Python and Node examples; the
      configuration table with every `OPP_` variable including `OPP_LOG_LEVEL`; the
      upstream version-path note (`https://api.openai.com/v1` versus
      `https://api.deepseek.com`); the status note (server exists; streaming `003`,
      Docker `004`, audio `005`). DoD: matches contracts/http.md; keeps the
      "what OPP protects and what it does not" section; no absolute claim.
- [ ] T025 [P] Add `server/tests/proxy_perf.rs` with `#[ignore]`
      `perf_proxy_001_workload` (SC-009): the 001 SC-006 workload (50 messages, 200
      declared values, a 1,000-row block) through OPP to a mock that replies at once, 100
      sequential requests, p95 of per-request wall time under 50 ms. DoD: `cargo test
      --release -- --ignored perf_proxy` passes and prints the p95.
- [ ] T026 Final checks: `cargo fmt --check`; `cargo clippy --all-targets -- -D
      warnings` for the workspace; `cargo test` (core and server); source grep across
      `src/` and `server/src/` for `unsafe`, `unwrap(`, `expect(`, `panic!`,
      `println!`, `eprintln!`, `dbg!`. DoD: all pass; the only non-test hit allowed is
      the configuration error print on stderr in `main.rs` (FR-021), and it is reported.

---

## Dependencies & Execution Order

- Phase 1 → Phase 2 → stories. T002 [P] with T001. T003 before T004. T005, T006, T007
  are parallel; T011 needs T005–T007.
- US1 (T008–T011) needs Phase 2. US2 (T012–T013) needs US1. US3 (T014–T015) needs US1.
  US4 (T016–T017) needs Phase 1 and T005; it can run any time after Phase 2. US5
  (T018–T019) needs Phase 1. US6 (T020–T023) needs US1 (T011) and US2 (T013) for the
  rejection log lines; T022–T023 also need US3.
- Polish: T024 after the contract is implemented (any time after T019); T025 after US1;
  T026 last.

### Parallel opportunities

- T001 and T002 in Phase 1; T005, T006, T007 together; T008, T009, T010 together;
  T012 and T014 are different test blocks in the same file, so run sequentially;
  T016, T018, T022, T024, T025 are independent files and can run together.

## Implementation Strategy

1. **MVP**: Phases 1–3 and 7 (US1 and US5): a working masked proxy with health and
   routing.
2. Add US2, then US3 (rejection and failure paths), then US4 (startup), then US6 (logs
   and disconnect).
3. Polish, README, perf, final checks.

## Requirement coverage

| Tasks | Requirements |
|-------|--------------|
| T001, T005 | FR-020, FR-021 (parsing) |
| T003, T004, T013 | FR-008 |
| T005, T017 | FR-021, FR-022 |
| T006, T019 | FR-004 |
| T008 | FR-015 (outbound), FR-024, SC-001 |
| T009 | FR-016, FR-025, SC-002 |
| T010 | SC-004 |
| T011 | FR-001, FR-010, FR-011, FR-015, FR-016, FR-017, FR-019 |
| T012, T013 | FR-005, FR-006, FR-007, FR-009, FR-028 |
| T014, T015 | FR-012, FR-013, FR-014 |
| T016, T017 | FR-021, FR-022, SC-007 |
| T018, T019 | FR-001, FR-002, FR-003 |
| T020, T021 | FR-018, FR-026, SC-003, SC-006 |
| T022, T023 | FR-017 (disconnect), FR-029 |
| T024 | FR-023, SC-008 |
| T025 | SC-009 |
| T026 | constitution XI (hygiene) |
