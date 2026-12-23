//! Copy worksheet cells into a fresh package. Each source has its own style
//! indices, string table and sheet names. Never copy package relationships.
use super::*;
use crate::host::arg;
use papillon_expr::value::Fields;
use quick_xml::escape::escape;
use roxmltree::Node;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

#[derive(Default)]
struct Book {
    sheets: Vec<(String,String,Option<&'static str>)>,
    names: HashSet<String>,
    styles: Formats,
    mac: Option<bool>,
    size: usize,
    start: Option<std::time::Instant>,
}

struct Fill<'a> {
    sheet: usize,
    row: usize,
    column: usize,
    result: &'a QueryResult,
    header: bool,
}

pub fn fill(h: &PHost, args: &Fields, result: &QueryResult, header: bool) -> Result<Vec<u8>> {
    let template = arg(args,"template");
    ensure!(!template.is_empty(), "Choose an Excel template");
    let offset = |name| -> Result<usize> { Ok(usize::try_from(integer(Some(arg(args,name)),0)?)?) };
    let fill = Fill { sheet: offset("sheetNumber")?, row: offset("startRow")?, column: offset("startColumn")?, result, header };
    check_page(result.rows.len()+usize::from(header),result.columns.len())?;
    ensure!(!result.columns.is_empty() && fill.column < 16384 && fill.column + result.columns.len() <= 16384
        && fill.row < 1048576 && fill.row + result.rows.len() + usize::from(header) <= 1048576, "Export doesn't fit in the worksheet");
    let (ext,bytes) = office::input(h,template)?;
    let mut book = Book::default();
    book.add(&open_workbook(&ext,&bytes)?, None, Some(&fill), &print_marking(&crate::ui::marking(h)?))?;
    book.finish()
}

pub fn merge(h: &PHost, docs: &Value, template: &Value, data: &Value, name: &str, folder: Option<&str>) -> Result<Value> {
    let docs = docs.items();
    let mut book = Book::default();
    let marking = print_marking(&crate::ui::marking(h)?);
    let first = (!template.is_empty()).then_some(template);
    ensure!(docs.len() + usize::from(first.is_some()) <= 16 && (first.is_some() || docs.len() >= 2), "Choose 2 to 16 workbooks or a template");
    for (i, doc) in first.into_iter().chain(&docs).enumerate() {
        let (ext,bytes) = office::input(h,doc)?;
        book.add(&open_workbook(&ext,&bytes)?, (i == 0 && first.is_some() && !data.is_null()).then_some(data), None, &marking)?;
    }
    office::save(h, "xlsx", name, folder, &book.finish()?)
}

impl Book {
    fn finish(self) -> Result<Vec<u8>> {
        package(self.sheets, Some(self.styles.xml()), self.mac.unwrap_or(false))
    }
    fn add(&mut self, files: &Parts, data: Option<&Value>, fill: Option<&Fill>, marking: &str) -> Result<()> {
        let source = xml(files.get("xl/workbook.xml").context("Missing workbook")?)?;
        let mac = source.root_element().children().find(|n| n.has_tag_name("workbookPr"))
            .is_some_and(|n| matches!(n.attribute("date1904"), Some("1" | "true")));
        ensure!(*self.mac.get_or_insert(mac) == mac, "Choose workbooks with the same date system");
        let mut names = HashMap::new();
        let mut titles = vec![];
        for sheet in source.descendants().filter(|n| n.has_tag_name("sheet")) {
            ensure!(self.sheets.len()+titles.len() < 64, "Too many worksheets");
            let raw = sheet.attribute("name").context("Missing sheet name")?;
            ensure!(!raw.is_empty() && raw.encode_utf16().count() <= 31 && !raw.contains(['[',']',':','*','?','/','\\']), "Invalid sheet name");
            let mut title = raw.to_owned();
            let mut suffix = 1;
            while !self.names.insert(title.to_lowercase()) {
                suffix += 1;
                title = format!("{} ({suffix})", raw.chars().take(12).collect::<String>());
            }
            ensure!(names.insert(raw.to_lowercase(), title.clone()).is_none(), "Duplicate sheet in source");
            let state = match sheet.attribute("state") { Some("hidden") => Some("hidden"), Some("veryHidden") => Some("veryHidden"), _ => None };
            titles.push((title,state));
        }
        ensure!(fill.is_none_or(|f| f.sheet < titles.len()), "No such template sheet");
        self.size += files.get("xl/styles.xml").map_or(0,Vec::len);
        ensure!(self.size <= 30 << 20, "Merged workbook too large");
        let styles = self.styles.append(files)?;
        let strings = files.get("xl/sharedStrings.xml").map(|s| shared_strings(s)).transpose()?.unwrap_or_default();
        let source = Source { styles, strings, names, data, mac };
        let start = *self.start.get_or_insert_with(std::time::Instant::now);
        for (i,(title,state)) in titles.into_iter().enumerate() {
            ensure!(start.elapsed().as_secs() < 60, "These workbooks take too long to combine");
            let doc = xml(worksheet(files,&Value::Int(i as i64))?)?;
            let body = source.sheet(doc.root_element(),fill.filter(|f| f.sheet == i),marking)?;
            self.size += body.len();
            ensure!(self.size <= 30 << 20, "Merged workbook too large");
            self.sheets.push((title,body,state));
        }
        Ok(())
    }
}

