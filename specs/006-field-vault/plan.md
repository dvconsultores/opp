# Implementation Plan: Field vault

**Branch**: `006-field-vault` | **Date**: 2026-12-22 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `/opt/dsh-andres/projects/Opp/specs/006-field-vault/spec.md`

## Summary

Add a second workspace member `vault/` producing the `opp-vault` binary. The vault is a
generic, stateless HTTP service that generates and wraps a random 32-byte data key per
tenant, seals and opens single UTF-8 values with XChaCha20-Poly1305, and derives
deterministic HMAC-SHA256 search tokens with per-namespace/field HKDF keys. Callers
authenticate with bearer tokens and their configured name is the namespace. All crypto
failures are one indistinguishable `cannot_open` error; batches fail closed with no
partial results. The existing masking proxy, core, dependencies and tests are untouched.
Only the constitution amendment and Spec Kit artifacts are produced in this turn;
implementation waits for explicit owner authorization.

## Technical Context

**Language/Version**: Rust stable (workspace `rust-toolchain.toml`), edition 2021

**Primary Dependencies**:
- Existing approved families reused by the vault: `axum` 0.8, `tokio` 1 (runtime, net,
  macros for tests), `serde` 1 / `serde_json` 1, `tracing` 0.1, `zeroize` 1,
  `getrandom` 0.4, `futures-util` 0.3 (`default-features = false`, for the panic-catching
  future boundary).
- New cryptographic/encoding crates (justified below): `chacha20poly1305` 0.10,
  `hmac` 0.12, `sha2` 0.10, `hkdf` 0.12, `subtle` 2, `base64` 0.23.
- Test-only: `reqwest` 0.13 (rustls, already in the workspace tree) and `tokio` macros;
  no new runtime crate is added to `opp-server`, and the vault has no `reqwest` runtime
  dependency.
- No OpenSSL, no `unsafe` in the vault crate; workspace lints keep `unsafe_code = "forbid"`.

**Cryptographic dependency justification** (constitution XI, decision D12):

| Crate | Why this crate | Alternatives considered and rejected |
|---|---|---|
| `chacha20poly1305` 0.10 | XChaCha20-Poly1305 AEAD with a 24-byte random nonce, used for both master-key wrapping and value sealing; RustCrypto implementation, pure Rust, no OpenSSL. | AES-256-GCM (12-byte nonce and nonce management); XSalsa20-Poly1305 (older); `ring`/`aws-lc` (C toolchain and extra build surface); OpenSSL (forbidden). |
| `hmac` 0.12 | HMAC-SHA256 for deterministic search tokens, keyed by a derived per-field key. | Plain SHA-256 of a value (offline dictionary attacks); unkeyed hash; using the AEAD cipher directly as a PRF (cipher/key reuse). |
| `sha2` 0.10 | SHA-256 implementation behind HMAC-SHA256, HKDF-SHA256 and caller-token hashing. | Another SHA-2 implementation; SHA-1/MD5 (weak); no hand-written hash. |
| `hkdf` 0.12 | HKDF-SHA256 derives a per-namespace/field token key from the tenant data key with a domain-separated info string, avoiding raw data-key reuse across token fields and the AEAD key. | HMAC directly with the data key (no domain separation between fields); storing separate per-field keys (would need state). |
| `subtle` 2 | Constant-time comparison of 32-byte caller token digests; no short-circuit timing signal. | `==` on digests (timing leak); hand-written constant-time loop (easy to get wrong). |
| `base64` 0.23 | Strict base64url without padding for the versioned text formats, and standard base64 for `OPP_VAULT_MASTER_KEYS`. | Hand-written base64 (error-prone); hex (larger formats); URL-safe with padding (larger, punctuation). |
| `futures-util` 0.3 (existing tree, server-approved in 003) | Catch a handler panic in the async boundary so the vault returns fixed 500 `internal` without exposing a panic payload. | Letting the connection drop (violates the 500-on-anything-else contract); hand-written async future wrapper (more risk for no gain). |
| `reqwest` 0.13 (dev-only, existing tree) | Integration tests speak HTTP to an in-process listener. | Hand-written HTTP client parser in tests; no new runtime crate in the vault. |

**Storage**: N/A. The vault stores nothing: no database, no disk writes, no cache, no
cross-request memory. The caller stores wrapped keys and ciphertexts; the master key is
read from configuration at start.

