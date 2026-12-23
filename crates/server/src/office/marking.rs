//! Seed missing variants in the first section. Later sections inherit each
//! variant independently until they supply another relationship.
use super::{xml, Parts};
use anyhow::{ensure, Context, Result};
use std::collections::{BTreeMap, BTreeSet};

const RELS: &str = "word/_rels/document.xml.rels";
const TYPES: &str = "[Content_Types].xml";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const STRICT_R: &str = "http://purl.oclc.org/ooxml/officeDocument/relationships";
const PACKAGE: &str = "http://schemas.openxmlformats.org/package/2006";

// Preserve the original qualified name, attributes and all existing children.
fn insert(node: roxmltree::Node, content: &str, first: bool) -> Result<Vec<u8>> {
    let mut src = node.document().input_text().to_owned();
    let range = node.range();
    let raw = &src[range.clone()];
    if raw.ends_with("/>") {
        let name = raw[1..].split([' ', '\n', '\t', '\r', '/']).next().unwrap();
        let end = format!(">{content}</{name}>");
        src.replace_range(range.end-2..range.end, &end);
    } else {
        let at = if first {
            node.first_child().map(|n| n.range().start)
        } else { None }.unwrap_or(range.start + raw.rfind("</").context("Invalid Word element")?);
        src.insert_str(at, content);
    }
    xml(src.as_bytes())?;
    Ok(src.into_bytes())
}

