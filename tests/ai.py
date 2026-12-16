"""`papillon ai` against a fake AI service that speaks the Anthropic, Bedrock Converse and OpenAI-compatible
APIs, checking what Papillon sends and how it reads answers. Needs cargo build; no database."""
import http.server
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading

binary = Path(__file__).resolve().parents[1] / "target/debug/papillon"
seen = []
mode = {"refuse": False, "status": 200}


class Fake(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        seen.append((self.path, dict(self.headers), body))
        if mode["status"] != 200:
            out = {"error": {"message": "model not found"}}
            code = mode["status"]
        elif self.path == "/v1/messages":
            out = {"model": body["model"], "content": [{"type": "text", "text": "ready"}], "usage": {"input_tokens": 12, "output_tokens": 1},
                   "stop_reason": "refusal" if mode["refuse"] else "end_turn"}
            code = 200
        elif self.path.endswith("/converse"):
            out = {"output": {"message": {"role": "assistant", "content": [{"text": "ready from bedrock"}]}}, "stopReason": "end_turn", "usage": {"inputTokens": 9, "outputTokens": 3}}
            code = 200
        elif self.path == "/v1/chat/completions":
            out = {"model": body["model"], "choices": [{"message": {"content": "ready from vllm"}, "finish_reason": "stop"}], "usage": {"prompt_tokens": 7, "completion_tokens": 3}}
            code = 200
        else:
            out, code = {}, 404
        data = json.dumps(out).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


failures = []
def check(name, ok, detail=""):
    print(("ok   " if ok else "FAIL ") + name + ("" if ok else f": {detail}"))
    if not ok: failures.append(name)


with tempfile.TemporaryDirectory() as home, http.server.HTTPServer(("127.0.0.1", 0), Fake) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_port}"

    def ai(prompt="hello", **settings):
        seen.clear()
        return subprocess.run([binary, "ai", prompt], env={"PATH": os.environ["PATH"], "PAPILLON_HOME": home, **settings},
                              capture_output=True, text=True, timeout=30)

    r = ai()
    check("off until an administrator sets a provider", r.returncode != 0 and "turned off" in r.stderr, r.stderr)
    r = ai(PAPILLON_AI_PROVIDER="gemini")
    check("unknown providers are refused", r.returncode != 0 and "anthropic, bedrock or openai" in r.stderr, r.stderr)

    # Anthropic
    r = ai("Say ready", PAPILLON_AI_PROVIDER="anthropic", PAPILLON_AI_URL=base, PAPILLON_AI_API_KEY="sk-test-secret")
    check("anthropic: answer", r.returncode == 0 and r.stdout.strip() == "ready", r)
    path, headers, body = seen[0]
    check("anthropic: key and version headers", headers.get("x-api-key") == "sk-test-secret" and headers.get("anthropic-version") == "2026-10-21", headers)
    check("anthropic: default model and messages", body["model"] == "claude-opus-5-5" and body["messages"] == [{"role": "user", "content": "Say ready"}], body)
    check("anthropic: no sampling settings", not any(k in body for k in ("temperature", "top_p", "top_k")), body)
    check("anthropic: fallback on a refusal", body.get("fallbacks") == "default" and headers.get("anthropic-beta") == "server-side-fallback-2026-07-01", body)
    check("anthropic: token counts reported", "12 tokens in, 1 out" in r.stderr, r.stderr)
    ai(PAPILLON_AI_PROVIDER="anthropic", PAPILLON_AI_URL=base, PAPILLON_AI_MODEL="claude-haiku-4-5")
    check("anthropic: no fallback for models without it", "fallbacks" not in seen[0][2] and "anthropic-beta" not in seen[0][1], seen[0])
    mode["refuse"] = True
    r = ai(PAPILLON_AI_PROVIDER="anthropic", PAPILLON_AI_URL=base)
    mode["refuse"] = False
    check("anthropic: a refusal is an error", r.returncode != 0 and "declined" in r.stderr, r.stderr)
    mode["status"] = 404
    r = ai(PAPILLON_AI_PROVIDER="anthropic", PAPILLON_AI_URL=base, PAPILLON_AI_API_KEY="sk-test-secret")
    mode["status"] = 200
    check("errors show the service's message", r.returncode != 0 and "HTTP 404: model not found" in r.stderr, r.stderr)
    check("errors never show the key", "sk-test-secret" not in r.stdout + r.stderr)
    r = ai("x" * 50, PAPILLON_AI_PROVIDER="anthropic", PAPILLON_AI_URL=base, PAPILLON_AI_MAX_PROMPT_CHARS="10")
    check("long prompts are refused before sending", r.returncode != 0 and "ai.max-prompt-chars" in r.stderr and not seen, r.stderr)

    # Bedrock with AWS keys: SigV4
    r = ai("Say ready", PAPILLON_AI_PROVIDER="bedrock", PAPILLON_AI_URL=base, PAPILLON_AI_REGION="us-gov-west-1",
           PAPILLON_AI_MODEL="anthropic.claude-opus-5-5:0", PAPILLON_AI_AWS_ACCESS_KEY="AKIDTEST", PAPILLON_AI_AWS_SECRET_KEY="secret/key", PAPILLON_AI_AWS_SESSION_TOKEN="tok")
    check("bedrock: answer", r.returncode == 0 and r.stdout.strip() == "ready from bedrock", r)
    path, headers, body = seen[0]
    check("bedrock: converse path with the model id encoded", path == "/model/anthropic.claude-opus-5-5%3A0/converse", path)
    auth = headers.get("authorization", "")
    check("bedrock: signed for the region and service", auth.startswith("AWS4-HMAC-SHA256 Credential=AKIDTEST/") and "/us-gov-west-1/bedrock/aws4_request" in auth
          and "SignedHeaders=content-type;host;x-amz-date;x-amz-security-token" in auth and headers.get("x-amz-security-token") == "tok", headers)
    check("bedrock: secret key never sent", "secret/key" not in json.dumps(headers))
    check("bedrock: converse body", body["messages"] == [{"role": "user", "content": [{"text": "Say ready"}]}] and body["inferenceConfig"]["maxTokens"] == 256, body)
    r = ai(PAPILLON_AI_PROVIDER="bedrock", PAPILLON_AI_URL=base + "/gateway/", PAPILLON_AI_REGION="us-east-1", PAPILLON_AI_MODEL="m", PAPILLON_AI_AWS_ACCESS_KEY="AKIDTEST", PAPILLON_AI_AWS_SECRET_KEY="s")
    check("bedrock: a gateway's path prefix is kept", seen and seen[0][0] == "/gateway/model/m/converse", seen and seen[0][0])
    r = ai(PAPILLON_AI_PROVIDER="bedrock", PAPILLON_AI_URL=base, PAPILLON_AI_MODEL="m", PAPILLON_AI_API_KEY="k")
    check("bedrock: the region is required", r.returncode != 0 and "ai.region" in r.stderr, r.stderr)
    r = ai(PAPILLON_AI_PROVIDER="openai", PAPILLON_AI_URL="https://user:pw@gateway.example/v1", PAPILLON_AI_MODEL="m")
    check("addresses with passwords are refused", r.returncode != 0 and "user name or password" in r.stderr and "pw" not in r.stderr, r.stderr)
    r = ai(PAPILLON_AI_PROVIDER="bedrock", PAPILLON_AI_URL=base, PAPILLON_AI_REGION="us-east-1", PAPILLON_AI_MODEL="m", PAPILLON_AI_API_KEY="bedrock-api-key")
    check("bedrock: API key as a bearer token", seen and seen[0][1].get("authorization") == "Bearer bedrock-api-key", seen)
    r = ai(PAPILLON_AI_PROVIDER="bedrock", PAPILLON_AI_REGION="us-east-1", PAPILLON_AI_MODEL="m")
    check("bedrock: credentials are required", r.returncode != 0 and "ai.aws-access-key" in r.stderr, r.stderr)

    # OpenAI-compatible, as served by vLLM or Ollama
    r = ai("Say ready", PAPILLON_AI_PROVIDER="openai", PAPILLON_AI_URL=base + "/v1/", PAPILLON_AI_MODEL="llama-4")
    check("openai: answer", r.returncode == 0 and r.stdout.strip() == "ready from vllm", r)
    path, headers, body = seen[0]
    check("openai: chat completions", path == "/v1/chat/completions" and body["messages"] == [{"role": "user", "content": "Say ready"}] and body["model"] == "llama-4", body)
    check("openai: no key, no authorization header", "authorization" not in {k.lower() for k in headers}, headers)
    r = ai(PAPILLON_AI_PROVIDER="openai", PAPILLON_AI_MODEL="m")
    check("openai: the address is required", r.returncode != 0 and "ai.url" in r.stderr, r.stderr)
    server.shutdown()

if failures: raise SystemExit(f"{len(failures)} AI checks failed")
print("AI checks passed")
