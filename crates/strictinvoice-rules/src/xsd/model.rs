use std::fmt;

use strictinvoice_xml::{Name, Position};

use super::SimpleType;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ExpandedName {
    pub namespace: String,
    pub local: String,
}

impl ExpandedName {
    pub(super) fn is(&self, name: &Name<'_>) -> bool {
        self.local == name.local && Some(self.namespace.as_str()) == name.namespace
    }
}

impl fmt::Display for ExpandedName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{{{}}}{}", self.namespace, self.local)
    }
}

/// A place in the schema files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Component {
    pub file: String,
    pub position: Position,
    /// Such as `complexType AmountType` or `element Amount`.
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TypeRef {
    Simple(SimpleType),
    /// Position in the list of complex types.
    Complex(usize),
    /// The definition has a problem, so nothing can be said about the content.
    Undecided,
}

#[derive(Debug)]
pub(super) struct ComplexType {
    pub component: Component,
    pub content: Content,
}

#[derive(Debug)]
pub(super) enum Content {
    /// Nothing at all, not even white space.
    Empty,
    /// Text with attributes.
    Simple(SimpleType, Vec<Attribute>),
    /// Each particle in turn.
    Sequence(Vec<Particle>),
    /// Exactly one of the particles.
    Choice(Vec<Particle>),
    Undecided,
}

#[derive(Debug)]
pub(super) struct Attribute {
    /// Attributes are in no namespace.
    pub name: String,
    /// `None` if the type has a problem.
    pub value: Option<SimpleType>,
    pub required: bool,
    /// The only value the attribute may have, if it is there.
    pub fixed: Option<String>,
}

/// An element with the number of times it may occur.
#[derive(Debug)]
pub(super) struct Particle {
    pub component: Component,
    pub name: ExpandedName,
    pub content: TypeRef,
    pub min: usize,
    /// `usize::MAX` if there is no limit.
    pub max: usize,
}
