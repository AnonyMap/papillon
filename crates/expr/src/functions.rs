//! Built-in functions, looked up by lower-case name.
use crate::eval::{binary, map1, num, soft_field, Closure, Ctx, Env};
use crate::value::{compare, ms_time, Fields, Value};
use crate::{ExprError, Result};
use chrono::{Datelike, NaiveDate, Timelike};
use std::cmp::Ordering;

const TEXT_LIMIT: usize = 10_000_000;
const TEXT_ERROR: &str = "This text would be longer than 10,000,000 bytes";

/// One value may hold this much text. More would take the memory every other request needs.
pub(crate) fn fits(bytes: usize) -> Result<()> {
    if bytes > TEXT_LIMIT { Err(ExprError::new(TEXT_ERROR)) } else { Ok(()) }
}
fn repeated(s: &str, n: usize) -> Result<String> { fits(s.len().saturating_mul(n))?; Ok(s.repeat(n)) }
/// Adds days or milliseconds. Dates end near the year 262,000, and going past that would stop the request with a crash.
pub(crate) fn days_after(d: NaiveDate, n: i64) -> Result<NaiveDate> { chrono::Duration::try_days(n).and_then(|n| d.checked_add_signed(n)).ok_or_else(|| ExprError::new("This date is too far away")) }
pub(crate) fn ms_after(d: chrono::NaiveDateTime, n: f64) -> Result<chrono::NaiveDateTime> { chrono::Duration::try_milliseconds(n.round() as i64).and_then(|n| d.checked_add_signed(n)).ok_or_else(|| ExprError::new("This date is too far away")) }
/// Turns %XX back into bytes (dropping NUL) and + into a space. Anything else stays as written.
pub fn url_decode(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), Vec::with_capacity(s.len()), 0);
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() && b[i + 1].is_ascii_hexdigit() && b[i + 2].is_ascii_hexdigit() => {
                // Text can't hold NUL
                let x = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("0"), 16).unwrap_or(0);
                if x != 0 { out.push(x) }
                i += 2;
            }
            x => out.push(x),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
pub fn url_encode(s: &str) -> String { s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>() }

const NAMES: &[&str] = &[
    // services and entity keys
    "a!accepttask", "a!reassigntask", "a!entitydataidentifiers",
    "a!exportdatastoreentitytoexcel", "a!exportdatastoreentitytocsv",
    "a!editgroup", "a!deletegroup", "a!addadminstogroup", "a!removegroupadmins", "a!exportprocessreporttoexcel", "a!exportprocessreporttocsv", "a!writetomultipledatastoreentities",
    // comparisons, time zone and phone numbers
    "a!isbetween", "usertimezone", "a!formatphonenumber", "a!isphonenumber",
    // lists
    "append", "index", "property", "insert", "joinarray", "ldrop", "length", "rdrop", "remove", "reverse", "where", "wherecontains", "updatearray", "count", "contains", "union", "intersection", "difference", "symmetricdifference", "lookup", "updatecdt", "enumerate", "repeat", "a!flatten", "a!update", "a!sortlist", "updatedictionary",
    // loops
    "apply", "reduce", "filter", "reject", "any", "all", "none", "merge",
    // text
    "a!startswith", "a!endswith", "a!isintext", "a!leftb", "a!rightb", "a!midb", "a!replaceb", "a!swissfranc", "urlwithparameters",
    "char", "clean", "code", "concat", "concatenate", "exact", "extract", "extractanswers", "find", "fixed", "dollar", "initials", "insertkey", "insertkeyval", "insertquestions", "keyval", "charat", "initcap", "cents", "midb", "replaceb", "searchb", "tohtml", "left", "leftb", "rightb", "swissfranc", "len", "lenb", "like", "lower", "mid", "padleft", "padright", "proper", "replace", "right", "rept", "search", "soundex", "split", "strip", "stripwith", "striphtml", "cleanwith", "substitute", "text", "trim", "upper", "value", "datetext", "a!currency",
    // conversion
    "torecord",
    "toboolean", "todate", "todatetime", "todecimal", "tointeger", "tostring", "totime", "touniformstring", "touser", "togroup", "todocument", "tofolder", "toknowledgecenter", "tocommunity", "toemailaddress", "toemailrecipient", "cast", "varchar", "displayvalue", "a!tojson", "a!fromjson", "toxml", "a!toxml", "xpathsnippet",
    // dates
    "userday", "usermonth", "useryear", "userweekday", "userweeknum", "userdayofyear", "userdaysinmonth", "usereomonth", "useredate", "userisleapyear", "userlocale", "isindaylightsavingtime",
    "date", "datetime", "time", "now", "today", "day", "month", "year", "hour", "minute", "second", "milli", "weekday", "weeknum", "isoweeknum", "dayofyear", "daysinmonth", "edate", "eomonth", "networkdays", "workday", "calisworkday", "caladddays", "calworkdays", "calisworktime", "caladdhours", "calworkhours", "isleapyear", "days360", "yearfrac", "datevalue", "userdate", "userdatetime", "userdatevalue", "usertimevalue", "timevalue", "intervalds", "tointervalds", "gmt", "local", "timezoneid", "timezone", "a!adddatetime", "a!subtractdatetime", "lastndays",
    // information
    "isnull", "null", "true", "false", "runtimetypeof", "a!automationid", "typeof", "typename", "error", "infinity", "isinfinite", "nan", "a!defaultvalue", "a!isnullorempty", "a!isnotnullorempty", "a!keys", "a!listtype", "not", "a!map",
    // maths
    "a!executestoredprocedureforquery", "a!executestoredprocedureonsave",
    "externalize", "internalize", "a!power", "a!automationtype", "a!submittedofflinetaskids",
    "supervisor", "multinomial", "isnegativeinfinity", "ispositiveinfinity",
    "a!jsonpath", "a!ispagewidth", "a!isnativemobile", "a!distancebetween", "gcd", "lcm", "factdouble", "sqrtpi",
    "a!userrecordfilterlist", "a!latesthealthcheck",
    "xpathdocument", "a!userrecordidentifier", "a!documentfolderforrecordtype",
    "abs", "ceiling", "floor", "even", "odd", "int", "trunc", "mod", "round", "rounddown", "roundup", "a!round", "a!rounddown", "a!roundup", "a!rand", "a!fixed", "a!todecimal", "mround", "sign", "sqrt", "power", "exp", "ln", "log", "pi", "e", "product", "quotient", "rand", "combin", "fact", "enumerate", "sum", "sumsq", "average", "max", "min", "median", "mode", "stdev", "stdevp", "var", "varp", "rank", "frequency", "harmean", "geomean", "sin", "cos", "tan", "asin", "acos", "atan", "sinh", "cosh", "tanh", "asinh", "acosh", "atanh", "avedev", "radians", "degrees",
    "bin2dec", "bin2hex", "bin2oct", "dec2bin", "dec2hex", "dec2oct", "hex2bin", "hex2dec", "hex2oct", "oct2bin", "oct2dec", "oct2hex",
    "readexcelsheet", "readexcelsheetpaging",
    // platform
    "numontimeprocessesforprocessmodel", "numoverdueprocessesforprocessmodel", "averagetasklagtimeforprocessmodel", "averagetaskworktimeforprocessmodel",
    "numprocessesforprocessmodelforstatus", "numtasksforprocessmodelforstatus", "numontimetasksforprocessmodel", "numoverduetasksforprocessmodel", "averagetaskcompletiontimeforprocessmodel",
    "a!doesuserhaveaccess", "a!groupsbytype",
    "a!customfieldsum", "a!customfieldsubtract", "a!customfieldmultiply", "a!customfielddivide", "a!customfieldconcat", "a!customfieldcondition", "a!customfielddatediff", "a!customfielddefaultvalue", "a!customfieldmatch", "a!customfieldlogicalexpression",
    "a!translationtext", "loggedinuser", "todatasubset", "a!rtd_getdefaultsummaryviewname", "a!returnfirst", "a!util_count", "a!isnullorempty", "a!torecordidentifier", "a!applycomponents", "topaginginfo", "offsetfromgmt", "urlencode", "urldecode", "cleanwithtrim", "percentile", "quartile", "a!urlforsite", "a!urlforrecord", "a!urlforportal",
    "user", "group", "a!isusermemberofgroup", "a!doesuserexist", "a!isuseractive", "a!doesdocumentexist", "a!groupmembers", "validateemailaddress", "folder", "a!groupsforuser", "a!doesgroupexist", "a!urlfortask",
    // the Regular Expression Functions plug-in, with Java's pattern syntax
    "regexmatch", "regexfirstmatch", "regexallmatches", "regexreplaceall", "regexreplacefirst", "regexsplit",
];

pub const PLUGINS: &[(&str, &[&str])] = &[
    ("People Functions", &["getgroupbyname", "getgroupnames", "getmembergroups", "getparentsofgroups", "getgroupsformemberuser", "getgroupsforuser", "getgroupmembers", "getusersingroup", "doesgroupexist", "isuseractive", "isusersystemadministrator"]),
    ("Content Tools", &["readtextfromfile", "getdocumentsfromfolder", "getdocumentinternalidsfromfolder", "getsubfoldersfromfolder", "finddocumentsbyname", "findfoldersbyname"]),
    ("Personalization Utilities", &["isusernameavailablefornewaccount", "usersearch", "getusersby", "getdeactivatedusersby", "getactiveusersby", "getuserbyemail"]),
    ("Excel Tools", &["getexcelsheetnames", "getexcelsheetcount", "readexcelsheet", "readexcelsheetpaging", "readexcelcellbyname"]),
    ("Text utilities", &["reversestring", "striphtml"]),
    ("JSON utilities", &["tojson", "fromjson", "validatejson", "isvalidjson", "jsonpath", "jsonpathifexists"]),
    ("Base64 Expressions", &["documenttobase64", "encodebase64document", "encodebase64string", "decodebase64string", "decodehexstring", "hex2base64", "base64encode", "base64decode", "encodebase64", "decodebase64"]),
    ("Hash utilities", &["hashdocument", "sha256", "sha512", "hashvalue", "hmacsha256", "hmacsha512"]),
    ("Regular Expression Functions", &["regexmatch", "regexfirstmatch", "regexallmatches", "regexreplaceall", "regexreplacefirst", "regexsplit"]),
];
pub fn known(n: &str) -> bool { NAMES.contains(&n) || PLUGINS.iter().any(|(_, fs)| fs.contains(&n)) }
pub fn names() -> Vec<&'static str> { let mut v = NAMES.to_vec(); for (_, fs) in PLUGINS { v.extend_from_slice(fs) } v.sort(); v.dedup(); v }

fn days_in_month(y: i32, m: u32) -> u32 {
    let (ny, nm) = if m == 12 { (y.saturating_add(1), 1) } else { (y, m + 1) };
    NaiveDate::from_ymd_opt(ny, nm, 1).and_then(|d| d.pred_opt()).map_or(30, |d| d.day())
}
fn add_months(d: NaiveDate, n: i64) -> Option<NaiveDate> {
    let t = d.year() as i64 * 12 + d.month0() as i64;
    let t = t.checked_add(n)?;
    let (y, m) = (i32::try_from(t.div_euclid(12)).ok()?, t.rem_euclid(12) as u32 + 1);
    NaiveDate::from_ymd_opt(y, m, 1)?;
    NaiveDate::from_ymd_opt(y, m, d.day().min(days_in_month(y, m)))
}
// A row from merge supplies positional arguments. A scalar null
// still supplies one argument.
fn loop_args(v: Value) -> Vec<Value> {
    match v { Value::List(l) => l.to_vec(), v => vec![v] }
}

/// Added values take the type of a list whose items all have one simple type. One that can't is null, as in Appian.
fn like_items(list: &Value, v: &Value) -> Value {
    let kind = |v: &Value| match v { Value::Int(_) => "Integer", Value::Dec(_) => "Decimal", Value::Text(_) => "Text", Value::Bool(_) => "Boolean", Value::Date(_) => "Date", Value::DateTime(_) => "DateTime", Value::Time(_) => "Time", _ => "" };
    let Value::List(l) = list else { return v.clone() };
    let mut kinds: Vec<&str> = l.iter().filter(|x| !x.is_null()).map(kind).collect(); kinds.sort_unstable(); kinds.dedup();
    // Whole decimals can be held as integers, so a list of both is one of decimals
    let ty = match kinds.as_slice() { [k] if !k.is_empty() => *k, ["Decimal", "Integer"] => return v.clone(), _ => return v.clone() };
    let one = |x: &Value| if x.is_null() || kind(x).is_empty() || kind(x) == ty || ty == "Decimal" && kind(x) == "Integer" { x.clone() } else { x.cast(ty).unwrap_or(Value::Null) };
    match v { Value::List(l) => Value::list(l.iter().map(one).collect()), v => one(v) }
}
/// date(): months and days past the end carry over, two-digit years are read as 1950 to 2049, and later years than 9999 are null.
fn calendar_date(y: i64, m: i64, d: i64) -> Result<Option<NaiveDate>> {
    let y = match y { 0..=49 => y + 2000, 50..=99 => y + 1900, y => y };
    let start = i32::try_from(y).ok().filter(|y| (1..=9999).contains(y)).and_then(|y| NaiveDate::from_ymd_opt(y, 1, 1)).and_then(|d| add_months(d, m.saturating_sub(1)));
    let Some(start) = start else { return Ok(None) };
    Ok(Some(days_after(start, d.saturating_sub(1))?).filter(|d| (1..=9999).contains(&d.year())))
}
fn loose_date(t: &str) -> Option<NaiveDate> {
    let t = t.trim();
    let (sep, order) = if t.contains('/') { ('/', [2, 0, 1]) } else { ('-', [2, 1, 0]) };
    let p: Vec<&str> = t.split(sep).collect();
    if p.len() != 3 || p[2].len() != 4 || p.iter().any(|x| x.is_empty() || !x.bytes().all(|b| b.is_ascii_digit())) { return None }
    let n = |i: usize| p[order[i]].parse::<u32>().ok();
    let (y, m, d) = (n(0)? as i32, n(1)?, n(2)?);
    if !(1..=31).contains(&d) { return None }
    (0..4).find_map(|less| NaiveDate::from_ymd_opt(y, m, d.checked_sub(less)?)).filter(|d| (1..=9999).contains(&d.year()))
}
fn round_to(x: f64, places: i32, f: fn(f64) -> f64) -> f64 { let p = 10f64.powi(places); let y = x * p; f(if (y - y.round()).abs() < 1e-9 { y.round() } else { y }) / p }
fn weekday(d: NaiveDate) -> u32 { d.weekday().num_days_from_sunday() + 1 }
fn strip_tags(s: &str) -> String { let mut out = String::new(); let mut t = false; for c in s.chars() { match c { '<' => t = true, '>' if t => t = false, _ if !t => out.push(c), _ => {} } } out }
pub fn group_thousands(s: &str) -> String {
    let (sign, s) = s.strip_prefix('-').map_or(("", s), |r| ("-", r));
    let (i, d) = s.split_once('.').map_or((s, None), |(i, d)| (i, Some(d)));
    let mut o = String::new();
    for (k, c) in i.chars().enumerate() { if k > 0 && (i.len() - k) % 3 == 0 { o.push(',') } o.push(c) }
    format!("{sign}{o}{}", d.map_or(String::new(), |d| format!(".{d}")))
}
/// Case-insensitive match where `*` is any run of characters and `?` is one.
fn like(s: &[char], p: &[char]) -> bool {
    let (mut i, mut j, mut star, mut mark) = (0, 0, None, 0);
    while i < s.len() {
        if j < p.len() && (p[j] == '?' || p[j] == s[i]) && p[j] != '*' { i += 1; j += 1 }
        else if j < p.len() && p[j] == '*' { star = Some(j); mark = i; j += 1 }
        else if let Some(x) = star { j = x + 1; mark += 1; i = mark }
        else { return false }
    }
    p[j..].iter().all(|c| *c == '*')
}

/// Formats a value with a spreadsheet-style pattern such as `#,##0.00` or `MMM d, yyyy`.
pub fn format_text(v: &Value, f: &str) -> String { format_zone(v, f, "GMT") }