// Resource groups must precede the formats that refer to them. Reserve the
// default font, the two standard fills, an empty border and Normal.
const GROUPS: [&str;6] = ["numFmts","fonts","fills","borders","cellStyleXfs","cellXfs"];
struct Formats([Vec<String>;6]);
impl Default for Formats {
    fn default() -> Self {
        Self([vec![],vec!["<font/>".into()],vec![r#"<fill><patternFill patternType="none"/></fill>"#.into(),
            r#"<fill><patternFill patternType="gray125"/></fill>"#.into()],vec!["<border/>".into()],
            vec!["<xf/>".into()],vec![r#"<xf xfId="0"/>"#.into()]])
    }
}
impl Formats {
    fn append(&mut self, files: &Parts) -> Result<Vec<usize>> {
        let Some(bytes) = files.get("xl/styles.xml") else { return Ok(vec![0]) };
        let styles = xml(bytes)?;
        let base = self.0.each_ref().map(Vec::len);
        let mut custom = HashMap::new();
        for (i,name) in GROUPS.iter().enumerate() {
            let Some(group) = styles.root_element().children().find(|n| n.has_tag_name(*name)) else { continue };
            for item in group.children().filter(Node::is_element) {
                ensure!(self.0[i].len() < 64000, "Too many workbook styles");
                ensure!(item.has_tag_name(["numFmt","font","fill","border","xf","xf"][i]), "Invalid style resource");
                let mut attrs = vec![];
                if i == 0 {
                    let key: usize = item.attribute("numFmtId").context("Missing format identifier")?.parse()?;
                    let id = self.0[i].len()+164;
                    custom.insert(key,id);
                    attrs.push(("numFmtId",id));
                } else if i >= 4 {
                    for (attr,group) in [("fontId",1),("fillId",2),("borderId",3),("xfId",4)] {
                        if let Some(v) = item.attribute(attr) {
                            let n = v.parse::<usize>()?;
                            ensure!(n < self.0[group].len()-base[group] || n == 0, "Unknown style resource");
                            attrs.push((attr,if self.0[group].len() == base[group] { 0 } else { base[group]+n }));
                        }
                    }
                    if let Some(id) = item.attribute("numFmtId") {
                        let id = id.parse::<usize>()?;
                        if let Some(&v) = custom.get(&id) { attrs.push(("numFmtId",v)); }
                        else { ensure!(id < 164, "Unknown custom format"); }
                    }
                }
                let mut text = String::new();
                element(&mut text,item,&attrs)?;
                self.0[i].push(text);
            }
        }
        Ok(if self.0[5].len() == base[5] { vec![0] } else { (base[5]..self.0[5].len()).collect() })
    }
    fn xml(self) -> String {
        let mut out = format!(r#"<styleSheet xmlns="{NS}">"#);
        for (name,items) in GROUPS.into_iter().zip(self.0) {
            if items.is_empty() { continue }
            write!(out,r#"<{name} count="{}">"#,items.len()).unwrap();
            for item in items { out.push_str(&item); }
            out.push_str(&format!("</{name}>"));
        }
        out + r#"<cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#
    }
}

fn attributes(out: &mut String, node: Node, skip: &[&str]) -> Result<()> {
    for a in node.attributes().filter(|a| a.namespace().is_none() && !skip.contains(&a.name())) {
        write!(out,r#" {}="{}""#,a.name(),escape(a.value()))?;
    }
    Ok(())
}

fn element(out: &mut String, node: Node, replace: &[(&str,usize)]) -> Result<()> {
    let name = node.tag_name().name();
    write!(out,"<{name}")?;
    attributes(out,node,&replace.iter().map(|a|a.0).collect::<Vec<_>>())?;
    for (k,v) in replace { write!(out,r#" {k}="{v}""#)?; }
    out.push('>');
    for child in node.children().filter(Node::is_element) { element(out,child,&[])?; }
    write!(out,"</{name}>")?;
    Ok(())
}

struct Source<'a> {
    styles: Vec<usize>,
    strings: Strings,
    names: HashMap<String,String>,
    data: Option<&'a Value>,
    mac: bool,
}

impl Source<'_> {
    fn style(&self, raw: &str) -> Result<usize> {
        self.styles.get(raw.parse::<usize>()?).copied().context("Unknown cell style")
    }
    fn sheet(&self, root: Node, fill: Option<&Fill>, marking: &str) -> Result<String> {
        ensure!(root.has_tag_name("worksheet"), "Invalid worksheet");
        let mut out = format!(r#"<worksheet xmlns="{NS}">"#);
        let mut styled_columns = vec![false;16384];
        for cols in root.children().filter(|n| n.has_tag_name("cols")) {
            out.push_str("<cols>");
            for col in cols.children().filter(|n| n.has_tag_name("col")) {
                out.push_str("<col");
                attributes(&mut out,col,&["style"])?;
                if let Some(s) = col.attribute("style") {
                    let from = col.attribute("min").context("Missing first column")?.parse::<usize>()?;
                    let to = col.attribute("max").context("Missing last column")?.parse::<usize>()?;
                    ensure!(from > 0 && from <= to && to <= 16384, "Invalid styled columns");
                    styled_columns[from-1..to].fill(true);
                    write!(out,r#" style="{}""#,self.style(s)?)?;
                }
                out.push_str("/>");
            }
            out.push_str("</cols>");
        }
        let data = root.children().find(|n| n.has_tag_name("sheetData")).context("Missing worksheet data")?;
        let mut rows = BTreeMap::new();
        let mut last = 0;
        for row in data.children().filter(|n| n.has_tag_name("row")) {
            let r = row.attribute("r").map(str::parse::<usize>).transpose()?.unwrap_or(last+1);
            ensure!(r > last && r <= 1048576, "Invalid worksheet row");
            rows.insert(r,Some(row));
            last = r;
        }
        let mut inserts = BTreeMap::new();
        if let Some(f) = fill {
            let mut r = f.row+1;
            if f.header {
                inserts.insert(r,(f.column,f.result.columns.clone()));
                rows.entry(r).or_default();
                r += 1;
            }
            for row in &f.result.rows {
                let fields = row.fields().context("Expected an entity row")?;
                inserts.insert(r,(f.column,f.result.columns.iter().map(|c| fields.get(&c.to_text()).cloned().unwrap_or_default()).collect()));
                rows.entry(r).or_default();
                r += 1;
            }
        }
        out.push_str("<sheetData>");
        let mut width = 0;
        for (r,row) in rows {
            write!(out,r#"<row r="{r}""#)?;
            let mut cells = BTreeMap::new();
            if let Some(row) = row {
                attributes(&mut out,row,&["r","s","spans"])?;
                if let Some(s) = row.attribute("s") { write!(out,r#" s="{}""#,self.style(s)?)?; }
                let mut next = 0;
                for c in row.children().filter(|n| n.has_tag_name("c")) {
                    let i = c.attribute("r").map(|a| column(a,r)).transpose()?.unwrap_or(next);
                    ensure!(i >= next && i < 16384, "Invalid worksheet column");
                    cells.insert(i,(Some(c),None));
                    next = i+1;
                }
            }
            out.push('>');
            if let Some((offset,values)) = inserts.remove(&r) {
                for (i,v) in values.into_iter().enumerate() {
                    cells.entry(offset+i).or_default().1 = Some(v);
                }
            }
            if let Some((&i,_)) = cells.last_key_value() { width = width.max(i+1); }
            check_page(r,width)?;
            for (i,(c,value)) in cells {
                write!(out,r#"<c r="{}{r}""#,letters(i))?;
                if let Some(s) = c.and_then(|n| n.attribute("s")) {
                    write!(out,r#" s="{}""#,self.style(s)?)?;
                } else if self.styles[0] != 0 && row.is_none_or(|n| !n.has_attribute("s")) && !styled_columns[i] {
                    write!(out,r#" s="{}""#,self.styles[0])?;
                }
                let formula = c.and_then(|n| n.children().find(|n| n.has_tag_name("f")));
                if let Some(v) = value.filter(|_| formula.is_none()) {
                    self.value(&mut out,&v)?;
                } else if let Some(c) = c {
                    let kind = c.attribute("t").unwrap_or("n");
                    let raw = c.children().find(|n| n.has_tag_name("v")).and_then(|n| n.text());
                    if kind == "s" || kind == "inlineStr" {
                        ensure!(formula.is_none(), "Invalid formula cell");
                        let text = if kind == "s" {
                            self.strings.get(raw.context("Missing string index")?.parse()?)?.to_owned()
                        } else {
                            c.descendants().filter(|n| n.has_tag_name("t")).filter_map(|n| n.text()).collect()
                        };
                        let text = match self.data { Some(data) => office::merge(&text,data)?, None => text };
                        inline(&mut out,&text)?;
                    } else {
                        ensure!(matches!(kind,"n"|"b"|"d"|"e"|"str"), "Unknown cell type");
                        write!(out,r#" t="{kind}">"#)?;
                        if let Some(f) = formula {
                            out.push_str("<f");
                            attributes(&mut out,f,&[])?;
                            write!(out,">{}</f>",escape(&self.formula(f.text().unwrap_or(""))?))?;
                        }
                        if let Some(v) = raw { write!(out,"<v>{}</v>",escape(v))?; }
                    }
                }
                out.push_str("</c>");
                ensure!(out.len() <= 30 << 20, "Merged workbook too large");
            }
            out.push_str("</row>");
        }
        out.push_str("</sheetData>");
        if let Some(merged) = root.children().find(|n| n.has_tag_name("mergeCells")) {
            element(&mut out,merged,&[])?;
        }
        out.push_str(marking);
        Ok(out + "</worksheet>")
    }
    fn value(&self, out: &mut String, value: &Value) -> Result<()> {
        use chrono::{NaiveDate,NaiveTime};
        match value {
            Value::Null => out.push('>'),
            Value::Bool(b) => write!(out,r#" t="b"><v>{}</v>"#,u8::from(*b))?,
            Value::Int(_) | Value::Dec(_) => write!(out,"><v>{}</v>",value.to_text())?,
            Value::Date(_) | Value::DateTime(_) | Value::Time(_) => {
                let date = |y,m,d| NaiveDate::from_ymd_opt(y,m,d).unwrap();
                let epoch = if self.mac { date(1904,1,1) } else { date(1899,12,31) };
                let (day,time) = match value {
                    Value::Date(d) => (*d,NaiveTime::MIN),
                    Value::DateTime(dt) => (dt.date(),dt.time()),
                    Value::Time(t) => (epoch,*t),
                    _ => unreachable!(),
                };
                let days = (day-epoch).num_days() + i64::from(!self.mac && day >= date(1900,3,1));
                write!(out,"><v>{}</v>",days as f64 + (time-NaiveTime::MIN).num_milliseconds() as f64/86400000.)?;
            }
            _ => inline(out,&value.to_text())?,
        }
        Ok(())
    }
    fn formula(&self, text: &str) -> Result<String> {
        // Rewrite references to renamed sheets, skipping quoted Excel strings.
        // An external workbook or DDE reference cannot travel with this file.
        static TOKENS: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
        let tokens = TOKENS.get_or_init(|| regex::Regex::new(r##""(?:[^"]|"")*"|#(?:REF|VALUE|DIV/0|NUM|NULL|SPILL|CALC)!|'(?:[^']|'')*'!|[\w.]+!|[\[\]|]|(?i:\b(?:WEBSERVICE|DDE|RTD|CALL|REGISTER\.ID|HYPERLINK|IMAGE|COPILOT|IMPORT(?:DATA|XML|HTML|FEED|RANGE))\s*\()"##).unwrap());
        ensure!(text.len() <= 32768, "Formula too long");
        let mut out = String::new();
        let mut at = 0;
        for token in tokens.find_iter(text) {
            let s = token.as_str();
            // Text, and errors such as #REF!
            if s.starts_with(['"','#']) { continue }
            let name = s.strip_suffix('!').context("External formulas aren't supported")?;
            let raw = name.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')).unwrap_or(name).replace("''","'");
            let title = self.names.get(&raw.to_lowercase()).context("Unknown formula sheet")?;
            if *title == raw { continue }
            out.push_str(&text[at..token.start()]);
            write!(out,"'{}'!",title.replace('\'',"''"))?;
            at = token.end();
        }
        out.push_str(&text[at..]);
        Ok(out)
    }
}

fn inline(out: &mut String, text: &str) -> Result<()> {
    ensure!(text.chars().all(|c| matches!(c, '\t'|'\n'|'\r'|' '..='\u{d7ff}'|'\u{e000}'..='\u{fffd}'|'\u{10000}'..)), "Invalid worksheet character");
    ensure!(text.encode_utf16().count() <= 32767, "Cell too long for Excel");
    out.push_str(r#" t="inlineStr"><is><t xml:space="preserve">"#);
    cell_text(out,text);
    out.push_str("</t></is>");
    Ok(())
}

fn letters(mut i: usize) -> String {
    let mut name = String::new();
    loop {
        name.insert(0,(b'A'+(i%26) as u8) as char);
        if i < 26 { return name }
        i = i/26-1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formula_references_and_literals() {
        let source = Source { styles: vec![0], strings: Strings::default(), data: None, mac: false,
            names: [("a's".into(),"A's (2)".into()),("sum".into(),"Sum (2)".into())].into() };
        assert_eq!(source.formula(r#"IF(Sum!A1,"Sum!A1",'A''s'!B3)"#).unwrap(),
            r#"IF('Sum (2)'!A1,"Sum!A1",'A''s (2)'!B3)"#);
        assert_eq!(source.formula("IFERROR(#REF!+1,#DIV/0!)").unwrap(), "IFERROR(#REF!+1,#DIV/0!)");
        for text in ["[Book.xlsx]Sum!D1","WEBSERVICE(A2)",r#"_xlfn.IMAGE("https://x/"&A1)"#,"'name'|'topic'!B1"] {
            assert!(source.formula(text).is_err());
        }
        assert_eq!([letters(0),letters(26),letters(16383)], ["A","AA","XFD"]);
    }

    #[test]
    fn fill_preserves_formula_and_sparse_cells() {
        let source = Source { styles: vec![0,4], strings: Strings::default(), data: None, mac: true, names: HashMap::new() };
        let xml = xml(br#"<worksheet><sheetData><row r="3"><c r="B3" s="1"/><c r="C3"><f>B3+1</f><v>3</v></c>
            <c r="F3"><v>7</v></c></row></sheetData></worksheet>"#).unwrap();
        let result = QueryResult { columns: vec![Value::text("day"),Value::text("name")],
            rows: vec![Value::map([("day".into(), Value::Date(chrono::NaiveDate::from_ymd_opt(1904,1,2).unwrap())),
                ("name".into(), Value::text("unused"))].into())], ids: vec![], total: 1, start: 1, batch: 1, sort: Value::Null };
        let fill = Fill { sheet:0, row:1, column:1, result:&result, header:true };
        let out = source.sheet(xml.root_element(),Some(&fill),"").unwrap();
        assert!(out.contains(r#"<row r="2"><c r="B2" t="inlineStr">"#));
        assert!(out.contains(r#"<c r="B3" s="4"><v>1</v></c>"#));
        assert!(out.contains("<f>B3+1</f>") && !out.contains("unused") && out.contains(r#"r="F3""#));
    }
}
