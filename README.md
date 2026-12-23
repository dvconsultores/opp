# OPP (OpenPrivacyProxy)

> **Internal network only.** OPP performs no authentication and issues no tokens. Run it
> on a private network, reached only by trusted backends, behind a reverse proxy that
> handles TLS and access control. Do not expose it to the public internet.
>
> The repository also ships a separate binary, the [field vault](#field-vault)
> (`opp-vault`). The vault does authenticate its callers, and it too must run on a private
> network only.

## What OPP is

OPP is a small, stateless service that sits between a chat product and an
OpenAI-compatible AI API. The calling application tells OPP which values are sensitive,
OPP replaces them with typed placeholders before the request goes upstream, and it puts
the real values back in the response. OPP knows nothing about any specific domain: the
caller declares the entity types and the values on every request.

**Status.** OPP is a Rust core, one `opp` proxy binary, a distroless container image (spec
`004`), an audio transcription relay (spec `005`) and a field vault, the separate
`opp-vault` binary (spec `006`). The compose example with a local
Whisper service is deferred until requested. OPP is stateless and
memory-only: no database, no cache, no telemetry and no API key of its own. The masking
proxy performs no authentication; the vault authenticates its callers with bearer tokens.
Neither has rate limiting.

## Running the proxy

Build and start the binary (from the repository root):

```bash
cargo run -p opp-server --bin opp
```

It listens on `127.0.0.1:8080` by default and prints one JSON log line per request on
stdout, plus a startup line and, on a non-loopback bind, a warning that OPP must stay on a
private network. `GET /healthz` answers exactly `{"status":"ok"}`; unknown paths answer
404 and wrong methods answer 405.

Set the upstream with `OPP_UPSTREAM_BASE_URL`. OPP appends `/chat/completions` after
trimming a single trailing slash, so point it at the base, not the full endpoint: both
`https://api.deepseek.com` and `https://api.openai.com/v1` work. Only `OPP_` variables are
read; invalid values stop startup with exit code 2, and the message names the variable,
never the value.

| Variable | Default | Meaning |
|---|---|---|
| `OPP_UPSTREAM_BASE_URL` | `https://api.deepseek.com` | OpenAI-compatible base URL; `https` unless the host is internal |
| `OPP_BIND` | `127.0.0.1:8080` | listen address |
| `OPP_MAX_BODY_BYTES` | `1048576` | largest accepted request body |
| `OPP_MAX_UPSTREAM_BODY_BYTES` | `8388608` | largest accepted upstream reply |
| `OPP_UPSTREAM_TIMEOUT_SECS` | `120` | deadline for one upstream exchange |
| `OPP_STRICT_FIELDS` | `false` | reject undeclared data-block fields |
| `OPP_LOG_LEVEL` | `info` | `error`, `warn` or `info` |
| `OPP_TRANSCRIPTION_BASE_URL` | — (unset) | transcription upstream; unset → 503; https unless internal |
| `OPP_MAX_AUDIO_BYTES` | `26214400` | largest accepted audio request body (25 MiB) |
| `OPP_TRANSCRIPTION_TIMEOUT_SECS` | `300` | deadline for one transcription exchange |

On SIGTERM, OPP stops accepting connections, lets in-flight requests finish for at most
max(`OPP_UPSTREAM_TIMEOUT_SECS`, `OPP_TRANSCRIPTION_TIMEOUT_SECS`) plus 5 seconds, and
exits 0. Requests cut off by that deadline are not logged.

### Header rules

Only three headers go to the upstream: `Authorization` (the caller's value, unchanged, when
present), `Content-Type: application/json`, and `Accept` — the caller's value, or
`application/json` when the caller sent none. Everything else is dropped, including cookies
and forwarding headers.

Only `Content-Type` comes back from the upstream. Cookies, rate-limit headers, and the
upstream's `Server` and `Date` headers never reach the caller (the HTTP layer adds its own
`Date`).

Proxy environment variables are ignored: `HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY` and their
lowercase forms have no effect.

### Examples

For a runnable local example with a mock upstream, see
[examples/local-demo](examples/local-demo/README.md).

`curl`:

```bash
curl -sS http://127.0.0.1:8080/v1/chat/completions \
  -H 'Authorization: Bearer sk-...' \
  -H 'Content-Type: application/json' \
  --data @request.json
```

where `request.json` is the body shown in the next section.

Python:

```python
import requests

response = requests.post(
    "http://127.0.0.1:8080/v1/chat/completions",
    headers={"Authorization": "Bearer sk-..."},
    json=request_body,
    timeout=150,
)
print(response.json()["choices"][0]["message"]["content"])
```

Node:

```js
const response = await fetch("http://127.0.0.1:8080/v1/chat/completions", {
  method: "POST",
  headers: { "Content-Type": "application/json", "Authorization": "Bearer sk-..." },
  body: JSON.stringify(requestBody),
});
console.log((await response.json()).choices[0].message.content);
```

### Streaming

Send `"stream": true` in the request body exactly as with any OpenAI-compatible client.
OPP masks the whole request first, then relays the upstream's Server-Sent Events as they
arrive and restores placeholders inside `choices[].delta.content`,
`delta.reasoning_content`, `delta.refusal` and `delta.tool_calls[].function.arguments`
(values in streamed arguments are JSON-escaped). A placeholder split across events is
still restored: the caller sees the value once, in order. Held text is capped at 128
bytes per field, and the stream ends after `OPP_UPSTREAM_TIMEOUT_SECS` without a new
event or when one event exceeds `OPP_MAX_UPSTREAM_BODY_BYTES`; a stream that fails after
its first event simply ends (the log records 502 or 504).

A stream is complete when `[DONE]` arrives or when the upstream ends with every choice
finished; if the upstream ends with an unfinished choice, the stream still ends and the
log records 502. Held text is always flushed before the stream closes. An event whose
data is not JSON passes through unchanged, so placeholders inside it are not restored.
Two streaming limitations: non-JSON event data is not restored, and a placeholder whose
spacing exceeds the 128-byte hold-back cap is sent unrestored (nothing leaks).

### Voice (audio transcription)