fn format_zone(v: &Value, f: &str, label: &str) -> String {
    if let Value::Interval(ms) = v {
        if f.is_empty() || f.eq_ignore_ascii_case("default") { return v.to_text() }
        if !f.contains(['#', '0']) { return crate::interval::display(*ms, f) }
    }
    // Plain date subtraction remains an integer, including in stored applications.
    if let Value::Int(days) = v {
        if f.contains(':') && f.contains(['h', 'H']) && !f.contains(['0', '#']) {
            if let Some(ms) = days.checked_mul(crate::interval::DAY) { return crate::interval::display(ms, f) }
        }
    }
    // Named formats. Record lists that Appian generates use "default"
    let (date, time) = match f.trim().to_lowercase().as_str() { "default" | "medium" => ("MMM d, yyyy", "h:mm a"), "short" => ("M/d/yy", "h:mm a"), "long" => ("MMMM d, yyyy", "h:mm:ss a"), "full" => ("EEEE, MMMM d, yyyy", "h:mm:ss a"), _ => ("", "") };
    let named = match v { _ if date.is_empty() => None, Value::DateTime(_) => Some(format!("{date}, {time}")), Value::Date(_) => Some(date.to_string()), Value::Time(_) => Some(time.to_string()), _ => None };
    let f = named.as_deref().unwrap_or(f);
    if let Some(dt) = match v { Value::Date(_) | Value::DateTime(_) => v.datetime(), Value::Time(t) => crate::value::epoch().and_time(*t).into(), _ => None } {
        let c: Vec<char> = f.chars().collect();
        let mut o = String::new();
        let mut i = 0;
        let twelve = f.to_lowercase().contains("am/pm") || f.contains('a');
        // "mm" after an hour is minutes. A name such as "mmm", or "MM" once a day or year has followed the hour, is still the month
        let (mut after_hour, mut dated) = (false, false);
        while i < c.len() {
            let mut n = 1;
            while i + n < c.len() && c[i + n] == c[i] { n += 1 }
            let h12 = || if dt.hour() % 12 == 0 { 12 } else { dt.hour() % 12 };
            let p = |x: u32| if n >= 2 { format!("{x:02}") } else { x.to_string() };
            if matches!(c[i], 'y' | 'Y' | 'd' | 'D' | 'E') { dated = true }
            match c[i] {
                'y' | 'Y' => o += &if n == 2 { format!("{:02}", dt.year() % 100) } else { dt.year().to_string() },
                'M' | 'm' if after_hour && n <= 2 && (c[i] == 'm' || !dated) => { o += &p(dt.minute()); after_hour = false }
                'M' | 'm' => o += &match n { 3 => dt.format("%b").to_string(), n if n > 3 => dt.format("%B").to_string(), _ => p(dt.month()) },
                'd' if n == 3 => {
                    let day = dt.day();
                    let suffix = match day { 1 | 21 | 31 => "st", 2 | 22 => "nd", 3 | 23 => "rd", _ => "th" };
                    o += &format!("{day}{suffix}");
                }
                'd' | 'D' => o += &match n { 3 => dt.format("%a").to_string(), n if n > 3 => dt.format("%A").to_string(), _ => p(dt.day()) },
                'E' => o += &if n > 3 { dt.format("%A").to_string() } else { dt.format("%a").to_string() },
                'h' => { o += &p(h12()); after_hour = true; dated = false }
                'H' | 'k' => { o += &p(if c[i] == 'H' && twelve { h12() } else { dt.hour() }); after_hour = true; dated = false }
                's' => o += &p(dt.second()),
                'a' | 'A' => {
                    let marker = c[i..].iter().take(5).collect::<String>();
                    let am = dt.hour() < 12;
                    if marker.eq_ignore_ascii_case("am/pm") {
                        o += if marker.starts_with('a') { if am { "am" } else { "pm" } } else if am { "AM" } else { "PM" };
                        n = 5;
                    } else if marker.get(..3).is_some_and(|m| m.eq_ignore_ascii_case("a/p")) {
                        o += match (marker.starts_with('a'), am) { (true, true) => "a", (true, false) => "p", (false, true) => "A", _ => "P" };
                        n = 3;
                    } else { o += if am { "AM" } else { "PM" }; }
                }
                'z' => o += label,
                x => { for _ in 0..n { o.push(x) } }
            }
            i += n;
        }
        return o;
    }
    let x = match v {
        Value::Text(t) if f.contains(['0','#']) => t.trim().parse::<f64>().ok(),
        Value::Text(_) => None,
        _ => v.num(),
    };
    let Some(x) = x.filter(|n| n.is_finite()) else { return v.to_text() };
    let Some((pattern, color)) = number_section(f, x) else { return v.to_text() };
    let text = format_number(if f.contains(';') { x.abs() } else { x }, pattern);
    if let Some(rgb) = color { format!(r##"<font color="#{rgb}">{text}</font>"##) } else { text }
}

// Test explicit criteria first, even when the first section is unconditional.
// A plain pattern has sections for positive, negative and zero, in that order.
fn number_section(f: &str, x: f64) -> Option<(&str, Option<&'static str>)> {
    let mut plain = [None; 3];
    let mut conditional = false;
    for (i, mut section) in f.split(';').take(3).enumerate() {
        let (mut color, mut matches) = (None, None);
        while let Some((tag, rest)) = section.strip_prefix('[').and_then(|s| s.split_once(']')) {
            if let Some((op, n)) = ["<=",">=","<>","<",">","="].iter().find_map(|&op| {
                Some((op, tag.strip_prefix(op)?.trim().parse::<f64>().ok()?))
            }) {
                conditional = true;
                matches = Some(match op { "<=" => x <= n, ">=" => x >= n, "<>" => x != n, "<" => x < n, ">" => x > n, _ => x == n });
            } else {
                color = Some(match tag.to_ascii_lowercase().as_str() {
                    "red" => "FF0000", "blue" => "0000FF", "green" => "00FF00", "yellow" => "FFFF00",
                    "cyan" => "00FFFF", "magenta" => "FF00FF", "black" => "000000", "white" => "FFFFFF",
                    _ => break,
                });
            }
            section = rest;
        }
        match matches {
            Some(true) => return Some((section, color)),
            Some(false) => (),
            None => plain[i] = Some((section, color)),
        }
    }
    let index = if x < 0. { 1 } else if x == 0. { 2 } else { 0 };
    if conditional { plain.into_iter().flatten().next() } else { plain[index].or(plain[0]) }
}

fn format_number(x: f64, f: &str) -> String {
    let is = |c: char| matches!(c, '#' | '0' | ',' | '.');
    let Some(s) = f.find(is) else { return f.to_string() };
    let e = f.rfind(is).unwrap() + 1;
    let (pre, pat, post) = (&f[..s], &f[s..e], &f[e..]);
    let x = if post.starts_with('%') { x * 100.0 } else { x };
    let (ip, dp) = pat.split_once('.').unwrap_or((pat, ""));
    // Appian drops the digits a pattern has no room for. Rounding first at the tenth hides binary noise such as 0.30000000000000004
    if !x.is_finite() { return x.to_string() }
    let mut t = format!("{x:.10}");
    let cut = t.len() - 10 + dp.len().min(10); t.truncate(if dp.is_empty() { cut - 1 } else { cut });
    for _ in 10..dp.len() { t.push('0') }
    if t.starts_with('-') && !t.contains(|c: char| c.is_ascii_digit() && c != '0') { t.remove(0); }
    let zeros = ip.chars().filter(|c| *c == '0').count();
    let il = t.trim_start_matches('-').split('.').next().unwrap().len();
    if il < zeros { let neg = t.starts_with('-'); t = format!("{}{}{}", if neg { "-" } else { "" }, "0".repeat(zeros - il), t.trim_start_matches('-')); }
    if ip.contains(',') { t = group_thousands(&t) }
    format!("{pre}{t}{post}").replace('\'', "")
}

// Type numbers for the built-in values we can also cast. Record and custom
// type numbers depend on the installation. Keep their identities for set checks.
const AUTOMATION: &[&str] = &["NONE", "RPA", "AI", "INTEGRATION", "OTHER", "AI AGENT"];

const TYPES: &[(i64, &str)] = &[
    (1,"Number (Integer)"), (2,"Number (Decimal)"), (3,"Text"), (4,"User"), (5,"Group"),
    (7,"Date"), (8,"Time"), (9,"Date and Time"), (26,"Boolean"), (97,"Variant"), (252,"Map"),
];

fn item_type(v: &Value) -> Option<&str> {
    match v {
        Value::Null => None,
        Value::Obj(o) => Some(match o.kind.as_str() { "user" => "User", "group" => "Group", kind => kind }),
        Value::Typed(id, _) => Some(id),
        Value::List(l) => l.iter().filter_map(item_type).reduce(|a, b| match (a, b) {
            (a,b) if a == b => a,
            ("Number (Integer)", "Number (Decimal)") | ("Number (Decimal)", "Number (Integer)") => "Number (Decimal)",
            _ => "Variant",
        }),
        _ => Some(v.type_name()),
    }
}

fn type_number(v: &Value) -> Option<i64> {
    let name = item_type(v).unwrap_or("Variant");
    let &(id, _) = TYPES.iter().find(|(_, ty)| *ty == name)?;
    if matches!(v, Value::List(_)) { list_number(id) } else { Some(id) }
}

fn list_number(id: i64) -> Option<i64> {
    TYPES.iter().any(|(i, _)| *i == id && id < 100).then(|| id + 100)
}

fn number_type(id: i64) -> Result<(&'static str, bool)> {
    for &(i, name) in TYPES {
        if id == i { return Ok((name, false)) }
        if i < 100 && id == i + 100 { return Ok((name, true)) }
    }
    Err(ExprError::new(format!("Unsupported type number {id}")))
}

fn has(l: &[Value], v: &Value) -> bool { l.iter().any(|x| same(x, v)) }
fn same(a: &Value, b: &Value) -> bool { if let (Value::Text(x), Value::Text(y)) = (a, b) { x == y } else { compare(a, b) == Some(Ordering::Equal) } }
fn dedupe(v: Vec<Value>) -> Value { let mut o: Vec<Value> = vec![]; for x in v { if !has(&o, &x) { o.push(x) } } Value::list(o) }

// Both saved and live expressions bind rv!record to the row under calculation.
pub(crate) fn custom_input(ctx: &Ctx, env: &Env, v: &Value) -> Result<Value> {
    map1(v, &|x| {
        let Value::Obj(field) = x else { return Ok(x.clone()) };
        if field.kind != "recordField" { return Ok(x.clone()) }
        if let Some(row) = env.get("rv", "record") {
            if let Value::Typed(id, _) = &row.value {
                if field.id.split_once('/').is_some_and(|(root, path)| root == &**id && !path.contains('/')) {
                    return ctx.index(&row.value, x)
                }
            }
        }
        Err(ExprError::new("Choose a field from the current record"))
    })
}

fn custom_condition(field: &Value, op: &str, value: &Value) -> Result<Value> {
    let cmp = |v: &Value| match (field, v) {
        (Value::Text(a), Value::Text(b)) => Some(a.cmp(b)),
        _ => compare(field, v),
    };
    let op = op.to_lowercase();
    let yes = match op.as_str() {
        "is null" => field.is_null(), "not null" => !field.is_null(),
        _ if field.is_null() => false,
        "=" => cmp(value) == Some(Ordering::Equal), "<>" => cmp(value) != Some(Ordering::Equal),
        ">" => cmp(value).is_some_and(Ordering::is_gt), ">=" => cmp(value).is_some_and(Ordering::is_ge),
        "<" => cmp(value).is_some_and(Ordering::is_lt), "<=" => cmp(value).is_some_and(Ordering::is_le),
        "between" => {
            let pair = value.items();
            if pair.len() != 2 { return Err(ExprError::new("between needs two limits")) }
            cmp(&pair[0]).is_some_and(Ordering::is_ge) && cmp(&pair[1]).is_some_and(Ordering::is_le)
        }
        "in" | "not in" => value.items().iter().any(|v| cmp(v) == Some(Ordering::Equal)) != (op == "not in"),
        _ => {
            let (s, part) = (field.to_text(), value.to_text());
            let hit = match op.strip_prefix("not ").unwrap_or(&op) {
                "starts with" => s.starts_with(&part), "ends with" => s.ends_with(&part), "includes" => s.contains(&part),
                _ => return Err(ExprError::new("Unknown custom field comparison")),
            };
            hit != op.starts_with("not ")
        }
    };
    Ok(Value::Bool(yes))
}

fn inputs(n: &str) -> &'static [&'static str] {
    match n {
        "cast" => &["typeNumber", "value"],
        "typeof" => &["value"],
        "typename" | "a!listtype" => &["typeNumber"],
        "remove" => &["array", "index"],
        "length" | "reverse" => &["array"],
        "count" | "not" | "toboolean" | "todate" | "todatetime" | "todecimal" | "tointeger" | "touniformstring" | "togroup" => &["value"],
        "contains" => &["array", "value"],
        "ldrop" | "rdrop" => &["array", "number"],
        "union" | "intersection" | "difference" | "symmetricdifference" => &["array1", "array2"],
        "enumerate" | "char" | "abs" | "sqrt" | "even" | "odd" | "fact" | "int" | "ln" | "sign" | "sumsq"
        | "isinfinite" | "avedev" | "geomean" | "harmean" | "median" | "mode" | "stdev" | "stdevp" | "var" | "varp" => &["number"],
        "tocommunity" | "todocument" | "toemailaddress" | "toemailrecipient" | "tofolder" | "toknowledgecenter" | "totime" => &["value"],
        "ceiling" | "floor" => &["number", "significance"],
        "combin" => &["n", "m"],
        "exp" => &["power"],
        "log" => &["number", "base"],
        "mround" => &["number", "multiple"],
        "quotient" => &["numerator", "denominator"],
        "trunc" => &["value", "numberOfDecimals"],
        "repeat" => &["times", "input"],
        "updatearray" => &["array", "index", "value"],
        "reduce" => &["function", "initial", "list", "context"],
        "filter" | "reject" | "any" | "all" | "none" => &["predicate", "list", "context"],
        "merge" => &["list1", "list2"],
        "error" => &["message"],
        "concat" | "exact" => &["text1", "text2"],
        "replace" => &["oldText", "startNumber", "length", "newText"],
        "left" | "right" | "padleft" | "padright" => &["text", "length"],
        "mid" => &["text", "startNumber", "length"],
        "len" | "lower" | "upper" | "proper" | "trim" | "initials" => &["text"],
        "split" => &["text", "separator"],
        "extract" => &["text", "startDelimiter", "endDelimiter"],
        "like" => &["text", "pattern"],
        "fixed" | "dollar" => &["number", "decimals", "noCommas"],
        "date" => &["year", "month", "day"],
        "datetime" => &["year", "month", "day", "hour", "minute", "second"],
        "day" | "month" | "year" => &["date"],
        "hour" | "minute" => &["time"],
        "daysinmonth" => &["month", "year"],
        "touser" => &["username"],
        "round" | "rounddown" | "roundup" => &["number", "decimals"],
        "mod" => &["dividend", "divisor"],
        "sum" | "average" | "max" | "min" | "product" => &["number1", "number2"],
        "power" | "a!power" => &["base", "exponent"],
        "rank" => &["number", "array", "order"],
        "lookup" => &["multipleValues", "dataToLookup", "valueIfNotPresent"],
        "externalize" => &["value"],
        "internalize" => &["externalizedText", "default"],
        "a!automationtype" => &["automationIds"],
        "group" => &["groupId", "property"],
        "a!urlforsite" => &["sitePage", "urlParameters"],
        "a!urlforportal" => &["portalPage", "urlParameters", "locale"],
        "a!urlforrecord" => &["recordType", "targetLocation", "identifier", "view"],
        "a!doesgroupexist" => &["groupId"],
        "a!urlfortask" => &["taskIds"],
        "a!groupsforuser" => &["username", "isGroupAdministrator", "groupTypes"],
        "a!groupsbyname" => &["groupName"],
        "numprocessesforprocessmodelforstatus" | "numtasksforprocessmodelforstatus" => &["processModelId", "status", "includeSubProcessData"],
        "numontimeprocessesforprocessmodel" | "numoverdueprocessesforprocessmodel" | "numontimetasksforprocessmodel" | "numoverduetasksforprocessmodel" => &["processModelId", "includeSubProcessData"],
        "averagetasklagtimeforprocessmodel" | "averagetaskworktimeforprocessmodel" | "averagetaskcompletiontimeforprocessmodel" => &["Id", "includeSubProcessData"],

        "a!doesuserhaveaccess" => &["fields"],
        "a!groupsbytype" => &["groupType", "pagingInfo"],
        "torecord" => &["xml", "type"],
        "todatasubset" => &["arrayToPage", "pagingConfiguration"],

        "a!customfieldsum" | "a!customfieldmultiply" | "a!customfieldconcat" => &["value"],
        "a!customfieldsubtract" => &["value1", "value2"],
        "a!customfielddivide" => &["numerator", "denominator"],
        "a!customfieldcondition" => &["field", "operator", "value"],
        "a!customfielddatediff" => &["startDate", "endDate", "interval"],
        "a!customfieldlogicalexpression" => &["operator", "conditions"],

        "userday" | "usermonth" | "useryear" | "userdayofyear" => &["date"],
        "userweekday" => &["date", "return_type"],
        "userweeknum" => &["date", "methodology"],
        "userdaysinmonth" => &["month", "year"],
        "usereomonth" => &["starting_date", "months"],
        "useredate" => &["start_date", "months"],
        "userisleapyear" => &["year"],
        "userlocale" => &["user"],
        "isindaylightsavingtime" => &["date", "timezone"],

        "a!startswith" => &["text", "startsWithText"],
        "a!endswith" => &["text", "endsWithText"],
        "a!isintext" => &["text", "subtext"],
        "a!leftb" | "a!rightb" => &["text", "num_bytes", "encoding"],
        "a!midb" => &["text", "start_num", "num_bytes", "encoding"],
        "a!replaceb" => &["old_text", "start_num", "num_chars", "new_text", "encoding"],
        "a!swissfranc" => &["number", "decimals", "noApostrophes", "showPrefixSymbol"],
        "urlwithparameters" => &["path", "parameterNames", "parameterValues"],

        "a!isbetween" => &["value", "upperLimit", "lowerLimit"],
        "a!adddatetime" => &["startDateTime", "years", "months", "days", "hours", "minutes", "seconds", "useProcessCalendar", "processCalendarName"],
        "a!subtractdatetime" => &["startDateTime", "years", "months", "days", "hours", "minutes", "seconds"],
        "a!formatphonenumber" => &["phoneNumber", "countryCode", "outputFormat"],
        "a!isphonenumber" => &["phoneNumber", "countryCode"],
        "a!jsonpath" => &["value", "expression"],
        "a!ispagewidth" => &["pageWidths"],
        "a!distancebetween" => &["startLatitude", "startLongitude", "endLatitude", "endLongitude"],
        "supervisor" => &["userinfo"],
        "multinomial" => &["integer"],
        "isnegativeinfinity" | "ispositiveinfinity" | "factdouble" | "sqrtpi" | "gcd" | "lcm" => &["number"],
        "xpathsnippet" => &["snippet", "expression", "prefix"],
        "xpathdocument" => &["docId", "expression", "prefix"],
        "a!userrecordidentifier" => &["users"],
        "a!documentfolderforrecordtype" => &["recordType"],
        "getgroupbyname" => &["groupName"],
        "getgroupnames" | "getparentsofgroups" => &["groups"],
        "isusernameavailablefornewaccount" => &["username"],
        "usersearch" => &["property","operator","value"],
        "getusersby" | "getdeactivatedusersby" | "getactiveusersby" => &["field","value","operator"],
        "encodebase64string" => &["stringToEncode"],
        "decodebase64string" => &["base64String"],
        "decodehexstring" | "hex2base64" => &["hexString"],
        "validatejson" | "isvalidjson" => &["json"],
        "jsonpath" | "jsonpathifexists" => &["json","path","defaultValue"],
        "getmembergroups" | "getgroupmembers" | "getusersingroup" | "doesgroupexist" => &["group", "direct"],
        "getgroupsformemberuser" | "getgroupsforuser" | "isuseractive" | "isusersystemadministrator" => &["user"],
        "getuserbyemail" => &["email"],
        "getdocumentsfromfolder" | "getdocumentinternalidsfromfolder" | "getsubfoldersfromfolder" => &["folder", "recursive"],
        "finddocumentsbyname" | "findfoldersbyname" => &["folder", "name", "recursive"],
        "getexcelsheetnames" | "getexcelsheetcount" => &["excelDocument"],
        "hashdocument" | "readtextfromfile" | "documenttobase64" | "encodebase64document" => &["document","algorithm"],
        "regexsplit" | "regexmatch" | "regexfirstmatch" | "regexallmatches" => &["pattern","text","flags"],
        "regexreplacefirst" | "regexreplaceall" => &["pattern","text","replacement","flags"],
        "readexcelcellbyname" => &["excelDocument", "cellName", "sheetNumber"],
        "hmacsha256" | "hmacsha512" => &["text", "key", "encoding"],
        "base64encode" | "base64decode" | "encodebase64" | "decodebase64" | "sha256" | "sha512" | "hashvalue" | "reversestring" | "striphtml" => &["text", "algorithm"],
        "toxml" | "a!toxml" => &["value", "format", "name", "namespace"],
        "tojson" | "fromjson" => &["value"],
        "readexcelsheet" => &["excelDocument", "sheetNumber", "startRow", "numberOfColumns", "password", "stopReadingAtFirstBlankRow"],
        "readexcelsheetpaging" => &["excelDocument", "sheetNumber", "pagingInfo", "numberOfColumns", "password", "stopReadingAtFirstBlankRow"],
        "calisworkday" | "calisworktime" => &["datetime", "calendar_name"],
        "caladddays" | "caladdhours" => &["start_datetime", "number", "calendar_name"],
        "calworkdays" | "calworkhours" => &["start_datetime", "end_datetime", "calendar_name"],
        "a!translationtext" => &["translationSet", "key"],
        "a!torecordidentifier" => &["recordType", "identifier"],
        "a!defaultvalue" => &["value", "default"],
        "a!isnullorempty" | "a!isnotnullorempty" | "a!fromjson" | "a!flatten" | "tostring" | "isnull" => &["value"],
        "a!tojson" => &["value", "removeNullOrEmptyFields"],
        "a!isusermemberofgroup" => &["username", "groups", "matchAllGroups"],
        "a!update" => &["data", "index", "value"],
        "index" | "property" => &["data", "index", "default"],
        "intervalds" => &["hours", "minutes", "seconds"],
        "tointervalds" => &["value"],
        "text" | "datetext" => &["value", "format"],
        "substitute" => &["text", "oldText", "newText", "instanceNum"],
        "find" | "search" => &["findText", "withinText", "startNum"],
        "a!round" | "a!roundup" | "a!rounddown" => &["number", "num_digits"],
        "a!fixed" => &["number", "decimals", "no_commas"],
        "rand" | "a!rand" => &["count"],
        "a!todecimal" => &["value", "decimalType"],
        "a!currency" => &["isoCode", "value", "decimalPlaces", "showSeparators", "format", "indicatorAlignment"],
        "insert" => &["array", "value", "index"],
        "where" => &["booleanArray", "default"],
        "frequency" => &["data_array", "bins_array"],
        "soundex" | "strip" => &["text"],
        "insertkey" => &["key", "startDelimiter", "endDelimiter"],
        "extractanswers" => &["questions", "text"],
        "topaginginfo" => &["startIndex", "batchSize"],
        "weekday" | "weeknum" => &["date", "returnType"],
        "isoweeknum" => &["date"],
        "edate" | "eomonth" => &["startDate", "months"],
        "workday" => &["startDate", "days", "holidays"],
        "networkdays" => &["startDate", "endDate", "holidays"],
        "a!doesuserexist" | "a!isuseractive" => &["username"],
        "a!doesdocumentexist" => &["document"],
        "document" => &["document", "property"],
        "user" => &["username", "property"],
        "gmt" | "local" => &["datetime", "timezone"],
        "offsetfromgmt" => &["date", "timezone"],
        "joinarray" => &["array", "separator"],
        "apply" => &["function", "list", "context"],
        "a!sortlist" => &["value", "field", "ascending"],
        "a!groupmembers" => &["group", "direct", "memberType", "pagingInfo"],
        "displayvalue" => &["value", "inArray", "replacement", "default"],
        "append" => &["array", "value"],
        "wherecontains" => &["values", "array"],
        "a!automationid" => &["automationTypes"],
        "a!keys" | "runtimetypeof" => &["value"],
        _ => &[],
    }
}

// The short help uses some older spellings. Keep both on the same argument.
fn input_index(n: &str, key: &str) -> Option<usize> {
    inputs(n).iter().position(|o| o.eq_ignore_ascii_case(key)).or_else(|| match (n, key.to_ascii_lowercase().as_str()) {
        ("enumerate", "n") | ("sum", "addend") | ("product", "factor") | ("merge", "list")
        | ("min" | "max" | "average", "number") | ("a!flatten", "array") | ("a!sortlist", "list") | ("a!keys", "map") | ("a!fromjson", "jsontext")
        | ("striphtml", "html") | ("edate" | "eomonth" | "workday", "date")
        | ("find" | "search", "searchtext") | ("substitute", "withintext") => Some(0),
        ("apply", "array") | ("a!sortlist", "sort") | ("substitute", "searchtext") | ("displayvalue", "inputarray") => Some(1),
        ("find" | "search", "startnumber") | ("substitute", "replacetext") | ("a!currency", "decimals") | ("displayvalue", "replacearray") => Some(2),
        _ => None,
    })
}

fn canonical_name(n: &str) -> &str {
    match n {
        "leftb" => "a!leftb", "midb" => "a!midb", "rightb" => "a!rightb",
        "replaceb" => "a!replaceb", "swissfranc" => "a!swissfranc", _ => n,
    }
}

pub fn call(ctx: &Ctx, n: &str, mut a: Vec<Value>, named: Fields, env: &Env) -> Result<Value> {
    let n = canonical_name(n);
    let order = inputs(n);
    if matches!(n, "a!userrecordfilterlist" | "a!latesthealthcheck" | "a!isbetween" | "a!adddatetime" | "a!subtractdatetime" | "usertimezone" | "a!formatphonenumber" | "a!isphonenumber") {
        if let Some(k) = named.keys().find(|k| !order.iter().any(|o| o.eq_ignore_ascii_case(k))) { return Err(ExprError::new(format!("{n}() doesn't support {k}"))) }
        if a.len() > order.len() { return Err(ExprError::new(format!("{n}() takes at most {} inputs", order.len()))) }
    }
    for (k, v) in &named {
        if let Some(i) = input_index(n, k) { while a.len() <= i { a.push(Value::Null) } a[i] = v.clone(); }
    }
    if n.starts_with("a!customfield") {
        for v in &mut a { *v = custom_input(ctx, env, v)? }
    }
    // Date values already name a calendar day. Only timestamps need conversion.
    let user_week = n == "userweeknum";
    let n = match n {
        "userday" | "usermonth" | "useryear" | "userweekday" | "userweeknum" | "userdayofyear" | "useredate" | "usereomonth" => {
            if let Some(v) = a.first_mut() {
                *v = map1(v, &|x| match x {
                    Value::DateTime(dt) => Ok(Value::Date(crate::zone::wall(*dt, crate::zone::parse(ctx.host.zone())?)?.date())),
                    _ => Ok(x.clone()),
                })?;
            }
            &n[4..]
        }
        "userdaysinmonth" | "userisleapyear" => &n[4..],
        _ => n,
    };
    // Several values give several answers, whether they come as inputs or in a list
    if a.len() > 1 && named.is_empty() && matches!(n, "toboolean" | "todate" | "todatetime" | "tointeger" | "totime" | "timevalue" | "datevalue" | "len"
        | "tocommunity" | "todocument" | "toemailaddress" | "tofolder" | "tointervalds" | "toknowledgecenter" | "touniformstring") {
        a = vec![Value::list(a.iter().flat_map(|v| if v.is_null() { vec![Value::Null] } else { v.items() }).collect())];
    }
    if matches!(n, "find" | "search" | "searchb" | "date" | "datetime" | "time" | "userdate" | "userdatetime" | "ceiling" | "floor" | "a!adddatetime" | "a!subtractdatetime") {
        let sizes: Vec<usize> = a.iter().filter_map(|v| if let Value::List(l) = v { Some(l.len()) } else { None }).collect();
        if sizes.contains(&0) { return Ok(Value::list(vec![])) }
        let rows = sizes.iter().copied().max().unwrap_or(1);
        if rows > 1 {
            // Each answer copies its inputs
            let text: usize = a.iter().map(|v| if let Value::Text(s) = v { s.len() } else { 0 }).sum();
            ctx.charge((rows as u64).saturating_mul(1 + text as u64 / 64))?;
            let at = |v: &Value, i: usize| match v { Value::List(l) => l[i % l.len()].clone(), v => v.clone() };
            return Ok(Value::list((0..rows).map(|i| {
                let one = named.iter().map(|(k, v)| (k.clone(), at(v, i))).collect();
                call(ctx, n, a.iter().map(|v| at(v, i)).collect(), one, env)
            }).collect::<Result<_>>()?))
        }
    }
    // Appian reads 31-12-2020 as well as 12/31/2020, and a day past the end of its month as the last day
    if matches!(n, "todate" | "todatetime" | "datevalue") {
        if let Some(v) = a.first_mut() { *v = map1(v, &|x| Ok(if let Value::Text(x) = x { loose_date(x).map_or_else(|| Value::Text(x.clone()), Value::Date) } else { x.clone() }))?; }
    }
    let g = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
    let t = |i: usize| g(i).to_text();
    let zone = || crate::zone::parse(ctx.host.zone());
    let display = |v: &Value, pattern: Option<String>| -> Result<String> {
        if matches!(v, Value::Encrypted(_)) { return Ok(v.to_text()) }
        if let Value::DateTime(dt) = v {
            let z = zone()?;
            let label = dt.and_utc().with_timezone(&z).format("%Z").to_string();
            let local = Value::DateTime(crate::zone::wall(*dt, z)?);
            Ok(format_zone(&local, pattern.as_deref().unwrap_or("M/d/yyyy h:mm a z"), &label))
        } else {
            Ok(pattern.map_or_else(|| v.to_text(), |p| format_text(v, &p)))
        }
    };
    let int = |i: usize, d: i64| if g(i).is_null() { d } else { g(i).int().unwrap_or(d) };
    let f = |i: usize| num(&g(i));
    let nums = || a.iter().flat_map(|v| v.items()).filter_map(|v| if v.is_null() { None } else { v.num() }).collect::<Vec<f64>>();
    let all_int = a.iter().flat_map(|v| v.items()).all(|v| matches!(v, Value::Int(_) | Value::Null | Value::Bool(_)));
    let n2v = |x: f64| if all_int && x.fract() == 0.0 && x.abs() < 9e15 { Value::Int(x as i64) } else { Value::Dec(x) };
    let m1 = |g: &dyn Fn(f64) -> f64| map1(&a.first().cloned().unwrap_or(Value::Null), &|v| Ok(if v.is_null() { Value::Null } else { Value::Dec(g(num(v)?)) }));
    let t1 = |g: &dyn Fn(&str) -> Value| map1(&a.first().cloned().unwrap_or(Value::Null), &|v| Ok(g(&v.to_text())));
    let d1 = |g: &dyn Fn(chrono::NaiveDateTime) -> Value| map1(&a.first().cloned().unwrap_or(Value::Null), &|v| Ok(v.datetime().map_or(Value::Null, g)));
    let need_date = |i: usize| g(i).date().ok_or_else(|| ExprError::new(format!("{n}() needs a date")));
    let cast = |ty: &str| if let Value::List(l) = g(0) { Ok(Value::list(l.iter().map(|v| v.cast(ty)).collect::<Result<_>>()?)) } else { g(0).cast(ty) };
    let sub = |s: &str, from: usize, len: usize| s.chars().skip(from).take(len).collect::<String>();
    let radix = |from: u32, to: u32| -> Result<Value> {
        let x = i64::from_str_radix(t(0).trim(), from).map_err(|_| ExprError::new(format!("{n}() can't read “{}”", t(0))))?;
        let s = match to { 2 => format!("{x:b}"), 8 => format!("{x:o}"), 16 => format!("{x:X}"), _ => return Ok(Value::Int(x)) };
        Ok(Value::text(format!("{s:0>w$}", w = int(1, 0).clamp(0, 64) as usize)))
    };
    Ok(match n {
        "true" => Value::Bool(true), "false" => Value::Bool(false), "null" => Value::Null,
        "not" => {
            let invert = |v: &Value| {
                if v.is_null() { return Err(ExprError::new("not() needs a non-null value")) }
                Ok(Value::Bool(!v.truthy()))
            };
            if a.len() <= 1 && !matches!(g(0), Value::List(_)) { invert(&g(0))? }
            else {
                let mut out = vec![];
                for v in &a {
                    if matches!(v, Value::List(_)) { for x in v.flattened()? { out.push(invert(&x)?); } }
                    else { out.push(invert(v)?); }
                }
                Value::list(out)
            }
        }
        "a!map" => Value::map(named),
        "a!isnativemobile" => Value::Bool(false),
        "a!ispagewidth" => {
            ctx.responsive.set(true);
            let Some(width) = ctx.page_width else { return Ok(Value::Bool(false)) };
            let label = match width {
                0..=480 => "PHONE", 481..=768 => "TABLET_PORTRAIT", 769..=1024 => "TABLET_LANDSCAPE",
                1025..=1280 => "DESKTOP_NARROW", 1281..=1680 => "DESKTOP", _ => "DESKTOP_WIDE",
            };
            Value::Bool(g(0).items().iter().any(|v| v.to_text().eq_ignore_ascii_case(label)))
        }
        "isinfinite" | "isnegativeinfinity" | "ispositiveinfinity" => {
            // Integer literals at either Appian limit also represent infinity.
            let test = |v: &Value| {
                let x = num(v)?;
                let infinite = x.is_infinite() || matches!(v, Value::Int(i) if i.unsigned_abs() >= i32::MAX as u64);
                Ok(Value::Bool(infinite && (n == "isinfinite" || x.is_sign_negative() == (n == "isnegativeinfinity"))))
            };
            if a.len() == 1 && !matches!(g(0), Value::List(_)) { test(&g(0))? }
            else { Value::list(Value::list(a).flattened()?.iter().map(test).collect::<Result<_>>()?) }
        }
        "multinomial" => {
            // Multiply successive binomial coefficients without large intermediate factorials.
            let (mut total, mut answer) = (0_u64, 1_i64);
            for v in a.iter().flat_map(Value::items) {
                let x = num(&v)?;
                if !(0.0..1_000_001.0).contains(&x) {
                    return Err(ExprError::new("multinomial expects non-negative integers up to 1000000"))
                }
                let x = x as u64;
                for i in 1..=x.min(total) {
                    answer = i64::try_from(answer as u128 * (x.max(total) + i) as u128 / i as u128)
                        .map_err(|_| ExprError::new("multinomial overflow"))?;
                }
                total += x;
            }
            Value::Int(answer)
        }
        "validatejson" | "isvalidjson" => Value::Bool(serde_json::from_str::<serde_json::Value>(&t(0)).is_ok()),
        "jsonpath" | "jsonpathifexists" | "a!jsonpath" => {
            let (input, path) = (t(0), t(1));
            if input.len() > 1_048_576 || path.len() > 512 { return Err(ExprError::new("JSONPath input too large")) }
            // Ignore operator characters inside quoted keys and filter literals.
            let mut syntax = String::new();
            let mut chars = path.chars();
            while let Some(c) = chars.next() {
                if matches!(c, '\'' | '"') {
                    while let Some(next) = chars.next() {
                        if next == c { break }
                        if next == '\\' { chars.next(); }
                    }
                    syntax.push('_');
                } else { syntax.push(c); }
            }
            // Limit recursive scans and repeated selectors before expanding matches.
            if syntax.matches("..").count() > 1 || syntax.matches(',').count() > 3
                || syntax.matches(['(', '[', '!']).count() > 24 {
                return Err(ExprError::new("JSONPath input too complex"))
            }
            let query = serde_json_path::JsonPath::parse(&path).map_err(|_| ExprError::new("Invalid JSONPath"))?;
            let data = serde_json::from_str(&input).map_err(|_| ExprError::new("Invalid JSON"))?;
            let nodes = query.query(&data).all();
            if n=="jsonpathifexists" && nodes.is_empty() { return Ok(g(2)) }
            let plural = syntax.contains("..") || syntax.contains(['*', ',', ':', '?']);
            Value::text(if plural { serde_json::to_string(&nodes).unwrap() }
                else { nodes.first().map_or_else(String::new, |v| v.to_string()) })
        }
        "a!distancebetween" => {
            let (lat, lon, end, east) = (f(0)?, f(1)?, f(2)?, f(3)?);
            if lat.abs() > 90. || end.abs() > 90. || lon.abs() > 180. || east.abs() > 180. {
                return Err(ExprError::new("Invalid latitude or longitude"))
            }
            let h = ((end-lat).to_radians()/2.).sin().powi(2)
                + lat.to_radians().cos() * end.to_radians().cos() * ((east-lon).to_radians()/2.).sin().powi(2);
            Value::Dec(12_742_000. * h.clamp(0., 1.).sqrt().asin())
        }
        "sqrtpi" => m1(&|x| (x * std::f64::consts::PI).sqrt())?,
        "factdouble" => map1(&g(0), &|v| {
            let x = num(v)?;
            if !(0.0..301.0).contains(&x) { return Err(ExprError::new("factdouble needs an integer from 0 to 300")) }
            Ok(Value::Dec((1..=x as i64).rev().step_by(2).map(|i| i as f64).product()))
        })?,
        "gcd" | "lcm" => {
            let mut result: i64 = if n == "gcd" { 0 } else { 1 };
            for v in a.iter().flat_map(Value::items) {
                let y = num(&v)?;
                if !(0.0..9_007_199_254_740_992.).contains(&y) { return Err(ExprError::new("Expected a non-negative exact number")) }
                let y = y as i64;
                let (mut d, mut r) = (result, y);
                while r != 0 { (d, r) = (r, d % r) }
                result = if n == "gcd" || d == 0 { d } else {
                    (result / d).checked_mul(y).ok_or_else(|| ExprError::new("lcm overflow"))?
                };
            }
            Value::Int(result)
        }
        "isnull" if a.is_empty() => return Err(ExprError::new("isnull() needs a value")),
        "isnull" => match g(0) { Value::List(l) if l.is_empty() => Value::Bool(false), Value::List(l) if l.len() > 1 => Value::list(l.iter().map(|v| Value::Bool(v.is_null())).collect()), v => Value::Bool(v.is_empty() && !matches!(v, Value::Map(_))) },
        "a!isnullorempty" => Value::Bool(g(0).is_empty()),
        "a!isnotnullorempty" => Value::Bool(!g(0).is_empty()),
        "a!defaultvalue" => {
            // A list of blanks still has elements. If all choices are
            // empty, the last default keeps its value and type.
            let chosen = a.iter().find(|v| match v {
                Value::List(l) => !l.is_empty(), v => !v.is_empty(),
            }).or(a.last());
            match chosen {
                Some(v @ Value::List(_)) => Value::list(v.flattened()?),
                Some(v) => v.clone(),
                None => Value::Null,
            }
        }
        "a!keys" => Value::list(g(0).fields().ok_or_else(|| ExprError::new("a!keys() needs a map or record"))?.keys().map(Value::text).collect()),
        "a!submittedofflinetaskids" => Value::Null,
        "a!automationtype" => Value::list(g(0).items().iter().map(|v| {
            v.int().and_then(|i| usize::try_from(i).ok()).and_then(|i| i.checked_sub(1))
                .and_then(|i| AUTOMATION.get(i)).map(|s| Value::text(*s))
                .ok_or_else(|| ExprError::new("Choose an automation ID from 1 to 6"))
        }).collect::<Result<_>>()?),
        "a!automationid" => Value::list(g(0).items().iter().map(|v| {
            let name = v.to_text();
            AUTOMATION.iter().position(|t| *t == name)
                .map(|i| Value::Int(i as i64 + 1)).ok_or_else(|| ExprError::new("Choose NONE, RPA, AI, INTEGRATION, OTHER or AI AGENT"))
        }).collect::<Result<_>>()?),
        "runtimetypeof" => Value::Int(type_number(&g(0)).ok_or_else(|| ExprError::new("No runtime type number for this value"))?),
        "typeof" => {
            let one = |v: &Value| type_number(v).map_or_else(|| Value::text(v.type_name()), Value::Int);
            if a.len() <= 1 { one(&g(0)) } else { Value::list(a.iter().map(one).collect()) }
        }
        "typename" | "a!listtype" => {
            let one = |v: &Value| {
                let Value::Int(id) = v else { return Ok(Value::text(v.type_name())) };
                if n == "a!listtype" {
                    return list_number(*id).map(Value::Int).ok_or_else(|| ExprError::new(format!("Unsupported list type number {id}")))
                }
                let (name, list) = number_type(*id)?;
                Ok(if list { Value::text(format!("List of {name}")) } else { Value::text(name) })
            };
            if a.len() <= 1 { map1(&g(0), &one)? } else { Value::list(a.iter().map(one).collect::<Result<_>>()?) }
        }
        "error" => return Err(ExprError::new(t(0))),
        "infinity" => Value::Dec(f64::INFINITY), "nan" => Value::Null,

        // length skips nulls. count includes the slots they occupy.
        "length" => Value::Int(match g(0) { Value::List(l) => l.iter().filter(|v| !v.is_null()).count() as i64, v if v.is_empty() => 0, _ => 1 }),
        "count" => Value::Int(a.iter().map(|v| match v { Value::Null => 0, Value::List(l) => l.len() as i64, _ => 1 }).sum()),
        "a!util_count" => Value::Int(a.iter().flat_map(|v| v.items()).filter(|v| !v.is_null()).count() as i64),
        "append" => { let mut v = vec![]; for (i, x) in a.iter().enumerate() { if x.is_null() && a[0].is_null() { continue } let x = if i > 0 { like_items(&a[0], x) } else { x.clone() }; if let Value::List(l) = &x { v.extend(l.iter().cloned()) } else { v.push(x) } } Value::list(v) }
        "a!flatten" => Value::list(g(0).flattened()?),
        "index" | "property" => {
            let (def, v) = if a.len() > 2 { (a[a.len() - 1].clone(), &a[..a.len() - 1]) } else { (Value::Null, &a[..]) };
            let def = match (v, item_type(&def)) {
                ([list @ Value::List(_), Value::Int(_) | Value::List(_)], Some(d))
                    if item_type(list).is_some_and(|t| t != "Variant" && t != d) => Value::Null,
                _ => def,
            };
            let mut cur = v.first().cloned().unwrap_or(Value::Null);
            for i in v.iter().skip(1) {
                let one = |i: &Value| ctx.index(&cur, i).unwrap_or(Value::Null);
                cur = match i { Value::List(l) => Value::list(l.iter().map(|i| { let x = one(i); if x.is_null() { def.clone() } else { x } }).collect()), _ => one(i) };
            }
            if cur.is_null() || (matches!(&cur, Value::List(l) if l.is_empty()) && !def.is_null()) { def } else { cur }
        }
        "insert" => {
            let (l, new) = (g(0).items(), like_items(&g(0), &g(1)));
            // A position outside the list adds to its end
            let place = |i: i64| if i < 1 || i as usize > l.len() { l.len() } else { i as usize - 1 };
            let mut puts: Vec<(usize, Value)> = match g(2) {
                Value::List(ix) if ix.len() > 1 => ix.iter().enumerate().map(|(k, i)| {
                    let v = match &new { Value::List(l) => l.get(k).cloned().unwrap_or(Value::Null), v => v.clone() };
                    (place(i.int().unwrap_or(0)), v)
                }).collect(),
                _ => { let at = place(int(2, 1)); match &new { Value::List(l) => l.to_vec(), v => vec![v.clone()] }.into_iter().map(|v| (at, v)).collect() }
            };
            puts.sort_by_key(|p| p.0);
            let (mut out, mut puts) = (Vec::with_capacity(l.len() + puts.len()), puts.into_iter().peekable());
            for (i, x) in l.iter().enumerate() { while puts.peek().is_some_and(|p| p.0 == i) { out.push(puts.next().unwrap().1) } out.push(x.clone()) }
            out.extend(puts.map(|p| p.1));
            Value::list(out)
        }
        "remove" if matches!(g(0), Value::Map(_)) => {
            let (Value::Map(m), keys) = (g(0), g(1).items()) else { unreachable!() };
            Value::map(m.iter().filter(|(k, _)| !keys.iter().any(|x| x.to_text().eq_ignore_ascii_case(k))).map(|(k, v)| (k.clone(), v.clone())).collect())
        }
        "remove" => {
            let ix: std::collections::HashSet<_> = g(1).items().iter().filter_map(Value::int).collect();
            if ix.iter().any(|i| *i < 1) { return Err(ExprError::new("remove() indexes start at 1")) }
            Value::list(g(0).items().into_iter().enumerate().filter(|(i, _)| !ix.contains(&(*i as i64 + 1))).map(|x| x.1).collect())
        }
        "ldrop" | "rdrop" => {
            let mut l = g(0).items();
            let amount = int(1, 0);
            if amount < 0 { return Err(ExprError::new(format!("{n}() needs a non-negative number"))) }
            let k = usize::try_from(amount).unwrap_or(usize::MAX).min(l.len());
            if n == "ldrop" { l.drain(..k); } else { l.truncate(l.len() - k); }
            Value::list(l)
        }
        "reverse" => { let mut l = g(0).items(); l.reverse(); Value::list(l) }
        "joinarray" if matches!(g(0), Value::List(l) if !l.is_empty() && l.iter().all(Value::is_empty)) => Value::Null,
        "joinarray" => { let (sep, mut s) = (t(1), String::new()); for (i, v) in g(0).items().iter().enumerate() { if i > 0 { s += &sep } s += &v.to_text(); fits(s.len())? } Value::text(s) }
        "where" => { let l: Vec<Value> = g(0).items().iter().enumerate().filter(|(_, v)| v.truthy()).map(|(i, _)| Value::Int(i as i64 + 1)).collect(); Value::list(if l.is_empty() { g(1).items() } else { l }) }
        // Each field the map names is set, on one value or on each in a list
        "updatecdt" => {
            let changes = g(1);
            let fields = changes.fields().ok_or_else(|| ExprError::new("updatecdt needs a map of fields to change"))?;
            let one = |cur: &Value, at: usize| -> Result<Value> {
                let mut cur = cur.clone();
                for (k, v) in fields {
                    let v = match (&g(0), v) { (Value::List(l), Value::List(vs)) if vs.len() == l.len() => vs[at].clone(), _ => v.clone() };
                    cur = crate::eval::set_path(&cur, &[Value::text(k)], &v)?;
                }
                Ok(cur)
            };
            match g(0) { Value::List(l) => Value::list(l.iter().enumerate().map(|(i, x)| one(x, i)).collect::<Result<_>>()?), x => one(&x, 0)? }
        }
        "lookup" => {
            let (l, missing) = (g(0).items(), if a.len() > 2 { g(2).cast("Integer")? } else { Value::Int(-1) });
            let find = |v: &Value| l.iter().position(|x| same(x, v)).map_or_else(|| missing.clone(), |i| Value::Int(i as i64 + 1));
            match g(1) { Value::List(vs) => Value::list(vs.iter().map(find).collect()), v => find(&v) }
        }
        "wherecontains" | "contains" => {
            let (values, array) = if n == "contains" { (g(1), g(0)) } else { (g(0), g(1)) };
            if let (Some(x), Some(y)) = (item_type(&values), item_type(&array)) {
                if x != y && x != "Variant" && y != "Variant" { return Err(ExprError::new(format!("{n}() needs matching types"))) }
            }
            // A null needle looks for an actual null slot. An empty list
            // of needles asks for no matches.
            let wanted = if values.is_null() { vec![Value::Null] } else { values.items() };
            let list = array.items();
            if n == "contains" { Value::Bool(wanted.iter().all(|v| has(&list, v))) }
            else { Value::list(list.iter().enumerate().filter(|(_, v)| has(&wanted, v)).map(|(i, _)| Value::Int(i as i64 + 1)).collect()) }
        }
        "union" | "intersection" | "difference" | "symmetricdifference" => {
            let mut types = a.iter().filter_map(item_type);
            if let Some(first) = types.next() {
                if types.any(|ty| ty != first) { return Err(ExprError::new(format!("{n}() needs arrays of the same type"))) }
            }
            let x = g(0).items();
            match n {
                "union" => dedupe(a.iter().flat_map(Value::items).collect()),
                "intersection" => {
                    let rest: Vec<_> = a.iter().skip(1).map(Value::items).collect();
                    dedupe(x.into_iter().filter(|v| rest.iter().all(|l| has(l, v))).collect())
                }
                "difference" => { let y = g(1).items(); dedupe(x.into_iter().filter(|v| !has(&y, v)).collect()) }
                _ => { let y = g(1).items(); dedupe(x.iter().filter(|v| !has(&y, v)).chain(y.iter().filter(|v| !has(&x, v))).cloned().collect()) }
            }
        }
        "enumerate" => Value::list((0..int(0, 0).clamp(0, 1_000_000)).map(Value::Int).collect()),
        "repeat" => { let (k, l) = (int(0, 0).clamp(0, 100_000), g(1).items()); if l.len().saturating_mul(k as usize) > 1_000_000 { return Err(ExprError::new("This list would have more than 1,000,000 items")) } Value::list((0..k).flat_map(|_| l.iter().cloned()).collect()) }
        "updatearray" | "a!update" | "updatedictionary" => {
            let mut cur = g(0);
            if n == "a!update" && !matches!(cur, Value::List(_) | Value::Map(_) | Value::Typed(..)) {
                return Err(ExprError::new("a!update() needs a collection"))
            }
            let values = g(2);
            let vals = if n == "updatearray" || n == "a!update" && matches!(g(1), Value::Int(_) | Value::List(_)) {
                let typed = like_items(&cur, &values);
                if values.items().iter().zip(typed.items()).any(|(x,y)| !x.is_null() && y.is_null())
                    || !values.is_null() && typed.is_null() {
                    return Err(ExprError::new("Cannot cast the replacement to this array type"))
                }
                typed
            } else { values };
            if n == "updatearray" {
                if !matches!(cur, Value::List(_)) { return Err(ExprError::new("updatearray() needs an array")) }
                let ix = g(1).items();
                if ix.is_empty() { return Ok(cur) }
                if ix.iter().any(|i| !matches!(i, Value::Int(1..))) { return Err(ExprError::new("updatearray() needs positive integer indexes")) }
                let typed = vals.items();
                if matches!(vals, Value::List(_)) && ix.len() != typed.len() { return Err(ExprError::new("Expected one new value per index")) }
                let mut list = cur.items();
                for (i, index) in ix.iter().enumerate() {
                    let pos = index.int().filter(|n| *n < 100_000).ok_or_else(|| ExprError::new("Index too large"))? as usize;
                    if list.len() < pos { list.resize(pos, Value::Null); }
                    list[pos-1] = if matches!(vals, Value::List(_)) { typed[i].clone() } else { vals.clone() };
                }
                return Ok(Value::list(list))
            }
            // A field name sets that field on every item, each with its own value when there are as many
            if let (Value::List(l), Value::Text(_)) = (&cur, g(1)) {
                if l.len() > 1 && l.iter().all(|x| x.fields().is_some()) {
                    let one = |i: usize| match g(2) { Value::List(v) if v.len() == l.len() => v[i].clone(), v => v };
                    return Ok(Value::list(l.iter().enumerate().map(|(i, x)| crate::eval::set_path(x, &[g(1)], &one(i))).collect::<Result<_>>()?))
                }
            }
            let ix = g(1).items();
            for (k, i) in ix.iter().enumerate() {
                let v = if ix.len() > 1 { let l = vals.items(); if l.is_empty() { Value::Null } else { l[k % l.len()].clone() } } else { vals.clone() };
                // A record field can sit behind relationships, so it may be several steps
                let path = match i { Value::Obj(o) if o.kind.starts_with("record") => ctx.host.field_path(&o.id).ok_or_else(|| ExprError::new("This record field no longer exists"))?.iter().map(Value::text).collect(), i => vec![i.clone()] };
                cur = crate::eval::set_path(&cur, &path, &v)?;
            }
            cur
        }
        "a!sortlist" if matches!(g(1), Value::Map(_) | Value::List(_)) => {
            let page = Value::map([("sort".into(), g(1))].into());
            call(ctx, "todatasubset", vec![g(0), page], Fields::new(), env)?.field("data").cloned().unwrap_or(Value::Null)
        }
        "a!sortlist" => { let (k, asc) = (t(1), g(2).is_null() || g(2).truthy()); let mut l = g(0).items(); l.sort_by(|x, y| { let o = if k.is_empty() { crate::value::order(x, y) } else { crate::value::order(&soft_field(x, &k), &soft_field(y, &k)) }; if asc { o } else { o.reverse() } }); Value::list(l) }
        "a!returnfirst" => g(0).items().into_iter().next().unwrap_or(Value::Null),
        "a!applycomponents" => { let mut o = vec![]; for x in g(1).items() { o.push(ctx.apply(&g(0), vec![x], env)?) } Value::list(o) }

        "apply" => {
            let mut out = vec![];
            for x in g(1).items() {
                let mut p = loop_args(x);
                p.extend(a.iter().skip(2).cloned());
                out.push(ctx.apply(&g(0), p, env)?);
            }
            Value::list(out)
        }
        "filter" | "reject" | "any" | "all" | "none" => {
            let mut keep = vec![];
            for x in g(1).items() {
                let mut p = loop_args(x.clone());
                p.extend(a.iter().skip(2).cloned());
                let hit = ctx.apply(&g(0), p, env)?.truthy();
                match n {
                    "any" | "none" if hit => return Ok(Value::Bool(n == "any")),
                    "all" if !hit => return Ok(Value::Bool(false)),
                    "filter" if hit => keep.push(x),
                    "reject" if !hit => keep.push(x),
                    _ => (),
                }
            }
            match n { "any" => Value::Bool(false), "all" | "none" => Value::Bool(true), _ => Value::list(keep) }
        }
        "reduce" => { let mut acc = g(1); for x in g(2).items() { let mut p = vec![acc]; p.extend(loop_args(x)); p.extend(a.iter().skip(3).cloned()); acc = ctx.apply(&g(0), p, env)? } acc }
        "merge" => {
            let lists: Vec<_> = a.iter().map(Value::items).collect();
            let rows = lists.iter().map(Vec::len).max().unwrap_or(0);
            let size = rows.saturating_mul(lists.len());
            if size > 1_000_000 { return Err(ExprError::new("merge() would return more than 1,000,000 values")) }
            ctx.charge(size as u64)?;
            Value::list((0..rows).map(|i| Value::list(lists.iter().map(|l| l.get(i).cloned().unwrap_or(Value::Null)).collect())).collect())
        }

        "a!customfieldcondition" => custom_condition(&g(0), &t(1), &g(2))?,
        "a!customfieldlogicalexpression" => {
            let conditions = g(1).items();
            Value::Bool(match t(0).to_uppercase().as_str() {
                "AND" => conditions.iter().all(Value::truthy), "OR" => conditions.iter().any(Value::truthy),
                _ => return Err(ExprError::new("Choose AND or OR")),
            })
        }
        "a!customfielddatediff" => {
            if g(0).is_empty() || g(1).is_empty() { return Ok(Value::Null) }
            let (Some(start), Some(end)) = (g(0).datetime(), g(1).datetime()) else { return Err(ExprError::new("Choose two dates")) };
            let elapsed = end - start;
            Value::Int(match t(2).to_uppercase().as_str() {
                "" | "DAY" => elapsed.num_days(), "HOUR" => elapsed.num_hours(),
                "MINUTE" => elapsed.num_minutes(), "SECOND" => elapsed.num_seconds(),
                _ => return Err(ExprError::new("Choose DAY, HOUR, MINUTE or SECOND")),
            })
        }
        "a!customfieldsum" | "a!customfieldmultiply" | "a!customfieldsubtract" | "a!customfielddivide" => {
            // items() would turn a null operand into an empty list.
            if a.iter().any(Value::is_null) { return Ok(Value::Null) }
            let values: Vec<_> = a.iter().flat_map(Value::items).collect();
            if matches!(n, "a!customfieldsubtract" | "a!customfielddivide") && values.len() != 2 {
                return Err(ExprError::new("Choose two numbers"))
            }
            if values.len() < 2 { return Err(ExprError::new("Choose at least two values")) }
            if values.iter().any(Value::is_null) { return Ok(Value::Null) }
            let mut result = num(&values[0])?;
            for v in &values[1..] {
                let x = num(v)?;
                result = match n {
                    "a!customfieldsum" => result + x, "a!customfieldmultiply" => result * x,
                    "a!customfieldsubtract" => result - x,
                    _ if x == 0.0 => return Ok(Value::Null),
                    _ => result / x,
                };
                if !result.is_finite() { return Err(ExprError::new("Custom field number out of range")) }
            }
            n2v(result)
        }
        "a!customfieldconcat" | "concat" | "concatenate" => { let mut s = String::new(); for v in a.iter().flat_map(|v| v.items()) { s += &v.to_text(); fits(s.len())? } Value::text(s) }
        "len" | "lenb" => t1(&|s| Value::Int(if n == "len" { s.chars().count() } else { s.len() } as i64))?,
        "upper" => t1(&|s| Value::text(s.to_uppercase()))?, "lower" => t1(&|s| Value::text(s.to_lowercase()))?,
        "trim" => t1(&|s| Value::text(s.split(' ').filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" ")))?,
        "cleanwithtrim" => t1(&|s| Value::text(s.chars().filter(|c| !c.is_control()).collect::<String>().split(' ').filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" ")))?,
        "clean" => t1(&|s| Value::text(s.chars().filter(|c| !c.is_control()).collect::<String>()))?,
        "proper" => t1(&|s| { let mut up = true; Value::text(s.chars().map(|c| { let r = if up { c.to_uppercase().to_string() } else { c.to_lowercase().to_string() }; up = !c.is_alphanumeric(); r }).collect::<String>()) })?,
        "initials" => Value::text(t(0).split_whitespace().filter_map(|w| w.chars().next()).collect::<String>()),
        "a!startswith" | "a!endswith" | "a!isintext" => {
            let needle = t(1);
            map1(&g(0), &|v| {
                let s = v.to_text();
                Ok(Value::Bool(match n {
                    "a!startswith" => s.starts_with(&needle), "a!endswith" => s.ends_with(&needle),
                    _ => s.contains(&needle),
                }))
            })?
        }
        "a!leftb" | "a!rightb" | "a!midb" | "a!replaceb" => {
            let encoding = t(order.len()-1);
            if !encoding.is_empty() && !encoding.eq_ignore_ascii_case("UTF-8") { return Err(ExprError::new("Only UTF-8 byte offsets are supported")) }
            map1(&g(0), &|v| {
                let s = v.to_text();
                let size = int(1, 1).max(0) as usize;
                let (start, end) = match n {
                    "a!leftb" => (0, size.min(s.len())),
                    "a!rightb" => (s.len().saturating_sub(size), s.len()),
                    _ => {
                        let start = size.saturating_sub(1).min(s.len());
                        (start, start.saturating_add(int(2, 0).max(0) as usize).min(s.len()))
                    }
                };
                if n == "a!replaceb" {
                    if !s.is_char_boundary(start) || !s.is_char_boundary(end) { return Err(ExprError::new("Replacement splits a UTF-8 character")) }
                    let replacement = t(3);
                    fits(s.len() - (end-start) + replacement.len())?;
                    Ok(Value::text(format!("{}{}{}", &s[..start], replacement, &s[end..])))
                } else {
                    Ok(Value::text(s.get(s.ceil_char_boundary(start)..s.floor_char_boundary(end)).unwrap_or("")))
                }
            })?
        }
        "a!swissfranc" => {
            if a.is_empty() { return Ok(Value::text("CHF")) }
            if g(0).is_null() { return Ok(Value::Null) }
            let places = int(1, 2).clamp(0, 15);
            let amount = format!("{:.*}", places as usize, round_to(f(0)?, places as i32, f64::round));
            let amount = if g(2).truthy() { amount } else { group_thousands(&amount).replace(',', "'") };
            Value::text(if g(3).truthy() { format!("CHF {amount}") } else { amount })
        }
        "urlwithparameters" => {
            let (keys, values) = (g(1).items(), g(2).items());
            if !values.is_empty() && keys.len() != values.len() { return Err(ExprError::new("Each URL parameter needs a value")) }
            let path = t(0);
            let (base, fragment) = path.split_at(path.find('#').unwrap_or(path.len()));
            let mut url = base.to_owned();
            let mut sep = if base.ends_with(['?', '&']) { "" } else if base.contains('?') { "&" } else { "?" };
            for (i, key) in keys.iter().enumerate() {
                url.push_str(sep);
                url.push_str(&url_encode(&key.to_text()));
                url.push('=');
                if let Some(value) = values.get(i) { url.push_str(&url_encode(&value.to_text())) }
                fits(url.len() + fragment.len())?;
                sep = "&";
            }
            Value::text(url + fragment)
        }
        "left" => map1(&g(0), &|v| Ok(Value::text(sub(&v.to_text(), 0, int(1, 1).max(0) as usize))))?,
        "right" => map1(&g(0), &|v| { let s = v.to_text(); let c = s.chars().count(); Ok(Value::text(sub(&s, c.saturating_sub(int(1, 1).max(0) as usize), c))) })?,
        "mid" => Value::text(sub(&t(0), int(1, 1).max(1) as usize - 1, int(2, 0).max(0) as usize)),
        "replace" => { let s = t(0); let at = int(1, 1).max(1) as usize - 1; Value::text(sub(&s, 0, at) + &t(3) + &sub(&s, at + int(2, 0).max(0) as usize, usize::MAX)) }
        "find" | "search" | "searchb" => { let (x, y) = if n == "find" { (t(0), t(1)) } else { (t(0).to_lowercase(), t(1).to_lowercase()) }; let from = int(2, 1).max(1) as usize - 1; let hay = sub(&y, from, usize::MAX); Value::Int(hay.find(&x).map_or(0, |b| (hay[..b].chars().count() + from + 1) as i64)) }
        "substitute" => {
            let (x, y, occurrence) = (t(1), t(2), int(3, 0));
            map1(&g(0), &|v| {
                let mut text = v.to_text();
                if !x.is_empty() {
                    if occurrence == 0 { fits(text.len().saturating_add(text.matches(&x).count().saturating_mul(y.len())))?; text = text.replace(&x, &y) }
                    else if let Ok(i) = usize::try_from(occurrence.saturating_sub(1)) {
                        if let Some((start, _)) = text.match_indices(&x).nth(i) {
                            text.replace_range(start..start + x.len(), &y);
                        }
                    }
                }
                Ok(Value::text(text))
            })?
        }
        // Each separator is a whole piece of text; a list gives several, any of which splits
        "split" => {
            let s = t(0);
            let mut seps: Vec<String> = g(1).items().iter().map(Value::to_text).filter(|x| !x.is_empty()).collect();
            seps.sort_by_key(|x| std::cmp::Reverse(x.len()));
            if seps.is_empty() { Value::list(vec![g(0)]) } else {
                let (mut out, mut start, mut i) = (vec![], 0, 0);
                while i < s.len() {
                    if let Some(sep) = seps.iter().find(|x| s[i..].starts_with(x.as_str())) {
                        out.push(Value::text(&s[start..i])); i += sep.len(); start = i;
                    } else { i += s[i..].chars().next().map_or(1, char::len_utf8) }
                }
                out.push(Value::text(&s[start..]));
                Value::list(out)
            }
        }
        "exact" => Value::Bool(g(0) == g(1)),
        "like" => map1(&g(0), &|v| { let l = |s: String| s.to_lowercase().chars().collect::<Vec<_>>(); Ok(Value::Bool(like(&l(v.to_text()), &l(t(1))))) })?,
        "rept" => Value::text(repeated(&t(0), int(1, 0).max(0) as usize)?),
        "charat" => { let i = int(1, 0); Value::text(if i < 1 { String::new() } else { sub(&t(0), i as usize - 1, 1) }) }
        // The first letter of every word, leaving the rest as written
        "initcap" => t1(&|s| { let mut start = true; Value::text(s.chars().map(|c| { let r = if start { c.to_uppercase().to_string() } else { c.to_string() }; start = c.is_whitespace(); r }).collect::<String>()) })?,
        "cents" => { if g(0).is_null() { return Ok(Value::Null) } let s = format!("{:.*}", int(1, 2).clamp(0, 15) as usize, round_to(f(0)?, int(1, 2) as i32, f64::round)); Value::text(format!("{}¢", if g(2).truthy() { s } else { group_thousands(&s) })) }
        "tohtml" => t1(&|s| Value::text(s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")))?,
        // "key=value" text and questions ready for extractanswers()
        "insertkeyval" => { let (ks, vs) = (g(0).items(), g(1).items()); let (o, c) = (if a.len() > 2 { t(2) } else { "[".into() }, if a.len() > 3 { t(3) } else { "]".into() });
            let mut s = String::new(); for (i, k) in ks.iter().enumerate() { s += &format!("{o}{}={}{c}", k.to_text(), vs.get(i).map(Value::to_text).unwrap_or_default()); fits(s.len())? } Value::text(s) }
        "keyval" => { let s = t(0); let (sep, end) = (if a.len() > 2 { t(2) } else { "=".into() }, if a.len() > 3 { t(3) } else { "\n".into() });
            map1(&g(1), &|k| { let key = format!("{}{sep}", k.to_text()); Ok(Value::text(if key.is_empty() { "" } else { s.split_once(&key).map_or("", |(_, r)| if end.is_empty() { r } else { r.split(&end).next().unwrap_or("") }) })) })? }
        "insertquestions" => { let mut s = String::new(); for (i, q) in g(0).items().iter().enumerate() { s += &format!("{}. {}\n\n", i + 1, q.to_text()); fits(s.len())? } Value::text(s + "<<<===>>>") }
        // Each answer runs from its question to the next one, or to the closing mark
        "extractanswers" => {
            let (s, qs) = (t(1), g(0).items());
            let ask = |i: usize| qs.get(i).map(|q| format!("{}. {}", i + 1, q.to_text()));
            let mut total = 0;
            Value::list((0..qs.len()).map(|i| { let answer = ask(i).and_then(|q| s.split_once(&q)).map_or("", |(_, r)| {
                let r = ask(i + 1).and_then(|q| r.split_once(&q)).map_or(r, |x| x.0);
                ["<<<###>>>", "<<<===>>>"].iter().fold(r, |r, m| r.split_once(m).map_or(r, |x| x.0)).trim()
            }); total += answer.len(); fits(total)?; Ok(Value::text(answer)) }).collect::<Result<_>>()?)
        }
        "insertkey" => { let (o, c, total) = (t(1), t(2), std::cell::Cell::new(0)); map1(&g(0), &|k| { let s = format!("{o}{}{c}", k.to_text()); total.set(total.get() + s.len()); fits(total.get())?; Ok(Value::text(s)) })? }
        "soundex" => t1(&|s| {
            let code = |c: char| match c { 'B' | 'F' | 'P' | 'V' => '1', 'C' | 'G' | 'J' | 'K' | 'Q' | 'S' | 'X' | 'Z' => '2', 'D' | 'T' => '3', 'L' => '4', 'M' | 'N' => '5', 'R' => '6', _ => '0' };
            let letters: Vec<char> = s.chars().filter(char::is_ascii_alphabetic).map(|c| c.to_ascii_uppercase()).collect();
            let Some(first) = letters.first() else { return Value::text("") };
            let (mut out, mut last) = (first.to_string(), code(*first));
            for c in &letters[1..] { let k = code(*c); if k != '0' && k != last { out.push(k) } if !matches!(c, 'H' | 'W') { last = k } if out.len() == 4 { break } }
            Value::text(format!("{out:0<4}"))
        })?,
        // How many numbers fall in each range. The bins are the ranges' highest values, and one more range takes the rest
        "frequency" => {
            let (data, mut bins) = (g(0).items(), g(1).items().iter().map(num).collect::<Result<Vec<f64>>>()?);
            bins.sort_by(f64::total_cmp);
            let mut found = vec![0; bins.len() + 1];
            for v in data.iter().filter(|v| !v.is_null()) { let x = num(v)?; found[bins.partition_point(|b| *b < x)] += 1 }
            Value::list(found.into_iter().map(Value::Int).collect())
        }
        "padleft" | "padright" => { let (s, w) = (t(0), int(1, 0).clamp(0, 10_000) as usize); let c = if a.len() > 2 { t(2) } else { " ".into() }; let p = repeated(&c, w.saturating_sub(s.chars().count()))?; Value::text(if n == "padleft" { p + &s } else { s + &p }) }
        "char" => Value::text(char::from_u32(int(0, 0) as u32).map(String::from).unwrap_or_default()),
        "code" => Value::list(t(0).chars().map(|c| Value::Int(c as i64)).collect()),
        // Appian counts backspace, tab and new line as printable too
        "strip" => t1(&|s| Value::text(s.chars().filter(|c| !matches!(c, ' '..='~' | '\u{8}' | '\t' | '\n')).collect::<String>()))?,
        "stripwith" => { let w = t(1); Value::text(t(0).chars().filter(|c| !w.contains(*c)).collect::<String>()) }
        "cleanwith" => Value::text(t(0).chars().filter(|c| t(1).contains(*c)).collect::<String>()),
        "striphtml" => Value::text(strip_tags(&t(0))),
        "extract" => { let (s, o, c) = (t(0), t(1), t(2)); let mut v = vec![]; let mut r = s.as_str(); if !o.is_empty() && !c.is_empty() { while let Some(i) = r.find(&o) { r = &r[i + o.len()..]; let Some(j) = r.find(&c) else { break }; v.push(Value::text(&r[..j])); r = &r[j + c.len()..]; } } if v.len() == 1 { v.remove(0) } else { Value::list(v) } }
        "fixed" | "a!fixed" => { if g(0).is_null() { return Ok(Value::Null) } let s = format!("{:.*}", int(1, 2).clamp(0, 15) as usize, round_to(f(0)?, int(1, 2) as i32, f64::round)); Value::text(if g(2).truthy() { s } else { group_thousands(&s) }) }
        "dollar" => { if g(0).is_null() { return Ok(Value::Null) } let s = format!("{:.*}", int(1, 2).clamp(0, 15) as usize, round_to(f(0)?, int(1, 2) as i32, f64::round)); let s = if g(2).truthy() { s } else { group_thousands(&s) }; Value::text(match s.strip_prefix('-') { Some(p) => format!("-${p}"), None => format!("${s}") }) }
        "a!currency" => {
            let (code, x) = (t(0).trim().to_uppercase(), g(1));
            if code.len() != 3 || !code.bytes().all(|b| b.is_ascii_alphabetic()) { return Err(ExprError::new("a!currency() needs a currency code such as \"USD\"")) }
            let choice = |i: usize, name: &str, of: &[&str]| -> Result<String> {
                let v = t(i).trim().to_uppercase();
                if v.is_empty() || of.contains(&v.as_str()) { Ok(v) } else { Err(ExprError::new(format!("{name} must be one of {}", of.join(", ")))) }
            };
            let (format, align) = (choice(4, "format", &["LOCALE", "CODE", "SYMBOL"])?, choice(5, "indicatorAlignment", &["LOCALE", "START", "END"])?);
            let symbol = match code.as_str() { "USD" => "$", "EUR" => "€", "GBP" => "£", "JPY" => "¥", "CNY" => "CN¥", "INR" => "₹", "KRW" => "₩", "CAD" => "CA$", "AUD" => "A$", "MXN" => "MX$", "NZD" => "NZ$", "BRL" => "R$", "ILS" => "₪", "VND" => "₫", "PHP" => "₱", "XXX" => "¤", c => c };
            let mark = if format == "CODE" { code.as_str() } else { symbol };
            if x.is_null() { return Ok(Value::text(mark)) }
            let own = match code.as_str() { "JPY" | "KRW" | "VND" | "CLP" | "ISK" | "UGX" | "XAF" | "XOF" => 0, "BHD" | "KWD" | "OMR" | "JOD" | "TND" | "IQD" => 3, _ => 2 };
            let places = int(2, own);
            if !(-17..=17).contains(&places) { return Err(ExprError::new("decimalPlaces must be from -17 to 17")) }
            let y = round_to(num(&x)?, places as i32, f64::round);
            let s = format!("{:.*}", places.max(0) as usize, y.abs());
            let s = if a.get(3).is_some_and(|v| !v.is_null() && !v.truthy()) { s } else { group_thousands(&s) };
            let sign = if y < 0.0 { "-" } else { "" };
            Value::text(if align == "END" { format!("{sign}{s} {mark}") } else if mark.chars().all(|c| c.is_ascii_alphabetic()) { format!("{sign}{mark} {s}") } else { format!("{sign}{mark}{s}") })
        }
        "topaginginfo" => ctx.apply(&Value::Func(std::sync::Arc::new(Closure::Builtin("a!paginginfo".into()))), a, env)?,
        "text" | "datetext" => map1(&g(0), &|v| Ok(Value::text(if v.is_null() { String::new() } else { display(v, (a.len() >= 2).then(|| t(1)))? })))?,
        "a!todecimal" if !g(1).is_empty() && !matches!(t(1).to_ascii_uppercase().as_str(), "PRECISE" | "FLOATING") =>
            return Err(ExprError::new("Choose PRECISE or FLOATING for decimalType")),
        "value" | "todecimal" | "a!todecimal" => cast("Decimal")?,
        "tointeger" => map1(&g(0), &|v| {
            let x = v.cast("Integer")?;
            if matches!(x, Value::Int(i) if !(-2_147_483_647..=2_147_483_647).contains(&i)) {
                return Err(ExprError::new("tointeger() value out of range"))
            }
            Ok(x)
        })?,
        "tostring" if g(0).is_null() => Value::Null,
        "tostring" | "varchar" => match g(0) {
            Value::List(l) => Value::text(l.iter().map(|v| display(v, None)).collect::<Result<Vec<_>>>()?.join("; ")),
            v => Value::text(display(&v, None)?),
        },
        "touniformstring" => map1(&g(0), &|v| Ok(Value::text(v.to_text())))?,
        "toboolean" => cast("Boolean")?, "todate" | "datevalue" | "userdatevalue" => cast("Date")?, "todatetime" => cast("DateTime")?, "timevalue" | "usertimevalue" => cast("Time")?,
        // Numeric times are fractions of a day. Interval and stored time
        // casts elsewhere use milliseconds.
        "totime" => map1(&g(0), &|v| match v {
            Value::Int(_) => Ok(crate::value::ms_time(0)),
            Value::Dec(d) if d.is_finite() => Ok(crate::value::ms_time((d.fract() * 86_400_000.).round() as i64)),
            v => v.cast("Time"),
        })?,
        "touser" => cast("User")?, "togroup" => cast("Group")?, "todocument" => cast("Document")?, "tofolder" | "toknowledgecenter" | "tocommunity" => cast("Folder")?, "toemailaddress" | "toemailrecipient" => cast("Text")?,
        "cast" => match g(0) {
            Value::Int(id) => {
                let (ty, list) = number_type(id)?;
                if ty == "Map" && !g(1).is_null() && g(1).fields().is_none() { return Err(ExprError::new("Expected a map")) }
                if list { g(1).cast(&format!("{ty}?list"))? } else { g(1).cast(ty)? }
            }
            Value::Obj(o) if o.kind == "type" && Value::encrypted_type(&o.id) => map1(&g(1), &|v| v.cast(&o.id))?,
            Value::Obj(o) if o.kind == "type" && !ctx.host.type_fields(&o.id).is_empty() =>
                map1(&g(1), &|v| if v.fields().is_some() { ctx.cast_field(v, &o.id, 0) } else { Ok(Value::Null) })?,
            Value::Obj(o) if o.kind == "recordType" || o.kind == "type" => {
                let id: std::sync::Arc<str> = std::sync::Arc::from(o.id.as_str());
                map1(&g(1), &|v| Ok(v.fields().map_or(Value::Null, |f| Value::Typed(id.clone(), std::sync::Arc::new(f.clone())))))?
            }
            ty => map1(&g(1), &|v| v.cast(&ty.to_text()))?,
        },
        "displayvalue" if matches!(g(0), Value::List(ref l) if l.is_empty()) => g(3),
        "displayvalue" => {
            let keys = g(1).items();
            let labels = g(2).items();
            map1(&g(0), &|v| Ok(keys.iter().position(|x| same(x, v))
                .and_then(|i| labels.get(i % labels.len().max(1)).cloned()).unwrap_or_else(|| g(3))))?
        }
        "reversestring" => Value::text(t(0).chars().rev().collect::<String>()),
        "hex2base64" | "decodehexstring" => {
            use base64::Engine;
            let hex = t(0);
            if hex.len()%2!=0 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) { return Err(ExprError::new("Invalid hex string")) }
            let bytes:Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i+2],16).unwrap()).collect();
            Value::text(if n=="hex2base64" { base64::engine::general_purpose::STANDARD.encode(bytes) }
                else { String::from_utf8(bytes).map_err(|_| ExprError::new("Expected UTF-8 text"))? })
        }
        "encodebase64string" | "base64encode" | "encodebase64" => {
            use base64::Engine;
            Value::text(base64::engine::general_purpose::STANDARD.encode(t(0)))
        }
        "decodebase64string" | "base64decode" | "decodebase64" => {
            use base64::Engine;
            let bytes = base64::engine::general_purpose::STANDARD.decode(t(0)).map_err(|_| ExprError::new("Invalid Base64"))?;
            Value::text(String::from_utf8(bytes).map_err(|_| ExprError::new("Expected UTF-8 text"))?)
        }
        "sha256" | "sha512" | "hashvalue" => {
            use sha2::{Digest, Sha256, Sha512};
            let algorithm = if n == "hashvalue" { t(1).to_lowercase().replace('-', "") } else { n.into() };
            Value::text(match algorithm.as_str() {
                "" | "sha256" => format!("{:x}", Sha256::digest(t(0))),
                "sha512" => format!("{:x}", Sha512::digest(t(0))),
                _ => return Err(ExprError::new("Choose SHA-256 or SHA-512")),
            })
        }
        // Checks webhook signatures. The key is text; the result is lowercase hex, or Base64 with encoding: "base64"
        "hmacsha256" | "hmacsha512" => {
            use base64::Engine;
            let mac = if n == "hmacsha256" { hmac::<sha2::Sha256>(64, t(1).as_bytes(), t(0).as_bytes()) } else { hmac::<sha2::Sha512>(128, t(1).as_bytes(), t(0).as_bytes()) };
            Value::text(if t(2).eq_ignore_ascii_case("base64") { base64::engine::general_purpose::STANDARD.encode(mac) } else { mac.iter().map(|b| format!("{b:02x}")).collect() })
        }
        "toxml" | "a!toxml" => crate::xml::write(&g(0), g(1).truthy(), &t(2), &t(3))?,
        "tojson" | "a!tojson" => { let mut j = g(0).to_plain_json(); if n == "a!tojson" && g(1).truthy() { prune(&mut j) } Value::text(j.to_string()) }
        "externalize" => {
            let v = g(0);
            if !portable(&v) { return Err(ExprError::new("This type cannot be externalized")) }
            let text = format!("{EXTERNAL}{}", v.to_json());
            fits(text.len())?;
            Value::text(text)
        }
        "internalize" => {
            let source = t(0);
            source.strip_prefix(EXTERNAL).filter(|s| s.len() <= TEXT_LIMIT).and_then(|s| serde_json::from_str(s).ok())
                .and_then(|json| {
                    let v = Value::from_json(&json);
                    (portable(&v) && v.check_nesting().is_ok() && v.to_json() == json).then_some(v)
                }).unwrap_or_else(|| g(1))
        }
        "fromjson" | "a!fromjson" => Value::from_json(&serde_json::from_str(&t(0)).map_err(|e| ExprError::new(format!("This isn't valid JSON: {e}")))?),
        "urlencode" => Value::text(url_encode(&t(0))),
        "urldecode" => Value::text(url_decode(&t(0))),

        "now" => Value::DateTime(ctx.host.now()), "today" => Value::Date(crate::zone::wall(ctx.host.now(), zone()?)?.date()),
        "date" | "userdate" => calendar_date(int(0, 0), int(1, 1), int(2, 1))?.map_or(Value::Null, Value::Date),
        // Hours, minutes and seconds past the end of the clock go round it, and the day stays
        "datetime" | "userdatetime" => calendar_date(int(0, 0), int(1, 1), int(2, 1))?.and_then(|d| {
            let part = |i: usize, unit: i64| int(i, 0).rem_euclid(86_400_000 / unit) * unit;
            let Value::Time(t) = ms_time(part(3, 3_600_000) + part(4, 60_000) + part(5, 1000) + part(6, 1)) else { return None };
            Some(d.and_time(t))
        }).map_or(Value::Null, Value::DateTime),
        "time" => {
            // Each part wraps around the day by itself, so huge numbers can't overflow the sum
            let day = |n: i64, unit: i64| n.rem_euclid(86_400_000 / unit) * unit;
            ms_time(day(int(0, 0), 3_600_000) + day(int(1, 0), 60_000) + day(int(2, 0), 1000) + day(int(3, 0), 1))
        }
        "day" => map1(&g(0), &|v| Ok(match v {
            Value::Interval(ms) => Value::Int(ms / crate::interval::DAY),
            _ => v.datetime().map_or(Value::Null, |d| Value::Int(d.day() as i64)),
        }))?,
        "month" => d1(&|d| Value::Int(d.month() as i64))?, "year" => d1(&|d| Value::Int(d.year() as i64))?,
        "hour" | "minute" | "second" | "milli" => map1(&g(0), &|v| {
            if let Value::Interval(ms) = v {
                return Ok(Value::Int(match n { "hour" => ms / 3_600_000 % 24, "minute" => ms / 60_000 % 60, "second" => ms / 1000 % 60, _ => ms % 1000 }))
            }
            let time = match v { Value::Time(t) => Some(*t), _ => v.datetime().map(|d| d.time()) };
            Ok(time.map_or(Value::Null, |t| Value::Int(match n { "hour" => t.hour(), "minute" => t.minute(), "second" => t.second(), _ => t.nanosecond() / 1_000_000 } as i64)))
        })?,
        "weekday" => { let k = int(1, 1); d1(&|d| { let w = weekday(d.date()) as i64; Value::Int(match k { 2 => (w + 5) % 7 + 1, 3 => (w + 5) % 7, _ => w }) })? }
        "weeknum" | "isoweeknum" => {
            let mode = int(1, 1);
            d1(&|d| {
                if n == "isoweeknum" || !user_week && mode == 21 { return Value::Int(d.iso_week().week() as i64) }
                let jan = d.with_ordinal(1).unwrap().weekday();
                let offset = if user_week {
                    (jan.num_days_from_sunday() + 8 - mode.clamp(1,7) as u32) % 7
                } else if mode == 2 { jan.num_days_from_monday() } else { jan.num_days_from_sunday() };
                Value::Int(((d.ordinal0() + offset) / 7 + 1) as i64)
            })?
        }
        "dayofyear" => d1(&|d| Value::Int(d.ordinal() as i64))?,
        "daysinmonth" => Value::Int(days_in_month(int(1, 2000) as i32, int(0, 1).clamp(1, 12) as u32) as i64),
        "isleapyear" => Value::Bool(NaiveDate::from_ymd_opt(int(0, 2001) as i32, 2, 29).is_some()),
        "edate" => add_months(need_date(0)?, int(1, 0)).map_or(Value::Null, Value::Date),
        "eomonth" => add_months(need_date(0)?, int(1, 0)).map_or(Value::Null, |d| Value::Date(d.with_day(days_in_month(d.year(), d.month())).unwrap())),
        "calisworkday" | "calisworktime" | "caladddays" | "caladdhours" | "calworkdays" | "calworkhours" =>
            ctx.host.calendar(g(if n.starts_with("calis") { 1 } else { 2 }).to_text().trim())?.eval(n, &g(0), &g(1))?,
        "networkdays" => { let (x, y) = (need_date(0)?, need_date(1)?); let h: Vec<_> = g(2).items().iter().filter_map(|v| v.date()).collect(); let (lo, hi, s) = if x <= y { (x, y, 1) } else { (y, x, -1) }; Value::Int(s * lo.iter_days().take_while(|d| *d <= hi).take(1_000_000).filter(|d| !matches!(weekday(*d), 1 | 7) && !h.contains(d)).count() as i64) }
        "workday" => { let mut d = need_date(0)?; let h: Vec<_> = g(2).items().iter().filter_map(|v| v.date()).collect(); let mut k = int(1, 0).clamp(-100_000, 100_000); while k != 0 { d = days_after(d, k.signum())?; if !matches!(weekday(d), 1 | 7) && !h.contains(&d) { k -= k.signum() } } Value::Date(d) }
        "days360" => { let (x, y) = (need_date(0)?, need_date(1)?); Value::Int((y.year() - x.year()) as i64 * 360 + (y.month() as i64 - x.month() as i64) * 30 + y.day().min(30) as i64 - x.day().min(30) as i64) }
        "yearfrac" => Value::Dec((need_date(1)? - need_date(0)?).num_days().abs() as f64 / 365.0),
        "lastndays" => { let x = crate::zone::wall(ctx.host.now(), zone()?)?.date(); let d = need_date(1).unwrap_or(x); Value::Bool(d <= x && (x - d).num_days() <= int(0, 0)) }
        "intervalds" => crate::interval::milliseconds(((f(0)? * 60.0 + f(1)?) * 60.0 + f(2)?) * 1000.0)?,
        "tointervalds" => map1(&g(0), &crate::interval::convert)?,
        "a!isbetween" => {
            let (v, hi, lo) = (g(0), g(1), g(2));
            let all = [&v, &hi, &lo];
            let valid = all.iter().all(|x| matches!(x, Value::Int(_) | Value::Dec(_))) ||
                all.iter().all(|x| matches!(x, Value::Date(_) | Value::DateTime(_)));
            Value::Bool(valid && compare(&lo, &v) == Some(Ordering::Less) && compare(&v, &hi) == Some(Ordering::Less))
        }
        "a!isphonenumber" | "a!formatphonenumber" => {
            let input = t(0);
            let digits = phone(&input, &g(1));
            if n == "a!isphonenumber" { Value::Bool(digits.is_some()) }
            else if let Some(d) = digits {
                let grouped = format!("{}-{}-{}", &d[..3], &d[3..6], &d[6..]);
                Value::text(match t(2).to_ascii_uppercase().as_str() {
                    "" | "E164" => format!("+1{d}"),
                    "NATIONAL" => format!("({}) {}", &d[..3], &grouped[4..]),
                    "INTERNATIONAL" => format!("+1 {grouped}"),
                    "RFC3966" => format!("tel:+1-{grouped}"),
                    _ => return Err(ExprError::new("Choose E164, NATIONAL, INTERNATIONAL or RFC3966")),
                })
            } else { g(0) }
        }
        "isindaylightsavingtime" => {
            let z = if g(1).is_empty() { zone()? } else { crate::zone::parse(&t(1))? };
            map1(&g(0), &|v| {
                let Some(dt) = v.datetime() else { return Ok(Value::Null) };
                let instant = if matches!(v, Value::Date(_)) { crate::zone::utc_lenient(dt, z)? } else { dt };
                Ok(Value::Bool(crate::zone::minutes(instant, z, true) != crate::zone::minutes(instant, z, false)))
            })?
        }
        "timezoneid" | "usertimezone" => Value::text(ctx.host.zone()),
        "timezone" => Value::Int(crate::zone::minutes(ctx.host.now(), zone()?, true)),
        "gmt" | "local" | "offsetfromgmt" => {
            let fixed = crate::zone::fixed(&t(1));
            let z = if fixed.is_some() || g(1).is_empty() { zone()? } else { crate::zone::parse(&t(1))? };
            map1(&g(0), &|v| {
                if v.is_empty() { return Ok(Value::Null) }
                let dt = v.datetime().ok_or_else(|| ExprError::new("Expected a date and time"))?;
                if let Some(minutes) = fixed {
                    if n == "offsetfromgmt" { return Ok(Value::Int(minutes)) }
                    let shift = if n == "gmt" { -minutes } else { minutes };
                    return dt.checked_add_signed(chrono::Duration::minutes(shift)).map(Value::DateTime)
                        .ok_or_else(|| ExprError::new("Date outside supported range"))
                }
                Ok(match n {
                    "gmt" => Value::DateTime(crate::zone::utc(dt, z)?),
                    "local" => Value::DateTime(crate::zone::wall(dt, z)?),
                    _ => Value::Int(crate::zone::minutes(dt, z, false)),
                })
            })?
        }
        "a!adddatetime" | "a!subtractdatetime" => {
            let k = |i| if n == "a!adddatetime" { int(i, 0) } else { int(i, 0).saturating_neg() };
            let d = g(0).datetime().ok_or_else(|| ExprError::new("A start date and time is required"))?;
            if g(7).truthy() {
                if k(1) != 0 || k(2) != 0 { return Err(ExprError::new("useProcessCalendar doesn't support years or months here")) }
                if (3..=6).any(|i| k(i) < 0) { return Err(ExprError::new("useProcessCalendar needs nonnegative increments")) }
                let calendar = ctx.host.calendar(&t(8))?;
                // Work in the calendar's zone. Start outside working hours at
                // the next opening, then add whole working days before hours.
                let start = calendar.eval("caladddays", &Value::DateTime(d), &Value::Int(k(3)))?;
                let seconds = (k(4) as f64 * 60.0 + k(5) as f64) * 60.0 + k(6) as f64;
                let result = calendar.eval("caladdhours", &start, &Value::Dec(seconds / 3600.0))?;
                if result.datetime().is_some_and(|end| end.year() > 9999 || Some(end) > d.checked_add_months(chrono::Months::new(1200))) {
                    return Err(ExprError::new("useProcessCalendar can add at most 100 years"))
                }
                return Ok(result)
            }
            if !g(8).is_empty() { return Err(ExprError::new("Set useProcessCalendar to true to use processCalendarName")) }
            let day = add_months(d.date(), k(1).saturating_mul(12).saturating_add(k(2))).ok_or_else(|| ExprError::new("That date is out of range"))?;
            let seconds = ((k(3) as f64 * 24.0 + k(4) as f64) * 60.0 + k(5) as f64) * 60.0 + k(6) as f64;
            Value::DateTime(ms_after(day.and_time(d.time()), seconds * 1000.0)?)
        }

        "sum" => n2v(nums().iter().sum()), "product" => n2v(nums().iter().product()), "sumsq" => n2v(nums().iter().map(|x| x * x).sum()),
        "average" => { let v = nums(); if v.is_empty() { Value::Dec(0.0) } else { Value::Dec(v.iter().sum::<f64>() / v.len() as f64) } }
        "max" | "min" => { let want = if n == "max" { Ordering::Greater } else { Ordering::Less }; a.iter().flat_map(|v| v.items()).filter(|v| !v.is_null()).reduce(|x, y| if compare(&y, &x) == Some(want) { y } else { x }).unwrap_or(Value::Null) }
        "median" => { let mut v = nums(); v.sort_by(f64::total_cmp); let k = v.len(); if k == 0 { Value::Null } else if k % 2 == 1 { Value::Dec(v[k / 2]) } else { Value::Dec((v[k / 2 - 1] + v[k / 2]) / 2.0) } }
        "mode" => { let v = nums(); v.iter().copied().max_by_key(|x| (v.iter().filter(|y| *y == x).count(), std::cmp::Reverse(v.iter().position(|y| y == x)))).map_or(Value::Null, n2v) }
        "stdev" | "var" | "stdevp" | "varp" => { let v = nums(); let k = v.len() as f64; let m = v.iter().sum::<f64>() / k; let s = v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / if n.ends_with('p') { k } else { k - 1.0 }; Value::Dec(if n.starts_with("st") { s.sqrt() } else { s }) }
        // Linear between the nearest values, counting from the lowest as 0 and the highest as 1
        "percentile" | "quartile" => {
            let mut v = g(0).items().iter().filter_map(|x| if x.is_null() { None } else { x.num() }).filter(|x| !x.is_nan()).collect::<Vec<f64>>();
            let k = if n == "quartile" { f(1)?.trunc() / 4.0 } else { f(1)? };
            if v.is_empty() { return Err(ExprError::new(format!("{n} needs at least one number"))) }
            if !(0.0..=1.0).contains(&k) { return Err(ExprError::new(if n == "quartile" { "quartile needs a quarter from 0 to 4".to_string() } else { "percentile needs a fraction from 0 to 1".to_string() })) }
            v.sort_by(f64::total_cmp);
            let at = k * (v.len() - 1) as f64;
            let (lo, hi) = (at.floor() as usize, at.ceil() as usize);
            Value::Dec(v[lo] + (v[hi] - v[lo]) * (at - lo as f64))
        }
        "rank" => { let x = f(0)?; Value::Int(g(1).items().iter().filter_map(|v| v.num()).filter(|y| if g(2).truthy() { *y < x } else { *y > x }).count() as i64 + 1) }
        "harmean" => { let v = nums(); Value::Dec(v.len() as f64 / v.iter().map(|x| 1.0 / x).sum::<f64>()) }
        "geomean" => { let v = nums(); Value::Dec(v.iter().product::<f64>().powf(1.0 / v.len() as f64)) }
        "abs" => map1(&g(0), &|v| Ok(match v { Value::Int(i) => i.checked_abs().map_or(Value::Dec(i.unsigned_abs() as f64), Value::Int), Value::Null => Value::Null, v => Value::Dec(num(v)?.abs()) }))?,
        "int" => map1(&g(0), &|v| Ok(if v.is_null() { Value::Null } else { Value::Int(num(v)?.floor() as i64) }))?,
        "trunc" | "round" | "roundup" | "rounddown" | "a!roundup" | "a!rounddown" => {
            let p = int(1, if n.starts_with("a!") { 2 } else { 0 }).clamp(-15, 15) as i32;
            let r: fn(f64) -> f64 = match n { "round" => f64::round, "roundup" | "a!roundup" => |x| if x < 0.0 { x.floor() } else { x.ceil() }, _ => f64::trunc };
            map1(&g(0), &|v| Ok(match v { Value::Null => Value::Null, Value::Int(_) if p >= 0 => v.clone(), v => Value::Dec(round_to(num(v)?, p, r)) }))?
        }
        // Exactly halfway goes to the even digit
        "a!round" => {
            let p = int(1, 2).clamp(-15, 15) as i32;
            let even = |x: f64| { let (whole, part) = (x.floor(), x - x.floor()); if (part - 0.5).abs() < 1e-9 { if whole % 2.0 == 0.0 { whole } else { whole + 1.0 } } else { x.round() } };
            map1(&g(0), &|v| Ok(match v { Value::Null => Value::Null, Value::Int(_) if p >= 0 => v.clone(), v => Value::Dec(round_to(num(v)?, p, even)) }))?
        }
        "ceiling" | "floor" | "mround" => { let s = if g(1).is_null() { 1.0 } else { f(1)? }; m1(&|x| { let q = x / s; (match n { "ceiling" => q.ceil(), "floor" => q.floor(), _ => q.round() }) * s })? }
        "even" => m1(&|x| (x.abs() / 2.0).ceil() * 2.0 * x.signum())?, "odd" => m1(&|x| { let y = x.abs().ceil(); (if y % 2.0 == 1.0 { y } else { y + 1.0 }) * if x < 0.0 { -1.0 } else { 1.0 } })?,
        "mod" => { let (x, y) = (g(0), g(1)); let k = |x: &Value, y: &Value| -> Result<Value> { if x.is_null() || y.is_null() { return Ok(Value::Null) } let (p, q) = (num(x)?, num(y)?); if q == 0.0 { return Err(ExprError::new("mod() can't divide by zero")) } let r = p - q * (p / q).floor(); Ok(if matches!((x, y), (Value::Int(_), Value::Int(_))) { Value::Int(r as i64) } else { Value::Dec(r) }) }; map1(&x, &|x| k(x, &y))? }
        "quotient" => { let d = f(1)?; if d == 0.0 { return Err(ExprError::new("Can't divide by zero")) } Value::Int((f(0)? / d).trunc() as i64) }
        "sign" => map1(&g(0), &|v| Ok(Value::Int(num(v)?.partial_cmp(&0.0).map_or(0, |o| o as i64))))?,
        "sqrt" => m1(&f64::sqrt)?, "exp" => m1(&f64::exp)?, "ln" => m1(&f64::ln)?, "power" | "a!power" => binary("^", &g(0), &g(1))?,
        "log" => { let b = if g(1).is_null() { 10.0 } else { f(1)? }; m1(&|x| x.log(b))? }
        "sin" => m1(&f64::sin)?, "cos" => m1(&f64::cos)?, "tan" => m1(&f64::tan)?, "asin" => m1(&f64::asin)?, "acos" => m1(&f64::acos)?, "atan" => m1(&f64::atan)?, "sinh" => m1(&f64::sinh)?, "cosh" => m1(&f64::cosh)?, "tanh" => m1(&f64::tanh)?, "asinh" => m1(&f64::asinh)?, "acosh" => m1(&f64::acosh)?, "atanh" => m1(&f64::atanh)?,
        "avedev" => { let v = nums(); if v.is_empty() { Value::Null } else { let k = v.len() as f64; let m = v.iter().sum::<f64>() / k; Value::Dec(v.iter().map(|x| (x - m).abs()).sum::<f64>() / k) } } "radians" => m1(&f64::to_radians)?, "degrees" => m1(&f64::to_degrees)?,
        "pi" => Value::Dec(std::f64::consts::PI), "e" => Value::Dec(std::f64::consts::E),
        "fact" => map1(&g(0), &|v| {
            let x = num(v)?;
            if !(0.0..=170.0).contains(&x) { return Err(ExprError::new("fact() needs a number from 0 to 170")) }
            Ok(Value::Dec((1..=x as i64).map(|x| x as f64).product()))
        })?,
        "combin" => { let (p, q) = (int(0, 0), int(1, 0)); if q < 0 || q > p { return Ok(Value::Dec(0.0)) } let q = q.min(p - q); if q > 1_000_000 { return Err(ExprError::new("combin() takes at most 1,000,000 chosen items")) } ctx.charge(q as u64)?; Value::Dec((0..q).fold(1.0, |r, i| r * (p - i) as f64 / (i + 1) as f64).round()) }
        "rand" | "a!rand" => {
            let count = int(0, 1);
            if n == "a!rand" && count > 1_000_000 { return Err(ExprError::new("a!rand() returns at most 1,000,000 numbers")) }
            let one = || { use std::hash::{BuildHasher, Hasher}; let h = std::collections::hash_map::RandomState::new().build_hasher().finish(); Value::Dec((h >> 11) as f64 / (1u64 << 53) as f64) }; if a.is_empty() { one() } else { Value::list((0..count.clamp(0, if n == "a!rand" { 1_000_000 } else { 100_000 })).map(|_| one()).collect()) } }
        "bin2dec" => radix(2, 10)?, "bin2hex" => radix(2, 16)?, "bin2oct" => radix(2, 8)?, "dec2bin" => radix(10, 2)?, "dec2hex" => radix(10, 16)?, "dec2oct" => radix(10, 8)?,
        "hex2bin" => radix(16, 2)?, "hex2dec" => radix(16, 10)?, "hex2oct" => radix(16, 8)?, "oct2bin" => radix(8, 2)?, "oct2dec" => radix(8, 10)?, "oct2hex" => radix(8, 16)?,

        "a!translationtext" => {
            let set = g(0);
            if a.len() == 1 { set }
            else {
                let values = if matches!(set, Value::Map(_)) { Some(set) } else { ctx.host.name_ref("translation", &t(0)) };
                values.and_then(|m| m.field(&t(1)).cloned()).ok_or_else(|| ExprError::new("Unknown translation string"))?
            }
        }
        "loggedinuser" => Value::obj("user", ctx.host.user()),
        "todatasubset" => {
            let mut l = g(0).items(); let p = g(1);
            let (s, b) = (p.field("startIndex").and_then(|v| v.int()).unwrap_or(1).max(1), p.field("batchSize").and_then(|v| v.int()).unwrap_or(-1));
            let total = l.len() as i64;
            let sorts = p.field("sort").map(Value::items).unwrap_or_default();
            ctx.charge((sorts.len() as u64).saturating_mul(l.len() as u64))?;
            let mut keys = vec![];
            for sort in sorts {
                let path = match sort.field("field") {
                    Some(Value::Obj(o)) if o.kind == "recordField" => ctx.host.field_path(&o.id).ok_or_else(|| ExprError::new("Unknown sort field"))?,
                    Some(v) => vec![v.to_text()],
                    None => continue,
                };
                keys.push((path, sort.field("ascending").is_some_and(Value::truthy)));
            }
            if !keys.is_empty() {
                l.sort_by(|x, y| {
                    for (path, asc) in &keys {
                        let field = |v: &Value| path.iter().fold(v.clone(), |row, k| soft_field(&row, k));
                        let order = crate::value::order(&field(x), &field(y));
                        if !order.is_eq() { return if *asc { order } else { order.reverse() } }
                    }
                    Ordering::Equal
                });
            }
            let rows: Vec<_> = l.into_iter().skip(s as usize - 1).take(if b < 0 { usize::MAX } else { b as usize }).collect();
            crate::eval::subset(crate::QueryResult { columns: vec![], rows, total, start: s, batch: b, ids: vec![], sort: p.field("sort").cloned().unwrap_or(Value::Null) })
        }
        "a!rtd_getdefaultsummaryviewname" => Value::text("Summary"),
        "validateemailaddress" => map1(&g(0), &|v| Ok(Value::Bool(valid_email(&v.to_text()))))?,
        "regexmatch" | "regexfirstmatch" | "regexallmatches" | "regexsplit" | "regexreplacefirst" | "regexreplaceall" => {
            let text = t(1);
            fits(text.len())?;
            let replace = matches!(n, "regexreplacefirst" | "regexreplaceall");
            let r = regex(&g(0), &g(if replace { 3 } else { 2 }))?;
            if !replace { ctx.charge(REGEX_SEARCH_STEPS)? }
            match n {
                "regexmatch" => Value::Bool(r.is_match(&text).map_err(regex_err)?),
                "regexfirstmatch" => Value::text(r.find(&text).map_err(regex_err)?.map_or("", |m| m.as_str())),
                "regexallmatches" | "regexsplit" => {
                    // Matches and split fields are disjoint slices of the checked input.
                    let split = n == "regexsplit";
                    let mut fields = vec![];
                    let mut last = 0;
                    for m in r.find_iter(&text) {
                        let m = m.map_err(regex_err)?;
                        ctx.charge(REGEX_SEARCH_STEPS)?;
                        if split && m.end() == 0 { continue }
                        if split && fields.len() >= 100_000 { return Err(ExprError::new("Too many split fields")) }
                        fields.push(Value::text(if split { &text[last..m.start()] } else { m.as_str() }));
                        last = m.end();
                    }
                    if split { fields.push(Value::text(&text[last..])) }
                    Value::list(fields)
                }
                _ => Value::text(regex_replace(ctx, &r, &text, &t(2), n == "regexreplacefirst")?),
            }
        }
        "a!userrecordfilterlist" => {
            let option = |label: &str, active: bool| serde_json::json!({
                "#t":"recordFilterListOption", "id":label, "name":label,
                "filter":{"#t":"queryFilter","field":"active","operator":"=","value":active}
            });
            Value::from_json(&serde_json::json!([{
                "#t":"recordFilterList", "name":"Status", "defaultOption":"Active", "isVisible":true,
                "options":[option("Active",true), option("Inactive",false)]
            }]))
        }
        "a!torecordidentifier" => map1(&g(1), &|id| Ok(Value::map([
            ("recordType".into(), g(0)), ("identifier".into(), id.clone())
        ].into_iter().collect())))?,
        _ => {
            if let Some(r) = ctx.host.system(n, &a) { return r }
            if let Some(s) = n.strip_prefix("a!") {
                if !ctx.saving.get() { return Err(ExprError::new(if s.starts_with("query") { format!("a!{s}() isn't supported yet") } else { format!("a!{s}() isn't supported here. Functions that change data only run when something is saved") })) }
                if !a.is_empty() && matches!(s, "startprocess" | "createknowledgecenter" | "editgroup" | "deletegroup" | "addadminstogroup" | "removegroupadmins" | "exportprocessreporttoexcel" | "exportprocessreporttocsv" | "writetomultipledatastoreentities"
                    | "exportdatastoreentitytoexcel" | "exportdatastoreentitytocsv" | "accepttask" | "reassigntask" | "deletefromdatastoreentities") {
                    return Err(ExprError::new(format!("Use named inputs for {n}()")))
                }
                return service(ctx, s, named, env);
            }
            // A plug-in Papillon can't run may have a stand-in rule. Inputs go in order, or by name.
            if let Some(id) = ctx.host.plugin_rule(n) {
                let r = ctx.host.rule_by_id(&id).ok_or_else(|| ExprError::new(format!("The stand-in for {n}() no longer exists")))?;
                let mut args = a;
                for (k, v) in named { let i = r.params.iter().position(|p| p.0.eq_ignore_ascii_case(&k)).ok_or_else(|| ExprError::new(format!("{} has no input named {k}", r.name)))?; while args.len() <= i { args.push(Value::Null) } args[i] = v }
                if args.len() > r.params.len() { return Err(ExprError::new(format!("{n}() was given {} inputs, but its stand-in {} takes {}", args.len(), r.name, r.params.len()))) }
                return ctx.apply(&Value::Func(std::sync::Arc::new(Closure::Rule(id))), args, env);
            }
            return Err(ExprError::new(format!("There is no function named {n}")));
        }
    })
}

