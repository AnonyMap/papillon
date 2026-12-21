use super::{err, Fields, Value, R};

const MAX_EVENTS: usize = 1000;

/// Each position describes one event. A single value applies to every
/// position, and an empty optional input still supplies null.
pub(super) fn rows(inputs: Fields) -> R<impl Iterator<Item = Fields>> {
    if inputs.is_empty() { return err("Choose fields for the event") }
    let mut count = 1;
    for input in inputs.values() {
        if let Value::List(items) = input {
            if items.len() <= 1 { continue }
            if count > 1 && items.len() != count {
                return err("Use the same number of values for each event list or one shared value")
            }
            count = items.len();
        }
    }
    if count > MAX_EVENTS { return err(format!("Write at most {MAX_EVENTS} events per record at once")) }
    Ok((0..count).map(move |i| inputs.iter().map(|(name, input)| {
        let value = match input {
            Value::List(items) if items.len() > 1 => items[i].clone(),
            Value::List(items) => items.first().cloned().unwrap_or_default(),
            v => v.clone(),
        };
        (name.clone(), value)
    }).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_include_nulls_and_share_single_values() {
        let inputs = Fields::from([
            ("note".into(), Value::list(vec![Value::Null, Value::text("sent")])),
            ("kind".into(), Value::list(vec![Value::Int(2), Value::Int(4)])),
            ("by".into(), Value::text("Jo")),
            ("source".into(), Value::list(vec![Value::Int(3)])),
            ("time".into(), Value::list(vec![])),
        ]);
        let events: Vec<_> = rows(inputs).unwrap().collect();
        assert_eq!(events.len(), 2);
        assert!(events[0]["note"].is_null());
        assert_eq!(events[1]["note"].to_text(), "sent");
        for (event, kind) in events.iter().zip(["2", "4"]) {
            assert_eq!(event["kind"].to_text(), kind);
            assert_eq!(event["by"].to_text(), "Jo");
            assert_eq!(event["source"].to_text(), "3");
            assert!(event["time"].is_null());
        }
    }

    #[test]
    fn empty_value_still_gives_one_event_but_a_mapping_is_required() {
        assert_eq!(rows(Fields::from([("note".into(), Value::list(vec![]))])).unwrap().count(), 1);
        assert!(rows(Fields::new()).is_err());
    }

    #[test]
    fn events_per_record_are_capped() {
        assert_eq!(rows(Fields::from([("kind".into(), Value::list(vec![Value::Int(2); 1000]))])).unwrap().count(), 1000);
        assert!(rows(Fields::from([("kind".into(), Value::list(vec![Value::Int(2); 1001]))])).is_err());
    }

    #[test]
    fn mismatched_lists_fail_before_the_first_event() {
        assert!(rows(Fields::from([
            ("kind".into(), Value::list(vec![Value::Int(2); 3])),
            ("note".into(), Value::list(vec![Value::Null; 2])),
        ])).is_err());
    }
}
