use std::fmt;

use crate::Position;

/// Bounds for reading one document. The defaults are meant for invoices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Size of the input in bytes.
    pub max_bytes: usize,
    /// Elements, attributes, namespace declarations, comments, processing
    /// instructions, CDATA sections and pieces of text, taken together.
    pub max_nodes: usize,
    /// Nesting of elements. The root element has depth 1.
    pub max_depth: usize,
    /// Attributes and namespace declarations of one element. The parser
    /// compares each attribute with all earlier ones of its element.
    pub max_attributes: usize,
    /// Namespace declarations on an element and its ancestors. The parser
    /// copies them for every element that has a declaration of its own.
    pub max_namespaces: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_bytes: 50_000_000,
            max_nodes: 1_000_000,
            max_depth: 64,
            max_attributes: 256,
            max_namespaces: 256,
        }
    }
}

/// The limit that was reached. The fields of [`Limits`] describe each one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitKind {
    Bytes,
    Nodes,
    Depth,
    Attributes,
    Namespaces,
}

/// XML that this crate refuses to read, although it may be correct.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unsupported {
    /// The document has a document type declaration.
    Dtd,
    /// The encoding is not UTF-8. The text names it.
    Encoding(String),
    /// Correct XML that the parser behind this crate reads wrongly. The text
    /// describes it.
    Construct(&'static str),
    /// The XML version is not 1.0. The text names it.
    Version(String),
}

/// Why a document was not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    /// The input is not well-formed XML, or misuses namespaces.
    NotWellFormed { message: String, position: Position },
    /// The input may be correct, but is not supported.
    Unsupported {
        feature: Unsupported,
        position: Position,
    },
    /// The input may be correct, but reaches a limit.
    LimitReached {
        limit: LimitKind,
        position: Position,
    },
}

impl ParseError {
    pub fn position(&self) -> Position {
        match self {
            Self::NotWellFormed { position, .. }
            | Self::Unsupported { position, .. }
            | Self::LimitReached { position, .. } => *position,
        }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: ", self.position())?;
        match self {
            Self::NotWellFormed { message, .. } => write!(f, "not well-formed: {message}"),
            Self::Unsupported { feature, .. } => match feature {
                Unsupported::Dtd => f.write_str("document type declarations are not supported"),
                Unsupported::Encoding(name) => write!(f, "encoding {name} is not supported"),
                Unsupported::Construct(what) => write!(f, "{what} is not supported"),
                Unsupported::Version(version) => {
                    write!(f, "XML version {version} is not supported")
                }
            },
            Self::LimitReached { limit, .. } => write!(f, "limit reached: {limit:?}"),
        }
    }
}

impl std::error::Error for ParseError {}
