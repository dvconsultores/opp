# Feature Specification: Field vault

**Feature Branch**: `006-field-vault`

**Created**: 2026-12-22

**Status**: Draft

**Input**: User description: "006 — Field vault: seal, open and search token. Add a separate `opp-vault` binary that encrypts, decrypts and tokenises single values for a calling backend, with one data key per tenant. The masking proxy and the vault share a repository and principles, not a process. Stop after analyze until the owner authorizes implementation."

## Clarifications

### Session 2026-12-22

- Q: One image with two binaries, or two images? → A: One image with two binaries; the
  existing proxy entrypoint stays the default and the vault entrypoint is chosen per
  command (`--entrypoint` or compose `entrypoint`).
- Q: Should `seal` accept `token: true` to return both in one call? → A: Yes; when
  `token` is true the response item carries both `ciphertext` and `token`. The token is
  derived from the same request's data key and is never stored or cached by the vault.
- Q: Should the vault refuse to start when `OPP_VAULT_BIND` is a public address, or only
  warn? → A: Warn only, like the proxy. The default bind is loopback and every example
  keeps the vault on an internal network with no published port.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Seal and open values per tenant (Priority: P1)

A calling backend has a value it must protect at rest in its own database. It holds a
wrapped data key for the tenant, sends the wrapped key, the tenant, a field label and the
value to the vault, and stores the returned ciphertext. Later it sends the same tenant,
wrapped key, field label and ciphertext to the vault and receives the exact original
value. The vault is generic: it knows nothing about payroll, which fields exist, or the
caller's schema.

**Why this priority**: this is the product's core value: a tenant-scoped field can be
encrypted before it is stored and recovered exactly when it is read.

**Independent Test**: generate a tenant key, seal a set of values, open each ciphertext
with the same tenant, wrapped key and field, and compare byte-for-byte with the input.
This works without the proxy and without any caller schema.

**Acceptance Scenarios**:

1. **Given** a configured vault and a wrapped tenant key, **When** the caller seals
   ASCII, accented text, emoji, an empty string and a 64 KB value, **Then** every
   ciphertext opens back to the exact same UTF-8 bytes.
2. **Given** one value, **When** the caller seals it twice through the same wrapped key
   and field, **Then** the two ciphertexts differ.
3. **Given** a batch of several values with different field labels, **When** the caller
   seals or opens the batch, **Then** the response items are in the same order as the
   request items.
4. **Given** the caller asks `seal` to return a token as well, **When** the item has
   `token: true`, **Then** the response item contains both the ciphertext and the
   deterministic token for the same value and field.

---

### User Story 2 - Deterministic exact-match search tokens (Priority: P1)

A product keeps some personal identifiers encrypted but must still look one up exactly
and enforce uniqueness in the database. The caller sends a value with a tenant, wrapped
key and field label, chooses a normalisation mode, and gets a deterministic search token.
The same namespace, tenant, field and normalised value always produce the same token;
changing any one of those four things produces a different token.

**Why this priority**: exact-match lookup and uniqueness on some encrypted identifiers
are the reason a field vault is needed instead of plain encryption.

**Independent Test**: tokenise the same input repeatedly and compare tokens; vary the
namespace, tenant, field, value and normalisation one at a time and confirm the token
changes; run every `normalize` mode through a table of examples.

**Acceptance Scenarios**:

1. **Given** the same caller, tenant, field and normalised value, **When** the caller
   requests the token twice, **Then** both tokens are byte-identical.
2. **Given** two calls that differ only in namespace, tenant, field or normalised value,
   **When** each asks for a token, **Then** the tokens differ.
3. **Given** values `V-12.345.678` and `v12345678`, **When** both use normalisation
   `alnum_upper`, **Then** both produce the same token.
4. **Given** each of `none`, `trim`, `lower`, `digits` and `alnum_upper`, **When** the
   table-driven cases are run, **Then** the normalised input matches the specified rule
   and the sealed value is never normalised or altered.

---

### User Story 3 - Separation and indistinguishable failures (Priority: P1)

A ciphertext or token belongs to one caller namespace, one tenant and one field. Opening
with another tenant, another field, another caller's credential, another tenant's
wrapped key, a tampered ciphertext or a truncated ciphertext fails. Every failure looks
the same in the response except for the item index, and if any item in a batch fails the
whole request fails with no partial result.

**Why this priority**: separation is the security property that makes multi-tenant use
safe, and uniform failures avoid telling an attacker which part was wrong.

