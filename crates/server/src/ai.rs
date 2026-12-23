//! Calls the AI service an administrator set up with the `ai.*` settings: the Anthropic API, Amazon
//! Bedrock (the Converse API), Google Vertex AI or any server that speaks the OpenAI chat completions API, such as a
//! self-hosted vLLM or Ollama. Prompts and answers are never logged; the audit log records who asked,
//! which skill, the model and the token counts.
use crate::config::Config;
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Map, Value as J};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::time::Duration;

pub const PROVIDERS: &[&str] = &["anthropic", "bedrock", "openai", "azure", "vertex"];
/// Anthropic models that accept the server-side fallback on a refusal.
const FALLBACK_MODELS: &[&str] = &["claude-fable-5-2", "claude-fable-5-1", "claude-fable-5", "claude-mythos-5-2", "claude-mythos-5-1", "claude-opus-5-5", "claude-opus-5", "claude-sonnet-5-5"];
const MAX_ANSWER: u64 = 8 << 20;

pub struct Ask {
    pub system: String,
    pub prompt: String,
    /// Names and descriptions of the fields to return as JSON, or empty for plain text
    pub fields: Vec<(String, String)>,
    pub max_tokens: u32,
    /// Documents to read along with the prompt
    pub docs: Vec<Doc>,
}
/// A document for the model: a PDF or picture as it is, or the text of anything else.
pub struct Doc { pub name: String, pub kind: DocKind }
pub enum DocKind { Pdf(Vec<u8>), Image(&'static str, Vec<u8>), Text(String) }

impl Doc {
    /// Reads a document as a model can take it, or says why it can't.
    pub fn new(name: &str, ext: &str, bytes: Vec<u8>) -> Result<Doc> {
        let kind = match ext {
            "pdf" if bytes.starts_with(b"%PDF-") => DocKind::Pdf(bytes),
            "png" if bytes.starts_with(b"\x89PNG") => DocKind::Image("png", bytes),
            "jpg" | "jpeg" if bytes.starts_with(&[0xff, 0xd8]) => DocKind::Image("jpeg", bytes),
            "gif" if bytes.starts_with(b"GIF8") => DocKind::Image("gif", bytes),
            "webp" if bytes.len() > 12 && &bytes[8..12] == b"WEBP" => DocKind::Image("webp", bytes),
            "csv" | "tsv" => DocKind::Text(crate::excel::delimited::decode(&bytes,"")?),
            "txt" | "md" | "json" | "xml" | "html" | "log" => DocKind::Text(crate::host::decode_text(&bytes).ok_or_else(|| anyhow!("{name} isn't UTF-8 or marked UTF-16 text"))?),
            "docx" | "odt" => DocKind::Text(crate::documents::text(ext, &bytes, 2 << 20).with_context(|| format!("Papillon can't read the text of {name}"))?),
            _ => bail!("AI requests support PDF, Word, OpenDocument text, plain text and picture files; {name} is a .{ext} file"),
        };
        Ok(Doc { name: name.chars().filter(|c| !c.is_control()).take(200).collect(), kind })
    }
    fn size(&self) -> usize { match &self.kind { DocKind::Pdf(b) | DocKind::Image(_, b) => b.len(), DocKind::Text(t) => t.len() } }
}
fn b64(b: &[u8]) -> String { use base64::Engine; base64::engine::general_purpose::STANDARD.encode(b) }
/// Bedrock allows letters, numbers, spaces, hyphens, parentheses and square brackets in a document's name.
fn bedrock_name(n: &str, i: usize) -> String {
    let mut s: String = n.chars().map(|c| if c.is_ascii_alphanumeric() || "-()[]".contains(c) { c } else { ' ' }).collect();
    while s.contains("  ") { s = s.replace("  ", " ") }
    let s = s.trim();
    if s.is_empty() { format!("Document {}", i + 1) } else { format!("{s} {}", i + 1) }
}
#[derive(Debug)]
pub struct Answer { pub truncated: bool, pub text: String, pub data: Option<Map<String, J>>, pub model: String, pub input_tokens: u64, pub output_tokens: u64 }

pub fn enabled(c: &Config) -> bool { !c.get("ai.provider").is_empty() }

/// Checks the settings when a node starts, so a mistake shows up then and not at the first request.
pub fn validate(c: &Config) -> Result<()> {
    let p = c.get("ai.provider");
    if p.is_empty() { return Ok(()) }
    if !PROVIDERS.contains(&p) { bail!("ai.provider must be anthropic, bedrock, openai, azure or vertex, or empty to turn AI off") }
    if model(c).is_empty() { bail!("ai.model must name a model for ai.provider={p}") }
    if p == "bedrock" && c.get("ai.region").is_empty() { bail!("ai.provider=bedrock needs ai.region") }
    if p == "bedrock" && c.get("ai.aws-access-key").is_empty() != c.get("ai.aws-secret-key").is_empty() { bail!("ai.provider=bedrock needs both ai.aws-access-key and ai.aws-secret-key, or neither to use the platform's credentials") }
    // Plain http only to this machine, such as a local proxy that encrypts onward
    let local = ["http://127.0.0.1", "http://localhost", "http://[::1]"].iter().any(|l| c.get("ai.url").strip_prefix(l).is_some_and(|r| r.is_empty() || r.starts_with([':', '/'])));
    if p == "azure" && !c.get("ai.url").starts_with("https://") && !c.get("ai.url").is_empty() && !local { bail!("ai.provider=azure needs an https:// address, so the key or token is encrypted") }
    if p == "azure" && c.get("ai.url").is_empty() { bail!("ai.provider=azure needs ai.url, the resource's v1 address, such as https://contoso.openai.azure.com/openai/v1") }
    if p == "openai" && c.get("ai.url").is_empty() { bail!("ai.provider=openai needs ai.url, such as https://api.openai.com/v1 or http://ollama.internal:11434/v1") }
    // The Google token works on every Google API the account may use, so it goes only to Vertex itself (or a local proxy)
    if p == "vertex" && !c.get("ai.url").is_empty() {
        let host = url::Url::parse(c.get("ai.url")).ok().and_then(|u| u.host_str().map(str::to_ascii_lowercase)).unwrap_or_default();
        let ok = host == "aiplatform.googleapis.com" || host.ends_with("-aiplatform.googleapis.com") || host.ends_with(".p.googleapis.com")
            || ["localhost", "127.0.0.1", "[::1]"].contains(&host.as_str());
        if !ok { bail!("ai.url for ai.provider=vertex must be a Vertex AI address, such as https://us-east5-aiplatform.googleapis.com, or a Private Service Connect address ending in .p.googleapis.com") }
    }
    let u = url(c);
    if p == "vertex" {
        for k in ["ai.region", "ai.project"] {
            let v = c.get(k);
            if v.is_empty() || !v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') { bail!("ai.provider=vertex needs a valid {k}") }
        }
        google_url(&u).context("Invalid Vertex ai.url: use https:// or loopback")?;
    }
    if !u.starts_with("https://") && !u.starts_with("http://") { bail!("ai.url must start with https:// or http://") }
    if u.contains('?') || u.contains('#') { bail!("ai.url can't have a query or fragment") }
    if u.split("://").nth(1).unwrap_or("").split('/').next().unwrap_or("").contains('@') { bail!("ai.url can't hold a user name or password. Use ai.api-key") }
    if !matches!(c.get("ai.plan-images"), "true" | "false") { bail!("ai.plan-images must be true or false") }
    if c.int("ai.max-concurrent") == 0 { bail!("ai.max-concurrent must be a whole number above 0") }
    for k in ["ai.max-tokens", "ai.timeout-seconds", "ai.max-prompt-chars", "ai.max-document-mb"] { if c.int(k) == 0 { bail!("{k} must be a whole number above 0") } }
    if c.int("ai.timeout-seconds") > 600 { bail!("ai.timeout-seconds must be at most 600") }
    Ok(())
}

fn model(c: &Config) -> String {
    let m = c.get("ai.model");
    if !m.is_empty() { return m.into() }
    if c.get("ai.provider") == "anthropic" { "claude-opus-5-5".into() } else { String::new() }
}
fn url(c: &Config) -> String {
    let u = c.get("ai.url").trim_end_matches('/');
    if !u.is_empty() { return u.into() }
    match c.get("ai.provider") {
        "vertex" if c.get("ai.region") == "global" => "https://aiplatform.googleapis.com".into(),
        "vertex" => format!("https://{}-aiplatform.googleapis.com", c.get("ai.region")),
        "anthropic" => "https://api.anthropic.com".into(), "bedrock" => format!("https://bedrock-runtime.{}.amazonaws.com", c.get("ai.region")), _ => String::new() }
}

fn images(c: &Config) -> Result<()> {
    if !PROVIDERS.contains(&c.get("ai.provider")) { bail!("This provider cannot send pictures") }
    if !c.on("ai.plan-images") { bail!("Pictures are disabled for this model by ai.plan-images") }
    Ok(())
}

// Check the padded size without allocating the encoded string. Compatible
// servers have no common limit. Retain Papillon's file cap for those adapters.
fn picture_limits(c: &Config) -> (u64, u64) {
    let document = c.int("ai.max-document-mb").saturating_mul(1 << 20);
    let (encoded, file) = match c.get("ai.provider") {
        "anthropic" | "vertex" => (10 << 20, document),
        "bedrock" => (5 << 20, document),
        "openai" | "azure" => ((5u64 << 20).div_ceil(3) * 4, document.min(5 << 20)),
        _ => (0, 0),
    };
    (encoded, file)
}

pub fn oversized_picture(c: &Config, bytes: usize) -> Option<String> {
    let (encoded, file) = picture_limits(c);
    let raw = bytes as u64;
    if raw > file || raw.div_ceil(3) * 4 > encoded {
        let max = file.min(encoded / 4 * 3);
        return Some(format!("Choose a picture up to {} MiB for {}", max as f64 / 1048576., c.get("ai.provider")));
    }
    None
}

/// What the admin console shows: never the key.
pub fn status(c: &Config) -> J {
    if !enabled(c) { return json!({ "enabled": false }) }
    // Reserve 256 KiB of the HTTP body for a JSON-escaped plan and instructions.
    let (encoded, file) = picture_limits(c);
    let body = (c.int("upload.max-mb") << 20) + (768 << 10);
    let picture = file.min(encoded.min(body) / 4 * 3);
    json!({ "enabled": true, "pictureDisabled": images(c).err().map(|e| e.to_string()), "pictureMiB": picture as f64 / 1048576.,
        "provider": c.get("ai.provider"), "model": model(c), "valid": validate(c).err().map(|e| e.to_string()) })
}

impl Ask {
    pub fn prompt_chars(&self) -> usize {
        self.system.chars().count() + self.prompt.chars().count()
            + self.docs.iter().map(|d| if let DocKind::Text(t) = &d.kind { t.chars().count() } else { 0 }).sum::<usize>()
    }
}

/// Asks the configured service. Errors never contain the key or the prompt. An error's own message is
/// fit for anyone; its cause, shown with `{:#}`, has the service's details for administrators.
/// The checks a request must pass before it is sent, or counted against anyone's limit.
pub fn check(c: &Config, a: &Ask) -> Result<()> {
    validate(c)?;
    if !enabled(c) { bail!("AI is turned off. An administrator can set it up with the ai.* settings") }
    let chars = a.prompt_chars();
    for doc in &a.docs {
        if let DocKind::Image(_, bytes) = &doc.kind {
            images(c)?;
            if let Some(reason) = oversized_picture(c, bytes.len()) { bail!("{reason}") }
        }
    }
    if chars as u64 > c.int("ai.max-prompt-chars") { bail!("The prompt has {chars} characters; ai.max-prompt-chars allows {}", c.int("ai.max-prompt-chars")) }
    if a.prompt.trim().is_empty() { bail!("The prompt is empty") }
    if a.docs.len() > 20 { bail!("An AI request can send at most 20 documents at once") }
    let doc_bytes: usize = a.docs.iter().map(Doc::size).sum();
    if doc_bytes as u64 > c.int("ai.max-document-mb") << 20 { bail!("The documents add up to {} MiB; ai.max-document-mb allows {}", doc_bytes >> 20, c.int("ai.max-document-mb")) }
    if a.docs.iter().any(|d| matches!(d.kind, DocKind::Pdf(_))) && matches!(c.get("ai.provider"), "openai" | "azure") { bail!("This AI service takes pictures and text, not PDF files. Anthropic, Vertex and Bedrock read PDFs") }
    Ok(())
}

pub fn ask(c: &Config, a: &Ask) -> Result<Answer> {
    check(c, a)?;
    let max = (a.max_tokens.max(1) as u64).min(c.int("ai.max-tokens"));
    let (model, base) = (model(c), url(c));
    let agent = crate::tls::http().redirects(0).timeout(Duration::from_secs(c.int("ai.timeout-seconds"))).build();
    let system = if a.fields.is_empty() { a.system.clone() } else {
        let list: String = a.fields.iter().map(|(n, d)| format!("\n- {n}: {d}")).collect();
        format!("{}\n\nAnswer with only a JSON object with these string fields:{list}", a.system).trim().to_string()
    };
    let key = c.get("ai.api-key");
    let (status, body) = match c.get("ai.provider") {
        "anthropic" | "vertex" => {
            let mut content: Vec<J> = a.docs.iter().map(|d| match &d.kind {
                DocKind::Pdf(b) => json!({ "type": "document", "title": d.name, "source": { "type": "base64", "media_type": "application/pdf", "data": b64(b) } }),
                DocKind::Image(t, b) => json!({ "type": "image", "source": { "type": "base64", "media_type": format!("image/{t}"), "data": b64(b) } }),
                DocKind::Text(t) => json!({ "type": "document", "title": d.name, "source": { "type": "text", "media_type": "text/plain", "data": t } }),
            }).collect();
            content.push(json!({ "type": "text", "text": a.prompt }));
            let mut b = json!({ "model": model, "max_tokens": max, "messages": [{ "role": "user", "content": if a.docs.is_empty() { json!(a.prompt) } else { json!(content) } }] });
            if !system.is_empty() { b["system"] = json!(system) }
            if c.get("ai.provider") == "vertex" {
                let stream = c.on("ai.vertex-stream");
                let method = if stream { "streamRawPredict" } else { "rawPredict" };
                let path = format!("{base}/v1/projects/{}/locations/{}/publishers/anthropic/models/{}:{method}", c.get("ai.project"), c.get("ai.region"), encode(&model).replace("%40", "@"));
                b.as_object_mut().unwrap().remove("model");
                b["anthropic_version"] = json!("vertex-2023-10-16");
                if stream { b["stream"] = json!(true) }
                let r = agent.post(&path).set("content-type", "application/json").set("authorization", &format!("Bearer {}", google_token()?));
                let (code, body) = send(r, &b)?;
                if stream && (200..300).contains(&code) { (code, vertex_answer(&body)?.to_string()) } else { (code, body) }
            } else {
                if !a.fields.is_empty() { b["output_config"] = json!({ "format": { "type": "json_schema", "schema": schema(&a.fields) } }) }
                let mut r = agent.post(&format!("{base}/v1/messages")).set("content-type", "application/json").set("anthropic-version", "2026-10-21");
                if !key.is_empty() { r = r.set("x-api-key", key) }
                if FALLBACK_MODELS.contains(&model.as_str()) && c.on("ai.fallbacks") { b["fallbacks"] = json!("default"); r = r.set("anthropic-beta", "server-side-fallback-2026-07-01") }
                send(r, &b)?
            }
        }
        "bedrock" => {
            let mut content: Vec<J> = a.docs.iter().enumerate().map(|(i, d)| match &d.kind {
                DocKind::Pdf(b) => json!({ "document": { "format": "pdf", "name": bedrock_name(&d.name, i), "source": { "bytes": b64(b) } } }),
                DocKind::Image(t, b) => json!({ "image": { "format": t, "source": { "bytes": b64(b) } } }),
                DocKind::Text(t) => json!({ "document": { "format": "txt", "name": bedrock_name(&d.name, i), "source": { "bytes": b64(t.as_bytes()) } } }),
            }).collect();
            content.push(json!({ "text": a.prompt }));
            let mut b = json!({ "messages": [{ "role": "user", "content": content }], "inferenceConfig": { "maxTokens": max } });
            if !system.is_empty() { b["system"] = json!([{ "text": system }]) }
            let rest = base.split("://").nth(1).unwrap_or("");
            let (authority, prefix) = rest.split_once('/').map_or((rest, ""), |(a, p)| (a, p));
            // A proxy or private endpoint can add a path in front: it is part of what is signed
            let path = format!("{}/model/{}/converse", if prefix.is_empty() { String::new() } else { format!("/{}", prefix.trim_matches('/')) }, encode(&model));
            let body = b.to_string();
            let mut r = agent.post(&format!("{}://{authority}{path}", base.split("://").next().unwrap_or("https"))).set("content-type", "application/json");
            if !key.is_empty() { r = r.set("authorization", &format!("Bearer {key}")) } else {
                let host = authority.strip_suffix(":443").filter(|_| base.starts_with("https://")).unwrap_or(authority);
                let now = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
                let k = aws_keys(c).context("Papillon couldn't get AWS credentials for Bedrock")?;
                let auth = sigv4(&Sign { method: "POST", host, path: &path, body: body.as_bytes(), region: c.get("ai.region"), service: "bedrock", access: &k.access, secret: &k.secret, token: &k.token, now: &now });
                r = r.set("x-amz-date", &now).set("authorization", &auth);
                if !k.token.is_empty() { r = r.set("x-amz-security-token", &k.token) }
            }
            send_raw(r, &body)?
        }
        _ => {
            let mut msgs = vec![];
            if !system.is_empty() { msgs.push(json!({ "role": "system", "content": system })) }
            if a.docs.iter().any(|d| matches!(d.kind, DocKind::Pdf(_))) { bail!("This AI service takes pictures and text, not PDF files. Anthropic, Vertex and Bedrock read PDFs") }
            if a.docs.is_empty() { msgs.push(json!({ "role": "user", "content": a.prompt })) } else {
                let mut content: Vec<J> = a.docs.iter().map(|d| match &d.kind {
                    DocKind::Image(t, b) => json!({ "type": "image_url", "image_url": { "url": format!("data:image/{t};base64,{}", b64(b)) } }),
                    DocKind::Text(t) => json!({ "type": "text", "text": format!("Document: {}\n\n{t}", d.name) }),
                    DocKind::Pdf(_) => J::Null,
                }).collect();
                content.push(json!({ "type": "text", "text": a.prompt }));
                msgs.push(json!({ "role": "user", "content": content }));
            }
            let mut b = json!({ "model": model, "messages": msgs, "max_tokens": max });
            if !a.fields.is_empty() { b["response_format"] = json!({ "type": "json_object" }) }
            // Azure OpenAI takes its key as api-key; without one, a token for the platform's identity
            let azure = c.get("ai.provider") == "azure";
            let bearer = if azure && key.is_empty() { azure_token()? } else { key.to_string() };
            let request = || { let r = agent.post(&format!("{base}/chat/completions")).set("content-type", "application/json");
                if azure && !key.is_empty() { r.set("api-key", key) } else if bearer.is_empty() { r } else { r.set("authorization", &format!("Bearer {bearer}")) } };
            let (code, answer) = send(request(), &b)?;
            // OpenAI's newer models take max_completion_tokens and refuse max_tokens; vLLM, Ollama and most
            // gateways take max_tokens. Ask the usual way, and once more the other way if told to
            if code == 400 && answer.contains("max_completion_tokens") {
                if let Some(m) = b.as_object_mut() { m.remove("max_tokens"); m.insert("max_completion_tokens".into(), json!(max)); }
                send(request(), &b)?
            } else { (code, answer) }
        }
    };
    let j: J = serde_json::from_str(&body).ok().unwrap_or(J::Null);
    if !(200..300).contains(&status) {
        let why = j["error"]["message"].as_str().or(j["message"].as_str()).or(j["Message"].as_str()).map(|m| m.chars().take(300).collect::<String>()).unwrap_or_else(|| "no details".into());
        return Err(anyhow!(why).context(format!("The AI service answered HTTP {status}")))
    }
    let (text, stop, inp, out, used) = match c.get("ai.provider") {
        "anthropic" | "vertex" => (j["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect::<String>(), j["stop_reason"].as_str().unwrap_or("").to_string(), j["usage"]["input_tokens"].as_u64(), j["usage"]["output_tokens"].as_u64(), j["model"].as_str().unwrap_or(&model).to_string()),
        "bedrock" => (j["output"]["message"]["content"].as_array().into_iter().flatten().filter_map(|b| b["text"].as_str()).collect::<String>(), j["stopReason"].as_str().unwrap_or("").to_string(), j["usage"]["inputTokens"].as_u64(), j["usage"]["outputTokens"].as_u64(), model.clone()),
        _ => (j["choices"][0]["message"]["content"].as_str().unwrap_or("").to_string(), j["choices"][0]["finish_reason"].as_str().unwrap_or("").to_string(), j["usage"]["prompt_tokens"].as_u64(), j["usage"]["completion_tokens"].as_u64(), j["model"].as_str().unwrap_or(&model).to_string()),
    };
    if matches!(stop.as_str(), "refusal" | "content_filtered" | "guardrail_intervened" | "content_filter") { bail!("The AI service declined to answer this prompt") }
    if j.is_null() { bail!("The AI service sent something that isn't JSON") }
    let truncated = matches!(stop.as_str(), "max_tokens" | "length" | "max_output_tokens");
    if truncated && !a.fields.is_empty() { bail!("The answer was cut off at the token limit before it was complete. Raise the maximum tokens for this request: models that reason before answering count that toward the limit") }
    let data = if a.fields.is_empty() { None } else { Some(fields(&text, &a.fields)?) };
    // With fields, the text is the declared fields only: anything else the model added stays out of the record
    let text = match &data { Some(m) => J::Object(m.clone()).to_string(), None => text };
    Ok(Answer { truncated, text, data, model: used, input_tokens: inp.unwrap_or(0), output_tokens: out.unwrap_or(0) })
}

fn schema(f: &[(String, String)]) -> J {
    let props: Map<String, J> = f.iter().map(|(n, d)| (n.clone(), json!({ "type": "string", "description": d }))).collect();
    json!({ "type": "object", "properties": props, "required": f.iter().map(|x| &x.0).collect::<Vec<_>>(), "additionalProperties": false })
}

/// Reads the JSON object out of an answer: only the declared fields, each as text.
pub fn fields(text: &str, f: &[(String, String)]) -> Result<Map<String, J>> {
    let t = text.trim();
    let t = t.strip_prefix("```json").or_else(|| t.strip_prefix("```")).map_or(t, |x| x.trim_end().trim_end_matches("```")).trim();
    let start = t.find('{').context("The AI service didn't answer with the fields asked for")?;
    let end = t.rfind('}').filter(|e| *e > start).context("The AI service didn't answer with the fields asked for")?;
    let j: J = serde_json::from_str(&t[start..=end]).ok().filter(J::is_object).context("The AI service didn't answer with the fields asked for")?;
    Ok(f.iter().map(|(n, _)| (n.clone(), match &j[n] { J::Null => J::Null, J::String(s) => J::String(s.clone()), v => J::String(v.to_string()) })).collect())
}

fn send(r: ureq::Request, b: &J) -> Result<(u16, String)> { send_raw(r, &b.to_string()) }
fn send_raw(r: ureq::Request, b: &str) -> Result<(u16, String)> {
    match r.send_string(b) {
        Ok(r) | Err(ureq::Error::Status(_, r)) => {
            let code = r.status();
            let mut s = String::new();
            r.into_reader().take(MAX_ANSWER).read_to_string(&mut s).context("Couldn't read the AI service's answer")?;
            Ok((code, s))
        }
        // The transport error names the address, not the key or the prompt: for administrators only
        Err(e) => Err(anyhow!(e.to_string()).context("Couldn't reach the AI service")),
    }
}

/// URI encoding as AWS signs it: everything but unreserved characters.
fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

pub struct Sign<'a> { pub method: &'a str, pub host: &'a str, pub path: &'a str, pub body: &'a [u8], pub region: &'a str, pub service: &'a str, pub access: &'a str, pub secret: &'a str, pub token: &'a str, pub now: &'a str }

/// AWS Signature Version 4 for a request with no query string. Returns the Authorization header.
pub fn sigv4(s: &Sign) -> String {
    use ring::hmac;
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    let mac = |k: &[u8], d: &str| hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, k), d.as_bytes()).as_ref().to_vec();
    // Services other than S3 sign each path segment encoded a second time
    let uri: String = s.path.split('/').map(encode).collect::<Vec<_>>().join("/");
    let mut headers = vec![("host", s.host.to_string()), ("x-amz-date", s.now.to_string())];
    if !s.token.is_empty() { headers.push(("x-amz-security-token", s.token.to_string())) }
    if s.method != "GET" { headers.insert(0, ("content-type", "application/json".into())) }
    let signed = headers.iter().map(|h| h.0).collect::<Vec<_>>().join(";");
    let canon_h: String = headers.iter().map(|(k, v)| format!("{k}:{}\n", v.trim())).collect();
    let req = format!("{}\n{uri}\n\n{canon_h}\n{signed}\n{}", s.method, hex(&Sha256::digest(s.body)));
    let day = &s.now[..8];
    let scope = format!("{day}/{}/{}/aws4_request", s.region, s.service);
    let to_sign = format!("AWS4-HMAC-SHA256\n{}\n{scope}\n{}", s.now, hex(&Sha256::digest(req.as_bytes())));
    let k = mac(format!("AWS4{}", s.secret).as_bytes(), day);
    let k = mac(&k, s.region);
    let k = mac(&k, s.service);
    let k = mac(&k, "aws4_request");
    format!("AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed}, Signature={}", s.access, hex(&mac(&k, &to_sign)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn picture_limits_before_metering() {
        let dir = std::env::temp_dir().join(format!("pp-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("conf")).unwrap();
        for (provider, mib) in [("anthropic", 7.5), ("vertex", 7.5), ("bedrock", 3.75), ("azure", 5.), ("openai", 5.)] {
            let config = format!("ai.provider={provider}\nai.model=test\nai.region=test\nai.project=test\nai.url=http://localhost\n");
            let load = |extra: &str| {
                std::fs::write(dir.join("conf/custom.properties"), format!("{config}{extra}")).unwrap();
                Config::from_dir(&dir).unwrap()
            };
            let cfg = load("");
            assert_eq!(status(&cfg)["pictureMiB"], mib);
            let limit = (mib * 1048576.) as usize;
            let doc = |size| Doc { name: "a.png".into(), kind: DocKind::Image("png", vec![0; size]) };
            let mut ask = Ask { system: String::new(), prompt: "test".into(), fields: vec![], max_tokens: 10, docs: vec![doc(limit), doc(limit)] };
            check(&cfg, &ask).unwrap();
            ask.docs[1] = doc(limit + 1);
            assert!(check(&cfg, &ask).unwrap_err().to_string().contains("picture"));
            ask.docs[1] = doc(1);
            assert!(check(&load("ai.plan-images=false"), &ask).unwrap_err().to_string().contains("disabled"));
            assert_eq!(status(&load("ai.max-document-mb=2"))["pictureMiB"], 2.);
            assert_eq!(status(&load("upload.max-mb=3"))["pictureMiB"], 2.8125);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn signs_like_aws() {
        // The get-vanilla case from AWS's Signature Version 4 test suite
        let a = sigv4(&Sign { method: "GET", host: "example.amazonaws.com", path: "/", body: b"", region: "us-east-1", service: "service", access: "AKIDEXAMPLE", secret: "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY", token: "", now: "20150830T123600Z" });
        assert_eq!(a, "AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20150830/us-east-1/service/aws4_request, SignedHeaders=host;x-amz-date, Signature=5fa00fa31553b73ebf1942676e86291e8372ff2a2260956d9b8aae1d763fbf31");
    }
    #[test]
    fn model_ids_are_encoded() { assert_eq!(encode("anthropic.claude-x:0"), "anthropic.claude-x%3A0") }
    #[test]
    fn reads_only_declared_fields() {
        let f = vec![("category".to_string(), String::new()), ("summary".to_string(), String::new())];
        let m = fields("```json\n{\"category\": \"Roof\", \"summary\": 3, \"extra\": \"{{rule!x()}}\"}\n```", &f).unwrap();
        assert_eq!(J::Object(m), json!({ "category": "Roof", "summary": "3" }));
        assert!(fields("I can't do that", &f).is_err());
    }
}

/// One of a node's places for an AI request, given back when dropped. Waits up to 10 seconds for one.
struct Place;
static AI_PLACES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
impl Place {
    fn take(max: usize) -> Option<Place> {
        use std::sync::atomic::Ordering::SeqCst;
        for _ in 0..100 {
            if AI_PLACES.try_update(SeqCst, SeqCst, |n| (n < max).then_some(n + 1)).is_ok() { return Some(Place) }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        None
    }
}
impl Drop for Place { fn drop(&mut self) { AI_PLACES.fetch_sub(1, std::sync::atomic::Ordering::SeqCst); } }

/// Cheap preflight for expensive prompt preparation. metered checks again under
/// the reservation lock, so concurrent requests cannot overspend the quota.
pub(crate) fn at_limit(c: &mut impl postgres::GenericClient, who: &str, limit: i64) -> Result<bool> {
    if limit <= 0 { return Ok(false) }
    let n: i64 = c.query_one("select count(*) from pp_audit where username=$1 and action='ai skill' and detail='asking' and at > now() - interval '1 hour'", &[&who])?.get(0);
    Ok(n >= limit)
}

/// Asks the AI service for a person, within this node's places and their hourly limit, and records it in
/// the audit log with its token counts. Err is a short title and a message to show; Ok holds the service's
/// answer or its public error.
pub fn metered(app: &crate::App, who: &str, target: &str, ask: &Ask) -> std::result::Result<Result<Answer>, (&'static str, String)> {
    metered_with_detail(app, who, target, ask, "")
}

pub fn metered_with_detail(app: &crate::App, who: &str, target: &str, ask: &Ask, metadata: &str) -> std::result::Result<Result<Answer>, (&'static str, String)> {
    let cfg = &app.cfg;
    // Refusals cost nothing: they aren't sent, so they don't count toward the limit
    if let Err(e) = check(cfg, ask) { return Ok(Err(e)) }
    // A place among this node's AI requests, so slow answers can't hold every thread and connection
    let Some(_place) = Place::take(cfg.int("ai.max-concurrent") as usize) else { return Err(("The AI service is busy", "Too many AI requests are waiting on this server. Try again in a moment".into())) };
    // Reserve the call before sending it, on its own connection: the row survives a form, test run or
    // step that rolls back, and parallel calls can't all pass the hourly limit
    let limit = cfg.int("ai.calls-per-user-hour") as i64;
    let reserved = (|| -> Result<bool> {
        let mut c = app.pool.get_timeout(Duration::from_secs(10))?;
        let mut t = c.transaction()?;
        t.execute("select pg_advisory_xact_lock(hashtext('papillon ai ' || $1))", &[&who])?;
        if at_limit(&mut t, who, limit)? { return Ok(false) }
        crate::store::audit(&mut t,who,"ai skill",target,"asking")?;
        t.commit()?;
        Ok(true)
    })().map_err(|e| { app.log.error(&format!("Couldn't reserve AI request {target} for {who}: {e:#}")); ("The AI service couldn't answer", "Papillon couldn't record the request. Try again in a moment".to_string()) })?;
    if !reserved { return Err(("Too many AI requests", format!("{who} has made the most AI requests ai.calls-per-user-hour allows in an hour ({limit})"))) };
    app.log.audit(who, "", "ai skill", target);
    let r = self::ask(cfg, ask);
    let mut detail = match &r { Ok(a) => format!("{} {}: {} tokens in, {} out", cfg.get("ai.provider"), a.model, a.input_tokens, a.output_tokens), Err(e) => format!("{}: failed: {e}", cfg.get("ai.provider")) };
    detail.push_str(metadata);
    if let Err(e) = &r { app.log.error(&format!("AI request {target} for {who}: {e:#}")) }
    app.pool.get_timeout(Duration::from_secs(10)).map_err(anyhow::Error::from)
        .and_then(|mut c| crate::store::audit(&mut *c,who,"ai skill",target,&detail))
        .map_err(|e| { app.log.error(&format!("Couldn't record AI request {target}: {e}")); ("Audit failed","Could not record the AI result".to_owned()) })?;
    Ok(r)
}

/// AWS credentials for signing, and when they stop working.
#[derive(Clone)]
struct AwsKeys { access: String, secret: String, token: String, until: Option<chrono::DateTime<chrono::Utc>> }
static AWS_KEYS: std::sync::Mutex<Option<AwsKeys>> = std::sync::Mutex::new(None);

/// Keys from the settings, or else the platform's, as AWS's own tools find them: EKS Pod Identity or ECS
/// container credentials, then a Kubernetes service account's web identity (IRSA), then the EC2 instance
/// role. Platform keys are kept until five minutes before they expire.
fn aws_keys(c: &Config) -> Result<AwsKeys> {
    if !c.get("ai.aws-access-key").is_empty() {
        return Ok(AwsKeys { access: c.get("ai.aws-access-key").into(), secret: c.get("ai.aws-secret-key").into(), token: c.get("ai.aws-session-token").into(), until: None })
    }
    let mut kept = AWS_KEYS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(k) = kept.as_ref().filter(|k| k.until.is_some_and(|u| u - chrono::Duration::minutes(5) > chrono::Utc::now())) { return Ok(k.clone()) }
    let k = platform_keys(c)?;
    *kept = Some(k.clone());
    Ok(k)
}

fn platform_keys(c: &Config) -> Result<AwsKeys> {
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let agent = crate::tls::http().redirects(0).timeout(Duration::from_secs(5)).build();
    let read = |r: ureq::Request| -> Result<String> { let mut s = String::new(); r.call()?.into_reader().take(1 << 16).read_to_string(&mut s)?; Ok(s) };
    let from_json = |s: &str, token: &str| -> Result<AwsKeys> {
        let j: J = serde_json::from_str(s).context("The credentials weren't JSON")?;
        let get = |k: &str| j[k].as_str().map(str::to_string).with_context(|| format!("The credentials have no {k}"));
        Ok(AwsKeys { access: get("AccessKeyId")?, secret: get("SecretAccessKey")?, token: get(token).unwrap_or_default(), until: j["Expiration"].as_str().and_then(|e| e.parse().ok()) })
    };
    // EKS Pod Identity and ECS
    if let Some(url) = env("AWS_CONTAINER_CREDENTIALS_FULL_URI").or_else(|| env("AWS_CONTAINER_CREDENTIALS_RELATIVE_URI").map(|p| format!("http://169.254.170.2{p}"))) {
        let mut r = agent.get(&url);
        let auth = match env("AWS_CONTAINER_AUTHORIZATION_TOKEN_FILE") { Some(f) => Some(std::fs::read_to_string(f).context("Couldn't read AWS_CONTAINER_AUTHORIZATION_TOKEN_FILE")?.trim().to_string()), None => env("AWS_CONTAINER_AUTHORIZATION_TOKEN") };
        if let Some(a) = auth { r = r.set("authorization", &a) }
        return read(r).context("Couldn't get container credentials").and_then(|s| from_json(&s, "Token"));
    }
    // A Kubernetes service account's token, exchanged with STS for the role it may assume
    if let (Some(file), Some(role)) = (env("AWS_WEB_IDENTITY_TOKEN_FILE"), env("AWS_ROLE_ARN")) {
        let token = std::fs::read_to_string(&file).context("Couldn't read AWS_WEB_IDENTITY_TOKEN_FILE")?;
        let sts = env("AWS_ENDPOINT_URL_STS").unwrap_or_else(|| format!("https://sts.{}.amazonaws.com", c.get("ai.region")));
        let session = env("AWS_ROLE_SESSION_NAME").unwrap_or_else(|| "papillon".into());
        let body = format!("Action=AssumeRoleWithWebIdentity&Version=2011-06-15&RoleArn={}&RoleSessionName={}&WebIdentityToken={}", encode(&role), encode(&session), encode(token.trim()));
        let xml = match agent.post(sts.trim_end_matches('/')).set("content-type", "application/x-www-form-urlencoded").send_string(&body) {
            Ok(r) => { let mut s = String::new(); r.into_reader().take(1 << 16).read_to_string(&mut s)?; s }
            Err(ureq::Error::Status(code, _)) => bail!("STS refused the web identity ({code}): check AWS_ROLE_ARN and the role's trust policy"),
            Err(e) => return Err(anyhow!(e.to_string()).context("Couldn't reach STS")),
        };
        papillon_package::xml::check_depth(&xml, 128)?;
        let doc = roxmltree::Document::parse(&xml).context("STS's answer wasn't XML")?;
        let get = |k: &str| doc.descendants().find(|n| n.has_tag_name(k)).and_then(|n| n.text()).map(str::to_string).with_context(|| format!("STS's answer has no {k}"));
        return Ok(AwsKeys { access: get("AccessKeyId")?, secret: get("SecretAccessKey")?, token: get("SessionToken")?, until: get("Expiration").ok().and_then(|e| e.parse().ok()) });
    }
    // The EC2 instance role, through IMDSv2
    if env("AWS_EC2_METADATA_DISABLED").is_some_and(|v| v.eq_ignore_ascii_case("true")) { bail!("Set ai.api-key, ai.aws-access-key and ai.aws-secret-key, or run Papillon with an AWS role") }
    let imds = env("AWS_EC2_METADATA_SERVICE_ENDPOINT").unwrap_or_else(|| "http://169.254.169.254".into());
    let imds = imds.trim_end_matches('/');
    let quick = crate::tls::http().redirects(0).timeout(Duration::from_secs(2)).build();
    let token = quick.put(&format!("{imds}/latest/api/token")).set("x-aws-ec2-metadata-token-ttl-seconds", "21600").call()
        .map_err(|e| anyhow!(e.to_string())).context("No AWS credentials: set ai.api-key or ai.aws-access-key and ai.aws-secret-key, or give Papillon an AWS role (EKS Pod Identity, IRSA or an EC2 instance role)")?
        .into_string()?;
    let base = format!("{imds}/latest/meta-data/iam/security-credentials/");
    let role = read(quick.get(&base).set("x-aws-ec2-metadata-token", &token)).context("This instance has no IAM role")?;
    let role = role.lines().next().unwrap_or("").trim();
    if role.is_empty() { bail!("This instance has no IAM role") }
    read(quick.get(&format!("{base}{}", encode(role))).set("x-aws-ec2-metadata-token", &token)).context("Couldn't get the instance role's credentials").and_then(|s| from_json(&s, "Token"))
}

/// An Entra ID token for Azure OpenAI, for the identity Papillon runs as, kept until five minutes before it
/// expires: AKS workload identity, then App Service or Container Apps managed identity, then a VM's.
static AZURE_TOKEN: std::sync::Mutex<Option<(String, chrono::DateTime<chrono::Utc>)>> = std::sync::Mutex::new(None);
const AZURE_RESOURCE: &str = "https://cognitiveservices.azure.com";
fn azure_token() -> Result<String> {
    let mut kept = AZURE_TOKEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((t, _)) = kept.as_ref().filter(|(_, u)| *u - chrono::Duration::minutes(5) > chrono::Utc::now()) { return Ok(t.clone()) }
    let (t, secs) = azure_platform_token()?;
    *kept = Some((t.clone(), chrono::Utc::now() + chrono::Duration::seconds(secs)));
    Ok(t)
}
fn azure_platform_token() -> Result<(String, i64)> {
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let agent = crate::tls::http().redirects(0).timeout(Duration::from_secs(5)).build();
    let parse = |s: String| -> Result<(String, i64)> {
        let j: J = serde_json::from_str(&s).context("The token answer wasn't JSON")?;
        let t = j["access_token"].as_str().context("The token answer has no access_token")?.to_string();
        // expires_in is seconds from now; managed identity gives expires_on, seconds since 1970, often as text
        let num = |v: &J| v.as_i64().or_else(|| v.as_str().and_then(|x| x.parse().ok()));
        let secs = num(&j["expires_in"]).or_else(|| num(&j["expires_on"]).map(|on| on - chrono::Utc::now().timestamp())).unwrap_or(300);
        Ok((t, secs))
    };
    let read = |r: std::result::Result<ureq::Response, ureq::Error>, what: &str| -> Result<String> {
        match r {
            Ok(r) => { let mut s = String::new(); r.into_reader().take(1 << 16).read_to_string(&mut s)?; Ok(s) }
            Err(ureq::Error::Status(code, _)) => bail!("{what} refused the token request ({code}): check the identity's role on the Azure OpenAI resource"),
            Err(e) => Err(anyhow!(e.to_string()).context(format!("Couldn't reach {what}"))),
        }
    };
    // AKS workload identity: the service account's token, exchanged with Entra ID
    if let (Some(file), Some(client), Some(tenant)) = (env("AZURE_FEDERATED_TOKEN_FILE"), env("AZURE_CLIENT_ID"), env("AZURE_TENANT_ID")) {
        let assertion = std::fs::read_to_string(&file).context("Couldn't read AZURE_FEDERATED_TOKEN_FILE")?;
        let authority = env("AZURE_AUTHORITY_HOST").unwrap_or_else(|| "https://login.microsoftonline.com".into());
        let body = format!("grant_type=client_credentials&client_id={}&scope={}&client_assertion_type={}&client_assertion={}",
            encode(&client), encode(&format!("{AZURE_RESOURCE}/.default")), encode("urn:ietf:params:oauth:client-assertion-type:jwt-bearer"), encode(assertion.trim()));
        let r = agent.post(&format!("{}/{}/oauth2/v2.0/token", authority.trim_end_matches('/'), encode(&tenant))).set("content-type", "application/x-www-form-urlencoded").send_string(&body);
        return parse(read(r, "Entra ID")?);
    }
    // App Service, Functions and Container Apps
    if let (Some(endpoint), Some(header)) = (env("IDENTITY_ENDPOINT"), env("IDENTITY_HEADER")) {
        let mut r = agent.get(&endpoint).query("api-version", "2019-08-01").query("resource", AZURE_RESOURCE).set("x-identity-header", &header);
        if let Some(id) = env("AZURE_CLIENT_ID") { r = r.query("client_id", &id) }
        return parse(read(r.call(), "the managed identity endpoint")?);
    }
    // A virtual machine's managed identity
    let imds = env("AZURE_POD_IDENTITY_AUTHORITY_HOST").unwrap_or_else(|| "http://169.254.169.254".into());
    let quick = crate::tls::http().redirects(0).timeout(Duration::from_secs(2)).build();
    let mut r = quick.get(&format!("{}/metadata/identity/oauth2/token", imds.trim_end_matches('/'))).query("api-version", "2018-02-01").query("resource", AZURE_RESOURCE).set("metadata", "true");
    if let Some(id) = env("AZURE_CLIENT_ID") { r = r.query("client_id", &id) }
    let s = read(r.call(), "the instance metadata service").context("No Azure credentials: set ai.api-key, or give Papillon a managed identity or AKS workload identity with access to the resource")?;
    parse(s)
}

// Only the platform metadata service uses plain HTTP away from loopback.
fn google_url(s: &str) -> Result<()> {
    let u = url::Url::parse(s).map_err(|_| anyhow!("Invalid Google endpoint"))?;
    let local = match u.host() {
        Some(url::Host::Domain("localhost")) => true,
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    };
    if !(u.scheme() == "https" || (local && u.scheme() == "http")) || u.password().is_some() || !u.username().is_empty() || u.query().is_some() || u.fragment().is_some() {
        bail!("Google endpoints require https:// or loopback, without credentials, query or fragment")
    }
    Ok(())
}

static GOOGLE_TOKEN: std::sync::Mutex<Option<(String, chrono::DateTime<chrono::Utc>)>> = std::sync::Mutex::new(None);
fn google_token() -> Result<String> {
    let mut kept = GOOGLE_TOKEN.lock().unwrap_or_else(|e| e.into_inner());
    let now = chrono::Utc::now();
    if let Some((t, _)) = kept.as_ref().filter(|(_, u)| *u > now + chrono::Duration::minutes(5)) { return Ok(t.clone()) }
    let agent = crate::tls::http().redirects(0).timeout(Duration::from_secs(10)).build();
    let response = if let Some(file) = std::env::var_os("GOOGLE_APPLICATION_CREDENTIALS") {
        use jsonwebtoken::{Algorithm, EncodingKey, Header};
        let data = std::fs::read(file).context("Couldn't read GOOGLE_APPLICATION_CREDENTIALS")?;
        let j: J = serde_json::from_slice(&data).context("Expected Google service account JSON")?;
        if j["type"] != "service_account" { bail!("GOOGLE_APPLICATION_CREDENTIALS must name a service account key file") }
        let uri = j["token_uri"].as_str().unwrap_or("https://oauth2.googleapis.com/token");
        google_url(uri)?;
        let mut header = Header::new(Algorithm::RS256);
        header.kid = j["private_key_id"].as_str().map(String::from);
        let email = j["client_email"].as_str().context("Missing service account client_email")?;
        let key = EncodingKey::from_rsa_pem(j["private_key"].as_str().context("Missing service account private_key")?.as_bytes())
            .map_err(|_| anyhow!("Invalid Google service account private key"))?;
        let claims = json!({"iss":email, "aud":uri, "scope":"https://www.googleapis.com/auth/cloud-platform",
            "iat":now.timestamp(), "exp":now.timestamp()+3600});
        let jwt = jsonwebtoken::encode(&header, &claims, &key).context("Couldn't sign Google service account assertion")?;
        agent.post(uri).send_form(&[("grant_type","urn:ietf:params:oauth:grant-type:jwt-bearer"),("assertion",&jwt)])
    } else {
        let host = std::env::var("GCE_METADATA_HOST").unwrap_or_else(|_| "metadata.google.internal".into());
        let base = if host.contains("://") { host } else { format!("http://{host}") };
        if !matches!(base.as_str(), "http://metadata.google.internal" | "http://169.254.169.254") { google_url(&base)? }
        agent.get(&format!("{}/computeMetadata/v1/instance/service-accounts/default/token", base.trim_end_matches('/')))
            .set("Metadata-Flavor", "Google").timeout(Duration::from_secs(3)).call()
    };
    let r = match response {
        Ok(r) if r.status() == 200 => r,
        Ok(r) | Err(ureq::Error::Status(_, r)) => bail!("Google refused the token request ({})", r.status()),
        Err(_) => bail!("Couldn't reach Google token service. Check workload identity or GOOGLE_APPLICATION_CREDENTIALS"),
    };
    let j: J = serde_json::from_reader(r.into_reader().take(65536)).context("Invalid Google token response")?;
    let token = j["access_token"].as_str().filter(|t| !t.is_empty() && !t.contains(char::is_whitespace)).context("Invalid Google access_token")?;
    let secs = j["expires_in"].as_i64().filter(|s| *s > 0).context("Invalid Google expires_in")?;
    *kept = Some((token.into(), now + chrono::Duration::seconds(secs.min(86400))));
    Ok(token.into())
}

// Skills return one complete answer. Never accept a partial stream as a successful result.
fn vertex_answer(body: &str) -> Result<J> {
    let mut answer = J::Null;
    let mut text = String::new();
    for data in body.lines().filter_map(|l| l.strip_prefix("data:")) {
        let event: J = serde_json::from_str(data).context("Invalid Vertex stream event")?;
        match event["type"].as_str().unwrap_or("") {
            "message_start" if event["message"].is_object() && event["message"]["usage"].is_object() => answer = event["message"].clone(),
            "message_start" => bail!("Invalid Vertex message"),
            "content_block_start" => text.push_str(event["content_block"]["text"].as_str().unwrap_or("")),
            "content_block_delta" => text.push_str(event["delta"]["text"].as_str().unwrap_or("")),
            "message_delta" if answer.is_object() => {
                answer["stop_reason"] = event["delta"]["stop_reason"].clone();
                answer["usage"]["output_tokens"] = event["usage"]["output_tokens"].clone();
            }
            "message_stop" if answer["stop_reason"].is_string() => {
                answer["content"] = json!([{"type":"text","text":text}]);
                return Ok(answer)
            }
            "error" => bail!("Vertex reported a streaming error"),
            _ => (),
        }
    }
    bail!("Incomplete Vertex stream")
}
