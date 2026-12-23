//! Compare the scheduler and the engine's actual job requests with a slow clock.
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime as Time};
use papillon_expr::{calendar::Calendar, value::Fields, zone, ExprError, Host};
use papillon_process::{model::*, schedule::Schedule, *};
use std::cell::Cell;

struct Random(u64);
impl Random {
    fn pick(&mut self, n: u32) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        (self.0 >> 32) as u32 % n
    }
}

// Each row gives both possible offsets in minutes, largest first. Try a
// round trip to find the earlier instant. In a gap retain the pre-gap offset.
const ZONES: [(&str, [i64; 2], [(u32, u32, u32); 2]); 3] = [
    ("America/New_York", [-240, -300], [(3, 10, 2), (11, 3, 1)]),
    ("Europe/London", [60, 0], [(3, 31, 1), (10, 27, 1)]),
    ("Australia/Lord_Howe", [660, 630], [(10, 6, 2), (4, 7, 1)]),
];

fn local(t: Time, z: usize) -> Time {
    t.and_utc()
        .with_timezone(&zone::parse(ZONES[z].0).unwrap())
        .naive_local()
}

fn instant(t: Time, z: usize) -> Time {
    let offsets = ZONES[z].1;
    let early = t - Duration::minutes(offsets[0]);
    if local(early, z) == t {
        early
    } else {
        t - Duration::minutes(offsets[1])
    }
}

#[test]
fn scheduled_starts() {
    let mut rng = Random(18124);
    for (z, (name, _, changes)) in ZONES.into_iter().enumerate() {
        for (month, day, hour) in changes.into_iter().chain([(1, 31, 23), (2, 29, 0)]) {
            for case in 0..60 {
                let unit = ["days", "minutes", "hours", "weekly", "monthly", "once"][case % 6];
                let minute = if hour == 1 { 30 + rng.pick(30) } else { rng.pick(30) };
                let target = NaiveDate::from_ymd_opt(2024, month, day)
                    .unwrap()
                    .and_hms_opt(hour, minute, 0)
                    .unwrap();
                let anchor = target - Duration::days(1);
                let n = if case < 6 { 1 } else { 1 + rng.pick(9) };
                let s = Schedule {
                    zone: name.into(),
                    at: anchor.format("%Y-%m-%dT%H:%M").to_string(),
                    repeat: unit.into(),
                    every: n,
                    day,
                    days: vec![target.weekday().number_from_monday(), 4],
                    ..Default::default()
                };
                if case == 0 {
                    let first = Schedule {
                        at: target.format("%Y-%m-%dT%H:%M").to_string(),
                        ..s.clone()
                    };
                    let expected = instant(target, z);
                    if local(expected, z) != target {
                        assert!(first.next(None, None).is_err());
                    } else {
                        assert_eq!(first.next(None, None).unwrap().naive_utc(), expected);
                    }
                }
                let cal_zone = rng.pick(3) as usize;
                let holiday = target.date() + Duration::days(i64::from(rng.pick(5)) - 2);
                let cal: Option<Calendar> = (case >= 6 && rng.pick(2) == 0).then(|| {
                    serde_json::from_value(serde_json::json!({
                        "zone":ZONES[cal_zone].0,"days":[1,2,3,4,5],"holidays":[holiday],
                        "start":"09:00:00","end":"17:00:00"
                    }))
                    .unwrap()
                });
                let open = |t| {
                    let d = local(t, cal_zone).date();
                    cal.is_none() || d.weekday().number_from_monday() <= 5 && d != holiday
                };
                let start = instant(anchor, z);
                let after = start + Duration::minutes(if case < 6 { 0 } else { i64::from(rng.pick(4320)) });
                if unit == "once" {
                    assert_eq!(s.next(None, cal.as_ref()).ok(), open(start).then_some(start.and_utc()));
                    continue;
                }
                let short = matches!(unit, "minutes" | "hours");
                let mut t = if short { start } else { anchor };
                let step = if short { Duration::minutes(1) } else { Duration::days(1) };
                let expected = (0..20000).find_map(|i| {
                    let at = t;
                    t += step;
                    let matches = match unit {
                        "minutes" | "days" => i % n == 0,
                        "hours" => i % (60 * n) == 0,
                        "weekly" => s.days.contains(&at.weekday().number_from_monday()),
                        _ => at.day() == day,
                    };
                    if !matches {
                        return None;
                    }
                    let utc = if short { at } else { instant(at, z) };
                    (utc > after && open(utc)).then_some(utc)
                });
                assert_eq!(
                    s.next(Some(after.and_utc()), cal.as_ref()).map(|d| d.naive_utc()).ok(),
                    expected,
                    "{s:?} after {after}"
                );
            }
        }
    }
}