**Testing**: `cargo test --workspace`; `vault/tests/` integration tests use generated
keys only; `vault/tests/perf.rs` is `#[ignore]` and runs with
`cargo test --release -p opp-vault --test perf -- --ignored --nocapture`; startup
validation tests spawn the built binary and inspect exit status/stderr; log capture uses
a test subscriber/sink like the proxy's capture.

**Target Platform**: Linux server (distroless container); builds on the Rust workspace's
supported platforms.

**Project Type**: new Rust workspace member `vault/` (library + binary `opp-vault`), plus
container/compose and documentation updates.

**Performance Goals**: SC-010 / A12: seal 2,000 short values in one request and open them,
each under 150 ms at p95, measured in-process in a release build on the CI machine.

**Constraints**: no `unsafe`; no OpenSSL; no new dependency on `opp-server`; no change to
`src/`, `x-opp`, or existing tests; no secret in logs, errors, panics or docs; no real
personal values in fixtures; strict fail-closed errors with fixed bodies; stateless.

**Scale/Scope**: up to `OPP_VAULT_MAX_ITEMS` (default 2,000) items per request, values up
to `OPP_VAULT_MAX_VALUE_BYTES` (default 65,536 bytes), request bodies up to
`OPP_VAULT_MAX_BODY_BYTES` (default 8,388,608 bytes). Five vault endpoints plus `/healthz`,
one new binary, one image carrying both binaries, one compose example, README and
SECURITY updates.

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Status | How this plan complies |
|---|---|---|
| I. Declared identities never leave | PASS | A different process and binary (D1); the vault has no upstream AI connection and never sends values anywhere; the proxy code path is unchanged (A2). Vault ciphertexts/tokens are not placeholders and are never used as such (Principle V). |
| II. Caller declares, OPP enforces | PASS | Generic vault; no schema, entity detection or field knowledge; tenant/field/values come from the caller (D1, D10, FR-024). |
| III. Default-deny and fail-closed | PASS | Strict JSON and item validation (D10, D13); any wait/encryption failure returns a fixed error; batches return no partial results; unknown paths/methods are 404/405 with no crypto. |
| IV. Names and descriptions are masked; numbers stay | PASS | Unchanged proxy behaviour; the vault encrypts only values the caller sends, and the caller chooses not to seal amounts it must compute on (Non-Goals, README). |
| V. Untrackable placeholders | PASS | Placeholder format and randomness in `src/` untouched. Vault ciphertext and token formats are explicitly separate (`opp1`, `oppt1`) and never used as placeholders or sent to an AI upstream. |
| VI. Stateless and memory-only | PASS | D2, D11: no storage, no cache, no disk; caller stores wrapped key; unwrapped data keys and plain values zeroized; only long-lived secret is the master key loaded at start. |
| VII. Nothing sensitive in logs or errors | PASS | D16: fixed JSON log allowlist and fixed error bodies; never values, ciphertexts, tokens, wrapped keys, master/data keys, bearer tokens, Authorization headers or caller hashes; panic payload suppressed; leak test (A10). |
| VIII. Faithful restore | N/A | Proxy restore untouched; vault round trip returns exact UTF-8 bytes (A3); no placeholder restore in the vault. |
| IX. Drop-in for any chat product | PASS | Proxy endpoint and `x-opp` contract untouched; vault is a separate service with its own five endpoints. |
| X. Internal network only; authenticated vault | PASS | D3, D9: bearer authentication on every vault endpoint except `/healthz`; default bind `127.0.0.1:8090`; non-loopback bind warns only (clarified); compose publishes no port; README warns private network. |
| XI. Small and boring | PASS | D12 dependency table above justifies each new crate; no OpenSSL; no `unsafe`; one additional workspace member and one additional binary; one image with two binaries (D18); config only via `OPP_VAULT_` variables. |
| XII. Honest claims | PASS | D19 README vault section repeats section 8 in plain language: database/backup/direct-session protection, stolen credential, master key plus database copy, values not sealed/amounts left readable, equality leak of tokens, master-key loss, vault outage. No absolute claim. |
| XIII. Documentation is a deliverable | PASS | D19 README item 10: what it is, quickstart with `keygen`, curl for all five endpoints, configuration table, rotation steps, honest claims; SECURITY.md mentions the vault; README top warning/status updated. |
| XIV. Leak tests are the test suite's core | PASS | D20: round-trip, separation/tamper/truncation, byte-identical `cannot_open`, normalisation tables, rotation/rewrap, auth no-crypto, fail-closed batch, limits, startup, performance, Docker/compose, and whole-suite log/error leak test. |
| XV. Audio is relayed, never interpreted | N/A | Audio relay unchanged; the vault does not touch audio. |
| XVI. Keys are separated by caller, tenant and field | PASS | D2, D6, D7, D9: namespace/tenant in wrap AAD, namespace/tenant/field in seal AAD, namespace/field in HKDF token info, namespace from the authenticated caller; one indistinguishable `cannot_open` error (D15). |
| Non-Goals | PASS | No proxy auth or user-level authorization; no key storage including data keys; no SQL computation on encrypted values, no order-preserving/prefix/substring search, no KMS, no telemetry, no routing/caching/rate limiting. |

