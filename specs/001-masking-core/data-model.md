# Data Model: Masking Core

All entities live in memory for one request. Nothing is stored.

## XOpp (the map, key `x-opp` at the root of the request body)

| Field | JSON type | Required | Rule |
|-------|-----------|----------|------|
| `XOpp.entities` | array of Entity | no (default empty) | not an array → `invalid_map` |
| `XOpp.data` | object: block name → Block | no (default empty) | not an object → `invalid_map` |

- `x-opp` itself must be a JSON object, otherwise `invalid_map` (no position).
- Any other key in `x-opp` → `invalid_map` (no position).

## Entity

| Field | JSON type | Required | Rule |
|-------|-----------|----------|------|
| `Entity.type` | string | yes | must match `^[A-Z][A-Z0-9_]{0,31}$`, else `invalid_type` |
| `Entity.value` | string | yes | empty or whitespace-only → `empty_value` |

- Not an object, missing key, wrong JSON type, or extra key → `invalid_map`.
- Position for all Entity errors: `entity N` (1-based index in `entities`).
- Same folded value under two different types → `conflicting_entity`, position of the
  later one. Same folded value and same type → one entity.

## Block (value under `XOpp.data`)

| Field | JSON type | Required | Rule |
|-------|-----------|----------|------|
| block name (the key) | string | yes | must match `^[A-Za-z0-9_-]{1,64}$`, else `invalid_map` |
| `Block.fields` | object: field name → FieldRule | yes | missing or not an object → `invalid_map` |
| `Block.rows` | array of Row | yes | missing or not an array → `invalid_map` |

- Position: `block N` (1-based, in the caller's key order). Extra key → `invalid_map`.

## FieldRule

| Field | JSON type | Required | Rule |
|-------|-----------|----------|------|
| `FieldRule.action` | string | yes | one of `mask`, `keep`, `drop`; another string → `unknown_action`; not a string or missing → `invalid_map` |
| `FieldRule.type` | string | no | allowed only with `mask`; same pattern as `Entity.type`, else `invalid_type`; present with `keep`/`drop` → `invalid_map`; default `VALUE` |

- Position: `block N, field M` (1-based, in the key order of `fields`). The field *name*
  never appears in an error.

## Row

A JSON object whose values are string, number, boolean or null.

- Not an object → `invalid_map`, position `block N, row R`.
- A value that is an object or array → `invalid_field_value`, position `block N, row R`.
- A field with no FieldRule: masked with type `VALUE`; in strict mode →
  `undeclared_field`, position `block N, row R`.
- A masked number or boolean cell is cell-only: it is replaced by a placeholder in its
  cell and is not matched against other text; a masked string cell is matched everywhere
  in the request.

## Marker

Text `{{opp:data:NAME}}` inside any string of the body; `NAME` is everything between
`{{opp:data:` and the next `}}`. No spaces are trimmed. `NAME` not a declared block →
`unknown_block`, position `message K` when the string is under `messages[K-1]`, otherwise
no position. A `{{opp:data:` with no closing `}}` is plain text.

Markers are expanded only in strings of the request body. Text inside data block cells is
data: it is never scanned for markers and is rendered as is.

## Placeholder

`[TYPE_n]` — `TYPE` is the type label, `n` a decimal integer ≥ 1 without leading zeros.
Unique per request for (TYPE, n). Assignment rule: plan.md D11.

## Mapping / Entry (internal, request-scoped)

| Field | Type | Note |
|-------|------|------|
| `Entry.type_label` | String | from the first declaration of the value |
| `Entry.number` | u32 | random, plan.md D11 |
| `Entry.value` | zeroizing string | first-declared spelling; what restore writes back |
| `Entry.folded` | zeroizing string | lowercased value; identity and matching key |

Lifecycle: created inside `mask_request` → returned in `Masked` → read by
`restore_response` → dropped by the caller at the end of the request (zeroized).

## Settings

| Field | Type | Default | Meaning |
|-------|------|---------|---------|
| `Settings.strict_fields` | bool | false | undeclared block field is rejected instead of masked |

## Counts

`messages`, `entities`, `blocks`, `fields`, `rows` — all `usize`. Definition: plan.md D15.

## Reason codes

| Code | Status | Fixed message |
|------|--------|---------------|
| `invalid_map` | 400 | `x-opp is not in the expected format` |
| `unknown_action` | 400 | `field action must be mask, keep or drop` |
| `invalid_type` | 400 | `type label must be uppercase letters, digits or underscores, starting with a letter, at most 32 characters` |
| `empty_value` | 400 | `entity value must not be empty` |
| `conflicting_entity` | 400 | `the same value is declared under two types` |
| `invalid_field_value` | 400 | `row values must be text, number, true/false or null` |
| `unknown_block` | 400 | `a marker refers to a data block that is not declared` |
| `undeclared_field` | 400 | `a row has a field with no declared action (strict mode)` |
| `masking_failed` | 500 | `masking could not be completed; nothing was forwarded` |

## Validation order

1. `x-opp` shape and keys.
2. Entities in order (shape → type → value → conflict).
3. Blocks in order: name, shape, field rules in order, rows in order.
4. Markers are checked during the walk.

The first error found is returned.
