---
description: "Task list for 006-field-vault"
---

# Tasks: Field vault

**Input**: Design documents from `/opt/dsh-andres/projects/Opp/specs/006-field-vault/`

**Prerequisites**: plan.md, spec.md, research.md, data-model.md, contracts/http.md,
contracts/crypto.md, contracts/cli.md, quickstart.md

**Tests**: REQUIRED. Constitution XIV makes leak tests the core of the suite and the
spec makes every acceptance row testable. In every story the test task comes first and
must fail before its implementation task.

**Implementation gate**: only T001 (the owner-approved constitution amendment) is done
in this lifecycle turn. Every other task is unchecked and **MUST NOT** start until the
owner explicitly authorizes implementing 006.

**Organization**: grouped by user story. "D1" etc. refer to Pinned Decisions in
plan.md; "R1" etc. to research.md.

## Format: `[ID] [P?] [Story] Description`

- **[P]**: can run in parallel (different files, no dependency on an unfinished task)
- **[Story]**: US1–US5 from spec.md
- All fixture values in tests are synthetic (`V-00000000`, `user@example.com`, generated
  keys); no real key, token or personal value ever appears in code, tests, fixtures,
  docs or logs.

## Rules for every task

- No `unsafe` in `vault/`; no OpenSSL; no runtime dependency outside plan D12.
- No `unwrap`/`expect`/`panic!`/unchecked indexing on anything derived from caller input;
  errors fail closed.
- Nothing is logged, printed, formatted into an error or exposed through `Debug`/
  `Display` that could carry a value, ciphertext, token, wrapped key, master/data key,
  caller hash, Authorization header or bearer token.
- Nothing is written to disk, cached, or kept in a static/global beyond one request (the
  only long-lived secret is the configured master key).
- No change to `src/`, `server/`, the `x-opp` contract, existing tests or
  `cargo tree -p opp-server`.
- A task is done when its DoD holds and `cargo fmt --check`,
  `cargo clippy --all-targets -- -D warnings` and the relevant `cargo test` target pass.

## Ownership classification (from `.claude/CLAUDE.md`)

Cryptography, key separation, authentication, fixed log/error bodies, request limits,
dependency manifests, Docker/compose, README/SECURITY honest claims, leak tests and
final verification are CLAUDE-owned security-sensitive work and MUST NOT be delegated:
T001, T002, T004–T010, T015–T020, T023, T025–T029, T031, T032. The test harness T003
and mechanical non-security scaffolding are DEEPSEEK-eligible only after owner
authorization and only with the exact plan/data-model constraints; when in doubt, ask
the owner before delegating.

---

## Phase 0: Pre-work (owner-authorized, done)

- [x] T001 Amend `.specify/memory/constitution.md` to version 2.0.0 with the approved
      section 2 changes and a Sync Impact Report (A1). DoD: version line 2.0.0, MAJOR
      rationale, Principles V/VI/X/XI/XII/XIII/XIV/XVI and Non-Goals/Workflow changes
      present, no source or application file changed. **Done in this turn.**

---

## Phase 1: Setup (shared infrastructure)

- [x] T002 Add `vault` to `members` and `default-members` in root `Cargo.toml`; create
      `vault/Cargo.toml` for package `opp-vault` (lib target plus `[[bin]] name =
      "opp-vault"`, `vault/src/main.rs`), with dependencies exactly the D12 set and
      `[lints.rust] unsafe_code = "forbid"`; create stub module files in `vault/src/`
      (`lib.rs`, `main.rs`, `config.rs`, `keys.rs`, `crypto.rs`, `auth.rs`,
      `request.rs`, `error.rs`, `logging.rs`, `app.rs`, `keygen.rs`) per plan D1/D12.
      DoD: `cargo build -p opp-vault --bin opp-vault` succeeds with a stub;
      `cargo tree -p opp-server` is unchanged; `cargo test --workspace` keeps all
      existing tests green; no source under `src/` or `server/` changed.
