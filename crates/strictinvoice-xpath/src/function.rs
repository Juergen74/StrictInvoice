//! Functions that rules declare with `xsl:function`.
//!
//! A body is a list of `xsl:variable`, `xsl:sequence` and `xsl:choose`. The
//! caller reads the XML and gives each instruction with its source text;
//! everything else stays with the caller. Arguments and results are converted
//! to the declared types as XSLT 2.0 does it.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use crate::ast::{Expr, Function, Kind};
use crate::value::{self, Item};
use crate::{CompileError, EvaluationError, Expression, StaticContext};

const XML_SCHEMA: &str = "http://www.w3.org/2001/XMLSchema";

/// The functions of one rule file. Each is declared first, so that any body or
/// rule can call any of them, and its body is compiled afterwards.
#[derive(Debug, Clone, Default)]
pub struct Functions {
    declared: Vec<Declared>,
    /// Bodies can refer to these variables. When a function is called, the
    /// first variables of the [`DynamicContext`](crate::DynamicContext) are
    /// their values.
    globals: Vec<String>,
}

#[derive(Debug, Clone)]
struct Declared {
    namespace: Option<String>,
    local: String,
    params: Vec<SequenceType>,
    result: SequenceType,
    body: Option<Vec<Instruction>>,
}

/// A declared type of a parameter, a variable or a result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SequenceType {
    /// `None` is `item()`.
    item: Option<Atomic>,
    occurrence: Occurrence,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Atomic {
    String,
    Boolean,
    Decimal,
    Integer,
    Double,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Occurrence {
    One,
    /// `?`
    Optional,
    /// `*`
    Any,
    /// `+`
    OneOrMore,
}

/// One instruction of a body as written. `tag` is the caller's, and names the
/// instruction in an error.
#[derive(Debug, Clone)]
pub enum Source {
    /// `xsl:variable`
    Variable {
        tag: usize,
        name: String,
        declared: Option<SequenceType>,
        value: VariableSource,
    },
    /// `xsl:sequence`
    Sequence { tag: usize, select: String },
    /// `xsl:choose`, with `xsl:when` and `xsl:otherwise`.
    Choose {
        whens: Vec<(usize, String, Vec<Source>)>,
        otherwise: Vec<Source>,
    },
}

#[derive(Debug, Clone)]
pub enum VariableSource {
    /// `select`
    Select(String),
    /// Instructions inside.
    Content(Vec<Source>),
    /// Only text inside, which is not empty. XSLT makes a document node with
    /// one text node; here it is that text, untyped. Both give the same
    /// atomized value and the same effective boolean value; a path below it
    /// is an error here.
    Text(String),
}

#[derive(Debug, Clone)]
pub(crate) enum Instruction {
    Variable(VariableValue, Option<SequenceType>),
    Sequence(Expression),
    Choose(Vec<(Expression, Vec<Instruction>)>, Vec<Instruction>),
}

#[derive(Debug, Clone)]
pub(crate) enum VariableValue {
    Select(Expression),
    Content(Vec<Instruction>),
    Text(String),
}

impl Functions {
    /// `globals` are the names of the variables that bodies can refer to.
    pub fn new(globals: &[&str]) -> Self {
        Self {
            declared: Vec::new(),
            globals: globals.iter().map(|name| (*name).to_owned()).collect(),
        }
    }

    /// Declares a function and returns its number. `None` if one with the
    /// same name and number of parameters is declared already.
    pub fn declare(
        &mut self,
        namespace: Option<&str>,
        local: &str,
        params: Vec<SequenceType>,
        result: SequenceType,
    ) -> Option<usize> {
        if self.find(namespace, local, params.len()).is_some() {
            return None;
        }
        self.declared.push(Declared {
            namespace: namespace.map(str::to_owned),
            local: local.to_owned(),
            params,
            result,
            body: None,
        });
        Some(self.declared.len() - 1)
    }

    pub fn find(&self, namespace: Option<&str>, local: &str, arity: usize) -> Option<usize> {
        self.declared.iter().position(|it| {
            it.namespace.as_deref() == namespace && it.local == local && it.params.len() == arity
        })
    }

    pub fn len(&self) -> usize {
        self.declared.len()
    }

    pub fn is_empty(&self) -> bool {
        self.declared.is_empty()
    }

    /// Whether the body of the function is compiled.
    pub fn is_defined(&self, index: usize) -> bool {
        self.declared.get(index).is_some_and(|it| it.body.is_some())
    }

    /// What is known about the result before it is computed.
    pub(crate) fn kind(&self, index: usize) -> Kind {
        let result = self.declared.get(index).map(|it| it.result);
        match result.and_then(|it| it.item) {
            Some(Atomic::Decimal | Atomic::Integer | Atomic::Double) => Kind::Number,
            Some(Atomic::String | Atomic::Boolean) => Kind::OtherAtomic,
            None => Kind::Unknown,
        }
    }

    /// Compiles the body of a declared function. `params` are the names of
    /// its parameters. An error names the instruction by its tag.
    pub fn define(
        &mut self,
        index: usize,
        params: &[&str],
        body: &[Source],
        namespaces: &BTreeMap<String, String>,
    ) -> Result<(), (usize, CompileError)> {
        let mut scope: Vec<String> = self.globals.clone();
        scope.extend(params.iter().map(|name| (*name).to_owned()));
        let compiled = self.block(body, &mut scope, namespaces)?;
        if let Some(declared) = self.declared.get_mut(index) {
            declared.body = Some(compiled);
        }
        Ok(())
    }

    fn block(
        &self,
        body: &[Source],
        scope: &mut Vec<String>,
        namespaces: &BTreeMap<String, String>,
    ) -> Result<Vec<Instruction>, (usize, CompileError)> {
        let start = scope.len();
        let mut compiled = Vec::new();
        for source in body {
            let instruction = match source {
                Source::Variable {
                    tag,
                    name,
                    declared,
                    value,
                } => {
                    let value = match value {
                        VariableSource::Select(select) => {
                            VariableValue::Select(self.compile(*tag, select, scope, namespaces)?)
                        }
                        VariableSource::Content(content) => {
                            VariableValue::Content(self.block(content, scope, namespaces)?)
                        }
                        VariableSource::Text(text) => VariableValue::Text(text.clone()),
                    };
                    // The variable is known to the instructions behind it.
                    scope.push(name.clone());
                    Instruction::Variable(value, *declared)
                }
                Source::Sequence { tag, select } => {
                    Instruction::Sequence(self.compile(*tag, select, scope, namespaces)?)
                }
                Source::Choose { whens, otherwise } => {
                    let mut branches = Vec::new();
                    for (tag, test, content) in whens {
                        let test = self.compile(*tag, test, scope, namespaces)?;
                        branches.push((test, self.block(content, scope, namespaces)?));
                    }
                    let otherwise = self.block(otherwise, scope, namespaces)?;
                    Instruction::Choose(branches, otherwise)
                }
            };
            compiled.push(instruction);
        }
        scope.truncate(start);
        Ok(compiled)
    }

    fn compile(
        &self,
        tag: usize,
        source: &str,
        scope: &[String],
        namespaces: &BTreeMap<String, String>,
    ) -> Result<Expression, (usize, CompileError)> {
        let variables: Vec<&str> = scope.iter().map(String::as_str).collect();
        let context = StaticContext {
            namespaces,
            variables: &variables,
            functions: Some(self),
        };
        let expression = Expression::compile(source, &context).map_err(|error| (tag, error))?;
        // A code list would have to be made available to the body.
        if !expression.documents().is_empty() {
            let construct = "document() in a function";
            return Err((tag, CompileError::unsupported(construct, 0)));
        }
        Ok(expression)
    }

    /// The functions that the body calls, and the variables of `globals` that
    /// it refers to. Empty if the body is not compiled.
    pub fn references(&self, index: usize) -> (BTreeSet<usize>, BTreeSet<usize>) {
        let mut calls = BTreeSet::new();
        let mut globals = BTreeSet::new();
        let body = self.declared.get(index).and_then(|it| it.body.as_ref());
        let mut found = |expr: &Expr| match expr {
            Expr::Call(Function::User(call), _) => {
                calls.insert(call.index);
            }
            Expr::Variable(number) if *number < self.globals.len() => {
                globals.insert(*number);
            }
            _ => {}
        };
        visit(body.map_or(&[][..], Vec::as_slice), &mut found);
        (calls, globals)
    }

    pub(crate) fn get(
        &self,
        index: usize,
    ) -> Option<(&[SequenceType], SequenceType, &[Instruction])> {
        let declared = self.declared.get(index)?;
        let body = declared.body.as_deref()?;
        Some((&declared.params, declared.result, body))
    }

    pub(crate) fn globals(&self) -> usize {
        self.globals.len()
    }
}

/// Every expression of the instructions. Variables bound inside an
/// expression have numbers above those in scope, and are never global.
fn visit<'e>(instructions: &'e [Instruction], found: &mut impl FnMut(&'e Expr)) {
    for instruction in instructions {
        match instruction {
            Instruction::Variable(VariableValue::Select(select), _)
            | Instruction::Sequence(select) => select.tree.visit(found),
            Instruction::Variable(VariableValue::Content(content), _) => visit(content, found),
            Instruction::Variable(VariableValue::Text(_), _) => {}
            Instruction::Choose(branches, otherwise) => {
                for (test, content) in branches {
                    test.tree.visit(found);
                    visit(content, found);
                }
                visit(otherwise, found);
            }
        }
    }
}

impl SequenceType {
    /// What `item()*` allows, the type when none is declared.
    pub fn any() -> Self {
        Self {
            item: None,
            occurrence: Occurrence::Any,
        }
    }

    /// Reads a declared type such as `xs:string?`. Only the atomic types
    /// string, boolean, decimal, integer and double are supported; the error
    /// names what is not.
    pub fn parse(text: &str, namespaces: &BTreeMap<String, String>) -> Result<Self, String> {
        let text = text.trim();
        let (name, occurrence) = match text.char_indices().last() {
            Some((at, '?')) => (&text[..at], Occurrence::Optional),
            Some((at, '*')) => (&text[..at], Occurrence::Any),
            Some((at, '+')) => (&text[..at], Occurrence::OneOrMore),
            _ => (text, Occurrence::One),
        };
        let unsupported = || format!("the type {text}");
        let (prefix, local) = name.trim().split_once(':').ok_or_else(unsupported)?;
        let namespace = match namespaces.get(prefix) {
            Some(namespace) => namespace.as_str(),
            None if prefix == "xs" => XML_SCHEMA,
            None => return Err(unsupported()),
        };
        if namespace != XML_SCHEMA {
            return Err(unsupported());
        }
        let item = match local {
            "string" => Atomic::String,
            "boolean" => Atomic::Boolean,
            "decimal" => Atomic::Decimal,
            "integer" => Atomic::Integer,
            "double" => Atomic::Double,
            _ => return Err(unsupported()),
        };
        Ok(Self {
            item: Some(item),
            occurrence,
        })
    }

    /// Whether nodes become their text.
    pub(crate) fn atomizes(&self) -> bool {
        self.item.is_some()
    }

    /// The function conversion rules of XPath 2.0, section 3.1.5: nodes are
    /// atomized, untyped values cast to the type, integers and decimals
    /// promoted to double, and then type and number of items checked.
    pub(crate) fn convert<'a>(
        &self,
        items: Vec<Item<'a>>,
    ) -> Result<Vec<Item<'a>>, EvaluationError> {
        let mut converted = Vec::with_capacity(items.len());
        if let Some(atomic) = self.item {
            for item in items {
                converted.push(atomic.convert(item.atomize())?);
            }
        } else {
            converted = items;
        }
        let fits = match self.occurrence {
            Occurrence::One => converted.len() == 1,
            Occurrence::Optional => converted.len() <= 1,
            Occurrence::Any => true,
            Occurrence::OneOrMore => !converted.is_empty(),
        };
        if !fits {
            let message = format!("{} items do not fit the declared type", converted.len());
            return Err(EvaluationError::dynamic("XPTY0004", message));
        }
        Ok(converted)
    }
}

