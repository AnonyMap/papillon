//! Read cached cell text from an XLSX. Never evaluate formulas or fetch external resources.
use crate::{host::PHost, office::{self, Parts, xml}};
use anyhow::{bail, ensure, Context, Result};
use papillon_expr::{QueryResult, Value};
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

fn cell(n: roxmltree::Node, strings: &[Value]) -> Result<Value> {
    let v = n.children().find(|t| t.has_tag_name("v")).and_then(|t| t.text());
    Ok(match (n.attribute("t"),v) {
        (Some("inlineStr"),_) => text(n),
        (_,None) => Value::Null,
        (Some("s"),Some(i)) => strings.get(i.parse::<usize>()?).context("Invalid shared string")?.clone(),
        (Some("b"),Some("1")) => Value::text("TRUE"),
        (Some("b"),Some("0")) => Value::text("FALSE"),
        (_,Some(s)) => Value::text(s),
    })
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
    let doc = xml(worksheet(files,args.get(1).unwrap_or(&Value::Null))?)?;
    let mut strings = vec![];
    if let Some(part) = files.get("xl/sharedStrings.xml") {
        strings.extend(xml(part)?.root_element().children().filter(|n| n.has_tag_name("si")).map(text));
    }
    let start = offset as usize + 1;
    let data = doc.root_element().children().find(|n| n.has_tag_name("sheetData")).context("Missing sheet data")?;
    let mut rows = BTreeMap::new();
    let (mut total, mut width) = (0usize, columns as usize);
    for row in data.children().filter(|n| n.has_tag_name("row")) {
        let r = row.attribute("r").map(str::parse::<usize>).transpose()?.unwrap_or(total+1);
        ensure!(r > total && r <= 1_048_576, "Invalid worksheet row");
        if stop && r != total+1 { break }
        let mut cells = vec![];
        let mut next = 0;
        for c in row.children().filter(|n| n.has_tag_name("c")) {
            let col = c.attribute("r").map(|reference| column(reference,r)).transpose()?.unwrap_or(next);
            ensure!(col >= next && col < 16384, "Invalid worksheet column");
            next = col+1;
            if columns == 0 { width = width.max(next); }
            if col < width { cells.push((col,cell(c,&strings)?)); }
        }
        if stop && cells.iter().all(|(_,v)| v.is_empty()) { break }
        total = r;
        if r >= start && (batch < 0 || ((r-start) as i64) < batch) { rows.insert(r,cells); }
    }
    let count = total.saturating_sub(start-1).min(if batch < 0 {usize::MAX} else {usize::try_from(batch)?});
    ensure!(count <= 10000 && count * width <= 250000, "Choose a smaller page (10,000 rows or 250,000 cells maximum)");
    let mut out = vec![];
    let mut bytes = 0;
    for r in start..start+count {
        let mut values = vec![Value::Null; width];
        for (i,v) in rows.remove(&r).unwrap_or_default() {
            if let Value::Text(s) = &v {
                bytes += s.len();
                if bytes > 16 << 20 { bail!("Too much worksheet text. Choose a smaller page") }
            }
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
