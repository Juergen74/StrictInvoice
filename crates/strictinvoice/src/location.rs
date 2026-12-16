use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write};
use std::ops::Range;
use std::sync::Arc;

use strictinvoice_xml::{Document, Name, Node, NodeKind, ParseError};

/// A place in a text file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    byte: usize,
    line: usize,
    column: usize,
}

impl Position {
    /// Offset in bytes, starting at 0.
    pub fn byte(&self) -> usize {
        self.byte
    }

    /// Starting at 1.
    pub fn line(&self) -> usize {
        self.line
    }

    /// In characters, starting at 1.
    pub fn column(&self) -> usize {
        self.column
    }
}

impl From<strictinvoice_xml::Position> for Position {
    fn from(position: strictinvoice_xml::Position) -> Self {
        Self {
            byte: position.byte,
            line: position.line,
            column: position.column,
        }
    }
}

impl fmt::Display for Position {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.line, self.column)
    }
}

/// An element or attribute of the invoice, or a place in XML that cannot be
/// read. It is cheap to clone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location(Arc<Place>);

#[derive(Debug, PartialEq, Eq)]
struct Place {
    span: Range<usize>,
    position: Position,
    step: Option<Arc<Step>>,
}

/// One step of a path. Places below the same element share its steps.
#[derive(Debug, PartialEq, Eq)]
struct Step {
    above: Option<Arc<Step>>,
    name: Arc<str>,
    /// Among the elements of the same name. `None` for an attribute.
    number: Option<usize>,
}

impl Location {
    /// The bytes of the element, with its tags, or of the attribute.
    pub fn span(&self) -> Range<usize> {
        self.0.span.clone()
    }

    /// Where the element or attribute starts.
    pub fn position(&self) -> Position {
        self.0.position
    }

    /// An XPath of the form `/Q{namespace}name[1]/@name`. `None` if the XML
    /// cannot be read.
    pub fn path(&self) -> Option<String> {
        let mut steps = Vec::new();
        let mut next = self.0.step.as_ref();
        while let Some(step) = next {
            steps.push(step);
            next = step.above.as_ref();
        }
        let mut path = String::new();
        for step in steps.iter().rev() {
            path.push('/');
            path.push_str(&step.name);
            if let Some(number) = step.number {
                // Writing to a string cannot fail.
                let _ = write!(path, "[{number}]");
            }
        }
        (!path.is_empty()).then_some(path)
    }

    pub(crate) fn of_error(error: &ParseError) -> Self {
        let position = Position::from(error.position());
        Self(Arc::new(Place {
            span: position.byte..position.byte,
            position,
            step: None,
        }))
    }
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.position.fmt(f)
    }
}

/// The number that stands for a node: where it starts. No two elements or
/// attributes start at the same byte, and the order is the document order.
pub(crate) fn key(node: &Node<'_, '_>) -> usize {
    node.span().start
}

/// An element whose end has not been reached.
struct Open {
    end: usize,
    name: Arc<str>,
    number: usize,
    /// How many children of each name there were, by the number of the name.
    children: BTreeMap<usize, usize>,
    /// Made when it is needed.
    step: Option<Arc<Step>>,
}

/// The number of each name, and how it is written in a path.
type Names<'a> = BTreeMap<(Option<&'a str>, &'a str), (usize, Arc<str>)>;

/// Finds the nodes in one walk over the document, because counting the elements
/// before each single one could take very long.
pub(crate) fn locate<'a>(
    document: &'a Document<'a>,
    keys: &BTreeSet<usize>,
) -> BTreeMap<usize, Location> {
    let mut found = BTreeMap::new();
    let mut names: Names<'a> = BTreeMap::new();
    let mut open: Vec<Open> = Vec::new();
    let root: Node<'a, 'a> = document.root();
    for node in root.descendants_or_self() {
        let Some(name) = node.name().filter(|_| node.kind() == NodeKind::Element) else {
            continue;
        };
        if found.len() == keys.len() {
            break;
        }
        let span = node.span();
        while open.pop_if(|it| it.end <= span.start).is_some() {}
        let next = names.len();
        let entry = names.entry((name.namespace, name.local));
        let (id, text) = entry.or_insert_with(|| (next, written(&name)));
        let number = open.last_mut().map_or(1, |above| {
            let count = above.children.entry(*id).or_default();
            *count += 1;
            *count
        });
        open.push(Open {
            end: span.end,
            name: Arc::clone(text),
            number,
            children: BTreeMap::new(),
            step: None,
        });
        if keys.contains(&span.start) {
            let step = steps(&mut open);
            found.insert(span.start, place(&node, step));
        }
        // Only if something inside the element is wanted.
        if keys.range(span.start + 1..span.end).next().is_some() {
            for attribute in node.attributes() {
                if let (true, Some(name)) = (keys.contains(&key(&attribute)), attribute.name()) {
                    let step = Step {
                        above: steps(&mut open),
                        name: format!("@{}", written(&name)).into(),
                        number: None,
                    };
                    let place = place(&attribute, Some(Arc::new(step)));
                    found.insert(key(&attribute), place);
                }
            }
        }
    }
    found
}

fn place(node: &Node<'_, '_>, step: Option<Arc<Step>>) -> Location {
    Location(Arc::new(Place {
        span: node.span(),
        position: node.position().into(),
        step,
    }))
}

/// The step of the last open element, with all above it.
fn steps(open: &mut [Open]) -> Option<Arc<Step>> {
    let mut above: Option<Arc<Step>> = None;
    for element in open {
        let step = element.step.get_or_insert_with(|| {
            Arc::new(Step {
                above: above.take(),
                name: Arc::clone(&element.name),
                number: Some(element.number),
            })
        });
        above = Some(Arc::clone(step));
    }
    above
}

fn written(name: &Name<'_>) -> Arc<str> {
    match name.namespace {
        Some(namespace) => format!("Q{{{namespace}}}{}", name.local).into(),
        None => name.local.into(),
    }
}
