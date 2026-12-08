#!/usr/bin/env python3
"""Mock OpenAI chat-completions upstream for the OPP local demo.

Standard library only. Listens on http://127.0.0.1:9000, prints every request it
receives, and answers with an assistant message that echoes the last message's
content: "I received: " + that content. A stream request is refused with a short
JSON note because this mock does not stream.
"""

import json
from http.server import BaseHTTPRequestHandler, HTTPServer

HOST = "127.0.0.1"
PORT = 9000


class Handler(BaseHTTPRequestHandler):
    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        raw = self.rfile.read(length)
        print(f"POST {self.path}", flush=True)
        # Header NAMES only: OPP forwards the caller's Authorization, so never
        # print the values (a real key would otherwise land in the terminal).
        print(
            "headers:",
            ", ".join(
                f"{name}=<redacted>" if name.lower() == "authorization" else name
                for name in self.headers.keys()
            ),
            flush=True,
        )
        try:
            body = json.loads(raw)
        except json.JSONDecodeError:
            self._json(400, {"error": "the demo mock expects a JSON body"})
            return
        print("body:", json.dumps(body, indent=2), flush=True)
        if body.get("stream") is True:
            self._json(
                400,
                {"error": "the demo mock does not stream; omit stream or set it to false"},
            )
            return
        messages = body.get("messages") or []
        content = messages[-1].get("content", "") if messages else ""
        reply = {
            "id": "chatcmpl-demo",
            "object": "chat.completion",
            "created": 1,
            "model": body.get("model", "demo"),
            "choices": [
                {
                    "index": 0,
                    "message": {
                        "role": "assistant",
                        "content": "I received: " + str(content),
                    },
                    "finish_reason": "stop",
                }
            ],
            "usage": {
                "prompt_tokens": 1,
                "completion_tokens": 1,
                "total_tokens": 2,
            },
        }
        self._json(200, reply)

    def _json(self, status, payload):
        data = json.dumps(payload).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, *args):
        pass


if __name__ == "__main__":
    print(f"mock_upstream listening on http://{HOST}:{PORT}", flush=True)
    HTTPServer((HOST, PORT), Handler).serve_forever()
