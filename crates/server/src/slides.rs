//! PowerPoint text in presentation order. Relationships can only select local slide parts.
use crate::office::{self, xml, Parts};
use crate::word::{BLOCKS, RUNS, TEXT};
use anyhow::{ensure, Context, Result};
use roxmltree::Node;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

const SLIDES: usize = 200;

#[derive(Serialize)]
struct Slide { number: usize, title: String, paragraphs: Vec<Paragraph> }

#[derive(Serialize)]
struct Paragraph { text: String, level: u8, bullet: bool }

pub fn preview(bytes: &[u8]) -> Value {
    match read(bytes) {
        Ok((slides, more)) => json!({ "slides": slides, "more": more }),
        Err(_) => json!({"note":"Slide preview unavailable. Download the file to open it."}),
    }
}

pub fn excerpt(bytes: &[u8]) -> Option<String> {
    let (slides, more) = read(bytes).ok()?;
    let mut text = String::new();
    for slide in slides {
        for line in std::iter::once(slide.title).chain(slide.paragraphs.into_iter().map(|p| p.text)) {
            if line.is_empty() { continue }
            if !text.is_empty() { text.push('\n') }
            text.push_str(&line);
            if text.len() > 8192 {
                text.truncate(text.floor_char_boundary(8192));
                text.push('…');
                return Some(text)
            }
        }
    }
    if text.is_empty() { return None }
    if more { text.push('…') }
    Some(text)
}

fn child<'a, 'i>(n: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| c.has_tag_name(name))
}

fn order(files: &Parts) -> Result<(Vec<String>, bool)> {
    let Some(main) = files.get("ppt/presentation.xml") else {
        // Some simple writers only supply numbered slides.
        let mut numbered: Vec<_> = files.keys().filter_map(|path| {
            let n = path.strip_prefix("ppt/slides/slide")?.strip_suffix(".xml")?.parse::<u32>().ok()?;
            Some((n, path))
        }).collect();
        ensure!(!numbered.is_empty(), "Missing presentation");
        numbered.sort_unstable();
        let more = numbered.len() > SLIDES;
        return Ok((numbered.into_iter().take(SLIDES).map(|(_, path)| path.clone()).collect(), more))
    };
    let doc = xml(main)?;
    let list = child(doc.root_element(), "sldIdLst").context("Missing slide list")?;
    let rels = xml(files.get("ppt/_rels/presentation.xml.rels").context("Missing slide references")?)?;
    let mut targets = BTreeMap::new();
    for rel in rels.root_element().children().filter(|n| n.has_tag_name("Relationship")) {
        if !matches!(rel.attribute("TargetMode"), None | Some("Internal")) { continue }
        if rel.attribute("Type").is_some_and(|t| !t.ends_with("/slide")) { continue }
        let Some(target) = rel.attribute("Target") else { continue };
        let target = target.strip_prefix("/ppt/").unwrap_or_else(|| target.trim_start_matches("./"));
        let Some(name) = target.strip_prefix("slides/") else { continue };
        if name.contains('/') || !name.ends_with(".xml") { continue }
        let id = rel.attribute("Id").context("Missing relationship ID")?;
        ensure!(targets.insert(id, name).is_none(), "Duplicate slide relationship");
    }
    let mut paths = vec![];
    let mut seen = BTreeSet::new();
    for slide in list.children().filter(|n| n.has_tag_name("sldId")) {
        if paths.len() == SLIDES { return Ok((paths, true)) }
        // id is a slide number. r:id identifies its relationship.
        let id = slide.attributes().find(|a| a.name() == "id" && a.namespace().is_some())
            .map(|a| a.value()).or_else(|| slide.attribute("id")).context("Missing slide ID")?;
        let name = targets.get(id).context("Invalid slide reference")?;
        ensure!(seen.insert(name), "Duplicate slide");
        paths.push(format!("ppt/slides/{name}"));
    }
    Ok((paths, false))
}

fn placeholder<'a>(shape: Node<'a, '_>) -> Option<&'a str> {
    let props = child(child(shape, "nvSpPr")?, "nvPr")?;
    Some(child(props, "ph")?.attribute("type").unwrap_or("obj"))
}

