use crate::lexer::{lex, Tok, Token};
use crate::{ExprError, Result, Value};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: (usize, usize),
    /// Stable within one source text; used to key interface state.
    pub id: u32,
}

#[derive(Debug, Clone)]
pub struct Arg { pub name: Option<String>, pub value: Arc<Expr> }

#[derive(Debug, Clone)]
pub enum ExprKind {
    Lit(Value),
    List(Vec<Arc<Expr>>),
    Dict(Vec<(String, Arc<Expr>)>),
    /// Domain (lower case, may be empty) and name.
    Name(String, String),
    Ref(String),
    Call(Arc<Expr>, Vec<Arg>),
    Index(Arc<Expr>, Arc<Expr>),
    Dot(Arc<Expr>, String),
    Neg(Arc<Expr>),
    Percent(Arc<Expr>),
    Bin(&'static str, Arc<Expr>, Arc<Expr>),
    /// `_` inside a call makes a partially applied function.
    Blank,
}

/// Tallest tree accepted. Long chains such as 1+1+1 nest as deeply as brackets do, and every later
/// visit, including dropping the tree, recurses to its height.
const TALLEST: u32 = 1000;

struct P<'a> { t: Vec<Token>, i: usize, id: u32, len: usize, depth: u32, heights: Vec<u32>, _s: &'a str }

pub fn split_name(n: &str) -> (String, String) {
    match n.split_once('!') { Some((d, r)) => (d.to_lowercase(), if d.eq_ignore_ascii_case("a") { unversioned(r) } else { r }.to_string()), None => (String::new(), unversioned(n).to_string()) }
}
/// Appian keeps earlier versions of a function under names like `gridField_25r3`. They run as the current one.
pub fn unversioned(n: &str) -> &str {
    let Some((base, v)) = n.rsplit_once('_') else { return n };
    let b = v.as_bytes();
    let version = (4..=5).contains(&b.len()) && b[..2].iter().chain(&b[3..]).all(u8::is_ascii_digit) && b[2].eq_ignore_ascii_case(&b'r');
    if version && !base.is_empty() { base } else { n }
}

pub fn parse(src: &str) -> Result<Arc<Expr>> {
    let t: Vec<_> = lex(src)?.into_iter().filter(|t| !matches!(t.tok, Tok::Space | Tok::Comment)).collect();
    let mut p = P { t, i: 0, id: 0, len: src.len(), depth: 0, heights: vec![0], _s: src };
    if p.is("=") { p.i += 1; }
    if p.i >= p.t.len() { return Ok(p.mk(ExprKind::Lit(Value::Null), 0)); }
    let e = p.expr(0)?;
    if let Some(t) = p.t.get(p.i) {
        return Err(ExprError::at("Unexpected text here. A comma or operator may be missing before it", (t.start, t.end)));
    }
    Ok(e)
}

fn prec(op: &str) -> Option<u8> {
    Some(match op { "<<" => 1, "=" | "<>" | "<" | ">" | "<=" | ">=" => 2, "&" => 3, "+" | "-" => 4, "*" | "/" => 5, "^" => 6, _ => return None })
}

