use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use strictinvoice_xml::{Document, Limits, Node, NodeKind, Position};
use strictinvoice_xpath::{
    Budget, CompileError, CompileErrorKind, DynamicContext, EvaluationError, Expression, Functions,
    Selector, StaticContext,
};

use super::xslt::{self, Written};
use super::{
    Check, Deviation, GapReason, Global, Local, Part, Rule, Schematron, Severity, Skipped,
    SourceCount,
};
use crate::tree::{MAX_FILE_BYTES, attribute, elements, has_text, is_space, unknown_attributes};
use crate::{Problem, ProblemKind};

const SCHEMATRON: &str = "http://purl.oclc.org/dsdl/schematron";
/// Assertions and reports in one file. `docs/ARCHITECTURE.md`, section 10.
const MAX_ASSERTIONS: usize = 20_000;
/// For reading the guideline identifiers from a code list.
const GUIDELINE_STEPS: u64 = 10_000_000;
/// The end of the context that selects the guideline identifier of an invoice.
const GUIDELINE: [&str; 2] = ["GuidelineSpecifiedDocumentContextParameter", "ID"];
/// Files that one rule file may include, directly or not.
const MAX_INCLUDED: usize = 64;
/// Nesting of elements that are counted, across files.
const MAX_DEPTH: usize = 64;
/// Elements of the rule file with all includes and abstract patterns
/// expanded. The files can include the same file many times, so neither the
/// number of files nor the depth bounds this. CEN 1.3.16 has 1,812 and
/// XRechnung 2.6.0 has 270; five times the limit of assertions leaves room for
/// their rules, variables and message parts.
const MAX_EXPANDED: usize = 5 * MAX_ASSERTIONS;

/// The one duplicated parameter that is resolved as the KoSIT validator
/// resolves it: the first declaration counts. `docs/XRECHNUNG_REVIEW.md`,
/// section 3.3, and the owner's decision 2 in section 9. Any other duplicated
/// parameter is a problem. Instance pattern, abstract pattern, parameter.
const KNOWN_DUPLICATE: (&str, &str, &str) = ("EN16931-CII-Syntax", "EN16931-CII", "CII-SR-282");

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
    let files: Files<'_> = files
        .iter()
        .map(|(name, bytes)| (name.clone(), readable(bytes)))
        .collect();
    let files = &files;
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

    let mut sources = Sources {
        documents: BTreeMap::new(),
        targets: BTreeMap::new(),
        problems: Vec::new(),
    };
    sources.load(name, document, files);
    let sources = sources;
    let Some(root) = sources.documents.get(name).map(Document::root_element) else {
        return Err(vec![problem(
            None,
            ProblemKind::Internal("the rule file is lost".into()),
        )]);
    };

    // Before any expression is compiled, because that is the expensive part.
    let mut source = Tally::default();
    let abstracts = sources.abstracts(name, &root);
    sources.tally(name, &root, &abstracts, &mut source);
    if let Some((file, position, construct)) = source.stop {
        let kind = ProblemKind::Unsupported(construct);
        return Err(vec![Problem {
            file,
            position: Some(position),
            kind,
        }]);
    }

    let mut compiler = Compiler {
        file: name.to_owned(),
        files,
        sources: &sources,
        abstracts,
        namespaces: BTreeMap::new(),
        lists: BTreeMap::new(),
        problems: sources.problems.clone(),
        rules: Vec::new(),
        patterns: 0,
        pattern_ids: BTreeMap::new(),
        globals: Vec::new(),
        global_names: Vec::new(),
        deviations: Vec::new(),
        skipped: Tally::default(),
        params: BTreeMap::new(),
        functions: Functions::default(),
        written: Vec::new(),
        failed: BTreeSet::new(),
        unused_functions: Vec::new(),
    };
    compiler.schema(name, &root);
    compiler.link();
    let guidelines = compiler.guidelines(guideline_steps);
    let order = compiler.order();
    let lists = compiler.lists.into_iter();
    let lists = lists.filter_map(|(name, list)| Some((name, list?.to_vec())));
    let mut schematron = Schematron {
        rules: compiler.rules,
        lists: lists.collect(),
        guidelines,
        source: source.into(),
        skipped: compiler.skipped.into(),
        patterns: compiler.patterns,
        globals: compiler.globals,
        order,
        functions: compiler.functions,
        unused_functions: compiler.unused_functions,
        deviations: compiler.deviations,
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

/// The files by name, each as [`readable`] gives it.
type Files<'f> = BTreeMap<String, Cow<'f, [u8]>>;

/// The bytes of a file, or, for a file that declares ISO-8859-1 and has only
/// ASCII characters, the same bytes with the encoding declaration replaced by
/// spaces. Such a file reads the same in both encodings, and every place in it
/// stays where it is. A file with other characters stays as it is, and the
/// parser refuses it with its encoding named.
fn readable(bytes: &[u8]) -> Cow<'_, [u8]> {
    let Some(declaration) = bytes.strip_prefix(b"<?xml ") else {
        return Cow::Borrowed(bytes);
    };
    let end = declaration.windows(2).position(|pair| pair == b"?>");
    let Some(declaration) = end.and_then(|end| declaration.get(..end)) else {
        return Cow::Borrowed(bytes);
    };
    let start = 6;
    let found = ["encoding=\"ISO-8859-1\"", "encoding='ISO-8859-1'"]
        .iter()
        .find_map(|it| {
            let at = declaration
                .windows(it.len())
                .position(|window| window.eq_ignore_ascii_case(it.as_bytes()))?;
            Some((start + at, it.len()))
        });
    let Some((at, length)) = found else {
        return Cow::Borrowed(bytes);
    };
    if !bytes.is_ascii() {
        return Cow::Borrowed(bytes);
    }
    let mut copy = bytes.to_vec();
    copy.iter_mut()
        .skip(at)
        .take(length)
        .for_each(|byte| *byte = b' ');
    Cow::Owned(copy)
}

