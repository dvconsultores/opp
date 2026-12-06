# Contract: the OPP HTTP interface (spec 002)

Public contract of the service added by `002-chat-completions-proxy`. It changes only
through a spec, and the README is updated in the same change. The masking contract
(`x-opp`, placeholders, reason codes) is 001's: see
[../../001-masking-core/contracts/x-opp.md](../../001-masking-core/contracts/x-opp.md).

All examples use invented values.

## Routes

| Method | Path | Result |
|--------|------|--------|
| POST | `/v1/chat/completions` | masked proxy request (below) |
| GET | `/healthz` | `200`, body exactly `{"status":"ok"}`, `Content-Type: application/json` |
| any | unknown path | `404 not_found` |
| any other | known path (`/healthz`, `/v1/chat/completions`) | `405 method_not_allowed` |

`HEAD` and `OPTIONS` are wrong methods for the two known paths: 405.

## Error body

```json
{"error": {"type": "opp_error", "code": "invalid_json",
           "message": "request body is not valid JSON"}}
```

`position` is present only for masking errors from the 001 core (for example
`"position": "block 1, field 3"`). A 404 or 405 uses the same shape with its code and
message. No error body contains a value, a field name or message text.

## Statuses and codes

| Condition | Status | Code | Fixed message |
|-----------|--------|------|---------------|
| request body over `OPP_MAX_BODY_BYTES` | 413 | `body_too_large` | `request body exceeds the configured limit` |
| body is not valid JSON (including invalid UTF-8) | 400 | `invalid_json` | `request body is not valid JSON` |
| top-level `"stream": true` | 400 | `streaming_not_supported` | `streaming is not supported; omit stream or set it to false` |
| marker in a request without `x-opp` | 400 | `unknown_block` | `a marker refers to a data block that is not declared` |
| `x-opp` rejected by the core | 400 (or 500) | 001 code | 001 fixed message + optional position |
| upstream unreachable | 502 | `upstream_unreachable` | `the upstream could not be reached` |
| upstream timeout (whole exchange) | 504 | `upstream_timeout` | `the upstream did not answer in time` |
| 2xx reply is not valid JSON | 502 | `upstream_invalid_response` | `the upstream reply is not valid JSON` |
| upstream reply over `OPP_MAX_UPSTREAM_BODY_BYTES` | 502 | `upstream_body_too_large` | `the upstream reply exceeds the configured limit` |
| unknown path | 404 | `not_found` | `no such endpoint` |
| wrong method | 405 | `method_not_allowed` | `method not allowed for this endpoint` |
| request id generation failed | 500 | `masking_failed` | 001 fixed message |
| upstream replied non-2xx | relayed | none | body relayed unchanged |

## Headers

Toward the upstream, only:

| Header | Value |
|--------|-------|
| `Authorization` | the caller's value, unchanged, when sent |
| `Content-Type` | `application/json` (OPP re-serializes the body) |
| `Accept` | the caller's value when present, otherwise `application/json` |

Toward the caller, only the status and:

| Header | Value |
|--------|-------|
| `Content-Type` | `application/json` for OPP bodies and restored replies; the upstream's value for relayed non-2xx replies when it has one |

Framing headers (`content-length`, `transfer-encoding`) are written by the HTTP
implementation, not copied. Cookies, forwarding headers, rate-limit headers and every
other header are dropped in both directions.

## Forwarding

- Target: `{OPP_UPSTREAM_BASE_URL}/chat/completions`, one trailing slash on the base
  normalized. The base URL may include a version path, for example
  `https://api.openai.com/v1`; `https://api.deepseek.com` needs none.
- Body: the 001 core's masked body serialized as JSON; `x-opp` is not part of it.
- One attempt. No retries, no redirect following, no caching.
- Timeout: `OPP_UPSTREAM_TIMEOUT_SECS`, from connecting to the last byte of the reply.
- Upstream reply read under `OPP_MAX_UPSTREAM_BODY_BYTES`; going over is
  `upstream_body_too_large` regardless of the upstream status.
- 2xx: parsed as JSON, restored with the request's mapping, returned with the upstream
  status and `application/json`. A 2xx body that is not valid JSON is
  `upstream_invalid_response`.