No CRITICAL/HIGH issues. Complexity Tracking is empty. The only approved expansion of
existing constraints is the new workspace member/binary (Principle XI) and caller
authentication on the vault (Principle X), both explicitly amended in the constitution.

**Post-design re-check (after Phase 1)**: all rows remain PASS; the D13–D20 contract and
data-model details below are consistent with the checks above.

## Project Structure

### Documentation (this feature)

```text
specs/006-field-vault/
├── spec.md
├── plan.md
├── research.md
├── data-model.md
├── quickstart.md
├── contracts/
│   ├── http.md
│   ├── crypto.md
│   └── cli.md
├── checklists/
│   ├── requirements.md
│   └── security.md
└── tasks.md
```

### Source Code (repository root)

```text
Cargo.toml                       # add vault to workspace members/default-members
vault/
├── Cargo.toml                   # package opp-vault; lib + bin opp-vault
├── src/
│   ├── lib.rs                   # public test surface, app state/start
│   ├── main.rs                  # CLI dispatch: serve or keygen
│   ├── config.rs                # OPP_VAULT_* parsing/validation
│   ├── keys.rs                  # master key source trait + env source
│   ├── crypto.rs                # AEAD, AAD, HKDF/HMAC, formats, normalisation
│   ├── auth.rs                  # bearer parsing, constant-time caller lookup
│   ├── request.rs               # strict JSON request validation
│   ├── error.rs                 # fixed errors and bodies
│   ├── logging.rs               # JSON log sink, request log, panic hook
│   ├── app.rs                   # router, handlers, auth/limit middleware, catch panic
│   └── keygen.rs                # keygen output and random generation
└── tests/
    ├── common/mod.rs            # generated keys, in-process server, test client, log capture
    ├── roundtrip.rs             # A3, order, randomised sealing, token:true
    ├── tokens.rs                # A6 normalisation table and separation
    ├── separation.rs            # A4/A5/A9 separation, tamper, truncation, fail closed
    ├── keys.rs                  # A7 rotation, rewrap, keygen
    ├── auth.rs                  # A8 authentication, no crypto work
    ├── limits.rs                # A11 limits and validation/404/405
    ├── startup.rs               # A13 bad configurations, warnings
    ├── logs_leak.rs             # A10 whole-suite leak and panic path
    └── perf.rs                  # A12 ignored release performance test
Dockerfile                       # copy vault/, build both binaries, copy both to runtime
docker-compose.yml               # vault on internal network, no published port
README.md                        # vault section (item 10), config table, rotation, claims
SECURITY.md                      # vault vulnerability scope
```

## Pinned Decisions

These decisions are binding for implementation. Anything not pinned here or in
[contracts/](contracts/) or [data-model.md](data-model.md) is a question for the owner,
not a choice for the implementer.

**D1. Workspace and binary.** Add `vault/` to the workspace `members` and
`default-members`. The new package is `opp-vault`, with a library target (`vault/src/lib.rs`)
and `[[bin]] name = "opp-vault"`, path `src/main.rs`. The vault does not depend on
`opp` or `opp-server` and imports none of the masking core. `server/Cargo.toml`,
`server/src/`, `src/`, `tests/`, and `x-opp` are untouched; `cargo tree -p opp-server`
must remain identical. `opp` (proxy) behaviour and all existing tests remain unchanged.

