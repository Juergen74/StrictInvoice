use std::collections::BTreeMap;
use std::fmt;

use strictinvoice_xml::{Document, Limits, Node, NodeKind, Position};
use strictinvoice_xpath::{
    Budget, CompileError, CompileErrorKind, DynamicContext, EvaluationError, Expression, Selector,
    StaticContext,
};

use super::{Check, GapReason, Rule, Schematron, Severity, Skipped, SourceCount};
use crate::tree::{MAX_FILE_BYTES, attribute, elements, has_text, unknown_attributes};
use crate::{Problem, ProblemKind};

const SCHEMATRON: &str = "http://purl.oclc.org/dsdl/schematron";
/// Assertions and reports in one file. `docs/ARCHITECTURE.md`, section 10.
const MAX_ASSERTIONS: usize = 20_000;
/// For reading the guideline identifiers from a code list.
const GUIDELINE_STEPS: u64 = 10_000_000;
/// The end of the context that selects the guideline identifier of an invoice.
const GUIDELINE: [&str; 2] = ["GuidelineSpecifiedDocumentContextParameter", "ID"];

pub(super) fn compile(
    name: &str,
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<Schematron, Vec<Problem>> {
    compile_within(name, files, GUIDELINE_STEPS)
}

/// Tests use fewer steps for reading the guideline identifiers.
pub(super) fn compile_within(
    name: &str,
    files: &BTreeMap<String, Vec<u8>>,
    guideline_steps: u64,
) -> Result<Schematron, Vec<Problem>> {
    let problem = |position, kind| Problem {
        file: name.into(),
        position,
        kind,
    };
    let Some(bytes) = files.get(name) else {
        return Err(vec![problem(None, ProblemKind::MissingFile(name.into()))]);
    };
    let document = Document::parse(bytes, &limits()).map_err(|error| {
        let kind = ProblemKind::Unreadable(error.to_string());
        vec![problem(Some(error.position()), kind)]
    })?;
    let root: Node<'_, '_> = document.root_element();
    if schematron_name(&root) != Some("schema") {
        let kind = ProblemKind::Invalid("the root element is not a Schematron schema".into());
        return Err(vec![problem(Some(root.position()), kind)]);
    }
    // Every expression could have another meaning.
    if attribute(&root, "queryBinding").as_deref() != Some("xslt2") {
        let kind = ProblemKind::Unsupported("queryBinding other than xslt2".into());
        return Err(vec![problem(Some(root.position()), kind)]);
    }

    // Before any expression is compiled, because that is the expensive part.
    let source = count(&document);
    if source.checks > MAX_ASSERTIONS {
        let first = checks(&document).nth(MAX_ASSERTIONS);
        let construct = format!(
            "a rule file with {} assertions, more than the limit of {MAX_ASSERTIONS},",
            source.checks
        );
        let kind = ProblemKind::Unsupported(construct);
        return Err(vec![problem(first.map(|node| node.position()), kind)]);
    }

    let mut compiler = Compiler {
        file: name,
        files,
        namespaces: BTreeMap::new(),
        lists: BTreeMap::new(),
        problems: Vec::new(),
        rules: Vec::new(),
        patterns: 0,
        skipped: Skipped::default(),
    };
    compiler.schema(&root);
    let guidelines = compiler.guidelines(guideline_steps);
    let lists = compiler.lists.into_iter();
    let lists = lists.filter_map(|(name, list)| Some((name, list?.to_vec())));
    let mut schematron = Schematron {
        rules: compiler.rules,
        lists: lists.collect(),
        guidelines,
        source,
        skipped: compiler.skipped,
        patterns: compiler.patterns,
        problems: compiler.problems,
    };
    if let Err(message) = schematron.check_source() {
        schematron
            .problems
            .push(problem(None, ProblemKind::Internal(message)));
    }
    Ok(schematron)
}

pub(super) fn limits() -> Limits {
    Limits {
        max_bytes: MAX_FILE_BYTES,
        ..Limits::default()
    }
}

/// Counts what stands in the file. This knows nothing of the compiler, so that
/// a rule that gets lost there is noticed.
fn count(document: &Document<'_>) -> SourceCount {
    let mut source = SourceCount::default();
    for node in document.root().descendants_or_self() {
        match schematron_name(&node) {
            Some("pattern") => source.patterns += 1,
            Some("rule") => source.rules.push(0),
            Some("assert" | "report") => {
                source.checks += 1;
                if let Some(checks) = source.rules.last_mut() {
                    *checks += 1;
                }
            }
            _ => {}
        }
    }
    source
}

/// The assertions and reports in document order.
fn checks<'a>(document: &'a Document<'a>) -> impl Iterator<Item = Node<'a, 'a>> {
    let nodes = document.root().descendants_or_self();
    nodes.filter(|node| matches!(schematron_name(node), Some("assert" | "report")))
}