- [x] T003 Create `vault/tests/common/mod.rs` with generated-key helpers (using
      `getrandom`; never hard-coded keys), in-process vault server/client helpers
      (`reqwest` dev-dependency), a test `MasterKeySource` access-counting spy, and an
      injectable log-capture sink/subscriber like the proxy test harness (D4, D20). DoD:
      the harness compiles when included by a test file; it contains only synthetic
      placeholder values; no existing test file changes.

---

## Phase 2: Foundational (blocking prerequisites)

- [x] T004 [P] Implement `vault/src/error.rs`: the fixed codes/statuses/messages and
      one error-body builder per contracts/http.md, with `item` only for batch
      `cannot_open` (D13, D15). Implements `ErrorBody.error`, `ErrorObject.code`,
      `ErrorObject.message`, `ErrorObject.item` from data-model.md. DoD: unit tests for
      every code/status/message, error shape, byte-identical `cannot_open` bodies apart
      from `item`, rewrap bodies with no `item`, and no echoed input.
- [x] T005 [P] Implement `vault/src/logging.rs`: the hand-made JSON sink, single-target
      filtering (library events dropped), `RequestLog` with the D16 allowlist/presence
      rules, fixed startup and non-loopback warning lines, a no-output panic hook, and a
      capturing-sink hook for tests. Implements `RequestLog.id`, `RequestLog.endpoint`,
      `RequestLog.caller`, `RequestLog.tenant`, `RequestLog.fields`,
      `RequestLog.items`, `RequestLog.req_bytes`, `RequestLog.res_bytes`,
      `RequestLog.ms`, `RequestLog.status`, `RequestLog.error`, `RequestLog.kid` from
      data-model.md and the fixed startup/warning lines in contracts/http.md. DoD: unit
      tests for schema keys/presence, target filtering, level filtering, and panic
      payload suppression; library-target events never reach the sink.
- [x] T006 [P] Implement `vault/src/config.rs` and `vault/src/keys.rs`: read only the
      eight `OPP_VAULT_*` variables, validate all D3 rules with the fixed
      messages/reasons in contracts/http.md, and implement the D4 `MasterKeySource`
      trait plus the environment source (no cloud source). Implements `Config.bind`,
      `Config.master_keys`, `Config.active_kid`, `Config.callers`, `Config.max_items`,
      `Config.max_value_bytes`, `Config.max_body_bytes`, `Config.log_level`,
      `MasterKey.kid`, `MasterKey.key`, `Caller.name`, `Caller.token_hash` and
      `MasterKeySource` from data-model.md. DoD: unit tests for defaults, each invalid
      configuration, duplicate kid/name/hash, missing/empty required variables, active
      kid not loaded, non-UTF-8, and a test that every error message contains no
      marker/secret value; `MasterKey`/`Caller` have no secret-revealing `Debug`.
- [x] T007 [P] Implement `vault/src/crypto.rs`: the D5/D6/D7/D8 primitives — length-prefix
      parts, strict base64url formats, XChaCha20-Poly1305 wrap/seal/open with fresh
      nonces, HKDF-SHA256 token key, HMAC-SHA256 token, the exact `normalize` modes, and
      all failure mapping to `cannot_open`/`internal`. Implements `WrappedKey.text`,
      `WrappedKey.kid`, `WrappedKey.payload`, `WrappedKey.aad`, `Ciphertext.text`,
      `Ciphertext.payload`, `Ciphertext.aad`, `Token.text`, `Token.mac`, and the
      `DataKey`/`Normalize` entities from data-model.md; normative byte rules are in
      contracts/crypto.md. DoD: unit tests with generated keys for round trip (ASCII,
      accented text, emoji, empty, 64 KB), random sealing, AAD namespace/tenant/field
      separation, every tamper/truncate/bad-format/unknown-version case, deterministic
      and separated tokens, the full normalise table (including `V-12.345.678` and
      `v12345678` under `alnum_upper`), and zeroizing wrappers compile without `Clone`/
      `Debug` secret exposure.
- [x] T008 [P] Implement `vault/src/auth.rs`: strict `Authorization: Bearer` parsing,
      SHA-256 token digest, constant-time comparison against every caller with `subtle`,
      and caller->namespace selection (D9). Implements `AuthHeader.scheme`,
      `AuthHeader.token`, `Caller.name`, `Caller.token_hash` from data-model.md. DoD:
      unit tests for valid/missing/wrong-scheme/malformed/unknown credentials, all
      callers visited (no early match position), and no token/hash in any error/debug.
