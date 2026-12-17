//! `xsl:function` in a rule file, read into what
//! [`Functions`](strictinvoice_xpath::Functions) compiles.
//!
//! Supported is `xsl:function` with `name` and `as`, then `xsl:param` with
//! `name` and `as`, then `xsl:variable`, `xsl:sequence` and `xsl:choose`
//! with `xsl:when` and `xsl:otherwise`. Anything else is named.

use std::collections::BTreeMap;

use strictinvoice_xml::{Node, NodeKind, Position};
use strictinvoice_xpath::{SequenceType, Source, VariableSource};

use crate::ProblemKind;
use crate::tree::{attribute, elements, has_text, unknown_attributes};

pub(super) const XSL: &str = "http://www.w3.org/1999/XSL/Transform";

/// Whether the node is the XSLT element with this local name.
pub(super) fn is_xsl(node: &Node<'_, '_>, local: &str) -> bool {
    let name = node.name().filter(|_| node.kind() == NodeKind::Element);
    name.is_some_and(|name| name.namespace == Some(XSL) && name.local == local)
}

/// A function as written. Nothing in it is compiled yet.
#[derive(Debug)]
pub(super) struct Written {
    /// As written, such as `u:slack`.
    pub qname: String,
    pub namespace: Option<String>,
    pub local: String,
    pub params: Vec<String>,
    pub types: Vec<SequenceType>,
    pub result: SequenceType,
    pub body: Vec<Source>,
    /// The place of each instruction, by its tag: where it stands, its
    /// element and the attribute with the expression.
    pub places: Vec<(Position, &'static str, &'static str)>,
    pub position: Position,
    /// What makes it unusable. A problem only if a rule can reach it.
    pub problems: Vec<(Position, ProblemKind)>,
}

/// Reads a function. `Err` if it has no usable name, which is a problem
/// wherever it stands.
pub(super) fn read(
    node: &Node<'_, '_>,
    namespaces: &BTreeMap<String, String>,
) -> Result<Written, ProblemKind> {
    let qname = attribute(node, "name").unwrap_or_default();
    let Some((prefix, local)) = qname.split_once(':') else {
        let message = format!("xsl:function with the name {qname:?}, which has no prefix");
        return Err(ProblemKind::Invalid(message));
    };
    // The prefix as Schematron declares it, which is how calls see it.
    let namespace = namespaces
        .get(prefix)
        .cloned()
        .or_else(|| node.resolve_prefix(prefix).map(str::to_owned));
    let Some(namespace) = namespace else {
        let message = format!("the prefix {prefix} of xsl:function {qname} is not declared");
        return Err(ProblemKind::Invalid(message));
    };
    let mut reader = Reader {
        namespaces,
        places: Vec::new(),
        problems: Vec::new(),
    };
    reader.known(node, &["name", "as"]);
    let result = reader.declared(node);
    let mut params = Vec::new();
    let mut types = Vec::new();
    let mut instructions = Vec::new();
    if has_text(node) {
        reader.unsupported(node, "text in xsl:function");
    }
    for child in elements(node) {
        if is_xsl(&child, "param") {
            if !instructions.is_empty() {
                let message = "xsl:param behind an instruction";
                reader.problem(&child, ProblemKind::Invalid(message.into()));
            }
            reader.known(&child, &["name", "as"]);
            if has_text(&child) || elements(&child).next().is_some() {
                reader.unsupported(&child, "a default value of xsl:param");
            }
            params.push(attribute(&child, "name").unwrap_or_default());
            types.push(reader.declared(&child).unwrap_or_else(SequenceType::any));
        } else {
            instructions.push(child);
        }
    }
    let body = reader.constructor(&instructions);
    Ok(Written {
        local: local.to_owned(),
        namespace: Some(namespace),
        qname,
        params,
        types,
        result: result.unwrap_or_else(SequenceType::any),
        body,
        places: reader.places,
        position: node.position(),
        problems: reader.problems,
    })
}

struct Reader<'n> {
    namespaces: &'n BTreeMap<String, String>,
    places: Vec<(Position, &'static str, &'static str)>,
    problems: Vec<(Position, ProblemKind)>,
}

