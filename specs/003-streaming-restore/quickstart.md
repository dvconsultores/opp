# Quickstart: validate streaming restore

Prerequisites: Rust stable and the workspace (`cargo test` at the repository root).

## Unit level (core)

```bash
cargo test -p opp --test stream_restore
```

Proves the exhaustive split property: for every split position (two and three chunks) and
every tolerant form, the concatenated `StreamRestorer` output equals `restore_response` on
the concatenated input; arguments mode yields JSON that parses and contains the value.

## Integration level (server)

```bash
cargo test -p opp-server --test proxy_stream_restore
cargo test -p opp-server --test proxy_stream_flush
cargo test -p opp-server --test proxy_stream_arguments
cargo test -p opp-server --test proxy_stream_failures
cargo test -p opp-server --test proxy_stream_leak
```

The mock upstream streams scripted SSE; the tests cover restoration, the synthetic flush
event, proof that events reach the caller before the upstream finishes, disconnect
cancellation (499), logs (no payload) and the failure boundary before/after the first
byte.

## Manual check

```bash
OPP_UPSTREAM_BASE_URL=https://api.deepseek.com OPP_LOG_LEVEL=info \
  cargo run -p opp-server --bin opp &
curl -N http://127.0.0.1:8080/v1/chat/completions \
  -H 'Authorization: Bearer sk-...' \
  -H 'Content-Type: application/json' \
  -d '{"model":"deepseek-chat","stream":true,
       "messages":[{"role":"user","content":"Hello Ana Ruiz"}],
       "x-opp":{"entities":[{"type":"EMPLOYEE","value":"Ana Ruiz"}]}}'
```

Expected: `Content-Type: text/event-stream`, events arriving as the model produces them,
the answer containing `Ana Ruiz` (including in tool-call argument fragments), and one JSON
log line on stdout after the stream ends.

Limits: a gap longer than `OPP_UPSTREAM_TIMEOUT_SECS` ends the stream; an event larger
than `OPP_MAX_UPSTREAM_BODY_BYTES` ends the stream after the first event was sent. No new
variables.

## Perf

```bash
cargo test --release -p opp-server --test proxy_stream_perf -- --ignored perf_stream
```

Prints the per-event added latency p95 (SC-007: under 5 ms).
