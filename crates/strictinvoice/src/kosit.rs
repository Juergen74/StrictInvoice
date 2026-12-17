//! Loads a KoSIT validator configuration together with the CEN and XRechnung
//! releases of Schematron rules that it names, and selects its scenarios.
//!
//! The configuration's compiled XSLT is read as data only, never run: each of
//! its Schematron steps must hold the same checks, in the same order, as the
//! Schematron file of a supplied release, and that file is what runs.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use strictinvoice_package::Bundle;
use strictinvoice_rules::schematron::Schematron;
use strictinvoice_rules::xsd::Schema;
use strictinvoice_rules::{Condition, ConditionError};
use strictinvoice_xml::{Document, Node, NodeKind};

use crate::profile::RuleFile;
use crate::{Limits, LoadError, ProfileInfo, Severity, VersionInfo};

const SCENARIOS: &str = "http://www.xoev.de/de/validator/framework/1/scenarios";
const SVRL: &str = "http://purl.oclc.org/dsdl/svrl";
/// The namespace of SchXslt's own elements in the XSLT it writes.
const SCHXSLT: &str = "https://doi.org/10.5281/zenodo.1495494";
const XSL: &str = "http://www.w3.org/1999/XSL/Transform";
const XSD: &str = "http://www.w3.org/2001/XMLSchema";
/// The namespace of the root element of a CII invoice.
const CII: &str = "urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100";
const REPORT: &str = "http://www.xoev.de/de/validator/varl/1";
/// The only acceptance that is supported: the report's own, which KoSIT gives
/// if no message has the level error after the overrides.
const ACCEPT_MATCH: &str = "/rep:report/rep:assessment[1]/rep:accept[1]";

/// Where the paths of the rule files and schemas begin, so that the three
/// sources cannot be mixed up.
pub(crate) const CONFIGURATION_PREFIX: &str = "configuration/";
pub(crate) const CEN_PREFIX: &str = "cen/";
pub(crate) const XRECHNUNG_PREFIX: &str = "xrechnung/";

/// Where the three sources of a KoSIT configuration come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KositProvenance {
    configuration: SourceProvenance,
    cen: SourceProvenance,
    xrechnung: SourceProvenance,
    xrechnung_specification: VersionInfo,
}

impl KositProvenance {
    /// The validator configuration. Its version is the date in its name, such
    /// as 2026-08-31.
    pub fn configuration(&self) -> &SourceProvenance {
        &self.configuration
    }

    /// The CEN release of the EN 16931 rules for CII, such as 1.3.16.
    pub fn cen(&self) -> &SourceProvenance {
        &self.cen
    }

    /// The XRechnung release of Schematron rules, such as 2.6.0.
    pub fn xrechnung(&self) -> &SourceProvenance {
        &self.xrechnung
    }

    /// The XRechnung specification of those rules, such as 3.0.2.
    pub fn xrechnung_specification(&self) -> &VersionInfo {
        &self.xrechnung_specification
    }
}

/// One supplied archive or folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceProvenance {
    name: Option<String>,
    version: VersionInfo,
    archive_sha256: Option<String>,
    files_sha256: String,
}

impl SourceProvenance {
    fn new(bundle: &Bundle, version: VersionInfo) -> Self {
        Self {
            name: bundle.name.clone(),
            version,
            archive_sha256: bundle.archive_sha256.map(|hash| hash.to_string()),
            files_sha256: bundle.files_sha256.to_string(),
        }
    }

    /// The name of the ZIP file or folder.
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// The version that the source states about itself. Loading needs it to
    /// be known and to be the one the configuration names.
    pub fn version(&self) -> &VersionInfo {
        &self.version
    }

    /// The hash of the ZIP file. A folder has none.
    pub fn archive_sha256(&self) -> Option<&str> {
        self.archive_sha256.as_deref()
    }

    /// The same for a ZIP file and its extracted folder: the hash of what
    /// `shasum -a 256` prints for the files that end in `.xml`, `.xsd`,
    /// `.sch` or `.xsl`, in the order of their paths.
    pub fn files_sha256(&self) -> &str {
        &self.files_sha256
    }
}

/// The scenarios of a configuration, in the order in which they are tried.
#[derive(Debug)]
pub(crate) struct Scenarios {
    list: Vec<Scenario>,
    /// What a report has when no scenario was selected, as KoSIT's fallback.
    pub(crate) fallback: ProfileInfo,
}