- [x] T009 Implement `vault/src/request.rs`: strict JSON parsing and complete structural
      validation for all five endpoints using the limits/config and crypto enums; move
      values/fields into zeroizing request structures where applicable; validate every
      field and item before crypto (D10, D13). Implements `Tenant.tenant`, `Field.field`,
      `Value.value`, `KeysRequest.tenant`, `KeysResponse.wrapped_key`,
      `RewrapRequest.tenant`, `RewrapRequest.wrapped_key`, `RewrapResponse.wrapped_key`,
      `RewrapResponse.kid`, `SealRequest.tenant`, `SealRequest.wrapped_key`,
      `SealRequest.items`, `SealItem.field`, `SealItem.value`, `SealItem.token`,
      `SealItem.normalize`, `SealResponse.items`, `SealResult.ciphertext`,
      `SealResult.token`, `OpenRequest.tenant`, `OpenRequest.wrapped_key`,
      `OpenRequest.items`, `OpenItem.field`, `OpenItem.ciphertext`, `OpenResponse.items`,
      `OpenResult.value`, `TokenRequest.tenant`, `TokenRequest.wrapped_key`,
      `TokenRequest.items`, `TokenItem.field`, `TokenItem.value`,
      `TokenItem.normalize`, `TokenResponse.items`, `TokenResult.token` from
      data-model.md. DoD: unit tests for malformed JSON/UTF-8, unknown keys at every
      level, wrong types, missing fields, tenant/field bounds, value byte boundaries
      (including empty and exactly max), token/default, normalize/default/unknown,
      item-count bounds, and that validation returns 400 before any key/crypto call.
- [x] T010 Implement `vault/src/app.rs` and `vault/src/lib.rs`: application state
      (config + key source), router with `/healthz` exact body, 404/405 fallbacks,
      authentication middleware on vault routes (health excluded), body-limit reader
      returning fixed 413 before parsing, catch-unwind boundary returning fixed 500
      `internal`, one D16 request log line per request, and an in-process
      `start`/`build_router`/`RunningServer` test surface; leave `vault/src/main.rs` as a
      thin stub for keygen/server dispatch to be completed in T020/T026. DoD: unit tests
      for exact health body, 404/405 shape and no-crypto, auth-before-body/order with the
      key-source spy, body over limit returning fixed 413 before parse, caught panic
      returning fixed 500 with no payload, and one request log line per request; no
      vault endpoint handlers are implemented yet.

**Checkpoint**: foundation ready (config/key source, crypto, auth, validation, errors,
logging, app middleware); user story endpoints remain to be added.

---

## Phase 3: User Story 1 - Seal and open values per tenant (Priority: P1) MVP

**Goal**: a caller can generate a wrapped tenant key, seal values (optionally with a
token) and open them byte-exactly.

**Independent Test**: generate a tenant key, seal ASCII/accented/emoji/empty/64 KB
values, open them with the same tenant/wrapped key/field, and compare exact bytes;
seal a value twice and see different ciphertexts; preserve item order; check
`token: true` returns both fields.

### Tests for User Story 1 ⚠️ write first, must fail

- [x] T011 [US1] Write `vault/tests/roundtrip.rs` using the T003 harness: A3 cases
      (`roundtrip_ascii_accented_emoji_empty_and_64k`), `sealing_twice_differs`,
      `items_preserve_order`, and `seal_token_true_returns_both`. Use generated keys and
      placeholders only; send a valid bearer credential. DoD: tests compile and fail
      because the endpoints are not implemented.

### Implementation for User Story 1

- [x] T012 [US1] Implement the `POST /v1/vault/keys`, `POST /v1/vault/seal` and
      `POST /v1/vault/open` handlers and request-scoped orchestration in
      `vault/src/app.rs` (unwrap once per batch into zeroizing storage, generate fresh
      data key/wrap for keys, order-preserving results, optional seal token, no partial
      results, zeroize on request end) per D2/D5–D10 and contracts/http.md. DoD: T011
      tests pass; health/auth/404/405/foundation tests remain green; `cargo tree -p
      opp-server` unchanged.

