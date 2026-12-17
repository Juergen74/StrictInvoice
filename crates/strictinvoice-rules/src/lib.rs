//! Compiles and runs Schematron and XSD resources.
//!
//! [`schematron`] and [`xsd`] do not depend on each other. Nothing here opens
//! files: the resources are given as bytes, by file name.

mod condition;
mod problem;
pub mod schematron;
mod tree;
pub mod xsd;

pub use condition::{Condition, ConditionError};
pub use problem::{Problem, ProblemKind};