#[derive(Debug)]
struct Scenario {
    name: String,
    condition: Result<Condition, String>,
    /// The number of the profile, for a scenario of CII invoices.
    profile: Option<usize>,
}

/// Which scenarios of the configuration match an invoice, and the one that
/// was selected. KoSIT selects a scenario only if exactly one matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScenarioSelection {
    matched: Vec<String>,
    errors: Vec<(String, String)>,
    undecided: Vec<(String, String)>,
    selected: Option<String>,
    /// The number of the profile of the selected scenario.
    pub(crate) profile: Option<usize>,
}

impl ScenarioSelection {
    /// The names of the scenarios whose match is true, in the order of the
    /// configuration.
    pub fn matched(&self) -> &[String] {
        &self.matched
    }

    /// The scenarios whose match ended with an error, with the error. As in
    /// KoSIT, such a match is not true.
    pub fn errors(&self) -> &[(String, String)] {
        &self.errors
    }

    /// The scenarios whose match has no answer, because a limit was reached
    /// or something is not supported, with the reason. While there is one,
    /// no scenario can be selected.
    pub fn undecided(&self) -> &[(String, String)] {
        &self.undecided
    }

    /// The name of the selected scenario.
    pub fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    /// Whether a scenario is selected, but StrictInvoice cannot run it.
    pub(crate) fn is_unsupported(&self) -> bool {
        self.selected.is_some() && self.profile.is_none()
    }
}

impl Scenarios {
    pub(crate) fn select(&self, document: &Document<'_>, steps: u64) -> ScenarioSelection {
        let mut selection = ScenarioSelection {
            matched: Vec::new(),
            errors: Vec::new(),
            undecided: Vec::new(),
            selected: None,
            profile: None,
        };
        let mut profile = None;
        for scenario in &self.list {
            let name = scenario.name.clone();
            let condition = match &scenario.condition {
                Ok(condition) => condition,
                Err(reason) => {
                    selection.undecided.push((name, reason.clone()));
                    continue;
                }
            };
            match condition.holds(document, steps) {
                Ok(true) => {
                    selection.matched.push(name);
                    profile = scenario.profile;
                }
                Ok(false) => {}
                Err(ConditionError::Dynamic { code, message }) => {
                    selection.errors.push((name, format!("{code}: {message}")));
                }
                Err(ConditionError::Undecided(reason)) => {
                    selection.undecided.push((name, reason));
                }
            }
        }
        if let ([name], []) = (selection.matched.as_slice(), selection.undecided.as_slice()) {
            selection.selected = Some(name.clone());
            selection.profile = profile;
        }
        selection
    }
}

/// A configuration with its profiles.
pub(crate) struct Loaded {
    pub(crate) provenance: KositProvenance,
    pub(crate) release: VersionInfo,
    pub(crate) archive_sha256: Option<String>,
    pub(crate) profiles: Vec<ProfileInfo>,
    pub(crate) scenarios: Scenarios,
}

fn refused(message: impl Into<String>) -> LoadError {
    LoadError::kosit(message.into())
}

