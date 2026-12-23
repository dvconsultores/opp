# Contract: core Rust API (consumed by `002-chat-completions-proxy`)

Crate `opp`. Everything below is re-exported from `src/lib.rs`. Nothing else is public.

```rust
use serde_json::Value;

#[derive(Debug, Clone, Copy, Default)]
pub struct Settings {
    pub strict_fields: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub messages: usize,
    pub entities: usize,
    pub blocks: usize,
    pub fields: usize,
    pub rows: usize,
}

/// Result of masking. No `Clone`. `Debug` prints counts only.
pub struct Masked {
    pub body: Value,      // safe to send upstream; has no "x-opp" key
    pub mapping: Mapping, // keep until the response is restored, then drop
    pub counts: Counts,
}

/// Request-scoped placeholder↔value pairs. No `Clone`, no `Serialize`.
/// `Debug` prints the entry count only. Zeroized on drop.
pub struct Mapping { /* private */ }

impl Mapping {
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    InvalidMap, UnknownAction, InvalidType, EmptyValue, ConflictingEntity,
    InvalidFieldValue, UnknownBlock, UndeclaredField, MaskingFailed,
}

impl Reason {
    pub fn code(self) -> &'static str;     // "invalid_map", ...
    pub fn message(self) -> &'static str;  // fixed text from data-model.md
    pub fn status(self) -> u16;            // 400, or 500 for MaskingFailed
}

/// 1-based indices. Never holds text from the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Position {
    Entity(usize),
    Block(usize),
    BlockField { block: usize, field: usize },
    BlockRow { block: usize, row: usize },
    Message(usize),
}
// Display: "entity 4" | "block 2" | "block 2, field 3" | "block 2, row 17" | "message 5"

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OppError {
    pub reason: Reason,
    pub position: Option<Position>,
}
// Display: "<message>" or "<message> (<position>)". Implements std::error::Error.

/// Consumes the request body. On Err nothing remains to forward.
pub fn mask_request(body: Value, settings: &Settings) -> Result<Masked, OppError>;

/// Restores placeholders in every string under `choices`. Returns replacements made.
/// Never fails; an unknown placeholder is left as is.
pub fn restore_response(body: &mut Value, mapping: &Mapping) -> usize;
```

## Guarantees

- `mask_request` never panics on any `Value`. It performs no I/O and no logging.
- On `Ok`, no mapping value is found in `body` by the plan's D10 check.
- Two calls with the same input produce different placeholder numbers (plan D11).
- `restore_response(masked_response, &mapping)` followed by dropping `mapping` leaves no
  copy of the values owned by the core.

## Not provided here

Streaming restore (`003`), HTTP status/body construction, configuration loading and
logging (`002`).
