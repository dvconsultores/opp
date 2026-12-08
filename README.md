# OPP (OpenPrivacyProxy)

> **Internal network only.** OPP performs no authentication and issues no tokens. Run it
> on a private network, reached only by trusted backends, behind a reverse proxy that
> handles TLS and access control. Do not expose it to the public internet.

## What OPP is

OPP is a small, stateless service that sits between a chat product and an
OpenAI-compatible AI API. The calling application tells OPP which values are sensitive,
OPP replaces them with typed placeholders before the request goes upstream, and it puts
the real values back in the response. OPP knows nothing about any specific domain: the
caller declares the entity types and the values on every request.

**Status.** OPP is a Rust core, one `opp` binary, a distroless container image (spec
`004`) and an audio transcription relay (spec `005`). The compose example with a local
Whisper service is deferred until requested. OPP is stateless and
memory-only: no database, no cache, no telemetry and no API key of its own. It performs no
authentication and has no rate limiting.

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
It contains only the `opp` binary.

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

## Specs

Done: `001` (masking core), `002` (chat proxy), `003` (streaming restore), `004` (Docker
image), `005` (audio transcription relay).

Planned: nothing; the compose example with a local Whisper service is deferred until
requested.

## License

Apache-2.0. See [LICENSE](LICENSE).