pub(super) fn apply(files: &mut Parts, text: &str) -> Result<()> {
    let body = files.remove("word/document.xml").unwrap();
    let doc = xml(&body)?;
    let w = doc.root_element().tag_name().namespace().context("Missing Word namespace")?;
    let r = match w {
        "http://schemas.openxmlformats.org/wordprocessingml/2006/main" => R,
        "http://purl.oclc.org/ooxml/wordprocessingml/main" => STRICT_R,
        _ => anyhow::bail!("Unsupported Word namespace for system marking"),
    };
    let main = doc.root_element().children().find(|n| n.has_tag_name((w,"body"))).context("Missing Word body")?;
    // Word opens the part the package names, whatever else the file holds
    if let Some(top) = files.get("_rels/.rels") {
        let top = xml(top)?;
        ensure!(top.descendants().filter(|n| n.attribute("Type").is_some_and(|t| t.ends_with("/officeDocument")))
            .all(|n| n.attribute("Target").is_some_and(|t| t.trim_start_matches("./").trim_start_matches('/') == "word/document.xml")),
            "The template's main document has to be word/document.xml. Save it again in Word");
    }
    let rel = files.remove(RELS).unwrap_or_else(|| format!(r#"<Relationships xmlns="{PACKAGE}/relationships"/>"#).into_bytes());
    let types = files.remove(TYPES).unwrap_or_else(|| format!(r#"<Types xmlns="{PACKAGE}/content-types"/>"#).into_bytes());
    let relationships = xml(&rel)?;
    let manifest = xml(&types)?;
    let mut links = BTreeMap::new();
    for link in relationships.root_element().children().filter(|n| n.is_element()) {
        ensure!(links.insert(link.attribute("Id").context("Missing relationship ID")?, link).is_none(), "Duplicate Word relationship");
    }
    let mut present = BTreeSet::new();
    let mut marked = BTreeSet::new();
    let mut first = None;
    let text = quick_xml::escape::escape(text);
    let line = format!(r#"<w:p xmlns:w="{w}"><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t>{text}</w:t></w:r></w:p>"#);
    let mut total: usize = files.values().map(Vec::len).sum();
    for section in main.descendants().filter(|n| n.has_tag_name((w,"sectPr")) &&
        n.parent().is_some_and(|p| p == main || p.has_tag_name((w,"pPr"))) &&
        // Not an earlier version of one, nor one inside a text box, which Word ignores
        !n.ancestors().any(|a| a.has_tag_name((w,"pPrChange")) || a.has_tag_name((w,"txbxContent")))) {
        first.get_or_insert(section);
        for node in section.children() {
            if node.tag_name().namespace() != Some(w) { continue }
            let (kind, root) = match node.tag_name().name() {
                "headerReference" => ("header","hdr"), "footerReference" => ("footer","ftr"), _ => continue,
            };
            if Some(section) == first { present.insert((kind, node.attribute((w,"type")).context("Missing Word page variant")?)); }
            let link = links.get(node.attribute((r,"id")).context("Missing Word reference")?).context("Missing Word relationship")?;
            ensure!(link.attribute("TargetMode") != Some("External"), "External Word {kind}");
            let target = link.attribute("Target").context("Missing Word target")?;
            let path = if let Some(path) = target.strip_prefix('/') { path.to_owned() }
                else { format!("word/{}", target.strip_prefix("./").unwrap_or(target)) };
            if !marked.insert((kind,path.clone())) { continue }
            let part = files.get_mut(&path).with_context(|| format!("Missing Word {kind}"))?;
            let page = xml(part)?;
            ensure!(page.root_element().has_tag_name(root), "Invalid Word {kind}");
            total += line.len() + 64;
            ensure!(total <= 32 << 20, "Generated document is too large");
            *part = insert(page.root_element(), &line, kind == "header")?;
        }
    }
    let (mut refs, mut additions, mut overrides) = (String::new(), String::new(), String::new());
    for (kind,root) in [("header","hdr"), ("footer","ftr")] {
        let mut id = String::new();
        for variant in ["default","first","even"] {
            if present.contains(&(kind,variant)) { continue }
            if id.is_empty() {
                let n = (1..).find(|i| !files.contains_key(&format!("word/{kind}{i}.xml")) &&
                    !links.contains_key(format!("pp{kind}{i}").as_str())).unwrap();
                id = format!("pp{kind}{n}");
                let file = format!("{kind}{n}.xml");
                files.insert(format!("word/{file}"), format!(r#"<w:{root} xmlns:w="{w}">{line}</w:{root}>"#).into_bytes());
                additions.push_str(&format!(r#"<Relationship xmlns="{PACKAGE}/relationships" Id="{id}" Type="{r}/{kind}" Target="{file}"/>"#));
                overrides.push_str(&format!(r#"<Override xmlns="{PACKAGE}/content-types" PartName="/word/{file}" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml"/>"#));
            }
            refs.push_str(&format!(r#"<w:{kind}Reference xmlns:w="{w}" xmlns:r="{r}" w:type="{variant}" r:id="{id}"/>"#));
        }
    }
    let document = match first {
        Some(section) => insert(section, &refs, true)?,
        None => insert(main, &format!(r#"<w:sectPr xmlns:w="{w}">{refs}</w:sectPr>"#), false)?,
    };
    files.insert("word/document.xml".into(), document);
    files.insert(RELS.into(), insert(relationships.root_element(), &additions, false)?);
    files.insert(TYPES.into(), insert(manifest.root_element(), &overrides, false)?);
    ensure!(files.values().map(Vec::len).sum::<usize>() <= 32 << 20, "Generated document is too large");
    Ok(())
}

#[test]
fn sections_keep_their_own_and_inherited_content() {
    use std::io::{Cursor, Write};
    let w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (file, content) in [
        ("word/document.xml", format!(r#"<w:document xmlns:w="{w}" xmlns:r="{R}"><w:body>
          <w:p><w:pPr><w:sectPr><w:headerReference w:type="first" r:id="h"/>
          <w:footerReference w:type="even" r:id="f"/><w:titlePg/></w:sectPr></w:pPr></w:p>
          <w:sectPr><w:headerReference w:type="default" r:id="other"/>
          <w:headerReference w:type="even" r:id="h"/></w:sectPr></w:body></w:document>"#)),
        (RELS, format!(r#"<Relationships xmlns="{PACKAGE}/relationships">
          <Relationship Id="h" Target="header1.xml"/><Relationship Id="other" Target="/word/new.xml"/>
          <Relationship Id="f" Target="footer1.xml"/></Relationships>"#)),
        ("word/header1.xml", format!(r#"<w:hdr xmlns:w="{w}"><w:p><w:r><w:t>###name###</w:t></w:r></w:p></w:hdr>"#)),
        ("word/new.xml", format!(r#"<w:hdr xmlns:w="{w}"/>"#)),
        ("word/footer1.xml", format!(r#"<w:ftr xmlns:w="{w}"><w:p><w:r><w:t>Page</w:t></w:r></w:p></w:ftr>"#)),
    ] {
        zip.start_file(file, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    let bytes = zip.finish().unwrap().into_inner();
    let data = papillon_expr::Value::from_json(&serde_json::json!({"name":"Hi"}));
    let generate = |mark| super::unpack(&super::template_bytes("docx",&bytes,&data,false,mark).unwrap()).unwrap();
    let plain = generate("");
    assert_eq!(plain.len(),5);
    assert_eq!(plain["word/document.xml"], super::unpack(&bytes).unwrap()["word/document.xml"]);
    let files = generate("A & <B>");
    let read = |path: &str| xml(&files[path]).unwrap();
    let lines = |path: &str| read(path).descendants().filter(|n| n.has_tag_name("t")).map(|n| n.text().unwrap().to_owned()).collect::<Vec<_>>();
    assert_eq!(lines("word/header1.xml"), ["A & <B>", "Hi"]);
    assert_eq!(lines("word/footer1.xml"), ["Page", "A & <B>"]);
    for name in ["word/new.xml","word/header2.xml","word/footer2.xml"] { assert_eq!(lines(name), ["A & <B>"]); }
    assert_eq!(read(TYPES).descendants().filter(|n| n.has_tag_name("Override")).count(),2);
    let rel = read(RELS);
    let doc = read("word/document.xml");
    let mut sections = doc.descendants().filter(|n| n.has_tag_name("sectPr"));
    for count in [6,2] {
        let refs: Vec<_> = sections.next().unwrap().children().filter_map(|n| n.attribute((R,"id"))).collect();
        assert_eq!(refs.len(),count);
        for id in refs { assert!(rel.descendants().any(|n| n.attribute("Id")==Some(id))); }
    }
}

#[test]
fn no_sections_or_empty_sections_get_both_variants() {
    for (inner, w, r) in [
        ("", "http://schemas.openxmlformats.org/wordprocessingml/2006/main", R),
        ("<w:sectPr/>", "http://purl.oclc.org/ooxml/wordprocessingml/main", STRICT_R),
    ] {
        let mut files = Parts::new();
        files.insert("word/document.xml".into(), format!(r#"<w:document xmlns:w="{w}"><w:body>{inner}</w:body></w:document>"#).into_bytes());
        apply(&mut files,"MARK").unwrap();
        let doc = xml(&files["word/document.xml"]).unwrap();
        for name in ["headerReference","footerReference"] {
            assert_eq!(doc.descendants().filter(|n| n.has_tag_name((w,name)) && n.attribute((r,"id")).is_some()).count(),3);
        }
    }
}

#[test]
fn a_template_cannot_hide_its_real_section_or_document() {
    let w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let files = |body: &str, main: &str| -> Parts { [
        ("word/document.xml", format!(r#"<w:document xmlns:w="{w}" xmlns:r="{R}" xmlns:x="urn:x"><w:body>{body}</w:body></w:document>"#)),
        ("_rels/.rels", format!(r#"<Relationships xmlns="{PACKAGE}/relationships"><Relationship Id="a" Type="{R}/officeDocument" Target="{main}"/></Relationships>"#)),
    ].into_iter().map(|(k, v)| (k.to_string(), v.into_bytes())).collect() };
    let body = r#"<w:p><w:r><w:txbxContent><w:p><w:pPr><w:sectPr/></w:pPr></w:p></w:txbxContent></w:r></w:p>
        <w:sectPr><x:headerReference w:type="default" r:id="no"/></w:sectPr>"#;
    let mut marked = files(body, "word/document.xml");
    apply(&mut marked, "SECRET").unwrap();
    let doc = xml(&marked["word/document.xml"]).unwrap();
    let real = doc.descendants().filter(|n| n.has_tag_name((w,"sectPr"))).last().unwrap();
    assert_eq!(real.children().filter(|n| n.has_tag_name((w,"headerReference")) || n.has_tag_name((w,"footerReference"))).count(), 6);
    assert!(apply(&mut files(body, "/word/document.xml"), "SECRET").is_ok());
    assert!(apply(&mut files(body, "word/real.xml"), "SECRET").unwrap_err().to_string().contains("word/document.xml"));
}
