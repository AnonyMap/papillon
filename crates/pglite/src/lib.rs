//! The part of the `postgres` crate that Papillon uses, for a PostgreSQL that runs beside it in
//! the browser (PGlite). Only the browser build uses this. The page passes protocol messages
//! between the two, and everything is synchronous.
//!
//! There is one database session, so a transaction started inside another becomes a savepoint.
#![cfg(target_arch = "wasm32")]
use bytes::BytesMut;
use fallible_iterator::FallibleIterator;
use postgres_protocol::message::{backend::Message, frontend};
use postgres_types::{Format, FromSql, IsNull, ToSql, Type};
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicUsize, Ordering};

pub mod types { pub use postgres_types::{FromSql, Kind, ToSql, Type}; }

#[link(wasm_import_module = "papillon")]
extern "C" {
    /// Sends protocol messages and returns the length of the answer
    fn pg_send(p: *const u8, n: usize) -> usize;
    /// Copies that answer
    fn pg_take(p: *mut u8);
}
fn talk(m: &BytesMut) -> Result<Vec<Message>, Error> {
    // Safety: the page only reads `n` bytes, and then writes exactly the length it returned
    let mut b = BytesMut::zeroed(unsafe { pg_send(m.as_ptr(), m.len()) });
    unsafe { pg_take(b.as_mut_ptr()) }
    let (mut out, mut bad) = (vec![], None);
    while let Some(x) = Message::parse(&mut b)? {
        if let Message::ErrorResponse(e) = &x {
            let mut d = DbError::default();
            let mut f = e.fields();
            while let Some(f) = f.next()? { let v = String::from_utf8_lossy(f.value_bytes()).into_owned(); match f.type_() { b'M' => d.message = v, b'C' => d.code = v, _ => {} } }
            bad.get_or_insert(d);
        }
        out.push(x);
    }
    match bad { Some(d) => Err(Error::Db(d)), None => Ok(out) }
}

#[derive(Debug, Default)]
pub struct DbError { message: String, code: String }
impl DbError { pub fn message(&self) -> &str { &self.message } pub fn code(&self) -> &str { &self.code } }
#[derive(Debug)]
pub enum Error { Db(DbError), Other(String) }
impl Error { pub fn as_db_error(&self) -> Option<&DbError> { if let Error::Db(d) = self { Some(d) } else { None } } }
impl std::fmt::Display for Error { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { match self { Error::Db(d) => write!(f, "{} ({})", d.message, d.code), Error::Other(m) => f.write_str(m) } } }
impl std::error::Error for Error {}
impl From<std::io::Error> for Error { fn from(e: std::io::Error) -> Self { Error::Other(e.to_string()) } }

pub struct Row { cols: std::sync::Arc<Vec<(String, Type)>>, vals: Vec<Option<Vec<u8>>> }
pub trait RowIndex { fn find(&self, r: &Row) -> Option<usize>; }
impl RowIndex for usize { fn find(&self, r: &Row) -> Option<usize> { (*self < r.vals.len()).then_some(*self) } }
impl RowIndex for &str { fn find(&self, r: &Row) -> Option<usize> { r.cols.iter().position(|c| c.0 == *self) } }
impl Row {
    pub fn columns(&self) -> &[(String, Type)] { &self.cols }
    pub fn try_get<'a, I: RowIndex + std::fmt::Display, T: FromSql<'a>>(&'a self, i: I) -> Result<T, Error> {
        let n = i.find(self).ok_or_else(|| Error::Other(format!("no column {i}")))?;
        let t = &self.cols[n].1;
        if !T::accepts(t) { return Err(Error::Other(format!("column {i} is {t}, which doesn't fit"))) }
        T::from_sql_nullable(t, self.vals[n].as_deref()).map_err(|e| Error::Other(format!("column {i}: {e}")))
    }
    /// Like the original, this panics when the column or its type is wrong
    pub fn get<'a, I: RowIndex + std::fmt::Display, T: FromSql<'a>>(&'a self, i: I) -> T {
        self.try_get(i).unwrap_or_else(|e| panic!("{e}"))
    }
}