**Independent Test**: take a valid sealed value and attempt every wrong-context open;
compare the status, code, message and body shape; confirm that a single flipped bit or a
truncated ciphertext is rejected; send a batch with one bad item and confirm no item
results are returned.

**Acceptance Scenarios**:

1. **Given** a ciphertext for namespace A, tenant T, field F, **When** it is opened with
   another tenant, another field, another caller's credential or another tenant's wrapped
   key, **Then** the vault returns 422 `cannot_open`.
2. **Given** a valid ciphertext, **When** a single bit is flipped or the ciphertext is
   truncated, **Then** the vault returns 422 `cannot_open`.
3. **Given** different `cannot_open` causes in a batch, **When** the response bodies are
   compared, **Then** they are byte-identical apart from the `item` value.
4. **Given** a batch in which one item fails, **When** the request completes, **Then**
   the response is the fixed error object with no item results at all.

---

### User Story 4 - Tenant keys, rotation and authenticated callers (Priority: P2)

An operator configures one or more master keys and an active master key, and configures
named callers with bearer tokens. A caller asks the vault for a fresh wrapped tenant data
key, stores the wrapped form itself, and sends it with every request. When rotating,
several master keys can be loaded at once so old wrapped keys still open; the caller
rewraps a wrapped key under the active master key without changing the data key, and
values sealed before the rewrap still open afterwards. Every endpoint except `/healthz`
requires a valid caller credential.

**Why this priority**: multi-tenant data keys, credential-based namespaces and
zero-downtime rotation are required for production use and are part of the security
model.

**Independent Test**: generate keys, seal values, load a second master key and make it
active, rewrap a wrapped key, confirm old ciphertexts still open and old wrapped keys
still open while the old key is loaded, then remove the old master key and confirm only
not-yet-rewrapped keys fail. Send requests with no credential, a wrong scheme and an
unknown token and confirm 401 with no cryptographic work; request `/healthz` without a
credential and confirm 200.

**Acceptance Scenarios**:

1. **Given** a tenant with no wrapped key, **When** the caller calls
   `POST /v1/vault/keys` with that tenant, **Then** the vault returns a wrapped key in
   `oppk1.<kid>.<base64url>` format under the active master key and stores nothing.
2. **Given** a wrapped key under the old child and two loaded master keys, **When** the
   caller calls `POST /v1/vault/keys/rewrap`, **Then** the response has a wrapped key
   under the active kid and the same kid that opens previously sealed values after the
   data key is unwrapped.
3. **Given** the old master key has been removed, **When** a caller sends a wrapped key
   that still names the old kid, **Then** the vault returns 422 `cannot_open`; rewrapped
   keys and their sealed values still work.
4. **Given** no `Authorization` header, a wrong scheme, or an unknown token, **When** any
   vault endpoint except `/healthz` is called, **Then** the vault returns 401
   `unauthorized` and performs no cryptographic work.
5. **Given** a valid bearer token, **When** a request is made, **Then** the caller's
   configured name is its namespace and the request body cannot choose a different
   namespace.

---

### User Story 5 - Safe operation, limits, logging and documentation (Priority: P3)

An operator runs the vault on a private network with a non-default loopback or internal
bind, hard limits, no secret leakage in logs or errors, strict startup validation, a
distroless non-root read-only container on an internal compose network with no published
port, and documentation that states honestly what the vault protects and what it does
not.

**Why this priority**: the vault holds keys and plaintext values; operational mistakes
must fail closed, never leak secrets, and be documented honestly.

**Independent Test**: start the vault with each bad configuration and confirm a non-zero
exit with a message that contains no secret; send batches at and over every limit and
check the status codes; run a leak test over logs and error bodies; run the performance
test for 2,000 short seal/open items; inspect the image and compose configuration; read
the README vault section and SECURITY.md.

**Acceptance Scenarios**:

1. **Given** a missing required variable, a key that is not 32 bytes, a repeated kid, an
   active kid not loaded, or no configured caller, **When** the vault starts, **Then**
   it exits non-zero with a fixed message that names the variable or rule and prints no
   secret.
2. **Given** a batch, **When** the item count is 0 or over `OPP_VAULT_MAX_ITEMS`, a value
   is over `OPP_VAULT_MAX_VALUE_BYTES`, or the body is over `OPP_VAULT_MAX_BODY_BYTES`,
   **Then** the vault returns the specified 400 or 413 error before any cryptographic
   work.
