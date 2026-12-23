//! Text and basic structure for the viewer. Only read parts in the uploaded archive.
use crate::office::{self, xml, Parts};
use anyhow::{ensure, Context, Result};
use roxmltree::Node;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub fn preview(bytes: &[u8]) -> Value {
    read(bytes).unwrap_or_else(|_| json!({"note":"Word preview unavailable. Download the file to open it."}))
}

fn child<'a, 'input>(n: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    n.children().find(|c| c.has_tag_name(name))
}

fn attr<'a>(n: Node<'a, '_>, name: &str) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == name).map(|a| a.value())
}

fn val<'a>(n: Node<'a, '_>, name: &str) -> Option<&'a str> {
    attr(child(n, name)?, "val")
}

fn enabled(n: Node, name: &str) -> bool {
    child(n, name).is_some_and(|c| !matches!(attr(c, "val"), Some("0" | "off" | "false")))
}

// A list instance points to the definition of its levels in numbering.xml.
#[derive(Default)]
struct Lists {
    definitions: BTreeMap<u32, u32>,
    bullets: BTreeMap<(u32, u32), bool>,
}

impl Lists {
    fn read(files: &Parts) -> Result<Self> {
        let mut lists = Self::default();
        let Some(bytes) = files.get("word/numbering.xml") else { return Ok(lists) };
        for n in xml(bytes)?.root_element().children() {
            if n.has_tag_name("num") {
                if let (Some(id), Some(def)) = (attr(n, "numId"), val(n, "abstractNumId")) {
                    lists.definitions.insert(id.parse()?, def.parse()?);
                }
            } else if n.has_tag_name("abstractNum") {
                let Some(id) = attr(n, "abstractNumId") else { continue };
                let id = id.parse()?;
                for level in n.children().filter(|l| l.has_tag_name("lvl")) {
                    let i = attr(level, "ilvl").unwrap_or("0").parse()?;
                    lists.bullets.insert((id, i), val(level, "numFmt") == Some("bullet"));
                }
            }
        }
        Ok(lists)
    }

    fn kind(&self, props: Node, style: &str) -> Option<&'static str> {
        if let Some(num) = child(props, "numPr") {
            if let Some(id) = val(num, "numId").and_then(|s| s.parse::<u32>().ok()) {
                if id == 0 { return None }
                let level = val(num, "ilvl").and_then(|s| s.parse().ok()).unwrap_or(0);
                let bullet = self.definitions.get(&id).and_then(|d| self.bullets.get(&(*d,level)));
                if let Some(b) = bullet { return Some(if *b { "bullet" } else { "number" }) }
            }
            if !style.starts_with("listbullet") { return Some("number") }
        }
        if style.starts_with("listbullet") { Some("bullet") }
        else if style.starts_with("listnumber") { Some("number") }
        else { None }
    }
}

// Use the first referenced header, including the marking inserted by template generation.
// Never open a URL. Some simple writers include just header1.xml without relationships.
fn header(files: &Parts, body: Node) -> Result<String> {
    let path = if let Some(bytes) = files.get("word/_rels/document.xml.rels") {
        let rels = xml(bytes)?;
        let Some(id) = body.descendants().find(|n| n.has_tag_name("headerReference")).and_then(|n| attr(n,"id")) else { return Ok(String::new()) };
        let Some(link) = rels.root_element().children().find(|n| attr(*n,"Id") == Some(id)) else { return Ok(String::new()) };
        if attr(link,"TargetMode") == Some("External") { return Ok(String::new()) }
        let target = attr(link,"Target").context("Missing header target")?;
        if let Some(path) = target.strip_prefix('/') { path.to_owned() } else { format!("word/{}",target.trim_start_matches("./")) }
    } else { "word/header1.xml".to_owned() };
    let Some(bytes) = files.get(&path) else { return Ok(String::new()) };
    let doc = xml(bytes)?;
    ensure!(doc.root_element().has_tag_name("hdr"), "Invalid Word header");
    let mut text = String::new();
    for n in doc.descendants() {
        if n.has_tag_name("p") && !text.is_empty() { text.push('\n') }
        if n.has_tag_name("t") { text.push_str(n.text().unwrap_or("")) }
        if text.len() > 8000 { break }
    }
    Ok(text.chars().take(2000).collect())
}

