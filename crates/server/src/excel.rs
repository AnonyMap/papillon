//! Read cached cell text from an XLSX. Never evaluate formulas or fetch external resources.
mod display;
use display::Styles;
use crate::{host::PHost, office::{self, Parts, xml}};
use anyhow::{bail, ensure, Context, Result};
use papillon_expr::{QueryResult, Value};
use quick_xml::{events::Event, Reader, XmlVersion::Implicit1_0};
use std::collections::BTreeMap;

fn open_workbook(ext: &str, bytes: &[u8]) -> Result<Parts> {
    if matches!(ext, "xls" | "xlsx") {
        ensure!(!office::ole_stream(bytes, "EncryptionInfo"), "This workbook is password protected, save it without a password");
        ensure!(!office::ole_stream(bytes, "Workbook") && !office::ole_stream(bytes, "Book"),
            "This is an old .xls workbook, save it as .xlsx");
    }
    ensure!(ext == "xlsx", "Choose an .xlsx workbook");
    office::unpack(bytes)
}

#[test]
fn unsupported_workbooks_explain_how_to_save() {
    let err = open_workbook("xlsx", &office::compound("EncryptionInfo")).unwrap_err();
    assert_eq!(err.to_string(), "This workbook is password protected, save it without a password");
    for ext in ["xls", "xlsx"] {
        for stream in ["Workbook", "Book"] {
            let err = open_workbook(ext, &office::compound(stream)).unwrap_err();
            assert_eq!(err.to_string(), "This is an old .xls workbook, save it as .xlsx");
        }
    }
}

#[test]
fn workbook_checks_still_require_xlsx() {
    let bytes = workbook(vec![("Sheet1".into(), "<worksheet/>".into())]).unwrap();
    assert!(open_workbook("xlsx", &bytes).unwrap().contains_key("xl/workbook.xml"));
    assert!(open_workbook("xls", &bytes).is_err());
    for bytes in [office::compound("Bookcase"), office::compound("EncryptionInfo")[..520].to_vec(), b"bad zip".to_vec()] {
        assert_eq!(open_workbook("xlsx", &bytes).unwrap_err().to_string(), "Invalid Office document");
    }
}

pub fn read(h: &PHost, args: &[Value], paged: bool) -> Result<Value> {
    let (ext, bytes) = office::input(h, args.first().context("Choose an Excel document")?)?;
    sheet(&open_workbook(&ext, &bytes)?, args, paged, args.get(6).is_some_and(Value::truthy))
}

