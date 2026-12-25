#!/usr/bin/env python3
"""Minimal OpenAI-compatible server for end-to-end checks. Logs what it gets."""
import json
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

TEXT = "talky end to end ok"


class Handler(BaseHTTPRequestHandler):
    def reply(self, value):
        body = json.dumps(value).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        self.reply({"data": [{"id": "stt"}, {"id": "small"}]})

    def do_POST(self):
        data = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        if self.path.endswith("/audio/transcriptions"):
            at = data.find(b"RIFF")
            samples = memoryview(data[at + 44 : at + 44 + (len(data) - at - 44) // 2 * 2]).cast("h")
            peak = max((abs(s) for s in samples), default=0)
            print(f"transcribe bytes={len(data)} peak={peak}", flush=True)
            self.reply({"text": TEXT})
        else:
            print("chat", flush=True)
            self.reply(
                {"choices": [{"finish_reason": "stop", "message": {"content": TEXT}}]}
            )

    def log_message(self, *args):
        pass


ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), Handler).serve_forever()