pub(super) const BLOCKS: usize = 2000;
pub(super) const RUNS: usize = 20_000;
pub(super) const TEXT: usize = 1 << 20;
struct Page {
    lists: Lists,
    left: usize,
    more: bool,
    runs_left: usize,
    text_left: usize,
}

impl Page {
    fn take(&mut self) -> bool {
        if self.left == 0 { self.more = true; return false }
        self.left -= 1;
        true
    }

    fn paragraph(&mut self, p: Node, out: &mut Vec<Value>) {
        if self.left == 0 { self.more = true; return }
        let props = child(p,"pPr").unwrap_or(p);
        let style = val(props,"pStyle").unwrap_or("").to_ascii_lowercase();
        let heading = style.strip_prefix("heading").and_then(|s| s.trim().parse::<u8>().ok())
            .filter(|i| (1..=9).contains(i)).map(|i| i.min(6));
        let list = self.lists.kind(props, &style);
        let mut runs = vec![];
        if enabled(props,"pageBreakBefore") {
            if !self.take() { return }
            out.push(json!({"page":true}));
        }
        // Include the text of hyperlinks, never their destinations.
        let mut after_break = false;
        // Content controls and tracked insertions wrap runs too. Text boxes and deletions stay out
        let runs_in = |r: &Node| r.ancestors().skip(1).take_while(|n| *n != p)
            .all(|n| matches!(n.tag_name().name(), "hyperlink" | "ins" | "sdt" | "sdtContent" | "smartTag" | "fldSimple"));
        for run in p.descendants().filter(|n| n.has_tag_name("r")).filter(runs_in) {
            let fmt = child(run,"rPr").unwrap_or(run);
            let (bold, italic) = (enabled(fmt,"b"), enabled(fmt,"i"));
            for n in run.children() {
                let text = match n.tag_name().name() {
                    "t" => n.text().unwrap_or(""),
                    "tab" => "\t",
                    "br" if attr(n,"type") == Some("page") => {
                        if !runs.is_empty() {
                            if !self.take() { return }
                            out.push(json!({"runs":runs,"heading":heading,"list":list}));
                            runs.clear();
                        }
                        if !self.take() { return }
                        out.push(json!({"page":true}));
                        after_break = true;
                        continue
                    }
                    "br" | "cr" => "\n",
                    _ => continue,
                };
                if self.runs_left == 0 || self.text_left < text.len() { self.more = true; break }
                self.runs_left -= 1;
                self.text_left -= text.len();
                runs.push(json!({"text":text,"bold":bold,"italic":italic}));
            }
            if self.more { break }
        }
        if runs.is_empty() && after_break { return }
        if self.take() { out.push(json!({"runs":runs,"heading":heading,"list":list})) }
    }

    fn table(&mut self, table: Node) -> Value {
        let mut rows = vec![];
        for row in table.children().filter(|n| n.has_tag_name("tr")) {
            let mut cells = vec![];
            for cell in row.children().filter(|n| n.has_tag_name("tc")) {
                let mut contents = vec![];
                for p in cell.children().filter(|n| n.has_tag_name("p")) {
                    self.paragraph(p, &mut contents);
                    if self.more { break }
                }
                if self.more && contents.is_empty() { break }
                if contents.is_empty() && !self.take() { break }
                cells.push(contents);
                if self.more { break }
            }
            if !cells.is_empty() { rows.push(cells) }
            if self.more { break }
        }
        json!({"rows":rows})
    }
}