// The public contract is a round trip, not a published wire format.
// Keep it separate from saved screen state. In particular, never accept
// encrypted values, expression closures or private type markers from text.
const EXTERNAL: &str = "papillon:1:";
fn portable(v: &Value) -> bool {
    // Check before building a JSON tree. Repeated values may share a
    // single string or sublist in memory, but each copy will be encoded.
    fn visit(v: &Value, left: &mut usize) -> bool {
        let mut take = |size| match left.checked_sub(size) {
            Some(n) => { *left = n; true }
            None => false,
        };
        if !take(8) { return false }
        match v {
            Value::Encrypted(_) | Value::Typed(..) | Value::Func(_) | Value::Interval(_) => false,
            Value::Text(s) => take(s.len()),
            Value::Obj(o) => matches!(o.kind.as_str(), "user" | "group" | "folder" | "document") && take(o.id.len()),
            Value::Map(m) => m.keys().all(|k| !k.starts_with(['$', '#']) && take(k.len())) && m.values().all(|x| visit(x, left)),
            Value::List(l) => l.iter().all(|x| visit(x, left)),
            _ => true,
        }
    }
    let mut budget = TEXT_LIMIT;
    visit(v, &mut budget)
}

/// Runs a smart service, then whichever of onSuccess and onError applies.
pub(crate) fn service(ctx: &Ctx, name: &str, named: Fields, env: &Env) -> Result<Value> {
    let hook = |k: &str| named.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).and_then(|(_, v)| if let Value::Func(c) = v { if let Closure::Lazy(e, en) = &**c { return Some((e.clone(), en.clone())) } None } else { None });
    let args: Fields = named.iter().filter(|(k, _)| !["onSuccess", "onError", "onIncomplete"].iter().any(|h| k.eq_ignore_ascii_case(h))).map(|(k, v)| (k.clone(), v.clone())).collect();
    let _ = env;
    match ctx.host.service(name, &args) {
        Ok(v) => {
            // A process always runs until something makes it wait. Whoever asked for that hears when it did wait
            let asked = args.iter().any(|(k, v)| k.eq_ignore_ascii_case("isSynchronous") && v.truthy());
            let waits = asked && v.field("processInfo").is_some_and(|p| p.field("pv").is_none_or(Value::is_null));
            if let Some((e, en)) = hook(if waits { "onIncomplete" } else { "onSuccess" }) { let en = en.child(""); if let Some(f) = v.fields() { for (k, x) in f { en.set("fv", k, x.clone()) } } if returns_value(&e) { return ctx.eval(&e, &en) } ctx.exec_saves(&e, &en, &v)? } Ok(v) }
        Err(x) => { if let Some((e, en)) = hook("onError") { let en = en.child(""); en.set("fv", "errorMessage", Value::text(&x.message)); en.set("fv", "error", Value::map([("message".to_string(), Value::text(&x.message))].into_iter().collect())); if returns_value(&e) { return ctx.eval(&e, &en) } ctx.exec_saves(&e, &en, &Value::Null)?; return Ok(Value::Null) } Err(x) }
    }
}
/// In a Web API, onSuccess produces the response instead of saving.
pub(crate) fn returns_value(e: &crate::Expr) -> bool {
    use crate::ExprKind::*;
    if let Call(c, _) = &e.kind { match &c.kind { Name(d, n) => d == "a" && n.eq_ignore_ascii_case("httpResponse"), Ref(id) => crate::eval::sysrule(id) == Some("httpResponse"), _ => false } } else { false }
}
fn prune(j: &mut serde_json::Value) {
    use serde_json::Value as J;
    match j {
        J::Object(o) => { for v in o.values_mut() { prune(v) } o.retain(|_, v| !(v.is_null() || v.as_str() == Some("") || v.as_array().is_some_and(|a| a.is_empty()))) }
        J::Array(a) => a.iter_mut().for_each(prune),
        _ => {}
    }
}

