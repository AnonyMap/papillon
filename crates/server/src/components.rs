//! Appian component ZIPs. Only a self-contained sandbox document leaves the server.
use crate::{
    db::Conn,
    http::{deny, Resp},
    office,
};
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value as J};
use std::collections::HashSet;

const BRIDGE: &str = include_str!("component-bridge.js");

fn identifier(name: &str) -> bool {
    name.len() <= 100
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !matches!(name, "constructor" | "prototype")
}

fn compile(parts: &office::Parts, base: &str, entry: &str) -> Result<String> {
    let path = format!("{base}{entry}");
    let html = std::str::from_utf8(parts.get(&path).context("Missing component entry point")?)?;
    let dir = &path[..=path.rfind('/').unwrap()];
    // Inline only ZIP-local JS and CSS. Remote URLs and other resources stay blocked by CSP.
    let attr = regex::Regex::new(r#"(?i)\b(src|href)\s*=\s*["']([^"']+)["']"#)?;
    let mut out = format!("<!doctype html><meta charset=utf-8><script>{BRIDGE}</script>");
    let mut at = 0;
    for cap in attr.captures_iter(html) {
        let m = cap.get(0).unwrap();
        out.push_str(&html[at..m.start()]);
        let file = cap[2].strip_prefix("./").unwrap_or(&cap[2]);
        if file.contains("APPIAN_JS_SDK_URI") {
            // The bridge is installed before all plug-in scripts.
        } else if file.ends_with(".js") || file.ends_with(".css") {
            let data = parts.get(&format!("{dir}{file}")).context("Missing bundled JS or CSS")?;
            let mime = if file.ends_with(".js") { "text/javascript" } else { "text/css" };
            ensure!(out.len() + data.len() * 2 <= 16 << 20, "Component too large");
            out.push_str(&format!(r#"{}="data:{mime};base64,{}""#, &cap[1], STANDARD.encode(data)));
        } else {
            out.push_str(m.as_str());
        }
        at = m.end();
    }
    out.push_str(&html[at..]);
    ensure!(out.len() <= 16 << 20, "Component too large");
    // Package inline scripts as data too, so the response needs neither
    // unsafe-inline nor a host allowlist for scripts (including event handlers).
    let scripts = regex::Regex::new(r"(?is)<script\b([^>]*)>(.*?)</script\s*>")?;
    let src = regex::Regex::new(r"(?i)\bsrc\s*=")?;
    let result = scripts.replace_all(&out, |cap: &regex::Captures| {
        if src.is_match(&cap[1]) || cap[2].trim().is_empty() {
            cap[0].to_string()
        } else {
            format!(r#"<script{} src="data:text/javascript;base64,{}"></script>"#, &cap[1], STANDARD.encode(&cap[2]))
        }
    });
    Ok(result.into_owned())
}

fn child<'a>(node: roxmltree::Node<'a, '_>, tag: &str) -> Result<&'a str> {
    node.children()
        .find(|n| n.has_tag_name(tag))
        .and_then(|n| n.text())
        .map(str::trim)
        .context("Incomplete component manifest")
}

pub fn install(c: &mut Conn, bytes: &[u8], by: &str) -> Result<Vec<String>> {
    ensure!(bytes.len() <= 8 << 20, "Component ZIP exceeds 8 MiB");
    let parts = office::unpack_zip(bytes, "Upload a valid component ZIP file")?;
    let manifest = office::xml(parts.get("appian-component-plugin.xml").context("Missing appian-component-plugin.xml")?)?;
    let root = manifest.root_element();
    ensure!(root.has_tag_name("appian-component-plugin"), "Invalid component manifest");
    let mut names = vec![];
    let mut tx = c.transaction()?;
    let mut total = 0;
    for item in root.children().filter(|n| n.has_tag_name("component")) {
        let rule = item.attribute("rule-name").context("Missing rule-name")?;
        let name = rule.to_ascii_lowercase();
        ensure!(identifier(rule) && !names.contains(&name) && names.len() < 32, "Invalid or duplicate component name");
        ensure!(
            papillon_expr::eval::component_name(&name).is_none()
                && papillon_expr::eval::builder(&name).is_none()
                && !papillon_expr::functions::known(&format!("a!{name}"))
                && !papillon_expr::functions::known(&name)
                && !crate::host::SYSTEM_NAMES.contains(&name.as_str())
                && !crate::host::SYSTEM_NAMES.contains(&format!("a!{name}").as_str()),
            "Built-in component name"
        );
        let version = item.attribute("version").context("Missing component version")?;
        ensure!(version.len() <= 32 && version.split('.').all(|s| s.parse::<u32>().is_ok()), "Invalid component version");
        let major = version.split('.').next().unwrap().parse::<u32>()?;
        let mut params = serde_json::Map::new();
        let mut keys = HashSet::new();
        for p in item.children().filter(|n| n.has_tag_name("parameter")) {
            let key = child(p, "name")?;
            let category = child(p, "category")?;
            ensure!(
                identifier(key) && keys.insert(key.to_ascii_lowercase()) && keys.len() <= 100,
                "Invalid or duplicate parameter"
            );
            ensure!(matches!(category, "input-only" | "input-output" | "event"), "Unsupported parameter category");
            params.insert(key.into(), json!(category));
        }
        let html = compile(&parts, &format!("{rule}/v{major}/"), child(item, "html-entry-point")?)?;
        total += html.len();
        ensure!(total <= 32 << 20, "Component package too large");
        let revision = uuid::Uuid::new_v4().to_string();
        tx.execute(
            "insert into pp_component(name,revision,version,parameters,html) values($1,$2,$3,$4,$5)
             on conflict(name) do update set revision=$2,version=$3,parameters=$4,html=$5",
            &[&name, &revision, &version, &J::Object(params), &html],
        )?;
        names.push(name);
    }
    ensure!(!names.is_empty(), "No components in manifest");
    crate::store::audit(&mut tx, by, "component-install", &names.join(", "), "")?;
    tx.commit()?;
    Ok(names)
}

pub fn frame(c: &mut Conn, revision: &str) -> Result<Resp> {
    let Some(row) = c.query_opt("select html from pp_component where revision=$1", &[&revision])? else {
        return deny(404, "Component unavailable");
    };
    Ok(Resp::bytes("text/html; charset=utf-8",row.get::<_,String>(0).into_bytes())
        .with("content-security-policy","sandbox allow-scripts; default-src 'none'; script-src data:; style-src data: 'unsafe-inline'; img-src data:; connect-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'self'"))
}

pub fn list(c: &mut Conn) -> Result<J> {
    let components: Vec<J> = c
        .query("select name,version,parameters from pp_component order by name", &[])?
        .iter()
        .map(|r| json!({"name":r.get::<_,String>(0),"version":r.get::<_,String>(1),"parameters":r.get::<_,J>(2)}))
        .collect();
    let standins: Vec<J> = c
        .query("select name,kind from pp_plugin order by name", &[])?
        .iter()
        .map(|r| json!({"name":r.get::<_,String>(0),"kind":r.get::<_,String>(1)}))
        .collect();
    Ok(
        json!({"components":components,"standins":standins,"builtins":papillon_expr::functions::PLUGINS,"steps":crate::plugins::STEPS}),
    )
}

#[test]
fn bundled_scripts_are_self_contained() {
    let files = office::Parts::from([
        (
            "test/v1/main.html".into(),
            br#"<script src="APPIAN_JS_SDK_URI"></script><script src="./main.js"></script><script>run()</script>"#.to_vec(),
        ),
        ("test/v1/main.js".into(), b"const run = () => 42;".to_vec()),
    ]);
    let frame = compile(&files, "test/v1/", "main.html").unwrap();
    assert_eq!(frame.matches("data:text/javascript;base64,").count(), 3);
    assert!(!frame.contains("APPIAN_JS_SDK_URI"));
    assert!(frame.contains(&STANDARD.encode("run()")));
    assert!(compile(&files, "test/v2/", "main.html").is_err());
}