pub(crate) fn load(
    configuration: Bundle,
    cen: Bundle,
    xrechnung: Bundle,
    limits: &Limits,
) -> Result<Loaded, LoadError> {
    let (base, written) = read_configuration(&configuration, limits)?;

    // The versions that the configuration names, and those of the releases.
    let named = Named::find(&written.description)?;
    let cen_version = cen_version(&cen);
    let (xrechnung_version, specification) = xrechnung_versions(&xrechnung, limits);
    require("CEN", &cen_version, &named.cen)?;
    require("XRechnung Schematron", &xrechnung_version, &named.xrechnung)?;
    require("XRechnung", &specification, &named.specification)?;

    let provenance = KositProvenance {
        configuration: SourceProvenance::new(&configuration, configuration_version(&configuration)),
        cen: SourceProvenance::new(&cen, cen_version),
        xrechnung: SourceProvenance::new(&xrechnung, xrechnung_version),
        xrechnung_specification: specification,
    };
    let release = provenance.configuration.version.clone();
    let releases = [(CEN_PREFIX, &cen), (XRECHNUNG_PREFIX, &xrechnung)];

    let in_configuration = |location: &str| format!("{base}{location}");
    let mut rule_files: BTreeMap<String, RuleFile> = BTreeMap::new();
    let mut profiles = Vec::new();
    let mut list = Vec::new();
    for scenario in &written.scenarios {
        let condition = Condition::compile(&scenario.matches, &scenario.namespaces);
        let mut profile = None;
        let schema_path = scenario.schema.as_deref().map(in_configuration);
        let is_cii = match &schema_path {
            Some(path) => is_cii_schema(&configuration, path, limits),
            None => false,
        };
        if is_cii {
            let mut files = Vec::new();
            for location in &scenario.rules {
                let xsl = in_configuration(location);
                if !rule_files.contains_key(&xsl) {
                    let found = release_file(&configuration, &xsl, &releases, limits)?;
                    rule_files.insert(xsl.clone(), found);
                }
                if let Some(found) = rule_files.get(&xsl) {
                    files.push((xsl, found.clone()));
                }
            }
            let schema_path = schema_path.unwrap_or_default();
            let (schema, schema_files) = schema(&configuration, &schema_path);
            let sources = [
                (CEN_PREFIX, &cen, &provenance.cen.version),
                (XRECHNUNG_PREFIX, &xrechnung, &provenance.xrechnung.version),
            ];
            profiles.push(crate::profile::kosit(
                scenario,
                &schema_path,
                schema,
                &schema_files,
                files,
                &sources,
            ));
            profile = Some(profiles.len() - 1);
        }
        list.push(Scenario {
            name: scenario.name.clone(),
            condition,
            profile,
        });
    }
    if profiles.is_empty() {
        return Err(refused(
            "the configuration has no scenario for CII invoices",
        ));
    }
    Ok(Loaded {
        provenance,
        release,
        archive_sha256: configuration.archive_sha256.map(|it| it.to_string()),
        profiles,
        scenarios: Scenarios {
            list,
            fallback: crate::profile::fallback(&written.no_scenario),
        },
    })
}

/// One `scenario` as written.
#[derive(Debug, Default)]
pub(crate) struct WrittenScenario {
    pub(crate) name: String,
    pub(crate) namespaces: BTreeMap<String, String>,
    pub(crate) matches: String,
    pub(crate) schema: Option<String>,
    /// The locations of the Schematron steps, in order.
    pub(crate) rules: Vec<String>,
    /// The ID of a check and the level it gets.
    pub(crate) levels: Vec<(String, String)>,
    pub(crate) accept_match: Option<String>,
    /// Elements that are not understood. Each makes the profile partial.
    pub(crate) unknown: Vec<String>,
}

impl WrittenScenario {
    /// The problems of the scenario as a whole, besides those of its files.
    pub(crate) fn problems(&self) -> Vec<String> {
        let mut problems: Vec<String> = self
            .unknown
            .iter()
            .map(|name| format!("the scenario has the element {name}, which is not supported"))
            .collect();
        let accepts = self.accept_match.as_deref().map(str::trim);
        let bound = self.namespaces.get("rep").map(String::as_str);
        if accepts != Some(ACCEPT_MATCH) || bound != Some(REPORT) {
            problems.push(format!(
                "the acceptance {accepts:?} is not supported: only {ACCEPT_MATCH} with rep for {REPORT} is"
            ));
        }
        for (_, level) in &self.levels {
            if level_of(level).is_none() {
                problems.push(format!("the custom level {level:?} is not supported"));
            }
        }
        if self.schema.is_none() {
            problems.push("the scenario has no XML Schema step".into());
        }
        problems
    }

    /// The guideline ID that the match compares with: its only string.
    pub(crate) fn guideline(&self) -> Option<&str> {
        let mut parts = self.matches.split('\'');
        let (Some(_), Some(literal), Some(_), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return None;
        };
        Some(literal)
    }
}

pub(crate) fn level_of(level: &str) -> Option<Severity> {
    match level {
        "error" => Some(Severity::Error),
        "warning" => Some(Severity::Warning),
        "information" => Some(Severity::Information),
        _ => None,
    }
}

struct WrittenConfiguration {
    description: String,
    scenarios: Vec<WrittenScenario>,
    no_scenario: String,
}