// US and Canada share the +1 numbering plan. No area-code directory.
fn phone(input: &str, countries: &Value) -> Option<String> {
    let s = input.trim();
    if countries.is_empty() {
        if !s.starts_with("+1") { return None }
    } else if !countries.items().iter().any(|c| matches!(c.to_text().to_ascii_uppercase().as_str(), "US" | "CA")) { return None }
    let digits = s.strip_prefix("+1").unwrap_or(s).replace([' ', '(', ')', '.', '-'], "");
    let d = digits.as_bytes();
    (d.len() == 10 && d.iter().all(u8::is_ascii_digit) && d[0] >= b'2' && d[3] >= b'2').then_some(digits)
}

/// The address part before @ and a domain with a dot, without spaces or a second @.
fn valid_email(s: &str) -> bool {
    let Some((local, domain)) = s.trim().split_once('@') else { return false };
    let ok = |c: char| !c.is_whitespace() && !"@,;:<>()[]\\\"".contains(c);
    !local.is_empty() && local.len() <= 64 && domain.len() <= 253 && local.chars().all(ok) && domain.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '.')
        && domain.contains('.') && !domain.starts_with(['.', '-']) && !domain.ends_with(['.', '-']) && !domain.contains("..") && !local.starts_with('.') && !local.ends_with('.') && !local.contains("..")
}
/// Compiles a pattern with optional flags (i, m, s, x, or true for ignoring case).
/// Patterns come from applications, so backtracking is capped instead of running away.
fn regex(p: &Value, flags: &Value) -> Result<fancy_regex::Regex> {
    let f = match flags { Value::Bool(true) => "i".to_string(), Value::Bool(false) => String::new(), v => v.to_text().to_lowercase() };
    if let Some(c) = f.chars().find(|c| !"imsx".contains(*c)) { return Err(ExprError::new(format!("Unknown regular expression flag “{c}”. Use i, m, s or x"))) }
    let pat = if f.is_empty() { p.to_text() } else { format!("(?{f}){}", p.to_text()) };
    fancy_regex::RegexBuilder::new(&pat).backtrack_limit(200_000).delegate_size_limit(1 << 20).build().map_err(|e| ExprError::new(format!("This regular expression can't be read: {e}")))
}
fn regex_err(e: fancy_regex::Error) -> ExprError { ExprError::new(format!("The regular expression gave up: {e}")) }
/// Each search may backtrack up to its own limit, so every search also counts
/// against the expression's step budget: about 100,000 searches in all.
const REGEX_SEARCH_STEPS: u64 = 200;
/// Replaces the first or all matches, with $1 or ${name} for groups. Errors instead of panicking when a pattern gives up.
fn regex_replace(ctx: &Ctx, r: &fancy_regex::Regex, t: &str, with: &str, first: bool) -> Result<String> {
    // A single expansion can repeat a large capture many times. Stop before
    // copying the first piece that would cross the limit.
    struct Output(Vec<u8>);
    impl std::io::Write for Output {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if bytes.len() > TEXT_LIMIT - self.0.len() { return Err(std::io::Error::other(TEXT_ERROR)) }
            self.0.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
    }
    fits(with.len())?;
    let (mut out, mut last) = (Output(vec![]), 0);
    ctx.charge(REGEX_SEARCH_STEPS)?;
    for c in r.captures_iter(t) {
        let c = c.map_err(regex_err)?;
        ctx.charge(REGEX_SEARCH_STEPS)?;
        let m = c.get(0).expect("group 0 always matches");
        fits(out.0.len() + m.start() - last)?;
        out.0.extend_from_slice(&t.as_bytes()[last..m.start()]);
        fancy_regex::Expander::default().write_expansion(&mut out, with, &c).map_err(|_| ExprError::new(TEXT_ERROR))?;
        last = m.end();
        if first { break }
    }
    fits(out.0.len() + t.len() - last)?;
    out.0.extend_from_slice(&t.as_bytes()[last..]);
    Ok(String::from_utf8(out.0).expect("only UTF-8 text and captures"))
}