impl P<'_> {
    fn is(&self, op: &str) -> bool { matches!(self.t.get(self.i), Some(Token { tok: Tok::Op(o), .. }) if *o == op) }
    fn is_at(&self, i: usize, op: &str) -> bool { matches!(self.t.get(i), Some(Token { tok: Tok::Op(o), .. }) if *o == op) }
    fn pos(&self) -> usize { self.t.get(self.i).map_or(self.len, |t| t.start) }
    fn prev_end(&self) -> usize { if self.i == 0 { 0 } else { self.t[self.i - 1].end } }
    fn mk(&mut self, kind: ExprKind, start: usize) -> Arc<Expr> {
        self.id += 1;
        let of = |e: &Arc<Expr>| self.heights[e.id as usize];
        let below = match &kind {
            ExprKind::List(v) => v.iter().map(of).max().unwrap_or(0),
            ExprKind::Dict(v) => v.iter().map(|(_, e)| of(e)).max().unwrap_or(0),
            ExprKind::Call(f, args) => args.iter().map(|a| of(&a.value)).max().unwrap_or(0).max(of(f)),
            ExprKind::Index(a, b) | ExprKind::Bin(_, a, b) => of(a).max(of(b)),
            ExprKind::Dot(e, _) | ExprKind::Neg(e) | ExprKind::Percent(e) => of(e),
            ExprKind::Lit(_) | ExprKind::Name(..) | ExprKind::Ref(_) | ExprKind::Blank => 0,
        };
        self.heights.push(below + 1);
        Arc::new(Expr { kind, span: (start, self.prev_end().max(start)), id: self.id })
    }
    fn short(&self, e: &Arc<Expr>) -> Result<()> {
        if self.heights[e.id as usize] <= TALLEST { return Ok(()) }
        Err(ExprError::at("This expression is nested too deeply", (self.pos(), self.len)))
    }
    fn want(&mut self, op: &'static str) -> Result<()> {
        if self.is(op) { self.i += 1; return Ok(()); }
        let p = self.pos();
        Err(ExprError::at(format!("Expected {op} here"), (p, (p + 1).min(self.len))))
    }
    fn expr(&mut self, min: u8) -> Result<Arc<Expr>> {
        self.depth += 1;
        if self.depth > 250 { return Err(ExprError::at("This expression is nested too deeply", (self.pos(), self.len))); }
        let start = self.pos();
        let mut l = self.unary()?;
        while let Some(Token { tok: Tok::Op(o), .. }) = self.t.get(self.i) {
            let o = *o;
            let Some(p) = prec(o) else { break };
            if p <= min { break; }
            let at = (self.t[self.i].start, self.t[self.i].end);
            self.i += 1;
            let r = self.expr(p)?;
            l = self.mk(ExprKind::Bin(o, l, r), start);
            // Each operator in a chain adds a level, so name the likely cause
            if self.heights[l.id as usize] > TALLEST {
                let (mut run, mut x) = (0, &l);
                while let ExprKind::Bin(op, left, _) = &x.kind { if prec(op) != prec(o) { break } run += 1; x = left; }
                if run > TALLEST / 2 {
                    let hint = match o { "&" => "concat() or joinarray()", "+" => "sum()", "*" => "product()", _ => "a function that takes a list" };
                    return Err(ExprError::at(format!("This expression chains too many {o} operators. Use {hint} instead"), at));
                }
                return Err(ExprError::at("This expression is nested too deeply", at));
            }
        }
        self.depth -= 1;
        Ok(l)
    }
    fn unary(&mut self) -> Result<Arc<Expr>> {
        let mut minus = vec![];
        loop {
            if self.is("-") { minus.push(self.pos()) }
            // A leading = is allowed wherever a value is expected
            else if !self.is("=") && !self.is("+") { break }
            self.i += 1;
        }
        let mut e = self.postfix()?;
        for start in minus.into_iter().rev() {
            e = self.mk(ExprKind::Neg(e), start);
            self.short(&e)?;
        }
        Ok(e)
    }
    fn postfix(&mut self) -> Result<Arc<Expr>> {
        let start = self.pos();
        let mut e = self.atom()?;
        loop {
            self.short(&e)?;
            if self.is("(") {
                self.i += 1;
                let args = self.args()?;
                e = self.mk(ExprKind::Call(e, args), start);
            } else if self.is("[") {
                self.i += 1;
                let ix = self.expr(0)?;
                self.want("]")?;
                e = self.mk(ExprKind::Index(e, ix), start);
            } else if self.is(".") {
                self.i += 1;
                if self.is("[") { continue; } // x.[field] means x[field]
                let name = match self.t.get(self.i).map(|t| t.tok.clone()) {
                    Some(Tok::Name(n)) => n,
                    Some(Tok::Op("{")) => { // .fields.{uuid}name
                        let s = self.t[self.i].start;
                        while self.i < self.t.len() && !self.is("}") { self.i += 1; }
                        if let Some(Token { tok: Tok::Name(_), start, .. }) = self.t.get(self.i + 1) { if *start == self.t[self.i].end { self.i += 1; } }
                        self._s[s..self.t.get(self.i).map_or(self.len, |t| t.end)].to_string()
                    }
                    _ => { let p = self.pos(); return Err(ExprError::at("Expected a field name after the dot", (p, (p + 1).min(self.len)))); }
                };
                self.i += 1;
                e = self.mk(ExprKind::Dot(e, name), start);
            } else if self.is("%") {
                self.i += 1;
                e = self.mk(ExprKind::Percent(e), start);
            } else { return Ok(e); }
        }
    }
    /// `recordType!X.fields.title:` names an argument without quotes. Leaves the last part for the caller to skip.
    fn dotted_name(&mut self) -> Option<String> {
        let Tok::Name(n) = &self.t.get(self.i)?.tok else { return None };
        if !n.to_lowercase().starts_with("recordtype!") { return None }
        let (mut out, mut i) = (n.clone(), self.i);
        while self.is_at(i + 1, ".") { let Tok::Name(p) = &self.t.get(i + 2)?.tok else { return None }; out = format!("{out}.{p}"); i += 2; }
        if i == self.i || !self.is_at(i + 1, ":") { return None }
        self.i = i;
        Some(out)
    }
    fn args(&mut self) -> Result<Vec<Arg>> {
        let mut out = vec![];
        if self.is(")") { self.i += 1; return Ok(out); }
        loop {
            let name = if self.is_at(self.i + 1, ":") {
                match &self.t[self.i].tok { Tok::Name(n) => Some(n.clone()), Tok::Str(s) | Tok::Ref(s) => Some(s.clone()), _ => None }
            } else { self.dotted_name() };
            if name.is_some() { self.i += 2; }
            let value = if self.is(",") || self.is(")") { let p = self.pos(); self.mk(ExprKind::Lit(Value::Null), p) } else { self.expr(0)? };
            out.push(Arg { name, value });
            if self.is(",") {
                self.i += 1;
                if self.is(")") { self.i += 1; return Ok(out); } // trailing comma
                continue;
            }
            self.want(")")?;
            return Ok(out);
        }
    }
    fn atom(&mut self) -> Result<Arc<Expr>> {
        let start = self.pos();
        let Some(t) = self.t.get(self.i).cloned() else {
            return Err(ExprError::at("The expression ends too early: something is missing here", (self.len, self.len)));
        };
        self.i += 1;
        let k = match t.tok {
            Tok::Int(n) => ExprKind::Lit(Value::Int(n)),
            Tok::Dec(n) => ExprKind::Lit(Value::Dec(n)),
            Tok::Str(s) => ExprKind::Lit(Value::text(s)),
            Tok::Ref(r) => ExprKind::Ref(r),
            Tok::Name(n) => {
                let call = self.is("(");
                match n.to_ascii_lowercase().as_str() {
                    "true" if !call => ExprKind::Lit(Value::Bool(true)),
                    "false" if !call => ExprKind::Lit(Value::Bool(false)),
                    "null" if !call => ExprKind::Lit(Value::Null),
                    "_" => ExprKind::Blank,
                    _ => { let (d, r) = split_name(&n); ExprKind::Name(d, r) }
                }
            }
            Tok::Op("(") => { let e = self.expr(0)?; self.want(")")?; return Ok(e); }
            Tok::Op("{") => {
                if self.is("}") { self.i += 1; return Ok(self.mk(ExprKind::List(vec![]), start)); }
                let dict = self.is_at(self.i + 1, ":") && matches!(self.t[self.i].tok, Tok::Name(_) | Tok::Str(_) | Tok::Ref(_));
                if dict {
                    let mut f = vec![];
                    loop {
                        let k = match self.t.get(self.i).map(|t| t.tok.clone()) { Some(Tok::Name(n) | Tok::Str(n) | Tok::Ref(n)) => n, _ => { let p = self.pos(); return Err(ExprError::at("Expected a field name here", (p, (p + 1).min(self.len)))) } };
                        self.i += 1;
                        self.want(":")?;
                        f.push((k, self.expr(0)?));
                        if self.is(",") { self.i += 1; if !self.is("}") { continue; } }
                        self.want("}")?;
                        break;
                    }
                    ExprKind::Dict(f)
                } else {
                    let mut v = vec![];
                    loop {
                        v.push(self.expr(0)?);
                        if self.is(",") { self.i += 1; if !self.is("}") { continue; } }
                        self.want("}")?;
                        break;
                    }
                    ExprKind::List(v)
                }
            }
            _ => return Err(ExprError::at("Expected a value here", (t.start, t.end))),
        };
        Ok(self.mk(k, start))
    }
}

/// Visits every node of an expression tree.
pub fn walk(e: &Arc<Expr>, f: &mut impl FnMut(&Arc<Expr>)) {
    f(e);
    match &e.kind {
        ExprKind::List(v) => v.iter().for_each(|x| walk(x, f)),
        ExprKind::Dict(v) => v.iter().for_each(|(_, x)| walk(x, f)),
        ExprKind::Call(c, a) => { walk(c, f); a.iter().for_each(|x| walk(&x.value, f)) }
        ExprKind::Index(a, b) | ExprKind::Bin(_, a, b) => { walk(a, f); walk(b, f) }
        ExprKind::Dot(a, _) | ExprKind::Neg(a) | ExprKind::Percent(a) => walk(a, f),
        _ => {}
    }
}

#[test]
fn versions_of_functions() {
    assert_eq!(split_name("a!gridField_25r3"), ("a".into(), "gridField".into()));
    assert_eq!(split_name("leftb_26R8"), ("".into(), "leftb".into()));
    for kept in ["rule!grid_25r3", "a!decisiondesigner_cache", "my_25x3", "a!_25r3", "x_2025r3", "é_25r€"] { assert_eq!(split_name(kept).1, kept.split_once('!').map_or(kept, |p| p.1)) }
}