`POST /v1/audio/transcriptions` accepts the OpenAI-compatible multipart request and relays
the audio to a separately configured transcription upstream. Point
`OPP_TRANSCRIPTION_BASE_URL` at any OpenAI-compatible transcription server; local examples
include [Speaches](https://github.com/speaches-ai/speaches) and whisper.cpp's server
(examples only). Speaches is OpenAI-compatible: point `OPP_TRANSCRIPTION_BASE_URL` at its
base including `/v1`. whisper.cpp's server defaults to `/inference`; start it with
`--inference-path /v1/audio/transcriptions` and point `OPP_TRANSCRIPTION_BASE_URL` at the
server's base ending in `/v1` (OPP appends `/audio/transcriptions`). Otherwise, check that
your server exposes the OpenAI path `/v1/audio/transcriptions`; set
`OPP_TRANSCRIPTION_BASE_URL` to the part before `/audio/transcriptions`. When the variable
is unset the endpoint answers 503 `transcription_not_configured` and nothing is sent; OPP
never falls back to the chat upstream.

The voice flow: the product sends the audio to OPP, receives the transcript, and sends the
transcript through the chat endpoint with its `x-opp` map, where it is masked like any
typed message. OPP does not chain the two calls. Send the transcription credential in
`X-OPP-Transcription-Authorization`; the caller's chat `Authorization` is never forwarded
to the transcription service, and OPP holds no keys.

Every form field is forwarded, including `prompt`, and none of it is masked: do not put
names in `prompt` when the provider is external. When the transcription host is external,
OPP logs one warning at startup and the audio — including any names spoken in it — reaches
that provider unmasked. Audio is protected only when the transcription server runs inside
your own network.

## Docker quickstart

The image is a multi-stage build: Rust builds the release binary, and the runtime is
distroless (nonroot, uid 65532) with the CA certificates the upstream TLS verifier needs.
It contains two binaries: `opp`, the default entrypoint, and `opp-vault`, the
[field vault](#field-vault), selected with `--entrypoint /usr/local/bin/opp-vault`.

```bash
docker build -t opp:local .
docker run -d --name opp-local \
  --read-only --cap-drop=ALL --security-opt=no-new-privileges \
  -p 127.0.0.1:8080:8080 \
  -e OPP_UPSTREAM_BASE_URL=https://api.deepseek.com \
  -e OPP_UPSTREAM_TIMEOUT_SECS=120 \
  opp:local
curl -sS http://127.0.0.1:8080/healthz
```

OPP listens on `0.0.0.0:8080` inside the container, so the non-loopback warning is
printed at startup: that is expected. Publish on loopback only, as above. The image has
no `HEALTHCHECK` (distroless has no shell or curl): probe `GET /healthz` from your
orchestrator instead.

The container writes nothing, so `--read-only` works, and no capabilities are needed.

## Publish the image

`./deploy.sh` builds the image and pushes it to Docker Hub as `$OPP_IMAGE`
(default `<DOCKER_USERNAME>/opp`) with the `latest` and `Cargo.toml` version tags:

```bash
cp .env.example .env    # fill in DOCKER_USERNAME and DOCKER_PASSWORD (gitignored)
./deploy.sh             # pushes :latest and :0.1.0
./deploy.sh --tag 0.1.1 # publishes an extra tag only
```

## Deployment

Run OPP on a private network, reached only by trusted backends, behind a reverse proxy
that terminates TLS and enforces access control. Never expose it to the public internet:
OPP has no authentication and issues no tokens.

One minimal reverse-proxy example (nginx) that keeps the backend private:

```nginx
server {
    listen 443 ssl;
    server_name opp.internal.example;

    # Terminate TLS here and authenticate the caller here.
    ssl_certificate     /etc/ssl/private/opp.crt;
    ssl_certificate_key /etc/ssl/private/opp.key;

    location /v1/chat/completions {
        auth_request /internal-auth;          # your access control
        proxy_read_timeout 300s;              # streams can be long
        proxy_buffering off;                  # do not hold Server-Sent Events
        proxy_set_header Authorization $http_authorization;
        proxy_pass http://127.0.0.1:8080;
    }
    location /v1/audio/transcriptions {
        auth_request /internal-auth;          # your access control
        client_max_body_size 25m;             # nginx's 1m default rejects real audio
        proxy_read_timeout 330s;              # longer than OPP_TRANSCRIPTION_TIMEOUT_SECS
        proxy_set_header X-OPP-Transcription-Authorization $http_x_opp_transcription_authorization;
        proxy_pass http://127.0.0.1:8080;
    }
    location = /healthz {
        proxy_pass http://127.0.0.1:8080/healthz;
    }
}
```

Keep OPP bound to loopback behind the proxy. The reverse proxy must not log the
`X-OPP-Transcription-Authorization` header; nginx's default access log does not, but a
custom log format might. See [SECURITY.md](SECURITY.md) for reporting vulnerabilities and
[CONTRIBUTING.md](CONTRIBUTING.md) for how to contribute.

## Before and after

The caller adds one object, `x-opp`, to an OpenAI Chat Completions request body. Every
value below is invented.

What the caller sends:

```json
{
  "model": "deepseek-chat",
  "messages": [
    {"role": "system", "content": "You are a payroll assistant."},
    {"role": "user", "content": "Summarize this for Ana Ruiz: {{opp:data:payroll}}"}
  ],
  "x-opp": {
    "entities": [
      {"type": "EMPLOYEE", "value": "Ana Ruiz"},
      {"type": "COMPANY", "value": "Lumen Foods"}
    ],
    "data": {
      "payroll": {
        "fields": {
          "name":        {"action": "mask", "type": "EMPLOYEE"},
          "employer":    {"action": "mask", "type": "COMPANY"},
          "salary":      {"action": "keep"},
          "period":      {"action": "keep"},
          "national_id": {"action": "drop"}
        },
        "rows": [
          {"name": "Ana Ruiz", "employer": "Lumen Foods", "salary": 5200,
           "period": "2026-11", "national_id": "X-000-TEST"}
        ]
      }
    }
  }
}
```

What the chat upstream receives (numbers are random on every request; these are one
possible outcome):

```json
{
  "model": "deepseek-chat",
  "messages": [
    {"role": "system", "content": "You are a payroll assistant."},
    {"role": "user", "content": "Summarize this for [EMPLOYEE_4821]: [{\"name\":\"[EMPLOYEE_4821]\",\"employer\":\"[COMPANY_907]\",\"salary\":5200,\"period\":\"2026-11\"}]"}
  ]
}
```

The `x-opp` object is not part of the upstream request. A data block that no marker
references is not sent.

## The `x-opp` map

`x-opp` is a JSON object with two optional keys, `entities` and `data`. Any other key is
rejected. Each request carries its own map, sent again with every turn of the conversation.

### Entities

| Field | Type | Required | Rule |
|-------|------|----------|------|
| `entities` | array | no | one entry per sensitive value |
| entity `type` | string | yes | `^[A-Z][A-Z0-9_]{0,31}$`, for example `EMPLOYEE` |
| entity `value` | string | yes | must not be empty or whitespace only |

The same value declared twice with the same type is one entity. The same value (ignoring
letter case) declared under two types is rejected.

### Data blocks

A data block is a named table of flat records. A message shows it with the marker
`{{opp:data:NAME}}`, which is replaced by the block rendered as a JSON list of records
with the remaining fields in their original order.

Markers are expanded only in strings of the request body (message text, tool-call
arguments and other string fields). A marker written inside a data block cell is plain
data and stays literal.

| Field | Type | Rule |
|-------|------|------|
| block name | object key | `^[A-Za-z0-9_-]{1,64}$` |
| `fields` | object | one rule per field name |
| `rows` | array | one object per record |
| row value | string, number, boolean or null | objects and arrays are rejected |

A field rule has an `action` and, only with `mask`, an optional `type` label:

| Action | Effect on the field |
|--------|---------------------|
| `mask` | value replaced by a placeholder of the rule's `type` (default `VALUE`) |
| `keep` | value sent as is (declared values inside it are still masked) |
| `drop` | field removed from every row |
| none declared | masked as `VALUE`; rejected as `undeclared_field` in strict mode |

A masked number or `true`/`false` is replaced by a placeholder in its cell only: it is
not matched against other text, so a kept `3400` keeps its digits. A masked string is
masked everywhere in the request. Identical values share one placeholder.

### Matching rules

- Matching is literal and ignores letter case. There are no word boundaries: a short
  value is also replaced inside longer words. Avoid values of one or two characters.
- Variants ("A. Ruiz") are separate values and receive separate placeholders.
- When values contain or overlap each other, the leftmost and then longest match is
  replaced first.
- The caller declares; OPP does not detect. A value the caller did not declare is not
  masked.
- A declared value that occurs inside a JSON property name of the request makes the
  request fail with `masking_failed`. Nothing is forwarded in that case.
- Content OPP cannot read as text (images, encoded files) is not masked.
- A declared value written with JSON escapes inside JSON nested more than four levels deep
  in a string is not masked; OPP detects it and rejects the request with `masking_failed`,
  so nothing is forwarded.

### Placeholders

`[TYPE_n]`, for example `[EMPLOYEE_4821]`. The same value receives the same placeholder
inside one request. Numbers are random on every request and are never derived from the
value, so a placeholder carries no information about what it replaces and cannot be used
to link two requests.

## Restoring the response

Placeholders of the request are replaced by the real values in every string under
`choices`, including tool-call arguments. Recognized forms of `[EMPLOYEE_4821]`:

| Form | Restored |
|------|----------|
| `[EMPLOYEE_4821]` | yes |
| `[employee_4821]` | yes |
| `EMPLOYEE_4821`, `employee_4821` | yes |
| `[EMPLOYEE 4821]`, `[ EMPLOYEE_4821 ]` | yes |
| `EMPLOYEE 4821` (no brackets, space) | no |
| `[EMPLOYEE_48210]`, `EMPLOYEE_4821x` | no (different token) |
| a placeholder that is not in this request's mapping | no, left untouched |

A request that restores a value containing quotes or line breaks into tool-call
arguments keeps those arguments well-formed.

## Errors

A rejected request produces an error body with a fixed code, a fixed message and, when
there is one, a numeric position such as `"block 1, field 3"`. Error text never contains a
value, a field name or message text.

```json
{"error": {"type": "opp_error", "code": "unknown_action",
           "message": "field action must be mask, keep or drop",
           "position": "block 1, field 3"}}
```

| Code | Status | Meaning |
|------|--------|---------|
| `invalid_map` | 400 | `x-opp` is not in the expected format |
| `unknown_action` | 400 | a field action is not mask, keep or drop |
| `invalid_type` | 400 | a type label does not match the rule |
| `empty_value` | 400 | an entity value is empty |
| `conflicting_entity` | 400 | one value is declared under two types |
| `invalid_field_value` | 400 | a row value is an object or an array |
| `unknown_block` | 400 | a marker names a block that is not declared |
| `undeclared_field` | 400 | strict mode met a field with no declared action |
| `masking_failed` | 500 | masking could not be completed; nothing was forwarded |
| `body_too_large` | 413 | request body exceeds the configured limit |
| `invalid_json` | 400 | request body is not valid JSON |
| `upstream_unreachable` | 502 | the upstream could not be reached |
| `upstream_timeout` | 504 | the upstream did not answer in time |
| `upstream_invalid_response` | 502 | the upstream reply is not valid JSON |
| `upstream_body_too_large` | 502 | the upstream reply exceeds the configured limit |
| `not_found` | 404 | no such endpoint |
| `method_not_allowed` | 405 | method not allowed for this endpoint |
| `transcription_not_configured` | 503 | audio transcription is not configured |
| `audio_too_large` | 413 | audio exceeds the configured limit |
| `invalid_audio_request` | 400 | audio requests must be multipart form-data with a boundary |

## What OPP protects and what it does not

OPP performs pseudonymization, not anonymization.

It protects the values the caller declares as sensitive: in every message of every role,
in tool-call arguments, in tool results, and in the fields of data blocks the caller marks
`mask`. It replaces them with typed placeholders that carry no information about the
value, and it restores them in the response. The placeholder mapping lives in memory for
one request and is wiped when it is dropped. Intermediate copies made while masking are
wiped where the library controls them; request and response buffers held by the HTTP and
JSON layers are freed but not wiped.

It does not protect:

- amounts, quantities, percentages and dates, which stay visible by design so the model
  can reason about them;
- patterns that reveal information by themselves, for example a single amount that
  identifies one person;
- values the caller did not declare;
- anything the caller sends around OPP, such as its own logs or its own copy of a value;
- content OPP cannot read as text, such as images or encoded files, and values written
  with JSON escapes inside text that is not itself valid JSON (for example a log line
  containing `\u00e9`);
- audio and its form fields. Audio sent to an external transcription service is not
  protected, and neither are the form fields (`prompt` included); they reach that provider
  unmasked. Audio is protected only when the transcription server runs inside your
  network.

## Field vault

> **Private network only.** The vault holds a master key and returns plain values to
> any caller with a valid credential. Run it on a private network, behind a reverse proxy
> that handles TLS and access control, and never expose it to the public internet. Its
> default bind is loopback and the compose example publishes no port.

### What it is

The field vault is a second binary, `opp-vault`, in the same repository and the same
container image as the proxy. It is a separate process: the masking proxy gains no key
handling and the vault never talks to an AI upstream. A backend uses it to protect single
values at rest in its own database:

- **seal** encrypts a value and returns a ciphertext (`opp1.…`) to store;
- **open** decrypts a ciphertext back to the exact original value;
- **token** returns a deterministic search token (`oppt1.…`) for exact-match lookup and
  uniqueness on a sealed field.

There is one data key per tenant. The vault generates it, wraps it under a master key and
hands back only the wrapped form (`oppk1.<kid>.…`); the calling backend stores that
wrapped key and sends it with every request. The vault itself stores nothing: no tenants,
no keys, no ciphertexts, no tokens, no cache. Its only long-lived secret is the master
key, read from configuration at start.

Every ciphertext and token is bound to three things: the caller (its configured name is
its *namespace*), the tenant and the field label. A value sealed for one of them does not
open, and its token does not match, under another. The vault is generic: tenants and
field labels are just labels chosen by the caller, and it knows nothing about any schema.

Ciphertexts and tokens are not placeholders. They are never sent to an AI upstream and the
masking proxy does not produce or read them.

### Quickstart

`opp-vault keygen` prints a new master key, a caller name with the hash of its token, and
the token itself. It reads no configuration. Keep the output in shell variables; do not
write it to a file.

```bash
cargo build -p opp-vault
eval "$(./target/debug/opp-vault keygen)"
export OPP_VAULT_MASTER_KEYS OPP_VAULT_ACTIVE_KID OPP_VAULT_CALLERS
./target/debug/opp-vault &
curl -sS http://127.0.0.1:8090/healthz        # {"status":"ok"}
```

`keygen` prints exactly four lines on stdout:

```text
OPP_VAULT_MASTER_KEYS=<kid>:<base64 of a new 32-byte key>
OPP_VAULT_ACTIVE_KID=<kid>
OPP_VAULT_CALLERS=<caller-name>:<sha256 hex of the token>
bearer_token=<the caller's token, shown once>
```

After the `eval`, `$bearer_token` holds the credential for the examples below. The vault
keeps only its SHA-256 hash. Before you use a master key for real data, store copies of
it somewhere safe and separate: see [what the vault does not protect](#what-the-vault-protects-and-what-it-does-not).

With Docker, the same image runs the vault when you choose its entrypoint:

```bash
docker run --rm --entrypoint /usr/local/bin/opp-vault opp:local keygen
docker compose up -d     # reads the three OPP_VAULT_ variables from your environment
```

The [`docker-compose.yml`](docker-compose.yml) example runs the vault read-only, with all
capabilities dropped, on an `internal` network with no published port. A backend reaches
it by joining that network and calling `http://vault:8090`.

### The five endpoints

Every endpoint except `GET /healthz` needs `Authorization: Bearer <token>`. Bodies are
JSON. `tenant` and `field` are 1 to 128 characters of `[A-Za-z0-9_.:-]`. A request never
names a namespace: it is always the authenticated caller.

**1. `POST /v1/vault/keys`** creates a data key for a tenant and returns it wrapped. Store
the wrapped key; the vault does not.

```bash
wrapped_key=$(curl -sS -X POST http://127.0.0.1:8090/v1/vault/keys \
  -H "Authorization: Bearer $bearer_token" -H 'Content-Type: application/json' \
  -d '{"tenant":"acme"}' \
  | python3 -c 'import json,sys; print(json.load(sys.stdin)["wrapped_key"])')
```

Response: `{"wrapped_key":"oppk1.<kid>.<base64url>"}`. Each call makes a different data
key, so call it once per tenant and keep the result.

**2. `POST /v1/vault/seal`** encrypts a batch of values. Add `"token": true` to get the
search token in the same call.

```bash
sealed=$(curl -sS -X POST http://127.0.0.1:8090/v1/vault/seal \
  -H "Authorization: Bearer $bearer_token" -H 'Content-Type: application/json' \
  -d "{\"tenant\":\"acme\",\"wrapped_key\":\"$wrapped_key\",\"items\":[
       {\"field\":\"national_id\",\"value\":\"V-00000000\",\"token\":true,\"normalize\":\"alnum_upper\"},
       {\"field\":\"email\",\"value\":\"user@example.com\"}]}")
ciphertext=$(python3 -c 'import json,sys; print(json.load(sys.stdin)["items"][0]["ciphertext"])' <<<"$sealed")
```

Response: `{"items":[{"ciphertext":"opp1.…","token":"oppt1.…"},{"ciphertext":"opp1.…"}]}`,
in request order. Sealing the same value twice gives two different ciphertexts.

**3. `POST /v1/vault/open`** decrypts a batch.

```bash
curl -sS -X POST http://127.0.0.1:8090/v1/vault/open \
  -H "Authorization: Bearer $bearer_token" -H 'Content-Type: application/json' \
  -d "{\"tenant\":\"acme\",\"wrapped_key\":\"$wrapped_key\",\"items\":[
       {\"field\":\"national_id\",\"ciphertext\":\"$ciphertext\"}]}"
```

Response: `{"items":[{"value":"V-00000000"}]}`. The value comes back byte for byte.

**4. `POST /v1/vault/token`** returns search tokens without sealing.

```bash
curl -sS -X POST http://127.0.0.1:8090/v1/vault/token \
  -H "Authorization: Bearer $bearer_token" -H 'Content-Type: application/json' \
  -d "{\"tenant\":\"acme\",\"wrapped_key\":\"$wrapped_key\",\"items\":[
       {\"field\":\"national_id\",\"value\":\"V-12.345.678\",\"normalize\":\"alnum_upper\"},
       {\"field\":\"national_id\",\"value\":\"v12345678\",\"normalize\":\"alnum_upper\"}]}"
```

Response: `{"items":[{"token":"oppt1.…"},{"token":"oppt1.…"}]}`. The two tokens here are
equal, because both inputs normalise to `V12345678`. Store the token in an indexed column
and compare it with `=`. `normalize` changes only the token input, never a sealed value:

| `normalize` | Rule |
|---|---|
| `none` (default) | the value as it is |
| `trim` | remove leading and trailing whitespace |
| `lower` | `trim`, then lowercase |
| `digits` | keep ASCII digits only |
| `alnum_upper` | keep ASCII letters and digits, uppercased |

**5. `POST /v1/vault/keys/rewrap`** wraps the same data key under the active master key.
It is the rotation step; it never changes or returns the data key itself.

```bash
curl -sS -X POST http://127.0.0.1:8090/v1/vault/keys/rewrap \
  -H "Authorization: Bearer $bearer_token" -H 'Content-Type: application/json' \
  -d "{\"tenant\":\"acme\",\"wrapped_key\":\"$wrapped_key\"}"
```

Response: `{"wrapped_key":"oppk1.<active-kid>.<base64url>","kid":"<active-kid>"}`.

**Errors.** Every error is `{"error":{"code":"…","message":"…"}}` with a fixed message
that never repeats what you sent.

| Status | Code | When |
|---|---|---|
| 400 | `invalid_request` | malformed JSON, unknown key, wrong type, bad tenant or field, unknown `normalize`, empty or oversized batch, oversized value |
| 401 | `unauthorized` | missing, malformed or unknown credential |
| 413 | `too_large` | body over `OPP_VAULT_MAX_BODY_BYTES` |
| 422 | `cannot_open` | the wrapped key or a ciphertext cannot be opened, for any reason |
| 500 | `internal` | anything else |
| 404 / 405 | `not_found` / `method_not_allowed` | unknown path / wrong method |

`cannot_open` looks the same whatever went wrong (wrong tenant, wrong field, another
caller's key, a tampered or truncated value, an unknown key id, a bad format). On `seal`,
`open` and `token` it adds `"item"`, the 1-based position of the first item that failed.
A batch is all or nothing: if one item fails, no result is returned for any item.

### Vault configuration

Only these variables are read. An invalid value stops startup with exit code 2 and a
message that names the variable and the rule, never the value.

| Variable | Default | Meaning |
|---|---|---|
| `OPP_VAULT_BIND` | `127.0.0.1:8090` | Listen address. A non-loopback address logs a warning and starts. |
| `OPP_VAULT_MASTER_KEYS` | required | Comma-separated `kid:base64`. Each key is 32 bytes in standard base64; each `kid` is 1 to 32 characters of `[A-Za-z0-9_-]` and unique. |
| `OPP_VAULT_ACTIVE_KID` | required | The `kid` that wraps new data keys. Must be one of the loaded keys. |
| `OPP_VAULT_CALLERS` | required | Comma-separated `name:sha256hex`. The name (1 to 32 characters of `[a-z0-9-]`) is the caller's namespace; the hash is the SHA-256 of its bearer token in lowercase hex. Names and hashes are unique. |
| `OPP_VAULT_MAX_ITEMS` | `2000` | Maximum items in one batch. |
| `OPP_VAULT_MAX_VALUE_BYTES` | `65536` | Maximum size of one value, in UTF-8 bytes. |
| `OPP_VAULT_MAX_BODY_BYTES` | `8388608` | Maximum request body, enforced before parsing. |
| `OPP_VAULT_LOG_LEVEL` | `info` | `error`, `warn` or `info`. |

The vault logs one JSON line per request with: request id, endpoint, caller name, tenant,
the distinct field labels, item count, sizes, timing, status, error code and the master
key id used. It never logs a value, a ciphertext, a token, a wrapped key, a key, a caller
token or its hash, or the `Authorization` header. Tenant names and field labels do appear
in logs, so do not put sensitive text in them.

### Rotating the master key

Rotation needs no downtime, because several master keys can be loaded at once.

1. Generate a new key (`opp-vault keygen`, use its `OPP_VAULT_MASTER_KEYS` line only) and
   store your copies of it.
2. Restart the vault with both keys in `OPP_VAULT_MASTER_KEYS` (`old-kid:…,new-kid:…`) and
   `OPP_VAULT_ACTIVE_KID` set to the new kid. Wrapped keys under the old kid keep working.
3. For every tenant, call `POST /v1/vault/keys/rewrap` with its stored wrapped key and
   store the returned one in its place. The data key does not change, so nothing that was
   sealed needs to be re-encrypted, and search tokens stay the same.
4. When no stored wrapped key names the old kid any more, restart the vault without the
   old key.

After step 4, a wrapped key that was not rewrapped can no longer be opened, and neither
can the values sealed under it. Check step 3 is complete before you remove a key.

### Deploying the vault

The vault and the backend that calls it are two services with different secrets. Keep
them apart: the point of the vault is that the master key is not where the database
credentials are.

| Value | Set it on | Notes |
|---|---|---|
| `OPP_VAULT_MASTER_KEYS` | the vault only | the master key; store it as a secret |
| `OPP_VAULT_ACTIVE_KID` | the vault only | not secret |
| `OPP_VAULT_CALLERS` | the vault only | holds the SHA-256 hash of the caller's token, never the token |
| `OPP_VAULT_BIND` | the vault only | see below |
| the bearer token | the calling backend only | sent as `Authorization: Bearer <token>` |
| the vault's private address | the calling backend only | for example `http://vault:8090` |

A backend that also holds the master key can read every sealed value by itself, so never
give it the three `OPP_VAULT_` secrets.

Checklist for any platform:

- **Run the vault binary.** The image's default entrypoint is the proxy. Set the
  entrypoint or start command to `/usr/local/bin/opp-vault`.
- **Listen on the private network only.** The default bind is loopback, which other
  services cannot reach. Set `OPP_VAULT_BIND` to the private interface: `0.0.0.0:8090`
  where the private network is IPv4, or `[::]:8090` where it is IPv6. The vault logs its
  non-loopback warning at startup; that is expected.
- **Publish nothing.** No public domain, no published port, no public TCP proxy. Only
  the calling backend should be able to reach the vault.
- **Check it.** From the backend, `GET /healthz` on the vault's private address answers
  `{"status":"ok"}`. A request to any other endpoint without a credential answers 401.
- **Without its three required variables the vault exits at once** with a message that
  names the missing variable. That is how a new deployment looks until they are set.

Generating the values without `keygen`:

```bash
openssl rand -base64 32          # the master key: 44 characters ending in "="
```

The bearer token can be any long random string of letters and digits. Its hash, for
`OPP_VAULT_CALLERS`, is the SHA-256 of exactly those characters, in lowercase hex (64
characters). This prompts for the token without showing it or saving it in the shell
history:

```bash
python3 -c 'import hashlib,getpass; print(hashlib.sha256(getpass.getpass("token: ").encode()).hexdigest())'
```

Then `OPP_VAULT_MASTER_KEYS` is `<kid>:<master key>` and `OPP_VAULT_CALLERS` is
`<caller-name>:<hash>`. The `kid` is a label you choose, for example `dev-2026-12`; it
must be the same in `OPP_VAULT_ACTIVE_KID`.

### One vault per customer

By default one vault serves every tenant: each tenant has its own data key, and all of
those data keys are wrapped under the same master key. When a customer needs a master key
of their own, run a second vault for that customer. This needs no change to the vault.

| | Shared vault | Dedicated vault |
|---|---|---|
| Master key | one for all tenants | one for this customer only |
| Data key | one per tenant | one per tenant |
| Service | one | one more per such customer |
| Caller token | one per calling backend | a separate one for this vault |

How to set it up:

1. Deploy another instance of the same image with its own `OPP_VAULT_MASTER_KEYS`,
   `OPP_VAULT_ACTIVE_KID` and `OPP_VAULT_CALLERS`. Use a new master key and a new caller
   token; do not reuse the shared vault's.
2. Give it its own private address. Every instance can listen on the same port.
3. In the calling backend, keep a table from tenant to vault address and token. Tenants
   without a dedicated vault use the shared one. The vault does not do this routing: it
   answers whoever calls it with a valid credential.
4. Create the customer's data key with `POST /v1/vault/keys` on the dedicated vault and
   store the wrapped key as usual.

What it gives the customer:

- **Separation at the top level.** Their wrapped key and ciphertexts cannot be opened by
  the shared vault or by another customer's vault, because the master key differs.
- **Deletion by key.** When the customer leaves, deleting that vault and every copy of
  its master key makes their sealed values unreadable, in the live database and in
  backups.

What to know before offering it:

- **Moving an existing tenant to a dedicated vault takes one `rewrap`, done in a
  temporary vault.** `rewrap` works inside one vault: it opens with any master key loaded
  there and wraps under that vault's active kid. So:
  1. start a temporary vault with both master keys loaded (the shared one and the
     customer's new one), the new kid as `OPP_VAULT_ACTIVE_KID`, and the same caller
     name as the shared vault;
  2. call `POST /v1/vault/keys/rewrap` there with the tenant's wrapped key and store the
     result;
  3. stop the temporary vault and run the dedicated vault with only the new key.

  No sealed value is re-encrypted and search tokens stay the same.
- **Keep the caller name when you move a tenant.** Wrapped keys, ciphertexts and tokens
  are bound to the caller's name (its namespace), not to its token. The dedicated vault
  must list the calling backend under the same name it had on the shared vault, or
  nothing sealed before the move will open. The token can and should be different.
- **Each vault has its own master key to back up.** The warning about losing every copy
  applies to each of them separately.
- **It is still your key.** A dedicated vault separates customers from each other. It
  does not hide anything from the operator who runs the vaults.

**Not supported: a key held in the customer's own key management service.** The vault
reads its master key from configuration at start and cannot use a key that stays inside
AWS KMS, Google Cloud KMS, Azure Key Vault or a hardware module. That is out of scope
(see the constitution's non-goals) and would need a new spec.

### What the vault protects and what it does not

The vault protects sealed values against someone who gets the database without the
master key: a leaked database, a stolen backup, or a direct database session. The master
key is not in the database, so what they find is ciphertexts and wrapped keys that they
cannot open.

It does not protect against:

- **A stolen caller credential.** Whoever holds a caller's bearer token can ask the vault
  to open that caller's values. Protect the token as you would a database password.
- **The master key together with a copy of the database.** Anyone holding both can read
  every sealed value.
- **Values you did not seal.** Amounts, dates and anything else left readable so the
  database can compute on it stay readable. The vault cannot search, sort or sum over
  sealed values; it offers exact match through tokens and nothing more.
- **The equality leak of tokens.** Two rows with the same token in the same tenant and
  field hold the same value. Anyone who can read the table can see that, and can count
  how often each value occurs, without knowing the value.
- **Labels and sizes.** Tenant names and field labels are not secret, and a ciphertext is
  about as long as its value.

Two more things to plan for:

- **Losing the master key loses the data.** If every copy of a master key is lost, every
  value sealed under it is unrecoverable. There is no back door and no recovery service.
- **The vault is a dependency.** While the vault is down, the caller cannot read or write
  sealed fields.

On memory: the vault wipes the buffers it owns that hold a data key, a derived token key
or a plain value when the request ends. Buffers held by the HTTP and JSON layers, the
socket buffers, the process environment the master key was read from, and the internal
state of the HMAC and HKDF implementations are freed but not wiped.

## Specs

Done: `001` (masking core), `002` (chat proxy), `003` (streaming restore), `004` (Docker
image), `005` (audio transcription relay), `006` (field vault).

Planned: nothing; the compose example with a local Whisper service is deferred until
requested.

## License

Apache-2.0. See [LICENSE](LICENSE).
