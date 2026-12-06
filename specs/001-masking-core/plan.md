# Implementation Plan: Masking Core

**Branch**: `001-masking-core` | **Date**: 2026-12-06 | **Spec**: [spec.md](./spec.md)

**Input**: Feature specification from `/specs/001-masking-core/spec.md`

## Summary

Build the masking core of OPP as a Rust library crate: parse and validate the caller's
`x-opp` map, replace every declared value in a chat request with a random typed
placeholder, verify nothing leaked, and restore placeholders in a complete response. No
network code. The approach is a single pass over the request's JSON tree with a
case-insensitive leftmost-longest matcher, a request-scoped mapping that is zeroized on
drop, and a tolerant placeholder scanner shared by restore and by collision avoidance.

## Technical Context

**Language/Version**: Rust, stable channel, edition 2021

**Primary Dependencies**: `serde_json` 1 (feature `preserve_order`), `zeroize` 1,
`getrandom` 0.4. `getrandom` and `preserve_order` are justified in spec.md → Dependencies.
`axum`, `tokio`, `reqwest`, `tracing` and `serde` (derive) are not needed until `002`.

**Storage**: N/A (Principle VI: memory only)

**Testing**: `cargo test` (integration tests in `tests/`, unit tests next to code); no
test-only crates needed

**Target Platform**: Linux server (container); builds on any platform `getrandom` supports

**Project Type**: library crate `opp` (the binary target is added by `002`)

**Performance Goals**: SC-006 — mask + restore under 50 ms for 50 messages, 200 entities,
1,000-row block (release build)

**Constraints**: no `unsafe`; no panics on caller input; no logging; no disk or global
state; error text never contains input

**Scale/Scope**: about 8 source files, 5 integration test files

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Status | How this plan complies |
|-----------|--------|------------------------|
| I. Declared identities never leave | PASS | D5–D9: every string in the body is masked; D10 final leak check rejects on any remaining value |
| II. Caller declares, OPP enforces | PASS | Literal matching only (D5); no detection |
| III. Default-deny, fail-closed | PASS | D3 validation; undeclared field → mask or reject; `mask_request` consumes the body, so an error leaves nothing to forward (D2) |
| IV. Names masked, numbers stay | PASS | Per-field `keep`/`mask`/`drop` decided by the caller (D8) |
| V. Untrackable placeholders | PASS | D11: OS randomness, wide range, no derivation from the value |
| VI. Stateless, memory-only | PASS | D4: `Mapping` zeroized on drop, no statics, no I/O |
| VII. Nothing sensitive in logs/errors | PASS | D12: no logging in the core; hand-written parsing so error text is fixed; `Debug` shows counts only; test T023 |
| VIII. Faithful restore | PASS | D13–D14; streaming is `003` |
| IX. Drop-in | PASS (partial by scope) | `x-opp` extension object defined here; endpoint is `002` |
| X. Internal network only | N/A | No network code in this spec; README states the warning |
| XI. Small and boring | PASS | One new dependency with written justification in the spec |
| XII. Honest claims | PASS | README section "What OPP protects and what it does not" (T026) |
| XIII. Documentation is a deliverable | PASS | README created in this spec for the parts that exist (T026) |
| XIV. Leak tests are the core | PASS (see note) | `tests/leak.rs` covers multi-turn, tool calls, containment, repetition, escaping, blocks, and no-input-in-errors. No mock upstream exists yet; tests assert on the complete masked body, which is what `002` sends. Streaming coverage belongs to `003`. Audio coverage belongs to 005. |
| XV. Audio is relayed, never interpreted | N/A | 001 is a library with no audio; covered by 005 |
| Non-goals | PASS | None touched (an in-process speech model, masking of audio content and text-to-speech are constitution non-goals; 005 only relays audio) |

No violations; Complexity Tracking is empty.

**Post-design re-check (after Phase 1)**: unchanged, all PASS.

## Pinned Decisions

