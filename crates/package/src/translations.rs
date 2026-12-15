//! Version a set and its strings together. Split them at the ZIP boundary.
use crate::xml::{doc, esc, Edits, NodeX};
use anyhow::{ensure, Context, Result};
use roxmltree::Node;
use serde_json::{json, Value as J};
use std::collections::HashSet;

pub(crate) fn field(n: Node, key: &str) -> String {
    n.attr(key).unwrap_or_else(|| n.txt(key))
}
pub fn read(n: Node) -> J {
    let default = field(n, "defaultLocale");
    let mut locales: Vec<String> = n
        .child("locales")
        .into_iter()
        .flat_map(|l| l.kids("locale"))
        .map(|l| l.all_text())
        .collect();
    if !default.is_empty() && !locales.contains(&default) {
        locales.insert(0, default.clone());
    }
    let mut rows = vec![];
    for r in n
        .descendants()
        .filter(|r| r.has_tag_name("translationString"))
    {
        let mut values = json!({});
        for v in r.descendants().filter(|v| v.has_tag_name("translation")) {
            let l = field(v, "locale");
            if !locales.contains(&l) {
                locales.push(l.clone());
            }
            values[l] = json!(v
                .child("value")
                .map_or_else(|| v.all_text(), |x| x.all_text()));
        }
        rows.push(json!({"uuid":field(r,"uuid"),"key":field(r,"key"),"values":values}));
    }
    json!({"defaultLocale":default,"locales":locales,"strings":rows})
}
pub fn locale(s: &str) -> bool {
    let mut parts = s.split(['-', '_']);
    let lang = parts.next().unwrap();
    s.len() <= 35
        && (2..=3).contains(&lang.len())
        && lang.bytes().all(|c| c.is_ascii_alphabetic())
        && parts.all(|p| (2..=8).contains(&p.len()) && p.bytes().all(|c| c.is_ascii_alphanumeric()))
}
pub fn edit(xml: &str, data: &J) -> Result<String> {
    let d = doc(xml)?;
    let set = d
        .root_element()
        .child("translationSet")
        .context("Missing translation set")?;
    let mut e = Edits::new(xml);
    let mut seen = HashSet::new();
    let mut locales = String::new();
    for l in data["locales"].as_array().context("Missing locales")? {
        let s = l.as_str().context("Expected a locale")?;
        ensure!(
            locale(s) && seen.insert(s.to_ascii_lowercase().replace('-', "_")),
            "Invalid or repeated locale {s}"
        );
        locales += &format!("<locale>{s}</locale>");
    }
    let default = data["defaultLocale"]
        .as_str()
        .context("Choose a default locale")?;
    ensure!(
        data["locales"]
            .as_array()
            .unwrap()
            .contains(&data["defaultLocale"]),
        "Choose an available default locale"
    );
    let mut rows = String::new();
    let mut ids = HashSet::new();
    let mut keys = HashSet::new();
    for r in data["strings"].as_array().context("Missing strings")? {
        let id = r["uuid"].as_str().context("Missing string ID")?;
        let key = r["key"].as_str().context("Missing key")?;
        ensure!(
            uuid::Uuid::parse_str(id).is_ok() && ids.insert(id),
            "Invalid or repeated string ID"
        );
        ensure!(
            !key.trim().is_empty() && keys.insert(key.to_lowercase()),
            "Enter a unique string key"
        );
        ensure!(
            r["values"][default].as_str().is_some_and(|s| !s.is_empty()),
            "Enter {default} text for {key}"
        );
        rows += &format!("<translationString><uuid>{id}</uuid><translationSetUuid>{}</translationSetUuid><key>{}</key><translations>",esc(&field(set,"uuid")),esc(key));
        for l in data["locales"].as_array().unwrap() {
            let s = l.as_str().unwrap();
            if let Some(t) = r["values"][s].as_str().filter(|s| !s.is_empty()) {
                rows += &format!(
                    "<translation><locale>{s}</locale><value>{}</value></translation>",
                    esc(t)
                );
            }
        }
        rows += "</translations></translationString>";
    }
    for (tag, value) in [
        ("defaultLocale", default.to_owned()),
        ("locales", locales),
        ("translationStrings", rows),
    ] {
        if let Some(attr) = set
            .attributes()
            .find(|a| a.name() == tag && tag == "defaultLocale")
        {
            let range = attr.range_value();
            e.replace_range(range.start, range.end, value);
        } else if let Some(n) = set.child(tag) {
            e.content(n, value);
        } else {
            e.insert(
                xml[..set.range().end]
                    .rfind("</")
                    .context("Incomplete set")?,
                format!("<{tag}>{value}</{tag}>"),
            );
        }
    }
    Ok(e.done())
}

