use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use strictinvoice_package::{ResourceGroup, Role};
use strictinvoice_rules::schematron::{Check, Rule, Schematron};
use strictinvoice_rules::xsd::Schema;
use strictinvoice_rules::{Problem, ProblemKind as Kind};

use crate::{Position, ProfileProvenance};

/// `docs/ARCHITECTURE.md`, section 10.
const MAX_ASSERTIONS: usize = 20_000;
/// Characters of a line that a problem quotes.
const MAX_EXCERPT: usize = 200;

/// The guideline identifier that an invoice carries. Which ones can be used
/// depends on the loaded package: the constants are only names.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProfileId(Cow<'static, str>);

impl ProfileId {
    pub const MINIMUM: Self = Self(Cow::Borrowed("urn:factur-x.eu:1p0:minimum"));
    pub const BASIC_WL: Self = Self(Cow::Borrowed("urn:factur-x.eu:1p0:basicwl"));
    pub const BASIC: Self = Self(Cow::Borrowed(
        "urn:cen.eu:en16931:2017#compliant#urn:factur-x.eu:1p0:basic",
    ));
    pub const EN16931: Self = Self(Cow::Borrowed("urn:cen.eu:en16931:2017"));
    pub const EXTENDED: Self = Self(Cow::Borrowed(
        "urn:cen.eu:en16931:2017#conformant#urn:factur-x.eu:1p0:extended",
    ));

    /// Refuses an empty text, control characters, and white space at the start
    /// or end.
    pub fn new(identifier: impl Into<String>) -> Result<Self, InvalidProfileId> {
        let text = identifier.into();
        if text.is_empty() || text.trim() != text || text.contains(char::is_control) {
            return Err(InvalidProfileId);
        }
        Ok(Self(text.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProfileId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The text cannot be the identifier of a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidProfileId;

impl fmt::Display for InvalidProfileId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the text cannot be the identifier of a profile")
    }
}

impl std::error::Error for InvalidProfileId {}

/// A profile of the loaded package.
#[derive(Clone)]
pub struct ProfileInfo(Arc<Compiled>);

struct Compiled {
    id: ProfileId,
    aliases: Vec<ProfileId>,
    is_identified: bool,
    title: Option<String>,
    problems: Vec<ProfileProblem>,
    provenance: ProfileProvenance,
    /// The path of the Schematron file, if there is one.
    rule_file: String,
    schema: Option<Schema>,
    schematron: Option<Schematron>,
}

/// What can be expected of a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Availability {
    /// Everything in its files is supported.
    Ready,
    /// There are problems. An invoice can be found invalid, but never valid.
    Partial,
    /// The rules or the schema cannot be used at all.
    Unavailable,
}

/// Something in the files of a profile that is not supported, wrong or missing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileProblem {
    kind: ProblemKind,
    message: String,
    file: Option<String>,
    position: Option<Position>,
    excerpt: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProblemKind {
    /// Correct, but not supported by StrictInvoice.
    Unsupported,
    /// Wrong by the standard.
    Invalid,
    MissingFile,
    /// The file is not XML that can be read.
    Unreadable,
    /// A fault of StrictInvoice, found by its own checks.
    Internal,
}

impl ProfileProblem {
    pub fn kind(&self) -> ProblemKind {
        self.kind
    }

    /// Names the construct or file.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// The path from the folder that holds the schema tree. `None` for a
    /// problem of the profile as a whole.
    pub fn file(&self) -> Option<&str> {
        self.file.as_deref()
    }

    pub fn position(&self) -> Option<Position> {
        self.position
    }

    /// The start of the line at the position.
    pub fn excerpt(&self) -> Option<&str> {
        self.excerpt.as_deref()
    }
}

impl fmt::Display for ProfileProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(file) = &self.file {
            write!(f, "{file}:")?;
            if let Some(position) = self.position {
                write!(f, "{position}:")?;
            }
            f.write_str(" ")?;
        }
        f.write_str(&self.message)
    }
}

impl ProfileInfo {
    /// The first identifier that the rules of the profile accept.
    pub fn id(&self) -> &ProfileId {
        &self.0.id
    }

    /// The other identifiers that the rules accept. They find the profile too.
    pub fn aliases(&self) -> &[ProfileId] {
        &self.0.aliases
    }

    /// Whether the identifiers come from the rules. Otherwise the only one is
    /// the path of the folder or rule file.
    pub fn is_identified(&self) -> bool {
        self.0.is_identified
    }

    /// The title as written in the package.
    pub fn title(&self) -> Option<&str> {
        self.0.title.as_deref()
    }

    pub fn availability(&self) -> Availability {
        match self.engines() {
            None => Availability::Unavailable,
            Some(_) if self.problems().is_empty() => Availability::Ready,
            Some(_) => Availability::Partial,
        }
    }

    /// Empty only for a profile that is ready.
    pub fn problems(&self) -> &[ProfileProblem] {
        &self.0.problems
    }

    pub fn provenance(&self) -> &ProfileProvenance {
        &self.0.provenance
    }

    pub(crate) fn has(&self, id: &ProfileId) -> bool {
        self.id() == id || self.aliases().contains(id)
    }

    /// Both, or none.
    pub(crate) fn engines(&self) -> Option<(&Schema, &Schematron)> {
        Some((self.0.schema.as_ref()?, self.0.schematron.as_ref()?))
    }

