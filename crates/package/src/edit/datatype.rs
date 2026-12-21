use super::*;

// Remove just the marker and its optional arguments. Leave @IdClass and
// unrelated annotations (including their quoted arguments) alone.
fn remove_marker(text: &mut String, marker: &str) -> Result<()> {
    let mut quoted = false;
    let mut escaped = false;
    let mut depth = 0usize;
    let mut skip = None;
    let mut ranges = vec![];
    for (at, c) in text.char_indices() {
        if escaped { escaped = false; continue }
        if quoted && c == '\\' { escaped = true; continue }
        if c == '"' { quoted = !quoted; continue }
        if quoted { continue }
        match c {
            '(' => depth += 1,
            ')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 { if let Some(start) = skip.take() { ranges.push(start..at+1) } }
            }
            '@' if depth == 0 && text[at..].starts_with(marker) => {
                let end = at + marker.len();
                if text[end..].starts_with(|c: char| c.is_alphanumeric() || c == '_') { continue }
                if text[end..].trim_start().starts_with('(') { skip = Some(at) }
                else { ranges.push(at..end) }
            }
            _ => {}
        }
    }
    ensure!(skip.is_none(), "Incomplete key annotation");
    for range in ranges.into_iter().rev() { text.replace_range(range, "") }
    Ok(())
}

// A column mapping can have constraints after the name or no name at all.
fn edit_column(text: &mut String, col: &str) -> Result<bool> {
    let Some((_, tail)) = text.split_once("@Column(") else { return Ok(false) };
    let at = text.len() - tail.len();
    let args = tail.split_once(')').context("Incomplete column annotation")?.0;
    if let Some((prefix, rest)) = args.split_once("name=\"") {
        let start = at + prefix.len();
        let value = start + "name=\"".len();
        let end = value + rest.find('"').context("Incomplete column name")?;
        if !col.is_empty() { text.replace_range(value..end, col) }
        else if let Some(comma) = text[end+1..].trim_start().strip_prefix(',') {
            text.replace_range(start..text.len()-comma.len(), "");
        } else {
            let prefix = prefix.trim_end();
            let from = if prefix.ends_with(',') { at + prefix.len() - 1 } else { start };
            text.replace_range(from..end+1, "");
        }
    } else if !col.is_empty() {
        let comma = if args.trim().is_empty() { "" } else { ", " };
        text.insert_str(at, &format!("name=\"{col}\"{comma}"));
    }
    Ok(true)
}

fn mapping(e: &mut Edits, field: Node, before: &J, after: &J, fresh: Node) -> Result<()> {
    let key = after["key"] == true;
    let change_key = key != (before["key"] == true);
    let integer = fresh.attribute("type") == Some("xsd:int");
    let change_generation = change_key || key && integer != (crate::new::norm(s(before, "type")) == "Integer");
    let change_column = after.get("column").is_some() && s(before, "column") != s(after, "column");
    if !change_generation && !change_column { return Ok(()) }
    let annotation = field.child("annotation");
    let mut add = vec![];
    if change_key && key { add.push("@Id".to_string()) }
    if change_generation && key && integer { add.push("@GeneratedValue".to_string()) }
    let mut column = change_column;
    let col = s(after, "column");
    if change_column && !col.is_empty() {
        ensure!(fresh.path(&["annotation", "appinfo"]).is_some_and(|a| a.all_text().contains("name=")), "Invalid column name");
    }
    for a in annotation.into_iter().flat_map(|a| a.kids("appinfo")).filter(|a| a.attribute("source") == Some("appian.jpa")) {
        for n in a.children().filter(Node::is_text) {
            let mut text = n.text().unwrap_or_default().to_string();
            if change_key && !key { remove_marker(&mut text, "@Id")? }
            if change_generation { remove_marker(&mut text, "@GeneratedValue")? }
            if column && edit_column(&mut text, col)? { column = false }
            if Some(text.as_str()) != n.text() {
                // Adjacent CDATA and text share a node. Its range ends at the first chunk.
                let end = n.next_sibling().map(|x| x.range().start).unwrap_or_else(|| {
                    a.range().start + a.document().input_text()[a.range()].rfind("</").unwrap()
                });
                e.replace_range(n.range().start, end, esc(&text));
            }
        }
    }
    if column && !col.is_empty() { add.push(format!("@Column(name=\"{col}\")")) }
    if !add.is_empty() {
        let note = format!(r#"<appinfo xmlns="http://www.w3.org/2001/XMLSchema" source="appian.jpa"> {} </appinfo>"#, add.join(" "));
        let (parent, xml) = match annotation {
            Some(a) => (a, note),
            None => (field, format!(r#"<annotation xmlns="http://www.w3.org/2001/XMLSchema">{note}</annotation>"#)),
        };
        if let Some(x) = parent.first_child() { e.insert(x.range().start, xml) }
        else { e.content(parent, xml) }
    }
    Ok(())
}

pub(super) fn patch(xml: &str, field: Node, before: &J, after: &J, fresh: Node) -> Result<String> {
    let mut e = Edits::new(xml);
    definition_attribute(&mut e, field, "name", fresh.attribute("name").context("Missing field name")?);
    if crate::new::norm(s(before, "type")) != crate::new::norm(s(after, "type")) {
        let (prefix, local) = fresh.attribute("type").and_then(|t| t.split_once(':')).context("Missing type")?;
        let uri = fresh.lookup_namespace_uri(Some(prefix)).context("Unknown namespace")?;
        // Never rebind a prefix used by the imported element or its children.
        let prefix = if let Some(p) = field.lookup_prefix(uri) { p.to_string() } else {
            let mut p = prefix.to_string();
            while field.lookup_namespace_uri(Some(&p)).is_some() { p.push('_') }
            definition_attribute(&mut e, field, &format!("xmlns:{p}"), uri);
            p
        };
        definition_attribute(&mut e, field, "type", &format!("{prefix}:{local}"));
    }
    if (before["list"] == true) != (after["list"] == true) {
        let list = after["list"] == true;
        definition_attribute(&mut e, field, "maxOccurs", if list { "unbounded" } else { "1" });
        if field.attribute("minOccurs").is_none() && list { definition_attribute(&mut e, field, "minOccurs", "0") }
        if !list && field.attribute("minOccurs").and_then(|x| x.parse::<usize>().ok()).is_some_and(|n| n > 1) {
            definition_attribute(&mut e, field, "minOccurs", "1");
        }
    }
    mapping(&mut e, field, before, after, fresh)?;
    Ok(e.slice(field.range().start, field.range().end))
}

#[test]
fn removing_key_markers_leaves_vendor_arguments_alone() {
    let mut jpa = r#"@Id @GeneratedValue(generator="x)y") @Custom("@Id") @IdClass(A)"#.to_string();
    remove_marker(&mut jpa, "@Id").unwrap();
    remove_marker(&mut jpa, "@GeneratedValue").unwrap();
    assert_eq!(jpa.trim(), r#"@Custom("@Id") @IdClass(A)"#);
    assert!(remove_marker(&mut "@GeneratedValue(".to_string(), "@GeneratedValue").is_err());
}

#[test]
fn column_name_can_be_added_changed_and_cleared() {
    let mut jpa = "@Column(unique=true) @Other".to_string();
    for name in ["old", "new"] {
        assert!(edit_column(&mut jpa, name).unwrap());
        assert_eq!(jpa, format!("@Column(name=\"{name}\", unique=true) @Other"));
    }
    assert!(edit_column(&mut jpa, "").unwrap());
    assert_eq!(jpa, "@Column( unique=true) @Other");
}
