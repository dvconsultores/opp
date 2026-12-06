---

description: "Task list for 001-masking-core"
---

# Tasks: Masking Core

**Input**: Design documents from `/specs/001-masking-core/`

**Prerequisites**: plan.md, spec.md, research.md, data-model.md, contracts/x-opp.md,
contracts/core-api.md, quickstart.md

**Tests**: REQUIRED. Constitution Principle XIV makes leak tests the core of the suite.
In every story the test task comes first and must fail before the implementation task.

**Organization**: grouped by user story. "D5" etc. refer to Pinned Decisions in plan.md.

## Format: `[ID] [P?] [Story] Description`

- **[P]**: can run in parallel (different files, no dependency on an unfinished task)
- **[Story]**: US1–US5 from spec.md
- All fixture values in tests are synthetic.

## Rules for every task

- No `unsafe`, no `unwrap`/`expect`/`panic!`/unchecked indexing on anything derived from
  input, no `println!`/`eprintln!`/`dbg!`/logging in `src/`.
- No dependency other than those in plan.md Technical Context.
- A task is done when its DoD holds and `cargo fmt --check`,
  `cargo clippy --all-targets -- -D warnings` and `cargo test` pass.

---

## Phase 1: Setup (Shared Infrastructure)

- [x] T001 Create `Cargo.toml` and `rust-toolchain.toml` per plan D1 and Technical Context, add `target/` to `.gitignore`, and create `src/lib.rs` declaring modules `error`, `map`, `mapping`, `placeholder`, `text`, `mask`, `restore` (empty files). DoD: `cargo build` succeeds.
- [x] T002 [P] Create `tests/common/mod.rs` with synthetic fixtures (a multi-turn request builder with system/user/assistant/tool messages and one assistant tool call; the example request from contracts/x-opp.md) and a helper `contains_ci(body: &Value, needle: &str) -> bool` that serializes the body and searches case-insensitively. DoD: compiles when included by a test file.

---

## Phase 2: Foundational (Blocking Prerequisites)

**⚠️ No user story work can begin until this phase is complete**

- [x] T003 [P] Implement `Reason`, `Position`, `OppError` in `src/error.rs` exactly as in contracts/core-api.md, with codes, statuses and fixed messages from data-model.md "Reason codes" and `Display` per plan D12. DoD: unit tests check every code/status/message and each `Position` display form.
- [x] T004 [P] Implement the embedded-JSON helper in `src/text.rs` per plan D7(a): given a string and a closure over `&mut Value`, parse when it looks like a JSON object/array, apply the closure, re-serialize only if the closure reports a change; depth limit 4. DoD: unit tests for unchanged-string-is-byte-identical, changed-string-is-valid-JSON, non-JSON passthrough, depth limit.
- [x] T005 [P] Implement placeholder formatting and the tolerant scanner in `src/placeholder.rs` per plan D13: a function that, given a text and a set of type labels, yields matches (byte range, type label, number, bracketed or not). DoD: unit tests cover every row of the "Response" table in contracts/x-opp.md plus lone-bracket and longest-type-first cases.
- [x] T006 Implement `Entry` and `Mapping` in `src/mapping.rs` per plan D4 and data-model.md (`Entry.type_label`, `Entry.number`, `Entry.value`, `Entry.folded`), with `len`, `is_empty`, lookup by (type, number), manual `Debug`, and zeroize on drop. DoD: unit test that an explicit `zeroize()` empties every value; `format!("{:?}")` of a mapping contains no fixture value.
- [x] T007 Implement the D5 matcher in `src/mapping.rs`: `replace_all(&str) -> Option<String>` (None when nothing matched) and `contains_any(&str) -> bool`, case-insensitive, leftmost-longest, indexed by first folded character. DoD: unit tests for case differences, containment ("Ana Ruiz" / "Ana Ruiz Consulting"), partial overlap, non-ASCII values, a character whose lowercase form is longer than itself, and no match.
- [x] T008 Implement random numbering in `src/placeholder.rs` per plan D11: uniform draw in `1..=upper` from `getrandom` with rejection sampling, avoiding used and reserved numbers, redraw cap, error mapped to `Reason::MaskingFailed`. DoD: unit tests that results stay in range, never repeat within a type, never hit a reserved number, and that `upper` grows per the D11 formula.
- [x] T009 Implement parsing of `x-opp` and of entities in `src/map.rs` per plan D3 and data-model.md (`XOpp.entities`, `XOpp.data`, `Entity.type`, `Entity.value`), following data-model.md "Validation order" steps 1–2; blocks are accepted only as an empty object until T019. DoD: unit tests for each Entity rule and position.
- [x] T010 Declare `Settings`, `Counts`, `Masked` (manual `Debug`) and the two public function signatures in `src/lib.rs` per contracts/core-api.md, re-exporting `Mapping`, `Reason`, `Position`, `OppError`; bodies may return `MaskingFailed` / `0` until wired. DoD: the public surface matches contracts/core-api.md and nothing else is `pub` at the crate root.