/// The folder of `scenarios.xml`, ending in `/` or empty, and its content.
fn read_configuration(
    bundle: &Bundle,
    limits: &Limits,
) -> Result<(String, WrittenConfiguration), LoadError> {
    let mut found = bundle
        .files
        .iter()
        .filter(|(path, _)| path.rsplit('/').next() == Some("scenarios.xml"));
    let (Some((path, bytes)), None) = (found.next(), found.next()) else {
        return Err(refused(
            "the configuration must have exactly one scenarios.xml",
        ));
    };
    let base = path
        .strip_suffix("scenarios.xml")
        .unwrap_or_default()
        .to_owned();
    let document = Document::parse(bytes, &limits.xml)
        .map_err(|error| refused(format!("{path} cannot be read: {error}")))?;
    let root = document.root_element();
    if !is(&root, SCENARIOS, "scenarios") {
        return Err(refused(format!("{path} is not a scenario file of KoSIT")));
    }
    let mut written = WrittenConfiguration {
        description: String::new(),
        scenarios: Vec::new(),
        no_scenario: String::new(),
    };
    for child in elements(&root) {
        match local(&child) {
            "scenario" => written.scenarios.push(scenario(&child)),
            "noScenarioReport" => {
                let names = descendants(&child, "name");
                written.no_scenario = names.first().cloned().unwrap_or_default();
            }
            _ => {}
        }
        // The versions are named in the descriptions, also in those of the
        // scenarios.
        for node in child.descendants_or_self() {
            if is(&node, SCENARIOS, "description") {
                written.description.push_str(&node.string_value());
                written.description.push('\n');
            }
        }
    }
    Ok((base, written))
}

fn scenario(node: &Node<'_, '_>) -> WrittenScenario {
    let mut written = WrittenScenario::default();
    for child in elements(node) {
        let text = || child.string_value().trim().to_owned();
        match local(&child) {
            "name" => written.name = text(),
            "description" => {}
            "namespace" => {
                let prefix = attribute(&child, "prefix").unwrap_or_default();
                written.namespaces.insert(prefix, text());
            }
            "match" => written.matches = text(),
            "validateWithXmlSchema" => {
                let locations = descendants(&child, "location");
                match <[String; 1]>::try_from(locations) {
                    Ok([location]) if written.schema.is_none() => written.schema = Some(location),
                    _ => written
                        .unknown
                        .push("validateWithXmlSchema with several schemas".into()),
                }
            }
            "validateWithSchematron" => written.rules.extend(descendants(&child, "location")),
            "createReport" => {
                for item in elements(&child) {
                    match local(&item) {
                        "resource" => {}
                        "customLevel" => {
                            let level = attribute(&item, "level").unwrap_or_default();
                            let id = item.string_value().trim().to_owned();
                            written.levels.push((id, level));
                        }
                        other => written.unknown.push(other.to_owned()),
                    }
                }
            }
            "acceptMatch" => written.accept_match = Some(text()),
            other => written.unknown.push(other.to_owned()),
        }
    }
    written
}

/// The versions in the descriptions of the configuration.
struct Named {
    cen: String,
    xrechnung: String,
    specification: String,
}

impl Named {
    fn find(description: &str) -> Result<Self, LoadError> {
        let cen = one("CEN", versions_after(description, "en16931-cii-"))?;
        let mut pairs = BTreeSet::new();
        for (at, _) in description.match_indices("xrechnung-") {
            let rest = &description[at + "xrechnung-".len()..];
            let Some(specification) = version(rest) else {
                continue;
            };
            let rest = &rest[specification.len()..];
            if let Some(release) = rest.strip_prefix("-schematron-").and_then(version) {
                pairs.insert((specification.to_owned(), release.to_owned()));
            }
        }
        let (specification, xrechnung) = match <[_; 1]>::try_from(Vec::from_iter(pairs)) {
            Ok([pair]) => pair,
            Err(found) => {
                return Err(refused(format!(
                    "the configuration must name exactly one XRechnung release, not {found:?}"
                )));
            }
        };
        Ok(Self {
            cen,
            xrechnung,
            specification,
        })
    }
}

fn one(what: &str, found: Vec<&str>) -> Result<String, LoadError> {
    let found: BTreeSet<&str> = found.into_iter().collect();
    match <[&str; 1]>::try_from(Vec::from_iter(found)) {
        Ok([value]) => Ok(value.to_owned()),
        Err(found) => Err(refused(format!(
            "the configuration must name exactly one {what} release, not {found:?}"
        ))),
    }
}