struct Compiler<'a> {
    file: &'a str,
    files: &'a BTreeMap<String, Vec<u8>>,
    namespaces: BTreeMap<String, String>,
    /// The code lists in use. `None` for one that is missing or unreadable.
    lists: BTreeMap<String, Option<&'a [u8]>>,
    problems: Vec<Problem>,
    rules: Vec<Rule>,
    patterns: usize,
    skipped: Skipped,
}

impl<'a> Compiler<'a> {
    fn report(&mut self, node: &Node<'_, '_>, kind: ProblemKind) {
        self.report_at(node.position(), kind);
    }

    fn report_at(&mut self, position: Position, kind: ProblemKind) {
        self.problems.push(Problem {
            file: self.file.into(),
            position: Some(position),
            kind,
        });
    }

    /// Checks the attributes, and that there is no text. Returns whether the
    /// element can be used.
    fn plain(&mut self, node: &Node<'_, '_>, known: &[&str]) -> bool {
        let usable = self.known_attributes(node, known);
        if has_text(node) {
            let message = format!("{} contains text", display(node));
            self.report(node, ProblemKind::Invalid(message));
            return false;
        }
        usable
    }

    fn known_attributes(&mut self, node: &Node<'_, '_>, known: &[&str]) -> bool {
        let unknown = unknown_attributes(node, known);
        for name in &unknown {
            let construct = format!("attribute {name} of {}", display(node));
            self.report(node, ProblemKind::Unsupported(construct));
        }
        unknown.is_empty()
    }

    /// An element that is not known at its place. What is inside is not
    /// compiled, but counted.
    fn unsupported(&mut self, node: &Node<'_, '_>) {
        let construct = match node.parent() {
            Some(parent) => format!("{} in {}", display(node), display(&parent)),
            None => display(node),
        };
        self.report(node, ProblemKind::Unsupported(construct));
        for inner in node.descendants_or_self() {
            match schematron_name(&inner) {
                Some("pattern") => self.skipped.patterns += 1,
                Some("rule") => self.skipped.rules += 1,
                Some("assert" | "report") => self.skipped.checks += 1,
                _ => {}
            }
        }
    }

    fn schema(&mut self, root: &Node<'_, '_>) {
        self.plain(root, &["queryBinding", "schemaVersion"]);
        // Declarations apply to the whole file, wherever they stand.
        for node in elements(root).filter(|node| schematron_name(node) == Some("ns")) {
            self.namespace(&node);
        }
        for node in elements(root) {
            match schematron_name(&node) {
                Some("ns") => {}
                Some("title") => {
                    self.known_attributes(&node, &[]);
                    elements(&node).for_each(|child| self.unsupported(&child));
                }
                Some("pattern") => self.pattern(&node),
                _ => self.unsupported(&node),
            }
        }
    }

    fn namespace(&mut self, node: &Node<'_, '_>) {
        self.plain(node, &["prefix", "uri"]);
        elements(node).for_each(|child| self.unsupported(&child));
        let (Some(prefix), Some(uri)) = (attribute(node, "prefix"), attribute(node, "uri")) else {
            let message = "ns without prefix or uri";
            self.report(node, ProblemKind::Invalid(message.into()));
            return;
        };
        if self
            .namespaces
            .get(&prefix)
            .is_some_and(|known| *known != uri)
        {
            let message = format!("the prefix {prefix} is declared twice");
            self.report(node, ProblemKind::Invalid(message));
        }
        self.namespaces.insert(prefix, uri);
    }

    fn pattern(&mut self, node: &Node<'_, '_>) {
        let number = self.patterns;
        self.patterns += 1;
        let first = self.rules.len();
        let mut usable = self.plain(node, &[]);
        for child in elements(node) {
            if schematron_name(&child) == Some("rule") {
                self.rule(&child, number);
            } else {
                self.unsupported(&child);
                usable = false;
            }
        }
        // It could concern any rule of the pattern.
        if !usable {
            let rules = self.rules.iter_mut().skip(first);
            rules.for_each(|rule| rule.selector = None);
        }
    }

    fn rule(&mut self, node: &Node<'_, '_>, pattern: usize) {
        let mut usable = self.plain(node, &["context"]);
        let context = attribute(node, "context").unwrap_or_default();
        let selector = self.selector(node, &context);

        let mut names: Vec<String> = Vec::new();
        let mut variables = Vec::new();
        // Set once a variable has a problem. Later tests could use it.
        let mut broken = false;
        let mut checks = Vec::new();
        for child in elements(node) {
            match schematron_name(&child) {
                Some("let") => match self.variable(&child, &names) {
                    Some((name, value)) if !broken => {
                        names.push(name);
                        variables.push(value);
                    }
                    Some(_) => {}
                    None => broken = true,
                },
                Some("assert") => checks.push(self.check(&child, &context, &names, broken, false)),
                Some("report") => checks.push(self.check(&child, &context, &names, broken, true)),
                _ => {
                    self.unsupported(&child);
                    usable = false;
                }
            }
        }
        self.rules.push(Rule {
            pattern,
            context,
            position: node.position(),
            selector: selector.filter(|_| usable),
            variables,
            checks,
        });
    }

