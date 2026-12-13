# Quickstart: validating the Chat Completions Proxy

How to prove this feature works. Contract details: [contracts/http.md](./contracts/http.md);
masking contract: [../../001-masking-core/contracts/x-opp.md](../../001-masking-core/contracts/x-opp.md).

## Prerequisites

- Rust stable (`rustup` reads `rust-toolchain.toml`).
- No network access to a real AI API is needed: every test uses a local mock upstream and
  no API key.

## Commands

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test                     # core + server tests, mock upstream
cargo run -p opp-server        # starts on 127.0.0.1:8080 with defaults
```

## Expected outcomes

| Scenario | Where | Expected |
|----------|-------|----------|
| Declared values in history, tool arguments, contained/repeated values, a data block | `server/tests/proxy_leak.rs` | mock upstream captures zero declared values |
| Upstream reply quoting the request's placeholders | `server/tests/proxy_restore.rs` | caller receives the real values |
| Full request plus every error path at the most verbose level | `server/tests/proxy_logs.rs` | no fixture value, no `Authorization` value in logs |
| 50 concurrent requests, different maps | `server/tests/proxy_concurrency.rs` | no reply contains another request's values |
| `stream: true`, oversized body, invalid JSON, marker without map, every upstream failure | `server/tests/proxy_failures.rs` | fixed status and code, nothing forwarded, nothing echoed |
| Cookies, forwarding headers, rate-limit headers | `server/tests/proxy_headers.rs` | only the allowlisted headers travel each way |
| Caller disconnects while the upstream waits | `server/tests/proxy_disconnect.rs` | upstream connection closed before replying; `status: 499` logged |
| Invalid `OPP_` value, defaults, non-loopback warning | `server/tests/proxy_config.rs` | exit 2 naming the variable; warning once |
| `/healthz`, unknown path, wrong method | `server/tests/proxy_routing.rs` | exact bodies and statuses |

## Manual checks

Health, routing and configuration need no upstream:

```bash
cargo run -p opp-server &            # 127.0.0.1:8080
curl -s http://127.0.0.1:8080/healthz; echo        # {"status":"ok"}
curl -s -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8080/nope   # 404
curl -s -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8080/healthz -X POST  # 405
```

A configuration error names the variable and never its value:

```bash
OPP_MAX_BODY_BYTES=zero cargo run -p opp-server   # exit 2:
# opp: invalid value for OPP_MAX_BODY_BYTES: must be a positive integer
```

A non-loopback bind prints one warning:

```bash
OPP_BIND=0.0.0.0:8080 cargo run -p opp-server
# {"event":"non_loopback_warning","message":"OPP is bound to a non-loopback address. ..."}
```

A full chat request needs an upstream. Point `OPP_UPSTREAM_BASE_URL` at any
OpenAI-compatible endpoint you are allowed to use and send the `x-opp` map from
`../../001-masking-core/contracts/x-opp.md`. The integration tests do this against the
mock upstream, which is the supported way to validate the proxy without a key.

### Optional: one real https call

Only if you supply your own key and are allowed to use it. This is never part of
`cargo test`; the key stays in your shell and is passed through to the upstream.

```bash
OPP_UPSTREAM_BASE_URL=https://api.deepseek.com OPP_LOG_LEVEL=info cargo run -p opp-server &
curl -s http://127.0.0.1:8080/v1/chat/completions \
  -H "Authorization: Bearer $YOUR_OWN_KEY" \
  -H 'Content-Type: application/json' \
  -d '{"model":"deepseek-chat","messages":[{"role":"user","content":"Say hi in five words."}]}'
kill %1
```

On Linux the client trusts the system CA store (rustls platform verifier); if the machine
lacks CA certificates the call fails with `upstream_unreachable`, and the image built in
004 must ship them.

## Status

The server exists. Streaming is `003`, the Docker image and compose example are `004`,
audio relay is `005`. Until then the README's Docker quickstart and deployment section do
not exist, and the README says so.
