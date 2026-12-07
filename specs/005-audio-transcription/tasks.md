# Tasks: Audio transcription relay

**Input**: Design documents from `specs/005-audio-transcription/`

## Phase 1: Configuration and errors

- [x] T001 Write config tests: `OPP_TRANSCRIPTION_BASE_URL` absent → `None`; invalid value
      → exit-style error naming the variable; `OPP_MAX_AUDIO_BYTES` (default 26214400,
      positive); `OPP_TRANSCRIPTION_TIMEOUT_SECS` (default 300, positive); URL rules as
      D5. DoD: tests compile and fail.
- [x] T002 Implement the config fields and validation. DoD: T001 passes.
- [x] T003 Add the new error codes/messages (contract + `error.rs`). DoD: unit tests pass.

## Phase 2: The audio endpoint

- [x] T004 Write `server/tests/proxy_audio.rs` (test-first): not configured → 503 and both
      mocks zero; non-multipart → 400 and zero; bytes and `Content-Type` forwarded
      unchanged; `chat_key_never_reaches_transcription` (with/without the X-OPP header);
      `audio_never_reaches_chat_upstream`; limit at/one over; timeout; disconnect. DoD:
      tests compile and fail.
- [x] T004b (moved before implementation) Write `no_audio_or_transcript_in_logs` in the
      same test file: a distinctive audio byte pattern, a distinctive transcript text, a
      distinctive `prompt` value and both credential headers must not appear in the D22
      log capture. DoD: fails (or does not compile) before T005.
- [x] T005 Implement `server/src/audio.rs` and the route with the route-specific limit,
      headers, timeout and reply relay. DoD: T004 passes.
- [x] T006 Add startup `transcription_host`, the external-host warning and the shutdown
      deadline (D7, D8); tests for the warning and the deadline. DoD: tests pass.

## Phase 3: Documentation and close

- [x] T007 README voice section, config table rows, error codes, status and shutdown
      wording (D10).
- [x] T009 Final checks: fmt, clippy, `cargo test --workspace`, source grep, tree check.
- [ ] T010 Merge into `develop` with `--no-ff`, run tests, push develop, delete the local
      branch with `-d`.

## Dependencies

T001–T003 block T004; T005 blocks T006; T007–T008 after T005; T009–T010 last.
