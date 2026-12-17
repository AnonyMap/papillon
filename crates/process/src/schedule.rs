//! A timer start has a local anchor. Short intervals measure elapsed time,
//! while calendar recurrences keep the same local clock across DST changes.
use anyhow::{bail, Context, Result};
use chrono::{DateTime, Datelike, Duration, NaiveDateTime, Utc};
use papillon_expr::{calendar::Calendar, zone};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Schedule {
    pub at: String,
    pub zone: String,
    pub repeat: String,
    pub every: u32,
    pub days: Vec<u32>,
    pub day: u32,
    pub calendar: String,
}

impl Schedule {
    pub fn next(
        &self,
        after: Option<DateTime<Utc>>,
        calendar: Option<&Calendar>,
    ) -> Result<DateTime<Utc>> {
        let tz = zone::parse(&self.zone)?;
        let start = NaiveDateTime::parse_from_str(&self.at, "%Y-%m-%dT%H:%M:%S")
            .or_else(|_| NaiveDateTime::parse_from_str(&self.at, "%Y-%m-%dT%H:%M"))
            .context("Choose the first local date and time")?;
        if !(1..=9999).contains(&start.year()) {
            bail!("Choose a year between 1 and 9999")
        }
        let first = zone::utc(start, tz)?;
        let cutoff = after
            .map(|a| a.naive_utc())
            .unwrap_or(first - Duration::seconds(1));
        let n = i64::from(self.every);
        let unit = self.repeat.as_str();
        match unit {
            "minutes" | "hours" | "days" if !(1..=10000).contains(&n) => {
                bail!("Use an interval from 1 to 10000")
            }
            "weekly" if self.days.is_empty() || self.days.iter().any(|d| !(1..=7).contains(d)) => {
                bail!("Select days of the week")
            }
            "monthly" if !(1..=31).contains(&self.day) => bail!("Choose a day from 1 to 31"),
            "once" | "minutes" | "hours" | "days" | "weekly" | "monthly" => (),
            _ => bail!("Choose how often to start"),
        }
        let local = zone::wall(cutoff, tz)?;
        let elapsed = (local.date() - start.date()).num_days().max(0);
        let mut date = start.date()
            + Duration::days(if unit == "days" {
                elapsed / n * n
            } else {
                elapsed
            });
        let step = if unit == "hours" { n * 60 } else { n };
        let mut i = if matches!(unit, "minutes" | "hours") && cutoff >= first {
            (cutoff - first).num_minutes() / step + 1
        } else {
            0
        };
        for _ in 0..20000 {
            let instant = match unit {
                "once" => first,
                "minutes" | "hours" => {
                    let t = first
                        .checked_add_signed(Duration::minutes(i * step))
                        .context("Schedule outside date range")?;
                    i += 1;
                    t
                }
                _ => {
                    let d = date;
                    date = date
                        .checked_add_signed(Duration::days(if unit == "days" { n } else { 1 }))
                        .context("Schedule outside date range")?;
                    if unit == "weekly" && !self.days.contains(&d.weekday().number_from_monday())
                        || unit == "monthly" && d.day() != self.day
                    {
                        continue;
                    }
                    zone::utc_lenient(d.and_time(start.time()), tz)?
                }
            };
            if instant <= cutoff {
                continue;
            }
            if let Some(c) = calendar {
                if !c.working_day(instant)? {
                    if unit == "once" {
                        bail!("This date is outside the business calendar")
                    }
                    if matches!(unit, "minutes" | "hours") {
                        let open = c.next_working_date(instant)?;
                        let seconds = step * 60;
                        // Round up on the original cadence, even across a DST change.
                        i = i.max(((open - first).num_seconds() + seconds - 1) / seconds);
                    }
                    continue;
                }
            }
            return Ok(instant.and_utc());
        }
        bail!("No upcoming start matches this schedule and business calendar")
    }
}

#[test]
fn local_recurrence() {
    let mut s = Schedule {
        at: "2026-03-06T09:00".into(),
        zone: "America/New_York".into(),
        repeat: "weekly".into(),
        days: vec![1, 5],
        ..Default::default()
    };
    let first = s.next(None, None).unwrap();
    assert_eq!(first.to_rfc3339(), "2026-03-06T14:00:00+00:00");
    assert_eq!(
        s.next(Some(first), None).unwrap().to_rfc3339(),
        "2026-03-09T13:00:00+00:00"
    );
    s.repeat = "days".into();
    assert!(s.next(None, None).is_err());
    s.every = 1;
    assert_eq!(
        s.next(Some(first), Some(&Calendar::default()))
            .unwrap()
            .day(),
        9
    );
    s.repeat = "monthly".into();
    s.day = 31;
    let march = s.next(None, None).unwrap();
    assert_eq!(s.next(Some(march), None).unwrap().month(), 5);
    for (unit, minutes) in [("minutes", 2), ("hours", 120)] {
        s.repeat = unit.into();
        s.every = 2;
        assert_eq!(
            s.next(Some(first), None).unwrap() - first,
            Duration::minutes(minutes)
        );
    }
}

#[test]
fn minute_start_across_closure() {
    let days = (1..=15).map(|d| format!("2026-03-{d:02}")).collect::<Vec<_>>();
    let cal = serde_json::from_value(serde_json::json!({
        "days":[1,2,3,4,5], "zone":"America/New_York", "holidays":days,
        "start":"09:00:00", "end":"17:00:00"
    })).unwrap();
    let s = Schedule {
        at: "2026-03-01T05:00:20".into(),
        zone: "UTC".into(),
        repeat: "minutes".into(),
        every: 1,
        ..Default::default()
    };
    assert_eq!(s.next(None, Some(&cal)).unwrap().to_rfc3339(), "2026-03-16T04:00:20+00:00");
}
