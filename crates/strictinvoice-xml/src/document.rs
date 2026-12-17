use std::borrow::Cow;
use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Range;

use crate::position::{self, PositionIndex};
use crate::prolog::{self, PrologError};
use crate::{LimitKind, Limits, ParseError, Position, Unsupported, scan};

/// A parsed document. It borrows the input.
pub struct Document<'input> {
    tree: roxmltree::Document<'input>,
    input: &'input [u8],
    /// Where the text given to the parser starts in the input.
    offset: usize,
    positions: PositionIndex,
}

impl<'input> Document<'input> {
    /// Reads a document from UTF-8 bytes.
    pub fn parse(input: &'input [u8], limits: &Limits) -> Result<Self, ParseError> {
        let at = |byte| position::position(input, byte);
        let malformed = |message: &str, byte| ParseError::NotWellFormed {
            message: message.into(),
            position: at(byte),
        };
        let limit = |limit, byte| ParseError::LimitReached {
            limit,
            position: at(byte),
        };

        if input.len() > limits.max_bytes {
            return Err(limit(LimitKind::Bytes, 0));
        }
        let offset = prolog::read(input).map_err(|error| match error {
            PrologError::Malformed(message, byte) => malformed(message, byte),
            PrologError::Unsupported(feature, byte) => ParseError::Unsupported {
                feature,
                position: at(byte),
            },
        })?;
        let text = std::str::from_utf8(&input[offset..])
            .map_err(|error| malformed("invalid UTF-8", offset + error.valid_up_to()))?;

        let scan = scan::scan(text, limits).map_err(|(kind, byte)| limit(kind, offset + byte))?;
        let misread = |(what, byte)| ParseError::Unsupported {
            feature: Unsupported::Construct(what),
            position: at(offset + byte),
        };
        if let Some(name) = scan.misread_name {
            return Err(misread(name));
        }
        let options = roxmltree::ParsingOptions {
            allow_dtd: false,
            // One more for the document itself.
            nodes_limit: u32::try_from(limits.max_nodes.saturating_add(1)).unwrap_or(u32::MAX),
            entity_resolver: None,
        };
        let tree = match roxmltree::Document::parse_with_options(text, options) {
            Ok(tree) => tree,
            Err(roxmltree::Error::DtdDetected) => {
                return Err(ParseError::Unsupported {
                    feature: Unsupported::Dtd,
                    position: at(offset + scan.dtd.unwrap_or_default()),
                });
            }
            Err(roxmltree::Error::NodesLimitReached) => return Err(limit(LimitKind::Nodes, 0)),
            Err(roxmltree::Error::AttributesLimitReached) => {
                return Err(limit(LimitKind::Attributes, 0));
            }
            Err(roxmltree::Error::NamespacesLimitReached) => {
                return Err(limit(LimitKind::Namespaces, 0));
            }
            Err(error) => {
                // The parser counts from its own start, so its position is
                // converted and removed from the message.
                let message = error
                    .to_string()
                    .replace(&format!(" at {}", error.pos()), "");
                return Err(malformed(&message, offset + error_byte(text, &error)));
            }
        };
        let defect = scan.defect.or_else(|| instruction_defect(&tree));
        if let Some((message, byte)) = defect {
            return Err(malformed(message, offset + byte));
        }
        if let Some(text) = scan.misread_text {
            return Err(misread(text));
        }
        Ok(Self {
            tree,
            input,
            offset,
            positions: PositionIndex::new(input),
        })
    }

    /// The document node, the parent of the root element.
    pub fn root(&self) -> Node<'_, 'input> {
        Node {
            document: self,
            inner: Inner::Tree(self.tree.root()),
        }
    }

    /// The outermost element.
    pub fn root_element(&self) -> Node<'_, 'input> {
        Node {
            document: self,
            inner: Inner::Tree(self.tree.root_element()),
        }
    }

    /// Line and column of a byte of the input.
    pub fn position(&self, byte: usize) -> Position {
        self.positions.position(self.input, byte)
    }
}

// Short, because the whole invoice would not be useful in a message.
impl fmt::Debug for Document<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Document({} bytes)", self.input.len())
    }
}

/// The parser accepts processing instructions with a colon in the target, and
/// without white space behind it.
fn instruction_defect(tree: &roxmltree::Document<'_>) -> Option<(&'static str, usize)> {
    tree.root().descendants().find_map(|node| {
        let instruction = node.pi()?;
        let start = node.range().start;
        let rest = &tree.input_text()[start + 2 + instruction.target.len()..];
        let separated = rest.starts_with([' ', '\t', '\r', '\n']) || rest.starts_with("?>");
        let valid = separated && !instruction.target.contains(':');
        (!valid).then_some(("invalid processing instruction", start))
    })
}