pub fn sheet_names(h: &PHost, doc: &Value, count: bool) -> Result<Value> {
    let (ext, bytes) = office::input(h, doc)?;
    let files = open_workbook(&ext, &bytes)?;
    let book = xml(files.get("xl/workbook.xml").context("Missing workbook")?)?;
    let mut names = vec![];
    for sheet in book.descendants().filter(|n| n.has_tag_name("sheet")) {
        names.push(Value::text(sheet.attribute("name").context("Missing worksheet name")?));
    }
    Ok(if count { Value::Int(names.len() as i64) } else { Value::list(names) })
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

// Cells may refer to strings in any order. Keep one copy of their UTF-8
// text and four bytes per index, both bounded by the unpacked file size.
#[derive(Default)]
struct Strings {
    text: String,
    ends: Vec<u32>,
}

impl Strings {
    fn get(&self, index: usize) -> Result<&str> {
        let end = *self.ends.get(index).context("Invalid shared string")?;
        let start = if index == 0 { 0 } else { self.ends[index-1] };
        Ok(&self.text[start as usize..end as usize])
    }
}

fn entity(r: quick_xml::events::BytesRef<'_>, dest: Option<&mut String>) -> Result<()> {
    if let Some(c) = r.resolve_char_ref()? {
        if let Some(s) = dest { s.push(c) }
    } else {
        let name = r.decode()?;
        let value = quick_xml::escape::resolve_xml_entity(&name).context("Unknown worksheet entity")?;
        if let Some(s) = dest { s.push_str(value) }
    }
    Ok(())
}

fn shared_strings(bytes: &[u8]) -> Result<Strings> {
    #[derive(Clone, Copy, PartialEq)]
    enum Tag { Table, Item, Run, Text, Other }
    use Tag::*;
    let mut reader = Reader::from_str(std::str::from_utf8(bytes)?);
    reader.config_mut().expand_empty_elements = true;
    let mut stack = vec![];
    let mut found = false;
    let mut strings = Strings::default();
    loop {
        match reader.read_event()? {
            Event::Start(e) => {
                ensure!(stack.len() < office::DEEPEST, "Shared strings nested too deeply");
                for attr in e.attributes() { attr?.decoded_and_normalized_value(Implicit1_0, reader.decoder())?; }
                let tag = match (stack.last().copied(), e.local_name().as_ref()) {
                    (None,b"sst") if !found => { found = true; Table }
                    (None,_) => bail!("Invalid shared string table"),
                    (Some(Table),b"si") => Item,
                    (Some(Item),b"r") => Run,
                    (Some(Item | Run),b"t") => Text,
                    _ => Other,
                };
                stack.push(tag);
            }
            Event::Text(t) if stack.last() == Some(&Text) => strings.text.push_str(&t.xml_content(Implicit1_0)?),
            Event::Text(t) if stack.is_empty() => ensure!(t.decode()?.trim().is_empty(), "Invalid shared string table"),
            Event::CData(t) if stack.last() == Some(&Text) => strings.text.push_str(&t.xml_content(Implicit1_0)?),
            Event::CData(_) if stack.is_empty() => bail!("Invalid shared string table"),
            Event::GeneralRef(r) => {
                ensure!(!stack.is_empty(), "Invalid shared string table");
                entity(r, (stack.last() == Some(&Text)).then_some(&mut strings.text))?;
            }
            Event::End(_) => if stack.pop().context("Unexpected closing element")? == Item {
                strings.ends.push(strings.text.len().try_into()?);
            }
            Event::DocType(_) => bail!("Shared string DTDs aren't supported"),
            Event::Eof => break,
            _ => {}
        }
    }
    ensure!(found && stack.is_empty(), "Missing or incomplete shared string table");
    Ok(strings)
}

fn cell<'a>(kind: &str, v: &'a str, strings: &'a Strings) -> Result<Option<&'a str>> {
    Ok(Some(match (kind, v) {
        ("inlineStr",_) => v,
        (_,"") => return Ok(None),
        ("s",i) => strings.get(i.parse()?)?,
        ("b","1") => "TRUE",
        ("b","0") => "FALSE",
        (_,s) => s,
    }))
}

type Page = BTreeMap<usize, Vec<(usize,Value)>>;

fn check_page(count: usize, width: usize) -> Result<()> {
    ensure!(count <= 10000 && count * width <= 250000, "Choose a smaller page (10,000 rows or 250,000 cells maximum)");
    Ok(())
}

// The whole worksheet can have millions of XML nodes. Keep only the open
// elements, the current row and the requested page. Scan through the end
// for the full width, row count and XML errors even on a short first page.
fn rows(bytes: &[u8], strings: &Strings, styles: &Styles, columns: usize, stop: bool, start: usize, batch: i64)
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
    let mut style = 0;
    let (mut kind, mut value) = (String::new(), String::new());
    let mut cells = vec![];
    let (mut keep, mut blank) = (false, true);
    let mut page = BTreeMap::new();
    loop {
        match reader.read_event()? {
            Event::Start(e) => {
                ensure!(stack.len() < 128, "Worksheet nested too deeply");
                let mut reference = None;
                let mut ty = None;
                let mut index = 0;
                for attr in e.attributes() {
                    let attr = attr?;
                    let v = attr.decoded_and_normalized_value(Implicit1_0, reader.decoder())?;
                    match attr.key.as_ref() {
                        b"r" => reference = Some(v),
                        b"t" => ty = Some(v),
                        b"s" => index = v.parse().unwrap_or(usize::MAX),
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
                        blank = true;
                        keep = row >= start && (batch < 0 || ((row-start) as i64) < batch);
                        if stop && row != total+1 { done = true; Other } else { Row }
                    }
                    (Some(Row),b"c") => {
                        let col = reference.as_deref().map(|r| column(r,row)).transpose()?.unwrap_or(next);
                        ensure!(col >= next && col < 16384, "Invalid worksheet column");
                        next = col+1;
                        if columns == 0 { width = width.max(next); }
                        style = index;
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
            Event::GeneralRef(r) => entity(r, (stack.last() == Some(&Text)).then_some(&mut value))?,
            Event::End(_) => match stack.pop().context("Unexpected closing element")? {
                Cell if next <= width => {
                    if let Some(s) = cell(&kind,&value,strings)? {
                        blank &= s.is_empty();
                        if keep {
                            let shown = match kind.as_str() {
                                "" | "n" => styles.show(style, s),
                                _ => None,
                            };
                            let s = shown.as_deref().unwrap_or(s);
                            size += s.len();
                            ensure!(size <= 16 << 20, "Too much worksheet text. Choose a smaller page");
                            cells.push((next-1,Value::text(s)));
                        }
                    }
                }
                Row => {
                    if stop && blank { done = true; continue }
                    total = row;
                    if keep {
                        check_page(row-start+1,width)?;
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

fn sheet(files: &Parts, args: &[Value], paged: bool, raw: bool) -> Result<Value> {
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
    let strings = files.get("xl/sharedStrings.xml").map(|part| shared_strings(part)).transpose()?.unwrap_or_default();
    let start = offset as usize + 1;
    // Unreadable styles leave the cached text, as an unknown format does
    let styles = if raw { Styles::default() } else { Styles::read(files).unwrap_or_default() };
    let (total,width,mut rows) = rows(data,&strings,&styles,columns as usize,stop,start,batch)?;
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
        Ok(papillon_expr::eval::subset(QueryResult{columns:vec![],rows:out,total:total as i64,start:start as i64,batch,ids:vec![],sort:Value::Null}))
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
    let scan = |s:&str| rows(s.as_bytes(),&Strings::default(),&Styles::default(),0,false,1,1);
    let open = "<x:worksheet xmlns:x='urn:x'><x:sheetData><x:row><x:c><x:v>1</x:v></x:c></x:row>";
    let end = "</x:sheetData></x:worksheet>";
    assert!(scan(&format!("{open}{end}")).is_ok());
    assert!(scan(open).is_err());
    assert!(scan(&format!("{open}<x:row r='1'/>{end}")).is_err());
    assert!(scan(&format!("{open}<x:row><x:c></x:row>{end}")).is_err());
    assert!(scan(&format!("<!DOCTYPE worksheet>{open}{end}")).is_err());
}

pub fn named_cell(h: &PHost, args: &[Value]) -> Result<Value> {
    let (ext, bytes) = office::input(h, args.first().context("Choose a workbook")?)?;
    let files = open_workbook(&ext, &bytes)?;
    let book = xml(files.get("xl/workbook.xml").context("Missing workbook")?)?;
    let mut address = args.get(1).context("Choose a cell")?.to_text();
    let mut tab = args.get(2).cloned().unwrap_or_default();
    if matches!(tab, Value::Text(_)) && matches!(args[1], Value::Int(_)) {
        address = tab.to_text();
        tab = args[1].clone();
    }
    if let Some(n) = book
        .descendants()
        .find(|n| n.has_tag_name("definedName") && n.attribute("name").is_some_and(|s| s.eq_ignore_ascii_case(&address)))
    {
        address = n.text().context("Empty named cell")?.into();
    }
    if let Some((name, cell)) = address.rsplit_once('!') {
        tab = Value::text(name.trim_matches('\'').replace("''", "'"));
        address = cell.into();
    }
    let address = address.replace('$', "");
    let row: usize = address.trim_start_matches(|c: char| c.is_ascii_alphabetic()).parse()?;
    ensure!((1..=1048576).contains(&row), "Invalid cell row");
    let col = column(&address, row)?;
    let data = sheet(
        &files,
        &[
            Value::Null,
            tab,
            Value::map([("startIndex".into(), Value::Int(row as i64)), ("batchSize".into(), Value::Int(1))].into()),
        ],
        true,
        args.get(3).is_some_and(Value::truthy),
    )?;
    Ok(data
        .field("data")
        .and_then(|v| v.items().into_iter().next())
        .and_then(|v| v.field("values")?.items().get(col).cloned())
        .unwrap_or(Value::Null))
}

fn matrix(files: &Parts, tab: Value, start: Value) -> Result<Vec<Vec<Value>>> {
    // Imports and merges consume cached values independently of display styles.
    let data = sheet(files, &[Value::Null, tab, start], false, true)?;
    Ok(data.field("result").unwrap().items().iter().map(|v| v.field("values").unwrap().items()).collect())
}

pub fn import(
    h: &PHost,
    t: &crate::records::Table,
    doc: &Value,
    csv: bool,
    tab: Value,
    start: Value,
    columns: &Value,
) -> Result<Value> {
    let (ext, bytes) = office::input(h, doc)?;
    let rows = if csv {
        ensure!(ext == "csv", "Choose a CSV document");
        let mut reader = csv::ReaderBuilder::new().has_headers(false).from_reader(bytes.as_slice());
        let mut rows = vec![];
        for row in reader.records().skip(usize::try_from(integer(Some(&start), 0)?)?) {
            let row = row?;
            check_page(rows.len() + 1, row.len())?;
            rows.push(row.iter().map(Value::text).collect());
        }
        rows
    } else {
        matrix(&open_workbook(&ext, &bytes)?, tab, start)?
    };
    let mut rows = rows.into_iter();
    let headers = if columns.is_empty() { rows.next().context("Missing column headers")? } else { columns.items() };
    let mut keys = vec![];
    for header in headers {
        let label = header.to_text();
        let col = t
            .cols
            .iter()
            .find(|c| {
                c.calc.is_none()
                    && (c.name.eq_ignore_ascii_case(label.trim()) || c.column.eq_ignore_ascii_case(label.trim()))
            })
            .context("Unknown import column")?;
        ensure!(!keys.contains(&col.name), "Duplicate column");
        keys.push(col.name.clone());
    }
    let mut data = vec![];
    for row in rows {
        ensure!(row.len() == keys.len(), "Wrong number of columns");
        if row.iter().all(Value::is_empty) {
            continue;
        }
        data.push(Value::map(keys.iter().cloned().zip(row).collect()));
    }
    ensure!(!data.is_empty(), "No data rows");
    Ok(Value::Int(h.insert_rows(t, &Value::list(data))?.len() as i64))
}

// Rebuild sheets as inline strings. No external links, formulas or macros travel.
pub fn merge(h: &PHost, docs: &Value, name: &str, folder: Option<&str>) -> Result<Value> {
    let docs = docs.items();
    ensure!((2..=16).contains(&docs.len()), "Choose 2 to 16 workbooks");
    let mut sheets = vec![];
    let mut count = 0;
    let mut size = 0;
    let mut used = std::collections::HashSet::new();
    let marking = print_marking(&crate::ui::marking(h)?);
    for doc in docs {
        let (ext, bytes) = office::input(h, &doc)?;
        let files = open_workbook(&ext, &bytes)?;
        let source = xml(files.get("xl/workbook.xml").context("Missing workbook")?)?;
        for (i, node) in source.descendants().filter(|n| n.has_tag_name("sheet")).enumerate() {
            count += 1;
            ensure!(count <= 64, "Too many worksheets");
            let raw = node.attribute("name").context("Missing sheet name")?;
            ensure!(
                !raw.is_empty() && raw.encode_utf16().count() <= 31 && !raw.contains(['[', ']', ':', '*', '?', '/', '\\']),
                "Invalid sheet name"
            );
            let mut title = raw.to_owned();
            let mut suffix = 1;
            while !used.insert(title.to_lowercase()) {
                suffix += 1;
                title = format!("{} ({suffix})", raw.chars().take(12).collect::<String>());
            }
            let mut body = sheet_start();
            for row in matrix(&files, Value::Int(i as i64), Value::Null)? {
                body.push_str("<row>");
                for v in row {
                    if v.is_null() {
                        body.push_str("<c/>");
                    } else {
                        body.push_str(&format!(
                            r#"<c t="inlineStr"><is><t xml:space="preserve">{}</t></is></c>"#,
                            quick_xml::escape::escape(v.to_text())
                        ));
                    }
                    ensure!(size + body.len() <= 30 << 20, "Merged workbook too large");
                }
                body.push_str("</row>");
            }
            body.push_str("</sheetData>");
            body.push_str(&marking);
            body.push_str("</worksheet>");
            size += body.len();
            sheets.push((title, body));
        }
    }
    office::save(h, "xlsx", name, folder, &workbook(sheets)?)
}

const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
fn sheet_start() -> String { format!(r#"<worksheet xmlns="{NS}"><sheetData>"#) }

/// One worksheet of rows. A system marking prints at the top and bottom of every page.
pub fn grid(body: String, marking: &str) -> Result<Vec<u8>> {
    workbook(vec![("Records".into(), sheet_start() + &body + "</sheetData>" + &print_marking(marking) + "</worksheet>")])
}
fn print_marking(marking: &str) -> String {
    let text = marking.trim();
    if text.is_empty() { return String::new() }
    // In header codes & starts a command, so a literal one is doubled. Excel allows 255 characters with the &C code
    let mut doubled = String::new();
    for ch in text.chars().filter(|c| !c.is_control()) {
        let part = if ch == '&' { "&&".to_string() } else { ch.to_string() };
        if doubled.chars().count() + part.chars().count() > 253 { break }
        doubled.push_str(&part);
    }
    let text = quick_xml::escape::escape(doubled).into_owned();
    format!("<headerFooter><oddHeader>&amp;C{text}</oddHeader><oddFooter>&amp;C{text}</oddFooter></headerFooter>")
}
#[test]
fn marking_prints_on_every_page() {
    assert_eq!(print_marking(" "), "");
    assert_eq!(print_marking(&"&".repeat(200)).matches("&amp;").count(), 2 * (1 + 2 * 126));
    assert_eq!(print_marking("CUI & <X>"), "<headerFooter><oddHeader>&amp;CCUI &amp;&amp; &lt;X&gt;</oddHeader><oddFooter>&amp;CCUI &amp;&amp; &lt;X&gt;</oddFooter></headerFooter>");
}

fn workbook(sheets: Vec<(String,String)>) -> Result<Vec<u8>> {
    use std::io::{Cursor, Write};
    ensure!(!sheets.is_empty(), "Missing worksheets");
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let mut write = |path: &str, s: &str| -> Result<()> {
        zip.start_file(path, zip::write::SimpleFileOptions::default())?;
        zip.write_all(s.as_bytes())?;
        Ok(())
    };
    let ns = NS;
    let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let rels = "http://schemas.openxmlformats.org/package/2006/relationships";
    let mime = "application/vnd.openxmlformats-officedocument.spreadsheetml";
    let mut types = format!(
        r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/xl/workbook.xml" ContentType="{mime}.sheet.main+xml"/>"#
    );
    write(
        "_rels/.rels",
        &format!(
            r#"<Relationships xmlns="{rels}"><Relationship Id="rId1" Type="{rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#
        ),
    )?;
    let mut links = format!(r#"<Relationships xmlns="{rels}">"#);
    let mut book = format!(r#"<workbook xmlns="{ns}" xmlns:r="{rel}"><sheets>"#);
    for (i, (title, body)) in sheets.into_iter().enumerate() {
        let count = i + 1;
        let title = quick_xml::escape::escape(&title);
        book.push_str(&format!(r#"<sheet name="{title}" sheetId="{count}" r:id="rId{count}"/>"#));
        let path = format!("worksheets/sheet{count}.xml");
        links.push_str(&format!(r#"<Relationship Id="rId{count}" Type="{rel}/worksheet" Target="{path}"/>"#));
        types.push_str(&format!(r#"<Override PartName="/xl/{path}" ContentType="{mime}.worksheet+xml"/>"#));
        write(&format!("xl/{path}"), &body)?;
    }
    write("[Content_Types].xml", &(types + "</Types>"))?;
    write("xl/workbook.xml", &(book + "</sheets></workbook>"))?;
    write("xl/_rels/workbook.xml.rels", &(links + "</Relationships>"))?;
    let bytes = zip.finish()?.into_inner();
    ensure!(bytes.len() <= 16 << 20, "Workbook too large");
    Ok(bytes)
}

#[test]
fn shared_string_indices() {
    let table = shared_strings(br#"<x:sst xmlns:x="urn:x"><x:si/><x:si><x:r><x:t>A &amp; </x:t></x:r>
        <x:rPh><x:t>skip</x:t></x:rPh><x:r><x:t>&#66;<![CDATA[!]]></x:t></x:r></x:si><x:si><x:t>C</x:t></x:si></x:sst>"#).unwrap();
    assert_eq!(table.get(2).unwrap(), "C");
    assert_eq!(table.get(0).unwrap(), "");
    assert_eq!(table.get(1).unwrap(), "A & B!");
    assert!(table.get(3).is_err());
    for bad in ["<sst><si>", "<sst/><sst/>", "<sst><si><t>&unknown;</t></si></sst>", "<!DOCTYPE sst><sst/>"] {
        assert!(shared_strings(bad.as_bytes()).is_err(), "{bad}");
    }
}

#[test]
fn date_system_and_raw_matrix() {
    let mut files: Parts = [
        ("xl/workbook.xml", r#"<workbook xmlns:r="urn:rel"><workbookPr date1904="1"/><sheets><sheet name="Days" r:id="s"/></sheets></workbook>"#),
        ("xl/_rels/workbook.xml.rels", r#"<Relationships><Relationship Id="s" Target="worksheets/days.xml"/></Relationships>"#),
        ("xl/styles.xml", r#"<styleSheet><cellXfs><xf numFmtId="14"/></cellXfs></styleSheet>"#),
        ("xl/worksheets/days.xml", "<worksheet><sheetData><row><c><v>0</v></c></row></sheetData></worksheet>"),
    ].into_iter().map(|(name, text)| (name.to_string(), text.as_bytes().to_vec())).collect();
    let shown = sheet(&files, &[], false, false).unwrap();
    assert_eq!(shown.field("result").unwrap().items()[0].field("values").unwrap().items()[0].to_text(), "1/1/1904");
    let raw = |f: &Parts| matrix(f,Value::Int(0),Value::Null).unwrap()[0][0].to_text();
    assert_eq!(raw(&files), "0");
    files.insert("xl/styles.xml".into(), b"<styleSheet>".to_vec());
    assert_eq!(sheet(&files, &[], false, false).unwrap().field("result").unwrap().items()[0].field("values").unwrap().items()[0].to_text(), "0");
    assert_eq!(raw(&files), "0");
}
