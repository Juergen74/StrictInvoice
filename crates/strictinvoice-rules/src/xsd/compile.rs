use std::collections::{BTreeMap, BTreeSet};

use strictinvoice_xml::{Document, Limits, Node, NodeKind};

use super::model::{Attribute, ComplexType, Component, Content, ExpandedName, Particle, TypeRef};
use super::simple::{Builtin, Decision};
use super::{Schema, SimpleType};
use crate::tree::{self, MAX_FILE_BYTES, elements, has_text, is_space};
use crate::{Problem, ProblemKind};

const XML_SCHEMA: &str = "http://www.w3.org/2001/XMLSchema";
/// Simple types that rename each other. The official schemas use one step.
const MAX_RENAMES: usize = 64;

pub(super) fn compile(files: &BTreeMap<String, Vec<u8>>) -> Result<Schema, Vec<Problem>> {
    let mut problems = Vec::new();
    let limits = Limits {
        max_bytes: MAX_FILE_BYTES,
        ..Limits::default()
    };
    let mut documents = BTreeMap::new();
    for (name, bytes) in files {
        match Document::parse(bytes, &limits) {
            Ok(document) => {
                documents.insert(name.as_str(), document);
            }
            Err(error) => problems.push(Problem {
                file: name.clone(),
                position: Some(error.position()),
                kind: ProblemKind::Unreadable(error.to_string()),
            }),
        }
    }

    let mut sources = BTreeMap::new();
    for (name, document) in &documents {
        if let Some(source) = Source::read(name, document, files, &mut problems) {
            sources.insert(*name, source);
        }
    }
    let imported: BTreeSet<&str> = sources.values().flat_map(Source::imported_files).collect();
    let mut main = sources.keys().filter(|name| !imported.contains(*name));
    if main.next().is_none() || main.next().is_some() {
        problems.push(Problem {
            file: String::new(),
            position: None,
            kind: ProblemKind::Invalid("there is not exactly one main schema file".into()),
        });
        return Err(problems);
    }
    for source in sources.values() {
        for import in &source.imports {
            let target = sources.get(import.file.as_str());
            if target.is_some_and(|target| target.namespace != import.namespace) {
                let message = format!("{} has another target namespace", import.file);
                problems.push(source.problem(&import.node, ProblemKind::Invalid(message)));
            }
        }
    }

    let compiler = Compiler {
        namespaces: sources.values().map(|it| it.namespace.clone()).collect(),
        definitions: BTreeMap::new(),
        simple: BTreeMap::new(),
        renames: 0,
        types: Vec::new(),
        problems,
    };
    compiler.compile(&sources.into_values().collect::<Vec<_>>())
}

/// One schema file.
struct Source<'a> {
    file: &'a str,
    root: Node<'a, 'a>,
    namespace: String,
    imports: Vec<Import<'a>>,
    /// False if the root element has a problem. It could change the meaning of
    /// everything in the file, so all definitions are undecided.
    usable: bool,
}

struct Import<'a> {
    node: Node<'a, 'a>,
    namespace: String,
    file: String,
}