struct Clock {
    zone: Cell<&'static str>,
    now: Cell<Time>,
    wake: Cell<Option<(i64, Time)>>,
    escalation: Cell<Option<Time>>,
}
impl Host for Clock {
    fn zone(&self) -> &str { self.zone.get() }
    fn now(&self) -> Time {
        self.now.get()
    }
}
impl RecordCheck for Clock {
    fn check_update(&self, _: &RecordUpdate, _: &Fields) -> Result<bool, ExprError> {
        unreachable!()
    }
}
impl ProcHost for Clock {
    fn create_task(&self, _: TaskSpec) -> Result<(), ExprError> {
        Ok(())
    }
    fn set_timer(&self, id: i64, at: Time) -> Result<(), ExprError> {
        assert!(self.wake.replace(Some((id, at))).is_none());
        Ok(())
    }
    fn set_escalation(&self, _: i64, _: usize, at: Time) -> Result<(), ExprError> {
        assert!(self.escalation.replace(Some(at)).is_none());
        Ok(())
    }
    fn start_sub(&self, _: &str, _: Fields, _: bool, _: i64) -> Result<Started, ExprError> {
        unreachable!()
    }
    fn smart_service(&self, _: &str, _: &Fields) -> Result<Fields, ExprError> {
        unreachable!()
    }
}

fn advance(mut t: Time, unit: &str, n: u32) -> Time {
    if unit == "months" {
        let day = t.day();
        for _ in 0..n {
            let month = t.month();
            while t.month() == month {
                t += Duration::days(1);
            }
        }
        while t.day() < day && (t + Duration::days(1)).month() == t.month() {
            t += Duration::days(1);
        }
    } else if matches!(unit, "minutes" | "hours") {
        for _ in 0..n * if unit == "hours" { 60 } else { 1 } {
            t += Duration::minutes(1);
        }
    } else {
        for _ in 0..n * if unit == "weeks" { 7 } else { 1 } {
            t += Duration::days(1);
        }
    }
    t
}

#[test]
fn task_delay_repeat_and_escalation() {
    let mut rng = Random(2402);
    for unit in ["minutes", "hours", "days", "weeks", "months"] {
        for i in 0..48 {
            let month = (i % 12 + 1) as u32;
            let date = NaiveDate::from_ymd_opt(2023 + i / 12, month, 1).unwrap();
            let start = (date + Duration::days(31))
                .with_day(1)
                .unwrap()
                .pred_opt()
                .unwrap()
                .and_hms_opt(rng.pick(24), rng.pick(60), 0)
                .unwrap();
            let n = 1 + rng.pick(12);
            let mut times = vec![start];
            for i in 0..4 {
                times.push(advance(times[i], unit, n));
            }
            check_waits("GMT", unit, n, &times);
        }
    }
}

#[test]
fn local_waits_against_zoneinfo() {
    let output = std::process::Command::new("python3")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/dates.py"))
        .output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let data = String::from_utf8(output.stdout).unwrap();
    assert_eq!(data.lines().count(), 765);
    for line in data.lines() {
        let mut fields = line.split_whitespace();
        let zone = fields.next().unwrap();
        let unit = fields.next().unwrap();
        let n = fields.next().unwrap().parse().unwrap();
        let times: Vec<_> = fields.map(|s| chrono::DateTime::from_timestamp(s.parse().unwrap(), 0).unwrap().naive_utc()).collect();
        check_waits(ZONES.iter().find(|z| z.0 == zone).unwrap().0, unit, n, &times);
    }
}

