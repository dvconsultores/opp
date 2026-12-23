# Quickstart validation: Field vault

**Feature**: `006-field-vault` | **Date**: 2026-12-22

A runnable validation guide for the planned vault. Use only generated keys and obvious
placeholders (`V-00000000`, `user@example.com`, tenant `acme`). Never put a real key,
token or personal value in a command, file or log. Do not save keygen output to disk.

## 1. Build and workspace checks

```bash
cargo build -p opp-vault --bin opp-vault
cargo test --workspace
cargo tree -p opp-server
cargo test -p opp-vault
```

Expected:

- `opp-vault` builds as its own binary; `cargo build` also still builds `opp`.
- All existing core and `opp-server` tests pass unchanged.
- `cargo tree -p opp-server` is unchanged (no vault crypto dependencies).
- No `unsafe` in `vault/`; clippy and fmt are clean (see section 8).

## 2. Generate configuration and start the vault

`keygen` prints four lines to stdout and reads no configuration. Keep the values in
shell variables; do not write them to a file:

```bash
eval "$(./target/debug/opp-vault keygen)"
export OPP_VAULT_MASTER_KEYS OPP_VAULT_ACTIVE_KID OPP_VAULT_CALLERS
export OPP_VAULT_BIND=127.0.0.1:8090
export OPP_VAULT_LOG_LEVEL=info
./target/debug/opp-vault
```

Expected:

- `keygen` prints exactly `OPP_VAULT_MASTER_KEYS=...`, `OPP_VAULT_ACTIVE_KID=...`,
  `OPP_VAULT_CALLERS=...`, `bearer_token=...` on stdout and nothing on stderr.
- The vault logs one startup JSON line on stdout and listens on `127.0.0.1:8090`.
- `curl -sS http://127.0.0.1:8090/healthz` prints exactly `{"status":"ok"}` with no
  credential.
- Without a credential, any `/v1/vault/...` request returns 401 `unauthorized`:
  `curl -i -sS -X POST http://127.0.0.1:8090/v1/vault/keys -H 'Content-Type: application/json' -d '{"tenant":"acme"}'`.

Use the generated `$bearer_token` as `<token>` below; `$wrapped_key` is generated in
step 3 and kept only in the shell.

## 3. All five endpoints with curl

All requests carry `-H "Authorization: Bearer $bearer_token"` and
`-H 'Content-Type: application/json'`. Generated values in this guide are placeholders.

### `POST /v1/vault/keys`

```bash
wrapped_key=$(curl -sS -X POST http://127.0.0.1:8090/v1/vault/keys \
  -H "Authorization: Bearer $bearer_token" -H 'Content-Type: application/json' \
  -d '{"tenant":"acme"}' \
  | python3 -c 'import json,sys; print(json.load(sys.stdin)["wrapped_key"])')
```

Response shape: `{"wrapped_key":"oppk1.<kid>.<base64url>"}`. Runner-up requests generate
different data keys; the caller stores the wrapped key it wants.

### `POST /v1/vault/seal`

```bash
sealed=$(curl -sS -X POST http://127.0.0.1:8090/v1/vault/seal \
  -H "Authorization: Bearer $bearer_token" -H 'Content-Type: application/json' \
  -d "{\"tenant\":\"acme\",\"wrapped_key\":\"$wrapped_key\",\"items\":[
       {\"field\":\"national_id\",\"value\":\"V-00000000\",\"token\":true,\"normalize\":\"alnum_upper\"},
       {\"field\":\"email\",\"value\":\"user@example.com\"}]}")
ciphertext=$(python3 -c 'import json,sys; print(json.load(sys.stdin)["items"][0]["ciphertext"])' <<<"$sealed")
```

Response shape:

```json
{"items":[
  {"ciphertext":"opp1.<base64url>","token":"oppt1.<base64url>"},
  {"ciphertext":"opp1.<base64url>"}
]}
```

The second item has no `token` (default `false`). Sealing the same value twice gives
different ciphertexts.

### `POST /v1/vault/keys/rewrap`

```bash
curl -sS -X POST http://127.0.0.1:8090/v1/vault/keys/rewrap \
  -H "Authorization: Bearer $bearer_token" -H 'Content-Type: application/json' \
  -d "{\"tenant\":\"acme\",\"wrapped_key\":\"$wrapped_key\"}"
```

