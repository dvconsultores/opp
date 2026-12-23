# Research: Field vault

**Feature**: `006-field-vault` | **Date**: 2026-12-22

All decisions below are resolved into [plan.md](plan.md), [data-model.md](data-model.md)
and [contracts/](contracts/). No open clarification marker remains.

## R1. Separate binary and workspace member

- **Decision**: Add `vault/` as a new workspace member with package `opp-vault`, a library
  target and an `opp-vault` binary; the vault has no dependency on `opp` or `opp-server`.
- **Rationale**: D1 and amended Principle XI require a second binary in the same
  workspace. A separate package guarantees the existing masking core (`src/`) and the
  proxy binary gain no key-handling code and no new dependency. The proxy and vault share
  a repository and principles, not a process.
- **Alternatives rejected**: Adding vault routes to `opp-server` (would change the proxy
  process, its authentication posture and its dependency tree); a separate repository
  (violates the pinned workspace decision); an external crate for the vault logic
  (unnecessary).

## R2. Two-level key hierarchy and key source

- **Decision**: 32-byte master keys come from configuration; each `keys` request
  generates a fresh random 32-byte tenant data key and returns only its wrapped form;
  callers store the wrapped key and send it with every request; `rewrap` changes only
  the wrapping master key. Load one or more master keys and choose the active kid.
  Isolate the key source behind the small `MasterKeySource` trait and ship only the
  environment implementation.
- **Rationale**: D2–D4 and Principle VI. The vault remains stateless: it stores no data
  keys or tenants. Multiple loaded master keys make rotation zero-downtime; the caller
  controls which wrapped key to keep. The trait leaves room for a future cloud key
  service without forcing it into this spec (Non-Goals excludes a KMS now).
- **Alternatives rejected**: Storing wrapped data keys in the vault (violates
  statelessness and the Non-Goals); deriving data keys from tenant names (a compromised
  master key would expose all tenants and rotation would be harder); encrypting directly
  with the master key per tenant without a data-key layer (makes rotation re-encrypt
  every value instead of rewrapping one key); caching unwrapped data keys (explicitly out
  of scope, D11).

## R3. AEAD and nonces

- **Decision**: XChaCha20-Poly1305 for key wrapping and value sealing, with a fresh random
  24-byte nonce from `getrandom` per operation and a 16-byte tag. Random-source failure is
  500 `internal`.
- **Rationale**: D5. XChaCha20-Poly1305 is a standard AEAD with a large nonce, so random
  nonces have negligible collision risk without a stateful counter; it avoids the 96-bit
  nonce birthday constraints of AES-GCM in a stateless service. It is pure Rust in the
  RustCrypto crate and needs no OpenSSL. The AEAD authenticates ciphertext plus
  associated data, giving tamper detection and context binding in one primitive.
- **Alternatives rejected**: AES-GCM (12-byte nonce would need counter management or a
  smaller random-nonce safety margin, and a foreign/openssl implementation risks a
  dependency that D12 forbids); XSalsa20-Poly1305 (older construction); unauthenticated
  stream ciphers (no tamper detection); encrypt-then-MAC manually (more moving parts and
  a second key-management problem).

## R4. Associated-data encoding

- **Decision**: Length-prefixed UTF-8 parts, each prefixed by its `u32` big-endian byte
  length: wrapped key AAD = `lp(namespace) || lp(tenant)`; sealed value AAD =
  `lp(namespace) || lp(tenant) || lp(field)`. No extra separator.
- **Rationale**: D6 and Principle XVI. Length prefixes make concatenations unambiguous
  (for example `tenant="a"` + `field="bc"` cannot collide with `tenant="ab"` +
  `field="c"`), and the namespace comes only from the authenticated caller. Binding
  tenant and field into AAD means a ciphertext or wrapped key moved to another context
  fails authentication.
- **Alternatives rejected**: Simple `:`-separated strings (ambiguous if labels contain
  the separator); JSON serialization of parts (implementation-dependent ordering and
  whitespace); hashing the parts before using them as AAD (extra code and not needed).

## R5. Search-token derivation

- **Decision**: HKDF-SHA256 from the tenant data key with `salt = None` and
  `info = "opp-token" || lp(namespace) || lp(field)`, output 32 bytes, then
  `HMAC-SHA256(key, normalised_value_utf8)` returning the full 32-byte MAC as
  `oppt1.<base64url>`.
- **Rationale**: D7. A deterministic exact-match token must not reveal the value and
  must be separated by namespace and field. HKDF domain-separates the token key from the
  AEAD key and from other fields/namespaces without storing extra keys; HMAC-SHA256 is a
  standard PRF that resists offline guessing better than an unkeyed hash. The tenant is
  bound through the wrapped data key (a wrong tenant cannot unwrap the wrapped key).
  Returning all 256 bits avoids truncation collisions. The comparison of a token is by
  equality, so the accepted equality leak is documented (Principle XII).
