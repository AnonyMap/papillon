//! Common XLSX display formats. Unknown patterns leave the cached text alone.
use super::{xml, Parts};
use anyhow::Result;
use chrono::{Datelike, Days, NaiveDate};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Styles {
    mac: bool,
    ids: Vec<u32>,
    codes: HashMap<u32, String>,
}

impl Styles {
    pub fn read(files: &Parts) -> Result<Self> {
        let Some(part) = files.get("xl/styles.xml") else { return Ok(Self::default()) };
        let styles = xml(part)?;
        let mut result = Self::default();
        if let Some(bytes) = files.get("xl/workbook.xml") {
            result.mac = xml(bytes)?.root_element().children().find(|n| n.has_tag_name("workbookPr"))
                .is_some_and(|n| matches!(n.attribute("date1904"), Some("1" | "true")));
        }
        for group in styles.root_element().children() {
            if group.has_tag_name("numFmts") {
                for fmt in group.children().filter(|n| n.has_tag_name("numFmt")) {
                    if let (Some(id), Some(code)) = (fmt.attribute("numFmtId").and_then(|s| s.parse().ok()), fmt.attribute("formatCode")) {
                        result.codes.insert(id, code.to_string());
                    }
                }
            }
            if group.has_tag_name("cellXfs") {
                for xf in group.children().filter(|n| n.has_tag_name("xf")) {
                    result.ids.push(xf.attribute("numFmtId").and_then(|s| s.parse().ok()).unwrap_or(0));
                }
            }
        }
        Ok(result)
    }

    /// What a text column stores: the date as shown, or a number with its leading zeros. Rounding, separators, percentages
    /// and units would lose digits or change a key, so those keep the stored number.
    pub fn text(&self, index: usize, raw: &str) -> Option<String> {
        let shown = self.show(index, raw)?;
        let code = self.ids.get(index).and_then(|id| self.codes.get(id).map(String::as_str).or_else(|| builtin(*id)))?;
        (!code.contains('0') || shown.parse::<f64>().ok() == raw.parse::<f64>().ok()).then_some(shown)
    }

    pub fn show(&self, index: usize, raw: &str) -> Option<String> {
        let id = self.ids.get(index)?;
        let code = self.codes.get(id).map(String::as_str).or_else(|| builtin(*id))?;
        if code.len() > 128 || raw.len() > 128 { return None }
        let n = raw.parse::<f64>().ok()?;
        if !n.is_finite() { return None }
        let code = code.strip_suffix(";@").unwrap_or(code);
        // Excel shows 15 significant digits, so 2.6749999999999998 is 2.675 and rounds up
        if code.contains('0') { formatted(n,code) }
        else { date(n, self.mac, code) }
    }
}

fn builtin(id: u32) -> Option<&'static str> {
    Some(match id {
        1 => "0", 2 => "0.00", 3 => "#,##0", 4 => "#,##0.00",
        9 => "0%", 10 => "0.00%",
        14 => "m/d/yyyy", 15 => "d-mmm-yy", 16 => "d-mmm", 17 => "mmm-yy",
        18 => "h:mm AM/PM", 19 => "h:mm:ss AM/PM", 20 => "h:mm", 21 => "h:mm:ss",
        22 => "m/d/yyyy h:mm", 45 => "mm:ss",
        _ => return None,
    })
}

// Keep the arithmetic in number(). Only decode simple literal affixes
// around the placeholders. Conditions and locale-dependent codes fall back.
fn formatted(n: f64, code: &str) -> Option<String> {
    let mut sections = code.split(';');
    let positive = sections.next()?;
    let negative = sections.next();
    let zero = sections.next();
    let pattern = if n < 0. { negative.unwrap_or(positive) }
        else if n == 0. { zero.unwrap_or(positive) } else { positive };
    let first = pattern.find(['0','#'])?;
    let end = pattern.rfind(['0','#','%'])?+1;
    let literal = |s: &str| {
        let mut chars = s.chars();
        let mut out = String::new();
        while let Some(c) = chars.next() {
            match c {
                '"' => loop { match chars.next()? { '"' => break, c => out.push(c) } },
                '\\' => out.push(chars.next()?),
                '$' | '£' | '€' | '¥' | '(' | ')' | ' ' | '-' | '+' => out.push(c),
                _ => return None,
            }
        }
        Some(out)
    };
    let prefix = literal(&pattern[..first])?;
    let suffix = literal(&pattern[end..])?;
    let digits = number(&format!("{:.14e}", n.abs()), &pattern[first..end])?;
    let sign = if n < 0. && negative.is_none() && digits.bytes().any(|b| matches!(b,b'1'..=b'9')) { "-" } else { "" };
    Some(format!("{sign}{prefix}{digits}{suffix}"))
}