**Checkpoint**: foundation ready.

---

## Phase 3: User Story 1 - Declared values are replaced everywhere (Priority: P1) 🎯 MVP

**Goal**: every declared entity value is replaced in every string of the request.

**Independent Test**: mask a multi-turn request; no declared value is found anywhere in the masked body.

### Tests for User Story 1 ⚠️ write first, must fail

- [x] T011 [US1] Write leak tests in `tests/leak.rs` for spec US1 scenarios 1–6 and the spec edge cases on containment, partial overlap, repetition, letter case, short value inside words, and a value that appears in tool-call arguments both plainly and as a `\u` escape. Each test asserts with `contains_ci` that no declared value is in the masked body, that one value maps to one placeholder throughout, and that tool-call arguments still parse as JSON. Include: no `x-opp` → body unchanged; `x-opp` never present in output; a declared value inside a property name → `MaskingFailed`; a declared value equal to its own type label (`EMPLOYEE` declared as type `EMPLOYEE`) and a one-digit declared value both return `Ok` (plan D10, skipped placeholder texts; for these two cases assert only `Ok` and that the original text positions now hold placeholders, since the placeholder itself contains the characters). DoD: tests compile and fail.

### Implementation for User Story 1

- [x] T012 [US1] In `src/mask.rs`, build the entity set from declared entities per plan D9, run the reservation scan per plan D11 over all body strings, and assign numbers into a `Mapping`. DoD: unit test that a body containing `[EMPLOYEE_7]` text reserves 7 for `EMPLOYEE`.
- [x] T013 [US1] In `src/mask.rs`, implement the walk (plan D6) and `mask_string` without markers (plan D7 a and the plain branch of b), using `src/text.rs` and `Mapping::replace_all`. DoD: T011 tests on messages and tool-call arguments pass.
- [x] T014 [US1] In `src/mask.rs`, implement the final leak check per plan D10 and `Counts` per plan D15; wire `mask_request` in `src/lib.rs` including the no-`x-opp` cases of plan D16. DoD: all T011 tests pass.

**Checkpoint**: US1 works alone.

---

## Phase 4: User Story 2 - Real values come back in the response (Priority: P1)

**Goal**: placeholders of the request are restored in a complete response.

**Independent Test**: mask, build a response that uses the generated placeholders in all tolerated forms, restore, compare with the expected text.

### Tests for User Story 2 ⚠️ write first, must fail

