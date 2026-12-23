//! Read cached cell text from an XLSX. Never evaluate formulas or fetch external resources.
mod display;
pub(crate) mod delimited;
mod combine;
pub use combine::{merge, fill};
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
    if matches!(ext.as_str(), "csv" | "tsv") {
        let text = delimited::decode(&bytes,"")?;
        ensure!(integer(args.get(1),0)? == 0, "A CSV or TSV file has only sheet 0");
        return page(args,paged,None,|columns,stop,start,batch| delimited::rows(&text,ext == "tsv",columns,stop,start,batch))
    }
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

/// How much of a sheet the document viewer shows.
const SHOWN: (usize, usize) = (200, 50);

/// The first cells of one sheet of a workbook, CSV or TSV file, as text for the document viewer. Hidden sheets aren't
/// listed, as when the file is opened. A file that can't be shown gives a note that says why.
pub fn preview(ext: &str, bytes: &[u8], tab: usize) -> serde_json::Value {
    let shown = if ext == "xlsx" || ext == "xls" { sheet_preview(ext, bytes, tab) } else { text_preview(ext, bytes) };
    shown.unwrap_or_else(|e| serde_json::json!({ "note": format!("{e}. Download the file to open it.") }))
}

fn table_preview(sheets: Vec<String>, tab: usize, mut rows: Vec<Vec<String>>, total: Option<usize>) -> serde_json::Value {
    let wide = rows.iter().any(|r| r.iter().skip(SHOWN.1).any(|c| !c.is_empty()));
    let width = rows.iter().filter_map(|r| r.iter().rposition(|c| !c.is_empty())).max().map_or(0, |i| (i + 1).min(SHOWN.1));
    let more = rows.len() > SHOWN.0;
    if width == 0 && !more { rows.clear() }
    rows.truncate(SHOWN.0);
    for r in &mut rows { r.resize(width, String::new()) }
    serde_json::json!({ "sheets": sheets, "tab": tab, "rows": rows, "total": total, "more": more, "wide": wide })
}

fn text_preview(ext: &str, bytes: &[u8]) -> Result<serde_json::Value> {
    let text = delimited::decode(bytes,"")?;
    let (_,mut reader) = delimited::reader(&text,ext == "tsv")?;
    let rows = reader.records().take(SHOWN.0 + 1)
        .map(|r| Ok(r?.iter().take(SHOWN.1 + 1).map(short).collect())).collect::<Result<_>>()?;
    Ok(table_preview(vec![], 0, rows, None))
}

/// A preview cell. A very long one is cut, because the whole answer goes to the page at once.
fn short(s: &str) -> String {
    match s.char_indices().nth(500) { Some((i, _)) => format!("{}…", &s[..i]), None => s.into() }
}

fn sheet_preview(ext: &str, bytes: &[u8], tab: usize) -> Result<serde_json::Value> {
    let files = open_workbook(ext, bytes)?;
    let book = xml(files.get("xl/workbook.xml").context("Missing workbook")?)?;
    let open: Vec<(usize, String)> = book.descendants().filter(|n| n.has_tag_name("sheet")).enumerate()
        .filter(|(_, n)| !matches!(n.attribute("state"), Some("hidden" | "veryHidden")))
        
        // Excel allows 31 characters. Nobody looks through hundreds of sheets here
        .take(100).map(|(i, n)| (i, n.attribute("name").unwrap_or("Sheet").chars().take(100).collect())).collect();
    let (index, _) = *open.get(tab).context("No such worksheet")?;
    let strings = files.get("xl/sharedStrings.xml").map(|part| shared_strings(part)).transpose()?.unwrap_or_default();
    let styles = Styles::read(&files).unwrap_or_default();
    let (total, width, mut page) = rows(worksheet(&files, &Value::Int(index as i64))?, &strings, &styles, SHOWN.1 + 1, false, 1, SHOWN.0 as i64 + 1)?;
    let cells = (1..=total.min(SHOWN.0 + 1)).map(|r| {
        let mut out = vec![String::new(); width];
        for (i, v, _) in page.remove(&r).unwrap_or_default() { out[i] = short(&v.to_text()) }
        out
    }).collect();
    let mut result = table_preview(open.into_iter().map(|(_, n)| n).collect(), tab, cells, Some(total));
    let warnings: Vec<_> = [combine::OMITTED,combine::DEFAULT_THEME].into_iter().filter(|&warning|
        book.root_element().children().any(|n| n.is_comment() && n.text() == Some(warning))).collect();
    if !warnings.is_empty() { result["warning"] = serde_json::json!(warnings.join(" ")); }
    Ok(result)
}