3. **Given** the vault runs at the most verbose log level and a panic is tested, **When**
   logs and error bodies are captured, **Then** none contains a value, ciphertext,
   token, wrapped key, master or data key, bearer token or `Authorization` header.
4. **Given** 2,000 short values sealed in one request and then opened, **When** timing is
   measured inside the process on the CI machine, **Then** the p95 of each operation is
   under 150 ms and the numbers are reported.
5. **Given** the container image and compose example, **When** inspected, **Then** both
   binaries are present in one non-root image that runs read-only, and the vault service
   is on an internal network with no published port.
6. **Given** the README and SECURITY.md, **When** read, **Then** the README has the
   vault section with `keygen`, curl examples for all five endpoints, the configuration
   table, rotation steps and the honest claims of section 8; SECURITY.md mentions the
   vault.

---

### Edge Cases

- An empty string is a valid value; it seals and opens as an empty string and has a
  defined token. A value of exactly `OPP_VAULT_MAX_VALUE_BYTES` is accepted; one byte
  over is 400 `invalid_request`.
- A batch of zero items and a batch over `OPP_VAULT_MAX_ITEMS` are 400
  `invalid_request`; a body over `OPP_VAULT_MAX_BODY_BYTES` is 413 `too_large` before
  JSON parsing.
- A request body cannot choose a namespace: `namespace` is never a request field and an
  unknown JSON key is 400 `invalid_request`. The namespace always comes from the
  authenticated caller.
- `normalize` applies only to token input, never to the sealed or opened value. Missing
  `normalize` defaults to `none`; missing `token` defaults to `false`.
- `cannot_open` covers every unwrap or open failure: wrong tenant, field or namespace,
  another tenant's wrapped key, tampering, truncation, unknown `kid`, unknown version
  prefix and any bad wrapped-key or ciphertext format. For batch endpoints `item` is the
  1-based index of the first failing item; `rewrap` has no `item`.
- A `rewrap` request unwraps with any loaded master key and wraps the same data key under
  the active master key. It never changes the data key and never returns the plaintext
  key.
- Removing a master key makes wrapped keys that name its `kid` fail with `cannot_open`;
  ciphertexts themselves carry no `kid` and still open once their data key is recovered
  through a valid wrapped key.
- `GET /healthz` returns exactly `{"status":"ok"}`, needs no authentication and reveals
  nothing else.
- Unknown paths and wrong methods answer 404 `not_found` and 405 `method_not_allowed` in
  the same fixed JSON error shape; they perform no cryptographic work.
- A malformed JSON body, wrong JSON types, missing required fields, bad tenant or field
  labels, unknown `normalize`, empty or oversized batch, and an oversized value are 400
  `invalid_request`; any returned 500 uses the fixed `internal` code and never returns
  partial results.
- Startup warnings for a non-loopback bind are logged but do not stop the vault; the
  default bind is `127.0.0.1:8090`. A public bind is warned about, not refused.
- The vault generates a new random 32-byte data key on every `POST /v1/vault/keys`
  request; the caller chooses which wrapped key to keep. The vault retains no tenants,
  keys, ciphertexts or tokens across requests.
- The vault does not store or cache data keys: the wrapped key sent with each request is
  the only source of the tenant data key, and unwrapped keys and plaintext values are
  zeroized when the request ends.
- Key material or a secret must never appear in a startup error, log line, panic output
  or response body, even when the request fails.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: The repository MUST gain a separate workspace member `vault/` producing a
  binary named `opp-vault`. The existing `opp` masking proxy binary, the masking core
  under `src/`, the `x-opp` contract and every existing test MUST remain unchanged; the
  `opp-server` package MUST gain no key-handling code and no new dependency.
- **FR-002**: The vault MUST expose `POST /v1/vault/keys`, `POST /v1/vault/keys/rewrap`,
  `POST /v1/vault/seal`, `POST /v1/vault/open`, `POST /v1/vault/token` and
  `GET /healthz`. All request and response bodies are JSON; `/healthz` returns exactly
  `{"status":"ok"}`. The namespace is never in a request body.
- **FR-003**: The vault MUST generate and wrap tenant data keys. A master key is 32
  bytes; a tenant data key is a fresh random 32 bytes. A wrapped key is protected with
  XChaCha20-Poly1305 using a fresh random 24-byte nonce and associated data binding the
  caller namespace and tenant; its text format is `oppk1.<kid>.<base64url>`. The vault
  MUST NOT store the data key or the wrapped key.
