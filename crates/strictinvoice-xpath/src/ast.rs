use std::fmt;

use crate::pattern::Pattern;

/// Chains such as `a or b or c` are lists and not nested pairs, so that the
/// depth of the tree depends only on the nesting of the source.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Expr {
    /// Digits as written.
    Integer(String),
    /// Digits with a decimal point, as written.
    Decimal(String),
    String(String),
    ContextItem,
    /// Position in the list of variables in scope, outermost first.
    Variable(usize),
    Sequence(Vec<Expr>),
    Or(Vec<Expr>),
    And(Vec<Expr>),
    /// Operators of one precedence, applied from left to right.
    Arithmetic(Box<Expr>, Vec<(Arithmetic, Expr)>),
    /// True if any pair of items compares as true.
    General(Comparison, Box<Expr>, Box<Expr>),
    /// Compares two single items.
    Value(Comparison, Box<Expr>, Box<Expr>),
    /// The variables take the next free positions, one after the other.
    Bind(Binder, Vec<Expr>, usize, Box<Expr>),
    CastAsBoolean(Box<Expr>),
    /// `if (condition) then a else b`
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    Call(Function, Vec<Expr>),
    /// A value with predicates, which count over the whole value.
    Filter(Box<Expr>, Vec<Predicate>),
    Path(Start, Vec<Step>),
    /// Only in plans: gives the same result for every context item of one
    /// document, and is evaluated once for each. The text is the expression,
    /// so that equal parts of different expressions are evaluated once.
    Shared(Box<Expr>, Box<str>),
    /// Only in plans: a shared value with one condition `path = other`, where
    /// `other` needs no context item. True if the path is on the left. The
    /// text names the index.
    Lookup(Box<Expr>, Box<Expr>, bool, Box<str>),
    /// Only in plans.
    SomeEqual(Box<SomeEqual>),
}

