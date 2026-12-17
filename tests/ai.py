"""`papillon ai` against a fake AI service that speaks the Anthropic, Bedrock Converse and OpenAI-compatible
APIs, checking what Papillon sends and how it reads answers. Needs cargo build; no database."""
import time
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

    def send(self, code, data, kind="application/json"):
        data = data if isinstance(data, bytes) else json.dumps(data).encode()
        self.send_response(code)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    # The platform's AWS credentials: container (EKS Pod Identity, ECS) and the EC2 instance metadata service
    def do_GET(self):
        seen.append((self.path, dict(self.headers), None))
        keys = lambda who: {"AccessKeyId": "AKID" + who, "SecretAccessKey": "s3cret", "Token": who.lower() + "-session", "Expiration": "2099-01-01T00:00:00Z"}
        if self.path == "/creds" and self.headers.get("authorization") == "pod-token": return self.send(200, keys("POD"))
        # Azure managed identity: App Service style, then a VM's instance metadata
        resource = "resource=https%3A%2F%2Fcognitiveservices.azure.com" in self.path
        if self.path.startswith("/msi?") and resource and self.headers.get("x-identity-header") == "app-secret":
            return self.send(200, {"access_token": "APP-TOKEN", "expires_on": str(int(time.time()) + 3600), "token_type": "Bearer"})
        if self.path.startswith("/azvm/metadata/identity/oauth2/token?") and resource and self.headers.get("metadata") == "true":
            return self.send(200, {"access_token": "VM-TOKEN", "expires_on": str(int(time.time()) + 3600), "token_type": "Bearer"})
        if self.headers.get("x-aws-ec2-metadata-token") == "imds-token":
            if self.path == "/imds/latest/meta-data/iam/security-credentials/": return self.send(200, b"papillon-node\n", "text/plain")
            if self.path == "/imds/latest/meta-data/iam/security-credentials/papillon-node": return self.send(200, keys("EC2"))
        self.send(404, {})

    def do_PUT(self):
        seen.append((self.path, dict(self.headers), None))
        if self.path == "/imds/latest/api/token" and self.headers.get("x-aws-ec2-metadata-token-ttl-seconds"): return self.send(200, b"imds-token", "text/plain")
        self.send(404, {})

    def do_POST(self):
        raw = self.rfile.read(int(self.headers["Content-Length"]))
        if self.path.startswith("/entra/"):
            from urllib.parse import parse_qs
            form = {k: v[0] for k, v in parse_qs(raw.decode()).items()}
            seen.append((self.path, dict(self.headers), form))
            ok = self.path == "/entra/tenant-1/oauth2/v2.0/token" and form.get("client_assertion") == "aks-token" and form.get("client_id") == "client-1" \
                and form.get("scope") == "https://cognitiveservices.azure.com/.default" and form.get("grant_type") == "client_credentials"
            return self.send(200 if ok else 401, {"access_token": "AKS-TOKEN", "expires_in": 3600} if ok else {"error": "invalid_client"})
        if self.path.startswith("/sts"):
            from urllib.parse import parse_qs
            form = {k: v[0] for k, v in parse_qs(raw.decode()).items()}
            seen.append((self.path, dict(self.headers), form))
            if form.get("WebIdentityToken") != "k8s-token" or self.path != "/sts": return self.send(403, b"<Error/>", "text/xml")
            return self.send(200, b"""<AssumeRoleWithWebIdentityResponse xmlns="https://sts.amazonaws.com/doc/2011-06-15/"><AssumeRoleWithWebIdentityResult>
<Credentials><AccessKeyId>AKIDIRSA</AccessKeyId><SecretAccessKey>s3cret</SecretAccessKey><SessionToken>irsa-session</SessionToken><Expiration>2099-01-01T00:00:00Z</Expiration></Credentials>
</AssumeRoleWithWebIdentityResult></AssumeRoleWithWebIdentityResponse>""", "text/xml")
        body = json.loads(raw)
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
        elif self.path == "/v1/chat/completions" and body["model"] == "new-model" and "max_tokens" in body:
            out = {"error": {"message": "Unsupported parameter: 'max_tokens' is not supported with this model. Use 'max_completion_tokens' instead.", "type": "invalid_request_error"}}
            code = 400
        elif self.path in ("/v1/chat/completions", "/openai/v1/chat/completions"):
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
    check("unknown providers are refused", r.returncode != 0 and "anthropic, bedrock, openai or azure" in r.stderr, r.stderr)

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
    bedrock = dict(PAPILLON_AI_PROVIDER="bedrock", PAPILLON_AI_URL=base, PAPILLON_AI_REGION="us-east-1", PAPILLON_AI_MODEL="m")
    r = ai(**bedrock, AWS_EC2_METADATA_SERVICE_ENDPOINT=base + "/nothing")
    check("bedrock: without keys or a role, says what to set", r.returncode != 0 and "ai.aws-access-key" in r.stderr and "EKS Pod Identity" in r.stderr, r.stderr)
    r = ai(**bedrock, PAPILLON_AI_AWS_ACCESS_KEY="AKIDTEST")
    check("bedrock: an access key needs its secret", r.returncode != 0 and "ai.aws-secret-key" in r.stderr, r.stderr)
    signed = lambda who, token: (lambda h: h.get("authorization", "").startswith(f"AWS4-HMAC-SHA256 Credential={who}/") and h.get("x-amz-security-token") == token)([x for x in seen if x[0].endswith("/converse")][0][1]) if any(x[0].endswith("/converse") for x in seen) else False
    r = ai(**bedrock, AWS_CONTAINER_CREDENTIALS_FULL_URI=base + "/creds", AWS_CONTAINER_AUTHORIZATION_TOKEN="pod-token")
    check("bedrock: EKS Pod Identity credentials", r.returncode == 0 and signed("AKIDPOD", "pod-session"), (r.stderr, seen))
    with tempfile.NamedTemporaryFile("w", suffix=".jwt") as jwt:
        jwt.write("k8s-token\n"); jwt.flush()
        r = ai(**bedrock, AWS_WEB_IDENTITY_TOKEN_FILE=jwt.name, AWS_ROLE_ARN="arn:aws:iam::123456789012:role/papillon", AWS_ENDPOINT_URL_STS=base + "/sts")
        sts = [x[2] for x in seen if x[0] == "/sts"]
        check("bedrock: IRSA web identity through STS", r.returncode == 0 and signed("AKIDIRSA", "irsa-session") and sts and sts[0]["RoleArn"] == "arn:aws:iam::123456789012:role/papillon" and sts[0]["Action"] == "AssumeRoleWithWebIdentity", (r.stderr, sts))
        r = ai(**bedrock, AWS_WEB_IDENTITY_TOKEN_FILE=jwt.name, AWS_ROLE_ARN="arn:aws:iam::123456789012:role/other", AWS_ENDPOINT_URL_STS=base + "/sts-refuses")
        check("bedrock: a refused web identity says what to check", r.returncode != 0 and "AWS_ROLE_ARN" in r.stderr, r.stderr)
    r = ai(**bedrock, AWS_EC2_METADATA_SERVICE_ENDPOINT=base + "/imds")
    check("bedrock: EC2 instance role through IMDSv2", r.returncode == 0 and signed("AKIDEC2", "ec2-session"), (r.stderr, [x[0] for x in seen]))

    r = ai(PAPILLON_AI_PROVIDER="openai", PAPILLON_AI_URL=base + "/v1", PAPILLON_AI_MODEL="new-model")
    check("openai: newer models get max_completion_tokens when they ask for it", r.returncode == 0 and len(seen) == 2 and seen[1][2].get("max_completion_tokens") == 256 and "max_tokens" not in seen[1][2], (r.stderr, [x[2] for x in seen]))
    # OpenAI-compatible, as served by vLLM or Ollama
    r = ai("Say ready", PAPILLON_AI_PROVIDER="openai", PAPILLON_AI_URL=base + "/v1/", PAPILLON_AI_MODEL="llama-4")
    check("openai: answer", r.returncode == 0 and r.stdout.strip() == "ready from vllm", r)
    path, headers, body = seen[0]
    check("openai: chat completions", path == "/v1/chat/completions" and body["messages"] == [{"role": "user", "content": "Say ready"}] and body["model"] == "llama-4", body)
    check("openai: no key, no authorization header", "authorization" not in {k.lower() for k in headers}, headers)
    # Azure OpenAI: a key as api-key, or a token for the platform's identity
    azure = dict(PAPILLON_AI_PROVIDER="azure", PAPILLON_AI_URL=base + "/openai/v1", PAPILLON_AI_MODEL="gpt-deployment")
    r = ai(**azure, PAPILLON_AI_API_KEY="az-key")
    check("azure: a key goes as api-key", r.returncode == 0 and seen[-1][1].get("api-key") == "az-key" and "authorization" not in {k.lower() for k in seen[-1][1]}, (r.stderr, seen))
    with tempfile.NamedTemporaryFile("w", suffix=".jwt") as jwt:
        jwt.write("aks-token\n"); jwt.flush()
        r = ai(**azure, AZURE_FEDERATED_TOKEN_FILE=jwt.name, AZURE_CLIENT_ID="client-1", AZURE_TENANT_ID="tenant-1", AZURE_AUTHORITY_HOST=base + "/entra")
        check("azure: AKS workload identity", r.returncode == 0 and seen[-1][1].get("authorization") == "Bearer AKS-TOKEN", (r.stderr, [x[0] for x in seen]))
        r = ai(**azure, AZURE_FEDERATED_TOKEN_FILE=jwt.name, AZURE_CLIENT_ID="someone-else", AZURE_TENANT_ID="tenant-1", AZURE_AUTHORITY_HOST=base + "/entra")
        check("azure: a refused identity says so", r.returncode != 0 and "refused the token request" in r.stderr, r.stderr)
    r = ai(**azure, IDENTITY_ENDPOINT=base + "/msi", IDENTITY_HEADER="app-secret")
    check("azure: App Service or Container Apps managed identity", r.returncode == 0 and seen[-1][1].get("authorization") == "Bearer APP-TOKEN", (r.stderr, [x[0] for x in seen]))
    r = ai(**azure, AZURE_POD_IDENTITY_AUTHORITY_HOST=base + "/azvm")
    check("azure: a VM's managed identity", r.returncode == 0 and seen[-1][1].get("authorization") == "Bearer VM-TOKEN", (r.stderr, [x[0] for x in seen]))
    r = ai("Read this", **azure, PAPILLON_AI_API_KEY="k")
    check("azure: answers come back", r.returncode == 0 and r.stdout.strip() == "ready from vllm", r)
    r = ai(PAPILLON_AI_PROVIDER="azure", PAPILLON_AI_URL="http://contoso.openai.azure.com/openai/v1", PAPILLON_AI_MODEL="m", PAPILLON_AI_API_KEY="k")
    check("azure: only over https", r.returncode != 0 and "https://" in r.stderr, r.stderr)
    r = ai(PAPILLON_AI_PROVIDER="azure", PAPILLON_AI_MODEL="m")
    check("azure: the address is required", r.returncode != 0 and "ai.url" in r.stderr, r.stderr)
    r = ai(PAPILLON_AI_PROVIDER="openai", PAPILLON_AI_MODEL="m")
    check("openai: the address is required", r.returncode != 0 and "ai.url" in r.stderr, r.stderr)
    server.shutdown()

if failures: raise SystemExit(f"{len(failures)} AI checks failed")
print("AI checks passed")