Response shape: `{"wrapped_key":"oppk1.<active-kid>.<base64url>","kid":"<active-kid>"}`.
The data key is unchanged; values sealed before the rewrap still open with the rewrapped
key.

### `POST /v1/vault/open`

```bash
curl -sS -X POST http://127.0.0.1:8090/v1/vault/open \
  -H "Authorization: Bearer $bearer_token" -H 'Content-Type: application/json' \
  -d "{\"tenant\":\"acme\",\"wrapped_key\":\"$wrapped_key\",\"items\":[
       {\"field\":\"national_id\",\"ciphertext\":\"$ciphertext\"}]}"
```

Expected shape: `{"items":[{"value":"V-00000000"}]}`. An empty string value opens as
`{"value":""}`.

### `POST /v1/vault/token`

```bash
curl -sS -X POST http://127.0.0.1:8090/v1/vault/token \
  -H "Authorization: Bearer $bearer_token" -H 'Content-Type: application/json' \
  -d "{\"tenant\":\"acme\",\"wrapped_key\":\"$wrapped_key\",\"items\":[
       {\"field\":\"national_id\",\"value\":\"V-12.345.678\",\"normalize\":\"alnum_upper\"},
       {\"field\":\"national_id\",\"value\":\"v12345678\",\"normalize\":\"alnum_upper\"}]}"
```

Expected: both `token` values are identical (`oppt1.<base64url>`), because both
normalise to `V12345678`. Change the namespace, tenant, field or value and the token
changes.

### Failure checks

```bash
# wrong field: 422 cannot_open, no partial results (same body apart from item)
curl -sS -o /dev/null -w '%{http_code}\n' -X POST http://127.0.0.1:8090/v1/vault/open \
  -H "Authorization: Bearer $bearer_token" -H 'Content-Type: application/json' \
  -d "{\"tenant\":\"acme\",\"wrapped_key\":\"$wrapped_key\",\"items\":[{\"field\":\"email\",\"ciphertext\":\"$ciphertext\"}]}"
# unknown token: 401 before crypto
curl -sS -o /dev/null -w '%{http_code}\n' -X POST http://127.0.0.1:8090/v1/vault/keys \
  -H 'Authorization: Bearer not-a-valid-token' -H 'Content-Type: application/json' \
  -d '{"tenant":"acme"}'
```

## 4. Rotation validation (two master keys)

The keygen command can be run again to obtain a second master-key pair and a second
caller pair. Generate two values and combine the two `OPP_VAULT_MASTER_KEYS` entries,
making the second kid active:

1. Start with the first master key active; call `/v1/vault/keys` and `/v1/vault/seal`;
   keep the old wrapped key and ciphertext in shell variables.
2. Restart with both master-key entries loaded and the second kid active. `open` with the
   old wrapped key still succeeds; `rewrap` returns a wrapped key with the active kid;
   `open` with the rewrapped key returns the same value.
3. Restart with only the new master key loaded. The old wrapped key now returns 422
   `cannot_open`; the rewrapped key and its sealed values still work.

No secret is written to a file; run each server in the foreground and keep the old/new
values in shell variables, or use a local test harness with generated keys.

## 5. Limits and startup validation

Run with a small limit to test error codes (authenticated requests):

```bash
OPP_VAULT_MAX_ITEMS=1 OPP_VAULT_MAX_VALUE_BYTES=16 OPP_VAULT_MAX_BODY_BYTES=512 \
  ./target/debug/opp-vault
# 2 items -> 400 invalid_request; 17-byte value -> 400 invalid_request;
# body over 512 bytes -> 413 too_large; unknown normalize -> 400 invalid_request.
```

Each bad configuration exits non-zero with one fixed message on stderr containing no
secret. Examples to check (messages in `contracts/http.md`):