fn require(what: &str, supplied: &VersionInfo, named: &str) -> Result<(), LoadError> {
    match supplied {
        VersionInfo::Known { value, .. } if value == named => Ok(()),
        VersionInfo::Known { value, evidence } => Err(refused(format!(
            "the configuration names {what} {named}, but {value} was supplied ({})",
            evidence.join(", ")
        ))),
        VersionInfo::Unknown { candidates } => Err(refused(format!(
            "the configuration names {what} {named}, but the version of the supplied release \
             is not known: {candidates:?}"
        ))),
    }
}

#[derive(Default)]
struct Evidence(Vec<(String, String)>);

impl Evidence {
    fn add(&mut self, value: &str, place: String) {
        self.0.push((value.to_owned(), place));
    }

    fn conclude(self) -> VersionInfo {
        let (mut values, evidence): (Vec<String>, Vec<String>) = self.0.into_iter().unzip();
        values.sort();
        values.dedup();
        match <[String; 1]>::try_from(values) {
            Ok([value]) => VersionInfo::Known { value, evidence },
            Err(candidates) => VersionInfo::Unknown { candidates },
        }
    }
}

/// The names of the bundle and of its files and folders.
fn names(bundle: &Bundle) -> Vec<String> {
    let mut names: Vec<String> = bundle.name.iter().cloned().collect();
    for path in bundle.files.keys() {
        names.extend(path.split('/').map(str::to_owned));
    }
    names.sort();
    names.dedup();
    names
}

/// From the names, such as `en16931-cii-1.3.16.zip`, and from the comment
/// `Schematron version 1.3.16` before the root element of a rule file.
fn cen_version(bundle: &Bundle) -> VersionInfo {
    let mut evidence = Evidence::default();
    for name in names(bundle) {
        for version in versions_after(&name, "en16931-cii-") {
            evidence.add(version, format!("name {name}"));
        }
    }
    for (path, bytes) in &bundle.files {
        let before = std::str::from_utf8(before_root(bytes)).unwrap_or_default();
        for version in versions_after(before, "Schematron version ") {
            evidence.add(version, format!("comment in {path}"));
        }
    }
    evidence.conclude()
}

/// The release from the names, such as `xrechnung-3.0.2-schematron-2.6.0`,
/// and from the title `Schematron Version 2.6.0 - XRechnung 3.0.2 compatible`
/// of a rule file; then the specification from the same places.
fn xrechnung_versions(bundle: &Bundle, limits: &Limits) -> (VersionInfo, VersionInfo) {
    let mut release = Evidence::default();
    let mut specification = Evidence::default();
    for name in names(bundle) {
        for (at, _) in name.match_indices("xrechnung-") {
            let rest = &name[at + "xrechnung-".len()..];
            let Some(found) = version(rest) else { continue };
            let after = &rest[found.len()..];
            if let Some(number) = after.strip_prefix("-schematron-").and_then(version) {
                specification.add(found, format!("name {name}"));
                release.add(number, format!("name {name}"));
            }
        }
    }
    for (path, bytes) in &bundle.files {
        if !path.ends_with(".sch") {
            continue;
        }
        let Ok(document) = Document::parse(bytes, &limits.xml) else {
            continue;
        };
        let root = document.root_element();
        for title in elements(&root).filter(|it| local(it) == "title") {
            let text = title.string_value();
            for found in versions_after(&text, "Schematron Version ") {
                release.add(found, format!("title in {path}"));
            }
            for found in versions_after(&text, "XRechnung ") {
                specification.add(found, format!("title in {path}"));
            }
        }
    }
    (release.conclude(), specification.conclude())
}

/// The date at the end of the name, such as 2026-08-31 in
/// `xrechnung-3.0.2-validator-configuration-2026-08-31.zip`.
fn configuration_version(bundle: &Bundle) -> VersionInfo {
    let mut evidence = Evidence::default();
    if let Some(name) = &bundle.name {
        let stem = name.strip_suffix(".zip").unwrap_or(name);
        if let Some(at) = stem.find("configuration-") {
            let date = &stem[at + "configuration-".len()..];
            let is_date = date.len() == 10
                && date.bytes().enumerate().all(|(at, it)| {
                    if at == 4 || at == 7 {
                        it == b'-'
                    } else {
                        it.is_ascii_digit()
                    }
                });
            if is_date {
                evidence.add(date, format!("name {name}"));
            }
        }
    }
    evidence.conclude()
}

