# Contract: the OPP vault HTTP interface (spec 006)

Normative HTTP contract for `opp-vault`. Byte-level cryptographic formats are in
[crypto.md](crypto.md); CLI output is in [cli.md](cli.md); entities and field
constraints are in [data-model.md](../data-model.md). All examples use invented values
or obvious placeholders; no real key, token or personal value appears here.

## Routes

| Method | Path | Success |
|---|---|---|
| POST | `/v1/vault/keys` | 200 `{"wrapped_key":"oppk1.<kid>.<base64url>"}` |
| POST | `/v1/vault/keys/rewrap` | 200 `{"wrapped_key":"oppk1.<kid>.<base64url>","kid":"<kid>"}` |
| POST | `/v1/vault/seal` | 200 `{"items":[{"ciphertext":"opp1.<base64url>","token"?: "oppt1.<base64url>"}]}` |
| POST | `/v1/vault/open` | 200 `{"items":[{"value":"..."}]}` |
| POST | `/v1/vault/token` | 200 `{"items":[{"token":"oppt1.<base64url>"}]}` |
| GET | `/healthz` | 200 body exactly `{"status":"ok"}` |

`/healthz` accepts `GET` only. Unknown paths return 404 `not_found`; wrong methods on a
known path return 405 `method_not_allowed`, both in the fixed JSON error shape below.
`HEAD` and `OPTIONS` are wrong methods for the known paths. Every success body is compact
JSON with `Content-Type: application/json`; response framing headers are written by the
HTTP implementation. Request `Content-Type` is not required for POST JSON bodies; other
request headers are ignored. No success response carries data beyond the fields above.

`namespace` is never a request field. It is always the authenticated caller's configured
name (D9).

## Authentication

Every vault endpoint except `GET /healthz` requires:

```http
Authorization: Bearer <token>
```

The scheme must be exactly `Bearer`, followed by one ASCII space and a non-empty token of
visible ASCII bytes (no ASCII whitespace/control characters). The vault computes
SHA-256 over the token's UTF-8 bytes and compares the 32-byte digest against every
configured `Caller.token_hash` in constant time (`subtle`). A missing header, wrong
scheme, malformed value or unknown token returns 401 `unauthorized` before the body is
read or parsed and before any master key, data key, AEAD, HKDF or HMAC work. Caller names
and token hashes are unique, so a matching token maps to exactly one namespace. The
Authorization header, bearer token and caller hash are never logged.

## Common request rules

- Bodies must be valid UTF-8 JSON. Malformed JSON, invalid UTF-8, a non-object top level,
  wrong JSON types, missing required fields and unknown keys at any request-object level
  are 400 `invalid_request` before any cryptographic work.
- `tenant` and every `field`: a string of 1 to 128 characters, each in
  `[A-Za-z0-9_.:-]`. Invalid or missing is 400 `invalid_request`.
- `value`: a JSON string of 0 to `OPP_VAULT_MAX_VALUE_BYTES` UTF-8 bytes inclusive; the
  empty string is valid. Over the limit is 400 `invalid_request`. Values are never
  truncated, normalized or echoed.
- `normalize`: one of `none`, `trim`, `lower`, `digits`, `alnum_upper`; omitted means
  `none`; any other string or non-string is 400 `invalid_request`. It affects only token
  input (see [crypto.md](crypto.md)).
- Batches (`items`): a JSON array of 1 to `OPP_VAULT_MAX_ITEMS` items; zero items or more
  than the maximum is 400 `invalid_request`. One request has one tenant and one wrapped
  key. Response items preserve request order and length.
- `wrapped_key` and `ciphertext` must be JSON strings. A missing field or non-string type
  is 400 `invalid_request`. A present string with an unknown version prefix, unknown
  `kid`, bad base64url, wrong length or any unwrap/open failure is 422 `cannot_open`.
- A body over `OPP_VAULT_MAX_BODY_BYTES` is 413 `too_large` while reading, before JSON
  parsing. Authentication is checked before body reading. `GET /healthz` has no body.
- Request processing order is: route/method → authentication (except health) → body read
  with the limit → JSON parse → full structural validation of every field and item →
  cryptographic work. All structural validation happens before any crypto.

## Endpoint request and response shapes

### `POST /v1/vault/keys`

Request (only these keys):

```json
{"tenant": "acme"}
```

Response 200:

```json
{"wrapped_key": "oppk1.<kid>.<base64url>"}
```

Generates a fresh random 32-byte data key and wraps it under the active master key. The
vault stores nothing. Calling it twice returns different wrapped keys/data keys.

### `POST /v1/vault/keys/rewrap`

Request (only these keys):

```json
{"tenant": "acme", "wrapped_key": "oppk1.<kid>.<base64url>"}
```

Response 200:

```json
{"wrapped_key": "oppk1.<active-kid>.<base64url>", "kid": "<active-kid>"}
```

