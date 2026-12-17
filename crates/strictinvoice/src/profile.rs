use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use strictinvoice_package::{Bundle, ResourceGroup, Role, Sha256};
use strictinvoice_rules::schematron::{Check, Rule, Schematron};
use strictinvoice_rules::xsd::Schema;
use strictinvoice_rules::{Problem, ProblemKind as Kind};

use crate::kosit::{CONFIGURATION_PREFIX, WrittenScenario, level_of};
use crate::{Position, ProfileProvenance, ResourceRole, Severity};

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
    schema: Option<Schema>,
    /// In the order in which they run. `None` if one of them could not be
    /// compiled at all.
    rule_files: Option<Vec<RuleFile>>,
    /// The level of a check by its ID, where the profile changes the one in
    /// the rule file.
    levels: BTreeMap<String, Severity>,
    /// Whether it stands for no scenario of a KoSIT configuration.
    is_fallback: bool,
}

/// A compiled Schematron file of a profile. Files run on their own: their
/// patterns never pre-empt each other.
#[derive(Debug, Clone)]
pub(crate) struct RuleFile {
    /// The path as provenance and problems show it.
    pub(crate) path: String,
    pub(crate) schematron: Arc<Schematron>,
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

    /// The schema and all rule files, or none.
    pub(crate) fn engines(&self) -> Option<(&Schema, &[RuleFile])> {
        Some((self.0.schema.as_ref()?, self.0.rule_files.as_deref()?))
    }

    /// The path of a rule file.
    pub(crate) fn rule_file(&self, file: usize) -> &str {
        self.rule_files()
            .get(file)
            .map_or("", |it| it.path.as_str())
    }

    pub(crate) fn rule_files(&self) -> &[RuleFile] {
        self.0.rule_files.as_deref().unwrap_or_default()
    }

    /// The numbers are a rule file and one of its rules.
    pub(crate) fn rule(&self, file: usize, number: usize) -> Option<&Rule> {
        self.rule_files().get(file)?.schematron.rules().get(number)
    }

    pub(crate) fn check(&self, file: usize, rule: usize, number: usize) -> Option<&Check> {
        self.rule(file, rule)?.checks.get(number)
    }

    pub(crate) fn is_fallback(&self) -> bool {
        self.0.is_fallback
    }

    /// The level that the profile gives a check with this ID and this level in
    /// its rule file.
    pub(crate) fn level(&self, id: &str, original: Severity) -> Severity {
        self.0.levels.get(id).copied().unwrap_or(original)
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
        let (schematron, mut found) = match compiled {
            Ok(schematron) => {
                let found = schematron.problems().to_vec();
                (Some(schematron), found)
            }
            Err(found) => (None, found),
        };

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
        let rule_files = schematron.map(|schematron| {
            vec![RuleFile {
                path: rule_file.clone(),
                schematron: Arc::new(schematron),
            }]
        });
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
            schema,
            rule_files,
            levels: BTreeMap::new(),
            is_fallback: false,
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

/// The profile of a KoSIT scenario for CII invoices: the configuration's
/// schema, the rule files of the releases in the order of its steps, and its
/// custom levels.
pub(crate) fn kosit(
    scenario: &WrittenScenario,
    schema_path: &str,
    schema: Result<Schema, Vec<Problem>>,
    schema_files: &BTreeMap<String, Vec<u8>>,
    files: Vec<(String, RuleFile)>,
    sources: &[(&str, &Bundle, &crate::VersionInfo)],
) -> ProfileInfo {
    let folder = schema_path.rsplit_once('/').map_or("", |it| it.0);
    let mut resources = Vec::new();
    for name in schema_files.keys() {
        let path = format!("{CONFIGURATION_PREFIX}{folder}/{name}");
        let sha256 = Sha256::of(&schema_files[name]).to_string();
        resources.push((path, name.clone(), ResourceRole::Schema, sha256));
    }
    // All files of each release that a step uses: inclusions and code lists
    // are among them.
    let mut version = crate::VersionInfo::Unknown {
        candidates: Vec::new(),
    };
    for (prefix, bundle, release) in sources {
        if !files.iter().any(|(_, file)| file.path.starts_with(prefix)) {
            continue;
        }
        version = (*release).clone();
        for (path, bytes) in &bundle.files {
            let path = format!("{prefix}{path}");
            let role = match path.rsplit_once('.').map(|it| it.1) {
                Some("sch") => ResourceRole::Schematron,
                Some("xsd") => ResourceRole::Schema,
                _ => ResourceRole::CodeList,
            };
            let sha256 = Sha256::of(bytes).to_string();
            resources.push((path.clone(), path, role, sha256));
        }
    }
    let provenance = ProfileProvenance::of_files(version, resources);

    let mut problems = Vec::new();
    let (schema, found) = match schema {
        Ok(schema) => {
            let found = schema.problems().to_vec();
            (Some(schema), found)
        }
        Err(found) => (None, found),
    };
    problems.extend(
        found
            .into_iter()
            .map(|it| problem(it, schema_files, &provenance)),
    );
    for (_, file) in &files {
        let found = file.schematron.problems().iter().cloned();
        problems.extend(found.map(|it| problem(it, &BTreeMap::new(), &provenance)));
    }
    for message in scenario.problems() {
        let kind = Kind::Unsupported(message);
        problems.push(problem(whole(kind), &BTreeMap::new(), &provenance));
    }

    let mut levels = BTreeMap::new();
    for (id, level) in &scenario.levels {
        if let Some(level) = level_of(level) {
            levels.insert(id.clone(), level);
        }
    }
    let ids = scenario.guideline().and_then(|it| ProfileId::new(it).ok());
    ProfileInfo(Arc::new(Compiled {
        is_identified: ids.is_some(),
        id: ids.unwrap_or(ProfileId(scenario.name.clone().into())),
        aliases: Vec::new(),
        title: Some(scenario.name.clone()),
        problems,
        provenance,
        schema,
        rule_files: Some(files.into_iter().map(|(_, file)| file).collect()),
        levels,
        is_fallback: false,
    }))
}

/// What a report names as its profile when no scenario of a KoSIT
/// configuration was selected. It has no schema and no rules.
pub(crate) fn fallback(title: &str) -> ProfileInfo {
    let none = crate::VersionInfo::Unknown {
        candidates: Vec::new(),
    };
    ProfileInfo(Arc::new(Compiled {
        id: ProfileId(Cow::Borrowed(NO_SCENARIO)),
        aliases: Vec::new(),
        is_identified: false,
        title: (!title.is_empty()).then(|| title.to_owned()),
        problems: Vec::new(),
        provenance: ProfileProvenance::of_files(none, Vec::new()),
        schema: None,
        rule_files: Some(Vec::new()),
        levels: BTreeMap::new(),
        is_fallback: true,
    }))
}

/// The ID of the profile of a report for which no scenario was selected.
const NO_SCENARIO: &str = "no scenario";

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