- **FR-004**: `seal` MUST validate the batch and seal each item's value with
  XChaCha20-Poly1305 using the tenant data key, a fresh random 24-byte nonce and
  associated data binding the caller namespace, tenant and field. The ciphertext format
  is `opp1.<base64url>`; sealing the same value twice MUST produce different
  ciphertexts. When an item has `token: true` the response item MUST also carry its
  deterministic token.
- **FR-005**: `open` MUST unwrap the tenant data key and decrypt each item using the
  associated data of FR-003/FR-004, return the exact UTF-8 value in the same item order,
  and reject any failure as 422 `cannot_open`. The sealed value MUST never be normalised.
- **FR-006**: `token` MUST derive a deterministic search token as HMAC-SHA256 over the
  normalised value, keyed by a data-key-derived key from HKDF-SHA256 with a
  domain-separated info string containing the namespace and field; the output is the
  full 32 bytes, encoded as `oppt1.<base64url>`. The token MUST be identical for the
  same namespace, tenant, field and normalised value and MUST differ when any one of
  those changes. The vault applies `normalize` only to the token input.
- **FR-007**: The supported `normalize` values are `none`, `trim`, `lower` (trim plus
  Unicode lowercase), `digits` (keep ASCII digits only) and `alnum_upper` (keep ASCII
  letters and digits, uppercase). Any other value, or a missing non-string value, is 400
  `invalid_request`. Omitted `normalize` defaults to `none`.
- **FR-008**: Every artifact MUST be self-describing and versioned: wrapped key
  `oppk1.<kid>.<base64url>`, ciphertext `opp1.<base64url>`, token
  `oppt1.<base64url>`. Unknown version prefixes, unknown `kid`s, bad base64url, wrong
  lengths and all decrypt/unwrap failures MUST be indistinguishable 422 `cannot_open`
  responses apart from the batch `item` index.
- **FR-009**: Keys MUST be separated by caller namespace, tenant and field: a ciphertext
  or token produced for one caller namespace, tenant and field MUST NOT open or match
  under another. A caller's configured name is its namespace and a request cannot choose
  or override it.
- **FR-010**: The vault MUST authenticate callers with `Authorization: Bearer <token>`.
  `OPP_VAULT_CALLERS` holds `name:sha256hex(token)` pairs; comparison MUST be
  constant-time over the SHA-256 digests. Every endpoint except `GET /healthz` MUST
  require a valid credential; a missing header, wrong scheme or unknown token MUST return
  401 `unauthorized` with no cryptographic work.
- **FR-011**: A request MUST be a batch of 1 to `OPP_VAULT_MAX_ITEMS` items for one
  tenant and one wrapped key. Each tenant and field must be 1 to 128 characters of
  `[A-Za-z0-9_.:-]`; each value is a UTF-8 string up to
  `OPP_VAULT_MAX_VALUE_BYTES` bytes, and the empty string is valid. A batch MUST fail
  closed: if any item fails cryptographically, the whole request returns the error and no
  item results are returned.
- **FR-012**: Limits MUST be enforced with fixed errors: an empty or oversized batch,
  an oversized value, malformed JSON, wrong types, missing required fields, bad
  tenant/field and unknown `normalize` are 400 `invalid_request`; a body over
  `OPP_VAULT_MAX_BODY_BYTES` is 413 `too_large` before parsing; any other failure is 500
  `internal` with nothing partial returned.
- **FR-013**: Error bodies MUST use the fixed shape
  `{"error": {"code", "message", "item"?}}`, with code from the contract and a fixed
  message that never echoes a value, key, ciphertext, token, wrapped key, field value or
  request identity. `cannot_open` bodies for different causes MUST be byte-identical
  except for `item`; batch `item` is the 1-based index of the first failing item and
  `rewrap` carries no `item`.
- **FR-014**: Configuration MUST come only from the specified `OPP_VAULT_` variables:
  `OPP_VAULT_BIND` (default `127.0.0.1:8090`), required `OPP_VAULT_MASTER_KEYS`,
  required `OPP_VAULT_ACTIVE_KID`, required `OPP_VAULT_CALLERS`,
  `OPP_VAULT_MAX_ITEMS` (default `2000`), `OPP_VAULT_MAX_VALUE_BYTES` (default `65536`),
  `OPP_VAULT_MAX_BODY_BYTES` (default `8388608`) and `OPP_VAULT_LOG_LEVEL` (default
  `info`). Startup MUST fail with a clear message and non-zero exit, printing no secret,
  when a required variable is missing or malformed, a master key is not exactly 32
  bytes, kids repeat, the active kid is not loaded, caller names or hashes repeat, or no
  caller is configured.