- Non-2xx (including 3xx): status and body relayed unchanged; no restore, nothing added.

## Configuration

| Variable | Default | Meaning | Validation |
|----------|---------|---------|------------|
| `OPP_UPSTREAM_BASE_URL` | `https://api.deepseek.com` | chat upstream base URL | URL rules below |
| `OPP_BIND` | `127.0.0.1:8080` | listen address | socket address |
| `OPP_MAX_BODY_BYTES` | `1048576` | largest accepted request body | integer > 0 |
| `OPP_MAX_UPSTREAM_BODY_BYTES` | `8388608` | largest accepted upstream reply | integer > 0 |
| `OPP_UPSTREAM_TIMEOUT_SECS` | `120` | deadline for one upstream exercise | integer > 0 |
| `OPP_STRICT_FIELDS` | `false` | core strict mode for data-block fields | `true` or `false` |
| `OPP_LOG_LEVEL` | `info` | verbosity of OPP's own events | `error`, `warn` or `info` |

URL rules: `https` always; `http` only for loopback (127/8, `::1`), private addresses
(10/8, 172.16/12, 192.168/16), link-local (169.254/16, fe80::/10), IPv6 unique-local
(fc00::/7) or a single-label hostname (no dot, for example `vllm`). User info, a query or
a fragment is invalid. Decided from the URL text only; no DNS.

An invalid value stops startup with exit code 2 and, on stderr:

```
opp: invalid value for OPP_MAX_BODY_BYTES: must be a positive integer
```

The message names the variable and never prints the value. The fixed reason strings are:

| Variable | Reason |
|----------|--------|
| `OPP_UPSTREAM_BASE_URL` | `must be a valid URL`; `must use https unless the host is internal`; `must not contain user info, a query or a fragment` |
| `OPP_BIND` | `must be a socket address` |
| `OPP_MAX_BODY_BYTES` | `must be a positive integer` |
| `OPP_MAX_UPSTREAM_BODY_BYTES` | `must be a positive integer` |
| `OPP_UPSTREAM_TIMEOUT_SECS` | `must be a positive integer` |
| `OPP_STRICT_FIELDS` | `must be true or false` |
| `OPP_LOG_LEVEL` | `must be error, warn or info` |

An empty value is invalid and gets the same reason as a malformed one. A present value
that is not valid UTF-8 is rejected with `must be valid UTF-8`.

## Logs

One JSON object per line on stdout. One line per request received, including rejections,
404s, 405s, oversized bodies and disconnects. Keys:

| Key | Type | Presence |
|-----|------|----------|
| `id` | string (16 hex) | always |
| `status` | number (499 on disconnect) | always |
| `ms` | number | always |
| `req_bytes` | number | always (for a 413: the declared `Content-Length` when present, else 0) |
| `res_bytes` | number | always |
| `upstream_host` | string | when an upstream call was attempted |
| `messages`, `entities`, `blocks`, `fields`, `rows` | number | when masking ran |

Example:

```json
{"id":"9f2c1a7b4e6d8035","status":200,"ms":14,"req_bytes":612,"res_bytes":903,"upstream_host":"api.deepseek.com","messages":4,"entities":2,"blocks":1,"fields":5,"rows":1}
```

Library logs are never emitted; `RUST_LOG` and any non-`OPP_` setting are ignored.

Startup, one info line:

```json
{"event":"startup","bind":"127.0.0.1:8080","upstream_host":"api.deepseek.com","log_level":"info"}
```

When the bind address is not loopback, one warn line whose `message` is exactly:

```json
{"event":"non_loopback_warning","message":"OPP is bound to a non-loopback address. OPP must not be exposed to the public internet: run it on a private network behind a reverse proxy that handles TLS and access control."}
```

## Disconnect

If the caller disconnects while OPP waits for the upstream, OPP aborts the upstream call
immediately (its connection is closed), drops and wipes the mapping, and logs the request
with `status: 499`. Nothing is written to the caller.

## Health

```http
GET /healthz HTTP/1.1

HTTP/1.1 200 OK
Content-Type: application/json

{"status":"ok"}
```