fn check_waits(zone: &'static str, unit: &str, n: u32, times: &[Time]) {
    let start = times[0];
    let amounts = vec![(unit.into(), n.to_string())];
    let task = Node {
        id: 1,
        kind: "internal.17".into(),
        assignees: vec![Assignee {
            kind: "user".into(),
            value: "ana".into(),
        }],
        timers: vec![Timer {
            amounts: amounts.clone(),
            ..Default::default()
        }],
        repeat: Some(Repeat {
            amounts: amounts.clone(),
            end: "count".into(),
            value: "3".into(),
        }),
        escalations: vec![Escalation {
            amounts,
            priority: "raise".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let scheduled = matches!(unit, "days" | "weeks");
    let begin = Node {
        schedule: scheduled.then(|| Schedule { zone: zone.into(), ..Default::default() }),
        kind: "core.0".into(),
        to: vec![Conn {
            to: 1,
            ..Default::default()
        }],
        ..Default::default()
    };
    let model = Model {
        nodes: vec![begin, task],
        ..Default::default()
    };
    let clock = Clock {
        zone: Cell::new(if scheduled { "GMT" } else { zone }),
        now: Cell::new(start),
        wake: Cell::new(None),
        escalation: Cell::new(None),
    };
    let e = Engine {
        model: &model,
        host: &clock,
        pid: 1,
        initiator: "ana".into(),
        started: start,
        name: String::new(),
    };
    let state = if scheduled { e.event_entry(0) } else { e.start() };
    let mut state = serde_json::from_value(serde_json::to_value(state).unwrap()).unwrap();
    let mut pvs = Fields::new();
    clock.zone.set("GMT"); // Another account may advance this process.
    e.run(&mut state, &mut pvs);
    for i in 0..3 {
        let (id, due) = clock.wake.take().unwrap();
        assert_eq!(due, times[i + 1], "{zone} {start} + {n} {unit}");
        clock.now.set(due);
        assert!(e.timer(&mut state, &mut pvs, id).unwrap());
        e.run(&mut state, &mut pvs);
        assert_eq!(
            clock.escalation.take(),
            Some(times[i + 2]),
            "{zone} {due} + {n} {unit}"
        );
    }
    assert!(clock.wake.get().is_none());
}

#[test]
fn working_hours_across_weekends_and_holidays() {
    use chrono::Timelike;
    use papillon_expr::{Ctx, Env, Value};
    use std::sync::Arc;
    struct Office(Arc<Calendar>);
    impl Host for Office {
        fn calendar(&self, _: &str) -> Result<Arc<Calendar>, ExprError> {
            Ok(self.0.clone())
        }
    }

    let mut rng = Random(2211);
    for (z, (name, _, changes)) in ZONES.into_iter().enumerate() {
        for (month, day, _) in changes {
            let change = NaiveDate::from_ymd_opt(2024, month, day).unwrap();
            let holiday = change.succ_opt().unwrap();
            let office = Office(Arc::new(
                serde_json::from_value(serde_json::json!({
                    "zone":name, "days":[1,2,3,4,5], "holidays":[holiday],
                    "start":"09:00:00", "end":"17:00:00"
                }))
                .unwrap(),
            ));
            let open =
                |t: Time| t.date() != holiday && t.weekday().number_from_monday() <= 5 && (9..17).contains(&t.hour());
            for i in 0..24 {
                let date = change + Duration::days(i64::from(rng.pick(7)) - 3);
                let from = date.and_hms_opt(rng.pick(24), rng.pick(60), 0).unwrap();
                let hours = (1 + rng.pick(16) as i64) * if i % 2 == 0 { 1 } else { -1 };
                let mut t = from;
                let mut left = hours.abs() * 60;
                while left > 0 {
                    if hours < 0 {
                        t -= Duration::minutes(1);
                    }
                    if open(t) {
                        left -= 1;
                    }
                    if hours > 0 {
                        t += Duration::minutes(1);
                    }
                }
                let env = Env::root();
                env.set("ri", "start", Value::DateTime(instant(from, z)));
                env.set("ri", "end", Value::DateTime(instant(t, z)));
                let ctx = Ctx::new(&office);
                let add = ctx.run(&format!("caladdhours(ri!start,{hours})"), &env).unwrap();
                assert_eq!(add, Value::DateTime(instant(t, z)), "{name} {from} + {hours}");
                let worked = ctx.run("calworkhours(ri!start,ri!end)", &env).unwrap();
                assert_eq!(worked, Value::Int(hours), "{name} {from} to {t}");
            }
        }
    }
}