- [x] T015 [US2] Write `tests/restore.rs` for spec US2 scenarios 1–5: exact form; each tolerated form from contracts/x-opp.md "Response"; forms that must not match; placeholder not in the mapping left untouched; restore into tool-call arguments when the value contains `"`, `\` and a line break (arguments still parse, value equal after parsing); several choices; response without placeholders unchanged; returned count correct. Read the generated placeholder from the masked body, never hard-code a number. DoD: tests compile and fail.

### Implementation for User Story 2

- [x] T016 [US2] Implement restore in `src/restore.rs` per plan D14 using the T005 scanner and `src/text.rs`, and wire `restore_response` in `src/lib.rs`. DoD: T015 tests pass.

**Checkpoint**: US1 + US2 form the usable minimum.

---

## Phase 5: User Story 3 - Field-by-field control over structured data (Priority: P2)

**Goal**: named data blocks with mask/keep/drop per field, rendered at markers.

**Independent Test**: one block with each action plus an undeclared field, in default and strict mode.

### Tests for User Story 3 ⚠️ write first, must fail

- [x] T017 [US3] Write `tests/blocks.rs` for spec US3 scenarios 1–6 and the block edge cases in spec.md: mask/keep/drop outcome per field; field order preserved; undeclared field masked as `VALUE` (default) and `UndeclaredField` (strict); same value in block and message → same placeholder; value typed differently in a later field reuses the first placeholder; number and boolean in a masked field; null and empty string unchanged; kept string containing a declared value; marker used twice; block never referenced is not sent; unknown block → `UnknownBlock` with `Position::Message`; a test named `example_from_contract` that masks the request of contracts/x-opp.md, prints the masked body, and checks its shape. DoD: tests compile and fail.
- [x] T018 [P] [US3] Add block leak tests to `tests/leak.rs`: after masking a 20-row block, no masked cell value and no dropped cell value is in the body; a declared value hidden in a block field name → `MaskingFailed`. DoD: tests compile and fail.

### Implementation for User Story 3

- [x] T019 [US3] Extend `src/map.rs` to parse blocks per data-model.md (block name rule, `Block.fields`, `Block.rows`, `FieldRule.action`, `FieldRule.type`, Row rules), validation order step 3, with strict mode from `Settings.strict_fields`. DoD: unit tests for each Block/FieldRule/Row rule and position.
- [x] T020 [US3] In `src/mask.rs`, add masked block values to the entity set per plan D9, include block string cells in the reservation scan per plan D11, and render blocks per plan D8. DoD: unit test of rendered text for one block.
- [x] T021 [US3] In `src/mask.rs`, add marker handling to `mask_string` per plan D7(b) and the Marker rules of data-model.md, with `Position::Message` when under `messages`. DoD: T017 and T018 tests pass.

**Checkpoint**: US1–US3 work.

---

## Phase 6: User Story 4 - Placeholders cannot be tracked (Priority: P2)

**Goal**: evidence that numbering is random per request and independent of the value.

**Independent Test**: statistical test over repeated masking.

- [x] T022 [US4] Write `tests/placeholders.rs` for spec US4 scenarios 1–4 and SC-004: mask the same request 1,000 times and assert a given value's placeholder repeats in no more than 1% of consecutive pairs, also when it is the only declared value; two values of one type differ; with a request already containing `[EMPLOYEE_7]`, `[employee_8]` and `EMPLOYEE_9`, none of 7, 8, 9 is ever assigned to `EMPLOYEE` over 200 runs and those literal texts survive restore; numbers do not follow declaration order (over 200 runs the first-declared entity does not always have the smallest number). DoD: tests pass; if one fails, fix the cause in `src/placeholder.rs` or `src/mask.rs` without weakening the test.

**Checkpoint**: US4 verified.

---

## Phase 7: User Story 5 - Safe failure and no leftovers (Priority: P3)

**Goal**: every invalid map is rejected with a clean error; nothing sensitive in errors or debug output.

**Independent Test**: one invalid map per reason code; inspect error text.

- [x] T023 [US5] Write `tests/validation.rs`: at least one case per `Reason` (several for `InvalidMap`: `x-opp` not an object, unknown key, entity missing `value`, entity with extra key, `rows` missing, row not an object, `type` on a `keep` rule) asserting reason, status and position; for every case assert that `to_string()` and `format!("{:?}")` of the error contain none of the fixture's values, field names or message text (constitution VII); assert `format!("{:?}")` of `Masked` and of `Mapping` from a successful call contains no fixture value. DoD: tests pass; fix `src/` if any fails.
- [x] T024 [P] [US5] Add a robustness test in `tests/validation.rs`: call `mask_request` and `restore_response` with unusual bodies (non-object root, `messages` not an array, deeply nested arrays, `x-opp` values of every JSON type, empty strings, 5-level embedded JSON strings) and assert no panic and either `Ok` or a listed `Reason`. DoD: test passes.

**Checkpoint**: all stories work.

---

## Phase 8: Polish & Cross-Cutting Concerns

- [x] T025 [P] Add the SC-006 timing test to `tests/leak.rs`, named with `perf` and marked `#[ignore]`: 50 messages, 200 entities, 1,000-row block; mask + restore under 50 ms in release. DoD: `cargo test --release -- --ignored perf` passes.
- [x] T026 [P] Create `README.md` limited to what exists (spec.md Assumptions): what OPP is in three sentences; the internal-network warning in the first screen; a status note that this version is the masking core with no server, streaming or audio yet (002/003/005 update it); the before/after example and the full `x-opp` reference from contracts/x-opp.md (every field, action, matching rule, placeholder form, error code); blocks and how they render at markers; one sentence: audio transcription relay is planned (spec 005, Principle XV); and "What OPP protects and what it does not" per constitution XII. DoD: no sentence claims that data "never leaves" or equivalent; every statement matches contracts/x-opp.md.
- [x] T027 Run the checks in quickstart.md and a source review: `grep -rnE 'unsafe|unwrap\(|expect\(|panic!|println!|eprintln!|dbg!' src/` returns nothing outside `#[cfg(test)]` blocks. DoD: all commands pass; report the output.

