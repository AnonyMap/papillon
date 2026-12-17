//! Translates expressions between the stored form, where objects are referenced
//! by UUID, and the readable form shown in Papillon Designer. Only the references
//! change; spacing and comments stay as written.
use crate::eval::{builder, component_name, sysrule};
use crate::lexer::{lex, Tok};
use crate::Result;

/// Looks up names for both directions.
pub trait Names {
    /// Readable form for a UUID, e.g. `rule!X`, `cons!Y` or `recordType!Z.fields.title`.
    fn display(&self, id: &str) -> Option<String>;
    /// Stored id for a readable name, e.g. `rule!X`.
    fn stored(&self, name: &str) -> Option<String>;
}

fn lower_first(s: &str) -> String { let mut c = s.chars(); c.next().map_or(String::new(), |f| f.to_lowercase().to_string() + c.as_str()) }

pub fn to_display(src: &str, names: &dyn Names) -> Result<String> {
    let mut out = String::with_capacity(src.len());
    for t in lex(src)? {
        let raw = &src[t.start..t.end];
        match &t.tok {
            Tok::Ref(id) => match sysrule(id) {
                // Keep anything we don't recognise exactly as it was
                Some(n) if component_name(n).is_some() || builder(n).is_some() || NAMED.iter().any(|x| x.eq_ignore_ascii_case(n)) => { out.push_str("a!"); out.push_str(&lower_first(n)); }
                Some(_) => out.push_str(raw),
                None => out.push_str(&names.display(id).unwrap_or_else(|| raw.to_string())),
            },
            _ => out.push_str(raw),
        }
    }
    Ok(out)
}
const NAMED: &[&str] = &["translationText", "forEach", "save", "toJson", "fromJson", "queryRecordType", "queryEntity", "queryRecordByIdentifier", "startProcess", "sendMessage", "writeRecords", "deleteRecords", "writeToDataStoreEntity", "deleteFromDataStoreEntities", "isNullOrEmpty", "refreshVariable", "localVariables", "submitUploadedFiles", "map", "match", "defaultValue", "flatten", "update"];

/// Converts back to the stored form. `previous` is the old stored text: names it
/// already used keep their exact stored spelling, including version suffixes.
pub fn to_stored(src: &str, previous: &str, names: &dyn Names) -> Result<String> {
    let mut sys = std::collections::HashMap::new();
    if let Ok(toks) = lex(previous) {
        for t in toks { if let Tok::Ref(id) = t.tok { if let Some(n) = sysrule(&id) { sys.entry(n.to_lowercase()).or_insert(id.clone()); } } }
    }
    let toks = lex(src)?;
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        let raw = &src[t.start..t.end];
        if let Tok::Name(n) = &t.tok {
            let lc = n.to_lowercase();
            if let Some(f) = lc.strip_prefix("a!") {
                if let Some(id) = sys.get(f) { out.push_str(&format!("#\"{id}\"")); i += 1; continue; }
            } else if lc.starts_with("rule!") || lc.starts_with("cons!") {
                if let Some(id) = names.stored(n) { out.push_str(&format!("#\"{id}\"")); i += 1; continue; }
            } else if (lc.starts_with("recordtype!") || lc.starts_with("translation!")) && !raw.contains('{') {
                // Take the longest dotted chain that resolves
                let mut full = n.clone();
                let mut best = names.stored(&full).map(|id| (id, i));
                let mut j = i;
                while j + 2 < toks.len() && toks[j + 1].tok == Tok::Op(".") {
                    let Tok::Name(p) = &toks[j + 2].tok else { break };
                    full = format!("{full}.{p}");
                    j += 2;
                    if let Some(id) = names.stored(&full) { best = Some((id, j)); }
                }
                if let Some((id, end)) = best { out.push_str(&format!("#\"{id}\"")); i = end + 1; continue; }
            }
        }
        out.push_str(raw);
        i += 1;
    }
    Ok(out)
}

/// Every object UUID an expression refers to.
pub fn references(src: &str) -> Vec<String> {
    let mut v = vec![];
    for t in lex(src).unwrap_or_default() {
        match t.tok {
            Tok::Ref(id) if id.starts_with("urn:appian:translation-string:v1:") => v.push(id.trim_start_matches("urn:appian:translation-string:v1:").split('/').next().unwrap_or("").into()),
            Tok::Ref(id) if id.starts_with("urn:appian:user-filter:v1:") => v.push(id.trim_start_matches("urn:appian:user-filter:v1:").split('/').next().unwrap_or("").into()),
            Tok::Ref(id) if sysrule(&id).is_none() => v.push(id),
            Tok::Name(n) if n.to_lowercase().starts_with("recordtype!{") => { if let Some(u) = n[12..].split('}').next() { v.push(format!("urn:appian:record-type:v1:{u}")) } }
            _ => {}
        }
    }
    v.sort(); v.dedup(); v
}