fn read(bytes: &[u8]) -> Result<Value> {
    ensure!(bytes.len() <= 16 << 20, "Document too large");
    let files = office::unpack(bytes)?;
    let doc = xml(files.get("word/document.xml").context("Missing Word document")?)?;
    let body = child(doc.root_element(),"body").context("Missing Word body")?;
    // Bound the DOM even for a single paragraph with thousands of formatting changes.
    let mut page = Page { lists: Lists::read(&files)?, left: BLOCKS, more: false, runs_left: RUNS, text_left: TEXT };
    let mut blocks = vec![];
    // Content controls, such as a table of contents, hold paragraphs of their own
    let inside = |n: &Node| n.ancestors().skip(1).take_while(|a| *a != body).all(|a| matches!(a.tag_name().name(), "sdt" | "sdtContent"));
    for n in body.descendants().filter(|n| n.has_tag_name("p") || n.has_tag_name("tbl")).filter(inside) {
        if n.has_tag_name("p") { page.paragraph(n, &mut blocks) }
        else if n.has_tag_name("tbl") && page.take() { blocks.push(page.table(n)) }
        if page.more { break }
    }
    Ok(json!({"header":header(&files,body)?, "blocks":blocks, "more":page.more}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    fn document(body: &str, parts: &[(&str, &str)]) -> Value {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let main = format!(r#"<document xmlns:w="urn:w"><body>{body}</body></document>"#);
        for (name, part) in std::iter::once(("word/document.xml", main.as_str())).chain(parts.iter().copied()) {
            zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(part.as_bytes()).unwrap();
        }
        preview(&zip.finish().unwrap().into_inner())
    }

    #[test]
    fn linked_header_and_lists() {
        let page = document(r#"<p><pPr><numPr><numId w:val="4"/></numPr></pPr><r><t>One</t></r></p>
            <p><pPr><pStyle w:val="ListNumber"/></pPr><hyperlink><r><rPr><b w:val="0"/><i/></rPr><t>Two</t></r></hyperlink></p>
            <sectPr><headerReference w:id="h"/></sectPr>"#, &[
            ("word/_rels/document.xml.rels", r#"<Relationships><Relationship Id="h" Target="/word/top.xml"/></Relationships>"#),
            ("word/header1.xml", "<hdr><p><r><t>Unused</t></r></p></hdr>"),
            ("word/top.xml", "<hdr><p><r><t>A &amp; B</t></r></p></hdr>"),
            ("word/numbering.xml", r#"<numbering><num numId="4"><abstractNumId val="9"/></num>
              <abstractNum abstractNumId="9"><lvl ilvl="0"><numFmt val="bullet"/></lvl></abstractNum></numbering>"#),
        ]);
        assert_eq!(page["header"], "A & B");
        assert_eq!(page["blocks"][0]["list"], "bullet");
        assert_eq!(page["blocks"][1]["list"], "number");
        assert_eq!(page["blocks"][1]["runs"][0], json!({"text":"Two","bold":false,"italic":true}));
    }

    #[test]
    fn text_in_controls_and_insertions() {
        let page = document(r#"<sdt><sdtContent><p><r><t>Contents</t></r></p></sdtContent></sdt>
            <p><ins><r><t>new</t></r></ins><del><r><t>old</t></r></del><r><txbxContent><p><r><t>box</t></r></p></txbxContent></r></p>"#, &[]);
        let text = |i: usize| page["blocks"][i]["runs"].as_array().unwrap().iter().map(|r| r["text"].as_str().unwrap()).collect::<String>();
        assert_eq!((text(0).as_str(), text(1).as_str(), page["blocks"].as_array().unwrap().len()), ("Contents", "new", 2));
        assert_eq!(document(&format!("<p><r><t>{}</t></r></p>", "x".repeat(1 << 21)), &[])["more"], true);
    }
    #[test]
    fn page_breaks_and_limits() {
        let page = document(r#"<p><r><t>A</t><br w:type="page"/><t>B</t><br w:type="page"/></r></p>"#, &[]);
        assert_eq!(page["blocks"].as_array().unwrap().len(), 4);
        assert_eq!(page["blocks"][1]["page"], true);
        assert_eq!(page["blocks"][2]["runs"][0]["text"], "B");
        for count in [2000, 2001] {
            let page = document(&"<p/>".repeat(count), &[]);
            assert_eq!(page["blocks"].as_array().unwrap().len(), 2000);
            assert_eq!(page["more"], count > 2000);
        }
        let table = document(&format!("<tbl><tr>{}</tr></tbl>", "<tc><p/></tc>".repeat(2000)), &[]);
        assert_eq!(table["more"], true);
        assert_eq!(table["blocks"][0]["rows"][0].as_array().unwrap().len(), 1999);
        let runs = document(&format!("<p><r>{}</r></p>", "<t>a</t>".repeat(20_001)), &[]);
        assert_eq!(runs["more"], true);
        assert_eq!(runs["blocks"][0]["runs"].as_array().unwrap().len(), 20_000);
        assert!(document("<p>", &[])["note"].is_string());
        assert!(preview(b"broken")["note"].is_string());
    }
}
