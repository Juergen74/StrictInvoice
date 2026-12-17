use std::fmt;

use strictinvoice_xml::{Document, Node, NodeKind};

use super::model::{Attribute, Component, Content, ExpandedName, Particle, TypeRef};
use super::simple::Decision;
use super::{Schema, SimpleType};
use crate::tree::{elements, has_text};

const INSTANCE: &str = "http://www.w3.org/2001/XMLSchema-instance";

/// What the schema says about one document.
///
/// Each element and attribute is counted once. `nodes` comes from a separate
/// walk over the document.
#[derive(Debug)]
pub struct Outcome<'a> {
    /// In document order of the elements. Those of an element come before
    /// those of its children.
    pub violations: Vec<Violation<'a>>,
    /// Elements and attributes without a decision that have no violation above
    /// them. Everything below such an element is undecided as well.
    pub undecided: Vec<(Node<'a, 'a>, UndecidedReason)>,
    pub nodes: usize,
    pub valid_count: usize,
    pub violating_count: usize,
    pub undecided_count: usize,
    schema_is_complete: bool,
}

impl Outcome<'_> {
    /// Whether the document is valid. Nothing may be left undecided, and the
    /// schema may have no problem anywhere.
    pub fn is_valid(&self) -> bool {
        self.schema_is_complete
            && self.violations.is_empty()
            && self.undecided.is_empty()
            && self.valid_count == self.nodes
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UndecidedReason {
    /// The schema has a problem at the type of the element or attribute.
    SchemaProblem,
    /// `xsi:type` is not supported.
    InstanceType,
    /// The value is outside the forms of its type that are decided. Only
    /// `xs:anyURI` has such values.
    Value,
}

#[derive(Debug, Clone)]
pub struct Violation<'a> {
    /// The element or attribute. For something that is missing, the element
    /// that should have it.
    pub node: Node<'a, 'a>,
    pub kind: ViolationKind<'a>,
    /// What the schema says about the element, or about the parent of an
    /// unexpected one: its complex type, or else its declaration. `None` for
    /// an unknown root element.
    pub component: Option<&'a Component>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViolationKind<'a> {
    /// The schema has no such root element.
    UnknownRoot,
    /// The element is not allowed here, or not so many times.
    UnexpectedElement,
    /// All of these are missing, in this order.
    MissingElements(Vec<&'a ExpandedName>),
    /// One of these is missing.
    MissingChoice(Vec<&'a ExpandedName>),
    /// The element may only contain elements.
    UnexpectedText,
    UnexpectedAttribute,
    MissingAttribute(&'a str),
    /// The text does not fit the type.
    InvalidValue(SimpleType),
    /// The attribute must have this value.
    NotFixedValue(&'a str),
}

impl fmt::Display for Violation<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = self.node.name().map_or("", |name| name.local);
        let list = |names: &[&ExpandedName]| {
            let names: Vec<_> = names.iter().map(|name| name.local.as_str()).collect();
            names.join(", ")
        };
        match &self.kind {
            ViolationKind::UnknownRoot => write!(f, "the schema has no root element {name}"),
            ViolationKind::UnexpectedElement => write!(f, "{name} is not allowed here"),
            ViolationKind::MissingElements(names) => write!(f, "{name} lacks {}", list(names)),
            ViolationKind::MissingChoice(names) => {
                write!(f, "{name} lacks one of {}", list(names))
            }
            ViolationKind::UnexpectedText => write!(f, "{name} must not contain text"),
            ViolationKind::UnexpectedAttribute => {
                write!(f, "the attribute {name} is not allowed here")
            }
            ViolationKind::MissingAttribute(missing) => {
                write!(f, "{name} lacks the attribute {missing}")
            }
            ViolationKind::InvalidValue(expected) => {
                write!(f, "the value of {name} is not an {expected}")
            }
            ViolationKind::NotFixedValue(fixed) => {
                write!(f, "the attribute {name} must have the value {fixed:?}")
            }
        }
    }
}

pub(super) fn validate<'a>(schema: &'a Schema, document: &'a Document<'a>) -> Outcome<'a> {
    let root: Node<'a, 'a> = document.root_element();
    let nodes = root.descendants_or_self();
    let nodes = nodes.filter(|node| node.kind() == NodeKind::Element);
    let mut validator = Validator {
        schema,
        waiting: Vec::new(),
        component: None,
        outcome: Outcome {
            violations: Vec::new(),
            undecided: Vec::new(),
            nodes: nodes.map(|element| 1 + element.attributes().count()).sum(),
            valid_count: 0,
            violating_count: 0,
            undecided_count: 0,
            schema_is_complete: schema.problems.is_empty(),
        },
    };
    let declared = schema
        .elements
        .iter()
        .find(|(name, _)| root.name().is_some_and(|root| name.is(&root)));
    match declared {
        Some((_, (component, content))) => validator.waiting.push((root, *content, component)),
        None => validator.unexpected(root, ViolationKind::UnknownRoot),
    }
    while let Some((element, content, declaration)) = validator.waiting.pop() {
        validator.component = Some(declaration);
        validator.element(element, content);
    }
    validator.outcome
}

struct Validator<'a> {
    schema: &'a Schema,
    /// Elements with their types and declarations. The next one is the last.
    waiting: Vec<(Node<'a, 'a>, TypeRef, &'a Component)>,
    /// What applies to the current element.
    component: Option<&'a Component>,
    outcome: Outcome<'a>,
}

impl<'a> Validator<'a> {
    fn violation(&mut self, node: Node<'a, 'a>, kind: ViolationKind<'a>) {
        self.outcome.violations.push(Violation {
            node,
            kind,
            component: self.component,
        });
    }

    /// The element violates, and nothing is known about its inside.
    fn unexpected(&mut self, element: Node<'a, 'a>, kind: ViolationKind<'a>) {
        self.violation(element, kind);
        self.outcome.violating_count += 1;
        self.outcome.undecided_count += inside(&element);
    }

    fn undecided(&mut self, element: Node<'a, 'a>, reason: UndecidedReason) {
        self.outcome.undecided.push((element, reason));
        self.outcome.undecided_count += 1 + inside(&element);
    }

    fn element(&mut self, element: Node<'a, 'a>, content: TypeRef) {
        let schema = self.schema;
        let shape = match content {
            TypeRef::Simple(simple) => Shape::Text(simple, &[]),
            TypeRef::Complex(place) => match schema.types.get(place) {
                Some(complex) => {
                    self.component = Some(&complex.component);
                    match &complex.content {
                        Content::Empty => Shape::Empty,
                        Content::Simple(simple, attributes) => Shape::Text(*simple, attributes),
                        Content::Sequence(particles) => Shape::Sequence(particles),
                        Content::Choice(particles) => Shape::Choice(particles),
                        Content::Undecided => Shape::Undecided,
                    }
                }
                None => Shape::Undecided,
            },
            TypeRef::Undecided => Shape::Undecided,
        };
        if let Shape::Undecided = shape {
            return self.undecided(element, UndecidedReason::SchemaProblem);
        }
        let mut attributes = element.attributes();
        if attributes.any(|it| instance_name(&it) == Some("type")) {
            return self.undecided(element, UndecidedReason::InstanceType);
        }

        let declared = match shape {
            Shape::Text(_, attributes) => attributes,
            _ => &[],
        };
        let attributes_valid = self.attributes(element, declared);
        let decision = match shape {
            Shape::Text(simple, _) => self.text(element, simple),
            Shape::Sequence(particles) => self.sequence(element, particles).into(),
            Shape::Choice(particles) => self.choice(element, particles).into(),
            Shape::Empty => self.empty(element).into(),
            Shape::Undecided => Decision::Invalid,
        };
        match (attributes_valid, decision) {
            (true, Decision::Valid) => self.outcome.valid_count += 1,
            // Only the text is undecided. Attributes and children are counted.
            (true, Decision::Undecided) => {
                let reason = UndecidedReason::Value;
                self.outcome.undecided.push((element, reason));
                self.outcome.undecided_count += 1;
            }
            _ => self.outcome.violating_count += 1,
        }
    }

    /// Counts the attributes. Returns whether the required ones are there.
    fn attributes(&mut self, element: Node<'a, 'a>, declared: &'a [Attribute]) -> bool {
        for attribute in element.attributes() {
            let name = attribute.name();
            let local = name.filter(|name| name.namespace.is_none());
            let known = declared
                .iter()
                .find(|known| local.is_some_and(|name| name.local == known.name));
            let located = matches!(
                instance_name(&attribute),
                Some("schemaLocation" | "noNamespaceSchemaLocation")
            );
            let violation = match known {
                // A hint for other programs. It is never followed.
                None if located => None,
                None => Some(ViolationKind::UnexpectedAttribute),
                Some(known) => {
                    let text = attribute.string_value();
                    let decision = known.value.map(|simple| (simple, simple.check(&text)));
                    match decision {
                        Some((simple, Decision::Invalid)) => {
                            Some(ViolationKind::InvalidValue(simple))
                        }
                        Some((simple, Decision::Valid)) => match &known.fixed {
                            Some(fixed) if !simple.same_value(fixed, &text) => {
                                Some(ViolationKind::NotFixedValue(fixed))
                            }
                            _ => None,
                        },
                        Some((_, Decision::Undecided)) | None => {
                            let reason = match decision {
                                None => UndecidedReason::SchemaProblem,
                                Some(_) => UndecidedReason::Value,
                            };
                            self.outcome.undecided.push((attribute, reason));
                            self.outcome.undecided_count += 1;
                            continue;
                        }
                    }
                }
            };
            match violation {
                None => self.outcome.valid_count += 1,
                Some(kind) => {
                    self.violation(attribute, kind);
                    self.outcome.violating_count += 1;
                }
            }
        }
        let mut complete = true;
        for known in declared.iter().filter(|known| known.required) {
            let mut names = element.attributes().filter_map(|it| it.name());
            if !names.any(|name| name.namespace.is_none() && name.local == known.name) {
                self.violation(element, ViolationKind::MissingAttribute(&known.name));
                complete = false;
            }
        }
        complete
    }

    fn text(&mut self, element: Node<'a, 'a>, simple: SimpleType) -> Decision {
        let mut valid = true;
        for child in elements(&element) {
            self.unexpected(child, ViolationKind::UnexpectedElement);
            valid = false;
        }
        // With a child element, there is no text that could be checked.
        if !valid {
            return Decision::Invalid;
        }
        let decision = simple.check(&element.string_value());
        if decision == Decision::Invalid {
            self.violation(element, ViolationKind::InvalidValue(simple));
        }
        decision
    }

    fn empty(&mut self, element: Node<'a, 'a>) -> bool {
        let mut valid = true;
        for child in elements(&element) {
            self.unexpected(child, ViolationKind::UnexpectedElement);
            valid = false;
        }
        if element.children().any(|it| it.kind() == NodeKind::Text) {
            self.violation(element, ViolationKind::UnexpectedText);
            valid = false;
        }
        valid
    }

    fn no_text(&mut self, element: Node<'a, 'a>) -> bool {
        let found = has_text(&element);
        if found {
            self.violation(element, ViolationKind::UnexpectedText);
        }
        !found
    }

    fn sequence(&mut self, element: Node<'a, 'a>, particles: &'a [Particle]) -> bool {
        let mut valid = self.no_text(element);
        let first = self.waiting.len();
        let mut place = 0;
        let mut count = 0;
        for child in elements(&element) {
            // The same particle again, or one behind it.
            let found = particles
                .iter()
                .enumerate()
                .skip(place)
                .find(|(index, it)| {
                    let full = *index == place && count == it.max;
                    !full && child.name().is_some_and(|name| it.name.is(&name))
                });
            let Some((index, particle)) = found else {
                self.unexpected(child, ViolationKind::UnexpectedElement);
                valid = false;
                continue;
            };
            if index > place {
                valid &= self.complete(element, particles, place, count, index);
                place = index;
                count = 0;
            }
            count += 1;
            self.waiting
                .push((child, particle.content, &particle.component));
        }
        valid &= self.complete(element, particles, place, count, particles.len());
        // The first child comes next.
        self.waiting.get_mut(first..).unwrap_or_default().reverse();
        valid
    }

    /// Checks that no element is missing from one particle, which has occurred
    /// `count` times, up to another one.
    fn complete(
        &mut self,
        element: Node<'a, 'a>,
        particles: &'a [Particle],
        from: usize,
        count: usize,
        to: usize,
    ) -> bool {
        let between = particles.iter().enumerate().take(to).skip(from);
        let missing = between.filter(|(index, particle)| {
            let count = if *index == from { count } else { 0 };
            count < particle.min
        });
        let missing: Vec<_> = missing.map(|(_, particle)| &particle.name).collect();
        let complete = missing.is_empty();
        if !complete {
            self.violation(element, ViolationKind::MissingElements(missing));
        }
        complete
    }

    fn choice(&mut self, element: Node<'a, 'a>, particles: &'a [Particle]) -> bool {
        let mut valid = self.no_text(element);
        let first = self.waiting.len();
        let mut chosen: Option<&Particle> = None;
        let mut count = 0;
        for child in elements(&element) {
            let fits = |it: &&Particle| child.name().is_some_and(|name| it.name.is(&name));
            let particle = match chosen {
                Some(particle) => Some(particle).filter(|it| count < it.max).filter(fits),
                None => particles.iter().find(fits),
            };
            let Some(particle) = particle else {
                self.unexpected(child, ViolationKind::UnexpectedElement);
                valid = false;
                continue;
            };
            chosen = Some(particle);
            count += 1;
            self.waiting
                .push((child, particle.content, &particle.component));
        }
        let missing = match chosen {
            Some(particle) if count < particle.min => vec![&particle.name],
            None if particles.iter().all(|it| it.min > 0) => {
                particles.iter().map(|it| &it.name).collect()
            }
            _ => Vec::new(),
        };
        if !missing.is_empty() {
            self.violation(element, ViolationKind::MissingChoice(missing));
            valid = false;
        }
        self.waiting.get_mut(first..).unwrap_or_default().reverse();
        valid
    }
}

#[derive(Clone, Copy)]
enum Shape<'a> {
    Empty,
    Text(SimpleType, &'a [Attribute]),
    Sequence(&'a [Particle]),
    Choice(&'a [Particle]),
    Undecided,
}

/// The attributes of an element, and the elements below it with theirs.
fn inside(element: &Node<'_, '_>) -> usize {
    let below = element.descendants_or_self();
    let below = below.filter(|node| node.kind() == NodeKind::Element);
    let all: usize = below.map(|node| 1 + node.attributes().count()).sum();
    all - 1
}

fn instance_name<'a>(attribute: &Node<'a, 'a>) -> Option<&'a str> {
    let name = attribute.name()?;
    (name.namespace == Some(INSTANCE)).then_some(name.local)
}