```bash
env -i ./target/debug/opp-vault                                  # missing master keys, exit 2
OPP_VAULT_MASTER_KEYS='kid1:not-32-bytes' \
  OPP_VAULT_ACTIVE_KID=kid1 OPP_VAULT_CALLERS='caller-1:00' \
  ./target/debug/opp-vault                                     # bad key/hash, exit 2, no value printed
OPP_VAULT_MASTER_KEYS='kid1:not-32-bytes' \
  OPP_VAULT_ACTIVE_KID=missing OPP_VAULT_CALLERS='caller-1:00' \
  ./target/debug/opp-vault                                     # active kid not loaded, exit 2
```

A non-loopback bind (for example `OPP_VAULT_BIND=0.0.0.0:8090`) warns and starts; it does
not refuse. `/healthz` still needs no credential.

## 6. Docker and compose validation

```bash
docker build -t opp:local .
docker run --rm --entrypoint /usr/local/bin/opp-vault opp:local keygen
docker create --name opp-check opp:local
docker export opp-check | tar -t | grep -E 'usr/local/bin/opp(-vault)?$'
docker rm opp-check
docker image inspect opp:local --format '{{.Config.User}} {{.Config.Entrypoint}}'
```

Expected:

- One image carries both `/usr/local/bin/opp` and `/usr/local/bin/opp-vault`, runs as
  non-root (uid 65532) and keeps the default proxy entrypoint `/usr/local/bin/opp`.
- `docker run --rm --read-only --cap-drop=ALL --security-opt=no-new-privileges
  --entrypoint /usr/local/bin/opp-vault ...` works with the vault env configuration.
- The compose example (`docker compose config`) shows the vault service on an
  `internal: true` network with **no published ports** and no secret hard-coded. It uses
  host environment interpolation for `OPP_VAULT_MASTER_KEYS`, `OPP_VAULT_ACTIVE_KID` and
  `OPP_VAULT_CALLERS`; the backend container joins the same internal network and reaches
  the vault by its service name on port 8090.

Do not publish the vault port in the compose example. The private-network warning
applies.

## 7. Required tests and performance

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --workspace
cargo test --release -p opp-vault --test perf -- --ignored --nocapture
cargo tree -p opp-server
```

Expected:

- Format, clippy and the whole workspace test suite pass; all existing tests remain
  unchanged.
- The ignored release perf test prints `p95 seal = ...` and `p95 open = ...` for 2,000
  short values in one request and asserts both are under 150 ms on the CI machine.
- The leak test captures logs and error bodies at info level and finds no value,
  ciphertext, token, wrapped key, master/data key, caller hash, bearer token or
  Authorization header, including on a caught panic.
- No real key, token or personal value appears in the repository, tests, fixtures, docs
  or logs.

## 8. Acceptance checklist

- [ ] A1 Constitution is 2.0.0 with the approved changes and Sync Impact Report.
- [ ] A2 `opp-vault` builds as its own binary; `cargo tree -p opp-server` unchanged; all
      existing tests pass unchanged.
- [ ] A3 Round trip is byte-exact for ASCII, accented text, emoji, empty string and 64 KB.
- [ ] A4 Wrong tenant, field, caller namespace, other tenant's wrapped key, flipped bit
      and truncated ciphertext return `cannot_open`.
- [ ] A5 All `cannot_open` bodies are byte-identical apart from `item`.
- [ ] A6 Tokens are deterministic and separated by namespace, tenant, field and value;
      all normalise modes pass table-driven tests (`V-12.345.678` and `v12345678` match
      under `alnum_upper`).
- [ ] A7 Two loaded master keys rotate/rewrap as specified; removing the old kid breaks
      only keys not yet rewrapped.
- [ ] A8 Missing header, wrong scheme and unknown token return 401 with no crypto work;
      `/healthz` needs no credential.
- [ ] A9 A batch with one bad item returns an error and no item results.
- [ ] A10 Whole-suite leak test finds no forbidden material in logs or error bodies.
- [ ] A11 Item count, value size and body size limits return 400/413 as specified.
- [ ] A12 2,000-item seal and open are each under 150 ms p95 on the CI machine and the
      numbers are reported.
- [ ] A13 Each bad configuration exits non-zero with a message containing no secret.
- [ ] A14 Image/compose posture as above: both binaries, non-root, read-only, internal
      network, no published vault port.
- [ ] A15 README vault section (what, keygen quickstart, five curl endpoints, config
      table, rotation, honest claims) and SECURITY.md mention the vault.