impl Atomic {
    fn convert<'a>(self, item: Item<'a>) -> Result<Item<'a>, EvaluationError> {
        use Item::{Boolean, Decimal, Double, Integer, String, Untyped};
        Ok(match (self, item) {
            (Self::String, Untyped(text) | String(text)) => String(text),
            (Self::Boolean, Untyped(text)) => Boolean(Untyped(text).to_boolean()?),
            (Self::Boolean, Boolean(value)) => Boolean(value),
            (Self::Decimal, Untyped(text)) => Decimal(value::parse_decimal(&text)?),
            (Self::Decimal, number @ (Integer(_) | Decimal(_))) => number,
            (Self::Integer, untyped @ Untyped(_)) => Integer(untyped.to_integer()?),
            (Self::Integer, Integer(number)) => Integer(number),
            (Self::Double, Untyped(text)) => Double(value::parse_double(&text)?),
            (Self::Double, number @ (Integer(_) | Decimal(_) | Double(_))) => {
                Double(number.to_double()?)
            }
            (_, other) => {
                let message = format!("{other:?} does not fit the declared type");
                return Err(EvaluationError::dynamic("XPTY0004", message));
            }
        })
    }
}

/// The text of a variable without `as`, whose content is only text.
pub(crate) fn text_item(text: &str) -> Item<'_> {
    Item::Untyped(Cow::Borrowed(text))
}