**D2. Two-level keys.** A master key is 32 bytes loaded from configuration. A tenant data
key is 32 bytes generated with OS randomness (`getrandom`) by a `keys` request. The vault
wraps the data key under the active master key and returns the wrapped text; the caller
stores it and sends it with every request. `rewrap` unwraps with any loaded master key
and wraps the same 32-byte data key under the active master key. The vault stores no
tenant, data key, wrapped key, ciphertext or token. `keys` called twice returns two
different data keys (the caller chooses which one to keep). `rewrap` never returns the
plaintext data key and never changes it.

**D3. Configuration and master key source.** Read only these variables, with the
defaults and validation rules in [contracts/http.md](contracts/http.md):

| Variable | Default | Required |
|---|---|---|
| `OPP_VAULT_BIND` | `127.0.0.1:8090` | no |
| `OPP_VAULT_MASTER_KEYS` | — | yes, at least one `kid:base64` |
| `OPP_VAULT_ACTIVE_KID` | — | yes, one of the loaded kids |
| `OPP_VAULT_CALLERS` | — | yes, at least one `name:sha256hex` |
| `OPP_VAULT_MAX_ITEMS` | `2000` | no |
| `OPP_VAULT_MAX_VALUE_BYTES` | `65536` | no |
| `OPP_VAULT_MAX_BODY_BYTES` | `8388608` | no |
| `OPP_VAULT_LOG_LEVEL` | `info` | no |

`OPP_VAULT_MASTER_KEYS` is a comma-separated list of `kid:base64`; each key is standard
base64 that decodes to exactly 32 bytes; `kid` matches `[A-Za-z0-9_-]{1,32}`; kids are
unique. `OPP_VAULT_CALLERS` is comma-separated `name:sha256hex`; names match
`[a-z0-9-]{1,32}` and are unique; hashes are exactly 64 lowercase hex characters, decode
to 32 bytes, and are unique (one credential cannot map to two namespaces). Several master
keys may be loaded so rotation needs no downtime; `OPP_VAULT_ACTIVE_KID` selects the key
for new wraps and must be loaded. Empty entries, missing required variables, wrong key
size, repeated kids/names/hashes, malformed base64/hex and an unloaded active kid fail
startup with exit code 2 and one fixed stderr message that names the variable/rule and
never the value or secret. A non-loopback bind logs one fixed warning and continues
(clarified in section 10); it is not refused. `keygen` does not read server configuration
and writes only the stdout format in [contracts/cli.md](contracts/cli.md). `OPP_VAULT_LOG_LEVEL`
accepts `error`, `warn`, `info` (the proxy levels); `RUST_LOG` and non-`OPP_VAULT_`
variables are ignored.

**D4. Key source trait.** The key source sits behind one small trait in
`vault/src/keys.rs`:
`MasterKeySource: Send + Sync { fn active_kid(&self) -> &str; fn master_key(&self, kid: &str) -> Option<&MasterKey>; }`.
`MasterKey` owns a `Zeroizing<[u8; 32]>`, has no `Clone`, `Debug`, `Display` or
`Serialize`, and exposes bytes only through a crate-private accessor. The only
implementation built now is the environment source; a later spec may add a cloud source
without changing handlers. Tests may implement the trait with an access-counting spy.

**D5. AEAD.** Use XChaCha20-Poly1305 (`chacha20poly1305`) for both master-key wrapping
and value sealing. Every wrap and every seal generates a fresh 24-byte nonce from
`getrandom`; no nonce is reused or derived from data. The 32-byte key is the master key
for wrapping and the tenant data key for sealing. A random-source failure is a fixed 500
`internal`; no partial result is returned. Both operations use the same AEAD construction,
separated by key type and associated data; the token uses HMAC, not the AEAD.

**D6. Associated data.** Every operation binds its context with a length-prefixed
encoding: each part is `u32` big-endian byte length followed by the UTF-8 bytes, and
parts are concatenated in order with no separator. Wrapped key AAD:
`lp(namespace) || lp(tenant)`. Sealed value AAD: `lp(namespace) || lp(tenant) || lp(field)`.
`namespace` is always the authenticated caller's configured name. There is no ambiguity
between parts and no way to move a wrapped key or ciphertext to another namespace,
tenant or field without the AEAD check failing.