**Checkpoint**: US1 works end to end (MVP).

---

## Phase 4: User Story 2 - Deterministic exact-match search tokens (Priority: P1)

**Goal**: the caller gets deterministic, namespace/tenant/field-separated tokens with
every normalisation mode.

**Independent Test**: run the table-driven normalise tests, token determinism and
four-way separation tests; compare tokens for `V-12.345.678` and `v12345678` under
`alnum_upper`.

### Tests for User Story 2 ⚠️ write first, must fail

- [x] T013 [US2] Write `vault/tests/tokens.rs`: deterministic token for repeated input;
      different tokens when namespace, tenant, field or normalised value changes;
      table-driven tests for `none`, `trim`, `lower`, `digits`, `alnum_upper` including
      `V-12.345.678` and `v12345678` matching under `alnum_upper`; verify seal/open never
      normalise the stored value. DoD: tests compile and fail because the token endpoint
      is not implemented.

### Implementation for User Story 2

- [x] T014 [US2] Implement the `POST /v1/vault/token` handler and route wiring in
      `vault/src/app.rs` using the T007 HKDF/HMAC derivation and normalization, one data
      key unwrap per batch, order-preserving results, zeroized token keys (D7, D10, D14,
      contracts/http.md). DoD: T013 tests pass; US1 tests stay green.

**Checkpoint**: US1 and US2 work independently.

---

## Phase 5: User Story 3 - Separation and indistinguishable failures (Priority: P1)

**Goal**: wrong context, tampering and truncation fail as one fixed `cannot_open`
response and bad batches return no partial results.

**Independent Test**: run every wrong-context/tamper/truncation case, compare error
bodies byte-for-byte apart from `item`, and send a batch with one bad item for each batch
endpoint.

### Tests for User Story 3 ⚠️ write first, must fail

- [x] T015 [US3] Write `vault/tests/separation.rs`: wrong tenant, wrong field, another
      caller's valid credential (namespace), another tenant's wrapped key, one flipped
      bit, truncated ciphertext, unknown kid and bad format all return 422 `cannot_open`;
      `cannot_open` bodies are byte-identical apart from `item` (for batch endpoints) and
      identical with no `item` where applicable; a batch with one bad item returns the
      error and zero item results for seal/open/token (A4, A5, A9). DoD: tests compile
      and fail where coverage is missing.

### Implementation for User Story 3

- [x] T016 [US3] Close separation and fail-closed gaps in `vault/src/app.rs`,
      `vault/src/crypto.rs` and `vault/src/error.rs` (AAD bindings for namespace/tenant/
      field, strict format/version/length checks, unwrap failure -> item 1 for batches,
      per-item failure -> 1-based item, discard all results, single error builder) per
      D6/D8/D10/D15. DoD: T015 tests pass (including byte-identical bodies and no partial
      results).

**Checkpoint**: US1–US3 security properties hold.

---

## Phase 6: User Story 4 - Tenant keys, rotation and authenticated callers (Priority: P2)

**Goal**: rotation/rewrap works with multiple master keys, keygen prints usable fresh
values, and authentication enforces caller namespaces.

**Independent Test**: run the rotation sequence (old kid still loaded -> rewrap ->
old kid removed), keygen output format, missing/wrong/unknown credential checks with the
key-source spy, and namespace binding tests.

### Tests for User Story 4 ⚠️ write first, must fail

- [x] T017 [P] [US4] Write `vault/tests/keys.rs`: A7 tests
      (`old_kid_still_opens_while_loaded`, `rewrap_preserves_data_key`,
      `removing_old_kid_breaks_only_unrewrapped`), plus keygen output tests (four exact
      stdout lines, fresh values on each run, no config required, no stderr on success,
      no secret in error cases) and rewrap error body with no `item`. DoD: tests compile
      and fail because rewrap/keygen are not implemented.
- [x] T018 [P] [US4] Write `vault/tests/auth.rs`: missing header, wrong scheme, malformed
      header and unknown token all return 401 `unauthorized`; the D4 test key-source spy
      records zero key accesses for those requests; `/healthz` needs no credential; a
      valid caller's configured name is its namespace (caller B's valid credential cannot
      open caller A's value/wrapped key); a body `namespace` key is 400 invalid_request.
      DoD: tests compile and fail where auth wiring/namespace behavior is missing.