fn before_root(bytes: &[u8]) -> &[u8] {
    let mut at = 0;
    while let Some(found) = bytes[at..].iter().position(|it| *it == b'<') {
        let start = at + found;
        let next = bytes.get(start + 1).copied();
        if next.is_some_and(|it| it.is_ascii_alphabetic()) {
            return &bytes[..start];
        }
        at = start + 1;
    }
    bytes
}

/// The versions that directly follow the text, such as `1.3.16` in
/// `en16931-cii-1.3.16.zip` for `en16931-cii-`.
fn versions_after<'a>(text: &'a str, before: &str) -> Vec<&'a str> {
    let ends = text.match_indices(before).map(|(at, _)| at + before.len());
    ends.filter_map(|end| version(&text[end..])).collect()
}

/// Numbers with points between them at the start of the text.
fn version(text: &str) -> Option<&str> {
    let digits = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    let mut end = digits(text);
    let mut points = 0;
    while end > 0 && text[end..].starts_with('.') {
        let more = digits(&text[end + 1..]);
        if more == 0 {
            break;
        }
        end += 1 + more;
        points += 1;
    }
    let ends_here = !text[end..].starts_with(char::is_alphanumeric);
    (points > 0 && ends_here).then(|| &text[..end])
}

/// Whether the schema declares the namespace of CII invoices.
fn is_cii_schema(bundle: &Bundle, path: &str, limits: &Limits) -> bool {
    let Some(bytes) = bundle.files.get(path) else {
        return false;
    };
    let Ok(document) = Document::parse(bytes, &limits.xml) else {
        return false;
    };
    let root = document.root_element();
    is(&root, XSD, "schema") && attribute(&root, "targetNamespace").as_deref() == Some(CII)
}

/// Compiles the schemas of the folder of the main schema. Their names are
/// those in the folder, as other schemas refer to them.
fn schema(
    bundle: &Bundle,
    main: &str,
) -> (
    Result<Schema, Vec<strictinvoice_rules::Problem>>,
    BTreeMap<String, Vec<u8>>,
) {
    let folder = main.rsplit_once('/').map_or("", |it| it.0);
    let mut files = BTreeMap::new();
    for (path, bytes) in &bundle.files {
        let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
        if parent == folder && name.ends_with(".xsd") {
            files.insert(name.to_owned(), bytes.clone());
        }
    }
    (Schema::compile(&files), files)
}

/// Finds the rule file of a release for a Schematron step of the
/// configuration, compiles it, and checks that the step's XSLT has the same
/// checks.
fn release_file(
    configuration: &Bundle,
    xsl: &str,
    releases: &[(&str, &Bundle)],
    limits: &Limits,
) -> Result<RuleFile, LoadError> {
    let Some(bytes) = configuration.files.get(xsl) else {
        return Err(refused(format!("the configuration has no file {xsl}")));
    };
    let stem = xsl.rsplit('/').next().unwrap_or(xsl);
    let stem = stem.strip_suffix(".xsl").unwrap_or(stem);
    let wanted = format!("{stem}.sch");
    let mut found = Vec::new();
    for (prefix, release) in releases {
        for path in release.files.keys() {
            if path.rsplit('/').next() == Some(wanted.as_str()) {
                found.push((*prefix, *release, path.clone()));
            }
        }
    }
    let [(prefix, release, path)] = <[_; 1]>::try_from(found).map_err(|found| {
        let paths: Vec<String> = found.iter().map(|it| format!("{}{}", it.0, it.2)).collect();
        refused(format!(
            "the step {xsl} needs exactly one file {wanted} in the releases, not {paths:?}"
        ))
    })?;

    // All files of the release, so that inclusions and code lists are found.
    let files: BTreeMap<String, Vec<u8>> = release
        .files
        .iter()
        .map(|(path, bytes)| (format!("{prefix}{path}"), bytes.clone()))
        .collect();
    let main = format!("{prefix}{path}");
    let schematron = Schematron::compile(&main, &files).map_err(|problems| {
        let first = problems
            .first()
            .map(ToString::to_string)
            .unwrap_or_default();
        refused(format!("{main} cannot be compiled: {first}"))
    })?;

    let expected =
        compiled_rules(bytes, limits).map_err(|reason| refused(format!("{xsl}: {reason}")))?;
    let actual = source_rules(&schematron);
    compare_rules(&expected, &actual)
        .map_err(|reason| refused(format!("{xsl} differs from {main}: {reason}")))?;
    Ok(RuleFile {
        path: main,
        schematron: Arc::new(schematron),
    })
}