Unwraps the data key with any loaded master key and wraps the same 32-byte data key
under the active master key. The plaintext data key is never returned. An unwrap
failure, unknown kid, bad format, wrong tenant or wrong namespace is 422 `cannot_open`
with no `item` (this endpoint is not a batch).

### `POST /v1/vault/seal`

Request (root keys only `tenant`, `wrapped_key`, `items`):

```json
{
  "tenant": "acme",
  "wrapped_key": "oppk1.<kid>.<base64url>",
  "items": [
    {"field": "national_id", "value": "V-00000000", "token": true, "normalize": "alnum_upper"},
    {"field": "email", "value": "user@example.com"}
  ]
}
```

Item keys: `field` (required), `value` (required), `token` (optional boolean, default
`false`), `normalize` (optional `Normalize`, default `none`). Response 200:

```json
{
  "items": [
    {"ciphertext": "opp1.<base64url>", "token": "oppt1.<base64url>"},
    {"ciphertext": "opp1.<base64url>"}
  ]
}
```

`token` appears only for items with `token: true`. Each ciphertext uses a fresh random
24-byte nonce; sealing the same value twice gives different ciphertexts. The token, when
requested, is derived from the same request's data key and is deterministic. Unwrap
failure is 422 `cannot_open` with `item: 1`; a per-item encrypt failure is reported with
its 1-based item index and no partial item list.

### `POST /v1/vault/open`

Request (root keys only `tenant`, `wrapped_key`, `items`):

```json
{
  "tenant": "acme",
  "wrapped_key": "oppk1.<kid>.<base64url>",
  "items": [
    {"field": "national_id", "ciphertext": "opp1.<base64url>"},
    {"field": "email", "ciphertext": "opp1.<base64url>"}
  ]
}
```

Item keys: `field` and `ciphertext` (both required). Response 200:

```json
{"items": [{"value": "V-00000000"}, {"value": "user@example.com"}]}
```

The returned value is the exact original UTF-8 string (empty string is `""`). Wrong
tenant, wrong field, another caller's namespace, another tenant's wrapped key, tampered
or truncated ciphertext, unknown kid, unknown version prefix and bad format are all 422
`cannot_open` with the 1-based first failing `item` and no partial results. Unwrap
failure before per-item work uses `item: 1`.

### `POST /v1/vault/token`

Request (root keys only `tenant`, `wrapped_key`, `items`):

```json
{
  "tenant": "acme",
  "wrapped_key": "oppk1.<kid>.<base64url>",
  "items": [
    {"field": "national_id", "value": "V-12.345.678", "normalize": "alnum_upper"},
    {"field": "national_id", "value": "v12345678", "normalize": "alnum_upper"}
  ]
}
```

Item keys: `field` (required), `value` (required), `normalize` (optional, default
`none`). Response 200:

```json
{"items": [{"token": "oppt1.<base64url>"}, {"token": "oppt1.<base64url>"}]}
```

The two example items produce the same token: their normalised values match. `normalize`
is applied only to token input and never to the stored or opened value. Unwrap failure
is 422 `cannot_open` with `item: 1`.

## Errors

Every error body is exactly one JSON object:

```json
{"error": {"code": "invalid_request", "message": "request is invalid"}}
```

plus `"item": <1-based index>` only for `cannot_open` on a batch endpoint (`seal`, `open`,
`token`). No `type` or other fields are added. Error bodies have `Content-Type:
application/json` and never echo a value, key, ciphertext, token, wrapped key, field
value, Authorization header or caller identity.

| Status | Code | Fixed message | When |
|---|---|---|---|
| 400 | `invalid_request` | `request is invalid` | malformed JSON or UTF-8, wrong types, missing required fields, unknown keys, bad tenant/field, unknown `normalize`, bad `token`, empty or oversized batch, oversized value |
| 401 | `unauthorized` | `caller is not authorized` | missing header, wrong scheme, malformed credential, unknown token |
| 413 | `too_large` | `request body exceeds the configured limit` | body over `OPP_VAULT_MAX_BODY_BYTES`, before parsing |
| 422 | `cannot_open` | `value cannot be opened` | any unwrap/open failure: wrong tenant, field or namespace, another tenant's wrapped key, tampering, truncation, unknown `kid`, unknown version prefix, bad base64url, wrong length |
| 500 | `internal` | `internal error` | anything else (for example RNG failure, caught panic); nothing partial returned |
| 404 | `not_found` | `no such endpoint` | unknown path |
| 405 | `method_not_allowed` | `method not allowed for this endpoint` | wrong method on a known path |

`cannot_open` serialization is produced by one builder: for batch endpoints all causes
with the same failing index produce byte-identical bodies, and different causes differ
only in `item`; for `rewrap` all `cannot_open` bodies are byte-identical with no `item`.
No error response contains an item result array.

## Limits