- **Alternatives rejected**: Unkeyed SHA-256 of the value (vulnerable to offline
  dictionaries for low-entropy identifiers such as national IDs); using the AEAD key
  directly with HMAC (key reuse across primitives without domain separation); storing a
  per-field token key in the vault (stateful, out of scope); truncating the MAC (collision
  risk); encryption-based deterministic tokens (the caller needs only equality; AEAD with
  a synthetic nonce would have similar leakage and more complexity).

## R6. Versioned text formats and base64url

- **Decision**: `oppk1.<kid>.<base64url(24-byte nonce || 48-byte wrapped key)>`,
  `opp1.<base64url(24-byte nonce || ciphertext+tag)>`,
  `oppt1.<base64url(32-byte MAC)>`. RFC 4648 URL-safe base64 without padding; strict
  decoding; unknown version prefixes and bad formats fail as `cannot_open`.
- **Rationale**: D8. Prefixes make artifacts self-describing and leave room for future
  versions. Base64url is text-safe and compact; unpadded output avoids `=` in JSON/curl
  contexts. Strict length checks reject malformed input before key use. The kid is
  restricted to characters excluding `.` so `oppk1.<kid>.<payload>` has exactly three
  fields.
- **Alternatives rejected**: A single format for all artifacts (ambiguous and no version
  upgrade path); hex encoding (larger); base64url with padding (extra punctuation);
  storing the nonce separately in JSON (more request fields; the packed payload is
  self-contained).

## R7. Caller authentication and namespace binding

- **Decision**: `Authorization: Bearer <token>`; config stores `name:sha256hex(token)`;
  the vault hashes the presented token with SHA-256 and compares against all configured
  digests in constant time with `subtle`, selecting the caller only if exactly one
  matches. Caller names and token hashes are unique. Authentication runs before body
  reading/validation/crypto on every endpoint except `/healthz`.
- **Rationale**: D9 and amended Principle X. Comparing digests avoids keeping raw tokens
  in process memory and avoids timing leaks from direct string comparison. Visiting all
  configured callers avoids leaking the caller's position. The configured name is the
  namespace, which enforces Principle XVI and removes namespace spoofing from the request
  body. Rejecting duplicate hashes prevents one credential from having two namespaces.
  Running auth before body handling guarantees an unauthenticated request performs no
  cryptographic work (A8).
- **Alternatives rejected**: Comparing raw tokens with `==` (timing and configuration
  secret storage); choosing the namespace from the request body (spoofable); relying on
  a reverse proxy for authentication (amended Principle X explicitly requires vault
  caller authentication; reverse-proxy TLS/network control is additional defense);
  mTLS/JWT (more infrastructure and out of scope; tokens are pinned).

## R8. Fail-closed batches and indistinguishable errors

- **Decision**: Strict structural validation of the whole batch before any crypto; one
  wrapped key and one tenant per batch; 1 to `OPP_VAULT_MAX_ITEMS` items; process in
  order, and on the first cryptographic failure return fixed 422 `cannot_open` with the
  1-based failing `item` (1 when unwrap fails), discarding all results. Same status/code/
  message/body serialization for every unwrap/open failure. `rewrap` returns the same
  body with no `item`.
- **Rationale**: D10, D15 and US3/A5/A9. Fail-closed prevents partial plaintext from
  leaking when one item is bad. One fixed error shape prevents an attacker from learning
  whether a tenant, field, namespace, kid or ciphertext was wrong. Serializing all
  errors in one builder makes byte-identical bodies easy to test.
- **Alternatives rejected**: Per-item errors with results (leaks partial data and
  reveals which items succeeded); different codes/messages per cause (context oracle);
  unpacking/validating lazily per item (could perform crypto before discovering a later
  invalid request shape).

## R9. Statelessness and zeroization

- **Decision**: No cache and no persistent state. Data keys are unwrapped once per
  request inside a zeroizing scope; derived token keys, normalized inputs, decoded
  payloads and plaintext copies are zeroizing and wiped on drop. Master keys live in
  zeroizing storage for the process lifetime only. Framework HTTP/JSON buffers are freed
  but not wiped, and the README does not claim otherwise.
- **Rationale**: D11 and Principles VI/VII. The vault must not become a key store, and
  long-lived unwrapped data keys would turn one memory disclosure into many. The honest
  scope mirrors the proxy's existing acknowledgment about library buffers.
- **Alternatives rejected**: Caching data keys for speed (explicitly out of scope and a
  larger secret footprint); a keyring/daemon (adds state and deployment complexity);
  writing anything to disk (violates statelessness and the read-only container).

## R10. Logging and panic containment

- **Decision**: Hand-written single-target JSON logging (like the proxy), one request
  line with only the D16 allowlist, fixed startup/warning lines, a no-output panic hook
  and a catch-unwind middleware returning fixed 500 `internal`. No `Authorization`,
  tokens, values, ciphertexts, wrapped keys, keys, hashes or library log events reach
  the sink.
- **Rationale**: D16, Principle VII and A10. A narrow allowlist and target filter mean
  third-party library logs cannot accidentally carry payloads. Panic payloads can include
  formatted values; suppressing them and returning a fixed error prevents a panic from
  becoming a leak. The catch boundary satisfies the "anything else → 500 internal"
  requirement without returning partial results.
