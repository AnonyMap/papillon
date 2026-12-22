//! Day-to-second intervals use signed milliseconds internally and days in arithmetic.
use crate::{ExprError, Result, Value};

pub const DAY: i64 = 86_400_000;

fn invalid() -> ExprError { ExprError::new("Expected a day-to-second interval like 1 02:03:04") }

pub fn milliseconds(ms: f64) -> Result<Value> {
    if ms.abs() < i64::MAX as f64 { Ok(Value::Interval(ms.round() as i64)) } else { Err(invalid()) }
}

pub fn convert(v: &Value) -> Result<Value> {
    let Value::Text(s) = v else {
        return match v {
            Value::Null | Value::Interval(_) => Ok(v.clone()),
            Value::Int(_) | Value::Dec(_) => milliseconds(v.num().unwrap() * DAY as f64),
            _ => Err(invalid()),
        }
    };
    let s = s.trim();
    if s.is_empty() { return Ok(Value::Null) }
    if let Ok(days) = s.parse::<f64>() { return milliseconds(days * DAY as f64) }
    let sign = if s.starts_with('-') { -1.0 } else { 1.0 };
    let body = s.strip_prefix(['+', '-']).unwrap_or(s);
    let (days, time) = body.split_once(' ').unwrap_or(("0", body));
    let (hours, rest) = time.trim_start().split_once(':').ok_or_else(invalid)?;
    let (minutes, seconds) = rest.split_once(':').unwrap_or((rest, "0"));
    let integer = |s: &str| s.parse::<u64>().map_err(|_| invalid());
    let (d, h, m) = (integer(days)?, integer(hours)?, integer(minutes)?);
    if !seconds.bytes().all(|c| c.is_ascii_digit() || c == b'.') { return Err(invalid()) }
    let sec = seconds.parse::<f64>().map_err(|_| invalid())?;
    if m >= 60 || sec >= 60.0 { return Err(invalid()) }
    milliseconds(sign * (((d as f64 * 24.0 + h as f64) * 60.0 + m as f64) * 60.0 + sec) * 1000.0)
}

pub fn display(ms: i64, pattern: &str) -> String {
    let mut out = if ms < 0 { "-".to_string() } else { String::new() };
    let ms = ms.unsigned_abs();
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        let part = match c {
            'd' | 'D' => ms / DAY as u64,
            'h' | 'H' => ms / 3_600_000 % 24,
            'm' | 'M' => ms / 60_000 % 60,
            's' => ms / 1000 % 60,
            'S' => ms % 1000,
            _ => { out.push(c); continue }
        };
        let mut width: usize = 1;
        while chars.peek() == Some(&c) { chars.next(); width += 1 }
        let digits = part.to_string();
        out.extend(std::iter::repeat_n('0', width.saturating_sub(digits.len())));
        out += &digits;
    }
    out
}
