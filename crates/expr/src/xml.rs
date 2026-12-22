//! Plain XML, with one element per field and an item element per list entry.
use crate::{functions::fits, ExprError, Result, Value};

pub fn write(v: &Value, pretty: bool, name: &str, namespace: &str) -> Result<Value> {
    let mut xml = Writer { out: String::new(), pretty };
    xml.element(if name.is_empty() { "value" } else { name }, v, namespace, 0)?;
    Ok(Value::text(xml.out))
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
        if !chars.next().is_some_and(|c| c == '_' || c.is_alphabetic())
            || !chars.all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.')) {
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
                for (key, value) in fields.iter() { self.element(key, value, "", depth + 1)? }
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
        self.out += "</";
        self.out += name;
        self.out.push('>');
        fits(self.out.len())
    }
}