**D7. Search token.** Derive a per-namespace/field key with HKDF-SHA256:
`ikm = tenant data key` (32 bytes), `salt = None` (RFC 5869 zero-length salt, as
`hkdf::Hkdf::<Sha256>::new(None, data_key)`), `info = b"opp-token" || lp(namespace) || lp(field)`,
output 32 bytes. Compute `HMAC-SHA256(key, normalised_value_utf8)` and output the full
32-byte MAC as `oppt1.<base64url>` (43 characters, unpadded). The token is deterministic
for the same namespace, tenant, field and normalised value, and changes when any one of
those four changes (tenant changes the wrapped data key; wrong tenant cannot unwrap the
wrapped key at all). `normalize` is applied only to the token input and never to a sealed
value. The HKDF key and HMAC state containing secret material are zeroized.

**D8. Versioned text formats.** [contracts/crypto.md](contracts/crypto.md) is normative:
wrapped key `oppk1.<kid>.<base64url>` with payload `nonce (24) || ciphertext (32-byte
data key + 16-byte tag)` = 72 bytes; ciphertext `opp1.<base64url>` with payload
`nonce (24) || ciphertext (value bytes + 16-byte tag)`, minimum 40 bytes; token
`oppt1.<base64url>` with a 32-byte MAC. Base64url is RFC 4648 URL-safe, no padding;
decoding is strict (padding, invalid characters and wrong decoded lengths fail).
Unknown version prefixes, unknown `kid`s, bad base64url, wrong lengths and all
unwrap/open failures are 422 `cannot_open`; success is always HTTP 200.

**D9. Authentication and namespace.** Every endpoint except `GET /healthz` requires
`Authorization: Bearer <token>` with the exact scheme `Bearer`, one ASCII space, and a
non-empty token with no ASCII whitespace/control bytes. The vault hashes the token with
SHA-256 and compares the 32-byte digest against every configured `Caller.token_hash`
using `subtle` constant-time equality, visiting all callers so the match position does
not shorten the comparison. If no caller matches, return 401 `unauthorized` without
reading or parsing the body and without touching master keys, data keys, AEAD, HKDF or
HMAC; this is verified with the D4 key-source spy. Caller names are unique and hashes
are unique, so one token maps to one namespace. The configured caller name is the only
namespace; a `namespace` field in a body is an unknown key (400 `invalid_request`).
The Authorization header, bearer token and caller hash are never logged. `/healthz`
requires no credential and returns exactly `{"status":"ok"}`.

**D10. Batch and fail closed.** A batch request has one tenant, one wrapped key and
1 to `OPP_VAULT_MAX_ITEMS` items; items are processed in order and the response items
are in the same order. Request processing order is:
(1) route/method, (2) authenticate protected endpoints, (3) read the body under
`OPP_VAULT_MAX_BODY_BYTES`, (4) strict JSON parse, (5) complete structural validation of
every field and every item, (6) cryptographic work. Structural validation includes
unknown keys, types, missing fields, tenant/field syntax, value byte length, `normalize`
enum, `token` boolean and batch cardinality, all returning 400 `invalid_request` before
any crypto. After validation, a batch unwraps the wrapped key once and processes every
item; the first cryptographic failure returns one fixed 422 `cannot_open` body with the
1-based `item` index (1 if unwrap itself fails, because every item would fail) and
discards all results. `keys` and `rewrap` are not batches; `rewrap` errors have no `item`.
No response ever contains a partial item array on error. `seal` with `token: true`
returns both fields per item; `token: false`/omitted returns only `ciphertext`;
`normalize` omitted defaults to `none`.

**D11. Statelessness and zeroization.** No database, file writes, cache, static secret
cache or cross-request memory. The only long-lived secrets are master keys loaded at
start (held in zeroizing storage behind D4). A data key is unwrapped per request and kept
in a `Zeroizing` value for the request scope; no unwrapped data-key cache exists. Derived
token keys, normalized token input, seal input copies, decoded wrapped/ciphertext
payloads and open output copies are held in zeroizing buffers and wiped on drop; secret
types have manual `Debug` that prints no key material. JSON/HTTP framework buffers and
the socket write buffer are outside the vault's control and are freed rather than wiped;
the README's honest claims say so where relevant. Request id and logs never contain
secret buffers.

