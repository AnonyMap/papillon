//! DateTime values are UTC. Only presentation and explicit conversions use wall time.
use crate::{ExprError, Result};
use chrono::{NaiveDateTime, TimeZone, Offset};
use chrono_tz::{OffsetComponents, Tz};

pub fn parse(id: &str) -> Result<Tz> {
    id.parse().map_err(|_| ExprError::new(format!("Unknown time zone “{id}”. Use a name such as Europe/Paris")))
}

pub fn wall(dt: NaiveDateTime, zone: Tz) -> Result<NaiveDateTime> {
    dt.checked_add_offset(zone.offset_from_utc_datetime(&dt).fix())
        .ok_or_else(|| ExprError::new("Date outside supported range"))
}

pub fn utc(dt: NaiveDateTime, zone: Tz) -> Result<NaiveDateTime> {
    zone.from_local_datetime(&dt).earliest().map(|d| d.naive_utc())
        .ok_or_else(|| ExprError::new(format!("That time does not exist in {zone}")))
}

/// Computed wall times such as calendar openings move forward by the
/// actual gap. Using the offset just before the transition preserves the
/// minutes into the gap, including half-hour changes on Lord Howe.
pub fn utc_lenient(dt: NaiveDateTime, zone: Tz) -> Result<NaiveDateTime> {
    utc(dt, zone).or_else(|e| {
        let (_, offset) = chrono_tz::GapInfo::new(&dt, &zone).and_then(|gap| gap.begin).ok_or(e)?;
        dt.checked_sub_offset(offset.fix()).ok_or_else(|| ExprError::new("Date outside supported range"))
    })
}

pub fn minutes(dt: NaiveDateTime, zone: Tz, standard: bool) -> i64 {
    let offset = zone.offset_from_utc_datetime(&dt);
    (offset.base_utc_offset() + if standard { chrono::Duration::zero() } else { offset.dst_offset() }).num_minutes()
}

pub fn fixed(s: &str) -> Option<i64> {
    if let Ok(n) = s.parse::<i64>() { return (-1439..=1439).contains(&n).then_some(n) }
    match s {
        "PST" => Some(-480), "PDT" | "MST" => Some(-420), "MDT" | "CST" => Some(-360),
        "CDT" | "EST" => Some(-300), "EDT" => Some(-240),
        _ => {
            let sign = if s.starts_with("GMT-") { -1 } else if s.starts_with("GMT+") { 1 } else { return None };
            let (h, m) = s[4..].split_once(':')?;
            let hours = h.parse::<u8>().ok()?;
            let minutes = m.parse::<u8>().ok()?;
            (hours < 24 && minutes < 60).then_some(sign * (hours as i64 * 60 + minutes as i64))
        }
    }
}

/// Offsets printed on date and time values. Keep named zones such as CET
/// available to local() and gmt(), where the date determines daylight saving.
pub fn suffix(s: &str) -> Option<i64> {
    if !s.starts_with(|c: char| c.is_ascii_alphabetic()) { return None }
    match s.to_ascii_uppercase().as_str() {
        "GMT" | "UTC" => Some(0),
        "HST" => Some(-600), "AKST" => Some(-540), "AKDT" => Some(-480),
        "CET" | "BST" => Some(60), "CEST" | "EET" => Some(120), "EEST" => Some(180), "JST" => Some(540),
        zone => fixed(zone),
    }
}
