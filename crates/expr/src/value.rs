use crate::encrypted::{EncryptedText, MASK, TAG};
use crate::eval::Closure;
use crate::{ExprError, Result};
use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use indexmap::IndexMap;
use serde_json::{json, Value as J};
use std::cmp::Ordering;
use std::sync::Arc;

pub type Fields = IndexMap<String, Value>;

/// A reference to a design object or platform entity.
#[derive(Debug, Clone, PartialEq)]
pub struct ObjRef { pub kind: String, pub id: String }

#[derive(Debug, Clone, Default)]
pub enum Value {
    #[default]
    Null,
    Bool(bool),
    Int(i64),
    Dec(f64),
    Text(Arc<str>),
    Encrypted(EncryptedText),
    Date(NaiveDate),
    Time(NaiveTime),
    Interval(i64), // milliseconds
    /// Always GMT.
    DateTime(NaiveDateTime),
    List(Arc<Vec<Value>>),
    Map(Arc<Fields>),
    /// A CDT or record value: type identifier plus fields.
    Typed(Arc<str>, Arc<Fields>),
    Obj(Arc<ObjRef>),
    Func(Arc<Closure>),
}

pub fn epoch() -> NaiveDate { NaiveDate::from_ymd_opt(2035, 1, 1).unwrap() }
pub fn serial_to_dt(d: f64) -> Option<NaiveDateTime> {
    let ms = (d * 86_400_000.0).round();
    if !ms.is_finite() || ms.abs() > 1e15 { return None; }
    epoch().and_hms_opt(0, 0, 0)?.checked_add_signed(chrono::Duration::milliseconds(ms as i64))
}
pub fn dt_to_serial(d: NaiveDateTime) -> f64 { (d - epoch().and_hms_opt(0, 0, 0).unwrap()).num_milliseconds() as f64 / 86_400_000.0 }

