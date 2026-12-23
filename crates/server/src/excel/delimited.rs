//! Shared by text readers, spreadsheet preview and the database import step.
use anyhow::{bail, ensure, Context, Result};
use papillon_expr::Value;

const SAVE: &str = "Open the original with the correct encoding in Excel and save as CSV UTF-8";
const SEPARATOR: &str = "Unclear CSV separator. Save as CSV UTF-8 with one separator and quote cells containing it";

pub(crate) fn decode(bytes: &[u8], encoding: &str) -> Result<String> {
    ensure!(!bytes.starts_with(b"PK\x03\x04"), "This is an Excel workbook or a ZIP file, not a CSV file. Open it in Excel and save it as CSV UTF-8");
    // Invalid UTF-8 alone cannot identify a Windows code page. Only use it
    // when the caller identifies it. A Unicode signature must agree.
    let text = match encoding.trim().to_ascii_lowercase().as_str() {
        "" | "utf-8" | "utf8" => crate::host::decode_text(bytes)
            .with_context(|| format!("This file isn't UTF-8 or marked UTF-16. It may be Windows-1252. {SAVE}"))?,
        "windows-1252" | "cp1252" => {
            ensure!(!matches!(bytes, [0xff,0xfe,..] | [0xfe,0xff,..] | [0xef,0xbb,0xbf,..]),
                "The file has a Unicode byte order mark. Remove the Windows-1252 setting. {SAVE}");
            ensure!(!bytes.iter().any(|b| matches!(b,0x81|0x8d|0x8f|0x90|0x9d)),
                "Undefined Windows-1252 character. {SAVE}");
            crate::host::windows_1252(bytes)
        }
        _ => bail!("Unknown CSV encoding. Choose UTF-8 or Windows-1252. {SAVE}"),
    };
    ensure!(!text.contains(['\0','\u{fffd}']), "Missing or damaged characters. {SAVE}");
    Ok(text)
}

pub(super) fn reader(text: &str, tsv: bool) -> Result<(u8, csv::Reader<&[u8]>)> {
    let (delimiter, body) = if tsv { (b'\t',text) }
    else if text.get(..4).is_some_and(|s| s.eq_ignore_ascii_case("sep=")) {
        let end = text.find(['\r','\n']).unwrap_or(text.len());
        ensure!(end == 5 && matches!(text.as_bytes()[4], b','|b';'|b'\t'), "{SEPARATOR}");
        (text.as_bytes()[4],text[end..].trim_start_matches(['\r','\n']))
    } else {
        // Ignore punctuation and embedded line breaks inside quoted headers.
        let mut quoted = false;
        let mut delimiter = None;
        for b in text.trim_start_matches(['\r','\n']).bytes() {
            match b {
                b'"' => quoted = !quoted,
                b'\r' | b'\n' if !quoted => break,
                b',' | b';' | b'\t' if !quoted => {
                    ensure!(delimiter.is_none_or(|d| d == b), "{SEPARATOR}");
                    delimiter = Some(b);
                }
                _ => {}
            }
        }
        (delimiter.unwrap_or(b','),text)
    };
    // The csv crate accepts unterminated quotes and characters following a
    // closing quote. Refuse both before it can combine rows or remove quotes.
    let mut quoted = false;
    let mut start = true;
    let mut bytes = body.bytes().peekable();
    while let Some(b) = bytes.next() {
        if quoted {
            if b == b'"' && bytes.next_if_eq(&b'"').is_none() {
                quoted = false;
                ensure!(bytes.peek().is_none_or(|&n| n == delimiter || matches!(n,b'\r'|b'\n')), "{SEPARATOR}");
            }
        } else {
            if b == b'"' {
                ensure!(start,"Unexpected quote in a CSV cell. {SAVE}");
                quoted = true;
            }
            start = b == delimiter || matches!(b,b'\r'|b'\n');
        }
    }
    ensure!(!quoted,"Unclosed quote in CSV file. {SAVE}");
    Ok((delimiter,csv::ReaderBuilder::new().has_headers(false).flexible(true).delimiter(delimiter).from_reader(body.as_bytes())))
}

