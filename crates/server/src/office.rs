//! Document inputs share download permissions and storage with the documents API.
use crate::{documents, host::PHost};
use anyhow::{bail, ensure, Context, Result};
use papillon_expr::Value;
use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

pub type Parts = BTreeMap<String, Vec<u8>>;

pub fn input(h: &PHost, doc: &Value) -> Result<(String, Vec<u8>)> {
    let id = doc.to_text();
    ensure!(crate::http::can_download(h, &id)?, "You can't open this document");
    let row = h.c.borrow_mut().query_opt("select ext,bytes,object_key,size from pp_document where id=$1 and size <= 16777216", &[&id])?
        .context("Choose an existing document up to 16 MiB")?;
    Ok((row.get::<_,String>(0).to_ascii_lowercase(), documents::read(&h.app.cfg, &row, 1)?))
}

// OLE directory entries are 128-byte aligned. Look for a stream (type 2)
// with an exact UTF-16LE name, without following sector chains from the file.
pub fn ole_stream(bytes: &[u8], name: &str) -> bool {
    if !bytes.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1") { return false }
    let name: Vec<_> = name.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    let Some(body) = bytes.get(512..bytes.len().min(16 << 20)) else { return false };
    body.chunks_exact(128).any(|entry| {
        entry[66] == 2 && usize::from(u16::from_le_bytes([entry[64], entry[65]])) == name.len()
            && entry[..64].starts_with(&name)
    })
}

pub fn unpack(bytes: &[u8]) -> Result<Parts> {
    unpack_zip(bytes, "Invalid Office document")
}

pub fn unpack_zip(bytes: &[u8], invalid: &'static str) -> Result<Parts> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).context(invalid)?;
    ensure!(zip.len() <= 2048, "Too many files in this document");
    let mut parts = Parts::new();
    let mut remaining = 32 << 20;
    for i in 0..zip.len() {
        let file = zip.by_index(i)?;
        if file.is_dir() { continue }
        let name = file.name()?.into_owned();
        ensure!(file.enclosed_name().is_some() && !name.split('/').any(|s| matches!(s,"."|".."|"")) && !name.contains('\\'), "Invalid Office file name");
        let mut part = Vec::new();
        file.take(remaining + 1).read_to_end(&mut part)?;
        remaining = remaining.checked_sub(part.len() as u64).context("Document exceeds 32 MiB unpacked")?;
        ensure!(parts.insert(name, part).is_none(), "Duplicate Office file");
    }
    Ok(parts)
}

#[cfg(test)]
pub fn compound(stream: &str) -> Vec<u8> {
    let mut bytes = vec![0; 512 + 128];
    bytes[..8].copy_from_slice(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1");
    let name: Vec<_> = stream.encode_utf16().flat_map(u16::to_le_bytes).collect();
    bytes[512..512 + name.len()].copy_from_slice(&name);
    bytes[512 + 64] = (name.len() + 2) as u8;
    bytes[512 + 66] = 2;
    bytes
}

#[test]
fn ole_requires_a_stream_entry() {
    let mut bytes = compound("Book");
    bytes.extend_from_within(512..);
    bytes[512 + 66] = 1; // Storage, not a stream.
    assert!(ole_stream(&bytes, "Book"));
    bytes[640 + 64] = 8; // Length must include the terminator.
    assert!(!ole_stream(&bytes, "Book"));
    bytes[640 + 64] = 10;
    bytes[0] = 0;
    assert!(!ole_stream(&bytes, "Book"));
}

#[test]
fn word_explains_unsupported_templates() {
    for (ext, stream, hint) in [
        ("docx", "EncryptionInfo", "save it without a password"),
        ("doc", "WordDocument", "save it as .docx"),
        ("docx", "WordDocument", "save it as .docx"),
    ] {
        for as_pdf in [None, Some("")] {
            let err = template_bytes(ext, &compound(stream), &Value::Null, as_pdf.is_some(), "").unwrap_err();
            assert!(err.to_string().contains(hint), "{err}");
        }
    }
}

/// How deep an Office file's elements may nest. Tables inside tables and text boxes go further than packages do.
pub const DEEPEST: usize = 256;
pub fn xml(bytes: &[u8]) -> Result<roxmltree::Document<'_>> {
    let text = std::str::from_utf8(bytes)?;
    papillon_package::xml::check_depth(text, DEEPEST)?;
    Ok(roxmltree::Document::parse_with_options(text, roxmltree::ParsingOptions{nodes_limit:500_000,..Default::default()})?)
}