**D12. Dependencies.** Runtime dependencies of `opp-vault` are exactly: `axum` 0.8 (HTTP
router/server), `tokio` 1 (runtime/net, features `rt-multi-thread`, `macros`, `net`,
`signal`, `time`), `serde` 1 / `serde_json` 1 (JSON), `tracing` 0.1 (filtered structured
logging), `zeroize` 1 (wiping keys/plain values), `getrandom` 0.4 (OS randomness),
`futures-util` 0.3 default-features false (panic-catching future boundary), and the six
new crates in the justification table: `chacha20poly1305` 0.10, `hmac` 0.12, `sha2` 0.10,
`hkdf` 0.12, `subtle` 2, `base64` 0.23. `reqwest` 0.13 is a dev-dependency only for
tests (already in the workspace tree); no runtime HTTP client is added to the vault. No
OpenSSL, no other runtime crate, no new dependency on `opp-server`, and `src/` keeps its
lints and dependencies unchanged. The vault crate sets `[lints.rust] unsafe_code =
"forbid"`.

**D13. HTTP contract.** [contracts/http.md](contracts/http.md) is normative for routes,
methods, JSON shapes, validation, statuses, fixed codes/messages, headers, configuration
validation messages, health, 404/405 fallbacks and limits. All success responses are
200 with compact JSON and `Content-Type: application/json`; request `Content-Type` is not
required to parse JSON. Unknown keys at any request-object level are 400
`invalid_request`; malformed JSON and invalid UTF-8 are 400 `invalid_request`; a body
over `OPP_VAULT_MAX_BODY_BYTES` is 413 `too_large` before parsing. Values, keys,
ciphertexts, tokens, wrapped keys and caller identities are never echoed in errors.
Error shape is exactly `{"error":{"code":...,"message":...}}` plus `"item"` only for
batch `cannot_open` (1-based first failing index). `rewrap` and non-batch errors have no
`item`. Fixed messages are: `invalid_request` = "request is invalid"; `unauthorized` =
"caller is not authorized"; `too_large` = "request body exceeds the configured limit";
`cannot_open` = "value cannot be opened"; `internal` = "internal error"; `not_found` =
"no such endpoint"; `method_not_allowed` = "method not allowed for this endpoint".
Unknown paths/methods return 404/405 in the same shape without auth or crypto.

**D14. Normalisation.** `normalize` values are exactly `none`, `trim`, `lower`, `digits`
and `alnum_upper`; missing defaults to `none`; any other value or non-string type is 400
`invalid_request`. The exact table is in [contracts/crypto.md](contracts/crypto.md):
`none` no change; `trim` removes leading/trailing Unicode whitespace (Rust
`str::trim`); `lower` trims then applies Unicode lowercase (`str::to_lowercase`);
`digits` keeps ASCII `0`-`9` only; `alnum_upper` keeps ASCII letters and digits and
uppercases ASCII letters. Non-ASCII letters, accents, punctuation and whitespace are
dropped by `digits`/`alnum_upper`. The sealed/opened value is never normalised.

**D15. Errors and indistinguishable failures.** All unwrap/open failures (wrong tenant,
wrong field, wrong namespace, another tenant's wrapped key, tampered ciphertext,
truncated ciphertext, unknown `kid`, unknown version prefix, bad base64url, wrong
payload length, invalid UTF-8 after decrypt) return the same status 422, code
`cannot_open` and fixed message. For batch endpoints the body is byte-identical apart
from the `item` number (1-based); for `rewrap` (not a batch) all `cannot_open` bodies are
byte-identical with no `item`. Internal failures (RNG failure, catch panic, unexpected
error) return 500 `internal` with the fixed message and no partial result. Neither the
error body nor a log line ever echoes input. Error bodies are serialized in one place so
the identical-body property is testable.

**D16. Logging and panics.** Each request produces exactly one compact JSON line on
stdout with only these keys and presence rules: `id` (16 lowercase hex; zeros fallback if
RNG fails), `endpoint` (`keys`, `keys/rewrap`, `seal`, `open`, `token`, `healthz`, or
`unknown`), `caller` (authenticated caller name, absent otherwise), `tenant` (only after
a valid tenant was parsed), `fields` (array of distinct field labels in first-appearance
order, only after a valid batch parse), `items` (item count when a batch's items array was
parsed), `req_bytes` (bytes read; declared Content-Length when present for an unread or
413 body, else 0), `res_bytes`, `ms`, `status`, `error` (fixed error code on error
responses only), and `kid` (the loaded master key kid actually used for wrap/unwrap;
absent otherwise). Startup emits one fixed line
`{"event":"startup","bind":"<addr>","log_level":"<level>"}`; a non-loopback bind emits
one fixed warning line whose message is pinned in [contracts/http.md](contracts/http.md).
Logs never contain a value, ciphertext, search token, wrapped key, master/data key,
caller token hash, Authorization header or bearer token. The custom `tracing` subscriber
accepts only the vault's own target, so library events never reach the sink; `RUST_LOG` is
ignored. A custom panic hook discards panic payloads and locations entirely (no stderr
payload or backtrace), and a catch-unwind middleware returns fixed 500 `internal` so the
only record is the request log line with status 500 and error code `internal`. This
applies at every configured level (`error`, `warn`, `info`). One test subscribes a
capturing sink at the most verbose level and exercises success, every error class, auth
failure and a caught panic.