    fn selector(&mut self, node: &Node<'_, '_>, context: &str) -> Option<Selector> {
        let compiled = Selector::compile(context, &self.scope(&[]));
        let selector = self.compiled(node, "context", compiled).ok()?;
        let lists = selector
            .documents()
            .into_iter()
            .map(str::to_owned)
            .collect();
        self.require(node, lists).ok()?;
        Some(selector)
    }

    fn variable(&mut self, node: &Node<'_, '_>, names: &[String]) -> Option<(String, Expression)> {
        let usable = self.plain(node, &["name", "value"]);
        let children = elements(node).count() > 0;
        elements(node).for_each(|child| self.unsupported(&child));
        let Some(name) = attribute(node, "name") else {
            self.report(node, ProblemKind::Invalid("let without name".into()));
            return None;
        };
        let value = self.expression(node, "value", names, false).ok()?;
        (usable && !children).then_some((name, value))
    }

    fn check(
        &mut self,
        node: &Node<'_, '_>,
        context: &str,
        names: &[String],
        broken: bool,
        fails_if: bool,
    ) -> Check {
        let mut usable = self.known_attributes(node, &["id", "test", "flag"]);
        for child in elements(node) {
            self.unsupported(&child);
            usable = false;
        }
        let severity = match attribute(node, "flag").as_deref() {
            None => Severity::Error,
            Some("warning") => Severity::Warning,
            Some(other) => {
                let construct = format!("flag={other:?}");
                self.report(node, ProblemKind::Unsupported(construct));
                Severity::Error
            }
        };
        let expression = self.expression(node, "test", names, broken);
        let test = attribute(node, "test").unwrap_or_default();
        let id = attribute(node, "id");
        Check {
            id_is_generated: id.is_none(),
            id: id.unwrap_or_else(|| generated_id(context, &test)),
            severity,
            message: collapse(&node.string_value()),
            test,
            position: node.position(),
            fails_if,
            expression: if usable {
                expression
            } else {
                expression.and(Err(GapReason::Unsupported))
            },
        }
    }

    /// Compiles the expression in an attribute. Without a problem of its own,
    /// it can still be unusable because of an earlier variable.
    fn expression(
        &mut self,
        node: &Node<'_, '_>,
        name: &str,
        names: &[String],
        broken: bool,
    ) -> Result<Expression, GapReason> {
        if broken {
            return Err(GapReason::Unsupported);
        }
        let Some(source) = attribute(node, name) else {
            let message = format!("{} without {name}", display(node));
            self.report(node, ProblemKind::Invalid(message));
            return Err(GapReason::Unsupported);
        };
        let compiled = Expression::compile(&source, &self.scope(&names_of(names)));
        let expression = self.compiled(node, name, compiled)?;
        let lists = expression
            .documents()
            .into_iter()
            .map(str::to_owned)
            .collect();
        self.require(node, lists)?;
        Ok(expression)
    }

