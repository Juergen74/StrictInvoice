//! The XPath 2.0 subset used by the official rules.
//!
//! [`Expression::compile`] accepts only the constructs listed in
//! docs/VALIDATION_REQUIREMENTS.md, section 3. Everything else is refused with
//! its name and position. There is no evaluation yet.

mod ast;
mod lexer;
mod parser;
mod pattern;

use std::collections::BTreeMap;
use std::fmt;

/// What an expression may refer to.
#[derive(Debug, Clone, Copy)]
pub struct StaticContext<'a> {
    /// Namespace names by prefix. The prefix `xs` is known without a
    /// declaration.
    pub namespaces: &'a BTreeMap<String, String>,
    /// Names of the variables in scope. A later one hides an earlier one.
    pub variables: &'a [&'a str],
}

/// A compiled expression.
///
/// Its `Display` form is XPath with all grouping, axes and namespaces written
/// out. Variables are numbered, starting with those of the [`StaticContext`].
#[derive(Debug, Clone, PartialEq)]
pub struct Expression {
    tree: ast::Expr,
}

impl Expression {
    pub fn compile(source: &str, context: &StaticContext<'_>) -> Result<Self, CompileError> {
        let tree = parser::parse(source, context)?;
        Ok(Self { tree })
    }
}

impl fmt::Display for Expression {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.tree.fmt(f)
    }
}

/// Why an expression was not compiled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileError {
    pub kind: CompileErrorKind,
    /// Offset in bytes in the expression.
    pub offset: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompileErrorKind {
    /// Not XPath, or a name or type error that is certain before evaluation.
    Invalid(String),
    /// XPath that this crate does not support. The text names the construct.
    Unsupported(String),
    /// The expression is too large. The text names the limit.
    LimitReached(&'static str),
}

impl CompileError {
    fn invalid(message: impl Into<String>, offset: usize) -> Self {
        let kind = CompileErrorKind::Invalid(message.into());
        Self { kind, offset }
    }

    fn unsupported(construct: impl Into<String>, offset: usize) -> Self {
        let kind = CompileErrorKind::Unsupported(construct.into());
        Self { kind, offset }
    }

    fn limit(name: &'static str, offset: usize) -> Self {
        let kind = CompileErrorKind::LimitReached(name);
        Self { kind, offset }
    }
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            CompileErrorKind::Invalid(message) => f.write_str(message)?,
            CompileErrorKind::Unsupported(construct) => write!(f, "{construct} is not supported")?,
            CompileErrorKind::LimitReached(limit) => write!(f, "limit reached: {limit}")?,
        }
        write!(f, " (at byte {})", self.offset)
    }
}

impl std::error::Error for CompileError {}

/// Nesting of one expression, and of groups in one regular expression.
const MAX_NESTING: usize = 64;
/// Tokens of one expression.
const MAX_TOKENS: usize = 10_000;
