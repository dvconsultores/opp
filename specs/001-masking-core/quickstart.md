# Quickstart: validating the Masking Core

How to prove this feature works. Contract details: [contracts/x-opp.md](./contracts/x-opp.md),
[contracts/core-api.md](./contracts/core-api.md).

## Prerequisites

- Rust stable with `rustfmt` and `clippy` (`rustup` reads `rust-toolchain.toml`).
  Verified on the setup machine 2026-12-06: Rust 1.100.1 in `~/.cargo/bin`.
- No network access is needed after dependencies are fetched. No API key is used.

## Commands

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo test --release -- --ignored perf     # SC-006 timing check
```

## Expected outcomes

| Scenario | Where | Expected |
|----------|-------|----------|
| Multi-turn request, every role mentions a declared value | `tests/leak.rs` | value absent from the whole masked body; one placeholder used throughout |
| Value inside tool-call arguments, plain and `\u`-escaped | `tests/leak.rs` | value absent; arguments still parse as JSON |
| "Ana Ruiz" and "Ana Ruiz Consulting" | `tests/leak.rs` | longer value replaced whole; no fragment of either left |
| Value repeated many times, mixed letter case | `tests/leak.rs` | all occurrences replaced |
| Invalid maps, one per reason code | `tests/validation.rs` | expected code and position; error text contains no input |
| Block with mask / keep / drop / undeclared | `tests/blocks.rs` | per contract; strict mode rejects |
| Same request masked 1,000 times | `tests/placeholders.rs` | a value's placeholder repeats in under 1% of pairs |
| Request already containing `[EMPLOYEE_7]` | `tests/placeholders.rs` | never generated; untouched on restore |
| Response with each tolerated placeholder form | `tests/restore.rs` | restored; `[EMPLOYEE_31]`-style neighbors untouched |
| Restore into tool-call arguments with quotes/newlines in the value | `tests/restore.rs` | arguments still parse as JSON |
| 50 messages, 200 entities, 1,000 rows | `tests/leak.rs` (`perf`, ignored by default) | mask + restore under 50 ms in release |

## Manual spot check

There is no server in this spec. To see a masked request, run the example test with
output shown:

```bash
cargo test --test blocks example_from_contract -- --nocapture
```

It prints the masked body for the request in contracts/x-opp.md (synthetic values only).