/// HMAC (RFC 2104) over a SHA-2 digest with the given block size.
fn hmac<D: sha2::Digest>(block: usize, key: &[u8], msg: &[u8]) -> Vec<u8> {
    let mut k = if key.len() > block { D::digest(key).to_vec() } else { key.to_vec() };
    k.resize(block, 0);
    let pad = |x: u8| k.iter().map(|b| b ^ x).collect::<Vec<u8>>();
    let mut inner = D::new(); inner.update(pad(0x36)); inner.update(msg);
    let mut outer = D::new(); outer.update(pad(0x5c)); outer.update(inner.finalize());
    outer.finalize().to_vec()
}
#[cfg(test)] mod hmac_tests {
    #[test] fn rfc4231_case_2() {
        let hex = |v: Vec<u8>| v.iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(hex(super::hmac::<sha2::Sha256>(64, b"Jefe", b"what do ya want for nothing?")), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
        assert_eq!(hex(super::hmac::<sha2::Sha512>(128, b"Jefe", b"what do ya want for nothing?")), "164b7a7bfcf819e2e395fbe73b56e0a387bd64222e831fd610270cd7ea2505549758bf75c05a994a6d034f65f8f0e6fdcaeab1a34d4a6b4b636e070a38bce737");
    }
}

#[cfg(test)]
mod helpers {
    use crate::{Ctx, Env, NullHost, Value};
    fn run(s: &str) -> Value { Ctx::new(&NullHost).run(s, &Env::root()).unwrap() }

