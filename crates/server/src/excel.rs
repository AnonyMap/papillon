//! Read cached cell text from an XLSX. Never evaluate formulas or fetch external resources.
use crate::{host::PHost, office::{self, Parts, xml}};
use anyhow::{bail, ensure, Context, Result};
use papillon_expr::{QueryResult, Value};
use quick_xml::{events::Event, Reader, XmlVersion::Implicit1_0};
use std::collections::BTreeMap;

pub fn read(h: &PHost, args: &[Value], paged: bool) -> Result<Value> {
    let (ext, bytes) = office::input(h, args.first().context("Choose an Excel document")?)?;
    ensure!(ext == "xlsx", "Choose an .xlsx workbook");
    sheet(&office::unpack(&bytes)?, args, paged)
}

fn integer(v: Option<&Value>, default: i64) -> Result<i64> {
    match v {
        None | Some(Value::Null) => Ok(default),
        Some(v) => {
            let n = v.int().context("Expected a whole number")?;
            ensure!(v.num() == Some(n as f64), "Expected a whole number");
            Ok(n)
        }
    }
}

fn worksheet<'a>(files: &'a Parts, sheet: &Value) -> Result<&'a [u8]> {
    let book = xml(files.get("xl/workbook.xml").context("Missing workbook")?)?;
    let rels = xml(files.get("xl/_rels/workbook.xml.rels").context("Missing workbook relationships")?)?;
    let mut sheets = book.descendants().filter(|n| n.has_tag_name("sheet"));
    let item = match sheet {
        Value::Text(name) => sheets.find(|n| n.attribute("name").is_some_and(|s| s.eq_ignore_ascii_case(name))),
        v => sheets.nth(usize::try_from(integer(Some(v), 0)?)?),
    }.context("No such worksheet")?;
    let id = item.attributes().find(|a| a.name()=="id").context("Missing sheet identifier")?.value();
    let rel = rels.descendants().find(|n| n.has_tag_name("Relationship") && n.attribute("Id")==Some(id)).context("Missing worksheet relationship")?;
    ensure!(rel.attribute("TargetMode") != Some("External"), "External worksheets aren't supported");
    let path = rel.attribute("Target").context("Missing sheet path")?;
    let path = path.strip_prefix('/').map_or_else(||format!("xl/{path}"),str::to_string);
    Ok(files.get(&path).context("Missing worksheet")?)
}

// An XLSX row can omit empty cells. Respect references such as AA7.
fn column(reference: &str, row: usize) -> Result<usize> {
    let end = reference.find(|c: char| !c.is_ascii_alphabetic()).context("Missing cell row")?;
    ensure!((1..=3).contains(&end) && reference[end..].parse::<usize>()? == row, "Invalid Excel cell reference");
    let n = reference[..end].bytes().fold(0usize, |n,c| 26*n + (c.to_ascii_uppercase()-b'A'+1) as usize);
    ensure!(n <= 16384, "Excel column out of bounds");
    Ok(n-1)
}

fn text(n: roxmltree::Node) -> Value {
    Value::text(n.descendants().filter(|t| t.has_tag_name("t") && !t.parent().is_some_and(|p| p.has_tag_name("rPh")))
        .filter_map(|t| t.text()).collect::<String>())
}

fn cell(kind: &str, v: &str, strings: &[Value]) -> Result<Value> {
    Ok(match (kind, v) {
        ("inlineStr",_) => Value::text(v),
        (_,"") => Value::Null,
        ("s",i) => strings.get(i.parse::<usize>()?).context("Invalid shared string")?.clone(),
        ("b","1") => Value::text("TRUE"),
        ("b","0") => Value::text("FALSE"),
        (_,s) => Value::text(s),
    })
}

type Page = BTreeMap<usize, Vec<(usize,Value)>>;