/// The rule file and the files it includes, each read once.
struct Sources<'a> {
    documents: BTreeMap<String, Document<'a>>,
    /// The file that each `include` names, by its file and byte offset.
    /// `None` if it cannot be used, which is a problem.
    targets: BTreeMap<(String, usize), Option<String>>,
    problems: Vec<Problem>,
}

/// Patterns, rules and checks, counted by walking the files.
#[derive(Debug, Default)]
struct Tally {
    patterns: usize,
    /// The checks of each rule.
    rules: Vec<usize>,
    checks: usize,
    /// Elements walked so far.
    elements: usize,
    /// Why the walk stopped early, with the file and place: a limit was
    /// reached. Nothing is compiled then.
    stop: Option<(String, Position, String)>,
}

impl From<Tally> for SourceCount {
    fn from(tally: Tally) -> Self {
        Self {
            patterns: tally.patterns,
            rules: tally.rules,
            checks: tally.checks,
        }
    }
}

impl From<Tally> for Skipped {
    fn from(tally: Tally) -> Self {
        Self {
            patterns: tally.patterns,
            rules: tally.rules.len(),
            checks: tally.checks,
        }
    }
}

impl<'a> Sources<'a> {
    /// Reads every file that is included, directly or not.
    fn load(&mut self, name: &str, document: Document<'a>, files: &'a Files<'_>) {
        self.documents.insert(name.to_owned(), document);
        let mut waiting = vec![name.to_owned()];
        while let Some(file) = waiting.pop() {
            let Some(document) = self.documents.get(&file) else {
                continue;
            };
            let includes: Vec<(usize, Position, Option<String>)> = document
                .root()
                .descendants_or_self()
                .filter(|node| schematron_name(node) == Some("include"))
                .map(|node| (node.span().start, node.position(), attribute(&node, "href")))
                .collect();
            for (offset, position, href) in includes {
                let target = match href.as_deref().map(|href| resolve(&file, href)) {
                    None => Err(ProblemKind::Invalid("include without href".into())),
                    Some(Err(kind)) => Err(kind),
                    Some(Ok(target)) if self.documents.contains_key(&target) => Ok(target),
                    Some(Ok(target)) => self.read(&target, files).map(|()| {
                        waiting.push(target.clone());
                        target
                    }),
                };
                let target = target.map_err(|kind| {
                    self.problems.push(Problem {
                        file: file.clone(),
                        position: Some(position),
                        kind,
                    });
                });
                self.targets.insert((file.clone(), offset), target.ok());
            }
        }
    }

    fn read(&mut self, name: &str, files: &'a Files<'_>) -> Result<(), ProblemKind> {
        if self.documents.len() > MAX_INCLUDED {
            let construct = format!("more than {MAX_INCLUDED} included files");
            return Err(ProblemKind::Unsupported(construct));
        }
        let bytes = files
            .get(name)
            .map(|bytes| &**bytes)
            .ok_or_else(|| ProblemKind::MissingFile(name.into()))?;
        match Document::parse(bytes, &limits()) {
            Ok(document) => {
                self.documents.insert(name.into(), document);
                Ok(())
            }
            Err(error) => {
                self.problems.push(Problem {
                    file: name.into(),
                    position: Some(error.position()),
                    kind: ProblemKind::Unreadable(error.to_string()),
                });
                Err(ProblemKind::Invalid(format!(
                    "the file {name} cannot be read"
                )))
            }
        }
    }