/// A check as the XSLT and the Schematron file both state it.
#[derive(Debug, PartialEq, Eq)]
struct Written {
    is_report: bool,
    id: Option<String>,
    severity: &'static str,
    /// With white space collapsed.
    test: String,
}

/// A rule as the XSLT and the Schematron file both state it.
#[derive(Debug, PartialEq, Eq)]
struct WrittenRule {
    /// The pattern, numbered by its first rule: the patterns are named
    /// differently in the two forms.
    pattern: usize,
    /// The effective context, after the parameters of an abstract pattern,
    /// with white space collapsed.
    context: String,
    checks: Vec<Written>,
}

/// The rules of the compiled Schematron file, in its order.
fn source_rules(schematron: &Schematron) -> Vec<WrittenRule> {
    let mut patterns = Numbers::default();
    let rules = schematron.rules().iter().map(|rule| WrittenRule {
        pattern: patterns.number(rule.pattern.to_string()),
        context: collapse(&rule.context),
        checks: rule
            .checks
            .iter()
            .map(|check| Written {
                is_report: check.is_report(),
                id: (!check.id_is_generated).then(|| check.id.clone()),
                severity: match check.severity {
                    strictinvoice_rules::schematron::Severity::Error => "fatal",
                    strictinvoice_rules::schematron::Severity::Warning => "warning",
                    strictinvoice_rules::schematron::Severity::Information => "information",
                },
                test: collapse(&check.test),
            })
            .collect(),
    });
    rules.collect()
}

/// Numbers names in the order in which they first appear.
#[derive(Default)]
struct Numbers(BTreeMap<String, usize>);

impl Numbers {
    fn number(&mut self, name: String) -> usize {
        let next = self.0.len();
        *self.0.entry(name).or_insert(next)
    }
}

/// Every rule in the same order, in the same pattern, with the same context
/// and the same checks in the same order.
fn compare_rules(expected: &[WrittenRule], actual: &[WrittenRule]) -> Result<(), String> {
    if expected.len() != actual.len() {
        return Err(format!(
            "{} rules in the XSLT, {} in the rule file",
            expected.len(),
            actual.len()
        ));
    }
    for (number, (expected, actual)) in expected.iter().zip(actual).enumerate() {
        let rule = number + 1;
        if expected.pattern != actual.pattern {
            return Err(format!("rule {rule} is in another pattern"));
        }
        if expected.context != actual.context {
            return Err(format!(
                "rule {rule} has the context {:?} in the XSLT and {:?} in the rule file",
                expected.context, actual.context
            ));
        }
        if expected.checks.len() != actual.checks.len() {
            return Err(format!(
                "rule {rule} has {} checks in the XSLT and {} in the rule file",
                expected.checks.len(),
                actual.checks.len()
            ));
        }
        for (check, (expected, actual)) in expected.checks.iter().zip(&actual.checks).enumerate() {
            if expected != actual {
                return Err(format!(
                    "check {} of rule {rule}: {expected:?} and {actual:?}",
                    check + 1
                ));
            }
        }
    }
    Ok(())
}

