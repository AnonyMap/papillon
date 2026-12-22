//! Papillon's expression engine: an independent implementation of the
//! expression language used inside Appian application packages.
pub mod calendar;
pub mod encrypted;
pub mod eval;
pub mod functions;
mod interval;
pub mod lexer;
pub mod lint;
pub mod parser;
pub mod refs;
mod screen_state;
pub mod value;
mod xml;
pub mod zone;

pub use eval::{Ctx, Env, Host, NullHost, QueryResult, RuleDef, Target, UiState};
pub use parser::{parse, Expr, ExprKind};
pub use value::Value;

/// Stack for a thread that evaluates expressions. A rule may call itself hundreds of levels deep before it
/// is stopped, and a thread that runs out of stack takes the whole process with it. Only used pages cost memory.
pub const STACK: usize = 64 << 20;

/// An error raised while reading or running an expression.
#[derive(Debug, Clone, PartialEq)]
pub struct ExprError {
    pub message: String,
    /// Byte range in the source, when known.
    pub span: Option<(usize, usize)>,
}
impl ExprError {
    pub fn new(m: impl Into<String>) -> Self { Self { message: m.into(), span: None } }
    pub fn at(m: impl Into<String>, span: (usize, usize)) -> Self { Self { message: m.into(), span: Some(span) } }
}
impl std::fmt::Display for ExprError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.message) }
}
impl std::error::Error for ExprError {}
pub type Result<T> = std::result::Result<T, ExprError>;