fn read(bytes: &[u8]) -> Result<(Vec<Slide>, bool)> {
    ensure!(bytes.len() <= 16 << 20, "Document too large");
    let files = office::unpack(bytes)?;
    let (paths, mut more) = order(&files)?;
    let mut slides = vec![];
    let (mut blocks, mut runs, mut left) = (BLOCKS, RUNS, TEXT);
    // Slides are parsed one by one. A deck made to be slow gets a short preview
    let start = std::time::Instant::now();
    for (i, path) in paths.iter().enumerate() {
        if start.elapsed().as_secs() >= 5 { more = true; break }
        let doc = xml(files.get(path).context("Missing slide")?)?;
        let root = doc.root_element();
        ensure!(matches!(root.tag_name().name(), "sld" | "p"), "Invalid slide");
        if root.attribute("show").is_some_and(|v| !matches!(v.trim(), "1" | "true" | "on")) { continue }
        let body = child(root, "cSld").unwrap_or(root);
        let mut slide = Slide { number: i+1, title: String::new(), paragraphs: vec![] };
        let mut cut = false;
        let mut shapes = BTreeMap::new();
        for p in body.descendants().filter(|n| n.has_tag_name("p")) {
            if p.ancestors().any(|a| a.has_tag_name("notes")) { continue }
            if blocks == 0 { cut = true; break }
            blocks -= 1;
            let mut text = String::new();
            for run in p.children() {
                let part = match run.tag_name().name() {
                    "r" | "fld" => child(run, "t").and_then(|n| n.text()).unwrap_or(""),
                    "t" => run.text().unwrap_or(""),
                    "br" => "\n",
                    "tab" => "\t",
                    _ => continue,
                };
                if runs == 0 || left < part.len() { cut = true; break }
                runs -= 1;
                left -= part.len();
                text.push_str(part);
            }
            if !text.is_empty() {
                let kind = p.ancestors().find(|a| a.has_tag_name("sp")).and_then(|shape|
                    *shapes.entry(shape.id().get()).or_insert_with(|| placeholder(shape)));
                if matches!(kind, Some("title" | "ctrTitle")) && slide.title.is_empty() {
                    slide.title = text;
                } else {
                    let props = child(p, "pPr").unwrap_or(p);
                    let level = props.attribute("lvl").and_then(|v| v.parse::<u8>().ok()).unwrap_or(0).min(8);
                    let bullet = child(props, "buNone").is_none() && (matches!(kind, Some("body" | "obj"))
                        || props.has_attribute("lvl") || props.children().any(|n| matches!(n.tag_name().name(), "buChar" | "buAutoNum" | "buBlip")));
                    slide.paragraphs.push(Paragraph { text, level, bullet });
                }
            }
            if cut { break }
        }
        slides.push(slide);
        if cut { more = true; break }
    }
    Ok((slides, more))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    fn deck(parts: &[(&str, &str)]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for &(name, data) in parts {
            zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(data.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn presentation_order_and_placeholders() {
        let bytes = deck(&[
            ("ppt/presentation.xml", r#"<p:presentation xmlns:p="urn:p" xmlns:r="urn:r"><p:sldIdLst>
                <p:sldId id="256" r:id="last"/><p:sldId id="257" r:id="hidden"/><p:sldId id="258" r:id="first"/>
                </p:sldIdLst></p:presentation>"#),
            ("ppt/_rels/presentation.xml.rels", r#"<Relationships>
                <Relationship Id="first" Target="slides/slide1.xml"/>
                <Relationship Id="hidden" Target="slides/slide2.xml"/>
                <Relationship Id="last" Target="/ppt/slides/slide9.xml" Type="urn:p/slide"/>
                <Relationship Id="notes" Target="notesSlides/notesSlide1.xml"/>
                </Relationships>"#),
            ("ppt/slides/slide9.xml", r#"<p:sld xmlns:p="urn:p" xmlns:a="urn:a"><p:cSld><p:spTree>
                <p:sp><p:nvSpPr><p:nvPr><p:ph type="ctrTitle"/></p:nvPr></p:nvSpPr>
                <p:txBody><a:p><a:r><a:t>A &amp; </a:t></a:r><a:r><a:t>B</a:t></a:r></a:p></p:txBody></p:sp>
                <p:sp><p:nvSpPr><p:nvPr><p:ph type="body"/></p:nvPr></p:nvSpPr><p:txBody>
                <a:p><a:r><a:t>Top</a:t></a:r></a:p>
                <a:p><a:pPr lvl="2"/><a:fld><a:t>Sub</a:t></a:fld><a:br/><a:r><a:t>line</a:t></a:r></a:p>
                <a:p><a:pPr><a:buNone/></a:pPr><a:r><a:t>&lt;img&gt;</a:t></a:r></a:p>
                </p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#),
            ("ppt/slides/slide2.xml", r#"<sld show="0"><p><t>hidden</t></p></sld>"#),
            ("ppt/slides/slide1.xml", "<sld><p><r><t>End</t></r></p></sld>"),
            ("ppt/slides/slide3.xml", "<sld><p><t>unused</t></p></sld>"),
            ("ppt/notesSlides/notesSlide1.xml", "<notes><p><t>secret</t></p></notes>"),
        ]);
        let page = preview(&bytes);
        assert_eq!(page["slides"][0], json!({"number":1,"title":"A & B","paragraphs":[
            {"text":"Top","bullet":true,"level":0},{"text":"Sub\nline","bullet":true,"level":2},
            {"text":"<img>","bullet":false,"level":0}]}));
        assert_eq!(page["slides"][1]["number"], 3);
        assert_eq!(excerpt(&bytes).unwrap(), "A & B\nTop\nSub\nline\n<img>\nEnd");
        assert_eq!(page["more"], false);
    }

    #[test]
    fn numbered_slides_and_cutoff() {
        let paths: Vec<_> = (1..=201).map(|i| format!("ppt/slides/slide{i}.xml")).collect();
        let mut parts: Vec<_> = paths.iter().map(|s| (s.as_str(), "<sld/>")).collect();
        parts[1].1 = "<sld><p><t>Second</t></p></sld>";
        parts[2].1 = r#"<sld show="false"><p><t>invisible</t></p></sld>"#;
        parts[200].1 = "unreadable";
        for count in [200,201] {
            let page = preview(&deck(&parts[..count]));
            assert_eq!(page["slides"].as_array().unwrap().len(), 199);
            assert_eq!(page["slides"][1]["paragraphs"][0]["text"], "Second");
            assert_eq!(page["slides"][198]["number"], 200);
            assert_eq!(page["more"], count > 200);
        }
    }

    #[test]
    fn limits_apply_across_slides() {
        for first in [
            format!("<sld>{}</sld>", "<p/>".repeat(BLOCKS)),
            format!("<p>{}</p>", "<r><t>x</t></r>".repeat(RUNS)),
            format!("<p><t>{}</t></p>", "é".repeat(TEXT/2)),
        ] {
            let mut parts = [("ppt/slides/slide1.xml", first.as_str()), ("ppt/slides/slide2.xml", "<p><t>extra</t></p>")];
            assert_eq!(preview(&deck(&parts[..1]))["more"], false);
            let page = preview(&deck(&parts));
            assert_eq!(page["more"], true);
            assert!(!page.to_string().contains("extra"));
            parts[0].1 = "<sld/>";
            assert_eq!(preview(&deck(&parts))["more"], false);
        }
    }

    #[test]
    fn invalid_or_external_parts_fall_back_to_download() {
        for target in ["../notesSlides/notesSlide1.xml","slides/missing.xml","slides/../notesSlides/notesSlide1.xml"] {
            let rel = format!(r#"<Relationships><Relationship Id="a" Target="{target}"/></Relationships>"#);
            let bytes = deck(&[("ppt/presentation.xml",r#"<presentation><sldIdLst><sldId id="a"/></sldIdLst></presentation>"#),
                ("ppt/_rels/presentation.xml.rels",&rel),("ppt/notesSlides/notesSlide1.xml","<p><t>secret</t></p>")]);
            assert!(preview(&bytes)["note"].is_string());
        }
        let external = deck(&[("ppt/presentation.xml",r#"<presentation><sldIdLst><sldId id="a"/></sldIdLst></presentation>"#),
            ("ppt/_rels/presentation.xml.rels",r#"<Relationships><Relationship Id="a" Target="slides/slide1.xml" TargetMode="External"/></Relationships>"#),
            ("ppt/slides/slide1.xml","<p><t>Unused</t></p>")]);
        assert!(preview(&external)["note"].is_string());
        assert!(preview(b"bad")["note"].is_string());
        assert!(preview(&deck(&[("ppt/slides/slide1.xml","<sld>")]))["note"].is_string());
    }
}