impl<'a> Source<'a> {
    /// Reads the attributes of the root element and the imports.
    fn read(
        file: &'a str,
        document: &'a Document<'a>,
        files: &BTreeMap<String, Vec<u8>>,
        problems: &mut Vec<Problem>,
    ) -> Option<Self> {
        let root: Node<'a, 'a> = document.root_element();
        let mut source = Self {
            file,
            root,
            namespace: String::new(),
            imports: Vec::new(),
            usable: true,
        };
        let mut usable = true;
        let mut report = |node: &Node<'_, '_>, kind| problems.push(source.problem(node, kind));
        if schema_name(&root) != Some("schema") {
            let message = "the root element is not xs:schema";
            report(&root, ProblemKind::Invalid(message.into()));
            return None;
        }
        // The version of the schema document is information only.
        let known = ["targetNamespace", "elementFormDefault", "version"];
        for problem in unknown_attributes(&root, &known) {
            report(&root, problem);
            usable = false;
        }
        // Without it, local elements would be in no namespace.
        if attribute(&root, "elementFormDefault").as_deref() != Some("qualified") {
            let construct = "elementFormDefault other than qualified";
            report(&root, ProblemKind::Unsupported(construct.into()));
            usable = false;
        }
        let Some(namespace) = attribute(&root, "targetNamespace") else {
            let construct = "schema without a target namespace";
            report(&root, ProblemKind::Unsupported(construct.into()));
            return None;
        };

        let mut imports = Vec::new();
        for node in root.children() {
            if schema_name(&node) != Some("import") {
                continue;
            }
            for problem in unknown_attributes(&node, &["namespace", "schemaLocation"]) {
                report(&node, problem);
            }
            let namespace = attribute(&node, "namespace");
            let (Some(namespace), Some(file)) = (namespace, attribute(&node, "schemaLocation"))
            else {
                let construct = "import without namespace or schemaLocation";
                report(&node, ProblemKind::Unsupported(construct.into()));
                continue;
            };
            if file.contains(['/', '\\', ':', '%']) {
                let construct = format!("schemaLocation {file:?}, which is not a file name,");
                report(&node, ProblemKind::Unsupported(construct));
            } else if !files.contains_key(&file) {
                report(&node, ProblemKind::MissingFile(file.clone()));
            }
            imports.push(Import {
                node,
                namespace,
                file,
            });
        }
        source.namespace = namespace;
        source.imports = imports;
        source.usable = usable;
        Some(source)
    }

    fn imported_files(&self) -> impl Iterator<Item = &str> {
        self.imports.iter().map(|import| import.file.as_str())
    }

    fn component(&self, node: &Node<'_, '_>) -> Component {
        let kind = node.name().map_or("", |name| name.local);
        let name = match attribute(node, "name") {
            Some(name) => format!("{kind} {name}"),
            None => kind.into(),
        };
        Component {
            file: self.file.into(),
            position: node.position(),
            name,
        }
    }

    fn problem(&self, node: &Node<'_, '_>, kind: ProblemKind) -> Problem {
        Problem {
            file: self.file.into(),
            position: Some(node.position()),
            kind,
        }
    }
}

struct Compiler<'s, 'a> {
    /// The target namespaces of the files that could be read.
    namespaces: BTreeSet<String>,
    /// The named types of all files. Complex types have a place already.
    definitions: BTreeMap<ExpandedName, Definition<'s, 'a>>,
    /// Simple types that are resolved. `None` while that is in progress, or if
    /// they have a problem.
    simple: BTreeMap<ExpandedName, Option<SimpleType>>,
    /// How many simple types are being resolved, each for the one before.
    renames: usize,
    types: Vec<ComplexType>,
    problems: Vec<Problem>,
}

#[derive(Clone, Copy)]
enum Definition<'s, 'a> {
    Simple(&'s Source<'a>, Node<'a, 'a>),
    Complex(usize),
}

/// The definition has a problem that is reported already.
struct Reported;

type Checked<T> = Result<T, Reported>;