**D17. CLI.** `opp-vault` with no subcommand runs the server. `opp-vault keygen` prints
exactly these four `key=value` lines to stdout and nothing else, with no configuration
required:

```text
OPP_VAULT_MASTER_KEYS=<kid>:<standard-base64-32-byte-key>
OPP_VAULT_ACTIVE_KID=<kid>
OPP_VAULT_CALLERS=<caller-name>:<sha256hex-of-token>
bearer_token=<base64url-32-byte-token>
```

The kid is 16 lowercase hex characters from 8 random bytes; the caller name is
`caller-` followed by 8 lowercase hex characters from 4 random bytes; the token is 32
random bytes base64url unpadded (43 characters); the hash is SHA-256 of the token string's
UTF-8 bytes, lowercase hex. Keygen never prints to stderr on success. Unknown
subcommands or arguments exit 2 with `opp-vault: usage: opp-vault [keygen]` on stderr,
and an RNG failure exits 1 with `opp-vault: keygen failed` on stderr (no partial line).
See [contracts/cli.md](contracts/cli.md).

**D18. Container and compose.** Extend the existing multi-stage `Dockerfile`: copy
`vault/` into the builder, build `cargo build --release --locked -p opp-server -p
opp-vault`, and copy both `/app/target/release/opp` and `/app/target/release/opp-vault`
to `/usr/local/bin/` in the distroless non-root runtime. Keep the existing default
`ENTRYPOINT ["/usr/local/bin/opp"]`, `USER 65532`, `OPP_BIND`/`OPP_LOG_LEVEL` defaults and
read-only compatibility; the vault binary is selected with
`--entrypoint /usr/local/bin/opp-vault` (or compose `entrypoint`). Add root
`docker-compose.yml` with one vault service that builds this image, sets
`entrypoint: ["/usr/local/bin/opp-vault"]`, `read_only: true`, `cap_drop: [ALL]`,
`no-new-privileges`, `OPP_VAULT_BIND=0.0.0.0:8090`, the three required vault secrets read
from host environment interpolation (`:?` errors, never hard-coded), joins an
`internal: true` network and has **no `ports:`** section. The proxy behaviour and default
image entrypoint are unchanged; no new image is built.

**D19. Documentation and honest claims.** Update README with a vault section (item 10):
what the vault is, that it is a separate binary/process with one data key per tenant, a
quickstart using `opp-vault keygen`, curl examples for all five endpoints (using shell
variables for generated tokens/keys, no real values), the full configuration table,
key-rotation steps, the private-network warning and the section 8 honest claims in plain
language (database/backup/direct-session protection; stolen caller credential; master key
plus database copy; unsealed values and amounts/dates left readable; token equality leak;
loss of every master key copy makes values unrecoverable; vault down means no sealed-field
read/write). Update the README status/top warning to mention the vault without weakening
the proxy's no-auth warning and update the proxy table if needed. SECURITY.md mentions the
vault: key/namespace/tenant/field separation bypass, authentication bypass, master/data
key or plaintext leaks in logs/errors/panics, rotation mistakes, and that the token
equality leak and master-key loss are accepted/documented behaviour rather than
vulnerabilities. Do not claim "your data never leaves" or equivalent.

