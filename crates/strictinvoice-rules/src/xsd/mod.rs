//! The subset of XML Schema 1.0 that the official schemas use.
//!
//! [`Schema::compile`] accepts only the constructs in section 6.1 of
//! docs/VALIDATION_REQUIREMENTS.md. Any other one becomes a [`Problem`], and the
//! elements that depend on it are undecided.

mod compile;
mod model;
mod simple;
mod validate;

use std::collections::BTreeMap;

use strictinvoice_xml::Document;

use crate::Problem;

pub use model::{Component, ExpandedName};
pub use simple::{Builtin, SimpleType};
pub use validate::{Outcome, UndecidedReason, Violation, ViolationKind};

/// A compiled schema, made from all files of one profile.
#[derive(Debug)]
pub struct Schema {
    elements: BTreeMap<ExpandedName, (model::Component, model::TypeRef)>,
    types: Vec<model::ComplexType>,
    problems: Vec<Problem>,
}

impl Schema {
    /// Compiles the files, which are given by name. The main file is the one
    /// that no other file imports. Without it, only the problems are returned.
    pub fn compile(files: &BTreeMap<String, Vec<u8>>) -> Result<Self, Vec<Problem>> {
        compile::compile(files)
    }

    /// Everything that is not supported or is wrong. Empty for a schema that
    /// can decide about every document.
    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    pub fn validate<'a>(&'a self, document: &'a Document<'a>) -> Outcome<'a> {
        validate::validate(self, document)
    }
}
