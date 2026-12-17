//! The XPath 2.0 subset used by the official rules.
//!
//! [`Expression::compile`] accepts only the constructs listed in
//! docs/VALIDATION_REQUIREMENTS.md, section 3. Everything else is refused with
//! its name and position. [`Expression::evaluate`] gives a typed [`Value`] or
//! an error with the code of the standard.

mod ast;
mod evaluate;
mod function;
mod lexer;
mod parser;
mod pattern;
mod plan;
mod selector;
mod value;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

pub use evaluate::{Budget, Cache, DynamicContext};
pub use function::{Functions, SequenceType, Source, VariableSource};
pub use selector::Selector;
pub use value::Value;

/// What an expression may refer to.
#[derive(Debug, Clone, Copy)]
pub struct StaticContext<'a> {
    /// Namespace names by prefix. The prefix `xs` is known without a
    /// declaration.
    pub namespaces: &'a BTreeMap<String, String>,
    /// Names of the variables in scope. A later one hides an earlier one.
    pub variables: &'a [&'a str],
    /// Functions that can be called by their name, besides those of XPath.
    pub functions: Option<&'a Functions>,
}

/// A compiled expression.
///
/// Its `Display` form is XPath with all grouping, axes and namespaces written
/// out. Variables are numbered, starting with those of the [`StaticContext`].
#[derive(Debug, Clone, PartialEq)]
pub struct Expression {
    tree: ast::Expr,
    /// What is evaluated: the tree with the parts marked that can be kept in a
    /// [`Cache`].
    plan: ast::Expr,
}

impl Expression {
    pub fn compile(source: &str, context: &StaticContext<'_>) -> Result<Self, CompileError> {
        let tree = parser::parse(source, context)?;
        Ok(Self::from_tree(tree))
    }

    fn from_tree(tree: ast::Expr) -> Self {
        let plan = plan::plan(&tree);
        Self { tree, plan }
    }

    /// `context` must have a value for each variable that was in scope when
    /// compiling.
    pub fn evaluate<'a>(
        &'a self,
        context: &DynamicContext<'_, 'a>,
    ) -> Result<Value<'a>, EvaluationError> {
        evaluate::evaluate(&self.plan, context)
    }

    /// The file names in the calls of `document()`.
    pub fn documents(&self) -> Vec<&str> {
        let mut names = Vec::new();
        self.tree.visit(&mut |expr| {
            if let ast::Expr::Call(ast::Function::Document(name), _) = expr {
                names.push(name.as_str());
            }
        });
        names
    }

    /// The numbers of the variables in scope that the expression refers to.
    /// Variables bound inside it, by `for`, `some` or `every`, are not among
    /// them.
    pub fn variables(&self, in_scope: usize) -> BTreeSet<usize> {
        let mut numbers = BTreeSet::new();
        self.tree.visit(&mut |expr| {
            if let ast::Expr::Variable(number) = expr
                && *number < in_scope
            {
                numbers.insert(*number);
            }
        });
        numbers
    }

    /// The numbers of the [`Functions`] that the expression calls.
    pub fn functions(&self) -> BTreeSet<usize> {
        let mut numbers = BTreeSet::new();
        self.tree.visit(&mut |expr| {
            if let ast::Expr::Call(ast::Function::User(call), _) = expr {
                numbers.insert(call.index);
            }
        });
        numbers
    }

    /// The paths that start with `document()` and end with a condition, each
    /// without its last conditions. For a test that looks up a value in a code
    /// list, this selects the whole list.
    pub fn document_lists(&self) -> Vec<Self> {
        let mut lists = Vec::new();
        self.tree.visit(&mut |expr| {
            let ast::Expr::Path(start, steps) = expr else {
                return;
            };
            let first = match steps.first() {
                Some(ast::Step::Expr(first)) => first,
                _ => return,
            };
            let mut steps = steps.clone();
            if matches!(first, ast::Expr::Call(ast::Function::Document(_), _))
                && let Some(ast::Step::Axis(_, _, predicates)) = steps.last_mut()
                && !predicates.is_empty()
            {
                predicates.clear();
                let tree = ast::Expr::Path(*start, steps);
                lists.push(Self::from_tree(tree));
            }
        });
        lists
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

/// Why an evaluation has no result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EvaluationError {
    /// An error of the standard, such as `FORG0001` for an invalid number.
    Dynamic { code: &'static str, message: String },
    /// The text names the limit.
    LimitReached(&'static str),
    /// A construct that is only known when evaluating, such as a computed
    /// regular expression, is not supported. The text names it.
    Unsupported(String),
}

impl From<CompileError> for EvaluationError {
    /// For what is compiled while evaluating.
    fn from(error: CompileError) -> Self {
        match error.kind {
            CompileErrorKind::Invalid(message) => Self::dynamic("FORX0002", message),
            CompileErrorKind::Unsupported(construct) => Self::Unsupported(construct),
            CompileErrorKind::LimitReached(limit) => Self::LimitReached(limit),
        }
    }
}

impl EvaluationError {
    fn dynamic(code: &'static str, message: impl Into<String>) -> Self {
        let message = message.into();
        Self::Dynamic { code, message }
    }
}

impl fmt::Display for EvaluationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Dynamic { code, message } => write!(f, "{code}: {message}"),
            Self::LimitReached(limit) => write!(f, "limit reached: {limit}"),
            Self::Unsupported(construct) => write!(f, "{construct} is not supported"),
        }
    }
}

impl std::error::Error for EvaluationError {}

/// Nesting of one expression, and of groups in one regular expression.
const MAX_NESTING: usize = 64;
/// Tokens of one expression.
const MAX_TOKENS: usize = 10_000;
/// Items of one sequence. More than the nodes of the largest invoice.
const MAX_ITEMS: usize = 2_000_000;
/// Calls of [`Functions`] inside each other. Each call also nests the
/// evaluation of its body, so that this limit keeps the stack small.
const MAX_CALLS: usize = 32;