**D20. Tests and acceptance mapping.** Every acceptance row has named tests in D20's table
below; tests are written before their implementation task (constitution XIV and the
repository's test-first convention). All fixtures use generated keys and obvious
placeholders such as `V-00000000` and `user@example.com`; no real key, token or personal
value appears in code, tests, fixtures, docs or logs. Integration tests use an in-process
router on `127.0.0.1:0` with a generated test key source; startup tests spawn the built
`opp-vault` binary; log tests capture the vault's emitted lines through an injectable
sink (never library logs); perf is a release-only ignored test.

| Acceptance row | Tests (planned paths/names) |
|---|---|
| A2 binary and dependency separation | `cargo tree -p opp-server` snapshot in `vault/tests/limits.rs`/CI command; workspace build; existing core/server test suite unchanged |
| A3 round trip | `vault/tests/roundtrip.rs`: `roundtrip_ascii_accented_emoji_empty_and_64k`, `sealing_twice_differs`, `items_preserve_order`, `seal_token_true_returns_both` |
| A4 separation | `vault/tests/separation.rs`: `wrong_tenant_field_namespace_other_tenant_key_fail`, `flipped_bit_and_truncated_fail`, `unknown_kid_and_bad_format_fail` |
| A5 indistinguishable errors | `vault/tests/separation.rs`: `cannot_open_bodies_differ_only_in_item` (and rewrap body identical) |
| A6 tokens and normalisation | `vault/tests/tokens.rs`: `token_is_deterministic_and_separates_all_four_inputs`, `normalize_table` covering `none`/`trim`/`lower`/`digits`/`alnum_upper` including `V-12.345.678` and `v12345678` |
| A7 rotation, rewrap and keygen | `vault/tests/keys.rs`: `old_kid_still_opens_while_loaded`, `rewrap_preserves_data_key`, `removing_old_kid_breaks_only_unrewrapped`, `keygen_stdout_format` |
| A8 authentication | `vault/tests/auth.rs`: `missing_wrong_scheme_unknown_token_401`, `auth_failure_does_no_crypto_work` (D4 spy count == 0), `healthz_needs_no_auth`, `namespace_comes_from_caller` |
| A9 fail closed | `vault/tests/separation.rs`: `batch_with_one_bad_item_returns_no_items` for open/seal/token |
| A10 leak test | `vault/tests/logs_leak.rs`: `logs_and_errors_never_contain_secret_material`, `caught_panic_is_fixed_500_without_payload` (exercising every endpoint, every error class, auth failures and a caught panic) |
| A11 limits | `vault/tests/limits.rs`: `item_count_bounds`, `value_size_bounds`, `body_size_413_before_parse`, `invalid_request_shapes`, `unknown_path_404_and_wrong_method_405` |
| A12 performance | `vault/tests/perf.rs`: `#[ignore] perf_seal_open_2000` (50 samples each, release, p95 < 150 ms, prints both) |
| A13 startup validation | `vault/tests/startup.rs`: one test per bad configuration, `non_loopback_warns_only` |
| A14 Docker and compose | `quickstart.md`/implementation verification: `docker build`, inspect two binaries/user, `docker compose config` shows internal network and no published port, hardened read-only run |
| A15 README and SECURITY | `quickstart.md` checklist; README vault section all five curl endpoints, keygen, rotation, config table, honest claims; SECURITY.md mentions vault |

**D21. Out of scope guard.** No cloud key service or customer-managed keys, no data-key
caching, no rate limiting, no prefix/substring search, no file/stream encryption, no
change to the masking proxy or core, no knowledge of a caller's schema, no telemetry, and
no real upstream calls. If an implementation task appears to need any of these or a
dependency outside D12, stop and ask the owner.

## Complexity Tracking

> No constitution violations or unjustified complexity. The new workspace member and
> binary are explicitly authorized by amended Principle XI; vault authentication is
> explicitly authorized by amended Principle X; cryptographic dependencies are justified
> in D12 above.

## Implementation phases (outline for tasks.md)

1. **Setup**: workspace member, crate skeleton, dependency manifest, test harness
   (generated keys, in-process server, capturing log sink).
2. **Foundational**: config + master key source trait, error bodies, crypto primitives
   (AAD, formats, normalize, AEAD, HKDF/HMAC), auth, logging/panic boundary, strict
   request validation; tests for each.
3. **US1 (P1)**: `keys` + `seal` + `open` happy paths and round trip, order, random
   sealing, `token: true`; no proxy changes.
4. **US2 (P1)**: `token` endpoint and normalization table, deterministic/separation.
5. **US3 (P1)**: separation/tamper/truncation/indistinguishable errors/fail-closed batch.
6. **US4 (P2)**: rotation/rewrap, keygen, caller authentication and namespace binding.
7. **US5 (P3)**: limits/startup/log leak/panic/performance/Docker/compose/README/SECURITY
   and final workspace checks.