/// How many transactions are open, one inside another
static DEPTH: AtomicUsize = AtomicUsize::new(0);
pub struct Client(());
type Args<'a> = &'a [&'a (dyn ToSql + Sync)];
impl Client {
    fn run(&mut self, sql: &str, args: Args) -> Result<(Vec<Row>, u64), Error> {
        let mut b = BytesMut::new();
        frontend::parse("", sql, [], &mut b)?; frontend::describe(b'S', "", &mut b)?; frontend::sync(&mut b);
        let (mut types, mut cols) = (vec![], vec![]);
        for m in talk(&b)? {
            let ty = |o| Type::from_oid(o).unwrap_or(Type::TEXT);
            match m {
                Message::ParameterDescription(p) => types = p.parameters().map(|o| Ok(ty(o))).collect()?,
                Message::RowDescription(r) => cols = r.fields().map(|f| Ok((f.name().to_string(), ty(f.type_oid())))).collect()?,
                _ => {}
            }
        }
        if types.len() != args.len() { return Err(Error::Other(format!("the statement needs {} values and got {}", types.len(), args.len()))) }
        let mut b = BytesMut::new();
        let fmt: Vec<i16> = args.iter().zip(&types).map(|(a, t)| matches!(a.encode_format(t), Format::Binary) as i16).collect();
        frontend::bind("", "", fmt, args.iter().zip(&types), |(a, t), b| match a.to_sql_checked(t, b)? { IsNull::Yes => Ok(postgres_protocol::IsNull::Yes), IsNull::No => Ok(postgres_protocol::IsNull::No) }, [1i16], &mut b)
            .map_err(|e| match e { frontend::BindError::Conversion(e) => Error::Other(e.to_string()), frontend::BindError::Serialization(e) => e.into() })?;
        frontend::execute("", 0, &mut b)?; frontend::sync(&mut b);
        let (cols, mut rows, mut n) = (std::sync::Arc::new(cols), vec![], 0);
        for m in talk(&b)? {
            match m {
                Message::DataRow(d) => { let buf = d.buffer(); let vals = d.ranges().map(|r| Ok(r.map(|r| buf[r].to_vec()))).collect()?; rows.push(Row { cols: cols.clone(), vals }) }
                Message::CommandComplete(c) => n = c.tag()?.rsplit(' ').next().and_then(|x| x.parse().ok()).unwrap_or(0),
                _ => {}
            }
        }
        Ok((rows, n))
    }
    fn simple(&mut self, sql: &str) -> Result<(), Error> { let mut b = BytesMut::new(); frontend::query(sql, &mut b)?; talk(&b).map(|_| ()) }
    pub fn query(&mut self, sql: &str, args: Args) -> Result<Vec<Row>, Error> { Ok(self.run(sql, args)?.0) }
    pub fn query_opt(&mut self, sql: &str, args: Args) -> Result<Option<Row>, Error> { let mut r = self.query(sql, args)?; if r.len() > 1 { return Err(Error::Other("query returned an unexpected number of rows".into())) } Ok(r.pop()) }
    pub fn query_one(&mut self, sql: &str, args: Args) -> Result<Row, Error> { self.query_opt(sql, args)?.ok_or_else(|| Error::Other("query returned an unexpected number of rows".into())) }
    pub fn execute(&mut self, sql: &str, args: Args) -> Result<u64, Error> { Ok(self.run(sql, args)?.1) }
    pub fn simple_query(&mut self, sql: &str) -> Result<(), Error> { self.simple(sql) }
    pub fn batch_execute(&mut self, sql: &str) -> Result<(), Error> {
        let n = DEPTH.load(Ordering::Relaxed);
        match sql.trim() {
            "begin" => { self.simple(&if n == 0 { "begin".into() } else { format!("savepoint inner{n}") })?; DEPTH.store(n + 1, Ordering::Relaxed); Ok(()) }
            "commit" | "rollback" if n == 0 => Ok(()),
            x @ ("commit" | "rollback") => {
                DEPTH.store(n - 1, Ordering::Relaxed);
                if n == 1 { return self.simple(x) }
                let s = format!("inner{}", n - 1);
                self.simple(&if x == "commit" { format!("release savepoint {s}") } else { format!("rollback to savepoint {s}; release savepoint {s}") })
            }
            s => { if let Some(rest) = s.strip_prefix("begin;") { self.batch_execute("begin")?; return self.simple(rest) } self.simple(s) }
        }
    }
    pub fn transaction(&mut self) -> Result<Transaction<'_>, Error> { self.batch_execute("begin")?; Ok(Transaction { c: self, open: true }) }
}
pub struct Transaction<'a> { c: &'a mut Client, open: bool }
impl Transaction<'_> { pub fn commit(mut self) -> Result<(), Error> { self.open = false; self.c.batch_execute("commit") } }
impl Drop for Transaction<'_> { fn drop(&mut self) { if self.open { let _ = self.c.batch_execute("rollback"); } } }
impl Deref for Transaction<'_> { type Target = Client; fn deref(&self) -> &Client { self.c } }
impl DerefMut for Transaction<'_> { fn deref_mut(&mut self) -> &mut Client { self.c } }

pub trait GenericClient {
    fn client(&mut self) -> &mut Client;
    fn query(&mut self, sql: &str, args: Args) -> Result<Vec<Row>, Error> { self.client().query(sql, args) }
    fn query_opt(&mut self, sql: &str, args: Args) -> Result<Option<Row>, Error> { self.client().query_opt(sql, args) }
    fn query_one(&mut self, sql: &str, args: Args) -> Result<Row, Error> { self.client().query_one(sql, args) }
    fn execute(&mut self, sql: &str, args: Args) -> Result<u64, Error> { self.client().execute(sql, args) }
    fn batch_execute(&mut self, sql: &str) -> Result<(), Error> { self.client().batch_execute(sql) }
}
impl GenericClient for Client { fn client(&mut self) -> &mut Client { self } }
impl GenericClient for Transaction<'_> { fn client(&mut self) -> &mut Client { self.c } }

/// Stands in for the connection pool. Every connection is the same session.
pub struct Pool;
pub struct Conn(Client);
pub struct State { pub connections: u32, pub idle_connections: u32 }
impl Pool { pub fn get(&self) -> Result<Conn, Error> { Ok(Conn(Client(()))) } pub fn state(&self) -> State { State { connections: 1, idle_connections: 0 } } }
impl Deref for Conn { type Target = Client; fn deref(&self) -> &Client { &self.0 } }
impl DerefMut for Conn { fn deref_mut(&mut self) -> &mut Client { &mut self.0 } }