---

## Phase 9: Audit fixes

- [x] T028 [F1] Final leak check decodes embedded JSON at any depth (not limited by D7(a)'s masking depth), so a value hidden by escapes beyond the masking depth fails closed. Test `escaped_value_beyond_the_masking_depth_fails_closed`; plan D10 and the spec edge case updated.
- [x] T029 [F2] Masked number/boolean block cells are cell-only: they take part in numbering and restore but not in matching; a masked string cell or declared entity with the same text is matched everywhere. Tests `a_masked_number_does_not_touch_other_text`, `a_masked_boolean_next_to_a_kept_boolean_is_ok`, `masked_numbers_are_still_restored`; FR-013, plan D8/D9, data-model, contracts/x-opp.md and the README updated.
- [x] T030 [F3] Intermediate value copies wrapped in `zeroize::Zeroizing` (entity values, cell strings, declarations, folded index keys, block texts, masked-text results); the walk wipes a replaced body string first. Unit test that the wrappers are in place; README wording about wiping is honest about parser buffers.
- [x] T031 [F4/F5] README marker sentence matches the contract; plan non-goals row names the constitution non-goals and says 005 only relays audio.
- [x] T032 [F7] Only the request root's `messages` key is treated as the message list. Test `a_messages_key_inside_tool_arguments_does_not_change_the_position` expects `Message(3)`.
- [x] T033 [F8] README "It does not protect" gains the escaped-text limit (JSON escapes inside text that is not valid JSON).

---

## Dependencies & Execution Order

- Phase 1 → Phase 2 → stories. T003, T004, T005 are parallel; T006 → T007; T005 → T008; T003 → T009; T010 after T003 and T006.
- US1 (T011–T014) needs Phase 2. US2 (T015–T016) needs US1, because its tests obtain placeholders by masking. US3 (T017–T021) needs US1. US4 (T022) needs US1 and US2. US5 (T023–T024) needs US3 for the block reason codes.
- Polish: T025 needs US3 and US2; T026 needs nothing but the contracts; T027 is last.

### Parallel opportunities

- T002 with T001. T003, T004, T005 together. T017 and T018 together. T024, T025, T026 together.

## Implementation Strategy

1. **MVP**: Phases 1–4 (US1 + US2). Stop and validate with `cargo test`.
2. Add US3, then US4, then US5; validate after each.
3. Polish, README, final checks.

## Requirement coverage

| Tasks | Requirements |
|-------|--------------|
| T009, T019, T023 | FR-001–FR-003, FR-028–FR-030 |
| T012–T014, T011 | FR-005–FR-010, FR-016, FR-018, FR-031, FR-033 |
| T019–T021, T017, T018 | FR-002, FR-004, FR-011–FR-015 |
| T005, T008, T022 | FR-017, FR-019–FR-021 |
| T016, T015 | FR-022–FR-027 |
| T006, T023 | FR-032 |
| T025 | SC-006 |
| T026 | constitution XII, XIII |