pub(super) fn rows(text: &str, tsv: bool, columns: usize, stop: bool, start: usize, batch: i64)
    -> Result<(usize,usize,super::Page)> {
    let (_,mut reader) = reader(text,tsv)?;
    let (mut total,mut width,mut page) = (0,columns,super::Page::new());
    let mut gaps = blank_lines(text).into_iter().peekable();
    // A first line with only the separator isn't a row
    let named = usize::from(!tsv && text.get(..4).is_some_and(|s| s.eq_ignore_ascii_case("sep=")));
    for (i,row) in reader.records().enumerate() {
        let row = row?;
        // The csv crate skips empty lines. In a sheet they are rows
        if let Some((_,blank)) = gaps.next_if(|(before,_)| *before == i+named) {
            if stop { break }
            for _ in 0..blank {
                total += 1;
                if total < start || (batch >= 0 && (total-start) as i64 >= batch) { continue }
                super::check_page(total-start+1,width)?;
                page.insert(total,vec![]);
            }
        }
        ensure!(row.len() <= 16384 && total < 1_048_576, "CSV exceeds worksheet size");
        if columns == 0 { width = width.max(row.len()); }
        if stop && row.iter().take(width).all(str::is_empty) { break }
        total += 1;
        if total < start || (batch >= 0 && (total-start) as i64 >= batch) { continue }
        super::check_page(total-start+1,width)?;
        page.insert(total,row.iter().take(width).enumerate().filter(|(_,s)| !s.is_empty())
            .map(|(i,s)| (i,Value::text(s),None)).collect());
    }
    Ok((total,width,page))
}

/// Empty lines between rows: the row each run comes before, and how many. Those at the end don't count.
fn blank_lines(text: &str) -> Vec<(usize,usize)> {
    let (mut runs,mut row,mut blank,mut quoted,mut start) = (vec![],0,0,false,true);
    let mut bytes = text.bytes().peekable();
    while let Some(b) = bytes.next() {
        if !quoted && matches!(b,b'\r'|b'\n') {
            if b == b'\r' { bytes.next_if_eq(&b'\n'); }
            if start { blank += 1; } else { row += 1; }
            start = true;
            continue
        }
        if start && blank > 0 { runs.push((row,blank)); blank = 0; }
        start = false;
        if b == b'"' { quoted = !quoted; }
    }
    runs
}