### Implementation for User Story 4

- [x] T019 [P] [US4] Implement the `POST /v1/vault/keys/rewrap` handler and wire its
      route in `vault/src/app.rs`: unwrap with any loaded master key, rewrap the same
      data key under the active kid, return `wrapped_key` and active `kid`, no `item` in
      errors (D2, D3, D15). Implements `RewrapRequest.tenant`,
      `RewrapRequest.wrapped_key`, `RewrapResponse.wrapped_key`, `RewrapResponse.kid`
      from data-model.md. DoD: T017 rotation/rewrap tests pass.
- [x] T020 [P] [US4] Implement `vault/src/keygen.rs` and `opp-vault keygen` dispatch in
      `vault/src/main.rs`: exact four-line stdout format, random kid/caller/token/key,
      SHA-256 hash of the token, no configuration read, no stderr on success, fixed
      errors with no secrets; leave server mode for T026. Implements
      `KeygenOutput.master_key_pair`, `KeygenOutput.active_kid`,
      `KeygenOutput.caller_pair`, `KeygenOutput.bearer_token` from data-model.md and
      contracts/cli.md. DoD: T017 keygen tests pass; `opp-vault keygen` writes only the
      four stdout lines.

**Checkpoint**: US1–US4 work; auth and rotation properties hold.

---

## Phase 7: User Story 5 - Safe operation, limits, logging, deployment and docs (Priority: P3)

**Goal**: limits and startup validation are exact, logs/errors/panics leak nothing,
performance meets A12, the image/compose posture meets A14, and docs meet A15.

**Independent Test**: run limits/startup/log-leak/perf tests; verify image/compose
posture; read README vault section and SECURITY.md.

### Tests for User Story 5 ⚠️ write first, must fail

- [x] T021 [P] [US5] Write `vault/tests/limits.rs`: item-count bounds (0/over),
      value-size bounds (empty/exact/one over), body-size 413 before parsing, malformed
      JSON/UTF-8, wrong types, missing fields, unknown keys, bad tenant/field, unknown
      normalize, bad token boolean, unknown path 404, wrong method 405, and
      authentication before validation/body handling (A11). DoD: tests compile and fail
      where limits/validation gaps exist.
- [x] T022 [P] [US5] Write `vault/tests/startup.rs`: spawn the built `opp-vault` binary
      for each bad config in section 5 (missing required variables, key not 32 bytes,
      duplicate kids, active kid not loaded, no caller, bad caller name/hash, bad
      numeric/log/bind, non-UTF-8 if testable), assert non-zero exit with a fixed message
      containing no marker/secret; non-loopback bind warns only and starts; missing
      required variables are fixed errors. DoD: tests compile and fail until T026 wires
      server mode/startup validation.
- [x] T023 [P] [US5] Write `vault/tests/logs_leak.rs`: install the capturing sink at
      `info`, exercise keys/seal/open/token/rewrap success, all error classes, auth
      failures and a caught panic (test-only panicking route), assert every log line uses
      only the D16 allowlist and no value, ciphertext, token, wrapped key, master/data
      key, caller hash, bearer token or Authorization header appears; error bodies
      contain no forbidden material; panic response is fixed 500 with no payload (A10).
      DoD: tests compile and fail where leak protections/gaps exist.
- [x] T024 [P] [US5] Write `vault/tests/perf.rs` with `#[ignore]`
      `perf_seal_open_2000`: 2,000 short values in one request, one wrapped key,
      50 in-process seal samples and 50 in-process open samples, assert p95 < 150 ms for
      each and print both numbers with `--nocapture` (A12, D20, R16). DoD: test compiles;
      run with `cargo test --release -p opp-vault --test perf -- --ignored --nocapture`
      after implementation.

### Implementation for User Story 5

- [x] T025 [US5] Close limits and validation gaps from T021 in `vault/src/app.rs`,
      `vault/src/request.rs` and `vault/src/error.rs` (body limit before parse, exact
      boundary codes, auth/validation/crypto order) per D9/D10/D13. DoD: T021 tests pass.