These are binding for implementation. Anything not pinned here or in
[data-model.md](./data-model.md) / [contracts/](./contracts/) is a question for the user,
not a choice for the implementer.

**D1. Crate.** Package `opp`, version `0.1.0`, edition 2021, license `Apache-2.0`,
`publish = false`, library target only. `Cargo.toml` sets `[lints.rust] unsafe_code =
"forbid"`. `rust-toolchain.toml` pins `channel = "stable"` with components `rustfmt`,
`clippy`.

**D2. Public API** (exact signatures in [contracts/core-api.md](./contracts/core-api.md)):
`mask_request(body: Value, settings: &Settings) -> Result<Masked, OppError>` and
`restore_response(body: &mut Value, mapping: &Mapping) -> usize`. `mask_request` takes the
body by value: on error the body is dropped and no partial result exists (FR-031).

**D3. Map parsing is hand-written** over `serde_json::Value` (no `Deserialize` derive on
input types), so every error is one of the fixed reason codes with a numeric position and
never contains serde's echo of the input. Unknown keys inside `x-opp`, an entity, a block
or a field rule are `invalid_map`. Validation order and rules: data-model.md.

**D4. Mapping.** `Mapping` owns a `Vec<Entry>`; each `Entry` holds `type_label: String`,
`number: u32`, `value: Zeroizing<String>` (first-declared spelling) and
`folded: Zeroizing<String>` (lowercased form used for matching). `Mapping` does not
implement `Clone`, `Serialize` or derived `Debug`; its manual `Debug` prints only the
entry count. Dropping it zeroizes all values. No static or global state anywhere.

**D5. Matching.** Case folding is `char::to_lowercase()` applied per character (std
only). A declared value matches at a character boundary when the folded text starting
there begins with the folded value and the match ends on a character boundary. No word
boundaries, no normalization. Candidates are indexed by first folded character; at each
position the longest matching value wins; scanning continues after the replacement
(leftmost-longest, FR-009).

**D6. Walk.** After removing `x-opp`, every JSON string value at any depth of the body
is passed through `mask_string`. Object keys are not rewritten.

**D7. `mask_string`.** (a) If the trimmed string starts with `{` or `[`, parses as a
JSON object or array, and nesting depth is below 4: apply the walk to the parsed value;
if anything changed, replace the string with `serde_json::to_string` of the result;
otherwise leave the original string byte-for-byte. This is how tool-call `arguments` and
JSON tool results are handled regardless of escaping (FR-010). (b) Otherwise: split the
string on markers `{{opp:data:NAME}}` first; mask each plain segment with D5; replace
each marker with its rendered block. A marker whose name is not a declared block is
`unknown_block`.

**D8. Blocks.** Rendered once per request as compact JSON (`serde_json::to_string`) of
an array of objects, fields in the row's own order. `drop` omits the field. `keep` copies
the value; kept strings are masked with D5. `mask` writes the placeholder as a string;
`null`, empty and whitespace-only strings are copied unchanged. A field without a rule is
treated as `mask` with type `VALUE`, or `undeclared_field` when `settings.strict_fields`.
A number or boolean is turned into text with its JSON form (`5200`, `true`); it is
cell-only, as D9 describes.

**D9. Entity set.** Order: declared `entities` in order, then masked block values in
block, row, field order. Identity is the folded value. Among declared `entities`, the
same folded value under two types is `conflicting_entity`; exact duplicates collapse. A
block value already present reuses the existing entry whatever its type (FR-013). A
masked number or boolean creates a cell-only entry: it takes part in numbering and in
restore but not in text matching. A masked string cell, or a declared entity, with the
same folded value makes that entry matched everywhere; its first type label is kept.