mod marking;
pub fn generate(h: &PHost, ext: &str, name: &str, folder: Option<&str>, template: &Value, data: &Value, interface: &Value) -> Result<Value> {
    let marking = crate::ui::marking(h)?;
    let bytes = if !interface.is_null() {
        ensure!(template.is_empty() && ext == "pdf", "Use either a PDF interface or a template");
        let mut out = String::new();
        printable(interface, &mut out, 0)?;
        pdf(&out, &marking)?
    } else {
        let (kind, bytes) = input(h, template)?;
        template_bytes(&kind, &bytes, data, ext == "pdf", &marking)?
    };
    save(h,ext,name,folder,&bytes)
}

fn template_bytes(ext: &str, bytes: &[u8], data: &Value, pdf_output: bool, marking: &str) -> Result<Vec<u8>> {
    let as_pdf = pdf_output.then_some(marking);
    if let ("txt", Some(marking)) = (ext, as_pdf) { return pdf(&merge(std::str::from_utf8(bytes)?, data)?, marking) }
    if matches!(ext, "doc" | "docx") {
        ensure!(!ole_stream(bytes, "EncryptionInfo"), "This document is password protected, save it without a password");
        ensure!(!ole_stream(bytes, "WordDocument"), "This is an old .doc document, save it as .docx");
    }
    ensure!(ext == "docx", "Choose a Word (.docx) template, or a text file for PDF");
    word(bytes, data, pdf_output, marking)
}

/// A new text or HTML file from a template of the same kind. Values are escaped in HTML, so data never becomes markup.
pub fn generate_text(h: &PHost, name: &str, folder: Option<&str>, template: &Value, data: &Value) -> Result<Value> {
    let (ext, bytes) = input(h, template)?;
    save(h, &ext, name, folder, text_template(&ext, &bytes, data)?.as_bytes())
}
fn text_template(ext: &str, bytes: &[u8], data: &Value) -> Result<String> {
    let html = matches!(ext, "html" | "htm");
    ensure!(html || ext == "txt", "Choose a .txt or .html template");
    let text = std::str::from_utf8(bytes).context("Save the template as UTF-8")?.trim_start_matches('\u{feff}');
    if !html { return merge(text, data) }
    let safe = data.fields().into_iter().flatten().map(|(k, v)| (k.clone(), Value::text(papillon_package::xml::esc_attr(&v.to_text())))).collect();
    merge(text, &Value::map(safe))
}
#[test]
fn text_templates_keep_data_out_of_markup() {
    let data = Value::map([("Name".into(), Value::text("<b>A & \"B\"</b> {{name}}")), ("n".into(), Value::Int(3))].into());
    assert_eq!(text_template("html", b"\xef\xbb\xbf<p title=\"{{name}}\">###n###</p>", &data).unwrap(), "<p title=\"&lt;b&gt;A &amp; &quot;B&quot;&lt;/b&gt; {{name}}\">3</p>");
    assert_eq!(text_template("txt", b"{{n}}: {{name}}", &data).unwrap(), "3: <b>A & \"B\"</b> {{name}}");
    assert!(text_template("txt", b"{{other}}", &data).is_err() && text_template("docx", b"", &data).is_err() && text_template("txt", &[0xff], &data).is_err());
}

