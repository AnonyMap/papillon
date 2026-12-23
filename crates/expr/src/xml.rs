//! One element per top-level value. Nested lists use item elements.
use crate::{functions::fits, ExprError, Result, Value};

const XSD: &str = "http://www.w3.org/2001/XMLSchema";
const SYSTEM: &str = "http://www.appian.com/ae/types/2009";

fn system_type(v: &Value) -> Option<&'static str> {
    let Value::Map(fields) = v else { return None };
    let Value::Text(tag) = fields.get("#t")? else { return None };
    Some(match &**tag {
        "pagingInfo" => "PagingInfo", "sortInfo" => "SortInfo", "dataSubset" => "DataSubset",
        "labelValue" => "LabelValue", "labelValueTable" => "LabelValueTable",
        _ => return None,
    })
}

// Use the same primitive types as the package writer. Record identifiers
// without a qualified type name need a safe fallback.
fn root(v: &Value) -> (&str, &str) {
    match v {
        Value::Text(_) => ("string", XSD), Value::Bool(_) => ("boolean", XSD),
        Value::Int(_) => ("int", XSD), Value::Dec(_) => ("double", XSD),
        Value::Date(_) => ("date", XSD), Value::DateTime(_) => ("dateTime", XSD), Value::Time(_) => ("time", XSD),
        Value::Typed(ty, _) => ty.strip_prefix('{').and_then(|t| t.split_once('}'))
            .map_or(("value", ""), |(ns, name)| (name, ns)),
        Value::Map(_) => (system_type(v).unwrap_or("Dictionary"), SYSTEM),
        _ => ("value", ""),
    }
}

fn option(v: &Value) -> Result<Option<&str>> {
    match v {
        Value::Null => Ok(None), Value::Text(s) => Ok(Some(s)),
        _ => Err(ExprError::new("The XML name and namespace must be text")),
    }
}

pub fn write(v: &Value, pretty: bool, name: &Value, namespace: &Value, plain: bool) -> Result<Value> {
    let name = option(name)?.filter(|s| !s.is_empty());
    let namespace = option(namespace)?;
    if matches!(namespace, Some("http://www.w3.org/XML/1998/namespace" | "http://www.w3.org/2000/xmlns/")) {
        return Err(ExprError::new("Reserved XML namespace"))
    }
    let mut xml = Writer { out: String::new(), pretty };
    // Keep Papillon's a!toXml single-root form. Appian toxml returns a fragment for a list.
    let items = match v { Value::List(items) if !plain => items.as_slice(), _ => std::slice::from_ref(v) };
    for item in items {
        let (tag, ns) = if plain { ("value", "") } else { root(item) };
        if !xml.out.is_empty() { xml.indent(0) }
        xml.element(name.unwrap_or(tag), item, namespace.unwrap_or(ns), 0)?;
    }
    Ok(Value::text(xml.out))
}

// XML 1.0 NameStartChar, excluding the namespace separator.
fn name_start(c: char) -> bool {
    matches!(c as u32, 65..=90 | 95 | 97..=122 | 0xc0..=0xd6 | 0xd8..=0xf6 | 0xf8..=0x2ff |
        0x370..=0x37d | 0x37f..=0x1fff | 0x200c..=0x200d | 0x2070..=0x218f | 0x2c00..=0x2fef |
        0x3001..=0xd7ff | 0xf900..=0xfdcf | 0xfdf0..=0xfffd | 0x10000..=0xeffff)
}

struct Writer { out: String, pretty: bool }

impl Writer {
    fn escape(&mut self, s: &str) -> Result<()> {
        for c in s.chars() {
            match c {
                '&' => self.out += "&amp;", '<' => self.out += "&lt;", '>' => self.out += "&gt;",
                '"' => self.out += "&quot;", '\'' => self.out += "&apos;",
                '\r' => self.out += "&#13;", '\n' => self.out += "&#10;", '\t' => self.out += "&#9;",
                '\0'..='\x1f' | '\u{fffe}' | '\u{ffff}' => return Err(ExprError::new("Invalid XML character")),
                _ => self.out.push(c),
            }
            fits(self.out.len())?;
        }
        Ok(())
    }

    fn indent(&mut self, depth: usize) {
        if self.pretty { self.out.push('\n'); self.out += &"  ".repeat(depth) }
    }

    fn element(&mut self, name: &str, v: &Value, namespace: &str, depth: usize) -> Result<()> {
        let mut chars = name.chars();
        if !chars.next().is_some_and(name_start)
            || !chars.all(|c| name_start(c) || matches!(c as u32, 45 | 46 | 48..=57 | 0xb7 | 0x300..=0x36f | 0x203f..=0x2040)) {
            return Err(ExprError::new("Expected a valid unprefixed XML name"))
        }
        fits(self.out.len() + name.len() * 2 + 5)?;
        if depth > 0 { self.indent(depth) }
        self.out.push('<');
        self.out += name;
        if !namespace.is_empty() {
            self.out += " xmlns=\"";
            self.escape(namespace)?;
            self.out.push('"');
        }
        self.out.push('>');
        match v {
            Value::List(items) => {
                for item in items.iter() { self.element("item", item, "", depth + 1)? }
                if !items.is_empty() { self.indent(depth) }
            }
            Value::Map(fields) | Value::Typed(_, fields) => {
                for (key, value) in fields.iter() {
                    if key == "#t" && system_type(v).is_some() { continue }
                    self.element(key, value, "", depth + 1)?
                }
                if !fields.is_empty() { self.indent(depth) }
            }
            Value::Date(d) => self.out += &d.to_string(),
            Value::DateTime(d) => self.out += &d.format("%Y-%m-%dT%H:%M:%S%.fZ").to_string(),
            Value::Time(t) => self.out += &t.to_string(),
            Value::Dec(d) => self.out += &d.to_string(),
            Value::Bool(b) => self.out += &b.to_string(),
            Value::Text(s) => self.escape(s)?,
            _ => self.escape(&v.to_text())?,
        }
        fits(self.out.len() + name.len() + 3)?;
        self.out += "</";
        self.out += name;
        self.out.push('>');
        Ok(())
    }
}