pub fn join(objects: &mut Vec<crate::Object>) -> Result<()> {
    let mut joined = HashSet::new();
    let mut groups = std::collections::HashMap::<String, String>::new();
    for o in objects.iter().filter(|o| o.kind == "translationString") {
        let d = doc(&o.xml)?;
        let n = d
            .root_element()
            .child("translationString")
            .context("Missing string")?;
        let id = field(n, "translationSetUuid");
        let rows = groups.entry(id).or_default();
        ensure!(
            rows.len() + n.range().len() <= crate::MAX_OBJECT as usize,
            "Translation set exceeds 16 MiB"
        );
        *rows += &o.xml[n.range()];
    }
    for o in objects.iter_mut().filter(|o| o.kind == "translationSet") {
        if let Some(rows) = groups.remove(&o.uuid) {
            let d = doc(&o.xml)?;
            let set = d.root_element().child("translationSet").unwrap();
            let mut e = Edits::new(&o.xml);
            e.insert(
                o.xml[..set.range().end]
                    .rfind("</")
                    .context("Incomplete set")?,
                format!("<translationStrings>{rows}</translationStrings>"),
            );
            *o = crate::parse_object(&o.path, &e.done())?;
            joined.insert(o.uuid.clone());
        }
    }
    objects.retain(|o| {
        o.kind != "translationString" || !joined.contains(o.parent.as_deref().unwrap_or(""))
    });
    Ok(())
}
pub fn split(xml: &str) -> Result<(String, Vec<(String, String)>)> {
    let d = doc(xml)?;
    let mut e = Edits::new(xml);
    let mut files = vec![];
    for group in d
        .root_element()
        .child("translationSet")
        .context("Missing set")?
        .kids("translationStrings")
    {
        for r in group.kids("translationString") {
            let id = uuid::Uuid::parse_str(&field(r, "uuid"))?;
            files.push((format!("translationString/{id}.xml"),format!("{}<translationStringHaul xmlns:a=\"http://www.appian.com/ae/types/2009\">{}</translationStringHaul>",crate::new::HEAD,&xml[r.range()])));
        }
        e.replace(group, String::new());
    }
    Ok((e.done(), files))
}

#[test]
fn zip_round_trip() {
    let (id, path, xml) = crate::new::object(&crate::new::Spec {
        kind: "translationSet",
        name: "Messages",
        description: "",
        parent: "",
        expression: "",
        ty: "",
        values: &[],
        params: &[],
        url: "",
        method: "",
    })
    .unwrap();
    let row = crate::new::id();
    let data = json!({"defaultLocale":"en_US","locales":["en_US","fr"],"strings":[{"uuid":row,"key":"hello","values":{"en_US":"Hello & welcome","fr":"Salut <toi>"}}]});
    let edited = edit(&xml, &data).unwrap();
    let zip = crate::write(&[(path, edited)], &Default::default()).unwrap();
    let p = crate::read(&zip).unwrap();
    assert!(p.problems.is_empty());
    assert_eq!(p.objects.len(), 1);
    assert_eq!(p.objects[0].uuid, id);
    assert_eq!(p.objects[0].data["strings"], data["strings"]);
    assert!(edit(
        &xml,
        &json!({"locales":["en_US","en-us"],"defaultLocale":"en_US","strings":[]})
    )
    .is_err());
}