pub fn save(h: &PHost, ext:&str, name:&str, folder:Option<&str>, bytes:&[u8]) -> Result<Value> {
    let name = name.trim();
    ensure!(!name.is_empty() && name.len() <= 255 && !name.contains(['/', '\\']) && !name.chars().any(char::is_control), "Give the document a file name");
    let id = uuid::Uuid::new_v4().to_string();
    // A resumed process can run outside the visitor's original HTTP request.
    let mut c = h.c.borrow_mut();
    // Only a file the visitor keeps is the visitor's. One filed in a folder belongs to the application,
    // and mustn't be cleaned up with the screen or count against the portal's upload limit
    let screen: Option<String> = if folder.is_some() { None } else { c.query_one("select portal_screen from pp_process where id=$1", &[&h.pid.get()])?.get(0) };
    documents::insert_scoped(&h.app.cfg, &mut c, &id, name, ext, folder, bytes, &h.user.username, screen.as_deref())?;
    // Filed by a portal's process: inside portals only that visitor's form reaches it
    if folder.is_some() && h.pid.get() != 0 { c.execute("update pp_document set from_portal=(select portal_screen from pp_process where id=$2) where id=$1", &[&id, &h.pid.get()])?; }
    Ok(Value::obj("document", id))
}

// Visit only display properties. Never serialize callbacks, hidden metadata or passwords.
fn printable(v: &Value, out: &mut String, depth: usize) -> Result<()> {
    ensure!(depth < 64 && out.len() < 500_000, "Interface is too large to print");
    match v {
        Value::List(items) => for item in items.iter() { printable(item, out, depth+1)? },
        Value::Map(_) | Value::Typed(..) => {
            let kind = v.field("#t").map(Value::to_text).unwrap_or_default();
            if kind == "encryptedTextField" || v.field("showWhen").is_some_and(|x| !x.truthy()) { return Ok(()) }
            for key in ["titleBar","title","label","instructions","text","value","contents","columns","items","bodyContents","secondaryContents"] {
                if let Some(child) = v.field(key) { printable(child,out,depth+1)? }
            }
        }
        Value::Null | Value::Func(_) => (),
        _ => { out.push_str(&v.to_text()); out.push('\n'); }
    }
    Ok(())
}

// Record offsets in the original paragraph so replacement text is never
// scanned as a marker. Text outside each marker stays in its own Word run.
fn replacements(text: &str, data: &Value) -> Result<Vec<(usize, usize, String)>> {
    let mut edits = vec![];
    let mut at = 0;
    let mut total = 0;
    while let Some(start) = text[at..].match_indices(['{','#']).map(|(i,_)| at+i)
        .find(|&i| text[i..].starts_with("{{") || text[i..].starts_with("###")) {
        let (open, close) = if text[start..].starts_with("{{") { (2, "}}") } else { (3, "###") };
        let (key, after) = text[start+open..].split_once(close).context("Unclosed template marker")?;
        let value = data.field(key.trim()).with_context(|| format!("Missing template field {}",key.trim()))?.to_text();
        total += value.len();
        ensure!(edits.len() < 10000 && total <= 1_000_000, "Too much template text");
        let end = text.len()-after.len();
        edits.push((start, end, value));
        at = end;
    }
    Ok(edits)
}

pub(crate) fn merge(text: &str, data: &Value) -> Result<String> {
    let mut out = String::new();
    let mut at = 0;
    for (start, end, value) in replacements(text, data)? {
        out.push_str(&text[at..start]);
        out.push_str(&value);
        at = end;
    }
    out.push_str(&text[at..]);
    Ok(out)
}

/// Use the same one-pass substitution and size bounds as document generation.
pub fn email_template(ext: &str, bytes: &[u8], args: &papillon_expr::value::Fields) -> Result<(String, bool)> {
    let html = matches!(ext, "html" | "htm");
    ensure!(html || ext == "txt", "Choose an HTML or text email template");
    let text = std::str::from_utf8(bytes).context("Use UTF-8 for the email template")?;
    let fields = args.iter().filter_map(|(k, v)| {
        let name = k.strip_prefix("ae-key-")?;
        let value = v.to_text();
        Some((name.to_owned(), Value::text(if html { papillon_package::xml::esc_attr(&value) } else { value })))
    }).collect();
    Ok((merge(text.trim_start_matches('\u{feff}'), &Value::map(fields))?, html))
}

