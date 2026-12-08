# Local demo: OPP against a mock upstream

This demo runs OPP with a small mock upstream that never calls a real API. Every value
below is invented.

## Three terminals

**Terminal 1 — the mock upstream** (Python 3, standard library only):

```bash
python3 examples/local-demo/mock_upstream.py
```

It listens on `http://127.0.0.1:9000` and prints every request it receives.

**Terminal 2 — OPP:**

```bash
OPP_UPSTREAM_BASE_URL=http://127.0.0.1:9000 cargo run -p opp-server --bin opp
```

It listens on `http://127.0.0.1:8080`. If port 8080 is busy, start OPP with
`OPP_BIND=127.0.0.1:18081` (any free loopback port) and use that port in the curl URL.

**Terminal 3 — the request:**

```bash
curl -sS http://127.0.0.1:8080/v1/chat/completions \
  -H 'Content-Type: application/json' \
  --data @examples/local-demo/request.json
```

## What you should see

The mock prints the request it received, with the declared values already replaced by
placeholders and the data marker replaced by the rendered block (numbers are random, so
yours will differ):

```text
POST /chat/completions
...
    {
      "role": "user",
      "content": "Summarize this for [EMPLOYEE_1234]: [{\"name\":\"[EMPLOYEE_1234]\",\"employer\":\"[COMPANY_5678]\",\"salary\":5200,\"period\":\"2026-11\"}]"
    }
...
```

`x-opp` is not forwarded. The reply is restored, so `curl` shows the real values again:

```json
{"id":"chatcmpl-demo","object":"chat.completion","created":1,"model":"deepseek-chat",
 "choices":[{"index":0,"message":{"role":"assistant",
 "content":"I received: Summarize this for Ana Ruiz: [{\"name\":\"Ana Ruiz\",\"employer\":\"Lumen Foods\",\"salary\":5200,\"period\":\"2026-11\"}]"},
 "finish_reason":"stop"}],"usage":{"prompt_tokens":1,"completion_tokens":1,"total_tokens":2}}
```

A stream request is answered by this mock with 400 and a short JSON note; it does not
stream. For streaming, point OPP at a real OpenAI-compatible upstream.

## Optional: a real API

With a real provider key, the same request goes to the configured upstream:

```bash
export DEEPSEEK_API_KEY=...   # your own key; never commit it
export OPP_UPSTREAM_BASE_URL=https://api.deepseek.com
cargo run -p opp-server --bin opp
curl -sS http://127.0.0.1:8080/v1/chat/completions \
  -H "Authorization: Bearer $DEEPSEEK_API_KEY" \
  -H 'Content-Type: application/json' \
  --data @examples/local-demo/request.json
```

The mock needs no key. Never send a real key to the mock: it prints the requests it
receives (with `Authorization` redacted).