#[test]
fn previews_show_the_first_cells() {
    let row = |cells: &str| format!("{}<row>{cells}</row></sheetData></worksheet>", sheet_start());
    let text = |s: &str| { let mut out = String::from(r#"<c t="inlineStr"><is><t>"#); cell_text(&mut out, s); out + "</t></is></c>" };
    let bytes = workbook(vec![("Plan".into(), row(&text("Desk & chair"))), ("Costs".into(), row(&text("<b>"))) ]).unwrap();
    let p = preview("xlsx", &bytes, 1);
    assert_eq!((p["sheets"].clone(), p["rows"].clone(), p["more"].clone()), (serde_json::json!(["Plan", "Costs"]), serde_json::json!([["<b>"]]), false.into()));
    assert!(preview("xlsx", &bytes, 2)["note"].as_str().unwrap().starts_with("No such worksheet"));
    assert!(preview("xlsx", b"no", 0)["note"].is_string());
    assert!(preview("xls", &office::compound("Workbook"), 0)["note"].as_str().unwrap().contains("save it as .xlsx"));
    assert_eq!(preview("csv", "name;cost\nLamp;2,5\n".as_bytes(), 0)["rows"], serde_json::json!([["name", "cost"], ["Lamp", "2,5"]]));
    assert_eq!(preview("csv", "a,b\nonly\n".as_bytes(), 0)["rows"], serde_json::json!([["a", "b"], ["only", ""]]));
    let long = preview("csv", format!("{}\n", vec!["x"; 60].join(",")).repeat(300).as_bytes(), 0);
    assert_eq!((long["rows"].as_array().unwrap().len(), long["rows"][0].as_array().unwrap().len()), SHOWN);
    assert_eq!((long["more"].clone(), long["wide"].clone()), (true.into(), true.into()));
    assert!(preview("csv", b"a;b,c", 0)["note"].as_str().unwrap().contains("separator"));
    let separator = |s: &str| delimited::reader(s,false).unwrap().0;
    assert_eq!([separator("a,b"), separator("a;b"), separator("a\tb"), separator("a\nb;c"), separator("")], *b",;\t,,");
    assert_eq!(preview("csv", b"", 0)["rows"], serde_json::json!([]));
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

// Keep the cell type until import so a numeric-looking string isn't a date serial.
type Page = BTreeMap<usize, Vec<(usize,Value,Option<usize>)>>;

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
                            cells.push((next-1,Value::text(s),matches!(kind.as_str(), "" | "n").then_some(style)));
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
    read_sheet(files, args, paged, raw, None)
}

fn read_sheet(files: &Parts, args: &[Value], paged: bool, raw: bool, numeric: Option<&mut Vec<Vec<Option<usize>>>>) -> Result<Value> {
    page(args,paged,numeric,|columns,stop,start,batch| {
        let data = worksheet(files,args.get(1).unwrap_or(&Value::Null))?;
        let strings = files.get("xl/sharedStrings.xml").map(|part| shared_strings(part)).transpose()?.unwrap_or_default();
        // Unreadable styles leave the cached text, as an unknown format does
        let styles = if raw { Styles::default() } else { Styles::read(files).unwrap_or_default() };
        rows(data,&strings,&styles,columns,stop,start,batch)
    })
}

fn page(args: &[Value], paged: bool, mut numeric: Option<&mut Vec<Vec<Option<usize>>>>,
    read: impl FnOnce(usize,bool,usize,i64) -> Result<(usize,usize,Page)>) -> Result<Value> {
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
    let start = offset as usize + 1;
    let (total,width,mut rows) = read(columns as usize,stop,start,batch)?;
    let count = total.saturating_sub(start-1).min(if batch < 0 {usize::MAX} else {usize::try_from(batch)?});
    check_page(count,width)?;
    let mut out = vec![];
    for r in start..start+count {
        let mut values = vec![Value::Null; width];
        if let Some(flags) = &mut numeric { flags.push(vec![None; width]); }
        for (i,v,number) in rows.remove(&r).unwrap_or_default() {
            if let Some(flags) = &mut numeric { flags[r-start][i] = number; }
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

fn matrix(files: &Parts, tab: Value, start: Value, numeric: Option<&mut Vec<Vec<Option<usize>>>>) -> Result<Vec<Vec<Value>>> {
    // Retain the numeric style index until we know the destination type.
    let data = read_sheet(files, &[Value::Null, tab, start], false, true, numeric)?;
    Ok(data.field("result").unwrap().items().iter().map(|v| v.field("values").unwrap().items()).collect())
}

// Import only. Expression casts intentionally accept much looser input.
fn number_syntax(s: &str) -> bool {
    static NUMBER: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let pattern = NUMBER.get_or_init(|| regex::Regex::new(
        r"^[+-]?(?:(?:[0-9]+|[0-9]{1,3}(?:,[0-9]{3})+)(?:\.[0-9]*)?|\.[0-9]+)(?:[eE][+-]?[0-9]+)?$"
    ).unwrap());
    let negative = s.strip_prefix('(').and_then(|n| n.strip_suffix(')'));
    let s = negative.unwrap_or(s);
    pattern.is_match(s) && !(negative.is_some() && s.starts_with(['+', '-']))
}

fn import_number(s: &str) -> Result<f64> {
    ensure!(number_syntax(s), "Expected a number");
    let negative = s.strip_prefix('(').and_then(|n| n.strip_suffix(')'));
    let s = negative.unwrap_or(s);
    let n: f64 = s.replace(',', "").parse()?;
    // Excel keeps 15 significant digits. Remove binary noise before checking integrality.
    let n: f64 = format!("{n:.14e}").parse()?;
    ensure!(n.is_finite() && (n != 0. || !s.split(['e','E']).next().unwrap().bytes().any(|b| matches!(b, b'1'..=b'9'))), "Number out of range");
    Ok(if negative.is_some() { -n } else { n })
}

fn import_cell(v: Value, ty: &str, mac: Option<bool>) -> Result<Value> {
    use chrono::{Datelike, Days, NaiveDate, TimeDelta};
    let text = v.to_text();
    let s = text.trim();
    let ty = crate::records::short(ty).to_lowercase();
    if s.is_empty() && !matches!(ty.as_str(), "text" | "string") { return Ok(Value::Null) }
    Ok(match ty.as_str() {
        "integer" | "int" | "long" => {
            // Preserve exact integer keys even when they exceed double precision.
            if let Ok(i) = s.parse::<i64>() { return Ok(Value::Int(i)) }
            let n = import_number(s)?;
            ensure!(n.fract() == 0. && (i64::MIN as f64..i64::MAX as f64).contains(&n), "Expected a whole number in range");
            Value::Int(n as i64)
        }
        // Numeric percent cells already contain the fraction. Only text
        // with a percent sign needs scaling.
        "decimal" | "double" | "float" => Value::Dec(match s.strip_suffix('%') {
            Some(n) => import_number(n.trim_end())? / 100.,
            None => import_number(s)?,
        }),
        "boolean" => match s.to_ascii_lowercase().as_str() {
            "true" | "yes" | "1" => Value::Bool(true),
            "false" | "no" | "0" => Value::Bool(false),
            _ => bail!("Expected true/false, yes/no or 1/0"),
        },
        "date" | "datetime" | "timestamp" | "time" => {
            if let Some(mac) = mac.filter(|_| s.parse::<f64>().is_ok()) {
                let n = import_number(s)?;
                ensure!((0.0..3_000_000.).contains(&n), "Invalid Excel date or time");
                let days = n as u64;
                // Excel's fictitious leap day has no database date.
                ensure!(mac || days != 60, "Excel date 1900-02-29 doesn't exist");
                let (base, days) = if mac { ((1904,1,1), days) } else { ((1899,12,31), days - u64::from(days > 60)) };
                let dt = NaiveDate::from_ymd_opt(base.0, base.1, base.2).unwrap()
                    .checked_add_days(Days::new(days)).unwrap().and_hms_opt(0,0,0).unwrap()
                    + TimeDelta::milliseconds((n.fract() * 86_400_000.).round() as i64);
                ensure!(dt.year() <= 9999, "Excel date out of range");
                Value::DateTime(dt).cast(&ty)?
            } else {
                let parsed = v.cast(&ty)?;
                ensure!(!parsed.is_null(), "Expected a valid {ty}");
                parsed
            }
        }
        _ => v,
    })
}

#[test]
fn import_numbers() {
    let read = |s| import_cell(Value::text(s), "Decimal", None);
    assert_eq!(read("12.5 %").unwrap(), Value::Dec(0.125));
    assert_eq!(read("-25%").unwrap(), Value::Dec(-0.25));
    assert!(read("5%%").is_err());
    assert_eq!(read("(500.00)").unwrap(), Value::Dec(-500.));
    assert_eq!(import_cell(Value::text("28.999999999999996"), "Integer", Some(false)).unwrap(), Value::Int(29));
    for s in ["N/A", "12x34", "NaN", "1e500", "1,2"] { assert!(read(s).is_err(), "{s}"); }
}

#[test]
fn import_booleans() {
    assert!(import_cell(Value::text("maybe"), "Boolean", None).is_err());
    assert_eq!(import_cell(Value::text("yes"), "Boolean", None).unwrap(), Value::Bool(true));
}

#[test]
fn import_dates() {
    let read = |s, ty, mac| import_cell(Value::text(s), ty, mac);
    assert_eq!(read("0.5", "Time", Some(false)).unwrap().to_text(), "12:00 PM");
    assert_eq!(read("45292", "Date", Some(false)).unwrap().to_text(), "1/1/2024");
    assert_eq!(read("0.5", "DateTime", Some(true)).unwrap().to_text(), "1/1/1904 12:00 PM GMT");
    assert!(read("60", "Date", Some(false)).is_err());
    assert!(read("45292", "Date", None).is_err());
    assert!(read("never", "Time", None).is_err());
}

pub fn import(
    h: &PHost,
    t: &crate::records::Table,
    doc: &Value,
    csv_encoding: Option<String>,
    tab: Value,
    start: Value,
    columns: &Value,
) -> Result<Value> {
    let (ext, bytes) = office::input(h, doc)?;
    let offset = usize::try_from(integer(Some(&start), 0)?)?;
    let mut numeric = vec![];
    let mut mac = None;
    let mut styles = Styles::default();
    let mut delimiter = None;
    let rows = if let Some(encoding) = csv_encoding {
        ensure!(ext == "csv", "Choose a CSV document");
        let text = delimited::decode(&bytes,&encoding)?;
        let (sep,mut reader) = delimited::reader(&text,false)?;
        delimiter = Some(sep);
        let mut rows = vec![];
        for row in reader.records().skip(offset) {
            let row = row?;
            check_page(rows.len() + 1, row.len())?;
            rows.push(row.iter().map(Value::text).collect());
        }
        rows
    } else {
        let files = open_workbook(&ext, &bytes)?;
        styles = Styles::read(&files).unwrap_or_default();
        mac = Some(xml(files.get("xl/workbook.xml").context("Missing workbook")?)?.root_element().children()
            .find(|n| n.has_tag_name("workbookPr")).is_some_and(|n| matches!(n.attribute("date1904"), Some("1" | "true"))));
        matrix(&files, tab, start, Some(&mut numeric))?
    };
    let mut rows = rows.into_iter().enumerate();
    // A list supplies positional names and consumes no header. A map
    // selects worksheet headers by name, preserving their physical positions.
    let mapping = columns.fields();
    let header = if columns.is_empty() || mapping.is_some() {
        rows.next().context("Missing column headers")?.1
    } else { columns.items() };
    let mut keys: Vec<(usize, &crate::records::Col)> = vec![];
    let mut add = |j: usize, label: String| -> Result<()> {
        let col = t.cols.iter().find(|c| c.calc.is_none() &&
            (c.name.eq_ignore_ascii_case(label.trim()) || c.column.eq_ignore_ascii_case(label.trim())))
            .with_context(|| {
                let names: Vec<_> = t.cols.iter().filter(|c| c.calc.is_none()).take(30).map(|c| c.name.as_str()).collect();
                format!("Row {}, column {}: unknown import column {label}. Use one of these: {}", offset+1, j+1, names.join(", "))
            })?;
        ensure!(!keys.iter().any(|(i,k)| *i == j || k.column == col.column),
            "Row {}, column {}: duplicate import column {}", offset+1, j+1, col.name);
        keys.push((j, col));
        Ok(())
    };
    if let Some(map) = mapping {
        ensure!(!map.is_empty(), "Choose at least one import column");
        for (source, target) in map {
            let mut positions = header.iter().enumerate().filter(|(_,h)| h.to_text().trim().eq_ignore_ascii_case(source.trim()));
            let (j, _) = positions.next().with_context(|| format!("Row {}: missing column {source}", offset+1))?;
            if let Some((other,_)) = positions.next() {
                bail!("Row {}, column {}: duplicate header {source}", offset+1, other+1)
            }
            add(j, target.to_text())?;
        }
        keys.sort_by_key(|(j,_)| *j);
    } else {
        for (j,h) in header.iter().enumerate() { add(j, h.to_text())?; }
    }
    let mut data = vec![];
    let mut numbers = vec![];
    for (i, row) in rows {
        let number = offset + i + 1;
        ensure!(row.len() == header.len(), "Row {number}, column {}: wrong number of columns. Quote values containing the separator or save as XLSX", row.len().min(header.len())+1);
        if keys.iter().all(|(j,_)| row[*j].is_empty()) { continue }
        let mut fields = papillon_expr::value::Fields::new();
        for &(j, col) in &keys {
            let style = numeric.get(i).and_then(|r| r[j]);
            let mut raw = row[j].clone();
            if matches!(crate::records::short(&col.ty).to_lowercase().as_str(), "text" | "string") {
                if let Some(s) = style.and_then(|id| styles.text(id, &raw.to_text())) { raw = Value::text(s); }
            }
            let parsed = match delimiter {
                Some(sep) => delimited::cell(raw,&col.ty,sep),
                None => import_cell(raw, &col.ty, mac.filter(|_| style.is_some())),
            };
            let v = parsed.map_err(|e| anyhow::anyhow!("Row {number}, column {} ({}): {e}", j+1, col.name))?;
            fields.insert(col.name.clone(), v);
        }
        numbers.push(number);
        data.push(Value::map(fields));
    }
    ensure!(!data.is_empty(), "No data rows");
    let sheet = crate::records::Sheet { rows: numbers, columns: keys };
    Ok(Value::Int(h.insert_sheet(t, &Value::list(data), Some(&sheet))?.len() as i64))
}

const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
fn sheet_start() -> String { format!(r#"<worksheet xmlns="{NS}"><sheetData>"#) }

// XML readers normalize literal CR and CRLF to LF, even with xml:space.
pub(crate) fn cell_text(out: &mut String, text: &str) {
    for (i, part) in text.split('\r').enumerate() {
        if i > 0 { out.push_str("&#13;") }
        out.push_str(&quick_xml::escape::escape(part));
    }
}

/// One worksheet of rows. A system marking prints at the top and bottom of every page.
pub fn grid(mut body: String, marking: &str) -> Result<Vec<u8>> {
    // Reuse the rows buffer instead of holding a second worksheet during compression.
    body.insert_str(0, &sheet_start());
    body.push_str("</sheetData>");
    body.push_str(&print_marking(marking));
    body.push_str("</worksheet>");
    workbook(vec![("Records".into(), body)])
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
    package(sheets.into_iter().map(|(t, b)| (t, b, None)).collect(), None, false)
}
/// Sheets with their name, content and, for one that is hidden, how.
fn package(sheets: Vec<(String,String,Option<&'static str>)>, styles: Option<String>, mac: bool) -> Result<Vec<u8>> {
    package_with_names(sheets, styles, mac, "", None)
}

fn package_with_names(sheets: Vec<(String,String,Option<&'static str>)>, styles: Option<String>, mac: bool, names: &str, theme: Option<&str>) -> Result<Vec<u8>> {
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
    let mut book = format!(r#"<workbook xmlns="{ns}" xmlns:r="{rel}">"#);
    if mac { book.push_str(r#"<workbookPr date1904="1"/>"#); }
    // A hidden sheet stays hidden, as long as another one can open
    let first = sheets.iter().position(|s| s.2.is_none());
    if let Some(i) = first.filter(|_| sheets.iter().any(|s| s.2.is_some())) {
        book.push_str(&format!(r#"<bookViews><workbookView firstSheet="{i}" activeTab="{i}"/></bookViews>"#));
    }
    book.push_str("<sheets>");
    if let Some(theme) = theme {
        write("xl/theme/theme1.xml", theme)?;
        links.push_str(&format!(r#"<Relationship Id="theme" Type="{rel}/theme" Target="theme/theme1.xml"/>"#));
        types.push_str(r#"<Override PartName="/xl/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/>"#);
    }
    let recalculate = styles.is_some();
    if let Some(styles) = styles {
        write("xl/styles.xml", &styles)?;
        links.push_str(&format!(r#"<Relationship Id="styles" Type="{rel}/styles" Target="styles.xml"/>"#));
        types.push_str(&format!(r#"<Override PartName="/xl/styles.xml" ContentType="{mime}.styles+xml"/>"#));
    }
    for (i, (title, body, state)) in sheets.into_iter().enumerate() {
        let count = i + 1;
        let title = quick_xml::escape::escape(&title);
        let state = state.filter(|_| first.is_some()).map(|s| format!(r#" state="{s}""#)).unwrap_or_default();
        book.push_str(&format!(r#"<sheet name="{title}" sheetId="{count}"{state} r:id="rId{count}"/>"#));
        let path = format!("worksheets/sheet{count}.xml");
        links.push_str(&format!(r#"<Relationship Id="rId{count}" Type="{rel}/worksheet" Target="{path}"/>"#));
        types.push_str(&format!(r#"<Override PartName="/xl/{path}" ContentType="{mime}.worksheet+xml"/>"#));
        write(&format!("xl/{path}"), &body)?;
    }
    write("[Content_Types].xml", &(types + "</Types>"))?;
    book.push_str("</sheets>");
    book.push_str(names);
    if recalculate { book.push_str(r#"<calcPr calcMode="auto" fullCalcOnLoad="1" forceFullCalc="1"/>"#); }
    write("xl/workbook.xml", &(book + "</workbook>"))?;
    write("xl/_rels/workbook.xml.rels", &(links + "</Relationships>"))?;
    let bytes = zip.finish()?.into_inner();
    ensure!(bytes.len() <= 16 << 20, "Workbook too large");
    Ok(bytes)
}

#[test]
fn hidden_sheets_stay_hidden() {
    let book = |states: &[Option<&'static str>]| {
        let bytes = package(states.iter().enumerate().map(|(i, s)| (format!("S{i}"), "<worksheet/>".into(), *s)).collect(), None, false).unwrap();
        String::from_utf8(open_workbook("xlsx", &bytes).unwrap()["xl/workbook.xml"].clone()).unwrap()
    };
    let one = book(&[Some("veryHidden"), None]);
    assert!(one.contains(r#"sheetId="1" state="veryHidden""#) && one.contains(r#"activeTab="1""#) && one.contains(r#"sheetId="2" r:id"#), "{one}");
    assert!(!book(&[None, None]).contains("bookViews"));
    assert!(!book(&[Some("hidden")]).contains("state="));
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
    let raw = |f: &Parts| matrix(f,Value::Int(0),Value::Null,None).unwrap()[0][0].to_text();
    assert_eq!(raw(&files), "0");
    files.insert("xl/styles.xml".into(), b"<styleSheet>".to_vec());
    assert_eq!(sheet(&files, &[], false, false).unwrap().field("result").unwrap().items()[0].field("values").unwrap().items()[0].to_text(), "0");
    assert_eq!(raw(&files), "0");
    files.insert("xl/worksheets/days.xml".into(), br#"<worksheet><sheetData><row><c t="str"><v>45292</v></c><c><v>45292</v></c></row></sheetData></worksheet>"#.to_vec());
    let mut numeric = vec![];
    matrix(&files, Value::Int(0), Value::Null, Some(&mut numeric)).unwrap();
    assert_eq!(numeric, [vec![None,Some(0)]]);
}