#[test]
fn template_substitutions_are_literal_and_html_safe() {
    let args = [("ae-key-owner".into(), Value::text("Zoë & <lead> ###owner###"))].into_iter().collect();
    assert_eq!(email_template("html", b"<p>###owner###</p>", &args).unwrap(),
        ("<p>Zoë &amp; &lt;lead&gt; ###owner###</p>".into(), true));
    assert_eq!(email_template("txt", b"###owner###", &args).unwrap().0, "Zoë & <lead> ###owner###");
    assert!(email_template("txt", b"###absent###", &args).is_err());
}

fn word(bytes: &[u8], data: &Value, pdf_output: bool, marking: &str) -> Result<Vec<u8>> {
    let mut parts = unpack(bytes)?;
    let body = parts.get_mut("word/document.xml").context("Missing Word document body")?;
    let result = word_part(body, "document", data, pdf_output.then_some(marking))?;
    if pdf_output { return Ok(result) }
    *body = result;
    let mut total = 0;
    for (path, bytes) in &mut parts {
        // Word stores default, even-page and first-page variants separately.
        if let Some(name) = path.strip_prefix("word/").and_then(|n| n.strip_suffix(".xml")).filter(|n| !n.contains('/')) {
            for (prefix, root) in [("header","hdr"),("footer","ftr")] {
                if name.strip_prefix(prefix).is_some_and(|n| n.bytes().all(|c| c.is_ascii_digit())) {
                    *bytes = word_part(bytes,root,data,None)?;
                }
            }
        }
        total += bytes.len();
        ensure!(total <= 32 << 20, "Generated document is too large");
    }
    if !marking.trim().is_empty() { marking::apply(&mut parts, marking.trim())? }
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, part) in parts {
        zip.start_file(name, zip::write::SimpleFileOptions::default())?;
        zip.write_all(&part)?;
    }
    Ok(zip.finish()?.into_inner())
}