// Round the decimal digits from the file, so 1.005 displays as 1.01 even
// when its nearest binary floating point value lies just below halfway.
fn number(raw: &str, code: &str) -> Option<String> {
    let percent = code.ends_with('%');
    let pattern = code.strip_suffix('%').unwrap_or(code);
    let (whole, fraction) = pattern.split_once('.').unwrap_or((pattern, ""));
    let grouped = whole == "#,##0";
    if !grouped && (whole.is_empty() || whole.len() > 32 || !whole.bytes().all(|c| c == b'0')) { return None }
    let places = fraction.len();
    if places > 15 || !fraction.bytes().all(|c| c == b'0') { return None }

    let unsigned = raw.trim_start_matches(['-', '+']);
    let (mantissa, exp) = match unsigned.split_once(['e','E']) {
        Some((m, e)) => (m, e.parse::<i32>().ok()?),
        None => (unsigned, 0),
    };
    if !(-324..=308).contains(&exp) { return None }
    let point = mantissa.find('.').unwrap_or(mantissa.len()) as i32 + exp + if percent { 2 } else { 0 };
    let digits = mantissa.replace('.', "");
    let keep = point + places as i32;
    let mut scaled = 0u128;
    if keep > 0 {
        scaled = digits.get(..digits.len().min(keep as usize))?.parse::<u128>().ok()?;
        if keep as usize > digits.len() {
            scaled = scaled.checked_mul(10u128.checked_pow(keep as u32 - digits.len() as u32)?)?;
        }
    }
    if keep >= 0 && digits.as_bytes().get(keep as usize).is_some_and(|d| *d >= b'5') { scaled = scaled.checked_add(1)?; }
    let base = 10u128.pow(places as u32);
    let width = if grouped { 1 } else { whole.len() };
    let mut out = format!("{:0width$}", scaled / base);
    if grouped {
        let mut i = out.len();
        while i > 3 { i -= 3; out.insert(i, ','); }
    }
    if scaled != 0 && raw.starts_with('-') { out.insert(0, '-'); }
    if places > 0 { out.push_str(&format!(".{:0places$}", scaled % base)); }
    if percent { out.push('%'); }
    Some(out)
}

