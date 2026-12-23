//! Three-way merge of Designer inputs. Only the rebased request goes through
//! the ordinary validation and XML writer, against the current object.
use crate::http::deny;
use anyhow::Result;
use serde_json::Value as J;

pub fn conflict<T>() -> Result<T> {
    deny(409, "A newer version conflicts with your edits or the original version is unavailable. Reload to see the saved changes.")
}

fn combine(base: &J, current: &J, mine: &J) -> Result<J> {
    if current == base || current == mine { return Ok(mine.clone()) }
    if mine == base { return Ok(current.clone()) }
    match (base, current, mine) {
        (J::Object(b), J::Object(c), J::Object(m)) => {
            let mut result = c.clone();
            for key in b.keys().chain(m.keys().filter(|k| !b.contains_key(*k))) {
                let (old, now, new) = (b.get(key), c.get(key), m.get(key));
                if new == old { continue }
                if now == old || now == new {
                    if let Some(v) = new { result.insert(key.clone(), v.clone()); } else { result.remove(key); }
                } else if let (Some(x), Some(y), Some(z)) = (old, now, new) {
                    result.insert(key.clone(), combine(x, y, z)?);
                } else { return conflict() }
            }
            Ok(J::Object(result))
        }
        (J::Array(b), J::Array(c), J::Array(m)) if b.len() == c.len() && b.len() == m.len() => {
            // Never match a moved, deleted or anonymous item by position.
            let stable = ["uuid", "id", "url", "name"].into_iter()
                .find(|&k| b.iter().any(|x| x.get(k).is_some())).is_some_and(|k| {
                let mut seen = std::collections::HashSet::new();
                b.iter().enumerate().all(|(i,x)| (x[k].is_number() || x[k].as_str().is_some_and(|s| !s.is_empty()))
                    && seen.insert(x[k].to_string()) && x[k] == c[i][k] && x[k] == m[i][k])
            });
            if !stable { return conflict() }
            Ok(J::Array((0..b.len()).map(|i| combine(&b[i], &c[i], &m[i])).collect::<Result<_>>()?))
        }
        _ => conflict(),
    }
}

// Two people changing the same expression conflict, even on different lines: a merge of lines can parse
// and still be wrong, such as one renaming a local variable another has just started using
fn expression(base: &J, current: &J, mine: &J) -> Result<J> { combine(base, current, mine) }

pub fn rebase(base: &J, current: &J, request: &J) -> Result<J> {
    let mut j = request.clone();
    let (b, c) = (&base["data"], &current["data"]);
    if base["parent"] != current["parent"] ||
        !crate::studio::security_areas(base["kind"].as_str().unwrap_or(""), b, c).is_empty() {
        return conflict()
    }
    let Some(parts) = j.as_object_mut() else { return conflict() };
    for (section, change) in parts {
        match section.as_str() {
            "version" => continue,
            "model" | "table" => *change = combine(&base[section], &current[section], change)?,
            "change" | "lists" | "report" | "translations" => {
                let Some(values) = change.as_object_mut() else { return conflict() };
                for (k, v) in values {
                    if section != "change" {
                        // Security can't have changed since the base (checked above), so an unchanged copy merges
                        if b.get(k).is_none() || (section == "lists" &&
                            matches!(k.as_str(), "rowSecurity" | "recordSecurity" | "fieldSecurity") && *v != b[k]) {
                            return conflict()
                        }
                        *v = combine(&b[k], &c[k], v)?;
                        continue
                    }
                    match k.as_str() {
                        "name" | "description" => *v = combine(&base[k], &current[k], v)?,
                        "expression" => {
                            let key = if b.get("definition").is_some() { "definition" } else { "expression" };
                            *v = expression(&b[key], &c[key], v)?;
                        }
                        "params" | "value" => *v = combine(&b[k], &c[k], v)?,
                        "fields" => {
                            let Some(fields) = v.as_object_mut() else { return conflict() };
                            for (tag, value) in fields {
                                let key = match tag.as_str() {
                                    "listViewTemplateExpr" => "listExpr", "defaultFiltersExpr" => "filterExpr",
                                    "pluralName" => "plural", "parentUuid" => continue,
                                    other => other,
                                };
                                let (from,to) = if b["settings"].get(key).is_some() { (&b["settings"], &c["settings"]) } else { (b,c) };
                                if from.get(key).is_none() || to.get(key).is_none() { return conflict() }
                                *value = combine(&from[key], &to[key], value)?;
                            }
                        }
                        _ => return conflict(),
                    }
                }
            }
            // Secrets and access decisions must always use a fresh version.
            _ => return conflict(),
        }
    }
    Ok(j)
}

#[test]
fn independent_edits() {
    use serde_json::json;
    let base = json!("a\nb\nc");
    assert!(expression(&base, &json!("A\nb\nc"), &json!("a\nb\nC")).is_err());
    assert_eq!(expression(&base, &json!("A\nb\nc"), &base).unwrap(), "A\nb\nc");
    assert!(expression(&base, &json!("A\nb\nc"), &json!("B\nb\nc")).is_err());
    assert!(expression(&base, &json!("a\nb\nc\nd"), &json!("new")).is_err());
    let b = json!([{"id":1,"n":1},{"id":2,"n":2}]);
    let c = json!([{"id":1,"n":3},{"id":2,"n":2}]);
    let m = json!([{"id":1,"n":1},{"id":2,"n":4}]);
    assert_eq!(combine(&b,&c,&m).unwrap(),json!([{"id":1,"n":3},{"id":2,"n":4}]));
    assert!(combine(&b,&c,&json!([m[1],m[0]])).is_err());
}
