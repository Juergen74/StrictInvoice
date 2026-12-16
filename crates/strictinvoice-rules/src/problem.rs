use std::fmt;

use strictinvoice_xml::Position;

/// Something in the package that cannot be used as it is written. With any
/// problem, no invoice can be valid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub file: String,
    /// Where in the file, if it is about one place.
    pub position: Option<Position>,
    pub kind: ProblemKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProblemKind {
    /// Correct, but not supported by this crate. The text names the construct.
    Unsupported(String),
    /// Wrong by the standard.
    Invalid(String),
    /// The text names a file that is needed and not there.
    MissingFile(String),
    /// The file is not XML that can be read.
    Unreadable(String),
    /// A fault of this crate, found by its own checks.
    Internal(String),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:", self.file)?;
        if let Some(position) = &self.position {
            write!(f, "{}:{}:", position.line, position.column)?;
        }
        write!(f, " {}", self.kind)
    }
}

impl fmt::Display for ProblemKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported(construct) => write!(f, "{construct} is not supported"),
            Self::Invalid(message) => f.write_str(message),
            Self::MissingFile(name) => write!(f, "the file {name} is missing"),
            Self::Internal(message) => write!(f, "internal error: {message}"),
            Self::Unreadable(message) => write!(f, "cannot be read: {message}"),
        }
    }
}
