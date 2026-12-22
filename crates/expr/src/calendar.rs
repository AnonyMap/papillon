//! Working days and hours use the calendar’s local clock. DateTime values enter and leave in UTC.
use crate::{ExprError, Result, Value};
use chrono::{Datelike, Days, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Serialize, Deserialize)]
pub struct Calendar {
    // ISO weekday numbers (Monday = 1).
    days: BTreeSet<u32>,
    start: NaiveTime,
    end: NaiveTime,
    holidays: BTreeSet<NaiveDate>,
    #[serde(default = "gmt", skip_serializing_if = "is_gmt")]
    zone: String,
}
fn gmt() -> String { "GMT".into() }
fn is_gmt(z: &str) -> bool { z == "GMT" }
impl Default for Calendar {
    fn default() -> Self {
        Self { zone: gmt(), days: (1..=5).collect(), start: NaiveTime::from_hms_opt(9,0,0).unwrap(),
            end: NaiveTime::from_hms_opt(17,0,0).unwrap(), holidays: BTreeSet::new() }
    }
}
fn range_error() -> ExprError { ExprError::new("Date outside the calendar range") }

impl Calendar {
    pub(crate) fn weekdays(holidays: &Value) -> Self {
        Self { holidays: holidays.items().iter().filter_map(Value::date).collect(), ..Self::default() }
    }
    pub fn validate(&self) -> Result<()> {
        crate::zone::parse(&self.zone)?;
        if self.days.is_empty() || self.days.iter().any(|n| !(1..=7).contains(n)) {
            return Err(ExprError::new("Choose at least one working day"))
        }
        if self.start >= self.end || [self.start, self.end].iter().any(|t| t.second() != 0 || t.nanosecond() != 0) {
            return Err(ExprError::new("Use whole minutes and close after opening on the same day"))
        }
        Ok(())
    }
    fn weekday(&self, d: NaiveDate) -> bool { self.days.contains(&d.weekday().number_from_monday()) }
    pub fn working_day(&self, utc: NaiveDateTime) -> Result<bool> {
        Ok(self.working(crate::zone::wall(utc, crate::zone::parse(&self.zone)?)?.date()))
    }
    /// First instant of the next open date, in the calendar's own zone.
    pub fn next_working_date(&self, utc: NaiveDateTime) -> Result<NaiveDateTime> {
        self.validate()?;
        let tz = crate::zone::parse(&self.zone)?;
        let mut date = crate::zone::wall(utc, tz)?.date();
        loop {
            date = date.succ_opt().ok_or_else(range_error)?;
            if self.working(date) {
                return crate::zone::utc_lenient(date.and_time(NaiveTime::MIN), tz);
            }
        }
    }
    fn working(&self, d: NaiveDate) -> bool { self.weekday(d) && !self.holidays.contains(&d) }

    // Count whole weeks first, then the last partial week. Both endpoints count.
    pub(crate) fn count(&self, a: NaiveDate, b: NaiveDate) -> i64 {
        if a > b { return -self.count(b, a) }
        let n = (b - a).num_days() + 1;
        let extra = (0..n%7).filter(|&i| self.weekday(b - Duration::days(i))).count();
        let off = self.holidays.range(a..=b).filter(|&&d| self.weekday(d)).count();
        n/7 * self.days.len() as i64 + extra as i64 - off as i64
    }
    // Find the first distance containing enough working days, excluding the origin.
    pub(crate) fn shift(&self, d: NaiveDate, n: i64) -> Result<NaiveDate> {
        if n == 0 { return Ok(d) }
        let at = |k| if n > 0 { d.checked_add_days(Days::new(k)) } else { d.checked_sub_days(Days::new(k)) };
        let first = at(1).ok_or_else(range_error)?;
        let enough = |k| at(k).is_none_or(|last| self.count(first, last).unsigned_abs() >= n.unsigned_abs());
        let (mut lo, mut hi) = (1, 1);
        while !enough(hi) { hi *= 2 }
        while lo < hi {
            let mid = lo + (hi-lo)/2;
            if enough(mid) { hi = mid } else { lo = mid + 1 }
        }
        at(lo).ok_or_else(range_error)
    }
    fn span(&self) -> i64 { (self.end - self.start).num_milliseconds() }
    fn elapsed(&self, t: NaiveDateTime) -> i64 {
        if self.working(t.date()) { (t.time() - self.start).num_milliseconds().clamp(0, self.span()) } else { 0 }
    }
    fn millis(&self, a: NaiveDateTime, b: NaiveDateTime) -> i64 {
        if a > b { return -self.millis(b, a) }
        let days = self.count(a.date(), b.date()) - i64::from(self.working(b.date()));
        days * self.span() + self.elapsed(b) - self.elapsed(a)
    }
    fn add_hours(&self, t: NaiveDateTime, hours: f64) -> Result<NaiveDateTime> {
        let amount = (hours.abs() * 3_600_000.0).round() as i64;
        let d = t.date();
        let forward = hours >= 0.0;
        let edge = |d: NaiveDate| d.and_time(if forward { self.start } else { self.end });
        let offset = |ms| Duration::milliseconds(if forward { ms } else { -ms });
        let used = if forward { self.elapsed(t) } else { self.span() - self.elapsed(t) };
        if self.working(d) && used < self.span() && amount <= self.span() - used {
            return Ok(edge(d) + offset(used + amount))
        }
        let left = if self.working(d) { amount - (self.span() - used) } else { amount };
        // Landing exactly on the closing boundary stays on that day.
        let days = 1 + (left - 1).max(0) / self.span();
        let day = self.shift(d, if forward { days } else { -days })?;
        Ok(edge(day) + offset(left - (days - 1) * self.span()))
    }
    pub(crate) fn eval(&self, name: &str, a: &Value, b: &Value) -> Result<Value> {
        let zone = crate::zone::parse(&self.zone)?;
        let date = |v: &Value| {
            let dt = v.datetime().ok_or_else(|| ExprError::new("Expected a date or date and time"))?;
            if matches!(v, Value::Date(_)) { Ok(dt) } else { crate::zone::wall(dt, zone) }
        };
        let instant = |dt| crate::zone::utc_lenient(dt, zone).map(Value::DateTime);
        let number = || b.num().filter(|x| !b.is_null() && x.is_finite()).ok_or_else(|| ExprError::new("Expected a number"));
        let t = date(a)?;
        let d = t.date();
        Ok(match name {
            "calisworkday" => Value::Bool(self.working(d)),
            "calisworktime" => Value::Bool(self.working(d) && (self.start..self.end).contains(&t.time())),
            "calworkdays" => Value::Int(self.count(d, date(b)?.date())),
            "calworkhours" => Value::Int(self.millis(t, date(b)?) / 3_600_000),
            "caladdhours" => instant(self.add_hours(t, number()?)?)?,
            "caladddays" => {
                let n = number()?;
                if n.fract() != 0.0 { return Err(ExprError::new("Enter a whole number of days")) }
                if matches!(a, Value::Date(_)) { Value::Date(self.shift(d, n as i64)?) }
                else {
                    // Outside working time, count from the next opening, so a later start never ends earlier
                    let (from, at) = if !self.working(d) || t.time() >= self.end { (self.shift(d, 1)?, self.start) } else { (d, t.time().max(self.start)) };
                    instant(self.shift(from, n as i64)?.and_time(at))?
                }
            }
            _ => unreachable!(),
        })
    }
}