pub fn fmt_dec(d: f64) -> String {
    if d.is_infinite() { return if d > 0.0 { "∞" } else { "-∞" }.into() }
    if d.fract() == 0.0 && d.abs() < 1e15 { format!("{}", d as i64) } else {
        let s = format!("{:.10}", d);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

impl PartialEq for Value {
    fn eq(&self, o: &Value) -> bool { self.to_storage() == o.to_storage() }
}

impl Value {
    pub fn text(s: impl AsRef<str>) -> Value { Value::Text(Arc::from(s.as_ref())) }
    pub fn list(v: Vec<Value>) -> Value { Value::List(Arc::new(v)) }
    pub fn map(f: Fields) -> Value { Value::Map(Arc::new(f)) }
    pub fn obj(kind: &str, id: impl Into<String>) -> Value { Value::Obj(Arc::new(ObjRef { kind: kind.into(), id: id.into() })) }
    pub fn is_null(&self) -> bool { matches!(self, Value::Null) }
    /// Null, empty text or empty list.
    pub fn is_empty(&self) -> bool {
        match self {
            Value::Null => true,
            Value::Text(t) => t.is_empty(),
            Value::List(l) => l.iter().all(|v| v.is_empty()),
            Value::Map(m) => m.is_empty(),
            _ => false,
        }
    }
    pub fn items(&self) -> Vec<Value> {
        match self { Value::List(l) => l.as_ref().clone(), Value::Null => vec![], v => vec![v.clone()] }
    }
    /// Loop results keep their inner lists until explicitly flattened or
    /// assigned to a typed list. Keep null elements, but not a null source.
    pub fn flattened(&self) -> Result<Vec<Value>> {
        fn add(v: &Value, out: &mut Vec<Value>, remaining: &mut usize) -> Result<()> {
            if *remaining == 0 { return Err(ExprError::new("Too many items to flatten")) }
            *remaining -= 1;
            match v {
                Value::List(l) => for x in l.iter() { add(x, out, remaining)? },
                x => out.push(x.clone()),
            }
            Ok(())
        }
        let mut out = vec![];
        let mut remaining = 2_000_001;
        if !self.is_null() { add(self, &mut out, &mut remaining)?; }
        Ok(out)
    }
    pub fn fields(&self) -> Option<&Fields> {
        match self { Value::Map(m) | Value::Typed(_, m) => Some(m), _ => None }
    }
    pub fn field(&self, name: &str) -> Option<&Value> {
        let f = self.fields()?;
        f.get(name).or_else(|| f.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v))
    }
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Null => "Null", Value::Bool(_) => "Boolean", Value::Int(_) => "Number (Integer)",
            Value::Dec(_) => "Number (Decimal)", Value::Text(_) => "Text", Value::Encrypted(_) => "EncryptedText", Value::Date(_) => "Date", Value::Time(_) => "Time",
            Value::Interval(_) => "Interval (Day to Second)", Value::DateTime(_) => "Date and Time", Value::List(_) => "List", Value::Map(_) => "Map",
            Value::Typed(..) => "Record", Value::Obj(_) => "Object", Value::Func(_) => "Function",
        }
    }
    pub fn truthy(&self) -> bool {
        match self {
            Value::Bool(b) => *b,
            Value::Interval(ms) => *ms != 0,
            Value::Int(i) => *i != 0,
            Value::Dec(d) => *d != 0.0,
            Value::Text(t) => matches!(t.trim().chars().next(), Some('1' | 't' | 'T' | 'y' | 'Y')),
            Value::List(l) => l.first().is_some_and(|v| v.truthy()),
            _ => false,
        }
    }
    pub fn num(&self) -> Option<f64> {
        match self {
            Value::Interval(ms) => Some(*ms as f64 / crate::interval::DAY as f64),
            Value::Int(i) => Some(*i as f64),
            Value::Dec(d) => Some(*d),
            Value::Bool(b) => Some(*b as i32 as f64),
            Value::Text(t) => parse_num(t),
            Value::Date(d) => Some((*d - epoch()).num_days() as f64),
            Value::DateTime(d) => Some(dt_to_serial(*d)),
            Value::Time(t) => Some(t.num_seconds_from_midnight() as f64 * 1000.0 + (t.nanosecond() / 1_000_000) as f64),
            Value::List(l) => l.first().and_then(|v| v.num()),
            _ => None,
        }
    }
    pub fn int(&self) -> Option<i64> {
        match self { Value::Interval(ms) => Some(ms / crate::interval::DAY), Value::Int(i) => Some(*i), Value::Text(t) => parse_num(t).map(|n| n.trunc() as i64), v => v.num().map(|n| n.round() as i64) }
    }
    pub fn to_text(&self) -> String {
        match self {
            Value::Null | Value::Func(_) => String::new(),
            Value::Bool(b) => if *b { "Yes" } else { "No" }.into(),
            Value::Interval(ms) => crate::interval::display(*ms, if ms % 1000 == 0 { "d HH:mm:ss" } else { "d HH:mm:ss.SSS" }),
            Value::Int(i) => i.to_string(),
            Value::Dec(d) => fmt_dec(*d),
            Value::Text(t) => t.to_string(),
            Value::Encrypted(_) => MASK.into(),
            Value::Date(d) => format!("{}/{}/{}", d.month(), d.day(), d.year()),
            Value::Time(t) => t.format("%-I:%M %p").to_string(),
            Value::DateTime(d) => format!("{}/{}/{} {}", d.month(), d.day(), d.year(), d.format("%-I:%M %p GMT")),
            Value::List(l) => l.iter().map(|v| v.to_text()).collect::<Vec<_>>().join("; "),
            Value::Map(m) | Value::Typed(_, m) => format!("[{}]", m.iter().map(|(k, v)| format!("{k}={}", v.to_text())).collect::<Vec<_>>().join(", ")),
            Value::Obj(o) => o.id.clone(),
        }
    }
    pub fn date(&self) -> Option<NaiveDate> {
        match self {
            Value::Date(d) => Some(*d),
            Value::DateTime(d) => Some(d.date()),
            Value::Int(_) | Value::Dec(_) => serial_to_dt(self.num()?).map(|d| d.date()),
            Value::Text(t) => parse_date(t).or_else(|| parse_dt(t).map(|d| d.date())),
            Value::List(l) => l.first()?.date(),
            _ => None,
        }
    }
    pub fn datetime(&self) -> Option<NaiveDateTime> {
        match self {
            Value::DateTime(d) => Some(*d),
            Value::Date(d) => d.and_hms_opt(0, 0, 0),
            Value::Int(_) | Value::Dec(_) => serial_to_dt(self.num()?),
            Value::Text(t) => parse_dt(t).or_else(|| parse_date(t).and_then(|d| d.and_hms_opt(0, 0, 0))),
            Value::List(l) => l.first()?.datetime(),
            _ => None,
        }
    }
    pub fn encrypted_type(ty: &str) -> bool {
        let base = ty.trim_end_matches("?list").trim_end_matches("[]");
        let short = base.rsplit(['}', '!', ':']).next().unwrap_or(base);
        short.eq_ignore_ascii_case("EncryptedText") || short.eq_ignore_ascii_case("Encrypted Text")
    }

    /// Existing inputs tolerate failed coercions, but a failed seal must never leave plaintext.
    pub fn coerce(self, ty: &str) -> Result<Value> {
        // An older form may pass a password through a Text input. Preserve the
        // seal during binding. An explicit conversion to text still masks it.
        if matches!(self, Value::Encrypted(_)) {
            let short = ty.rsplit(['}', '!', ':']).next().unwrap_or(ty);
            if short.eq_ignore_ascii_case("Text") || short.eq_ignore_ascii_case("string") { return Ok(self) }
        }
        match self.cast(ty) {
            Err(_) if !Self::encrypted_type(ty) => Ok(self),
            result => result,
        }
    }

    /// Casts to a named type; a trailing `?list` (stored form) or `[]` asks for a list.
    pub fn cast(&self, ty: &str) -> Result<Value> {
        let base = ty.trim_end_matches("?list").trim_end_matches("[]");
        if base.len() != ty.len() {
            return Ok(Value::list(self.flattened()?.iter().map(|v| v.cast(base)).collect::<Result<Vec<_>>>()?));
        }
        let short = base.rsplit(['}', '!', ':']).next().unwrap_or(base).to_lowercase();
        let one = |v: &Value| if let Value::List(l) = v { l.first().cloned().unwrap_or(Value::Null) } else { v.clone() };
        let v = match short.as_str() {
            "variant" | "anytype" | "any type" | "save" | "" => return Ok(self.clone()),
            _ => one(self),
        };
        if v.is_null() { return Ok(Value::Null); }
        let blank = matches!(&v, Value::Text(t) if t.trim().is_empty());
        Ok(match short.as_str() {
            "encryptedtext" | "encrypted text" => match v {
                Value::Encrypted(_) => v,
                _ if v.is_empty() => Value::Null,
                _ => Value::Encrypted(EncryptedText::seal(&v.to_text())?),
            },
            "intervalds" | "interval (day to second)" => crate::interval::convert(&v)?,
            "map" => match v { Value::Typed(_, fields) => Value::Map(fields), _ => v },
            "text" | "string" => Value::text(v.to_text()),
            "integer" | "int" | "long" | "number (integer)" => v.int().map_or(Value::Null, Value::Int),
            "decimal" | "double" | "float" | "number (decimal)" => v.num().map_or(Value::Null, Value::Dec),
            "boolean" => if blank { Value::Null } else { Value::Bool(v.truthy()) },
            "date" => if blank { Value::Null } else { Value::Date(v.date().ok_or_else(|| ExprError::new(format!("Cannot read “{}” as a date. Write it like 2026-01-31", v.to_text())))?) },
            "datetime" | "timestamp" | "date and time" => if blank { Value::Null } else { Value::DateTime(v.datetime().ok_or_else(|| ExprError::new(format!("Cannot read “{}” as a date and time. Write it like 2026-01-31 14:30", v.to_text())))?) },
            "time" => match &v {
                Value::Time(_) => v,
                Value::DateTime(d) => Value::Time(d.time()),
                Value::Int(ms) => ms_time(*ms),
                Value::Interval(ms) => ms_time(*ms),
                Value::Text(t) => parse_time(t).map_or(Value::Null, Value::Time),
                _ => Value::Null,
            },
            "user" | "username" => if blank { Value::Null } else { Value::obj("user", v.to_text()) },
            "group" => Value::obj("group", v.to_text()),
            "document" | "collaborationdocument" => Value::obj("document", v.to_text()),
            "folder" | "collaborationfolder" => Value::obj("folder", v.to_text()),
            _ => v,
        })
    }
    pub fn to_json(&self) -> J { self.encode(false) }
    /// Internal state only. JSON for expressions and clients always masks Encrypted Text.
    pub fn to_storage(&self) -> J { self.encode(true) }
    fn encode(&self, storage: bool) -> J {
        match self {
            Value::Null => J::Null,
            Value::Bool(b) => json!(b),
            Value::Interval(ms) if storage => json!({ "$interval": ms }),
            Value::Interval(_) => json!({ "$dec": self.num() }),
            Value::Int(i) => json!(i),
            Value::Dec(d) => json!({ "$dec": if d.is_finite() { json!(d) } else { json!(d.to_string()) } }),
            Value::Text(t) => json!(&**t),
            Value::Encrypted(e) if storage => json!({ (TAG): &*e.0 }),
            Value::Encrypted(_) => json!(MASK),
            Value::Date(d) => json!({ "$date": d.to_string() }),
            Value::Time(t) => json!({ "$time": t.format("%H:%M:%S%.3f").to_string() }),
            Value::DateTime(d) => json!({ "$dt": d.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string() }),
            Value::List(l) => J::Array(l.iter().map(|v| v.encode(storage)).collect()),
            // An expression-built map cannot impersonate a seal when state is reloaded.
            Value::Map(m) if storage && m.contains_key(TAG) => json!(MASK),
            Value::Map(m) => J::Object(m.iter().map(|(k, v)| (k.clone(), v.encode(storage))).collect()),
            Value::Typed(t, m) => json!({ "$type": &**t, "$v": J::Object(m.iter().map(|(k, v)| (k.clone(), v.encode(storage))).collect()) }),
            Value::Obj(o) => json!({ "$obj": o.kind, "id": o.id }),
            Value::Func(_) => json!({ "$fn": true }),
        }
    }
    pub fn from_json(j: &J) -> Value { Self::decode(j, false) }
    pub fn from_storage(j: &J) -> Value { Self::decode(j, true) }
    fn decode(j: &J, storage: bool) -> Value {
        match j {
            J::Null => Value::Null,
            J::Bool(b) => Value::Bool(*b),
            J::Number(n) => n.as_i64().map(Value::Int).unwrap_or_else(|| Value::Dec(n.as_f64().unwrap_or(0.0))),
            J::String(s) => Value::text(s),
            J::Array(a) => Value::list(a.iter().map(|v| Self::decode(v, storage)).collect()),
            J::Object(o) => {
                let s = |k: &str| o.get(k).and_then(|v| v.as_str());
                if let Some(data) = s(TAG) {
                    return if storage { Value::Encrypted(EncryptedText(Arc::from(data))) } else { Value::text(MASK) }
                }
                if storage { if let Some(ms) = o.get("$interval").and_then(J::as_i64) { return Value::Interval(ms) } }
                if let Some(d) = o.get("$dec") { return Value::Dec(d.as_f64().or_else(|| d.as_str()?.parse().ok()).unwrap_or(f64::NAN)); }
                if let Some(d) = s("$date") { return parse_date(d).map_or(Value::Null, Value::Date); }
                if let Some(d) = s("$dt") { return parse_dt(d).map_or(Value::Null, Value::DateTime); }
                if let Some(d) = s("$time") { return parse_time(d).map_or(Value::Null, Value::Time); }
                if let Some(k) = s("$obj") { return Value::obj(k, s("id").unwrap_or("")); }
                if o.contains_key("$fn") { return Value::Null; }
                let conv = |o: &serde_json::Map<String, J>| Arc::new(o.iter().map(|(k, v)| (k.clone(), Self::decode(v, storage))).collect::<Fields>());
                if let (Some(t), Some(J::Object(v))) = (s("$type"), o.get("$v")) { return Value::Typed(Arc::from(t), conv(v)); }
                Value::Map(conv(o))
            }
        }
    }
    /// JSON with no type markers, as an outside system expects it.
    pub fn to_plain_json(&self) -> J {
        match self {
            Value::Interval(_) => json!(self.num()),
            Value::Dec(d) if d.is_finite() => json!(d),
            Value::Dec(_) | Value::Func(_) => J::Null,
            Value::Date(d) => json!(d.to_string()),
            Value::Time(t) => json!(t.format("%H:%M:%S").to_string()),
            Value::DateTime(d) => json!(d.format("%Y-%m-%dT%H:%M:%SZ").to_string()),
            Value::List(l) => J::Array(l.iter().map(|v| v.to_plain_json()).collect()),
            Value::Map(m) | Value::Typed(_, m) => J::Object(m.iter().map(|(k, v)| (k.clone(), v.to_plain_json())).collect()),
            Value::Obj(o) => json!(o.id),
            v => v.to_json(),
        }
    }
}

