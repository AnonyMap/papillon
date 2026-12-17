//! Compact server-side storage for large query results kept between screen events.
use crate::{value::Fields, Value};
use serde_json::Value as J;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

// Hash large dependencies without formatting an entire JSON document for
// every derived local. Match the millisecond precision of persisted dates.
pub(crate) fn hash_dependency(v: &Value, h: &mut impl Hasher) {
    std::mem::discriminant(v).hash(h);
    match v {
        Value::Null => (),
        Value::Bool(x) => x.hash(h),
        Value::Int(x) => x.hash(h),
        Value::Dec(x) => x.to_bits().hash(h),
        Value::Text(x) => x.hash(h),
        Value::Date(x) => x.hash(h),
        Value::DateTime(x) => x.and_utc().timestamp_millis().hash(h),
        Value::Obj(x) => (&x.kind, &x.id).hash(h),
        Value::List(xs) => { xs.len().hash(h); for x in xs.iter() { hash_dependency(x, h) } }
        Value::Typed(_, fields) | Value::Map(fields) => {
            if let Value::Typed(ty, _) = v { ty.hash(h) }
            fields.len().hash(h);
            for (name, x) in fields.iter() { name.hash(h); hash_dependency(x, h) }
        }
        _ => v.to_storage().to_string().hash(h),
    }
}

// Large entity grids often retain the same rows in several locals. Store column
// names and constant values once per list. Slot 3 is outside expression data,
// so a user map cannot impersonate the compact representation.
fn table_state(v: &Value) -> Option<J> {
    let Value::List(rows) = v else { return None };
    if rows.len() < 128 { return None }
    let Value::Typed(ty, first) = rows.first()? else { return None };
    if first.is_empty() || !rows.iter().all(|r| matches!(r, Value::Typed(t, fields)
        if t == ty && fields.keys().eq(first.keys()))) { return None }
    let mut columns = vec![];
    for (i, (key, value)) in first.iter().enumerate() {
        let cells = || rows.iter().map(|row| &row.fields().unwrap()[i]);
        let values = if cells().all(|cell| same_cell(value, cell)) {
            vec![value.to_storage()]
        } else { cells().map(Value::to_storage).collect() };
        columns.push(J::Array(vec![J::String(key.clone()), J::Array(values)]));
    }
    Some(J::Array(vec![J::String(ty.to_string()), J::from(rows.len()), J::Array(columns)]))
}

fn same_cell(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Text(x), Value::Text(y)) => x == y,
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Date(x), Value::Date(y)) => x == y,
        (Value::DateTime(x), Value::DateTime(y)) => x == y,
        (Value::Obj(x), Value::Obj(y)) => x == y,
        _ => false,
    }
}

fn table_value(j: &J) -> Option<Value> {
    let ty: Arc<str> = Arc::from(j[0].as_str()?);
    let count = usize::try_from(j[1].as_u64()?).ok()?;
    let columns = j[2].as_array()?;
    let mut rows = (0..count).map(|_| Fields::with_capacity(columns.len())).collect::<Vec<_>>();
    for col in columns {
        let name = col[0].as_str()?;
        let cells = col[1].as_array()?;
        if cells.len() == 1 {
            let v = Value::from_storage(&cells[0]);
            for row in &mut rows { row.insert(name.into(), v.clone()); }
        } else {
            if cells.len() != count { return None }
            for (row, cell) in rows.iter_mut().zip(cells) { row.insert(name.into(), Value::from_storage(cell)); }
        }
    }
    Some(Value::list(rows.into_iter().map(|r| Value::Typed(ty.clone(), Arc::new(r))).collect()))
}

#[derive(Default)]
pub(crate) struct Tables<'a> {
    pub data: Vec<J>,
    // The values outlive this encoder. Only share lists with the same immutable rows.
    sources: Vec<&'a [Value]>,
}

impl<'a> Tables<'a> {
    fn intern(&mut self, v: &'a Value) -> Option<usize> {
        let Value::List(rows) = v else { return None };
        if rows.len() < 128 { return None }
        for (id, seen) in self.sources.iter().enumerate() {
            if seen.len() == rows.len() && seen.iter().zip(rows.iter()).all(|(a, b)| {
                matches!((a, b), (Value::Typed(t, x), Value::Typed(u, y)) if t == u && Arc::ptr_eq(x, y))
            }) { return Some(id) }
        }
        self.data.push(table_state(v)?);
        self.sources.push(rows);
        Some(self.data.len() - 1)
    }

    pub fn pack(&mut self, v: &'a Value) -> Option<J> {
        if let Some(id) = self.intern(v) { return Some(J::from(id)) }
        // Reports also keep groups of rows inside a list of maps.
        let Value::List(groups) = v else { return None };
        if !groups.iter().all(|g| matches!(g, Value::Map(m) if m.keys().all(|k| !k.starts_with('$')))) { return None }
        if !groups.iter().any(|g| g.fields().unwrap().values().any(|v| matches!(v, Value::List(xs) if xs.len() >= 128))) { return None }
        let mut any = false;
        let mut out = vec![];
        for group in groups.iter() {
            let mut fields = vec![];
            for (name, x) in group.fields()?.iter() {
                let mut field = vec![J::String(name.clone())];
                if let Some(id) = self.intern(x) {
                    any = true;
                    field.extend([J::Null, J::from(id)]);
                } else { field.push(x.to_storage()); }
                fields.push(J::Array(field));
            }
            out.push(J::Array(fields));
        }
        any.then_some(J::Array(out))
    }

    pub fn read(data: &J) -> Vec<Value> {
        data.as_array().into_iter().flatten().map(|j| table_value(j).unwrap_or_default()).collect()
    }

    pub fn unpack(slot: &J, tables: &[Value]) -> Option<Value> {
        if let Some(id) = slot.as_u64() { return tables.get(id as usize).cloned() }
        let mut groups = vec![];
        for group in slot.as_array()? {
            let mut fields = Fields::new();
            for field in group.as_array()? {
                let v = match field[2].as_u64() {
                    Some(id) => tables.get(id as usize)?.clone(),
                    None => Value::from_storage(&field[1]),
                };
                fields.insert(field[0].as_str()?.into(), v);
            }
            groups.push(Value::map(fields));
        }
        Some(Value::list(groups))
    }
}

#[test]
fn shared_table_round_trip() {
    use crate::UiState;
    let rows = Value::list((0..160).map(|id| Value::Typed("Item".into(), Arc::new([
        ("key".into(), Value::Int(id)), ("fixed".into(), Value::text("Same")),
        ("optional".into(), if id == 159 { Value::Bool(true) } else { Value::Null }),
    ].into_iter().collect()))).collect());
    let groups = Value::list(vec![Value::map([("members".into(), rows.clone()), ("label".into(), Value::text("A"))].into_iter().collect())]);
    let mut state = UiState::default();
    state.vars.insert("local".into(), [("all".into(), (rows.clone(), 1)), ("groups".into(), (groups, 2))].into_iter().collect());
    let json = state.to_json();
    assert_eq!(json["#tables"].as_array().unwrap().len(), 1);
    let restored = UiState::from_json(&json);
    assert_eq!(restored.vars, state.vars);
    assert_eq!(restored.to_json(), json);
    let legacy = serde_json::json!({"local":{"all":[rows.to_storage(),"1"]}});
    assert_eq!(UiState::from_json(&legacy).vars["local"]["all"].0, rows);
}