    /// The element children, with each `include` replaced by the root element
    /// of the file it names, and the file of each. An include that cannot be
    /// used gives nothing; that is a problem already. `trail` holds the files
    /// on the way, so that a file that includes itself is found.
    fn children<'d>(
        &'d self,
        file: &str,
        node: &Node<'d, 'd>,
        trail: &mut Vec<String>,
        cycles: &mut Vec<(String, Position)>,
    ) -> Vec<(String, Node<'d, 'd>)> {
        let mut found = Vec::new();
        for child in elements(node) {
            if schematron_name(&child) != Some("include") {
                found.push((file.to_owned(), child));
                continue;
            }
            let key = (file.to_owned(), child.span().start);
            let Some(Some(target)) = self.targets.get(&key) else {
                continue;
            };
            if trail.contains(target) {
                cycles.push((file.to_owned(), child.position()));
                continue;
            }
            let Some(document) = self.documents.get(target) else {
                continue;
            };
            let root = document.root_element();
            if schematron_name(&root) == Some("include") {
                // An included include is followed like any other.
                trail.push(target.clone());
                let wrapper = document.root();
                found.extend(self.children(target, &wrapper, trail, cycles));
                trail.pop();
            } else {
                found.push((target.clone(), root));
            }
        }
        found
    }

    /// The abstract patterns by `id`, wherever they stand.
    fn abstracts<'d>(
        &'d self,
        file: &str,
        root: &Node<'d, 'd>,
    ) -> BTreeMap<String, (String, Node<'d, 'd>)> {
        let mut found = BTreeMap::new();
        let mut trail = vec![file.to_owned()];
        for (file, node) in self.children(file, root, &mut trail, &mut Vec::new()) {
            let is_abstract = attribute(&node, "abstract").as_deref() == Some("true");
            if let Some(id) = attribute(&node, "id")
                && schematron_name(&node) == Some("pattern")
                && is_abstract
            {
                found.entry(id).or_insert((file, node));
            }
        }
        found
    }

    /// Counts what stands in the files. This knows nothing of the compiler, so
    /// that a rule that gets lost there is noticed. An abstract pattern counts
    /// once for each pattern that uses it. `trail` holds the files on the way,
    /// and `depth` ends a pattern that uses itself through a nested one.
    fn tally<'d>(
        &'d self,
        file: &str,
        node: &Node<'d, 'd>,
        abstracts: &BTreeMap<String, (String, Node<'d, 'd>)>,
        tally: &mut Tally,
    ) {
        self.tally_within(file, node, abstracts, tally, &mut vec![file.to_owned()], 0);
    }

    fn tally_within<'d>(
        &'d self,
        file: &str,
        node: &Node<'d, 'd>,
        abstracts: &BTreeMap<String, (String, Node<'d, 'd>)>,
        tally: &mut Tally,
        trail: &mut Vec<String>,
        depth: usize,
    ) {
        if tally.stop.is_some() {
            return;
        }
        tally.elements += 1;
        let limit = if depth > MAX_DEPTH {
            Some(format!("nesting deeper than {MAX_DEPTH} elements"))
        } else if tally.elements > MAX_EXPANDED {
            Some(format!(
                "a rule file that expands to more than {MAX_EXPANDED} elements"
            ))
        } else {
            None
        };
        if let Some(construct) = limit {
            tally.stop = Some((file.to_owned(), node.position(), construct));
            return;
        }
        match schematron_name(node) {
            Some("pattern") if attribute(node, "abstract").as_deref() == Some("true") => return,
            Some("pattern") => {
                tally.patterns += 1;
                if let Some((base_file, base)) =
                    attribute(node, "is-a").and_then(|id| abstracts.get(&id))
                {
                    self.tally_children(base_file, base, abstracts, tally, trail, depth);
                }
            }
            Some("rule") => tally.rules.push(0),
            Some("assert" | "report") => {
                tally.checks += 1;
                if tally.checks > MAX_ASSERTIONS {
                    let construct =
                        format!("a rule file with more than {MAX_ASSERTIONS} assertions");
                    tally.stop = Some((file.to_owned(), node.position(), construct));
                    return;
                }
                if let Some(checks) = tally.rules.last_mut() {
                    *checks += 1;
                }
            }
            _ => {}
        }
        self.tally_children(file, node, abstracts, tally, trail, depth);
    }

    fn tally_children<'d>(
        &'d self,
        file: &str,
        node: &Node<'d, 'd>,
        abstracts: &BTreeMap<String, (String, Node<'d, 'd>)>,
        tally: &mut Tally,
        trail: &mut Vec<String>,
        depth: usize,
    ) {
        for (child_file, child) in self.children(file, node, trail, &mut Vec::new()) {
            if tally.stop.is_some() {
                return;
            }
            let entered = child_file != file;
            if entered {
                trail.push(child_file.clone());
            }
            self.tally_within(&child_file, &child, abstracts, tally, trail, depth + 1);
            if entered {
                trail.pop();
            }
        }
    }
}

/// The name of an included file: `href` relative to the folder of the file
/// that includes it. It must stay among the files that were given.
fn resolve(file: &str, href: &str) -> Result<String, ProblemKind> {
    let outside =
        || ProblemKind::Unsupported(format!("include of {href:?}, which is not a relative path"));
    if href.is_empty() || href.contains([':', '#', '?', '\\']) || href.starts_with('/') {
        return Err(outside());
    }
    let mut parts: Vec<&str> = file.split('/').collect();
    parts.pop();
    for part in href.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err(ProblemKind::Unsupported(format!(
                        "include of {href:?}, which leaves the files of the rules"
                    )));
                }
            }
            part => parts.push(part),
        }
    }
    Ok(parts.join("/"))
}

/// A `let` of the schema or of a pattern.
struct Declared {
    name: String,
    value: Option<String>,
    file: String,
    position: Position,
}

struct Compiler<'d, 'a: 'd> {
    /// The file of the element that is being compiled.
    file: String,
    files: &'a Files<'a>,
    sources: &'d Sources<'a>,
    abstracts: BTreeMap<String, (String, Node<'d, 'd>)>,
    namespaces: BTreeMap<String, String>,
    /// The code lists in use. `None` for one that is missing or unreadable.
    lists: BTreeMap<String, Option<&'a [u8]>>,
    problems: Vec<Problem>,
    rules: Vec<Rule>,
    patterns: usize,
    /// The patterns with an `id`, and where.
    pattern_ids: BTreeMap<String, Position>,
    globals: Vec<Global>,
    global_names: Vec<String>,
    deviations: Vec<Deviation>,
    skipped: Tally,
    /// The parameters of each instance, read once, by file and byte offset.
    params: BTreeMap<(String, usize), Params>,
    /// All `xsl:function`s are declared; only those that a rule can reach
    /// are compiled.
    functions: Functions,
    /// Each function as written, with its file, until it is compiled.
    written: Vec<Option<(String, Written)>>,
    /// The functions that have a problem.
    failed: BTreeSet<usize>,
    unused_functions: Vec<String>,
}

/// The parameters of an instance of an abstract pattern.
type Params = BTreeMap<String, String>;