- [x] T026 [US5] Complete server mode in `vault/src/main.rs`: validate config, fixed
      startup error exit 2 (no secret), logging init, bind failure exit 1, log startup
      line, non-loopback warning only, serve the app with all routes and request logging
      per D3/D16/contracts/http.md. DoD: T022 tests pass; keygen dispatch stays green.
- [x] T027 [US5] Complete the logging/panic boundary and leak protections from T023
      (allowlist-only fields, library-event filtering, no payload in panic/500, no
      secret in errors/logs at every level) per D15/D16/contracts/http.md. DoD: T023
      tests pass; all other tests remain green.
- [x] T028 [US5] Run the release perf test T024, record the p95 seal/open numbers, and
      optimize only if needed without changing the contract/formats (A12); report the
      numbers. DoD: T024 passes and prints both numbers under 150 ms on the CI machine.
- [x] T029 [US5] Update `Dockerfile` per D18 (copy `vault/`, build both `opp-server` and
      `opp-vault`, copy both binaries into the distroless non-root runtime, preserve the
      default proxy entrypoint) and add root `docker-compose.yml` with the vault service
      on an `internal: true` network, `read_only: true`, `cap_drop: [ALL]`,
      `no-new-privileges`, `OPP_VAULT_BIND=0.0.0.0:8090`, host-interpolated required
      secrets, and no `ports:`. DoD: `docker build` succeeds, both binaries are in the
      image, `docker image inspect` shows non-root/default entrypoint, hardened run works,
      `docker compose config` shows internal network and no published port (A14).
- [x] T030 [US5] Update `README.md` with the vault section (item 10): what it is, keygen
      quickstart, curl examples for all five endpoints, full vault config table, key
      rotation steps, private-network warning, and the section 8 honest claims in plain
      language; update README top warning/status without weakening the proxy warning; add
      the vault to `SECURITY.md` (vulnerability scope + accepted equality leak/key-loss
      behavior). DoD: all A15 content present, no "data never leaves" or equivalent
      claim, docs use only placeholders/generated values (A15).

**Checkpoint**: US1–US5 complete and independently verifiable.

---

## Phase 8: Polish and cross-cutting concerns

- [x] T031 Audit `vault/src/` for statelessness and zeroization (D11, Principle VI):
      no statics/cache/disk/tenant storage, no unwrapped data-key cache, master/data/
      token keys and plaintext copies in zeroizing buffers, no secret-revealing `Debug`/
      `Display`; document honestly that framework HTTP/JSON buffers are freed rather than
      wiped. Add unit tests for zeroizing/drop behavior where observable. DoD: audit
      notes recorded and targeted tests pass.
- [x] T032 Final verification: run `cargo fmt --check`, `cargo clippy --all-targets -- -D
      warnings`, `cargo test --workspace`, the ignored release perf test,
      `cargo tree -p opp-server` (unchanged), source grep across `vault/src/` for
      `unsafe`, `unwrap(`, `expect(`, `panic!`, `println!`, `eprintln!`, `dbg!` (report
      any allowed fixed stderr startup/keygen error path), verify no real key/token/
      personal value in fixtures/docs/logs, and run the quickstart validation. DoD: all
      checks pass and the acceptance report starts with the required
      `006: N of M acceptance rows done` line and raw evidence.

---

## Dependencies & Execution Order