// Try each convention against the strict numeric grammar. A single group of
// three can be a fractional part or a thousands group. Never pick by magnitude.
pub(super) fn cell(v: Value, ty: &str, delimiter: u8) -> Result<Value> {
    let kind = crate::records::short(ty).to_lowercase();
    let whole = matches!(kind.as_str(),"integer"|"int"|"long");
    if !whole && !matches!(kind.as_str(),"decimal"|"double"|"float") {
        return super::import_cell(v,ty,None)
    }
    let text = v.to_text();
    let s = text.trim();
    if s.is_empty() { return Ok(Value::Null) }
    if whole {
        if let Ok(i) = s.parse::<i64>() { return Ok(Value::Int(i)) }
    }
    let hint = "Save as comma-separated CSV UTF-8 with a decimal point and no thousands separators, or import an XLSX workbook";
    let percent = !whole && s.ends_with('%');
    let n = if percent { s[..s.len()-1].trim_end() } else { s };
    let swapped = n.chars().map(|c| match c { ',' => '.', '.' => ',', _ => c }).collect::<String>();
    // Decide from syntax before parsing. Overflow in one interpretation
    // cannot make the other interpretation safe.
    let alternate = n.contains(',') || delimiter != b',' && n.contains('.');
    let source = match (super::number_syntax(n), alternate && super::number_syntax(&swapped)) {
        (true,true) => {
            let unsigned = n.trim_start_matches(['(','+','-']);
            if unsigned.starts_with("0,") { swapped.as_str() }
            else if unsigned.starts_with("0.") { n }
            else { bail!("Ambiguous decimal or thousands separator. {hint}") }
        }
        (true,false) => n,
        (false,true) => swapped.as_str(),
        _ => bail!("Expected a number. {hint}"),
    };
    let value = super::import_number(source).map_err(|e| anyhow::anyhow!("{e}. {hint}"))?;
    let digits: String = source.split(['e','E']).next().unwrap().chars().filter(char::is_ascii_digit).collect();
    ensure!(digits.trim_matches('0').len() <= 15, "Too many significant digits. Save long identifiers as ungrouped integers or text");
    if whole {
        ensure!(value.fract() == 0. && value.abs() < 9007199254740992., "Expected an exact whole number. {hint}");
        Ok(Value::Int(value as i64))
    } else {
        let scaled = if percent { value / 100. } else { value };
        ensure!(scaled != 0. || value == 0., "Number out of range");
        Ok(Value::Dec(scaled))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoding_is_never_a_lossy_fallback() {
        let old = b"\x93Caf\xe9\x94;\x80";
        assert!(decode(old,"").unwrap_err().to_string().contains("CSV UTF-8"));
        assert_eq!(decode(old,"Windows-1252").unwrap(),"“Café”;€");
        assert_eq!(decode("Café".as_bytes(),"").unwrap(),"Café");
        assert_eq!(decode(&[0xff,0xfe,b'a',0],"").unwrap(),"a");
        for data in [b"\x81".as_slice(),b"\xff\xfea\0",b"\xef\xbb\xbf\x80"] {
            assert!(decode(data,"cp1252").is_err());
        }
        for data in [b"\0a".as_slice(),b"\xff\xfea",b"\xef\xbb\xbf\x80","�".as_bytes()] {
            assert!(decode(data,"").is_err());
        }
    }

    #[test]
    fn quoted_headers_do_not_choose_the_separator() {
        let text = "\"Item, name\";Price\r\n\"a;\r\nb\";2,75\r\n";
        let (sep,mut r) = reader(text,false).unwrap();
        assert_eq!(sep,b';');
        assert_eq!(r.records().nth(1).unwrap().unwrap().iter().collect::<Vec<_>>(),["a;\r\nb","2,75"]);
        assert_eq!(reader("a,\"b;c\"",false).unwrap().0,b',');
        assert_eq!(reader("sep=;\r\n1;2,5",false).unwrap().0,b';');
        for s in ["a;b,c", "a;b\nx;\"unfinished", "a;b\n1;\"x\"y", "sep=|\n1|2"] {
            assert!(reader(s,false).is_err(),"{s}");
        }
    }

    #[test]
    fn empty_lines_are_rows() {
        let read = |s: &str,stop| { let (n,_,page) = rows(s,false,0,stop,1,-1).unwrap(); (n,page.into_iter().filter(|(_,c)| !c.is_empty()).map(|(r,_)| r).collect::<Vec<_>>()) };
        assert_eq!(read("a\r\n\r\nb\r\n\r\n\r\n",false),(3,vec![1,3]));
        assert_eq!(read("a\n\n\"x\n\ny\"\nb",false),(4,vec![1,3,4]));
        assert_eq!(read("\n\na\nb",false),(4,vec![3,4]));
        assert_eq!(read("sep=;\na;1\n\nb;2",false),(3,vec![1,3]));
        assert_eq!(read("a\n\nb",true),(1,vec![1]));
        assert_eq!(read("",false),(0,vec![]));
    }

    #[test]
    fn ambiguous_numbers_never_become_thousands() {
        let decimal = |s| cell(Value::text(s),"Decimal",b';');
        for (s,want) in [("12,50",12.5),("0,125",0.125),("1.234,56",1234.56),("1,234.56",1234.56),
            ("-2,5e2",-250.),("(4,50)",-4.5),("12,5 %",0.125),("42",42.)] {
            assert_eq!(decimal(s).unwrap(),Value::Dec(want),"{s}");
        }
        for s in ["1,234","1.234","1,234e306","1,2,3","1.23.456,78","5%%","1e400","1234567890123456.5"] {
            assert!(decimal(s).is_err(),"{s}");
        }
        assert_eq!(cell(Value::text("1,234"),"Text",b';').unwrap(),Value::text("1,234"));
        assert_eq!(cell(Value::text("9007199254740993"),"Integer",b';').unwrap(),Value::Int(9007199254740993));
        assert!(cell(Value::text("1,5"),"Integer",b';').is_err());
    }
}