fn check_page(count: usize, width: usize) -> Result<()> {
    ensure!(count <= 10000 && count * width <= 250000, "Choose a smaller page (10,000 rows or 250,000 cells maximum)");
    Ok(())
}

// The whole worksheet can have millions of XML nodes. Keep only the open
// elements, the current row and the requested page. Scan through the end
// for the full width, row count and XML errors even on a short first page.
fn rows(bytes: &[u8], strings: &[Value], columns: usize, stop: bool, start: usize, batch: i64)
    -> Result<(usize, usize, Page)> {
    #[derive(Clone, Copy, PartialEq)]
    enum Tag { Sheet, Data, Row, Cell, Inline, Run, Text, Other }
    use Tag::*;
    let mut reader = Reader::from_str(std::str::from_utf8(bytes)?);
    reader.config_mut().expand_empty_elements = true;
    let mut stack = vec![];
    let (mut found, mut done) = (false, false);
    let (mut total, mut width, mut size) = (0, columns, 0usize);
    let (mut row, mut next) = (0, 0);
    let (mut kind, mut value) = (String::new(), String::new());
    let mut cells = vec![];
    let mut page = BTreeMap::new();
    loop {
        match reader.read_event()? {
            Event::Start(e) => {
                ensure!(stack.len() < 128, "Worksheet nested too deeply");
                let mut reference = None;
                let mut ty = None;
                for attr in e.attributes() {
                    let attr = attr?;
                    let v = attr.decoded_and_normalized_value(Implicit1_0, reader.decoder())?;
                    match attr.key.as_ref() {
                        b"r" => reference = Some(v),
                        b"t" => ty = Some(v),
                        _ => {}
                    }
                }
                let tag = match (stack.last().copied(), e.local_name().as_ref()) {
                    (None,b"worksheet") if !found => Sheet,
                    (None,_) => bail!("Invalid worksheet"),
                    (Some(Sheet),b"sheetData") => {
                        ensure!(!found, "Duplicate sheet data");
                        found = true;
                        Data
                    }
                    (Some(Data),b"row") if !done => {
                        row = reference.as_deref().map(str::parse::<usize>).transpose()?.unwrap_or(total+1);
                        ensure!(row > total && row <= 1_048_576, "Invalid worksheet row");
                        next = 0;
                        if stop && row != total+1 { done = true; Other } else { Row }
                    }
                    (Some(Row),b"c") => {
                        let col = reference.as_deref().map(|r| column(r,row)).transpose()?.unwrap_or(next);
                        ensure!(col >= next && col < 16384, "Invalid worksheet column");
                        next = col+1;
                        if columns == 0 { width = width.max(next); }
                        kind = ty.unwrap_or_default().into_owned();
                        value.clear();
                        Cell
                    }
                    (Some(Cell),b"v") if kind != "inlineStr" => Text,
                    (Some(Cell),b"is") if kind == "inlineStr" => Inline,
                    (Some(Inline),b"r") => Run,
                    (Some(Inline | Run),b"t") => Text,
                    _ => Other,
                };
                stack.push(tag);
            }
            Event::Text(t) if stack.last() == Some(&Text) => value.push_str(&t.xml_content(Implicit1_0)?),
            Event::CData(t) if stack.last() == Some(&Text) => value.push_str(&t.xml_content(Implicit1_0)?),
            Event::GeneralRef(r) => {
                let c = r.resolve_char_ref()?;
                let entity = r.decode()?;
                let s = quick_xml::escape::resolve_xml_entity(&entity);
                ensure!(c.is_some() || s.is_some(), "Unknown worksheet entity");
                if stack.last() == Some(&Text) {
                    if let Some(c) = c { value.push(c) } else if let Some(s) = s { value.push_str(s) }
                }
            }
            Event::End(_) => match stack.pop().context("Unexpected closing element")? {
                Cell if next <= width => cells.push((next-1,cell(&kind,&value,strings)?)),
                Row => {
                    if stop && cells.iter().all(|(_,v)| v.is_empty()) { done = true; continue }
                    total = row;
                    if row >= start && (batch < 0 || ((row-start) as i64) < batch) {
                        check_page(row-start+1,width)?;
                        for (_,v) in &cells {
                            if let Value::Text(s) = v {
                                size += s.len();
                                ensure!(size <= 16 << 20, "Too much worksheet text. Choose a smaller page");
                            }
                        }
                        page.insert(row,std::mem::take(&mut cells));
                    } else { cells.clear(); }
                }
                _ => {}
            },
            Event::DocType(_) => bail!("Worksheet DTDs aren't supported"),
            Event::Eof => break,
            _ => {}
        }
    }
    ensure!(found && stack.is_empty(), "Missing or incomplete sheet data");
    Ok((total,width,page))
}

