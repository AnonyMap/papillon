//! Import customization files: per-environment values applied during an import.
use std::collections::BTreeMap;

#[derive(Debug, Default, Clone)]
pub struct Icf { pub entries: BTreeMap<(String, String), BTreeMap<String, String>> }

/// Reads `content.<uuid>.VALUE=x` style lines. Comments and blanks are skipped.
pub fn parse(text: &str) -> Result<Icf, Vec<String>> {
    let mut icf = Icf::default();
    let mut bad = vec![];
    for (i, line) in text.lines().enumerate() {
        let l = line.trim_start();
        if l.is_empty() || l.starts_with('#') || l.starts_with('!') { continue }
        let Some((k, v)) = l.split_once('=') else { bad.push(format!("Line {} has no = sign", i + 1)); continue };
        let k = k.trim();
        if let Some(s) = k.strip_prefix("importSetting.") { icf.entries.entry(("importSetting".into(), String::new())).or_default().insert(s.into(), v.into()); continue }
        match (k.split_once('.'), k.rsplit_once('.')) {
            (Some((kind, _)), Some((head, prop))) if head.len() > kind.len() => { icf.entries.entry((kind.into(), head[kind.len() + 1..].into())).or_default().insert(prop.into(), v.into()); }
            _ => bad.push(format!("Line {}: “{k}” should look like content.<uuid>.VALUE", i + 1)),
        }
    }
    if bad.is_empty() { Ok(icf) } else { Err(bad) }
}
impl Icf {
    pub fn get(&self, kind: &str, uuid: &str, prop: &str) -> Option<&str> { self.entries.get(&(kind.into(), uuid.into()))?.get(prop).map(|s| s.as_str()) }
    pub fn force_update(&self) -> bool { self.get("importSetting", "", "FORCE_UPDATE").is_some_and(|v| v.eq_ignore_ascii_case("true")) }
}

/// A commented-out template listing every setting that can differ per environment.
pub fn template(objects: &[crate::Object]) -> String {
    let mut s = String::from("## Import customization file, made by Papillon.\n## Remove the # in front of a line to set that value during import.\n## An uncommented line with nothing after = sets the value to null.\n");
    for o in objects {
        match o.kind.as_str() {
            "constant" if o.data["environmentSpecific"] == true => s += &format!("\n## Constant: {}\n## Type: {}\n#content.{}.VALUE=\n", o.name, o.data["type"].as_str().unwrap_or("").rsplit('}').next().unwrap_or(""), o.uuid),
            "connectedSystem" => s += &format!("\n## Connected system: {}\n#connectedSystem.{u}.baseUrl=\n#connectedSystem.{u}.username=\n#connectedSystem.{u}.password=\n#connectedSystem.{u}.apiKeyValue=\n#connectedSystem.{u}.clientId=\n#connectedSystem.{u}.clientSecret=\n#connectedSystem.{u}.authorizationUrl=\n#connectedSystem.{u}.tokenUrl=\n#connectedSystem.{u}.scope=\n", o.name, u = o.uuid),
            _ => {}
        }
    }
    s
}