- **Alternatives rejected**: Relying on the default Rust panic hook (prints the payload
  to stderr); using `tracing-subscriber` with `RUST_LOG` (library noise and external
  control); letting a handler panic drop the connection (no fixed 500 and weaker
  observability); logging request IDs and counts only from library targets (unfiltered
  library logs could leak).

## R11. Dependency choices

- **Decision**: D12 table in [plan.md](plan.md). RustCrypto crates for the primitives
  and `base64` for encoding, plus the existing approved web/runtime/logging/zeroizing
  families. No OpenSSL, no `unsafe` in the vault. Dev-only `reqwest` reuses the existing
  workspace tree for HTTP integration tests.
- **Rationale**: Constitution XI allows new runtime dependencies only with written
  justification; each is listed in the plan with its role and rejected alternatives.
  Using one coherent RustCrypto family reduces version/feature friction and avoids a C
  crypto toolchain in the image. `cargo tree -p opp-server` stays unchanged because only
  the new package's manifest changes.
- **Alternatives rejected**: OpenSSL bindings (forbidden by D12); a single monolithic
  crypto crate that hides primitives we need to pin; adding HTTP client runtime
  dependencies to the vault (it makes no outbound calls); adding any dependency to
  `opp-server`.

## R12. Keygen CLI

- **Decision**: `opp-vault keygen` prints four `key=value` lines to stdout: the
  `OPP_VAULT_MASTER_KEYS` pair, `OPP_VAULT_ACTIVE_KID`, `OPP_VAULT_CALLERS`, and the
  `bearer_token`. Kid/caller names are random hex; the master key is standard base64 of
  32 random bytes; the token is base64url of 32 random bytes and its SHA-256 hash is in
  the caller line. No config is read; errors are fixed stderr messages with no secret.
- **Rationale**: D17. The output can be copied straight into environment variables for
  the quickstart without a second tool, while the token itself is shown only once and
  never stored by the vault. No real secret is embedded in docs; the quickstart generates
  fresh values and keeps them in shell variables.
- **Alternatives rejected**: JSON output (more keystrokes for shell env); two commands
  (one for key, one for caller) requiring more state; writing a config file (violates
  env-only configuration and could leave secrets on disk); hard-coded names (collisions
  when run more than once).

## R13. Container and compose

- **Decision**: One image with both binaries, default proxy entrypoint preserved; vault
  selected with `--entrypoint /usr/local/bin/opp-vault`. Root `docker-compose.yml` with
  one vault service on an `internal: true` network and no published ports, read-only,
  all capabilities dropped, no-new-privileges, nonroot inherited from the base, and
  required secrets supplied via host environment interpolation.
- **Rationale**: D18, clarified section 10 default, Principle X and A14. Keeping the
  existing entrypoint avoids breaking the proxy image contract; the compose example
  demonstrates the internal-network posture and never publishes a vault port.
- **Alternatives rejected**: A second image (clarified default is one image); changing
  the default entrypoint to a dispatcher (would break the proxy quickstart and require a
  shell in distroless); publishing a loopback port in the compose example (the requirement
  says no published port); hard-coding secrets in compose (leak in the repository).

## R14. Documentation and honest claims

- **Decision**: README vault section (item 10) with what it is, `keygen` quickstart, curl
  examples for all five endpoints, config table, rotation steps and section 8 honest
  claims; SECURITY.md mentions vault-specific vulnerability classes and accepted
  behaviour.
- **Rationale**: D19, Principles XII/XIII. The vault changes the repository's public
  behaviour and adds authentication, so the existing "one binary, no authentication"
  wording must not remain unqualified. The honest claims are copied as plain-language
  bullets, including the equality leak and key loss.
- **Alternatives rejected**: Documentation only in `specs/` (README is the public
  deliverable by constitution); omitting the equality leak (dishonest); claiming the
  vault protects against a stolen caller credential or a master-key-plus-database
  attacker (false).

## R15. Open questions resolved

1. **One image or two?** One image with two binaries; the existing proxy entrypoint
   remains the default and the vault binary is selected with `--entrypoint` or compose
   `entrypoint` (R13).
2. **Does `seal` accept `token: true`?** Yes; the response item contains both
   `ciphertext` and `token` (D10).
3. **Refuse or warn on public bind?** Warn only; the default bind is
   `127.0.0.1:8090` and the compose example publishes no port (D3, R13).

## R16. Performance measurement

- **Decision**: `vault/tests/perf.rs`, `#[ignore]`, release-only. Build one batch of
  2,000 short values with one wrapped key, run 50 in-process seal requests and 50
  in-process open requests against the in-process router/service, sort elapsed times and
  assert the 95th percentile is under 150 ms for each; print both numbers with
  `--nocapture`.
- **Rationale**: A12 and the repository's existing perf-test convention (`#[ignore]`,
  `--release`, p95, printed numbers). Measuring in-process excludes socket/client noise
  and matches "measured inside the process". Fifty samples give a stable p95 index.
- **Alternatives rejected**: Wall-clock CI benchmark with an external client (network
  noise); debug-mode assertion (the threshold is for the CI machine's release build);
  adding a benchmark crate (new dependency, out of scope).