fn error_byte(text: &str, error: &roxmltree::Error) -> usize {
    use roxmltree::Error::{NoRootNode, UnclosedRootNode, UnexpectedEndOfStream};
    if matches!(error, NoRootNode | UnclosedRootNode | UnexpectedEndOfStream) {
        return text.len();
    }
    // Rows end at LF, and columns count characters.
    let position = error.pos();
    let row = position.row.saturating_sub(1) as usize;
    let line = match row.checked_sub(1) {
        None => 0,
        Some(row) => text
            .match_indices('\n')
            .nth(row)
            .map_or(text.len(), |(index, _)| index + 1),
    };
    let column = position.col.saturating_sub(1) as usize;
    let length = text[line..].char_indices().nth(column);
    length.map_or(text.len(), |(index, _)| line + index)
}

/// Comments and processing instructions are read but are not nodes, because no
/// rule and no schema can see them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    Document,
    Element,
    Attribute,
    /// A run of text and CDATA sections. A comment or processing instruction
    /// ends it, so one element can have neighbouring text nodes.
    Text,
}

/// An expanded name. Prefixes never matter for comparing names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Name<'a> {
    /// `None` if the name is in no namespace.
    pub namespace: Option<&'a str>,
    pub local: &'a str,
}

/// A node of a [`Document`]. Two values are equal if they are the same node.
#[derive(Clone, Copy)]
pub struct Node<'doc, 'input> {
    document: &'doc Document<'input>,
    inner: Inner<'doc, 'input>,
}

#[derive(Clone, Copy)]
enum Inner<'doc, 'input> {
    Tree(roxmltree::Node<'doc, 'input>),
    Attribute {
        owner: roxmltree::Node<'doc, 'input>,
        /// Position among the attributes of the owner, starting at 1.
        number: usize,
        attribute: roxmltree::Attribute<'doc, 'input>,
    },
}

impl<'doc, 'input> Node<'doc, 'input> {
    pub fn document(&self) -> &'doc Document<'input> {
        self.document
    }

    pub fn kind(&self) -> NodeKind {
        match &self.inner {
            Inner::Attribute { .. } => NodeKind::Attribute,
            Inner::Tree(node) if node.is_element() => NodeKind::Element,
            Inner::Tree(node) if node.is_text() => NodeKind::Text,
            Inner::Tree(_) => NodeKind::Document,
        }
    }