| Limit | Value | Enforcement | Error |
|---|---|---|---|
| Items per request | `OPP_VAULT_MAX_ITEMS` (default 2000) | 1..=max; checked during structural validation | 400 `invalid_request` |
| Value size | `OPP_VAULT_MAX_VALUE_BYTES` (default 65536) UTF-8 bytes | checked during structural validation | 400 `invalid_request` |
| Request body | `OPP_VAULT_MAX_BODY_BYTES` (default 8388608) | while reading, before JSON parsing | 413 `too_large` |

Exactly at each limit is accepted; one unit over is rejected. Limits are
configuration-only; no content is inspected for domain-specific rules.

## Configuration

| Variable | Default | Required | Validation / fixed startup reason |
|---|---|---|---|
| `OPP_VAULT_BIND` | `127.0.0.1:8090` | no | socket address; `must be a socket address` |
| `OPP_VAULT_MASTER_KEYS` | — | yes | comma-separated `kid:base64`; entries `must be comma-separated kid:base64 entries`; kid `[A-Za-z0-9_-]{1,32}` (`kid must be 1 to 32 characters of [A-Za-z0-9_-]`); key standard base64 decoding to exactly 32 bytes (`each master key must be exactly 32 bytes of base64`); `kids must be unique` |
| `OPP_VAULT_ACTIVE_KID` | — | yes | `must name a loaded master key` |
| `OPP_VAULT_CALLERS` | — | yes | comma-separated `name:sha256hex`; entries `must be comma-separated name:sha256hex entries`; name `[a-z0-9-]{1,32}` (`caller name must be 1 to 32 characters of [a-z0-9-]`); hash 64 lowercase hex (`caller hash must be 64 lowercase hex characters`); `caller names must be unique`; `caller hashes must be unique` |
| `OPP_VAULT_MAX_ITEMS` | `2000` | no | `must be a positive integer` |
| `OPP_VAULT_MAX_VALUE_BYTES` | `65536` | no | `must be a positive integer` |
| `OPP_VAULT_MAX_BODY_BYTES` | `8388608` | no | `must be a positive integer` |
| `OPP_VAULT_LOG_LEVEL` | `info` | no | `error`, `warn` or `info`; `must be error, warn or info` |

An absent or empty required variable exits 2 with:

```text
opp-vault: missing <VARIABLE>
```

A present invalid value exits 2 with:

```text
opp-vault: invalid value for <VARIABLE>: <reason>
```

The message names the variable and fixed reason only, never the value or any part of a
key, token or hash. A present value that is not valid UTF-8 gets `must be valid UTF-8`.
Comma-separated entries are not whitespace-trimmed; empty entries are invalid. The
`OPP_VAULT_MASTER_KEYS` base64 is standard padded base64; the `OPP_VAULT_CALLERS` hash is
lowercase hex; no other separators are accepted. Exit code 2 is used for configuration
errors; runtime listen failure exits 1. Only `OPP_VAULT_` variables are read; `RUST_LOG`
and other variables are ignored.

A non-loopback bind starts normally and logs one warning at `warn`; it is not refused.
The startup line is emitted at `info`:

```json
{"event":"startup","bind":"127.0.0.1:8090","log_level":"info"}
```

The warning line is:

```json
{"event":"non_loopback_warning","message":"OPP vault is bound to a non-loopback address. The vault must not be exposed to the public internet: run it on a private network behind a reverse proxy that handles TLS and access control."}
```

`log_level` accepts only `error`, `warn` or `info`; `info` is the most verbose and is the
level used by the leak test. The warning is enabled at `warn` and `info`; `error`
suppresses info/warn lines. Logs go to stdout, one JSON object per line; fatal startup
errors go to stderr.

## Logs

One request produces exactly one JSON line; keys and presence rules are in
`data-model.md` (`RequestLog`). Example:

```json
{"id":"0123456789abcdef","endpoint":"seal","caller":"caller-01234567","tenant":"acme","fields":["national_id","email"],"items":2,"req_bytes":231,"res_bytes":196,"ms":1,"status":200,"kid":"0123456789abcdef"}
```

The allowed keys are only `id`, `endpoint`, `caller`, `tenant`, `fields`, `items`,
`req_bytes`, `res_bytes`, `ms`, `status`, `error`, `kid` (plus the fixed `event` keys in
the startup/warning lines). Logs never contain a value, ciphertext, search token, wrapped
key, master or data key, caller token hash, Authorization header or bearer token. Only
the vault's own target reaches the sink; library events are filtered out. `RUST_LOG` is
ignored. A panic is caught and returns the fixed 500 `internal` body; the panic payload
and location are not printed or logged, and the request log line records status 500,
error `internal`, and no payload. This prohibition holds at every log level.

## Health

`GET /healthz` requires no authentication, returns 200 with exact body
`{"status":"ok"}` and `Content-Type: application/json`, and reveals nothing else.
