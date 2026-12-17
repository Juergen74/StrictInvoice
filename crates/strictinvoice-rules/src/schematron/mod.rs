//! The subset of ISO Schematron that the official rules use.
//!
//! [`Schematron::compile`] accepts only what docs/VALIDATION_REQUIREMENTS.md,
//! section 2, lists. Anything else becomes a [`Problem`], and every check or
//! rule that depends on it stays in its place, as one without an answer.

mod compile;
mod run;
#[cfg(test)]
mod tests;
mod xslt;

use std::collections::{BTreeMap, BTreeSet};

use strictinvoice_xml::{Document, Position};
use strictinvoice_xpath::{Expression, Functions, Selector};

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
    /// The `let`s of the schema and of its patterns, in file order. They are
    /// global, as in XSLT, and are evaluated once for each document.
    globals: Vec<Global>,
    /// Positions in `globals`, each after those it refers to.
    order: Vec<usize>,
    /// The `xsl:function`s that a rule can reach, compiled. Their bodies see
    /// the global variables.
    functions: Functions,
    /// The names of those that no rule can reach, which are not compiled.
    unused_functions: Vec<String>,
    deviations: Vec<Deviation>,
    problems: Vec<Problem>,
}

/// A place where the rules are read as the KoSIT validator reads them,
/// although the source allows another reading. Not a problem: it is recorded
/// so that a report can show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deviation {
    pub file: String,
    pub position: Position,
    pub message: String,
}

#[derive(Debug)]
struct Global {
    name: String,
    value: Result<Expression, GapReason>,
    /// The other global variables that the value refers to.
    references: BTreeSet<usize>,
    file: String,
    position: Position,
}

/// A `let` of a rule.
#[derive(Debug)]
struct Local {
    value: Expression,
    /// The global variables that it refers to.
    globals: BTreeSet<usize>,
}

#[derive(Debug)]
pub struct Rule {
    /// Number of the pattern in the file, starting with 0.
    pub pattern: usize,
    /// The `id` of that pattern, if it has one.
    pub pattern_id: Option<String>,
    /// As written, after the parameters of an abstract pattern.
    pub context: String,
    /// The file where the rule stands.
    pub file: String,
    pub position: Position,
    /// `None` if the context, or something else about the rule as a whole, has
    /// a problem.
    selector: Option<Selector>,
    /// The global variables that the context refers to.
    selector_globals: BTreeSet<usize>,
    variables: Vec<Local>,
    pub checks: Vec<Check>,
}

/// An `assert` or a `report`.
#[derive(Debug)]
pub struct Check {
    /// The one in the file, or one made from the context and the test.
    pub id: String,
    pub id_is_generated: bool,
    pub severity: Severity,
    /// With white space collapsed, and without the parts that are computed
    /// for each failure; [`Failure::message`] has them.
    pub message: String,
    /// As written, after the parameters of an abstract pattern.
    pub test: String,
    pub position: Position,
    /// A `report` fails if its test is true.
    fails_if: bool,
    /// The text and what is computed in it, in order.
    parts: Vec<Part>,
    /// The global variables that the test and the message refer to.
    globals: BTreeSet<usize>,
    expression: Result<Expression, GapReason>,
}

impl Check {
    /// Whether it is a `report`, which fails if its test is true, and not an
    /// `assert`.
    pub fn is_report(&self) -> bool {
        self.fails_if
    }
}

/// A piece of the text of a check.
#[derive(Debug)]
enum Part {
    Text(String),
    /// `value-of`
    Value(Expression),
    /// `name` without a path: the name of the context element.
    Name,
    /// `name` with a path.
    NameOf(Expression),
}

/// From the flag of a check: none and `fatal` are errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Information,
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

    /// Where the rules are read as the KoSIT validator reads them.
    pub fn deviations(&self) -> &[Deviation] {
        &self.deviations
    }

    /// The `xsl:function`s that no context, test, message or variable can
    /// reach, directly or through another function or a variable, such as
    /// `u:gln#1`. They are not compiled, and need no support.
    pub fn unused_functions(&self) -> &[String] {
        &self.unused_functions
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