impl<'s, 'a> Compiler<'s, 'a> {
    fn compile(mut self, sources: &'s [Source<'a>]) -> Result<Schema, Vec<Problem>> {
        let mut complex = Vec::new();
        let mut global = Vec::new();
        for source in sources {
            self.no_text(source, &source.root);
            for node in elements(&source.root) {
                match schema_name(&node) {
                    Some("import") => self.no_children(source, &node),
                    Some("element") => global.push((source, node)),
                    Some(kind @ ("simpleType" | "complexType")) => {
                        let Ok(name) = self.name(source, &node) else {
                            continue;
                        };
                        let definition = if kind == "simpleType" {
                            if !source.usable {
                                self.simple.insert(name.clone(), None);
                            }
                            Definition::Simple(source, node)
                        } else {
                            let place = self.reserve(source, &node);
                            if source.usable {
                                complex.push((source, node, place));
                            }
                            Definition::Complex(place)
                        };
                        if self.definitions.insert(name, definition).is_some() {
                            self.invalid(source, &node, "the type is defined twice");
                        }
                    }
                    _ => {
                        self.unsupported_element(source, &node);
                    }
                }
            }
        }
        // All of them, so that problems in unused types are reported as well.
        let names: Vec<_> = self.definitions.keys().cloned().collect();
        for name in names {
            if let Some(Definition::Simple(..)) = self.definitions.get(&name) {
                self.simple_type(&name);
            }
        }
        for (source, node, place) in complex {
            self.complex_type(source, &node, &["name"], place);
        }
        let mut elements = BTreeMap::new();
        for (source, node) in global {
            let (Ok(name), content) = (
                self.name(source, &node),
                self.element_type(source, &node, &["name", "type"]),
            ) else {
                continue;
            };
            let content = content.unwrap_or(TypeRef::Undecided);
            let content = if source.usable {
                content
            } else {
                TypeRef::Undecided
            };
            if elements
                .insert(name, (source.component(&node), content))
                .is_some()
            {
                self.invalid(source, &node, "the element is declared twice");
            }
        }
        Ok(Schema {
            elements,
            types: self.types,
            problems: self.problems,
        })
    }

    fn reserve(&mut self, source: &Source<'_>, node: &Node<'_, '_>) -> usize {
        self.types.push(ComplexType {
            component: source.component(node),
            content: Content::Undecided,
        });
        self.types.len() - 1
    }

    fn report(&mut self, source: &Source<'_>, node: &Node<'_, '_>, kind: ProblemKind) -> Reported {
        self.problems.push(source.problem(node, kind));
        Reported
    }

    fn unsupported(
        &mut self,
        source: &Source<'_>,
        node: &Node<'_, '_>,
        construct: impl Into<String>,
    ) -> Reported {
        self.report(source, node, ProblemKind::Unsupported(construct.into()))
    }

    fn invalid(
        &mut self,
        source: &Source<'_>,
        node: &Node<'_, '_>,
        message: impl Into<String>,
    ) -> Reported {
        self.report(source, node, ProblemKind::Invalid(message.into()))
    }

    /// An element that this crate does not know at its place.
    fn unsupported_element(&mut self, source: &Source<'_>, node: &Node<'_, '_>) -> Reported {
        let construct = match node.parent() {
            Some(parent) => format!("{} in {}", display(node), display(&parent)),
            None => display(node),
        };
        self.unsupported(source, node, construct)
    }

    fn known_attributes(
        &mut self,
        source: &Source<'_>,
        node: &Node<'_, '_>,
        known: &[&str],
    ) -> Checked<()> {
        let mut result = Ok(());
        for problem in unknown_attributes(node, known) {
            result = Err(self.report(source, node, problem));
        }
        result
    }

    fn no_text(&mut self, source: &Source<'_>, node: &Node<'_, '_>) {
        if has_text(node) {
            self.invalid(source, node, format!("{} contains text", display(node)));
        }
    }

    fn no_children(&mut self, source: &Source<'_>, node: &Node<'_, '_>) {
        self.no_text(source, node);
        for child in elements(node) {
            self.unsupported_element(source, &child);
        }
    }

    /// The only child, which must have one of the names.
    fn only_child(
        &mut self,
        source: &Source<'_>,
        node: &Node<'a, 'a>,
        names: &[&str],
    ) -> Checked<Node<'a, 'a>> {
        self.no_text(source, node);
        let mut children = elements(node);
        let Some(child) = children.next() else {
            let construct = format!("{} without content", display(node));
            return Err(self.unsupported(source, node, construct));
        };
        let others = std::iter::once(child).filter(|child| {
            let name = schema_name(child);
            !name.is_some_and(|name| names.contains(&name))
        });
        match others.chain(children).next() {
            Some(other) => Err(self.unsupported_element(source, &other)),
            None => Ok(child),
        }
    }

    fn required(
        &mut self,
        source: &Source<'_>,
        node: &Node<'_, '_>,
        name: &str,
    ) -> Checked<String> {
        attribute(node, name).ok_or_else(|| {
            let construct = format!("{} without {name}", display(node));
            self.unsupported(source, node, construct)
        })
    }

    /// The expanded name that a definition or an element declaration gets.
    fn name(&mut self, source: &Source<'_>, node: &Node<'_, '_>) -> Checked<ExpandedName> {
        let local = self.required(source, node, "name")?;
        Ok(ExpandedName {
            namespace: source.namespace.clone(),
            local,
        })
    }

    /// Resolves the name of a type in an attribute.
    fn type_reference(
        &mut self,
        source: &Source<'_>,
        node: &Node<'_, '_>,
        name: &str,
    ) -> Checked<TypeRef> {
        let value = self.required(source, node, name)?;
        let reference = value.trim_matches(is_space);
        let (prefix, local) = reference.split_once(':').unwrap_or(("", reference));
        let Some(namespace) = node.resolve_prefix(prefix) else {
            let message = format!("the prefix of {reference:?} is not declared");
            return Err(self.invalid(source, node, message));
        };
        if namespace == XML_SCHEMA {
            return match Builtin::from_name(local) {
                Some(builtin) => Ok(TypeRef::Simple(SimpleType::builtin(builtin))),
                None => Err(self.unsupported(source, node, format!("type {reference}"))),
            };
        }
        let mut imports = source.imports.iter();
        if namespace != source.namespace && !imports.any(|import| import.namespace == namespace) {
            let message = format!("the namespace of {reference} is not imported");
            return Err(self.invalid(source, node, message));
        }
        if !self.namespaces.contains(namespace) {
            // The problem of the file is reported already.
            return Err(Reported);
        }
        let name = ExpandedName {
            namespace: namespace.into(),
            local: local.into(),
        };
        match self.definitions.get(&name) {
            Some(Definition::Complex(place)) => Ok(TypeRef::Complex(*place)),
            Some(Definition::Simple(..)) => match self.simple_type(&name) {
                Some(simple) => Ok(TypeRef::Simple(simple)),
                None => Err(Reported),
            },
            None => {
                let message = format!("the type {reference} is not defined");
                Err(self.invalid(source, node, message))
            }
        }
    }

    fn simple_reference(
        &mut self,
        source: &Source<'_>,
        node: &Node<'_, '_>,
        name: &str,
    ) -> Checked<SimpleType> {
        match self.type_reference(source, node, name)? {
            TypeRef::Simple(simple) => Ok(simple),
            _ => {
                let construct = format!("complex type as {name} of {}", display(node));
                Err(self.unsupported(source, node, construct))
            }
        }
    }

    /// Follows the restrictions of a named type to a built-in type.
    fn simple_type(&mut self, name: &ExpandedName) -> Option<SimpleType> {
        if let Some(known) = self.simple.get(name) {
            return *known;
        }
        let Some(Definition::Simple(source, node)) = self.definitions.get(name).copied() else {
            return None;
        };
        self.simple.insert(name.clone(), None);
        self.renames += 1;
        let resolved = if self.renames > MAX_RENAMES {
            let construct = format!("chain of more than {MAX_RENAMES} simple types");
            self.unsupported(source, &node, construct);
            None
        } else {
            self.restriction(source, &node).ok()
        };
        self.renames -= 1;
        self.simple.insert(name.clone(), resolved);
        resolved
    }

    fn restriction(&mut self, source: &Source<'_>, node: &Node<'a, 'a>) -> Checked<SimpleType> {
        self.known_attributes(source, node, &["name"])?;
        let restriction = self.only_child(source, node, &["restriction"])?;
        self.known_attributes(source, &restriction, &["base"])?;
        let before = self.problems.len();
        let base = self.simple_reference(source, &restriction, "base");
        if base.is_err() && self.problems.len() == before {
            // The base has its own problem, or is this type again.
            let message = "the base of the type cannot be resolved";
            return Err(self.invalid(source, &restriction, message));
        }
        self.no_text(source, &restriction);
        let mut result = base;
        let (mut min, mut max) = (None, None);
        for facet in elements(&restriction) {
            let slot = match schema_name(&facet) {
                Some("minLength") => &mut min,
                Some("maxLength") => &mut max,
                _ => {
                    let construct = format!("facet {}", display(&facet));
                    result = Err(self.unsupported(source, &facet, construct));
                    continue;
                }
            };
            match self.length(source, &facet) {
                Ok(_) if slot.is_some() => {
                    let message = format!("{} occurs twice", display(&facet));
                    result = Err(self.invalid(source, &facet, message));
                }
                Ok(value) => *slot = Some(value),
                Err(reported) => result = Err(reported),
            }
        }
        let base = result?;
        if min.is_none() && max.is_none() {
            return Ok(base);
        }
        if !base.has_length() {
            let construct = format!("minLength or maxLength on {base}");
            return Err(self.unsupported(source, &restriction, construct));
        }
        base.with_length(min, max).ok_or_else(|| {
            let message = "the length bounds are not within those of the base type";
            self.invalid(source, &restriction, message)
        })
    }

    /// The value of a `minLength` or `maxLength` facet: an
    /// `xs:nonNegativeInteger`, with white space around it, an optional sign
    /// and leading zeros. `-0` is zero. A value beyond `usize::MAX` is valid
    /// XSD but not supported here.
    fn length(&mut self, source: &Source<'_>, facet: &Node<'_, '_>) -> Checked<usize> {
        self.known_attributes(source, facet, &["value"])?;
        self.no_children(source, facet);
        let value = self.required(source, facet, "value")?;
        let text = value.trim_matches(is_space);
        let (negative, digits) = match text.as_bytes().first() {
            Some(b'+') => (false, &text[1..]),
            Some(b'-') => (true, &text[1..]),
            _ => (false, text),
        };
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            let message = format!("value={value:?} is not a non-negative integer");
            return Err(self.invalid(source, facet, message));
        }
        let significant = digits.trim_start_matches('0');
        if negative && !significant.is_empty() {
            let message = format!("value={value:?} is negative");
            return Err(self.invalid(source, facet, message));
        }
        if significant.is_empty() {
            return Ok(0);
        }
        match significant.parse() {
            Ok(number) => Ok(number),
            Err(_) => {
                let construct = format!("{} value={value:?} beyond {}", display(facet), usize::MAX);
                Err(self.unsupported(source, facet, construct))
            }
        }
    }

    /// Compiles a complex type into its place.
    fn complex_type(
        &mut self,
        source: &Source<'_>,
        node: &Node<'a, 'a>,
        attributes: &[&str],
        place: usize,
    ) {
        let compiled = self.complex_content(source, node, attributes);
        if let (Ok(compiled), Some(reserved)) = (compiled, self.types.get_mut(place)) {
            reserved.content = compiled;
        }
    }

    fn complex_content(
        &mut self,
        source: &Source<'_>,
        node: &Node<'a, 'a>,
        attributes: &[&str],
    ) -> Checked<Content> {
        self.known_attributes(source, node, attributes)?;
        if elements(node).next().is_none() {
            self.no_text(source, node);
            return Ok(Content::Empty);
        }
        let content = self.only_child(source, node, &["sequence", "choice", "simpleContent"])?;
        self.known_attributes(source, &content, &[])?;
        match schema_name(&content) {
            Some("simpleContent") => self.extension(source, &content),
            Some("choice") => {
                let particles = self.particles(source, &content)?;
                let mut names = BTreeSet::new();
                if !particles
                    .iter()
                    .all(|particle| names.insert(&particle.name))
                {
                    return Err(self.ambiguous(source, &content));
                }
                Ok(Content::Choice(particles))
            }
            _ => {
                let particles = self.particles(source, &content)?;
                if is_ambiguous(&particles) {
                    return Err(self.ambiguous(source, &content));
                }
                Ok(Content::Sequence(particles))
            }
        }
    }

    fn ambiguous(&mut self, source: &Source<'_>, node: &Node<'_, '_>) -> Reported {
        self.unsupported(source, node, "ambiguous content model")
    }

    fn extension(&mut self, source: &Source<'_>, node: &Node<'a, 'a>) -> Checked<Content> {
        let extension = self.only_child(source, node, &["extension"])?;
        self.known_attributes(source, &extension, &["base"])?;
        let base = self.simple_reference(source, &extension, "base");
        self.no_text(source, &extension);
        let mut attributes = Vec::new();
        let mut names = BTreeSet::new();
        let mut result = Ok(());
        for node in elements(&extension) {
            if schema_name(&node) != Some("attribute") {
                result = Err(self.unsupported_element(source, &node));
                continue;
            }
            match self.attribute(source, &node) {
                Ok(new) if !names.insert(new.name.clone()) => {
                    result = Err(self.invalid(source, &node, "the attribute is declared twice"));
                }
                Ok(new) => attributes.push(new),
                Err(reported) => result = Err(reported),
            }
        }
        result?;
        Ok(Content::Simple(base?, attributes))
    }

    fn attribute(&mut self, source: &Source<'_>, node: &Node<'_, '_>) -> Checked<Attribute> {
        self.known_attributes(source, node, &["name", "type", "use", "default", "fixed"])?;
        self.no_children(source, node);
        let name = self.required(source, node, "name")?;
        let value = self.simple_reference(source, node, "type").ok();
        let required = match attribute(node, "use").as_deref() {
            None | Some("optional") => false,
            Some("required") => true,
            Some(other) => {
                let construct = format!("use={other:?} of an attribute");
                return Err(self.unsupported(source, node, construct));
            }
        };
        let fixed = tree::attribute(node, "fixed");
        if let Some(fixed) = &fixed {
            if attribute(node, "default").is_some() {
                return Err(self.invalid(source, node, "an attribute has a default and is fixed"));
            }
            match value {
                Some(value) if !value.compares_as_text() => {
                    let construct = format!("fixed value of an attribute of type {value}");
                    return Err(self.unsupported(source, node, construct));
                }
                Some(value) if value.check(fixed) != Decision::Valid => {
                    return Err(self.invalid(
                        source,
                        node,
                        "the fixed value does not fit the type",
                    ));
                }
                _ => {}
            }
        }
        // It is only checked, and never added to the document.
        if let Some(default) = attribute(node, "default") {
            if required {
                self.invalid(source, node, "a required attribute has a default");
            }
            if value.is_some_and(|value| value.check(&default) != Decision::Valid) {
                self.invalid(source, node, "the default does not fit the type");
            }
        }
        Ok(Attribute {
            name,
            value,
            required,
            fixed,
        })
    }

    fn particles(&mut self, source: &Source<'_>, group: &Node<'a, 'a>) -> Checked<Vec<Particle>> {
        self.no_text(source, group);
        let mut particles = Vec::new();
        let mut result = Ok(());
        for node in elements(group) {
            if schema_name(&node) != Some("element") {
                result = Err(self.unsupported_element(source, &node));
                continue;
            }
            match self.particle(source, &node) {
                Ok(particle) => particles.push(particle),
                Err(reported) => result = Err(reported),
            }
        }
        if particles.is_empty() && result.is_ok() {
            let construct = format!("{} without content", display(group));
            result = Err(self.unsupported(source, group, construct));
        }
        result?;
        let mut types = BTreeMap::new();
        let mut agree = particles
            .iter()
            .map(|it| *types.entry(&it.name).or_insert(it.content) == it.content);
        if !agree.all(|agrees| agrees) {
            let message = "an element has two types in one content model";
            return Err(self.invalid(source, group, message));
        }
        Ok(particles)
    }

    fn particle(&mut self, source: &Source<'_>, node: &Node<'a, 'a>) -> Checked<Particle> {
        let known = ["name", "type", "minOccurs", "maxOccurs"];
        let name = self.name(source, node)?;
        let content = self.element_type(source, node, &known)?;
        let min = self.occurs(source, node, "minOccurs")?;
        let max = self.occurs(source, node, "maxOccurs")?;
        if max == 0 {
            return Err(self.unsupported(source, node, "maxOccurs=\"0\""));
        }
        if min > max {
            return Err(self.invalid(source, node, "minOccurs is larger than maxOccurs"));
        }
        Ok(Particle {
            component: source.component(node),
            name,
            content,
            min,
            max,
        })
    }

    fn occurs(&mut self, source: &Source<'_>, node: &Node<'_, '_>, name: &str) -> Checked<usize> {
        let Some(value) = attribute(node, name) else {
            return Ok(1);
        };
        if name == "maxOccurs" && value == "unbounded" {
            return Ok(usize::MAX);
        }
        let digits = !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit());
        match value.parse() {
            Ok(number) if digits => Ok(number),
            _ => Err(self.invalid(source, node, format!("{name}={value:?} is not a number"))),
        }
    }

    /// The type of an element, named or defined in place. A named type with a
    /// problem leaves the element undecided, but not its parent.
    fn element_type(
        &mut self,
        source: &Source<'_>,
        node: &Node<'a, 'a>,
        known: &[&str],
    ) -> Checked<TypeRef> {
        self.known_attributes(source, node, known)?;
        if attribute(node, "type").is_some() {
            self.no_children(source, node);
            let content = self.type_reference(source, node, "type");
            return Ok(content.unwrap_or(TypeRef::Undecided));
        }
        let definition = self.only_child(source, node, &["complexType"])?;
        let place = self.reserve(source, &definition);
        self.complex_type(source, &definition, &[], place);
        Ok(TypeRef::Complex(place))
    }
}

