# Tasks: Streaming restore

**Input**: Design documents from `specs/003-streaming-restore/`
**Prerequisites**: plan.md, spec.md, research.md, data-model.md, contracts/http.md

**Tests**: every task that adds behavior starts with a test task whose DoD is "the tests
compile and fail"; the implementation task then makes them pass.

**Organization**: tasks are grouped by user story so each story is independently testable.

## Phase 1: Foundational

- [x] T001 Write `tests/stream_restore.rs` in the core: `StreamRestorer` split
      property for `content` (two and three chunks, every split position), the tolerant
      forms, and a placeholder not in the mapping; DoD: tests compile and fail.
- [x] T002 Implement `src/stream.rs` (`StreamField`, `StreamKey`, `StreamRestorer` with
      `new`/`feed`/`flush`/`flush_all`), expose `pub mod stream` in `src/lib.rs`; DoD:
      T001 passes.
- [x] T003 Write core tests for `Arguments` mode (same file as T001): JSON-escaped
      inserts with quotes, backslashes and non-ASCII; concatenated output parses as JSON
      equal to 001's non-streaming restore; the 128-byte cap flushing the oldest bytes
      unrestored; `Debug` prints counts only; DoD: tests compile and fail.
- [x] T004 Implement arguments mode, the 128-byte cap and the counts-only `Debug`; DoD:
      T003 passes.

## Phase 2: US1 — the live restored stream (P1)

- [x] T005 [P] Write `server/src/sse.rs` unit tests (in that module): `\n`, `\r\n`, `\r`;
      multi-line `data:` joined with `\n`; blank line ends an event; comments and other
      fields kept; DoD: tests compile and fail.
- [x] T006 Implement the SSE parser; DoD: T005 passes.
- [x] T007 [P] Write `server/tests/proxy_stream_restore.rs`: a restored stream end to end,
      a placeholder split at every position (two and three events) in `content`, tolerant
      forms, `events_reach_caller_before_upstream_finishes` (mock holds event 2 on a
      channel until the caller read event 1; a buffering body deadlocks), and
      `unknown_placeholder_passes_through`; DoD: tests compile and fail.
- [x] T008 Implement the stream path: first-event gate (D4), `Body::from_stream(unfold)`
      with the response/restorer/`Masked`/guard, middleware handover (D3), restored
      `content`; DoD: T007 passes.
- [x] T009 Write `server/tests/proxy_stream_flush.rs`: held text flushed at
      `finish_reason`, at `[DONE]` and at end of stream without `[DONE]`; the synthetic
      event's envelope copies the last seen one and carries only the held text; unchanged
      events are forwarded byte for byte; DoD: tests compile and fail.
- [x] T010 Implement the synthetic flush event and byte-identical forwarding; DoD: T009
      passes.

## Phase 3: US2 — tool calls and multiple choices (P2)

- [x] T011 [P] Write `server/tests/proxy_stream_arguments.rs`: values restored inside
      streamed `tool_calls[].function.arguments` (JSON-escaped, concatenated arguments
      parse), multiple choices with separate hold-back state, interleaved tool calls,
      argument fragments split at every position; DoD: tests compile and fail.
- [x] T012 Wire `StreamKey` for choices, fields and tool-call indexes, and arguments
      mode; DoD: T011 passes.

## Phase 4: US3 — failures, limits, logs (P3)

- [x] T013 [P] Write `server/tests/proxy_stream_failures.rs`: before the first byte —
      non-2xx relay, unreachable, timeout (504), non-SSE 2xx (502
      `upstream_invalid_response`), oversized first event (502 `upstream_body_too_large`);
      after the first byte — timeout and oversized event end the stream with log status
      504 and 502, an IO error ends it with 502; a non-JSON event passes through;
      `disconnect_mid_stream_cancels_upstream` (the mock sees its connection close under a
      5 s timeout, log status 499); exactly one log line; `no_payload_in_logs_stream` and
      `logs_never_contain_stream_payload`; DoD: tests compile and fail.
- [x] T014 Implement the lifecycle: per-event size and per-gap timeout (D8), pre/post
      first-byte classification (D10), end-stream flushing, log finish/499 and
      `res_bytes` (D12); DoD: T013 passes.
- [x] T015 Write `server/tests/proxy_stream_leak.rs` with
      `no_declared_value_in_streamed_outbound_bytes` and
      `logs_never_contain_stream_payload`; DoD: tests compile and fail; T014 passes
      them.

## Phase 5: Polish

- [x] T016 Update README (FR-017/D16): streaming section, on-the-fly restore, the
      non-JSON-event limitation, the status note (Docker 004, audio 005).
- [x] T017 [P] Add `server/tests/proxy_stream_perf.rs` with `#[ignore] perf_stream`:
      mock streams 100 events, p95 per-event added latency under 5 ms in release; DoD:
      `cargo test --release -- --ignored perf_stream` passes and prints the p95.
- [x] T018 Final checks: `cargo fmt --check`; `cargo clippy --all-targets -- -D
      warnings`; `cargo test`; source grep (one non-test hit, `fatal`); `cargo tree -p
      opp` (serde_json, zeroize, getrandom) and `cargo tree -p opp-server --depth 1`
      (D24 + futures-util); README matches contracts.

- [x] T019 Fix S1: on a `finish_reason` event, append a held tail to the field the event
      carries; use a synthetic event only when the field is absent (`finish_event_with_
      partial_placeholder_keeps_order`, arguments case, prefix-completed-later case).
- [x] T020 Outcome log status after the first byte: 502 (upstream closes, oversized
      event) and 504 (hold past a 1 s timeout), no error event added (G1).
- [x] T021 `server/tests/proxy_stream_leak.rs`
      `no_declared_value_in_streamed_outbound_bytes` (G2).
- [x] T022 `proxy_logs::no_payload_in_logs_during_stream` (G3).
- [x] T023 `interleaved_tool_calls_restore` (G4).
- [x] T024 Completed = `[DONE]` or a clean end with every choice seen finished; a clean
      end with an unfinished choice logs 502; held text is flushed on every end
      (`clean_end_after_all_choices_finished_is_200`,
      `clean_end_with_unfinished_choice_is_502`).

## Dependencies

- Foundational (T001–T004) blocks every story.
- US1 (T005–T010) needs the core; US2 (T011–T012) needs US1's plumbing; US3 (T013–T015)
  needs US1.
- Polish after US1–US3; T017 after T008.

## Parallel opportunities

- T001/T003 (core tests) and T005 (SSE tests) are independent.
- T007, T009, T011, T013 write different test files and can run together.

## Requirement coverage

| Tasks | Requirements |
|-------|--------------|
| T001–T004 | FR-003, FR-004, FR-005, FR-006, FR-007, FR-016 |
| T005–T008 | FR-001, FR-002, FR-003, FR-008, FR-009, FR-013 |
| T009–T010 | FR-004, FR-009 |
| T011–T012 | FR-003, FR-006, FR-007 |
| T013–T015 | FR-010, FR-011, FR-012, FR-014, FR-015 |
| T016 | FR-017, FR-018 |
| T017 | SC-007 |
| T018 | constitution XI |
