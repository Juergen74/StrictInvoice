//! The XML node model, positions and limits.
//!
//! [`Document::parse`] reads UTF-8 XML with namespaces. It refuses document
//! type declarations, other encodings and input beyond its [`Limits`], and it
//! keeps these refusals apart from XML that is not well-formed.

mod document;
mod error;
mod position;
mod prolog;
mod scan;

pub use document::{Document, Name, Node, NodeKind};
pub use error::{LimitKind, Limits, ParseError, Unsupported};
pub use position::Position;