impl<'d, 'a: 'd> Compiler<'d, 'a> {
    fn report(&mut self, node: &Node<'_, '_>, kind: ProblemKind) {
        self.report_at(node.position(), kind);
    }

    fn report_at(&mut self, position: Position, kind: ProblemKind) {
        self.problems.push(Problem {
            file: self.file.clone(),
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
    fn unsupported(&mut self, node: &Node<'d, 'd>) {
        let construct = match node.parent() {
            Some(parent) => format!("{} in {}", display(node), display(&parent)),
            None => display(node),
        };
        self.report(node, ProblemKind::Unsupported(construct));
        let mut skipped = Tally::default();
        let file = self.file.clone();
        self.sources
            .tally(&file, node, &self.abstracts, &mut skipped);
        self.skipped.patterns += skipped.patterns;
        self.skipped.rules.extend(skipped.rules);
        self.skipped.checks += skipped.checks;
    }

    /// The children with includes followed. A file that includes itself is a
    /// problem.
    fn children(&mut self, node: &Node<'d, 'd>) -> Vec<(String, Node<'d, 'd>)> {
        let mut trail = vec![self.file.clone()];
        let mut cycles = Vec::new();
        let children = self
            .sources
            .children(&self.file, node, &mut trail, &mut cycles);
        for (file, position) in cycles {
            self.problems.push(Problem {
                file,
                position: Some(position),
                kind: ProblemKind::Invalid("a file includes itself".into()),
            });
        }
        children
    }

    /// Runs `compile` with `file` as the current file.
    fn within<T>(&mut self, file: &str, compile: impl FnOnce(&mut Self) -> T) -> T {
        let outer = std::mem::replace(&mut self.file, file.to_owned());
        let result = compile(self);
        self.file = outer;
        result
    }

    fn schema(&mut self, file: &str, root: &Node<'d, 'd>) {
        self.plain(root, &["queryBinding", "schemaVersion", "defaultPhase"]);
        let children = self.children(root);
        // Declarations apply to the whole file, wherever they stand.
        for (file, node) in &children {
            if schematron_name(node) == Some("ns") {
                self.within(file, |this| this.namespace(node));
            }
        }
        self.declare_globals(&children);

        let mut phases = Vec::new();
        for (file, node) in &children {
            self.within(file, |this| match schematron_name(node) {
                Some("ns" | "let") => {}
                Some("title") => {
                    this.known_attributes(node, &[]);
                    elements(node).for_each(|child| this.unsupported(&child));
                }
                Some("pattern") => this.pattern(node),
                Some("phase") => phases.push((file.clone(), *node)),
                // Declared with the global variables.
                None if xslt::is_xsl(node, "function") => {}
                _ => this.unsupported(node),
            });
        }
        for (file, node) in &phases {
            self.within(file, |this| this.phase(node));
        }
        let default = attribute(root, "defaultPhase");
        self.within(file, |this| this.default_phase(root, default, &phases));
    }

    fn namespace(&mut self, node: &Node<'d, 'd>) {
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

    /// Collects the `let`s of the schema and of its patterns, which are global
    /// in XSLT, and compiles them with all of their names in scope.
    fn declare_globals(&mut self, children: &[(String, Node<'d, 'd>)]) {
        let mut declared = Vec::new();
        for (file, node) in children {
            match schematron_name(node) {
                Some("let") => declared.push(self.within(file, |this| this.declared(node, None))),
                Some("pattern") if attribute(node, "abstract").as_deref() != Some("true") => {
                    // The `let`s of an instance come from its abstract pattern.
                    let (file, body, params) = match attribute(node, "is-a") {
                        Some(id) => match self.abstracts.get(&id).cloned() {
                            Some((base, body)) => {
                                let params = self.within(file, |this| this.params(node));
                                (base, body, Some(params))
                            }
                            None => continue,
                        },
                        None => (file.clone(), *node, None),
                    };
                    self.within(&file, |this| {
                        for (file, child) in this.children(&body) {
                            if schematron_name(&child) == Some("let") {
                                let found = this
                                    .within(&file, |this| this.declared(&child, params.as_ref()));
                                declared.push(found);
                            }
                        }
                    });
                }
                _ => {}
            }
        }
        for found in &declared {
            if self.global_names.contains(&found.name) {
                let message = format!("the variable ${} is declared twice", found.name);
                self.problems.push(Problem {
                    file: found.file.clone(),
                    position: Some(found.position),
                    kind: ProblemKind::Invalid(message),
                });
            }
            self.global_names.push(found.name.clone());
        }
        let names: Vec<String> = self.global_names.clone();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        self.declare_functions(children, &names);
        for found in declared {
            let value = self.within(&found.file, |this| {
                let Some(source) = &found.value else {
                    return Err(GapReason::Unsupported);
                };
                let compiled = Expression::compile(source, &this.scope(&names));
                this.compiled_at(found.position, "value", "let", compiled)
            });
            let references = value
                .as_ref()
                .map(|value| value.variables(names.len()))
                .unwrap_or_default();
            self.globals.push(Global {
                name: found.name,
                value,
                references,
                file: found.file,
                position: found.position,
            });
        }
    }

    /// Declares every `xsl:function`, so that any expression can call it.
    /// Their bodies see the global variables.
    fn declare_functions(&mut self, children: &[(String, Node<'d, 'd>)], globals: &[&str]) {
        self.functions = Functions::new(globals);
        for (file, node) in children {
            if !xslt::is_xsl(node, "function") {
                continue;
            }
            let written = match xslt::read(node, &self.namespaces) {
                Ok(written) => written,
                Err(kind) => {
                    self.within(file, |this| this.report(node, kind));
                    continue;
                }
            };
            let declared = self.functions.declare(
                written.namespace.as_deref(),
                &written.local,
                written.types.clone(),
                written.result,
            );
            match declared {
                Some(_) => self.written.push(Some((file.clone(), written))),
                None => {
                    let message = format!(
                        "the function {}#{} is declared twice",
                        written.qname,
                        written.params.len()
                    );
                    self.within(file, |this| {
                        this.report(node, ProblemKind::Invalid(message))
                    });
                }
            }
        }
    }

    /// Compiles the functions that a rule can reach, directly or through
    /// other functions or variables, and records the others. Afterwards each
    /// expression knows the global variables that its functions refer to, and
    /// one that reaches a function with a problem has no answer.
    fn link(&mut self) {
        let mut queue: Vec<usize> = Vec::new();
        for global in &self.globals {
            queue.extend(global.value.iter().flat_map(Expression::functions));
        }
        for rule in &self.rules {
            queue.extend(rule.selector.iter().flat_map(Selector::functions));
            queue.extend(rule.variables.iter().flat_map(|it| it.value.functions()));
            for check in &rule.checks {
                queue.extend(check_functions(check));
            }
        }
        let mut reached = BTreeSet::new();
        while let Some(index) = queue.pop() {
            if reached.insert(index) {
                self.define(index);
                queue.extend(self.functions.references(index).0);
            }
        }
        for (index, written) in self.written.iter().enumerate() {
            if let Some((_, written)) = written.as_ref().filter(|_| !reached.contains(&index)) {
                let name = format!("{}#{}", written.qname, written.params.len());
                self.unused_functions.push(name);
            }
        }

        let mut globals = std::mem::take(&mut self.globals);
        for global in &mut globals {
            let direct = global
                .value
                .iter()
                .flat_map(Expression::functions)
                .collect();
            let (failed, used) = self.reach(direct);
            global.references.extend(used);
            if failed {
                global.value = Err(GapReason::Unsupported);
            }
        }
        self.globals = globals;
        let mut rules = std::mem::take(&mut self.rules);
        for rule in &mut rules {
            let direct = rule.selector.iter().flat_map(Selector::functions).collect();
            let (failed, used) = self.reach(direct);
            rule.selector_globals.extend(used);
            if failed {
                rule.selector = None;
            }
            let mut broken = false;
            for local in &mut rule.variables {
                let (failed, used) = self.reach(local.value.functions());
                local.globals.extend(used);
                broken |= failed;
            }
            for check in &mut rule.checks {
                let (failed, used) = self.reach(check_functions(check));
                check.globals.extend(used);
                if failed || broken {
                    check.expression = Err(GapReason::Unsupported);
                }
            }
        }
        self.rules = rules;
    }

    /// Compiles the body of a function, once. A problem in it is reported,
    /// and the function is marked.
    fn define(&mut self, index: usize) {
        let Some((file, written)) = self.written.get_mut(index).and_then(Option::take) else {
            return;
        };
        self.within(&file, |this| {
            if !written.problems.is_empty() {
                for (position, kind) in written.problems {
                    this.report_at(position, kind);
                }
                this.failed.insert(index);
                return;
            }
            let params: Vec<&str> = written.params.iter().map(String::as_str).collect();
            let defined = this
                .functions
                .define(index, &params, &written.body, &this.namespaces);
            if let Err((tag, error)) = defined {
                let place = written.places.get(tag).copied();
                let (position, element, name) =
                    place.unwrap_or((written.position, "xsl:function", "body"));
                // Reported there.
                let _ = this.compiled_at::<()>(position, name, element, Err(error));
                this.failed.insert(index);
            }
        });
    }

    /// Whether any function reached from these has a problem, and the global
    /// variables that they refer to.
    fn reach(&self, direct: BTreeSet<usize>) -> (bool, BTreeSet<usize>) {
        let mut seen = BTreeSet::new();
        let mut globals = BTreeSet::new();
        let mut queue: Vec<usize> = direct.into_iter().collect();
        while let Some(index) = queue.pop() {
            if seen.insert(index) {
                let (calls, used) = self.functions.references(index);
                globals.extend(used);
                queue.extend(calls);
            }
        }
        (seen.iter().any(|it| self.failed.contains(it)), globals)
    }

    /// A `let` with its value as written, after the parameters of an abstract
    /// pattern. Without a usable value, the variable has no value.
    fn declared(&mut self, node: &Node<'d, 'd>, params: Option<&Params>) -> Declared {
        let usable = self.plain(node, &["name", "value"]);
        let children = elements(node).count() > 0;
        elements(node).for_each(|child| self.unsupported(&child));
        let name = attribute(node, "name").unwrap_or_default();
        if name.is_empty() {
            self.report(node, ProblemKind::Invalid("let without name".into()));
        }
        let value = attribute(node, "value").map(|value| substitute(&value, params));
        if value.is_none() && !children {
            self.report(node, ProblemKind::Invalid("let without value".into()));
        }
        Declared {
            name,
            value: value.filter(|_| usable && !children),
            file: self.file.clone(),
            position: node.position(),
        }
    }

    /// The order in which the global variables are evaluated, each after those
    /// it refers to. Variables in a cycle are a problem, and have no value;
    /// those that refer to them have none either when the rules run.
    fn order(&mut self) -> Vec<usize> {
        let references: Vec<BTreeSet<usize>> = self
            .globals
            .iter()
            .map(|it| it.references.clone())
            .collect();
        let mut order = Vec::new();
        let mut done = vec![false; references.len()];
        let mut path = Vec::new();
        let mut cyclic = BTreeSet::new();
        for start in 0..references.len() {
            visit(
                start,
                &references,
                &mut done,
                &mut path,
                &mut cyclic,
                &mut order,
            );
        }
        for index in cyclic {
            if let Some(global) = self.globals.get_mut(index) {
                let message = format!("the variable ${} depends on itself", global.name);
                global.value = Err(GapReason::Unsupported);
                self.problems.push(Problem {
                    file: global.file.clone(),
                    position: Some(global.position),
                    kind: ProblemKind::Invalid(message),
                });
            }
        }
        order
    }

    fn pattern(&mut self, node: &Node<'d, 'd>) {
        let usable = self.plain(node, &["id", "abstract", "is-a"]);
        match attribute(node, "abstract").as_deref() {
            // Compiled for each pattern that uses it.
            Some("true") => {
                if attribute(node, "id").is_none() {
                    let message = "an abstract pattern without id";
                    self.report(node, ProblemKind::Invalid(message.into()));
                }
                if attribute(node, "is-a").is_some() {
                    let message = "an abstract pattern with is-a";
                    self.report(node, ProblemKind::Invalid(message.into()));
                }
                return;
            }
            None | Some("false") => {}
            Some(other) => {
                let message = format!("abstract={other:?}");
                self.report(node, ProblemKind::Invalid(message));
            }
        }
        let number = self.patterns;
        self.patterns += 1;
        if let Some(id) = attribute(node, "id")
            && self
                .pattern_ids
                .insert(id.clone(), node.position())
                .is_some()
        {
            let message = format!("the pattern id {id} is used twice");
            self.report(node, ProblemKind::Invalid(message));
        }
        let first = self.rules.len();
        let mut usable = usable;
        match attribute(node, "is-a") {
            Some(id) => {
                let params = self.params(node);
                for (_, child) in self.children(node) {
                    if schematron_name(&child) != Some("param") {
                        self.unsupported(&child);
                        usable = false;
                    }
                }
                match self.abstracts.get(&id).cloned() {
                    Some((file, body)) => {
                        usable &=
                            self.within(&file, |this| this.body(&body, number, Some(&params)));
                    }
                    None => {
                        let message = format!("the abstract pattern {id} is not there");
                        self.report(node, ProblemKind::Invalid(message));
                    }
                }
            }
            None => usable &= self.body(node, number, None),
        }
        let id = attribute(node, "id");
        for rule in self.rules.iter_mut().skip(first) {
            rule.pattern_id.clone_from(&id);
            // It could concern any rule of the pattern.
            if !usable {
                rule.selector = None;
            }
        }
    }

    /// The rules of a pattern, or of an abstract pattern for one instance.
    fn body(&mut self, node: &Node<'d, 'd>, pattern: usize, params: Option<&Params>) -> bool {
        let mut usable = true;
        for (file, child) in self.children(node) {
            self.within(&file, |this| match schematron_name(&child) {
                Some("rule") => this.rule(&child, pattern, params),
                // Global, and compiled before.
                Some("let") => {}
                _ => {
                    this.unsupported(&child);
                    usable = false;
                }
            });
        }
        usable
    }

    /// The parameters of an instance. A duplicated name is a problem, except
    /// the one known case, where the first declaration counts.
    fn params(&mut self, node: &Node<'d, 'd>) -> Params {
        let key = (self.file.clone(), node.span().start);
        if let Some(known) = self.params.get(&key) {
            return known.clone();
        }
        let params = self.read_params(node);
        self.params.insert(key, params.clone());
        params
    }

    fn read_params(&mut self, node: &Node<'d, 'd>) -> Params {
        let mut params = Params::new();
        let pattern = attribute(node, "id").unwrap_or_default();
        let base = attribute(node, "is-a").unwrap_or_default();
        for child in elements(node).filter(|it| schematron_name(it) == Some("param")) {
            self.plain(&child, &["name", "value"]);
            let (Some(name), Some(value)) = (attribute(&child, "name"), attribute(&child, "value"))
            else {
                let message = "param without name or value";
                self.report(&child, ProblemKind::Invalid(message.into()));
                continue;
            };
            // The name is a token: white space around it is no part of it, as
            // in `name="Seller "`.
            let name = name.trim_matches(is_space).to_owned();
            if name.is_empty() || name.contains(is_space) {
                let message = format!("the parameter name {name:?} is not a name");
                self.report(&child, ProblemKind::Invalid(message));
                continue;
            }
            if let std::collections::btree_map::Entry::Vacant(entry) = params.entry(name.clone()) {
                entry.insert(value);
                continue;
            }
            if (pattern.as_str(), base.as_str(), name.as_str()) == KNOWN_DUPLICATE {
                self.deviations.push(Deviation {
                    file: self.file.clone(),
                    position: child.position(),
                    message: format!(
                        "the parameter {name} is declared twice; the first declaration is used, as by the KoSIT validator"
                    ),
                });
            } else {
                let message = format!("the parameter {name} is declared twice");
                self.report(&child, ProblemKind::Invalid(message));
            }
        }
        params
    }

    fn phase(&mut self, node: &Node<'d, 'd>) {
        self.plain(node, &["id"]);
        if attribute(node, "id").is_none() {
            self.report(node, ProblemKind::Invalid("phase without id".into()));
        }
        for child in elements(node) {
            if schematron_name(&child) != Some("active") {
                self.unsupported(&child);
                continue;
            }
            self.plain(&child, &["pattern"]);
            elements(&child).for_each(|inner| self.unsupported(&inner));
            let pattern = attribute(&child, "pattern").unwrap_or_default();
            if !self.pattern_ids.contains_key(&pattern) {
                let message = format!("the phase names a pattern {pattern:?} that is not there");
                self.report(&child, ProblemKind::Invalid(message));
            }
        }
    }

    /// Without a default phase, or with `#ALL`, all patterns are active. Only a
    /// default phase that makes all of them active is supported.
    fn default_phase(
        &mut self,
        root: &Node<'d, 'd>,
        default: Option<String>,
        phases: &[(String, Node<'d, 'd>)],
    ) {
        let Some(default) = default.filter(|name| name != "#ALL") else {
            return;
        };
        let phase = phases
            .iter()
            .find(|(_, node)| attribute(node, "id").as_deref() == Some(default.as_str()));
        let Some((_, phase)) = phase else {
            let message = format!("the default phase {default} is not there");
            self.report(root, ProblemKind::Invalid(message));
            return;
        };
        let active: BTreeSet<String> = elements(phase)
            .filter_map(|child| attribute(&child, "pattern"))
            .collect();
        let all = self.pattern_ids.len() == self.patterns
            && self.pattern_ids.keys().all(|id| active.contains(id));
        if !all {
            let construct = "a default phase that leaves patterns out";
            self.report(root, ProblemKind::Unsupported(construct.into()));
        }
    }

    fn rule(&mut self, node: &Node<'d, 'd>, pattern: usize, params: Option<&Params>) {
        let mut usable = self.plain(node, &["context", "flag"]);
        // The flag of a rule says nothing about the level of a failure.
        if let Some(flag) = attribute(node, "flag") {
            self.severity(node, Some(&flag));
        }
        let context = substitute(&attribute(node, "context").unwrap_or_default(), params);
        let (selector, selector_globals) = match self.selector(node, &context) {
            Some(selector) => {
                let globals = selector.variables(self.global_names.len());
                (Some(selector), globals)
            }
            None => (None, BTreeSet::new()),
        };

        let mut names: Vec<String> = self.global_names.clone();
        let mut variables = Vec::new();
        // Set once a variable has a problem. Later tests could use it.
        let mut broken = false;
        let mut checks = Vec::new();
        for (file, child) in self.children(node) {
            self.within(&file, |this| match schematron_name(&child) {
                Some("let") => match this.variable(&child, &names, params) {
                    Some((name, value)) if !broken => {
                        let globals = value.variables(this.global_names.len());
                        names.push(name);
                        variables.push(Local { value, globals });
                    }
                    Some(_) => {}
                    None => broken = true,
                },
                Some(kind @ ("assert" | "report")) => {
                    let report = kind == "report";
                    checks.push(this.check(&child, &context, &names, broken, report, params));
                }
                _ => {
                    this.unsupported(&child);
                    usable = false;
                }
            });
        }
        self.rules.push(Rule {
            pattern,
            pattern_id: None,
            context,
            file: self.file.clone(),
            position: node.position(),
            selector: selector.filter(|_| usable),
            selector_globals,
            variables,
            checks,
        });
    }

    fn selector(&mut self, node: &Node<'_, '_>, context: &str) -> Option<Selector> {
        let names = self.global_names.clone();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let compiled = Selector::compile(context, &self.scope(&names));
        let selector = self.compiled(node, "context", compiled).ok()?;
        let lists = selector
            .documents()
            .into_iter()
            .map(str::to_owned)
            .collect();
        self.require(node, lists).ok()?;
        Some(selector)
    }

    fn variable(
        &mut self,
        node: &Node<'d, 'd>,
        names: &[String],
        params: Option<&Params>,
    ) -> Option<(String, Expression)> {
        let usable = self.plain(node, &["name", "value"]);
        let children = elements(node).count() > 0;
        elements(node).for_each(|child| self.unsupported(&child));
        let Some(name) = attribute(node, "name") else {
            self.report(node, ProblemKind::Invalid("let without name".into()));
            return None;
        };
        let value = self.expression(node, "value", names, false, params).ok()?;
        (usable && !children).then_some((name, value))
    }

    /// The level of a failure. `None`, with a problem, for a flag that is not
    /// known.
    fn severity(&mut self, node: &Node<'_, '_>, flag: Option<&str>) -> Option<Severity> {
        match flag {
            None | Some("fatal") => Some(Severity::Error),
            Some("warning") => Some(Severity::Warning),
            Some("information") => Some(Severity::Information),
            Some(other) => {
                let construct = format!("flag={other:?}");
                self.report(node, ProblemKind::Unsupported(construct));
                None
            }
        }
    }

    fn check(
        &mut self,
        node: &Node<'d, 'd>,
        context: &str,
        names: &[String],
        broken: bool,
        fails_if: bool,
        params: Option<&Params>,
    ) -> Check {
        let mut usable = self.known_attributes(node, &["id", "test", "flag"]);
        let flag = attribute(node, "flag");
        // A flag that is not known is a problem; the check counts as an error.
        let severity = self.severity(node, flag.as_deref());
        let (parts, parts_usable) = self.message(node, names, broken, params);
        usable &= parts_usable;
        let expression = self.expression(node, "test", names, broken, params);
        let test = substitute(&attribute(node, "test").unwrap_or_default(), params);
        let id = attribute(node, "id");
        let mut globals = BTreeSet::new();
        for found in expression.iter() {
            globals.extend(found.variables(self.global_names.len()));
        }
        for part in &parts {
            if let Part::Value(found) = part {
                globals.extend(found.variables(self.global_names.len()));
            }
        }
        Check {
            id_is_generated: id.is_none(),
            id: id.unwrap_or_else(|| generated_id(context, &test)),
            severity: severity.unwrap_or(Severity::Error),
            message: collapse(&static_text(&parts)),
            parts,
            test,
            position: node.position(),
            fails_if,
            globals,
            expression: if usable {
                expression
            } else {
                expression.and(Err(GapReason::Unsupported))
            },
        }
    }

    /// The text of a check, with `value-of` and `name` compiled. Returns
    /// whether all of it can be used.
    fn message(
        &mut self,
        node: &Node<'d, 'd>,
        names: &[String],
        broken: bool,
        params: Option<&Params>,
    ) -> (Vec<Part>, bool) {
        let mut parts = Vec::new();
        let mut usable = true;
        for child in node.children() {
            match child.kind() {
                NodeKind::Text => parts.push(Part::Text(child.string_value().into_owned())),
                NodeKind::Element => match schematron_name(&child) {
                    Some("value-of") => {
                        usable &= self.plain(&child, &["select"]);
                        for inner in elements(&child) {
                            self.unsupported(&inner);
                            usable = false;
                        }
                        match self.expression(&child, "select", names, broken, params) {
                            Ok(select) => parts.push(Part::Value(select)),
                            Err(_) => usable = false,
                        }
                    }
                    Some("name") => {
                        usable &= self.plain(&child, &["path"]);
                        for inner in elements(&child) {
                            self.unsupported(&inner);
                            usable = false;
                        }
                        if attribute(&child, "path").is_some() {
                            match self.expression(&child, "path", names, broken, params) {
                                Ok(path) => parts.push(Part::NameOf(path)),
                                Err(_) => usable = false,
                            }
                        } else {
                            parts.push(Part::Name);
                        }
                    }
                    _ => {
                        let construct = match child.parent() {
                            Some(parent) => format!("{} in {}", display(&child), display(&parent)),
                            None => display(&child),
                        };
                        self.report(&child, ProblemKind::Unsupported(construct));
                        usable = false;
                    }
                },
                NodeKind::Attribute | NodeKind::Document => {}
            }
        }
        (parts, usable)
    }

    /// Compiles the expression in an attribute. Without a problem of its own,
    /// it can still be unusable because of an earlier variable.
    fn expression(
        &mut self,
        node: &Node<'_, '_>,
        name: &str,
        names: &[String],
        broken: bool,
        params: Option<&Params>,
    ) -> Result<Expression, GapReason> {
        if broken {
            return Err(GapReason::Unsupported);
        }
        let Some(source) = attribute(node, name) else {
            let message = format!("{} without {name}", display(node));
            self.report(node, ProblemKind::Invalid(message));
            return Err(GapReason::Unsupported);
        };
        let source = substitute(&source, params);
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
            functions: Some(&self.functions),
        }
    }

    fn compiled<T>(
        &mut self,
        node: &Node<'_, '_>,
        name: &str,
        result: Result<T, CompileError>,
    ) -> Result<T, GapReason> {
        let element = display(node);
        self.compiled_at(node.position(), name, &element, result)
    }

    fn compiled_at<T>(
        &mut self,
        position: Position,
        name: &str,
        element: &str,
        result: Result<T, CompileError>,
    ) -> Result<T, GapReason> {
        result.map_err(|error| {
            let place = format!("in {name} of {element} at byte {}", error.offset);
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
            self.report_at(position, kind);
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

/// Depth-first, so that each variable comes after those it refers to. Every
/// variable on a cycle is marked.
fn visit(
    index: usize,
    references: &[BTreeSet<usize>],
    done: &mut [bool],
    path: &mut Vec<usize>,
    cyclic: &mut BTreeSet<usize>,
    order: &mut Vec<usize>,
) {
    if done.get(index).copied().unwrap_or(true) {
        return;
    }
    if let Some(at) = path.iter().position(|it| *it == index) {
        cyclic.extend(path[at..].iter().copied());
        return;
    }
    path.push(index);
    for reference in references.get(index).into_iter().flatten() {
        visit(*reference, references, done, path, cyclic, order);
    }
    path.pop();
    if let Some(flag) = done.get_mut(index) {
        *flag = true;
    }
    order.push(index);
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
        functions: None,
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

/// Replaces each `$name` of a parameter by its value, as text. A name is taken
/// as long as it goes, so that `$a-b` is never read as `$a`; a name that is not
/// a parameter stays, as a variable.
fn substitute(text: &str, params: Option<&Params>) -> String {
    let Some(params) = params else {
        return text.to_owned();
    };
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('$') {
        result.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let length = after
            .char_indices()
            .find(|(_, c)| !(c.is_alphanumeric() || matches!(c, '-' | '_' | '.')))
            .map_or(after.len(), |(index, _)| index);
        let name = &after[..length];
        match params.get(name) {
            Some(value) => result.push_str(value),
            None => {
                result.push('$');
                result.push_str(name);
            }
        }
        rest = &after[length..];
    }
    result.push_str(rest);
    result
}

/// The text of a message without its computed parts.
fn static_text(parts: &[Part]) -> String {
    let texts = parts.iter().filter_map(|part| match part {
        Part::Text(text) => Some(text.as_str()),
        _ => None,
    });
    texts.collect()
}

/// The functions that the test and the text of a check call.
fn check_functions(check: &Check) -> BTreeSet<usize> {
    let mut functions: BTreeSet<usize> = check
        .expression
        .iter()
        .flat_map(Expression::functions)
        .collect();
    for part in &check.parts {
        if let Part::Value(found) | Part::NameOf(found) = part {
            functions.extend(found.functions());
        }
    }
    functions
}

fn names_of(names: &[String]) -> Vec<&str> {
    names.iter().map(String::as_str).collect()
}

/// The local name of an element of Schematron.
fn schematron_name<'a>(node: &Node<'a, '_>) -> Option<&'a str> {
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

pub(super) fn collapse(text: &str) -> String {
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