    /// The name of an element or attribute.
    pub fn name(&self) -> Option<Name<'doc>> {
        let (namespace, local) = match &self.inner {
            Inner::Attribute { attribute, .. } => (attribute.namespace(), attribute.name()),
            Inner::Tree(node) if node.is_element() => {
                (node.tag_name().namespace(), node.tag_name().name())
            }
            Inner::Tree(_) => return None,
        };
        // `xmlns=""` takes the element out of every namespace.
        let namespace = namespace.filter(|name| !name.is_empty());
        Some(Name { namespace, local })
    }

    /// The name of an element or attribute as written, with its prefix, as
    /// XPath `name()` gives it. `None` for other nodes.
    pub fn written_name(&self) -> Option<&'doc str> {
        let text = self.document.tree.input_text();
        let node = match &self.inner {
            Inner::Attribute { attribute, .. } => return text.get(attribute.range_qname()),
            Inner::Tree(node) if node.is_element() => node,
            Inner::Tree(_) => return None,
        };
        let tag = text.get(node.range().start..)?.strip_prefix('<')?;
        let end = tag.find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>');
        tag.get(..end.unwrap_or(tag.len()))
    }

    /// The parent. For an attribute, this is its element.
    pub fn parent(&self) -> Option<Self> {
        match &self.inner {
            Inner::Attribute { owner, .. } => Some(self.with(*owner)),
            Inner::Tree(node) => node.parent().map(|parent| self.with(parent)),
        }
    }

    /// Elements and text below this node, in document order.
    pub fn children(&self) -> impl Iterator<Item = Self> + use<'doc, 'input> {
        let node = *self;
        let children = self.tree().into_iter().flat_map(|tree| tree.children());
        children.filter(is_node).map(move |child| node.with(child))
    }

    /// This node and all elements and text below it, in document order. It does
    /// not return attributes of the elements.
    pub fn descendants_or_self(&self) -> impl Iterator<Item = Self> + use<'doc, 'input> {
        let node = *self;
        let below = self.tree().into_iter().flat_map(|tree| tree.descendants());
        let below = below.skip(1).filter(is_node);
        std::iter::once(node).chain(below.map(move |child| node.with(child)))
    }

    /// The attributes of an element, in the order of the input. Namespace
    /// declarations are not attributes.
    pub fn attributes(&self) -> impl Iterator<Item = Self> + use<'doc, 'input> {
        let document = self.document;
        self.tree().into_iter().flat_map(move |owner| {
            let numbered = (1..).zip(owner.attributes());
            numbered.map(move |(number, attribute)| Self {
                document,
                inner: Inner::Attribute {
                    owner,
                    number,
                    attribute,
                },
            })
        })
    }

    /// The text of an attribute or text node. For an element or the document,
    /// all text below it, joined across comments and CDATA sections.
    pub fn string_value(&self) -> Cow<'doc, str> {
        let node = match &self.inner {
            Inner::Attribute { attribute, .. } => return Cow::Borrowed(attribute.value()),
            Inner::Tree(node) => node,
        };
        let mut texts = node
            .descendants()
            .filter(roxmltree::Node::is_text)
            .filter_map(|text| text.text());
        let first = texts.next().unwrap_or_default();
        match texts.next() {
            None => Cow::Borrowed(first),
            Some(second) => {
                let mut joined = format!("{first}{second}");
                joined.extend(texts);
                Cow::Owned(joined)
            }
        }
    }

    /// The namespace bound to a prefix at this node, or to the default
    /// namespace for an empty prefix.
    pub fn resolve_prefix(&self, prefix: &str) -> Option<&'doc str> {
        let node = match &self.inner {
            Inner::Attribute { owner, .. } => owner,
            Inner::Tree(node) => node,
        };
        if prefix == "xml" {
            return Some(roxmltree::NS_XML_URI);
        }
        let prefix = Some(prefix).filter(|prefix| !prefix.is_empty());
        node.lookup_namespace_uri(prefix)
            .filter(|name| !name.is_empty())
    }

    /// The bytes of this node in the input, including tags, quotes and CDATA
    /// markers.
    pub fn span(&self) -> Range<usize> {
        let range = match &self.inner {
            Inner::Attribute { attribute, .. } => attribute.range(),
            Inner::Tree(node) if node.is_text() => node.range().start..text_end(node),
            Inner::Tree(node) if node.is_element() => node.range(),
            Inner::Tree(_) => return 0..self.document.input.len(),
        };
        self.document.offset + range.start..self.document.offset + range.end
    }

    /// Where the node starts.
    pub fn position(&self) -> Position {
        self.document.position(self.span().start)
    }

    /// Compares two nodes of the **same** document. A parent comes before its
    /// attributes, and they come before its children.
    pub fn document_order(&self, other: &Self) -> Ordering {
        debug_assert!(std::ptr::eq(self.document, other.document));
        self.key().cmp(&other.key())
    }

    fn key(&self) -> (u32, usize) {
        match &self.inner {
            Inner::Tree(node) => (node.id().get(), 0),
            Inner::Attribute { owner, number, .. } => (owner.id().get(), *number),
        }
    }

    fn tree(&self) -> Option<roxmltree::Node<'doc, 'input>> {
        match &self.inner {
            Inner::Tree(node) => Some(*node),
            Inner::Attribute { .. } => None,
        }
    }

    fn with(&self, node: roxmltree::Node<'doc, 'input>) -> Self {
        Self {
            document: self.document,
            inner: Inner::Tree(node),
        }
    }
}

fn is_node(node: &roxmltree::Node<'_, '_>) -> bool {
    node.is_element() || node.is_text()
}

/// The parser gives only the first piece of text that it joined with CDATA
/// sections. The run ends where the next node or the end tag starts.
fn text_end(node: &roxmltree::Node<'_, '_>) -> usize {
    if let Some(next) = node.next_sibling() {
        return next.range().start;
    }
    let parent = node.parent().map_or(node.range(), |parent| parent.range());
    let text = &node.document().input_text()[parent.clone()];
    text.rfind("</")
        .map_or(parent.end, |end| parent.start + end)
}

impl fmt::Debug for Node<'_, '_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let local = self.name().map_or("", |name| name.local);
        write!(f, "{:?}({local} at {})", self.kind(), self.position())
    }
}

impl PartialEq for Node<'_, '_> {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.document, other.document) && self.key() == other.key()
    }
}

impl Eq for Node<'_, '_> {}

impl Hash for Node<'_, '_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.key().hash(state);
    }
}
