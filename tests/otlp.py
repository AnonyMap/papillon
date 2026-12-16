"""Capture OTLP over HTTP from one node of the end-to-end test."""
import json
import re
from http.server import BaseHTTPRequestHandler, HTTPServer
from threading import Thread


class Collector:
    def __init__(self):
        self.spans = []

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def do_POST(handler):
                assert handler.path == "/v1/traces"
                assert handler.headers.get_content_type() == "application/json"
                data = json.loads(handler.rfile.read(int(handler.headers["Content-Length"])))
                for resource in data["resourceSpans"]:
                    attrs = {a["key"]: a["value"]["stringValue"] for a in resource["resource"]["attributes"]}
                    assert attrs["service.name"] == "papillon" and attrs["service.instance.id"] == "node-b"
                    for scope in resource["scopeSpans"]:
                        self.spans.extend(scope["spans"])
                handler.send_response(200)
                handler.send_header("Content-Type", "application/json")
                handler.end_headers()
                handler.wfile.write(b"{}")

        self.http = HTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.http.server_port}/v1/traces"
        Thread(target=self.http.serve_forever, daemon=True).start()

    def verify(self, until, check, secrets):
        until(lambda: any(s["name"] == "GET /suite/api/tasks/*" for s in self.spans), 5)
        self.http.shutdown()
        self.http.server_close()
        check("OTLP uses hex ids and nanosecond strings", self.spans and all(
            re.fullmatch("[0-9a-f]{32}", s["traceId"]) and re.fullmatch("[0-9a-f]{16}", s["spanId"])
            and s["startTimeUnixNano"].isdigit() and s["endTimeUnixNano"].isdigit()
            and int(s["startTimeUnixNano"]) <= int(s["endTimeUnixNano"]) for s in self.spans))
        spans = {s["spanId"]: s for s in self.spans}
        def chain(span, *names):
            trace = span["traceId"]
            for name in names:
                if span.get("traceId") != trace or span.get("name") != name:
                    return False
                span = spans.get(span.get("parentSpanId"), {})
            return not span
        check("a form query belongs to the calling rules and request", any(
            chain(s, "query", "expression.rule", "expression.rule", "POST /suite/api/screen") for s in self.spans))
        check("a process step owns the rule it runs during submit", any(
            chain(s, "expression.rule", "process.step", "POST /suite/api/event") for s in self.spans))
        check("the receiver saw the masked route", any(s["name"] == "GET /suite/api/tasks/*" for s in self.spans))
        payload = json.dumps(self.spans)
        check("spans leave out login details, paths and input values", all(x not in payload for x in secrets))