- **Phase 0**: T001 done.
- **Phase 1**: T002 blocks T003; T003 blocks all integration tests.
- **Phase 2**: T004, T005, T006, T007, T008 can be written in parallel after T002 (T008
  uses T006's `Caller` type; do T006 before T008 or coordinate). T009 needs T004, T006,
  T007; T010 needs T004–T009; all are prerequisites for user stories.
- **US1 (T011–T012)** needs Phase 2. **US2 (T013–T014)** needs Phase 2 and T012 for the
  shared unwrap/batch helpers. **US3 (T015–T016)** needs T012/T014. **US4 (T017–T020)**
  needs Phase 2 and T012 for wrapped keys; T019/T020 are independent files and may run
  in parallel after T017. **US5 (T021–T030)** needs T012–T020; T021–T024 tests may be
  written in parallel once the endpoints exist; T025–T027 implement gaps; T028–T030
  depend on the implementation; T029/T030 are independent files and may run in parallel.
- **Polish**: T031 after T012–T028; T032 last.

### Parallel opportunities

- Phase 2: T004/T005/T006/T007 in parallel; T008 after T006; T009 after T004/T006/T007;
  T010 after all.
- US1 test + harness; US2 test and US3 tests are independent files; US4 test files
  T017/T018 and implementations T019/T020 are independent; US5 test files T021–T024 are
  independent; Docker/compose T029 and docs T030 are independent.

### Within each story

Tests are written and fail before implementation; request validation precedes crypto;
handlers/crypto are completed before integration checks; no story is marked complete
until its tests, fmt, clippy and relevant suite pass.

## Implementation Strategy

1. **MVP**: Phase 1 + Phase 2 + US1 (T011–T012): keys, seal, open round trip with
   generated keys and exact byte recovery.
2. Add US2 tokens, then US3 separation/fail-closed guarantees, then US4 rotation/keygen/
   auth validation, then US5 limits/startup/log leak/perf/Docker/docs.
3. Polish zeroization/statelessness audit and full verification.
4. Stop and ask the owner before any task outside D12, any dependency change, any
   `src/`/`server/` change, or any scope expansion.

## Requirement coverage

| Acceptance row | Tasks |
|---|---|
| A1 constitution | T001 (done) |
| A2 own binary / server deps / existing tests | T002, T010, T012, T032 |
| A3 round trip | T007, T011, T012 |
| A4 separation / tamper / truncation | T007, T015, T016 |
| A5 indistinguishable `cannot_open` bodies | T004, T007, T015, T016 |
| A6 tokens / normalization | T007, T013, T014 |
| A7 rotation / rewrap | T006, T017, T019 |
| A8 authentication / no crypto | T008, T010, T018 |
| A9 fail-closed batch | T009, T015, T016 |
| A10 leak test | T005, T023, T027, T031 |
| A11 limits | T009, T010, T021, T025 |
| A12 performance | T024, T028 |
| A13 startup validation | T006, T020, T022, T026 |
| A14 Docker / compose | T029 |
| A15 README / SECURITY | T030 |

### Functional requirement coverage

| Requirement | Tasks |
|---|---|
| FR-001 | T002, T010, T012, T032 |
| FR-002 | T010, T012, T014, T019 |
| FR-003 | T006, T007, T012 |
| FR-004 | T007, T011, T012 |
| FR-005 | T007, T011, T012, T016 |
| FR-006 | T007, T013, T014 |
| FR-007 | T007, T009, T013, T014 |
| FR-008 | T007, T015, T016 |
| FR-009 | T007, T008, T015, T016, T018 |
| FR-010 | T008, T010, T018 |
| FR-011 | T009, T010, T015, T016 |
| FR-012 | T004, T009, T010, T021, T025 |
| FR-013 | T004, T015, T016 |
| FR-014 | T006, T022, T026 |
| FR-015 | T006, T017, T019, T022, T026 |
| FR-016 | T007, T012, T031 |
| FR-017 | T005, T010, T023, T027 |
| FR-018 | T002, T032 |
| FR-019 | T017, T020 |
| FR-020 | T029 |
| FR-021 | T030 |
| FR-022 | T011, T013, T015, T017, T018, T021–T024, T028, T032 |
| FR-023 | T023, T027 |
| FR-024 | T003, T032 |
| FR-025 | T010, T021 |

### Success criterion coverage

| Criterion | Tasks |
|---|---|
| SC-001 | T002, T032 |
| SC-002 | T011, T012 |
| SC-003 | T015, T016 |
| SC-004 | T013, T014 |
| SC-005 | T017, T019 |
| SC-006 | T008, T010, T018 |
| SC-007 | T015, T016 |
| SC-008 | T023, T027 |
| SC-009 | T021, T025 |
| SC-010 | T024, T028 |
| SC-011 | T022, T026 |
| SC-012 | T029 |
| SC-013 | T030 |
| SC-014 | T001 (done) |