- **FR-015**: Master keys MUST be loaded from configuration at start. The key source MUST
  sit behind one small trait so a cloud key service can be added in a later spec; only
  the environment source is built now. Several master keys may be loaded so rotation
  needs no downtime; `rewrap` wraps the same data key under the active kid. A non-loopback
  bind MUST log a fixed warning but not refuse to start.
- **FR-016**: The vault MUST be stateless: no database, no disk writes, no cache, no
  unwrapped data-key cache and no cross-request memory. It stores no data keys,
  ciphertexts, tokens or tenants. Unwrapped keys and plain values MUST be zeroized when
  the request ends in buffers the vault owns; framework HTTP/JSON buffers and the
  socket write buffer are freed rather than wiped, and the documentation says so. The
  only long-lived secret is the master key read at start.
- **FR-017**: Logs at every level and panic output MUST contain only the allowed fields:
  request id, endpoint, caller name, tenant, distinct field labels, item count, body
  size, timing, status, error code and `kid` used, plus fixed startup and warning
  events. They MUST NEVER contain a value, ciphertext, token, wrapped key, master or data
  key, caller token hash, Authorization header or bearer token. Error bodies follow the
  same prohibition. The vault MUST suppress panic payloads and return 500 `internal` when
  a handler panic is caught.
- **FR-018**: The vault MUST not use OpenSSL or `unsafe` in its own code; its
  cryptographic dependencies MUST be `chacha20poly1305`, `hmac`, `sha2`, `hkdf`, `subtle`
  and `base64`, plus the already-approved `axum`, `tokio`, `serde`/`serde_json`,
  `zeroize`, `getrandom` and `tracing` families. The existing server dependency tree MUST
  remain unchanged. Each new cryptographic dependency MUST be justified in the plan.
- **FR-019**: The vault MUST provide an `opp-vault keygen` subcommand that prints a new
  `kid:base64` master-key pair, the matching active kid hint and a new caller token with
  its SHA-256 hash to stdout only; no secret may be logged elsewhere or printed on
  stderr on success.
- **FR-020**: The container image MUST carry both binaries in one non-root, read-only
  filesystem image, with the proxy entrypoint remaining the default; the compose example
  MUST run the vault on an internal network with no published port. No existing proxy
  behavior or image contract is weakened.
- **FR-021**: The README MUST add the vault section: what it is, a quickstart with
  `keygen`, curl examples for all five vault endpoints, the full vault configuration
  table, key rotation steps, and the honest claims of section 8 in plain language.
  SECURITY.md MUST mention the vault and what counts as a vulnerability in it.
- **FR-022**: The vault tests and verification checks MUST cover every acceptance row:
  build and dependency separation, round trip for ASCII, accented text, emoji, empty
  string and 64 KB, separation by namespace/tenant/field and tamper/truncation,
  byte-identical `cannot_open` bodies apart from `item`, deterministic tokens with
  table-driven normalisation tests, master-key rotation and rewrap, authentication
  failures with no cryptographic work, fail-closed batches with no partial result,
  limits, startup validation, 2,000-item seal/open performance at p95 under 150 ms
  inside the process, container/compose posture, and a whole-suite leak test over logs
  and errors.
- **FR-023**: A full-suite leak test MUST capture logs and error bodies and assert they
  contain no fixture value, ciphertext, token, wrapped key, master or data key, caller
  token hash, bearer token or Authorization header, at every log level and with panics
  included.
- **FR-024**: The vault MUST be generic: no payroll schema, field names, tenant lists or
  domain knowledge in the code, configuration or tests. All fixtures MUST use generated
  keys and obvious placeholders such as `V-00000000` and `user@example.com`; no real key,
  token or personal value may appear in code, tests, fixtures, documentation or logs.
- **FR-025**: An unknown path MUST answer 404 `not_found` and a wrong method on a known
  path MUST answer 405 `method_not_allowed` in the fixed JSON error shape, without
  performing cryptographic work; `/healthz` only accepts `GET`.

### Key Entities *(include if data involved)*

- **Master key**: 32-byte key identified by a `kid`; loaded from configuration at start,
  never stored by the vault, never logged or printed except by `keygen` to stdout.
- **Tenant data key**: fresh random 32-byte key per `keys` call or per tenant, wrapped by
  a master key; the caller stores the wrapped form and sends it with every request.