fn word_part(body: &[u8], root: &str, data: &Value, as_pdf: Option<&str>) -> Result<Vec<u8>> {
    const LIMIT: usize = 16 << 20;
    let doc = xml(body)?;
    ensure!(doc.root_element().has_tag_name(root), "Invalid Word {root}");
    let src = doc.input_text();
    let mut out = String::new();
    let mut changes = Vec::new();
    let mut pending_bytes = 0;
    for p in doc.descendants().filter(|n| n.has_tag_name("p")) {
        // A text box starts a separate set of paragraphs inside the host paragraph.
        if let Some(parent) = p.ancestors().skip(1).find(|n| n.has_tag_name("p") || n.has_tag_name("txbxContent")) {
            if parent.has_tag_name("p") { continue }
        }
        // Word often supplies the same drawing twice, once as a legacy fallback.
        if as_pdf.is_some() && p.ancestors().filter(|n| n.has_tag_name("Fallback") || n.has_tag_name("Choice")).any(|branch| {
            let Some(alt) = branch.parent().filter(|a| a.has_tag_name("AlternateContent")) else { return false };
            alt.children().find(|c| c.has_tag_name("Choice") && c.descendants().any(|d| d.has_tag_name("txbxContent")))
                .is_some_and(|chosen| chosen != branch)
        }) { continue }
        let nodes: Vec<_> = p.descendants().filter(|n| n.has_tag_name("t"))
            .filter(|n| !n.ancestors().take_while(|a| *a != p).any(|a| a.has_tag_name("p") || a.has_tag_name("txbxContent")))
            .filter_map(|n| n.first_child().filter(|t| t.is_text())).collect();
        let text: String = nodes.iter().filter_map(|n| n.text()).collect();
        if as_pdf.is_some() {
            out.push_str(&merge(&text, data)?);
            out.push('\n');
            ensure!(out.len() <= LIMIT, "Generated document is too large");
        } else if text.contains("{{") || text.contains("###") {
            let mut edits = replacements(&text, data)?.into_iter().peekable();
            let (mut consumed, mut end) = (0, 0);
            for n in &nodes {
                end += n.text().unwrap_or("").len();
                let mut run = String::new();
                while edits.peek().is_some_and(|e| e.0 < end) {
                    let (start, finish, value) = edits.next().unwrap();
                    run.push_str(&text[consumed..start]);
                    run.push_str(&value);
                    consumed = finish;
                }
                if consumed < end { run.push_str(&text[consumed..end]); consumed = end; }
                let escaped = run.replace('&',"&amp;").replace('<',"&lt;").replace('>',"&gt;");
                pending_bytes += escaped.len();
                ensure!(pending_bytes <= LIMIT, "Generated document is too large");
                changes.push((n.range(), escaped));
            }
        }
    }
    if let Some(marking) = as_pdf { return pdf(&out, marking) }
    // Runs of the host paragraph can fall on both sides of a text box.
    changes.sort_unstable_by_key(|(range,_)| range.start);
    let mut at = 0;
    for (range, run) in changes {
        ensure!(range.start >= at, "Overlapping Word text");
        out.push_str(&src[at..range.start]);
        out.push_str(&run);
        ensure!(out.len() <= LIMIT, "Generated document is too large");
        at = range.end;
    }
    out.push_str(&src[at..]);
    xml(out.as_bytes())?;
    Ok(out.into_bytes())
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::from("<"), |mut s, b| { let _ = write!(s, "{b:02X}"); s }) + ">"
}
/// The bytes the PDF's built-in fonts use for this text.
fn win_ansi(text: &str) -> Result<Vec<u8>> {
    let mut bytes = vec![];
    for c in text.chars() {
        match c {
            '\t' => bytes.extend_from_slice(b"    "),
            ' '..='~' | '\u{a0}'..='\u{ff}' => bytes.push(c as u8),
            '€' => bytes.push(128), '…' => bytes.push(133),
            '‘' => bytes.push(145), '’' => bytes.push(146),
            '“' => bytes.push(147), '”' => bytes.push(148),
            '•' => bytes.push(149), '–' => bytes.push(150), '—' => bytes.push(151),
            _ => bail!("PDF files can't hold the character {c} (U+{:04X}). Use a Word document for this text", c as u32),
        }
    }
    Ok(bytes)
}