/// The rules of an XSLT that SchXslt compiled from Schematron, in document
/// order. Each rule is a template whose branch for an element that no earlier
/// rule of its pattern took is a `schxslt:rule` with the pattern, an
/// `svrl:fired-rule` with the context, and the checks: each
/// `svrl:failed-assert` or `svrl:successful-report` with its `test`. Anything
/// that does not fit this form refuses the comparison.
fn compiled_rules(bytes: &[u8], limits: &Limits) -> Result<Vec<WrittenRule>, String> {
    let document = Document::parse(bytes, &limits.xml).map_err(|error| error.to_string())?;
    let root = document.root_element();
    if !is(&root, XSL, "stylesheet") && !is(&root, XSL, "transform") {
        return Err("not an XSLT stylesheet".into());
    }
    let mut patterns = Numbers::default();
    let mut rules = Vec::new();
    let (mut fired, mut suppressed, mut all_checks) = (0, 0, 0);
    for node in root.descendants_or_self() {
        if is(&node, SVRL, "fired-rule") {
            fired += 1;
        } else if is(&node, SVRL, "suppressed-rule") {
            suppressed += 1;
        } else if is(&node, SVRL, "failed-assert") || is(&node, SVRL, "successful-report") {
            all_checks += 1;
        }
        if !is(&node, SCHXSLT, "rule") {
            continue;
        }
        let place = node.position();
        let pattern = attribute(&node, "pattern")
            .ok_or_else(|| format!("the rule at {place} names no pattern"))?;
        let kinds: Vec<_> = elements(&node)
            .filter(|it| is(it, SVRL, "fired-rule") || is(it, SVRL, "suppressed-rule"))
            .collect();
        let [kind] = <[_; 1]>::try_from(kinds)
            .map_err(|_| format!("the rule at {place} is neither fired nor suppressed"))?;
        if is(&kind, SVRL, "suppressed-rule") {
            continue;
        }
        let contexts: Vec<String> = elements(&kind)
            .filter(|it| {
                is(it, XSL, "attribute") && attribute(it, "name").as_deref() == Some("context")
            })
            .map(|it| collapse(&it.string_value()))
            .collect();
        let [context] = <[String; 1]>::try_from(contexts)
            .map_err(|_| format!("the rule at {place} has no single context"))?;
        let mut checks = Vec::new();
        for item in node.descendants_or_self() {
            if let Some(check) = compiled_check(&item)? {
                checks.push(check);
            }
        }
        rules.push(WrittenRule {
            pattern: patterns.number(pattern),
            context,
            checks,
        });
    }
    let counted: usize = rules.iter().map(|rule| rule.checks.len()).sum();
    if fired != rules.len() || suppressed != rules.len() || counted != all_checks {
        return Err(format!(
            "not in the form of SchXslt: {} rules, {fired} fired and {suppressed} suppressed \
             forms, {counted} of {all_checks} checks inside rules",
            rules.len()
        ));
    }
    Ok(rules)
}

/// The check, if the node is one.
fn compiled_check(node: &Node<'_, '_>) -> Result<Option<Written>, String> {
    let is_report = is(node, SVRL, "successful-report");
    if !is_report && !is(node, SVRL, "failed-assert") {
        return Ok(None);
    }
    let flag = attribute(node, "flag");
    let severity = match flag.as_deref() {
        None | Some("fatal") => "fatal",
        Some("warning") => "warning",
        Some("information") => "information",
        Some(other) => return Err(format!("the flag {other:?} is not known")),
    };
    let tests: Vec<String> = elements(node)
        .filter(|it| is(it, XSL, "attribute") && attribute(it, "name").as_deref() == Some("test"))
        .map(|it| collapse(&it.string_value()))
        .collect();
    let [test] = <[String; 1]>::try_from(tests)
        .map_err(|_| format!("a check at {} has no single test", node.position()))?;
    Ok(Some(Written {
        is_report,
        id: attribute(node, "id"),
        severity,
        test,
    }))
}

fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is(node: &Node<'_, '_>, namespace: &str, name: &str) -> bool {
    node.kind() == NodeKind::Element
        && node
            .name()
            .is_some_and(|it| it.namespace == Some(namespace) && it.local == name)
}

fn local<'a>(node: &Node<'a, '_>) -> &'a str {
    node.name().map_or("", |it| it.local)
}

fn elements<'a, 'i>(node: &Node<'a, 'i>) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children().filter(|it| it.kind() == NodeKind::Element)
}

/// The text of the descendants with this name, trimmed, in document order.
fn descendants(node: &Node<'_, '_>, name: &str) -> Vec<String> {
    let found = node
        .descendants_or_self()
        .filter(|it| is(it, SCENARIOS, name));
    found
        .map(|it| it.string_value().trim().to_owned())
        .collect()
}

fn attribute(node: &Node<'_, '_>, name: &str) -> Option<String> {
    let mut found = node.attributes().filter(|it| {
        it.name()
            .is_some_and(|it| it.namespace.is_none() && it.local == name)
    });
    found.next().map(|it| it.string_value().into_owned())
}
