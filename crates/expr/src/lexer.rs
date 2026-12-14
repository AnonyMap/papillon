use crate::{ExprError, Result};

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    Int(i64),
    Dec(f64),
    Str(String),
    /// `#"..."`: a reference stored by UUID.
    Ref(String),
    /// A possibly domain-qualified name: `local!x`, `if`, `'recordType!{..}X.fields.{..}y'`.
    Name(String),
    Op(&'static str),
    Comment,
    Space,
}

#[derive(Debug, Clone)]
pub struct Token { pub tok: Tok, pub start: usize, pub end: usize }

fn quoted(src: &str, open: usize, q: u8) -> Result<(String, usize)> {
    let b = src.as_bytes();
    let mut i = open + 1;
    let mut out = String::new();
    let mut seg = i;
    while i < b.len() {
        if b[i] == q {
            out.push_str(&src[seg..i]);
            if b.get(i + 1) == Some(&q) { out.push(q as char); i += 2; seg = i; continue; }
            return Ok((out, i + 1));
        }
        i += 1;
    }
    Err(ExprError::at("This text is never closed: a quote is missing", (open, src.len())))
}

fn name_char(c: char) -> bool { c.is_alphanumeric() || c == '_' }

/// Splits a source string into tokens that cover every byte, so text can be rewritten in place.
pub fn lex(src: &str) -> Result<Vec<Token>> {
    let b = src.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        let start = i;
        let c = src[i..].chars().next().unwrap();
        let tok = if c.is_whitespace() || c == '\u{feff}' {
            while let Some(c) = src[i..].chars().next() {
                if !(c.is_whitespace() || c == '\u{feff}') { break; }
                i += c.len_utf8();
            }
            Tok::Space
        } else if src[i..].starts_with("/*") {
            match src[i + 2..].find("*/") {
                Some(n) => i += n + 4,
                None => return Err(ExprError::at("This comment is never closed: */ is missing", (start, src.len()))),
            }
            Tok::Comment
        } else if c == '"' {
            let (s, e) = quoted(src, i, b'"')?; i = e; Tok::Str(s)
        } else if c == '\'' {
            let (s, e) = quoted(src, i, b'\'')?; i = e; Tok::Name(s)
        } else if c == '#' && b.get(i + 1) == Some(&b'"') {
            let (s, e) = quoted(src, i + 1, b'"')?; i = e; Tok::Ref(s)
        } else if c.is_ascii_digit() || (c == '.' && b.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let mut dec = false;
            while i < b.len() {
                if b[i].is_ascii_digit() { i += 1; }
                else if b[i] == b'.' && !dec && b.get(i + 1).is_some_and(|d| d.is_ascii_digit()) { dec = true; i += 1; }
                else { break; }
            }
            if i < b.len() && (b[i] | 32) == b'e' {
                let mut j = i + 1;
                if j < b.len() && (b[j] == b'+' || b[j] == b'-') { j += 1; }
                if j < b.len() && b[j].is_ascii_digit() {
                    while j < b.len() && b[j].is_ascii_digit() { j += 1; }
                    i = j; dec = true;
                }
            }
            let t = &src[start..i];
            match t.parse::<i64>() { Ok(n) if !dec => Tok::Int(n), _ => Tok::Dec(t.parse().map_err(|_| ExprError::at("Not a number", (start, i)))?) }
        } else if name_char(c) {
            while let Some(c) = src[i..].chars().next() {
                if name_char(c) { i += c.len_utf8(); }
                else if c == '!' {
                    i += 1;
                    // type!{namespace}Name and recordType!{uuid}Name carry a braced qualifier
                    if src[i..].starts_with('{') && matches!(src[start..i].to_ascii_lowercase().as_str(), "type!" | "recordtype!") {
                        i += src[i..].find('}').ok_or_else(|| ExprError::at("} is missing", (start, src.len())))? + 1;
                    }
                }
                else { break; }
            }
            Tok::Name(src[start..i].to_string())
        } else {
            let two = src.get(i..i + 2).unwrap_or("");
            let op = match two {
                "<>" => "<>", "<<" => "<<", "<=" => "<=", ">=" => ">=",
                _ => match c {
                    '+' => "+", '-' => "-", '*' => "*", '/' => "/", '^' => "^", '%' => "%", '&' => "&",
                    '=' => "=", '<' => "<", '>' => ">", '(' => "(", ')' => ")", '{' => "{", '}' => "}",
                    '[' => "[", ']' => "]", ',' => ",", ':' => ":", '.' => ".",
                    _ => return Err(ExprError::at(format!("Unexpected character: {c}"), (start, start + c.len_utf8()))),
                },
            };
            i += op.len();
            Tok::Op(op)
        };
        out.push(Token { tok, start, end: i });
    }
    Ok(out)
}