impl Reader<'_> {
    fn problem(&mut self, node: &Node<'_, '_>, kind: ProblemKind) {
        self.problems.push((node.position(), kind));
    }

    fn unsupported(&mut self, node: &Node<'_, '_>, construct: &str) {
        self.problem(node, ProblemKind::Unsupported(construct.into()));
    }

    fn known(&mut self, node: &Node<'_, '_>, known: &[&str]) {
        for name in unknown_attributes(node, known) {
            let construct = format!("attribute {name} of {}", name_of(node));
            self.unsupported(node, &construct);
        }
    }

    /// The type in `as`, or `None` without one.
    fn declared(&mut self, node: &Node<'_, '_>) -> Option<SequenceType> {
        let text = attribute(node, "as")?;
        match SequenceType::parse(&text, self.namespaces) {
            Ok(declared) => Some(declared),
            Err(construct) => {
                self.unsupported(node, &construct);
                None
            }
        }
    }

    /// The tag of an instruction, whose expression is in `attribute`.
    fn tag(
        &mut self,
        node: &Node<'_, '_>,
        element: &'static str,
        attribute: &'static str,
    ) -> usize {
        self.places.push((node.position(), element, attribute));
        self.places.len() - 1
    }

    fn select(&mut self, node: &Node<'_, '_>, name: &str) -> String {
        attribute(node, name).unwrap_or_else(|| {
            let message = format!("{} without {name}", name_of(node));
            self.problem(node, ProblemKind::Invalid(message));
            String::new()
        })
    }

    /// A sequence constructor of instructions. Text other than white space is
    /// checked by the caller.
    fn constructor(&mut self, nodes: &[Node<'_, '_>]) -> Vec<Source> {
        let mut body = Vec::new();
        for node in nodes {
            if is_xsl(node, "variable") {
                body.push(self.variable(node));
            } else if is_xsl(node, "sequence") {
                self.known(node, &["select"]);
                if has_text(node) || elements(node).next().is_some() {
                    self.unsupported(node, "content of xsl:sequence");
                }
                let tag = self.tag(node, "xsl:sequence", "select");
                let select = self.select(node, "select");
                body.push(Source::Sequence { tag, select });
            } else if is_xsl(node, "choose") {
                body.push(self.choose(node));
            } else {
                let construct = format!("{} in xsl:function", name_of(node));
                self.unsupported(node, &construct);
            }
        }
        body
    }

    fn variable(&mut self, node: &Node<'_, '_>) -> Source {
        self.known(node, &["name", "select", "as"]);
        let declared = self.declared(node);
        let tag = self.tag(node, "xsl:variable", "select");
        let name = self.select(node, "name");
        let content: Vec<_> = elements(node).collect();
        let text = node.string_value();
        let value = match (attribute(node, "select"), content.is_empty()) {
            (Some(_), false) => {
                let message = "xsl:variable with select and content";
                self.problem(node, ProblemKind::Invalid(message.into()));
                VariableSource::Select(String::new())
            }
            (Some(select), true) => {
                if has_text(node) {
                    let message = "xsl:variable with select and content";
                    self.problem(node, ProblemKind::Invalid(message.into()));
                }
                VariableSource::Select(select)
            }
            (None, false) => {
                if has_text(node) {
                    self.unsupported(node, "text and instructions in xsl:variable");
                }
                VariableSource::Content(self.constructor(&content))
            }
            (None, true) if has_text(node) && declared.is_none() => {
                VariableSource::Text(text.into_owned())
            }
            (None, true) if has_text(node) => {
                self.unsupported(node, "text in xsl:variable with as");
                VariableSource::Text(String::new())
            }
            (None, true) => {
                self.unsupported(node, "xsl:variable without select or content");
                VariableSource::Text(String::new())
            }
        };
        Source::Variable {
            tag,
            name,
            declared,
            value,
        }
    }

    fn choose(&mut self, node: &Node<'_, '_>) -> Source {
        self.known(node, &[]);
        if has_text(node) {
            self.unsupported(node, "text in xsl:choose");
        }
        let mut whens = Vec::new();
        let mut otherwise = None;
        for child in elements(node) {
            if has_text(&child) {
                let construct = format!("text in {}", name_of(&child));
                self.unsupported(&child, &construct);
            }
            let content: Vec<_> = elements(&child).collect();
            if is_xsl(&child, "when") && otherwise.is_none() {
                self.known(&child, &["test"]);
                let tag = self.tag(&child, "xsl:when", "test");
                let test = self.select(&child, "test");
                whens.push((tag, test, self.constructor(&content)));
            } else if is_xsl(&child, "otherwise") && otherwise.is_none() {
                self.known(&child, &[]);
                otherwise = Some(self.constructor(&content));
            } else {
                let construct = format!("{} in xsl:choose", name_of(&child));
                self.unsupported(&child, &construct);
            }
        }
        if whens.is_empty() {
            let message = "xsl:choose without xsl:when";
            self.problem(node, ProblemKind::Invalid(message.into()));
        }
        Source::Choose {
            whens,
            otherwise: otherwise.unwrap_or_default(),
        }
    }
}

/// `xsl:` and the local name for XSLT, the local name otherwise.
fn name_of(node: &Node<'_, '_>) -> String {
    match node.name() {
        Some(name) if name.namespace == Some(XSL) => format!("xsl:{}", name.local),
        Some(name) => format!("element {}", name.local),
        None => "a node".into(),
    }
}