- **Wrapped key**: self-describing `oppk1.<kid>.<base64url>` text containing the wrapped
  32-byte data key; bound to namespace and tenant.
- **Ciphertext**: self-describing `opp1.<base64url>` text containing the encrypted value;
  bound to namespace, tenant and field; sealing is randomised.
- **Search token**: self-describing `oppt1.<base64url>` text containing the full 32-byte
  HMAC; deterministic for namespace, tenant, field and normalised value; equality leak is
  accepted and documented.
- **Caller**: configured name (the namespace) and SHA-256 hash of its bearer token;
  authenticated on every endpoint except `/healthz`.
- **Tenant and field labels**: validated identifiers (`Tenant`, `Field`) used in the
  associated data and token derivation; field labels may appear in logs, values never
  do.
- **Request/response batch**: ordered item arrays and the fixed error object; no partial
  results.
- **Configuration**: the eight `OPP_VAULT_` variables and their startup validation rules.
- **Log line**: JSON object with only the allowed fields; never a secret or payload.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001 (A2)**: `opp-vault` builds as its own binary; `cargo tree -p opp-server`
  shows no new dependency; all existing tests pass unchanged.
- **SC-002 (A3)**: 100% of round-trip cases (ASCII, accented text, emoji, empty string
  and a 64 KB value) open to the exact original UTF-8 bytes.
- **SC-003 (A4, A5)**: Every wrong-context, tampered, truncated, bad-format and
  unknown-kid open returns 422 `cannot_open`; all such response bodies are byte-identical
  apart from `item`, and a bad item in a batch returns no item results.
- **SC-004 (A6)**: Tokens are identical for the same namespace, tenant, field and
  normalised value, differ when any of the four changes, and all five `normalize` modes
  pass table-driven tests.
- **SC-005 (A7)**: With two master keys loaded, old-kid wrapped keys still open; `rewrap`
  returns an active-kid wrapped key that opens previously sealed values; removing the old
  kid breaks only keys not yet rewrapped.
- **SC-006 (A8)**: No credential, wrong scheme and unknown token all return 401
  `unauthorized` and perform no cryptographic work; `/healthz` needs no credential.
- **SC-007 (A9)**: A batch with one bad item returns an error and zero item results.
- **SC-008 (A10)**: Across the whole suite, captured logs and error bodies contain none of
  the forbidden values, tokens, ciphertexts, wrapped keys, keys, hashes or headers.
- **SC-009 (A11)**: Item count, value size and body size limits return the specified 400
  or 413 status codes.
- **SC-010 (A12)**: Sealing 2,000 short values in one request and opening them each
  measure under 150 ms at p95 inside the process on the CI machine; the numbers are
  reported.
- **SC-011 (A13)**: Each bad configuration in section 5 exits non-zero with a message
  that contains no secret.
- **SC-012 (A14)**: The image carries both binaries under non-root and read-only
  filesystem conditions; the compose example runs the vault on an internal network with
  no published port.
- **SC-013 (A15)**: README has the vault section with all required content and
  SECURITY.md mentions the vault.
- **SC-014 (A1)**: The constitution is at 2.0.0 with the approved amendments and a Sync
  Impact Report.

## Assumptions

- The owner authorized only the constitution amendment and planning artifacts in this
  turn; implementation waits for explicit owner authorization for 006.
- 001–005 remain the baseline. The masking proxy, masking core and `x-opp` contract are
  unchanged; the vault is a separate binary and process.
- The vault has no knowledge of any caller's database schema; the caller stores wrapped
  keys and ciphertexts and decides which fields to seal or tokenise.
- `keygen` is an operator aid: it generates a master key pair and one caller token with
  its hash. Operators may generate multiple callers by running it or by preparing
  `name:sha256hex` pairs themselves.
- Key management services, cloud key stores, customer-managed keys, caching, rate
  limiting, prefix/substring search, file or stream encryption and any change to the
  masking proxy are out of scope.
- The vault runs behind a reverse proxy on a private network; TLS termination and network
  access control are the deployment's job. The default bind is loopback, and it warns
  rather than refuses on a non-loopback bind.
- The single container image keeps the existing proxy entrypoint by default; the vault
  entrypoint is selected with `--entrypoint` or the compose `entrypoint` field.
- No real key, token or personal value is used in code, tests, fixtures, docs or logs;
  all test values are synthetic placeholders.
- Performance is measured in-process in a release build on the CI machine, following the
  existing ignored perf-test convention.