    #[test]
    fn documented_arguments_bind() {
        // The server test exercises dispatch, including saves. Also check the
        // actual bindings: passing null to an ignored parameter can look fine.
        let docs = include_str!("../../../web/docs.js").split_once("const T = `").unwrap().1.split('`').next().unwrap();
        let mut missing = vec![];
        for line in docs.trim().lines() {
            let mut fields = line.split('|');
            let name = fields.next().unwrap().to_ascii_lowercase();
            let group = fields.next().unwrap();
            let params = fields.next().unwrap();
            if params == "-" || group == "Saving" { continue }
            let n = super::canonical_name(&name);
            let short = n.strip_prefix("a!").unwrap_or(n);
            let special: &[&str] = match n {
                "a!map" => &["name: value"],
                "if" => &["condition","valueIfTrue","valueIfFalse"],
                "and" | "or" => &["value1","value2"],
                "choose" => &["key","choice1","choice2"],
                "a!foreach" => &["items","expression"],
                "a!localvariables" => &["local!name","expression"],
                "a!refreshvariable" => &["value","refreshAlways","refreshInterval","refreshOnVarChange","refreshAfter"],
                "a!customfielddefaultvalue" => &["value","default"],
                "a!match" | "a!customfieldmatch" => &["value","equals","then","whenTrue","default"],
                "a!queryrecordtype" => &["recordType","fields","filters","pagingInfo","fetchTotalCount","relatedRecordData"],
                "a!eventhistorylist" => &["recordType","identifier","label","labelPosition","instructions","showWhen"],
                _ => crate::eval::builder(short).map_or(&[][..], |(_, keys)| keys),
            };
            for key in params.split(", ") {
                if super::input_index(n, key).is_none() && !special.contains(&key) { missing.push((name.clone(), key)) }
            }
        }
        assert!(missing.is_empty(), "{missing:?}");
        assert_eq!(run("date(day:4,month:3,year:2030)"), run("date(2030,3,4)"));
        assert_eq!(run(r#"substitute(replaceText:"y",searchText:"x",withinText:"ax")"#), Value::text("ay"));
        assert_eq!(run(r#"a!sortList(sort:a!sortInfo("k",false),list:{a!map(k:1),a!map(k:4)})[1].k"#), Value::Int(4));
    }
    #[test]
    fn json_field_removal_preserves_array_positions_and_empty_objects() {
        let data = r#"a!map(missing:null, blank:"", none:{}, rows:{null,a!map(a:"")}, zero:0, off:false)"#;
        for arg in ["true","REMOVENULLOREMPTYFIELDS:true"] {
            assert_eq!(run(&format!("a!toJson({data},{arg})")), Value::text(r#"{"rows":[null,{}],"zero":0,"off":false}"#));
        }
        assert!(run(&format!("a!toJson({data})")).to_text().contains(r#""blank":"""#));
    }
    #[test]
    fn sort_before_paging() {
        let page = run(r#"todatasubset(arrayToPage:{
            a!map(g:2,k:4,id:1),a!map(g:1,k:2,id:2),a!map(g:1,k:3,id:3),a!map(g:1,k:3,id:4)},
            pagingConfiguration:a!pagingInfo(2,2,{a!sortInfo("g",true),a!sortInfo("k",false),a!sortInfo("id",false)}))"#);
        let tied = run(r#"todatasubset({a!map(g:1,id:3),a!map(g:1,id:1)},a!pagingInfo(1,1,a!sortInfo("g",true))).data[1].id"#);
        assert_eq!(tied, Value::Int(3));
        assert_eq!(page.field("totalCount"), Some(&Value::Int(4)));
        assert_eq!(page.field("data").unwrap().items().iter().map(|v| v.field("id").unwrap().int().unwrap()).collect::<Vec<_>>(), [3,2]);
    }
    #[test]
    fn null_custom_operands() {
        assert_eq!(run("a!customFieldSubtract(null,2)"), Value::Null);
        assert_eq!(run("a!customFieldDivide(2,null)"), Value::Null);
        assert_eq!(run("a!customFieldSum({1,null,3})"), Value::Null);
    }
    #[test]
    fn null_match() {
        assert_eq!(run("a!customFieldMatch(value:null,equals:null,then:7,default:0)"), Value::Int(7));
    }
    #[test]
    fn custom_fields() {
        assert_eq!(run("a!customFieldDivide(a!customFieldSubtract(a!customFieldMultiply({3,5}),2),2)"), Value::Dec(6.5));
        assert_eq!(run("a!customFieldDivide(3,0)"), Value::Null);
        assert_eq!(run(r#"a!customFieldDateDiff(datetime(2028,2,28,22),datetime(2028,3,1,1,30),"HOUR")"#), Value::Int(27));
        assert_eq!(run(r#"a!customFieldMatch(value:"Red", equals:"red",then:0,
            whenTrue:a!customFieldLogicalExpression(operator:"AND",conditions:{
                a!customFieldCondition(fv!value,"starts with","R"),a!customFieldCondition(4,"between",{3,5})}),
            then:a!customFieldConcat({"a",a!customFieldDefaultValue(value:null,default:"",default:"b")}),
            default:1/0)"#), Value::text("ab"));
    }
    #[test]
    fn text_and_bytes() {
        assert_eq!(run(r#"{a!startsWith("Ab","a"),a!endsWith("Ab","b"),a!isInText("abc","b")}"#), run("{false,true,true}"));
        assert_eq!(run(r#"{leftb("aé",2),a!midb("aéb",2,2),rightb("éz",2),replaceb("aéb",2,2,"x")}"#), run(r#"{"a","é","z","axb"}"#));
        assert!(Ctx::new(&NullHost).run(r#"a!replaceb("é",1,1,"x")"#, &Env::root()).is_err());
        assert_eq!(run("a!swissFranc()"), Value::text("CHF"));
        assert_eq!(run("a!swissFranc(-1234.67,1,1)"), Value::text("-1234.7"));
        assert_eq!(run("a!swissFranc(showPrefixSymbol:1,number:12345)"), Value::text("CHF 12'345.00"));
        assert_eq!(run(r#"urlwithparameters("/p",{"x","y"},{})"#), Value::text("/p?x=&y="));
        assert_eq!(run(r#"urlwithparameters("/p?q=1#top",{"a b","c"},{"&","z"})"#), Value::text("/p?q=1&a%20b=%26&c=z#top"));
    }
    #[test]
    fn strict_limits() {
        assert_eq!(run("a!isBetween(7.5, 8, 7)"), Value::Bool(true));
        assert_eq!(run("a!isBetween(lowerLimit: 7, value: 7, upperLimit: 8)"), Value::Bool(false));
        assert_eq!(run("a!isBetween(date(2030,1,2), date(2030,1,2), date(2030,1,1))"), Value::Bool(false));
        assert_eq!(run("a!isBetween(date(2030,1,2), date(2030,1,3), date(2030,1,1))"), Value::Bool(true));
        assert!(Ctx::new(&NullHost).run("a!isBetween(value:3, maximum:5)", &Env::root()).unwrap_err().message.contains("maximum"));
    }
    #[test]
    fn local_calendar() {
        struct West;
        impl crate::Host for West { fn zone(&self) -> &str { "America/Los_Angeles" } }
        let local = |s| Ctx::new(&West).run(s, &Env::root()).unwrap();
        assert_eq!(local("a!localVariables(local!d:datetime(2025,1,1,1),{userday(local!d),usermonth(local!d),useryear(local!d),userdayofyear(local!d),userweekday(local!d,2)})"), run("{31,12,2024,366,2}"));
        assert_eq!(local("{userweeknum(date(2025,1,4),7),userdaysinmonth(2,2024),userisleapyear(2100),useredate(date(2024,1,31),1),usereomonth(datetime(2025,1,1,1),0)}"), run("{2,29,false,date(2024,2,29),date(2024,12,31)}"));
        assert_eq!(local(r#"isInDaylightSavingTime(date(2025,3,30),"Europe/Paris")"#), Value::Bool(false));
        assert_eq!(local(r#"isInDaylightSavingTime(date(2025,10,5),"Australia/Sydney")"#), Value::Bool(false));
        assert_eq!(local("{isInDaylightSavingTime(datetime(2025,3,9,9,59)),isInDaylightSavingTime(datetime(2025,3,9,10))}"), run("{false,true}"));
    }
    #[test]
    fn calendar_offsets() {
        assert_eq!(run("a!addDateTime(datetime(2028,1,31),0,1,0,2,3,4)"), run("datetime(2028,2,29,2,3,4)"));
        assert_eq!(run("a!subtractDateTime(minutes: 1, startDateTime: datetime(2028,3,1))"), run("datetime(2028,2,29,23,59)"));
        assert!(Ctx::new(&NullHost).run("a!addDateTime(today(), years:999999999999999999)", &Env::root()).is_err());
        struct Local;
        impl crate::Host for Local { fn zone(&self) -> &str { "America/Denver" } }
        assert_eq!(Ctx::new(&Local).run("userTimezone()", &Env::root()).unwrap(), Value::text("America/Denver"));
    }
    #[test]
    fn services_need_a_save() {
        for name in ["a!accepttask", "a!reassigntask", "a!exportdatastoreentitytocsv", "a!exportdatastoreentitytoexcel", "a!editgroup", "a!deletegroup", "a!addadminstogroup", "a!removegroupadmins", "a!exportprocessreporttoexcel", "a!exportprocessreporttocsv", "a!writetomultipledatastoreentities"] {
            assert!(super::names().contains(&name));
            let e = Ctx::new(&NullHost).run(&format!("{name}()"), &Env::root()).unwrap_err();
            assert!(e.message.contains("only run when something is saved"));
        }
    }
    #[test]
    fn user_record_status() {
        assert_eq!(run("a!userRecordFilterList()[1].defaultOption"), Value::text("Active"));
        assert_eq!(run("a!userRecordFilterList()[1].options[2].filter.value"), Value::Bool(false));
        assert!(Ctx::new(&NullHost).run("a!userRecordFilterList(1)", &Env::root()).is_err());
    }
    #[test]
    fn deletion_builder() {
        assert_eq!(run("a!entityDataIdentifiers(5,{8,9}).identifiers"), run("{8,9}"));
    }
    #[test]
    fn north_american_phone() {
        assert_eq!(run(r#"a!formatPhoneNumber("(212) 555-0142", "US")"#), Value::text("+12125550142"));
        assert_eq!(run(r#"a!formatPhoneNumber(phoneNumber: "+12125550142", outputFormat: "NATIONAL")"#), Value::text("(212) 555-0142"));
        assert_eq!(run(r#"a!isPhoneNumber("(416) 555.0178", {"GB","CA"})"#), Value::Bool(true));
        assert_eq!(run(r#"a!formatPhoneNumber("+14165550178", outputFormat:"RFC3966")"#), Value::text("tel:+1-416-555-0178"));
        assert_eq!(run(r#"a!isPhoneNumber("2125550142")"#), Value::Bool(false));
        assert_eq!(run(r#"a!isPhoneNumber("+12125550142", "GB")"#), Value::Bool(false));
        assert_eq!(run(r#"a!formatPhoneNumber("12x", "CA")"#), Value::text("12x"));
    }
}