/// Whether two particles could take the same element at some place. That needs
/// two with one name, the first of which can end or go on, and nothing between
/// them that must occur. It is enough to look at the nearest pairs.
fn is_ambiguous(particles: &[Particle]) -> bool {
    let mut earlier = BTreeMap::new();
    let mut required = 0;
    for (index, particle) in particles.iter().enumerate() {
        if let Some((place, varies)) = earlier.get(&particle.name)
            && *varies
            && required <= *place
        {
            return true;
        }
        earlier.insert(&particle.name, (index, particle.min < particle.max));
        if particle.min > 0 {
            required = index;
        }
    }
    false
}

/// The local name of an element of XML Schema.
fn schema_name<'a>(node: &Node<'a, 'a>) -> Option<&'a str> {
    let name = node.name().filter(|_| node.kind() == NodeKind::Element)?;
    (name.namespace == Some(XML_SCHEMA)).then_some(name.local)
}

fn display(node: &Node<'_, '_>) -> String {
    let name = node.name();
    let prefix = if name.is_some_and(|name| name.namespace == Some(XML_SCHEMA)) {
        "xs:"
    } else {
        ""
    };
    format!("{prefix}{}", name.map_or("", |name| name.local))
}

/// The value without white space around it, which has no meaning here.
fn attribute(node: &Node<'_, '_>, local: &str) -> Option<String> {
    tree::attribute(node, local).map(|value| value.trim_matches(is_space).into())
}

fn unknown_attributes(node: &Node<'_, '_>, known: &[&str]) -> Vec<ProblemKind> {
    let names = tree::unknown_attributes(node, known).into_iter();
    names
        .map(|name| ProblemKind::Unsupported(format!("attribute {name} of {}", display(node))))
        .collect()
}