    pub(crate) fn rule_file(&self) -> &str {
        &self.0.rule_file
    }

    /// The number is one of the rules.
    pub(crate) fn rule(&self, number: usize) -> Option<&Rule> {
        self.0.schematron.as_ref()?.rules().get(number)
    }

    pub(crate) fn check(&self, rule: usize, number: usize) -> Option<&Check> {
        self.rule(rule)?.checks.get(number)
    }

    /// Compiles the files. What goes wrong becomes a problem of this profile.
    pub(crate) fn compile(group: ResourceGroup) -> Self {
        let provenance = ProfileProvenance::new(&group);
        let mut schemas = BTreeMap::new();
        let mut others = BTreeMap::new();
        let mut rule_files = Vec::new();
        for resource in group.resources {
            if resource.role == Role::Schematron {
                rule_files.push(resource.name.clone());
            }
            let files = match resource.role {
                Role::Schema => &mut schemas,
                Role::Schematron | Role::CodeList => &mut others,
            };
            files.insert(resource.name, resource.bytes);
        }
        let mut problems = Vec::new();

        let (schema, found) = match Schema::compile(&schemas) {
            Ok(schema) => {
                let found = schema.problems().to_vec();
                (Some(schema), found)
            }
            Err(found) => (None, found),
        };
        problems.extend(
            found
                .into_iter()
                .map(|it| problem(it, &schemas, &provenance)),
        );

        let compiled = match rule_files.as_slice() {
            [name] => Schematron::compile(name, &others),
            _ => Err(vec![whole(Kind::Unsupported(
                "more than one Schematron file in a profile".into(),
            ))]),
        };
        let (mut schematron, mut found) = match compiled {
            Ok(schematron) => {
                let found = schematron.problems().to_vec();
                (Some(schematron), found)
            }
            Err(found) => (None, found),
        };
        if let Some(it) = schematron.take_if(|it| it.source_checks() > MAX_ASSERTIONS) {
            let construct = format!("a profile with {} assertions", it.source_checks());
            found.push(whole(Kind::Unsupported(construct)));
        }

        let mut ids = Vec::new();
        for text in schematron.iter().flat_map(Schematron::guidelines) {
            match ProfileId::new(text) {
                Ok(id) => ids.push(id),
                Err(_) => {
                    let message = format!("{text:?} cannot be the identifier of a profile");
                    found.push(whole(Kind::Invalid(message)));
                }
            }
        }
        problems.extend(
            found
                .into_iter()
                .map(|it| problem(it, &others, &provenance)),
        );

        let is_identified = !ids.is_empty();
        let rule_file = rule_files.first().map_or("", |name| provenance.path(name));
        let rule_file = rule_file.to_owned();
        let place = match group.folder.as_str() {
            "" => rule_file.clone(),
            folder => folder.to_owned(),
        };
        let mut ids = ids.into_iter();
        Self(Arc::new(Compiled {
            id: ids.next().unwrap_or(ProfileId(place.into())),
            aliases: ids.collect(),
            is_identified,
            title: group.title,
            problems,
            provenance,
            rule_file,
            schema,
            schematron,
        }))
    }
}

impl fmt::Debug for ProfileInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProfileInfo")
            .field("id", self.id())
            .field("aliases", &self.aliases())
            .field("availability", &self.availability())
            .field("problems", &self.problems())
            .finish_non_exhaustive()
    }
}

/// A problem that is not about one file.
fn whole(kind: Kind) -> Problem {
    Problem {
        file: String::new(),
        position: None,
        kind,
    }
}

fn problem(
    problem: Problem,
    files: &BTreeMap<String, Vec<u8>>,
    provenance: &ProfileProvenance,
) -> ProfileProblem {
    let bytes = files.get(&problem.file);
    ProfileProblem {
        message: problem.kind.to_string(),
        kind: match problem.kind {
            Kind::Unsupported(_) => ProblemKind::Unsupported,
            Kind::Invalid(_) => ProblemKind::Invalid,
            Kind::MissingFile(_) => ProblemKind::MissingFile,
            Kind::Unreadable(_) => ProblemKind::Unreadable,
            Kind::Internal(_) => ProblemKind::Internal,
        },
        excerpt: problem
            .position
            .zip(bytes)
            .and_then(|(position, bytes)| excerpt(bytes, position.byte)),
        position: problem.position.map(Position::from),
        file: (!problem.file.is_empty()).then(|| provenance.path(&problem.file).to_owned()),
    }
}

/// The line from the first character that is not white space.
fn excerpt(bytes: &[u8], at: usize) -> Option<String> {
    let is_end = |byte: &u8| matches!(byte, b'\n' | b'\r');
    let (before, after) = bytes.split_at_checked(at)?;
    let start = before.iter().rposition(is_end).map_or(0, |end| end + 1);
    let end = at + after.iter().position(is_end).unwrap_or(after.len());
    // Four bytes are enough for each character.
    let line = bytes.get(start..end)?.trim_ascii_start();
    let line = line.get(..4 * MAX_EXCERPT).unwrap_or(line);
    let line = String::from_utf8_lossy(line);
    let line: String = line.trim_end().chars().take(MAX_EXCERPT).collect();
    (!line.is_empty()).then_some(line)
}