pub fn ms_time(ms: i64) -> Value {
    let ms = ms.rem_euclid(86_400_000) as u32;
    NaiveTime::from_num_seconds_from_midnight_opt(ms / 1000, ms % 1000 * 1_000_000).map_or(Value::Null, Value::Time)
}
pub fn parse_num(t: &str) -> Option<f64> {
    let t = t.trim();
    if let Ok(n) = t.parse::<f64>() { if n.is_finite() { return Some(n); } }
    let mut s = String::new();
    for c in t.chars() {
        if c.is_ascii_digit() || (c == '.' && !s.contains('.')) { s.push(c) } else if c == '-' && s.is_empty() { s.push(c) }
    }
    s.parse().ok()
}
pub fn parse_date(t: &str) -> Option<NaiveDate> {
    ["%Y-%m-%d", "%m/%d/%Y", "%d-%m-%Y", "%b %d, %Y", "%B %d, %Y"].iter().find_map(|f| NaiveDate::parse_from_str(t.trim().trim_end_matches('Z'), f).ok()).filter(|d| in_range(*d))
}
/// Dates people write have years 1 to 9999. chrono also reads "+262142-12-31", which later date maths can't carry.
fn in_range(d: NaiveDate) -> bool { (1..=9999).contains(&d.year()) }
pub fn parse_time(t: &str) -> Option<NaiveTime> {
    ["%H:%M:%S%.f", "%H:%M", "%I:%M %p"].iter().find_map(|f| NaiveTime::parse_from_str(t.trim(), f).ok())
}
pub fn parse_dt(t: &str) -> Option<NaiveDateTime> { read_dt(t).filter(|d| in_range(d.date())) }
fn read_dt(t: &str) -> Option<NaiveDateTime> {
    let t = t.trim();
    if let Ok(d) = DateTime::parse_from_rfc3339(t) { return Some(d.naive_utc()); }
    // A suffix specifies the offset at that instant, even out of season.
    let (t, minutes) = t.rsplit_once(' ').and_then(|(time, zone)| {
        crate::zone::suffix(zone).map(|m| (time.trim_end(), m))
    }).unwrap_or((t.trim_end_matches('Z'), 0));
    ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%d %H:%M", "%m/%d/%Y %H:%M", "%m/%d/%Y %I:%M %p", "%m/%d/%Y %H:%M:%S", "%m/%d/%Y %I:%M:%S %p"].iter().find_map(|f| NaiveDateTime::parse_from_str(t, f).ok())
        // Applications also build midnight as "00:00 AM"
        .or_else(|| { let (d, time) = t.strip_suffix("AM").or_else(|| t.strip_suffix("am"))?.trim().split_once(" 00:")?; NaiveDateTime::parse_from_str(&format!("{d} 00:{time}"), if time.contains(':') { "%m/%d/%Y %H:%M:%S" } else { "%m/%d/%Y %H:%M" }).ok() })?
        .checked_sub_signed(chrono::Duration::minutes(minutes))
}