/// `some $v in values satisfies key = other`, where the values are shared, the
/// key needs only the variable and the other side does not need it. The
/// fallback is the same expression without an index.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SomeEqual {
    pub(crate) values: Expr,
    pub(crate) variable: usize,
    pub(crate) key: Expr,
    pub(crate) other: Expr,
    pub(crate) fallback: Expr,
    /// Names the index.
    pub(crate) text: Box<str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Arithmetic {
    Add,
    Subtract,
    Multiply,
    Divide,
    Modulo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Comparison {
    Equal,
    NotEqual,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Binder {
    For,
    Some,
    Every,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Start {
    Context,
    /// The document node of the tree with the context node.
    Root,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Step {
    /// The predicates count along the axis, for each node before the step.
    Axis(Axis, NodeTest, Vec<Predicate>),
    /// Any expression, evaluated once for each node before the step.
    Expr(Expr),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Axis {
    Child,
    Attribute,
    Parent,
    Ancestor,
    DescendantOrSelf,
    /// `self::`
    Itself,
    PrecedingSibling,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NodeTest {
    AnyNode,
    /// `*`
    AnyName,
    /// `prefix:*`
    AnyLocal(Option<String>),
    /// `text()`
    Text,
    Name {
        namespace: Option<String>,
        local: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Predicate {
    /// A literal number.
    Position(usize),
    /// `[last()]`
    Last,
    /// A value that cannot be a number.
    Condition(Expr),
    /// A value that may be a number, which then is a position, as in
    /// `[$i + 1]`. Known only when it is evaluated.
    Value(Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Function {
    Abs,
    Boolean,
    Concat,
    Contains,
    Count,
    Decimal,
    /// The file name is known when compiling.
    Document(String),
    DistinctValues,
    EndsWith,
    Exists,
    False,
    /// `xs:integer`
    Integer,
    Matches(Pattern),
    /// `matches` with a pattern that is computed.
    MatchesComputed,
    /// The name as written, with its prefix.
    Name,
    NormalizeSpace,
    Not,
    Number,
    /// The replacement has no groups.
    Replace(Pattern, String),
    Round,
    StartsWith,
    String,
    StringJoin,
    StringLength,
    StringToCodepoints,
    Substring,
    SubstringAfter,
    Sum,
    Tokenize(Pattern),
    True,
    UpperCase,
    /// A function of the rules, see [`crate::Functions`].
    User(Box<UserCall>),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct UserCall {
    /// Its number in the [`crate::Functions`].
    pub(crate) index: usize,
    /// As written, for the display.
    pub(crate) name: String,
    /// From its declared type.
    pub(crate) kind: Kind,
}

/// What is known about the items of a value before evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Nodes,
    Number,
    /// Atomic values, but no numbers.
    OtherAtomic,
    Unknown,
}

impl Expr {
    /// Calls the function for this expression and for all inside it.
    pub(crate) fn visit<'e>(&'e self, found: &mut impl FnMut(&'e Self)) {
        found(self);
        match self {
            Self::Integer(_)
            | Self::Decimal(_)
            | Self::String(_)
            | Self::ContextItem
            | Self::Variable(_) => {}
            Self::Sequence(items) | Self::Or(items) | Self::And(items) | Self::Call(_, items) => {
                items.iter().for_each(|item| item.visit(found));
            }
            Self::Arithmetic(first, rest) => {
                first.visit(found);
                rest.iter().for_each(|(_, operand)| operand.visit(found));
            }
            Self::General(_, left, right) | Self::Value(_, left, right) => {
                left.visit(found);
                right.visit(found);
            }
            Self::Bind(_, values, _, body) => {
                values.iter().for_each(|value| value.visit(found));
                body.visit(found);
            }
            Self::CastAsBoolean(value) | Self::Shared(value, _) => value.visit(found),
            Self::If(condition, then, otherwise) => {
                condition.visit(found);
                then.visit(found);
                otherwise.visit(found);
            }

            Self::Lookup(value, condition, ..) => {
                value.visit(found);
                condition.visit(found);
            }
            Self::SomeEqual(some) => some.fallback.visit(found),
            Self::Filter(value, predicates) => {
                value.visit(found);
                visit_predicates(predicates, found);
            }
            Self::Path(_, steps) => {
                for step in steps {
                    match step {
                        Step::Axis(_, _, predicates) => visit_predicates(predicates, found),
                        Step::Expr(expr) => expr.visit(found),
                    }
                }
            }
        }
    }

    /// `scope` gives the kinds of the variables where this expression stands.
    pub(crate) fn kind(&self, scope: &[(String, Kind)]) -> Kind {
        match self {
            Self::Integer(_) | Self::Decimal(_) | Self::Arithmetic(..) => Kind::Number,
            Self::If(_, then, otherwise) => {
                let kind = then.kind(scope);
                if kind == otherwise.kind(scope) {
                    kind
                } else {
                    Kind::Unknown
                }
            }
            Self::String(_)
            | Self::Or(_)
            | Self::And(_)
            | Self::General(..)
            | Self::Value(..)
            | Self::CastAsBoolean(_)
            | Self::Bind(Binder::Some | Binder::Every, ..)
            | Self::SomeEqual(_) => Kind::OtherAtomic,
            // The variables of `for` are no longer in scope here.
            Self::ContextItem | Self::Bind(Binder::For, ..) => Kind::Unknown,
            Self::Variable(number) => scope.get(*number).map_or(Kind::Unknown, |(_, kind)| *kind),
            Self::Sequence(items) => {
                let mut kinds = items.iter().map(|item| item.kind(scope));
                // An empty sequence has no nodes, but no numbers either.
                let first = kinds.next().unwrap_or(Kind::Nodes);
                if kinds.all(|kind| kind == first) {
                    first
                } else {
                    Kind::Unknown
                }
            }
            Self::Call(function, _) => function.kind(),
            Self::Filter(value, _) | Self::Shared(value, _) | Self::Lookup(value, ..) => {
                value.kind(scope)
            }
            Self::Path(_, steps) => match steps.last() {
                Some(Step::Expr(expr)) => expr.kind(scope),
                _ => Kind::Nodes,
            },
        }
    }
}

fn visit_predicates<'e>(predicates: &'e [Predicate], found: &mut impl FnMut(&'e Expr)) {
    for predicate in predicates {
        if let Predicate::Condition(expr) | Predicate::Value(expr) = predicate {
            expr.visit(found);
        }
    }
}

impl Function {
    pub(crate) fn kind(&self) -> Kind {
        match self {
            Self::Document(_) => Kind::Nodes,
            Self::Abs
            | Self::Count
            | Self::Decimal
            | Self::Integer
            | Self::Number
            | Self::Round
            | Self::StringLength
            | Self::StringToCodepoints
            | Self::Sum => Kind::Number,
            Self::Boolean
            | Self::Concat
            | Self::Contains
            | Self::EndsWith
            | Self::Exists
            | Self::False
            | Self::Matches(_)
            | Self::MatchesComputed
            | Self::Name
            | Self::NormalizeSpace
            | Self::Not
            | Self::Replace(..)
            | Self::StartsWith
            | Self::String
            | Self::StringJoin
            | Self::Substring
            | Self::SubstringAfter
            | Self::Tokenize(_)
            | Self::True
            | Self::UpperCase => Kind::OtherAtomic,
            Self::DistinctValues => Kind::Unknown,
            Self::User(call) => call.kind,
        }
    }

    fn name(&self) -> &str {
        match self {
            Self::Abs => "abs",
            Self::Boolean => "boolean",
            Self::Concat => "concat",
            Self::Contains => "contains",
            Self::Count => "count",
            Self::Decimal => "xs:decimal",
            Self::DistinctValues => "distinct-values",
            Self::Document(_) => "document",
            Self::EndsWith => "ends-with",
            Self::Exists => "exists",
            Self::False => "false",
            Self::Integer => "xs:integer",
            Self::Matches(_) | Self::MatchesComputed => "matches",
            Self::Name => "name",
            Self::NormalizeSpace => "normalize-space",
            Self::Not => "not",
            Self::Number => "number",
            Self::Replace(..) => "replace",
            Self::Round => "round",
            Self::StartsWith => "starts-with",
            Self::String => "string",
            Self::StringJoin => "string-join",
            Self::StringLength => "string-length",
            Self::StringToCodepoints => "string-to-codepoints",
            Self::Substring => "substring",
            Self::SubstringAfter => "substring-after",
            Self::Sum => "sum",
            Self::Tokenize(_) => "tokenize",
            Self::True => "true",
            Self::UpperCase => "upper-case",
            Self::User(call) => &call.name,
        }
    }
}

impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Integer(digits) | Self::Decimal(digits) => f.write_str(digits),
            Self::String(text) => quoted(f, text),
            Self::ContextItem => f.write_str("."),
            Self::Variable(number) => write!(f, "$v{number}"),
            Self::Sequence(items) => list(f, items, ", "),
            Self::Or(items) => list(f, items, " or "),
            Self::And(items) => list(f, items, " and "),
            Self::Arithmetic(first, rest) => {
                // Every pair gets its own parentheses.
                f.write_str(&"(".repeat(rest.len()))?;
                first.fmt(f)?;
                rest.iter().try_for_each(|(operator, operand)| {
                    let operator = match operator {
                        Arithmetic::Add => "+",
                        Arithmetic::Subtract => "-",
                        Arithmetic::Multiply => "*",
                        Arithmetic::Divide => "div",
                        Arithmetic::Modulo => "mod",
                    };
                    write!(f, " {operator} {operand})")
                })
            }
            Self::General(comparison, left, right) => {
                let operator = match comparison {
                    Comparison::Equal => "=",
                    Comparison::NotEqual => "!=",
                    Comparison::Less => "<",
                    Comparison::LessOrEqual => "<=",
                    Comparison::Greater => ">",
                    Comparison::GreaterOrEqual => ">=",
                };
                write!(f, "({left} {operator} {right})")
            }
            Self::Value(comparison, left, right) => {
                let operator = match comparison {
                    Comparison::Equal => "eq",
                    Comparison::NotEqual => "ne",
                    Comparison::Less => "lt",
                    Comparison::LessOrEqual => "le",
                    Comparison::Greater => "gt",
                    Comparison::GreaterOrEqual => "ge",
                };
                write!(f, "({left} {operator} {right})")
            }
            Self::Bind(binder, values, first, body) => {
                let (start, end) = match binder {
                    Binder::For => ("for", "return"),
                    Binder::Some => ("some", "satisfies"),
                    Binder::Every => ("every", "satisfies"),
                };
                write!(f, "({start} ")?;
                for (index, value) in values.iter().enumerate() {
                    let comma = if index == 0 { "" } else { ", " };
                    write!(f, "{comma}$v{} in {value}", first + index)?;
                }
                write!(f, " {end} {body})")
            }
            Self::CastAsBoolean(value) => write!(f, "({value} cast as xs:boolean)"),
            Self::If(condition, then, otherwise) => {
                write!(f, "(if ({condition}) then {then} else {otherwise})")
            }

            Self::Shared(value, _) => write!(f, "shared({value})"),
            Self::Lookup(value, condition, ..) => write!(f, "lookup({value}[{condition}])"),
            Self::SomeEqual(some) => write!(f, "indexed{}", some.fallback),
            Self::Call(function, arguments) => {
                write!(f, "{}(", function.name())?;
                for (index, argument) in arguments.iter().enumerate() {
                    let comma = if index == 0 { "" } else { ", " };
                    write!(f, "{comma}{argument}")?;
                }
                match function {
                    Function::Document(name) => quoted(f, name)?,
                    Function::Matches(pattern) | Function::Tokenize(pattern) => {
                        f.write_str(", ")?;
                        quoted(f, pattern.source())?;
                    }
                    Function::Replace(pattern, replacement) => {
                        f.write_str(", ")?;
                        quoted(f, pattern.source())?;
                        f.write_str(", ")?;
                        quoted(f, replacement)?;
                    }
                    // The number tells functions of the same name apart.
                    Function::User(call) => write!(f, "#{}", call.index)?,
                    _ => {}
                }
                f.write_str(")")
            }
            Self::Filter(value, predicates) => {
                write!(f, "({value})")?;
                predicates.iter().try_for_each(|predicate| predicate.fmt(f))
            }
            Self::Path(start, steps) => {
                f.write_str("(")?;
                if *start == Start::Root {
                    f.write_str("/")?;
                }
                for (index, step) in steps.iter().enumerate() {
                    if index > 0 {
                        f.write_str("/")?;
                    }
                    step.fmt(f)?;
                }
                f.write_str(")")
            }
        }
    }
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (axis, test, predicates) = match self {
            Self::Expr(expr) => return write!(f, "({expr})"),
            Self::Axis(axis, test, predicates) => (axis, test, predicates),
        };
        f.write_str(match axis {
            Axis::Child => "child::",
            Axis::Attribute => "attribute::",
            Axis::Parent => "parent::",
            Axis::Ancestor => "ancestor::",
            Axis::DescendantOrSelf => "descendant-or-self::",
            Axis::Itself => "self::",
            Axis::PrecedingSibling => "preceding-sibling::",
        })?;
        match test {
            NodeTest::AnyNode => f.write_str("node()")?,
            NodeTest::AnyName => f.write_str("*")?,
            NodeTest::AnyLocal(namespace) => {
                let namespace = namespace.as_deref().unwrap_or_default();
                write!(f, "Q{{{namespace}}}*")?;
            }
            NodeTest::Text => f.write_str("text()")?,
            NodeTest::Name { namespace, local } => {
                let namespace = namespace.as_deref().unwrap_or_default();
                write!(f, "Q{{{namespace}}}{local}")?;
            }
        }
        predicates.iter().try_for_each(|predicate| predicate.fmt(f))
    }
}

impl fmt::Display for Predicate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Position(position) => write!(f, "[{position}]"),
            Self::Last => f.write_str("[last()]"),
            Self::Condition(expr) => write!(f, "[{expr}]"),
            Self::Value(expr) => write!(f, "[value {expr}]"),
        }
    }
}

fn list(f: &mut fmt::Formatter<'_>, items: &[Expr], separator: &str) -> fmt::Result {
    f.write_str("(")?;
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            f.write_str(separator)?;
        }
        write!(f, "{item}")?;
    }
    f.write_str(")")
}

fn quoted(f: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
    write!(f, "'{}'", text.replace('\'', "''"))
}