    fn scope<'s>(&'s self, variables: &'s [&'s str]) -> StaticContext<'s> {
        StaticContext {
            namespaces: &self.namespaces,
            variables,
        }
    }

    fn compiled<T>(
        &mut self,
        node: &Node<'_, '_>,
        name: &str,
        result: Result<T, CompileError>,
    ) -> Result<T, GapReason> {
        result.map_err(|error| {
            let place = format!("in {name} of {} at byte {}", display(node), error.offset);
            let kind = match error.kind {
                CompileErrorKind::Invalid(message) => {
                    ProblemKind::Invalid(format!("{message}, {place}"))
                }
                CompileErrorKind::Unsupported(construct) => {
                    ProblemKind::Unsupported(format!("{construct}, {place},"))
                }
                CompileErrorKind::LimitReached(limit) => {
                    ProblemKind::Unsupported(format!("more than the limit of {limit}, {place},"))
                }
            };
            self.report(node, kind);
            GapReason::Unsupported
        })
    }

    /// Makes the code lists available. Each problem is reported once.
    fn require(&mut self, node: &Node<'_, '_>, names: Vec<String>) -> Result<(), GapReason> {
        for name in names {
            if !self.lists.contains_key(&name) {
                let list = self.list(node, &name);
                self.lists.insert(name.clone(), list);
            }
            if let Some(None) = self.lists.get(&name) {
                return Err(GapReason::MissingResource(name));
            }
        }
        Ok(())
    }

    fn list(&mut self, node: &Node<'_, '_>, name: &str) -> Option<&'a [u8]> {
        let Some(bytes) = self.files.get(name) else {
            self.report(node, ProblemKind::MissingFile(name.into()));
            return None;
        };
        match Document::parse(bytes, &limits()) {
            Ok(_) => Some(bytes),
            Err(error) => {
                self.problems.push(Problem {
                    file: name.into(),
                    position: Some(error.position()),
                    kind: ProblemKind::Unreadable(error.to_string()),
                });
                None
            }
        }
    }

    /// The values of the code list that a rule requires for the guideline
    /// identifier of an invoice. A list that cannot be read is a problem, so
    /// that it is not taken for a profile without identifiers.
    fn guidelines(&mut self, steps: u64) -> Vec<String> {
        let rules = self.rules.iter().filter(|rule| {
            let names = rule.selector.iter().flat_map(Selector::names_from_the_end);
            let wanted = GUIDELINE.iter().rev().map(|name| Some(*name));
            names.take(GUIDELINE.len()).eq(wanted)
        });
        let checks = rules.flat_map(|rule| &rule.checks);
        let lists: Vec<_> = checks
            .filter_map(|check| Some((check.position, check.expression.as_ref().ok()?)))
            .flat_map(|(position, test)| {
                let lists = test.document_lists().into_iter();
                lists.map(move |list| (position, list))
            })
            .collect();
        if lists.is_empty() {
            return Vec::new();
        }

        let mut documents = BTreeMap::new();
        for (name, bytes) in &self.lists {
            // One that is missing or unreadable is a problem already.
            if let Some(Ok(document)) = bytes.map(|bytes| Document::parse(bytes, &limits())) {
                documents.insert(name.clone(), document);
            }
        }
        let budget = Budget::new(steps);
        let mut found: Vec<String> = Vec::new();
        for (position, list) in lists {
            match list_values(&list, &documents, &budget) {
                Ok(values) => {
                    for value in values {
                        if !found.contains(&value) {
                            found.push(value);
                        }
                    }
                }
                Err(error) => {
                    let message = format!("the guideline identifiers cannot be read: {error}");
                    self.report_at(position, ProblemKind::Invalid(message));
                }
            }
        }
        found
    }
}

/// Why a code list gives no values.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum ListError {
    Evaluation(EvaluationError),
    NotNodes,
    NoValue(Position),
    Empty,
}

impl fmt::Display for ListError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Evaluation(error) => error.fmt(f),
            Self::NotNodes => f.write_str("the result is not a list of nodes"),
            Self::NoValue(place) => {
                let (line, column) = (place.line, place.column);
                write!(
                    f,
                    "the entry at {line}:{column} of the code list has no value"
                )
            }
            Self::Empty => f.write_str("the code list has no entries"),
        }
    }
}

/// The attribute `value` of all nodes that the expression selects.
pub(super) fn list_values(
    list: &Expression,
    documents: &BTreeMap<String, Document<'_>>,
    budget: &Budget,
) -> Result<Vec<String>, ListError> {
    let context = DynamicContext {
        node: None,
        variables: &[],
        documents,
        budget,
        cache: None,
    };
    let result = list.evaluate(&context).map_err(ListError::Evaluation)?;
    let nodes = result.nodes().ok_or(ListError::NotNodes)?;
    if nodes.is_empty() {
        return Err(ListError::Empty);
    }
    let values = nodes.iter().map(|node| {
        let value = attribute(node, "value");
        value.ok_or_else(|| ListError::NoValue(node.position()))
    });
    values.collect()
}

fn names_of(names: &[String]) -> Vec<&str> {
    names.iter().map(String::as_str).collect()
}

/// The local name of an element of Schematron.
fn schematron_name<'a>(node: &Node<'a, 'a>) -> Option<&'a str> {
    let name = node.name().filter(|_| node.kind() == NodeKind::Element)?;
    (name.namespace == Some(SCHEMATRON)).then_some(name.local)
}

fn display(node: &Node<'_, '_>) -> String {
    let name = node.name().map_or("", |name| name.local);
    match node.name().and_then(|name| name.namespace) {
        Some(SCHEMATRON) => name.into(),
        _ => format!("foreign element {name}"),
    }
}

fn collapse(text: &str) -> String {
    let words: Vec<_> = text
        .split([' ', '\t', '\r', '\n'])
        .filter(|it| !it.is_empty())
        .collect();
    words.join(" ")
}

/// The same for the same context and test, wherever the rule stands. The hash
/// is FNV-1a with 64 bits. It is a name and gives no security.
fn generated_id(context: &str, test: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in context.bytes().chain([0]).chain(test.bytes()) {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    format!("SI-{hash:016x}")
}