// Courier at 10pt fits 84 characters between the margins. Hex strings keep all
// user text separate from PDF instructions. Offsets are byte positions.
fn pdf(text: &str, marking: &str) -> Result<Vec<u8>> {
    ensure!(!text.trim().is_empty() && text.len() <= 500_000, "Choose printable text up to 500 KB");
    if let Some(c) = text.chars().find(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t')) {
        bail!("Unsupported control character U+{:04X} in PDF text", c as u32)
    }
    let mut lines = vec![];
    for line in text.lines() {
        let bytes = win_ansi(line)?;
        if bytes.is_empty() { lines.push(vec![]) }
        lines.extend(bytes.chunks(84).map(|s| s.to_vec()));
        ensure!(lines.len() <= 10000, "Too many lines for a PDF");
    }
    // At the top and bottom of every page. A long one gets smaller, because part of a marking would be wrong.
    let marking = win_ansi(marking.trim()).context("The system marking can't be printed")?;
    let mut bars = String::new();
    if !marking.is_empty() {
        let size = (540.0 / (0.6 * marking.len() as f64)).min(11.0);
        let left = (612.0 - 0.6 * size * marking.len() as f64) / 2.0;
        for y in [766, 26] { bars.push_str(&format!("BT /F2 {size:.2} Tf {left:.2} {y} Td {} Tj ET\n", hex(&marking))) }
    }
    let mut objects = vec!["<< /Type /Catalog /Pages 2 0 R >>".to_string(),String::new(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Courier /Encoding /WinAnsiEncoding >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Courier-Bold /Encoding /WinAnsiEncoding >>".to_string()];
    let mut kids = String::new();
    for page in lines.chunks(50) {
        let id = objects.len()+1;
        kids.push_str(&format!("{id} 0 R "));
        let mut stream = String::from("BT /F1 10 Tf 14 TL 54 738 Td\n");
        for line in page {
            stream.push_str(&hex(line));
            stream.push_str(" Tj T*\n");
        }
        stream.push_str("ET\n");
        stream.push_str(&bars);
        objects.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {} 0 R >>",id+1));
        objects.push(format!("<< /Length {} >>\nstream\n{stream}endstream",stream.len()));
    }
    objects[1] = format!("<< /Type /Pages /Count {} /Kids [{kids}] >>",(objects.len()-4)/2);
    let mut out = b"%PDF-1.4\n".to_vec();
    let n = objects.len()+1;
    let mut offsets = format!("xref\n0 {n}\n0000000000 65535 f \n");
    for (i,obj) in objects.iter().enumerate() {
        offsets.push_str(&format!("{:010} 00000 n \n",out.len()));
        writeln!(out,"{} 0 obj\n{obj}\nendobj",i+1)?;
    }
    let start = out.len();
    writeln!(out,"{offsets}trailer\n<< /Size {n} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF")?;
    Ok(out)
}

#[test]
fn markers_are_single_pass_and_required() {
    let data = Value::from_json(&serde_json::json!({"Name":"{{other}}", "other":"X"}));
    assert_eq!(merge("{{ name }} / {{other}}", &data).unwrap(), "{{other}} / X");
    assert_eq!(merge("#1 ###Name### {{other}}", &data).unwrap(), "#1 {{other}} X");
    assert!(merge("{{missing}}", &data).is_err());
    assert!(merge("{{name", &data).is_err());
    assert!(pdf(" ", "").is_err());
    assert!(pdf("a\0b", "").is_err());
    assert!(pdf("水", "").unwrap_err().to_string().contains("U+6C34"));
}
#[test]
fn deeply_nested_documents_are_refused() {
    let nested = |n| format!("{}{}", "<w>".repeat(n), "</w>".repeat(n));
    let small = std::thread::Builder::new().stack_size(2 << 20).spawn(move || {
        (xml(nested(DEEPEST).as_bytes()).is_ok(), xml(nested(200_000).as_bytes()).is_err())
    }).unwrap();
    assert_eq!(small.join().unwrap(), (true, true));
}

#[cfg(test)]
fn word_template(body: &str, header: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (path, root, content) in [("word/document.xml","document",body), ("word/header1.xml","hdr",header)] {
        zip.start_file(path, zip::write::SimpleFileOptions::default()).unwrap();
        write!(zip, r#"<w:{root} xmlns:w="urn:w" xmlns:v="urn:v">{content}</w:{root}>"#).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[test]
fn word_fills_text_boxes_separately_from_their_paragraphs() {
    let row = "<w:tr><w:tc><w:p><w:r><w:t>###item###</w:t></w:r></w:p></w:tc></w:tr>";
    let label = "<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>{{na</w:t></w:r><w:r><w:t>me}}!</w:t></w:r></w:p>";
    let shape = format!("<w:r><w:pict><v:shape><v:textbox><w:txbxContent>{label}<w:tbl>{row}{row}</w:tbl></w:txbxContent></v:textbox></v:shape></w:pict></w:r>");
    let body = "<w:body><w:p><w:r><w:t>Dear {{na</w:t></w:r>SHAPE<w:r><w:t>me}},</w:t></w:r></w:p></w:body>".replace("SHAPE", &shape);
    let header = format!("<w:p>{shape}</w:p>");
    let template = word_template(&body, &header);
    let data = Value::from_json(&serde_json::json!({"name":"A & <B>", "item":"{{name}}"}));
    let parts = unpack(&word(&template, &data, false, "").unwrap()).unwrap();
    for (path, original) in [("word/document.xml",body), ("word/header1.xml",header)] {
        let doc = xml(&parts[path]).unwrap();
        let expected = original.replace("{{na","A &amp; &lt;B&gt;").replace("me}}","").replace("###item###","{{name}}");
        assert!(doc.input_text().contains(&expected), "{}", doc.input_text());
    }
}

#[test]
fn word_and_pdf_require_and_print_box_fields() {
    let template = word_template("<w:body><w:p><w:r><w:t>Hi</w:t><w:txbxContent><w:p><w:r><w:t>{{absent}}</w:t></w:r></w:p></w:txbxContent></w:r></w:p></w:body>", "");
    assert_eq!(template_bytes("docx", &template, &Value::Null, true, "").unwrap_err().to_string(), "Missing template field absent");
    let data = Value::from_json(&serde_json::json!({"absent":"In the box"}));
    assert_eq!(template_bytes("docx", &template, &data, true, "").unwrap(), pdf("Hi\nIn the box\n", "").unwrap());
    assert_eq!(template_bytes("txt", b"Hi", &Value::Null, true, "").unwrap(), pdf("Hi", "").unwrap());
    assert!(template_bytes("txt", b"Hi", &Value::Null, false, "").is_err());
    assert_eq!(word(&template, &Value::Null, false, "").unwrap_err().to_string(), "Missing template field absent");
}

#[test]
fn pdf_uses_one_copy_of_an_alternate_drawing() {
    let shape = "<w:txbxContent><w:p><w:r><w:t>Box</w:t></w:r></w:p></w:txbxContent>";
    let body = format!("<w:p><w:r><w:t>Hi</w:t><w:AlternateContent><w:Choice>{shape}</w:Choice><w:Fallback>{shape}</w:Fallback></w:AlternateContent></w:r></w:p>");
    assert_eq!(word(&word_template(&body, ""), &Value::Null, true, "").unwrap(), pdf("Hi\nBox\n", "").unwrap());
}

#[test]
fn nested_word_boxes_share_the_document_depth_limit() {
    // The document, body and innermost paragraph, run and text take five levels.
    let boxes = (DEEPEST - 5) / 3;
    let content = format!("{}<w:p><w:r><w:t>{{{{item}}}}</w:t></w:r></w:p>{}",
        "<w:p><w:r><w:txbxContent>".repeat(boxes), "</w:txbxContent></w:r></w:p>".repeat(boxes));
    let template = |extra| word_template(&format!("<w:body>{}{content}{}</w:body>",
        "<w:sdt>".repeat(extra), "</w:sdt>".repeat(extra)), "");
    let data = Value::from_json(&serde_json::json!({"item":"inside"}));
    let padding = DEEPEST - 5 - 3*boxes;
    let parts = unpack(&word(&template(padding), &data, false, "").unwrap()).unwrap();
    assert!(std::str::from_utf8(&parts["word/document.xml"]).unwrap().contains("<w:t>inside</w:t>"));
    assert!(word(&template(padding+1), &data, false, "").unwrap_err().to_string().contains("nest at most"));
}

#[test]
fn the_system_marking_prints_on_every_pdf_page() {
    let count = |bytes: &[u8], what: &str| String::from_utf8_lossy(bytes).matches(what).count();
    let three = "line\n".repeat(101);
    assert_eq!(count(&pdf(&three, "").unwrap(), "/F2 "), 3); // only each page's font list
    let marked = pdf(&three, " CUI//SP ").unwrap();
    assert_eq!(count(&marked, &format!("{} Tj ET", hex(b"CUI//SP"))), 6);
    // A long marking is kept whole and within the page
    let long = pdf("Hi", &"X".repeat(200)).unwrap();
    assert_eq!((count(&long, &hex(&[b'X'; 200])), count(&long, "/F2 4.50 Tf 36.00 ")), (2, 2));
    assert!(format!("{:#}", pdf("Hi", "机密").unwrap_err()).contains("system marking"));
}