fn sheet(files: &Parts, args: &[Value], paged: bool) -> Result<Value> {
    let third = args.get(2).unwrap_or(&Value::Null);
    let (offset, batch) = if paged {
        ensure!(third.fields().is_some() && third.field("sort").is_none_or(Value::is_empty), "Choose pagingInfo without sorting");
        let start = integer(third.field("startIndex"),1)?;
        ensure!(start >= 1, "startIndex begins at 1");
        (start-1, integer(third.field("batchSize"),-1)?)
    } else { (integer(Some(third),0)?, -1) };
    let columns = integer(args.get(3),0)?;
    ensure!((0..=1_048_576).contains(&offset) && (batch == -1 || batch > 0) && (0..=16384).contains(&columns), "Invalid worksheet range");
    ensure!(args.get(4).is_none_or(Value::is_empty), "Password-protected workbooks aren't supported");
    let stop = args.get(5).is_some_and(Value::truthy);
    let data = worksheet(files,args.get(1).unwrap_or(&Value::Null))?;
    let mut strings = vec![];
    if let Some(part) = files.get("xl/sharedStrings.xml") {
        strings.extend(xml(part)?.root_element().children().filter(|n| n.has_tag_name("si")).map(text));
    }
    let start = offset as usize + 1;
    let (total,width,mut rows) = rows(data,&strings,columns as usize,stop,start,batch)?;
    let count = total.saturating_sub(start-1).min(if batch < 0 {usize::MAX} else {usize::try_from(batch)?});
    check_page(count,width)?;
    let mut out = vec![];
    for r in start..start+count {
        let mut values = vec![Value::Null; width];
        for (i,v) in rows.remove(&r).unwrap_or_default() {
            values[i] = v;
        }
        out.push(Value::map([("values".into(),Value::list(values))].into_iter().collect()));
    }
    if paged {
        Ok(papillon_expr::eval::subset(QueryResult{rows:out,total:total as i64,start:start as i64,batch,ids:vec![],sort:Value::Null}))
    } else {
        Ok(Value::map([("success".into(),Value::Bool(true)), ("result".into(),Value::list(out))].into_iter().collect()))
    }
}

#[test]
fn cell_addresses() {
    assert_eq!(column("AA12",12).unwrap(),26);
    for s in ["A13","XFE12","12","A","A0","AAAAA12"] { assert!(column(s,12).is_err()) }
}

#[test]
fn worksheet_boundaries() {
    let scan = |s:&str| rows(s.as_bytes(),&[],0,false,1,1);
    let open = "<x:worksheet xmlns:x='urn:x'><x:sheetData><x:row><x:c><x:v>1</x:v></x:c></x:row>";
    let end = "</x:sheetData></x:worksheet>";
    assert!(scan(&format!("{open}{end}")).is_ok());
    assert!(scan(open).is_err());
    assert!(scan(&format!("{open}<x:row r='1'/>{end}")).is_err());
    assert!(scan(&format!("{open}<x:row><x:c></x:row>{end}")).is_err());
    assert!(scan(&format!("<!DOCTYPE worksheet>{open}{end}")).is_err());
}