/// Orders two scalars the way `=`, `<` and sorting need. None means not comparable.
pub fn compare(a: &Value, b: &Value) -> Option<Ordering> {
    use Value::*;
    match (a, b) {
        (Null, Null) => Some(Ordering::Equal),
        (Null, x) | (x, Null) if matches!(x, Text(t) if t.is_empty()) => Some(Ordering::Equal),
        (Null, _) => Some(Ordering::Less),
        (_, Null) => Some(Ordering::Greater),
        (Obj(x), Obj(y)) => Some(x.id.to_lowercase().cmp(&y.id.to_lowercase())),
        (Text(_), _) | (_, Text(_)) => Some(a.to_text().to_lowercase().cmp(&b.to_text().to_lowercase())),
        (DateTime(_) | Date(_), DateTime(_) | Date(_)) => a.datetime().partial_cmp(&b.datetime()),
        (Map(_) | Typed(..) | List(_), _) | (_, Map(_) | Typed(..) | List(_)) => (a == b).then_some(Ordering::Equal),
        _ => a.num().zip(b.num()).and_then(|(x, y)| x.partial_cmp(&y)),
    }
}

/// An order for sorting, where any two values have one: nothing first, then numbers, dates and text.
/// `compare` alone goes in circles in mixed lists (9 < 10, 10 < "5" and "5" < 9), which sorting can't take.
pub fn order(a: &Value, b: &Value) -> Ordering {
    use Value::*;
    let kind = |v: &Value| match v {
        Null => 0, Text(t) if t.is_empty() => 0,
        Bool(_) | Int(_) | Dec(_) | Interval(_) => 1,
        Date(_) | DateTime(_) => 2, Time(_) => 3, Text(_) | Obj(_) => 4, _ => 5,
    };
    let text = |v: &Value| match v { Obj(o) => o.id.to_lowercase(), v => v.to_text().to_lowercase() };
    kind(a).cmp(&kind(b)).then_with(|| match (a, b) {
        (Int(x), Int(y)) => x.cmp(y),
        _ => match kind(a) {
            // Adding zero makes -0 and 0 equal. NaN sorts last
            1 => { let n = |v: &Value| v.num().unwrap_or(0.0) + 0.0; n(a).total_cmp(&n(b)) }
            2 => a.datetime().cmp(&b.datetime()),
            3 => match (a, b) { (Time(x), Time(y)) => x.cmp(y), _ => Ordering::Equal },
            4 => text(a).cmp(&text(b)),
            _ => Ordering::Equal,
        }
    })
}

