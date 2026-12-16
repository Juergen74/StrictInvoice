//! The subset of ISO Schematron that the official rules use.
//!
//! [`Schematron::compile`] accepts only what docs/VALIDATION_REQUIREMENTS.md,
//! section 2, lists. Anything else becomes a [`Problem`], and every check or
//! rule that depends on it stays in its place, as one without an answer.

mod compile;
mod run;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use strictinvoice_xml::{Document, Position};
use strictinvoice_xpath::{Expression, Selector};

use crate::Problem;

pub use run::{
    CheckCount, CheckGap, Failure, GapReason, Outcome, PlacementCount, PlacementGap, StageGap,
};

/// The compiled rules of one profile.
#[derive(Debug)]
pub struct Schematron {
    /// In file order, and grouped by pattern.
    rules: Vec<Rule>,
    /// Code lists that the rules refer to.
    lists: BTreeMap<String, Vec<u8>>,
    guidelines: Vec<String>,
    /// What stands in the file, from a walk of its own.
    source: SourceCount,
    /// What is in unsupported places, and therefore not in `rules`.
    skipped: Skipped,
    patterns: usize,
    problems: Vec<Problem>,
}

#[derive(Debug)]
pub struct Rule {
    /// Number of the pattern in the file, starting with 0.
    pub pattern: usize,
    /// As written.
    pub context: String,
    pub position: Position,
    /// `None` if the context, or something else about the rule as a whole, has
    /// a problem.
    selector: Option<Selector>,
    variables: Vec<Expression>,
    pub checks: Vec<Check>,
}

/// An `assert` or a `report`.
#[derive(Debug)]
pub struct Check {
    /// The one in the file, or one made from the context and the test.
    pub id: String,
    pub id_is_generated: bool,
    pub severity: Severity,
    /// With white space collapsed.
    pub message: String,
    /// As written.
    pub test: String,
    pub position: Position,
    /// A `report` fails if its test is true.
    fails_if: bool,
    expression: Result<Expression, GapReason>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

/// Elements in the raw file.
#[derive(Debug, Default, PartialEq, Eq)]
struct SourceCount {
    patterns: usize,
    /// The checks of each rule.
    rules: Vec<usize>,
    checks: usize,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Skipped {
    patterns: usize,
    rules: usize,
    checks: usize,
}

impl Schematron {
    /// Compiles one of the files. The others are the code lists that it can
    /// refer to by name. Without a usable root element, only the problems are
    /// returned.
    pub fn compile(name: &str, files: &BTreeMap<String, Vec<u8>>) -> Result<Self, Vec<Problem>> {
        compile::compile(name, files)
    }

    /// Everything that is not supported, wrong or missing. With any problem, no
    /// document can be valid.
    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    /// The assertions and reports in the file, also the unsupported ones.
    pub fn source_checks(&self) -> usize {
        self.source.checks
    }

    /// The guideline identifiers that the rules accept in an invoice. Empty if
    /// no rule has a code list for them. If one cannot be read, that is one of
    /// the [`problems`](Self::problems).
    pub fn guidelines(&self) -> &[String] {
        &self.guidelines
    }

    /// Runs all rules on a document, which should have passed the XSD. `steps`
    /// limits the work, see [`Budget`](strictinvoice_xpath::Budget).
    pub fn run<'a>(&'a self, document: &'a Document<'a>, steps: u64) -> Outcome<'a> {
        run::run(self, document, steps)
    }

    /// Whether everything in the raw file is either compiled or known as
    /// unsupported. Anything else is a fault of the compiler.
    fn check_source(&self) -> Result<(), String> {
        let checks: usize = self.rules.iter().map(|rule| rule.checks.len()).sum();
        let pairs = [
            (
                "patterns",
                self.source.patterns,
                self.patterns + self.skipped.patterns,
            ),
            (
                "rules",
                self.source.rules.len(),
                self.rules.len() + self.skipped.rules,
            ),
            ("checks", self.source.checks, checks + self.skipped.checks),
        ];
        match pairs.iter().find(|(_, source, known)| source != known) {
            Some((name, source, known)) => Err(format!(
                "{source} {name} in the file, but {known} accounted for"
            )),
            None => Ok(()),
        }
    }
}