**D10. Final leak check.** After the walk, traverse the result: every string value and
every object key, including inside strings that parse as JSON at any depth, not limited
by D7(a)'s masking depth. If the D5 matcher finds any mapping value, return
`masking_failed`. Protocol keys are included on purpose (Principle I says anywhere).
Before matching a string, the exact placeholder texts generated for this request are
skipped, because a type label can coincide with a declared value (for example a value
`EMPLOYEE`); a placeholder carries no information, so this is not a leak.

**D11. Numbers.** For each type label, `upper = max(9_999, 10 × (entries + reserved))`.
Each entry draws a uniform integer in `1..=upper` from `getrandom::fill` (4 bytes →
`u32`, rejection sampling, no modulo bias), redrawing while the number is already used by
that type in this request or is *reserved*. Reserved numbers come from running the D13
scanner, for every type label in use, over all body strings and all block string cells
before masking (FR-021). More than 10,000 redraws for one entry, or a `getrandom` error,
is `masking_failed`. Format: `[{TYPE}_{n}]`, no leading zeros.

**D12. Errors.** `OppError { reason: Reason, position: Option<Position> }`. `Display`
writes the fixed message for the reason plus the position; nothing else. Status: 400 for
all reasons except `masking_failed` (500). Positions are 1-based. The core contains no
`println!`, `eprintln!`, `dbg!` or logging calls.

**D13. Placeholder scanner (restore and reservation).** A match is, in order: core =
TYPE (ASCII case-insensitive) + `_` + decimal digits with no leading zero. The character
before the core must not be an ASCII letter, digit or `_`; the character after must not
be either. Bracketed form: `[` + optional spaces + TYPE + (`_` or one or more spaces) +
digits + optional spaces + `]`; the whole bracketed span is replaced. Without both
brackets only the core is replaced and a separator other than `_` does not match. Type
labels are tried longest first.

**D14. Restore.** Walk every string under the response's `choices` key (any depth:
content, tool-call arguments, refusal, reasoning text). Strings that parse as JSON per
D7(a) are restored structurally and re-serialized only if changed, which keeps tool-call
arguments well-formed (FR-027). Plain strings are scanned with D13 and each match found
in the mapping is replaced by the entry's `value`; matches not in the mapping stay
untouched. Returns the number of replacements.

**D15. Counts.** `Counts { messages, entities, blocks, fields, rows }` (`usize` each):
length of the body's `messages` array (0 if absent), mapping entries, declared blocks,
field rules across blocks, rows across blocks (FR-033).

**D16. No `x-opp`.** Body without the key, or with `x-opp` equal to `{}`: returned with
an empty mapping; without the key the body is untouched, with `{}` only the key is
removed. A body that is not a JSON object is returned unchanged.

## Project Structure

### Documentation (this feature)

```text
specs/001-masking-core/
├── plan.md
├── research.md
├── data-model.md
├── quickstart.md
├── contracts/
│   ├── x-opp.md          # caller-facing map, marker, placeholder, error contract
│   └── core-api.md       # Rust API consumed by 002
├── checklists/requirements.md
└── tasks.md
```

### Source Code (repository root)

```text
Cargo.toml
rust-toolchain.toml
README.md
src/
├── lib.rs            # public API: Settings, Masked, Counts, mask_request, restore_response
├── error.rs          # Reason, Position, OppError
├── map.rs            # x-opp parsing and validation
├── mapping.rs        # Mapping, Entry, D5 matcher
├── placeholder.rs    # format, D13 scanner, D11 random numbering
├── text.rs           # D7(a) embedded-JSON helper shared by mask and restore
├── mask.rs           # pipeline: entity set, reservation, blocks, walk, leak check
└── restore.rs        # D14
tests/
├── common/mod.rs     # synthetic fixtures, contains_value helper
├── leak.rs           # Principle XIV
├── restore.rs
├── blocks.rs
├── placeholders.rs
└── validation.rs
```

**Structure Decision**: single library crate at the repository root. `002` adds
`src/main.rs` and the HTTP layer on top of the same crate, which keeps "one binary".

## Complexity Tracking

No constitution violations to justify.
