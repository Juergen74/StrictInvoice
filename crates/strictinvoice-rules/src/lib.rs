//! Compiles and runs Schematron and XSD resources.
//!
//! Only [`xsd`] is implemented. Nothing here opens files: the resources are
//! given as bytes, by file name.

mod problem;
pub mod xsd;

pub use problem::{Problem, ProblemKind};