/// How deeply lists, maps and typed values may nest. Encoding, comparing and dropping a value recurse
/// once per level, so a value built a level at a time in a loop could otherwise use up a thread's stack.
/// Stored values are read back as JSON, which stops at 128 levels: a typed value takes two of them
/// (its type and its fields), and process and screen state wrap values in a few more.
pub const MAX_NESTING: u32 = 100;

#[allow(dead_code)] // held only to keep the address in use
enum Pin { List(std::sync::Weak<Vec<Value>>), Fields(std::sync::Weak<Fields>), Func(std::sync::Weak<Closure>) }
thread_local! {
    // Levels of containers already checked, by address. The weak reference keeps the address
    // from being reused for another value while the entry exists.
    static LEVELS: std::cell::RefCell<std::collections::HashMap<usize, (Pin, u32)>> = Default::default();
}

impl Value {
    /// Fails when the value nests more than [`MAX_NESTING`] levels. Containers already checked are
    /// remembered, so checking a new container costs about its own width, not its whole contents.
    pub fn check_nesting(&self) -> Result<()> {
        if levels(self, MAX_NESTING)? > MAX_NESTING { return Err(nested()) }
        Ok(())
    }
}
fn nested() -> ExprError { ExprError::new(format!("This value nests lists, maps or partly applied functions more than {MAX_NESTING} levels deep")) }
/// Levels of `v`, failing once it is deeper than `room`.
fn levels(v: &Value, room: u32) -> Result<u32> {
    let (key, pin, own) = match v {
        Value::List(l) => (Arc::as_ptr(l) as usize, Pin::List(Arc::downgrade(l)), 1),
        Value::Map(m) => (Arc::as_ptr(m) as usize, Pin::Fields(Arc::downgrade(m)), 1),
        Value::Typed(_, m) => (Arc::as_ptr(m) as usize, Pin::Fields(Arc::downgrade(m)), 2),
        // A partly applied function holds the values given to it, and can wrap another one
        Value::Func(f) if matches!(**f, Closure::Partial(..)) => (Arc::as_ptr(f) as usize, Pin::Func(Arc::downgrade(f)), 1),
        _ => return Ok(0),
    };
    if let Some(n) = LEVELS.with(|c| c.borrow().get(&key).map(|e| e.1)) {
        return if n > room { Err(nested()) } else { Ok(n) }
    }
    if room < own { return Err(nested()) }
    let mut deepest = 0;
    match v {
        Value::List(l) => for c in l.iter() { deepest = deepest.max(levels(c, room - own)?) },
        Value::Map(m) | Value::Typed(_, m) => for c in m.values() { deepest = deepest.max(levels(c, room - own)?) },
        Value::Func(f) => match &**f {
            Closure::Partial(inner, given) => {
                deepest = levels(inner, room - own)?;
                for c in given.iter().flatten() { deepest = deepest.max(levels(c, room - own)?) }
            }
            _ => {}
        },
        _ => {}
    }
    let n = deepest + own;
    LEVELS.with(|c| {
        let mut c = c.borrow_mut();
        // Forget everything now and then, so a long-lived thread holds little. Values built later are checked again from their children
        if c.len() >= 20_000 { c.clear(); }
        c.insert(key, (pin, n));
    });
    Ok(n)
}
