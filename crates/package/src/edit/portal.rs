use super::*;
use crate::xml::esc_attr;

// A generated fragment can land under an unrelated binding for "a".
fn fragment(parent: Node, fresh: Node) -> String {
    let xml = &fresh.document().input_text()[fresh.range()];
    let uri = fresh.tag_name().namespace().unwrap_or_default();
    if parent.lookup_namespace_uri(Some("a")) == Some(uri) { return xml.to_string() }
    let tag = format!("<a:{}", fresh.tag_name().name());
    xml.replacen(&tag, &format!("{tag} xmlns:a=\"{}\"", esc_attr(uri)), 1)
}

fn settings(e: &mut Edits, old: Node, fresh: Node, keys: &[&str]) -> String {
    let mut more = String::new();
    for &key in keys {
        match (old.child(key), fresh.child(key)) {
            (Some(x), Some(y)) => definition_text(e, x, &y.all_text()),
            (Some(x), None) => {
                if matches!(key, "hidden" | "fullWidth" | "uploads") {
                    if x.all_text() == "true" { definition_text(e, x, "false") }
                } else { definition_text(e, x, "") }
            }
            (None, Some(y)) if !y.all_text().is_empty() && !(key == "published" && y.all_text() == "false") => {
                more.push_str(&fragment(old, y));
            }
            _ => {}
        }
    }
    more
}

fn append(e: &mut Edits, n: Node, more: String) {
    if more.is_empty() { return }
    if let Some(last) = n.last_child() { e.insert(last.range().end, more) }
    else { e.content(n, more) }
}

fn page(xml: &str, old: Node, fresh: Node) -> Result<String> {
    let mut e = Edits::new(xml);
    let mut more = settings(&mut e, old, fresh, &["name", "url", "hidden", "fullWidth"]);
    let target = fresh.child("interface").context("Missing page interface")?;
    if let Some(x) = old.child("interface") {
        definition_attribute(&mut e, x, "uuid", &target.attr("uuid").context("Missing interface ID")?);
    } else { more.push_str(&fragment(old, target)) }
    let params = old.kids("parameter");
    let items: Vec<_> = fresh.kids("parameter").into_iter().map(|n| {
        if let Some(x) = params.iter().find(|x| x.all_text() == n.all_text()) { xml[x.range()].to_string() }
        else { fragment(old, n) }
    }).collect();
    if params.is_empty() { more.push_str(&items.concat()) }
    else { e.members(old, &params, items, "\n                ") }
    append(&mut e, old, more);
    Ok(e.slice(old.range().start, old.range().end))
}

pub fn portal(o: &Object, name: &str, description: &str, p: &J) -> Result<String> {
    let template = crate::new::portal(&o.uuid, name, description, p)?;
    let fresh = doc(&template)?;
    let new = fresh.root_element().child("portal").context("Missing portal")?;
    let d = doc(&o.xml)?;
    let old = d.root_element().child("portal").context("Missing portal")?;
    let mut e = Edits::new(&o.xml);
    definition_attribute(&mut e, old, "name", name);
    let mut more = settings(&mut e, old, new, &["description", "urlStub", "serviceAccount", "published",
        "uploads", "captchaSite", "accentColor", "headerBackgroundColor", "backgroundColor", "logoUrl", "cssProfile"]);
    let pages = new.child("pages").context("Missing pages")?;
    if let Some(list) = old.child("pages") {
        let previous = list.kids("page");
        let mut by_url = std::collections::HashMap::new();
        for &x in &previous {
            ensure!(by_url.insert(x.txt("url").trim().to_string(), x).is_none(), "Two imported pages have the same address");
        }
        let mut items = vec![];
        for (i, n) in pages.kids("page").into_iter().enumerate() {
            let row = &p["pages"][i];
            let url = row.get("originalUrl").unwrap_or(&row["url"]).as_str().map(str::trim);
            if let Some(x) = url.and_then(|url| by_url.remove(url)) {
                items.push(page(&o.xml, x, n)?);
            } else {
                ensure!(row["originalUrl"].is_null(), "The original page is missing or used twice. Reload the portal");
                items.push(fragment(list, n));
            }
        }
        e.members(list, &previous, items, "\n            ");
    } else if pages.has_children() { more.push_str(&fragment(old, pages)) }
    append(&mut e, old, more);
    Ok(e.done())
}

#[test]
fn new_settings_do_not_rebind_an_imported_prefix() {
    let xml = r#"<portalHaul xmlns:a="urn:other"><portal uuid="p" name="P"><urlStub>p</urlStub><a:banner/></portal></portalHaul>"#;
    let o = crate::parse_object("portal/p.xml", xml).unwrap();
    let saved = portal(&o, "P", "", &json!({"urlStub":"p","uploads":true})).unwrap();
    let d = doc(&saved).unwrap();
    let root = d.root_element().child("portal").unwrap();
    assert_eq!(root.child("banner").unwrap().tag_name().namespace(), Some("urn:other"));
    assert_eq!(root.child("uploads").unwrap().tag_name().namespace(), Some("http://www.appian.com/ae/types/2009"));
}
