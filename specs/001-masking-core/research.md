# Research: Masking Core

No `NEEDS CLARIFICATION` items remained in the Technical Context. The decisions below
record the choices that had real alternatives.

## R1. Source of randomness for placeholder numbers

- **Decision**: `getrandom` 0.4 (`getrandom::fill`), with rejection sampling to a range.
- **Rationale**: Principle V needs numbers an observer cannot predict or link. `getrandom`
  is the minimal OS-randomness crate and is already an indirect dependency of the TLS
  stack planned for `002`.
- **Alternatives considered**: reading `/dev/urandom` (Linux-only, hand-rolled I/O);
  `std::collections::hash_map::RandomState` (not a documented randomness source); `rand`
  (larger than needed).
- **Verified 2026-12-06**: current release on crates.io is 0.4.3; `getrandom::fill` is
  its documented entry point; it requires Rust 1.85 or later (installed: 1.100.1).

## R2. Number range

- **Decision**: `1..=max(9_999, 10 × (entries + reserved))` per type label.
- **Rationale**: SC-004 allows a 1% repeat rate between two requests; 9,999 gives about
  0.01% even with a single declared value. The ×10 rule keeps redraws rare for large
  blocks.
- **Alternatives considered**: random permutation of `1..=count` (a single value would
  always be `_1`, violating Principle V); very large numbers (harder for models to copy
  back correctly).

## R3. Case-insensitive matching without new dependencies

- **Decision**: fold with `char::to_lowercase()` per character and compare folded
  character streams; index candidates by first folded character; longest candidate wins.
- **Rationale**: std only; correct at character boundaries even when lowercasing changes
  byte length; fast enough for SC-006 because most positions have no candidate.
- **Alternatives considered**: `aho-corasick` or `regex` (new dependencies); lowercasing
  whole strings and mapping byte offsets back (wrong when lengths change).

## R4. Values hidden by JSON escaping

- **Decision**: any string that parses as a JSON object or array is masked (and restored)
  structurally and re-serialized only when something changed.
- **Rationale**: tool-call arguments and tool results are JSON inside a string; a value
  such as `José` may appear as `Jos\u00e9` and a plain scan would miss it. Parsing removes
  the escaping question entirely and guarantees well-formed output.
- **Alternatives considered**: searching for every escaped spelling of each value
  (unbounded variants); treating only `function.arguments` this way (misses tool results).
- **Consequence**: such a string loses its original whitespace when a replacement happens
  inside it. Meaning is unchanged.

## R5. Final leak check

- **Decision**: structural traversal of the masked body (string values and keys,
  including embedded JSON) with the same matcher; any hit is `masking_failed`.
- **Rationale**: independent of serialization escaping; catches values in property names,
  which masking does not rewrite.
- **Consequence**: a very short declared value that occurs inside a protocol key (for
  example `age` inside `messages`) makes every request fail. This is fail-closed behavior
  and is documented for callers.

## R6. Error construction

- **Decision**: hand-written validation over `serde_json::Value`; fixed message per reason.
- **Rationale**: serde's derived errors quote the offending input, which would break
  Principle VII.
- **Alternatives considered**: derive `Deserialize` and discard serde's message (loses the
  position and the distinct reason codes).

## R7. Restore tolerance versus false positives

- **Decision**: bracketless matches require the exact `TYPE_n` core (any letter case);
  space-for-underscore and inner spaces are accepted only between both brackets.
- **Rationale**: Principle VIII asks for tolerance, but "company 3" in ordinary prose must
  not be rewritten into a real name. Recorded in spec FR-024.

## R8. Key order

- **Decision**: enable `serde_json`'s `preserve_order`.
- **Rationale**: pass-through fidelity (Principle IX), FR-015 field order, and positions
  such as "block 2" that follow the caller's order.
