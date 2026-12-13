# Data Model: Chat Completions Proxy

Everything lives for one request or one process lifetime. Nothing is stored.

## Configuration (process lifetime)

| Field | Variable | Type | Default | Validation |
|-------|----------|------|---------|------------|
| `upstream_base_url` | `OPP_UPSTREAM_BASE_URL` | URL | `https://api.deepseek.com` | scheme rules below; no user info, query or fragment |
| `bind` | `OPP_BIND` | socket address | `127.0.0.1:8080` | parses as `SocketAddr` |
| `max_body_bytes` | `OPP_MAX_BODY_BYTES` | integer > 0 | `1048576` | positive integer |
| `max_upstream_body_bytes` | `OPP_MAX_UPSTREAM_BODY_BYTES` | integer > 0 | `8388608` | positive integer |
| `upstream_timeout_secs` | `OPP_UPSTREAM_TIMEOUT_SECS` | integer > 0 | `120` | positive integer |
| `strict_fields` | `OPP_STRICT_FIELDS` | boolean | `false` | exactly `true` or `false` |
| `log_level` | `OPP_LOG_LEVEL` | level | `info` | exactly `error`, `warn` or `info` |

Rules:

- A missing variable takes its default. An empty string is invalid.
- An invalid value stops startup with exit code 2 and the message
  `opp: invalid value for <VAR>: <reason>`. The value itself never appears. The fixed
  reason string per variable is listed in contracts/http.md.
- `OPP_UPSTREAM_BASE_URL`: `https` always accepted; `http` accepted only for loopback,
  10/8, 172.16/12, 192.168/16, link-local, `::1`, fc00::/7, IPv6 link-local, or a
  single-label hostname. The base may carry a path; the request target is
  `{base}/chat/completions` with one trailing slash normalized.
- When `bind` is not a loopback address, exactly one startup warning is logged.

## Request id

| Field | Type | Rule |
|-------|------|------|
| `id` | string | 16 lowercase hex characters, 8 bytes from the OS random source, generated before the body is read |

## Log line (one JSON object per line, stdout)

| Key | Type | Presence |
|-----|------|----------|
| `id` | string | always |
| `status` | number | always (499 for a disconnect) |
| `ms` | number | always (integer milliseconds since the id was generated) |
| `req_bytes` | number | always (bytes read from the caller; 0 when none) |
| `res_bytes` | number | always (bytes written to the caller; 0 when none) |
| `upstream_host` | string | only when an upstream call was attempted (host only) |
| `messages`, `entities`, `blocks`, `fields`, `rows` | number | only when masking ran |

No other keys ever appear. Startup lines use their own fixed shapes (contracts/http.md).

## Error body

| Field | Type | Rule |
|-------|------|------|
| `error.type` | string | always `opp_error` |
| `error.code` | string | one of the codes below |
| `error.message` | string | fixed per code, never echoes input |
| `error.position` | string | omitted for proxy-level codes; for masking errors it is 001's `Position` display |

## Status and code table

| Condition | Status | Code | Fixed message |
|-----------|--------|------|---------------|
| request body over the limit | 413 | `body_too_large` | `request body exceeds the configured limit` |
| body is not valid JSON | 400 | `invalid_json` | `request body is not valid JSON` |
| top-level `stream` is `true` | 400 | `streaming_not_supported` | `streaming is not supported; omit stream or set it to false` |
| marker while `x-opp` is absent | 400 | `unknown_block` | 001's message |
| masking rejected by the core | 400/500 | 001 reason codes | 001's fixed messages |
| upstream unreachable | 502 | `upstream_unreachable` | `the upstream could not be reached` |
| upstream timeout | 504 | `upstream_timeout` | `the upstream did not answer in time` |
| 2xx reply not valid JSON | 502 | `upstream_invalid_response` | `the upstream reply is not valid JSON` |
| upstream reply over the limit | 502 | `upstream_body_too_large` | `the upstream reply exceeds the configured limit` |
| unknown path | 404 | `not_found` | `no such endpoint` |
| wrong method on a known path | 405 | `method_not_allowed` | `method not allowed for this endpoint` |
| request id generation failed | 500 | `masking_failed` | 001's message |
| upstream replied non-2xx | relayed | none added | body relayed unchanged |

## Upstream exchange (one request)

| Field | Type | Rule |
|-------|------|------|
| `status` | number | the upstream status |
| `content_type` | optional string | copied to the caller for relayed non-2xx replies; `application/json` for restored 2xx |
| `body` | bytes | read under the upstream limit; restored for 2xx, relayed unchanged otherwise |
| `host` | string | the upstream host, for the log line only |

## Lifecycle

1. Received: id generated, timer started.
2. Read: body bytes under the limit, else 413.
3. Parsed: JSON value, else 400.
4. Stream checked: `"stream": true` rejected, else 400.
5. Masked: core returns `Masked` or a 001 error code.
6. Forwarded: one upstream exchange under the timeout.
7. Replied: restored 2xx, relayed non-2xx, or a fixed failure body.
8. Logged: exactly one line (499 if the request was dropped before a reply).
9. Dropped: mapping wiped; nothing persists.

## Outcome values for the log line

- The HTTP status the caller received; or 499 when the request ended without a reply
  (client disconnect); or the fixed failure status when OPP produced the error body.