fn date(n: f64, mac: bool, pattern: &str) -> Option<String> {
    if !(0.0..3_000_000.0).contains(&n) || !pattern.is_ascii() { return None }
    let lower = pattern.to_ascii_lowercase();
    let am_pm = lower.contains("am/pm");
    let mut days = n.floor() as u64;
    let mut seconds = (n.fract() * 86400.0).round() as u32;
    if seconds == 86400 && lower.contains(['h','s']) { days += 1; seconds = 0; }
    // The 1900 system includes the imaginary leap day 60.
    let (base, offset) = if mac { ((1904,1,1), days) } else { ((1899,12,31), days - u64::from(days >= 60)) };
    let day = NaiveDate::from_ymd_opt(base.0,base.1,base.2)?.checked_add_days(Days::new(offset))?;
    if day.year() > 9999 { return None }
    let (year,month,d) = match (mac,days) {
        (false,0) => (1900,1,0),
        (false,60) => (1900,2,29),
        _ => (day.year(),day.month(),day.day()),
    };
    let hour = seconds / 3600;
    let mut out = String::new();
    let mut i = 0;
    let mut last = b' ';
    while i < lower.len() {
        let rest = &lower[i..];
        let c = rest.as_bytes()[0];
        if rest.starts_with("am/pm") {
            out.push_str(if hour < 12 { "AM" } else { "PM" });
            i += 5;
        } else if c == b'"' {
            let end = rest[1..].find('"')? + 1;
            out.push_str(&pattern[i+1..i+end]);
            i += end + 1;
        } else if c == b'\\' {
            out.push(*pattern.as_bytes().get(i+1)? as char);
            i += 2;
        } else if b"-/ :,.".contains(&c) {
            out.push(c as char);
            i += 1;
        } else {
            let len = rest.bytes().take_while(|b| *b == c).count();
            i += len;
            let minute = last == b'h' || lower[i..].starts_with(":s");
            let token = match &rest[..len] {
                "yyyy" => format!("{year:04}"),
                "yy" => format!("{:02}",year % 100),
                "d" | "dd" => format!("{d:0len$}"),
                "ddd" | "dddd" if mac || days > 60 => day.format(if len == 3 { "%a" } else { "%A" }).to_string(),
                "m" | "mm" if minute => format!("{:0len$}", seconds / 60 % 60),
                "m" | "mm" => format!("{month:0len$}"),
                "mmm" | "mmmm" => NaiveDate::from_ymd_opt(year,month,1)?.format(if len == 3 { "%b" } else { "%B" }).to_string(),
                "h" | "hh" => format!("{:0len$}", if am_pm { (hour + 11) % 12 + 1 } else { hour }),
                "s" | "ss" => format!("{:0len$}", seconds % 60),
                _ => return None,
            };
            last = c;
            out.push_str(&token);
        }
    }
    (last != b' ').then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_decimal_rounding_and_percent() {
        for (raw, code, expected) in [
            ("1.005","0.00","1.01"), ("-0.005","0.00","-0.01"),
            ("-0.004","0.00","0.00"), ("-1234567.895","#,##0.00","-1,234,567.90"),
            ("0.125","0%","13%"), ("3.205E-2","0.00%","3.21%"),
            (".125","0.0000","0.1250"), ("9.99e2","00000","00999"),
        ] { assert_eq!(number(raw,code).as_deref(), Some(expected), "{raw} {code}"); }
    }

    #[test]
    fn text_columns_lose_nothing() {
        let styles = Styles { codes: [(170,"00000".into()),(171,"0".into()),(172,"#,##0".into()),(173,"0%".into()),(174,"yyyy-mm-dd".into())].into(),
            ids: (170..175).collect(), mac: false };
        for (i, raw, stored) in [(0,"37",Some("00037")),(1,"12.75",None),(1,"12",Some("12")),(2,"10045",None),(3,"0.5",None),(4,"45292",Some("2024-01-01"))] {
            assert_eq!(styles.text(i, raw).as_deref(), stored, "{raw}");
        }
    }

    #[test]
    fn custom_number_sections() {
        assert_eq!(formatted(-1234.5,"$#,##0.00;($#,##0.00)").as_deref(),Some("($1,234.50)"));
        assert_eq!(formatted(7.,r#"0000" units""#).as_deref(),Some("0007 units"));
        assert_eq!(formatted(-0.003,"0.00").as_deref(),Some("0.00"));
        assert_eq!(formatted(5.,"[>1]0;0"),None);
    }

    #[test]
    fn both_epochs_and_time_tokens() {
        for (n, mac, pattern, expected) in [
            (59.,false,"yyyy-mm-dd","1900-02-28"),
            (60.,false,"m/d/yyyy","2/29/1900"),
            (61.,false,"d-mmm-yy","1-Mar-00"),
            (0.,true,"yyyy-mm-dd","1904-01-01"),
            (1462.,false,"yyyy-mm-dd","1904-01-01"),
            (0.5,false,"h:mm AM/PM","12:00 PM"),
            (0.0,false,"h:mm:ss AM/PM","12:00:00 AM"),
            (45292.75,false,"ddd, mmmm d yyyy hh:mm:ss","Mon, January 1 2024 18:00:00"),
            (45292.75,false,r#"yyyy\-mm\-dd"T"hh:mm"#,"2024-01-01T18:00"),
            (0.0625,false,"mm:ss","30:00"),
        ] { assert_eq!(date(n,mac,pattern).as_deref(), Some(expected), "{n} {pattern}"); }
    }

    #[test]
    fn stored_binary_noise_rounds_like_excel() {
        let styles = Styles { mac:false, ids:vec![2, 14, 4], codes: Default::default() };
        assert_eq!(styles.show(0, "2.6749999999999998").as_deref(), Some("2.68"));
        assert_eq!(styles.show(0, "-0.004").as_deref(), Some("0.00"));
        assert_eq!(styles.show(1, "45292").as_deref(), Some("1/1/2024"));
        assert_eq!(styles.show(2, "1234567.895").as_deref(), Some("1,234,567.90"));
    }

    #[test]
    fn unsupported_or_missing_styles_keep_raw_cells() {
        let styles = Styles { mac:false, ids:vec![0, 10, 14, 164, 165],
            codes: [(164,"[Red]0.00".into()),(165,"0".repeat(4000))].into() };
        for (i,raw) in [(0,"42"),(1,"NaN"),(1,"1e300"),(2,"-1"),(2,"5000000"),(3,"1"),(4,"0"),(99,"12")] {
            assert_eq!(styles.show(i,raw),None);
        }
    }
}
