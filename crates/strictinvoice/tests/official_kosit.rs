//! Loads the KoSIT configuration with the CEN and XRechnung releases that it
//! names, and compares, for every invoice of the M12 baseline, the selected
//! scenario, the finding IDs with their levels and the acceptance with what
//! the KoSIT validator gave. Each difference must be a listed known one.
//!
//! It runs only if `STRICTINVOICE_KOSIT_FOLDER` names the extracted
//! configuration; it also needs the folders of the corpus module and
//! `STRICTINVOICE_XRECHNUNG_SCHEMATRON_FOLDER`. Nothing official is in the
//! repository.

#[path = "../../strictinvoice-rules/tests/corpus/mod.rs"]
mod corpus;

use std::collections::BTreeMap;
use std::process::ExitCode;

use strictinvoice::{
    FindingKind, GapReason, GapScope, LoadErrorKind, Severity, StrictInvoice, ValidationReport,
    ValidationStatus, VersionInfo,
};

const CONFIGURATION: &str = "STRICTINVOICE_KOSIT_FOLDER";
const XRECHNUNG: &str = "STRICTINVOICE_XRECHNUNG_SCHEMATRON_FOLDER";
const BASELINE: &str = "kosit-xrechnung-2026-08-31.tsv";
const INVOICES: usize = 84;
/// The ZIP files of the configuration, the CEN release and the XRechnung
/// release. Optional: the folders are what the comparison uses.
const ZIPS: [&str; 3] = [
    "STRICTINVOICE_KOSIT_CONFIGURATION",
    "STRICTINVOICE_CEN_CII",
    "STRICTINVOICE_XRECHNUNG_SCHEMATRON",
];
/// The profiles: the scenarios for CII invoices.
const PROFILES: usize = 4;

fn main() -> ExitCode {
    if std::env::var_os(CONFIGURATION).is_none() {
        println!("skipped official_kosit: {CONFIGURATION} is not set");
        return ExitCode::SUCCESS;
    }
    match run() {
        Ok(summary) => {
            println!("ok official_kosit: {summary}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("FAILED official_kosit: {error}");
            ExitCode::FAILURE
        }
    }
}

/// What the baseline says about one invoice.
#[derive(Debug, Default)]
struct Expected {
    sha256: String,
    matches: String,
    selected: String,
    accepted: bool,
    /// The API's recommendation: UNDEFINED for a processing error.
    recommendation: String,
    /// Code, level in the report and level after the overrides, by step.
    findings: BTreeMap<(String, String, String, String), usize>,
}

fn run() -> Result<String, String> {
    let configuration = corpus::folder(CONFIGURATION, CONFIGURATION)?;
    let cen = corpus::folder(CONFIGURATION, corpus::CEN)?;
    let xrechnung = corpus::folder(CONFIGURATION, XRECHNUNG)?;
    let invoices = corpus::Invoices::from_environment(CONFIGURATION)?;

    let validator = StrictInvoice::load_kosit(&configuration, &cen, &xrechnung)
        .map_err(|error| format!("cannot load: {error}"))?;
    let kosit = validator
        .package()
        .kosit()
        .ok_or("the provenance names no KoSIT sources")?;
    let versions = [
        (
            "configuration",
            kosit.configuration().version(),
            "2026-08-31",
        ),
        ("CEN", kosit.cen().version(), "1.3.16"),
        ("XRechnung", kosit.xrechnung().version(), "2.6.0"),
        (
            "XRechnung specification",
            kosit.xrechnung_specification(),
            "3.0.2",
        ),
    ];
    for (what, version, wanted) in versions {
        if value(version) != Some(wanted) {
            return Err(format!("the {what} version is {version:?}, not {wanted}"));
        }
    }
    let versions = "configuration 2026-08-31, CEN 1.3.16, XRechnung 2.6.0 (3.0.2)";
    if validator.profiles().len() != PROFILES {
        return Err(format!(
            "{} profiles, not {PROFILES}",
            validator.profiles().len()
        ));
    }
    for profile in validator.profiles() {
        if !profile.problems().is_empty() {
            let problems: Vec<String> =
                profile.problems().iter().map(ToString::to_string).collect();
            return Err(format!("{}: {}", profile.id(), problems.join("; ")));
        }
    }

    let zips = from_zips(&validator, &baseline_meta()?)?;

    // Another CEN release than the one named is refused.
    match StrictInvoice::load_kosit(&configuration, &xrechnung, &xrechnung) {
        Err(error) if error.kind() == LoadErrorKind::KositMismatch => {}
        Err(error) => return Err(format!("a wrong release gave another error: {error}")),
        Ok(_) => return Err("a wrong release was accepted".into()),
    }

    let baseline = corpus::baseline(BASELINE)?;
    let (names, expected) = parse(&baseline)?;
    if expected.len() != INVOICES {
        return Err(format!(
            "{} invoices in the baseline, not {INVOICES}",
            expected.len()
        ));
    }

    let mut equal = 0;
    let mut known = BTreeMap::<&str, usize>::new();
    let mut differences = Vec::new();
    for (label, wanted) in &expected {
        let xml = invoices.get(label)?;
        // The same bytes as KoSIT read, also for the altered copies.
        if strictinvoice_package::Sha256::of(&xml).to_string() != wanted.sha256 {
            return Err(format!("{label}: not the bytes of the baseline"));
        }
        let report = validator
            .validate_scenario(&xml)
            .map_err(|error| format!("{label}: {error}"))?;
        match compare(&report, wanted, &names) {
            Ok(None) => equal += 1,
            Ok(Some(reason)) => *known.entry(reason).or_default() += 1,
            Err(difference) => differences.push(format!("{label}: {difference}")),
        }
    }
    if !differences.is_empty() {
        return Err(format!(
            "{} invoices differ from KoSIT:\n{}",
            differences.len(),
            differences.join("\n")
        ));
    }
    let known: Vec<String> = known
        .iter()
        .map(|(reason, count)| format!("{count} {reason}"))
        .collect();
    Ok(format!(
        "loaded with {versions}; {zips}; {INVOICES} invoices: {equal} equal KoSIT in scenario, findings \
         and acceptance; known differences: {}",
        if known.is_empty() {
            "none".into()
        } else {
            known.join(", ")
        }
    ))
}

/// With the three ZIP files, if all are given: the same files, and the archive
/// hashes of the baseline.
fn from_zips(folders: &StrictInvoice, meta: &BTreeMap<String, String>) -> Result<String, String> {
    let zips: Vec<_> = ZIPS.iter().map(std::env::var_os).collect();
    let [Some(configuration), Some(cen), Some(xrechnung)] =
        <[_; 3]>::try_from(zips).unwrap_or_default()
    else {
        return Ok(format!(
            "not loaded from ZIP files: {} are not all set",
            ZIPS.join(", ")
        ));
    };
    let zipped = StrictInvoice::load_kosit(&configuration, &cen, &xrechnung)
        .map_err(|error| format!("cannot load the ZIP files: {error}"))?;
    let (Some(zipped), Some(folders)) = (zipped.package().kosit(), folders.package().kosit())
    else {
        return Err("no KoSIT provenance".into());
    };
    let pairs = [
        (
            "configuration",
            zipped.configuration(),
            folders.configuration(),
        ),
        ("cen-cii", zipped.cen(), folders.cen()),
        ("xrechnung", zipped.xrechnung(), folders.xrechnung()),
    ];
    for (name, zip, folder) in pairs {
        if zip.files_sha256() != folder.files_sha256()
            || value(zip.version()) != value(folder.version())
        {
            return Err(format!("{name}: the ZIP file and the folder differ"));
        }
        if let Some(wanted) = meta.get(name)
            && zip.archive_sha256() != Some(wanted.as_str())
        {
            return Err(format!("{name}: not the ZIP file of the baseline"));
        }
    }
    Ok("the ZIP files give the same files, versions and baseline hashes".into())
}

/// The version without the places it was found in, which differ for a ZIP
/// file and its folder.
fn value(version: &VersionInfo) -> Option<&str> {
    match version {
        VersionInfo::Known { value, .. } => Some(value),
        _ => None,
    }
}

fn baseline_meta() -> Result<BTreeMap<String, String>, String> {
    let baseline = corpus::baseline(BASELINE)?;
    let lines = baseline
        .lines()
        .filter_map(|line| line.strip_prefix("meta\t"));
    let pairs = lines.filter_map(|line| line.split_once('\t'));
    Ok(pairs
        .map(|(name, hash)| (name.to_owned(), hash.to_owned()))
        .collect())
}

/// The scenario names by position, and the invoices by label.
type Parsed = (BTreeMap<String, String>, BTreeMap<String, Expected>);

fn parse(baseline: &str) -> Result<Parsed, String> {
    let mut names = BTreeMap::new();
    let mut expected: BTreeMap<String, Expected> = BTreeMap::new();
    for line in baseline.lines().filter(|it| !it.starts_with('#')) {
        let fields: Vec<&str> = line.split('\t').collect();
        match fields.as_slice() {
            ["scenario", position, name, ..] => {
                names.insert((*position).to_owned(), (*name).to_owned());
            }
            [
                "invoice",
                label,
                sha256,
                _,
                matches,
                selected,
                _,
                _,
                _,
                _,
                assessment,
                recommendation,
            ] => {
                let entry = expected.entry((*label).to_owned()).or_default();
                entry.sha256 = (*sha256).to_owned();
                entry.matches = (*matches).to_owned();
                entry.selected = (*selected).to_owned();
                entry.accepted = *assessment == "accept";
                entry.recommendation = (*recommendation).to_owned();
            }
            ["finding", label, step, code, level, effective, count] => {
                let count: usize = count.parse().map_err(|_| format!("count {count}"))?;
                let key = (
                    (*step).to_owned(),
                    (*code).to_owned(),
                    (*level).to_owned(),
                    (*effective).to_owned(),
                );
                expected
                    .entry((*label).to_owned())
                    .or_default()
                    .findings
                    .insert(key, count);
            }
            ["meta", ..] | [""] => {}
            _ => return Err(format!("a line is not understood: {line}")),
        }
    }
    Ok((names, expected))
}

fn level(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        _ => "information",
    }
}

/// `None` if equal, or the known difference that explains it.
fn compare(
    report: &ValidationReport,
    wanted: &Expected,
    names: &BTreeMap<String, String>,
) -> Result<Option<&'static str>, String> {
    // The scenario: all matches, and the selected one.
    let selection = report.scenario();
    let matched = match selection {
        None => "not-well-formed".to_owned(),
        Some(selection) if selection.matched().is_empty() => "-".to_owned(),
        Some(selection) => {
            let positions: Vec<&str> = selection
                .matched()
                .iter()
                .map(|name| {
                    let found = names.iter().find(|(_, it)| *it == name);
                    found.map_or("?", |(position, _)| position.as_str())
                })
                .collect();
            positions.join(",")
        }
    };
    if matched != wanted.matches {
        return Err(format!("matches {matched}, KoSIT {}", wanted.matches));
    }
    if let Some(selection) = selection
        && (!selection.errors().is_empty() || !selection.undecided().is_empty())
    {
        return Err(format!(
            "match errors {:?}, undecided {:?}",
            selection.errors(),
            selection.undecided()
        ));
    }
    let selected = selection.and_then(|it| it.selected()).unwrap_or("-");
    if selected != wanted.selected {
        return Err(format!("selected {selected}, KoSIT {}", wanted.selected));
    }

    // The findings of the rules, with both levels.
    let mut found: BTreeMap<(String, String, String, String), usize> = BTreeMap::new();
    let mut xsd = 0;
    for finding in report.failures().iter().chain(report.warnings()) {
        let step = match finding.kind() {
            FindingKind::Xml => "val-xml".to_owned(),
            FindingKind::Xsd => {
                xsd += 1;
                continue;
            }
            FindingKind::Schematron => {
                let file = finding_file(finding).unwrap_or_default();
                if file.starts_with("cen/") {
                    "val-sch.1"
                } else {
                    "val-sch.2"
                }
                .to_owned()
            }
            // Selection failures are not KoSIT messages: the acceptance and
            // the scenario compare them.
            _ => continue,
        };
        let (code, original, effective) = if step == "val-xml" {
            // KoSIT names the parser's error; the step is what compares.
            ("not-well-formed".to_owned(), "error", "error")
        } else {
            (
                finding.rule_id().to_owned(),
                level(finding.original_severity()),
                level(finding.severity()),
            )
        };
        *found
            .entry((step, code, original.to_owned(), effective.to_owned()))
            .or_default() += 1;
    }
    let mut wanted_findings = wanted.findings.clone();
    let wanted_xsd: usize = wanted_findings
        .iter()
        .filter(|(key, _)| key.0 == "val-xsd")
        .map(|(_, count)| count)
        .sum();
    wanted_findings.retain(|key, _| key.0 != "val-xsd");
    // KoSIT names the parser's error; one finding of the XML step compares.
    let wanted_findings: BTreeMap<_, _> = wanted_findings
        .into_iter()
        .map(|(key, count)| match key.0.as_str() {
            "val-xml" => {
                let error = "error".to_owned();
                (
                    (
                        "val-xml".into(),
                        "not-well-formed".into(),
                        error.clone(),
                        error,
                    ),
                    1,
                )
            }
            _ => (key, count),
        })
        .collect();
    // K5: KoSIT drops the messages of a step that ends with a dynamic error,
    // and rejects. StrictInvoice makes the failing check a gap and keeps the
    // other results of the step.
    let dynamic: Vec<&str> = report
        .gaps()
        .iter()
        .filter(|gap| matches!(gap.reason(), GapReason::DynamicError(_)))
        .filter_map(|gap| match gap.scope() {
            GapScope::Check(check, _) => check.source().map(|it| it.file()),
            _ => None,
        })
        .collect();
    let undefined = wanted.recommendation == "UNDEFINED";
    if undefined && !dynamic.is_empty() {
        let step = |file: &str| {
            if file.starts_with("cen/") {
                "val-sch.1"
            } else {
                "val-sch.2"
            }
        };
        let stopped: Vec<&str> = dynamic.iter().map(|file| step(file)).collect();
        let kept: BTreeMap<_, _> = found
            .iter()
            .filter(|(key, _)| !stopped.contains(&key.0.as_str()))
            .map(|(key, count)| (key.clone(), *count))
            .collect();
        let silent = wanted_findings
            .keys()
            .all(|key| !stopped.contains(&key.0.as_str()));
        if kept != wanted_findings || !silent {
            return Err(format!("findings {found:?}, KoSIT {wanted_findings:?}"));
        }
        if report.status() == ValidationStatus::Valid {
            return Err("valid, but KoSIT rejects".into());
        }
        return Ok(Some(
            "dynamic error (K5): KoSIT drops the step's messages; StrictInvoice keeps them and \
             makes the check a gap",
        ));
    }
    if found != wanted_findings {
        return Err(format!("findings {found:?}, KoSIT {wanted_findings:?}"));
    }
    if (xsd == 0) != (wanted_xsd == 0) {
        return Err(format!("{xsd} schema findings, KoSIT {wanted_xsd}"));
    }

    // The acceptance: Valid is KoSIT's acceptance.
    let status = report.status();
    let accepted = status == ValidationStatus::Valid;
    if accepted != wanted.accepted || status == ValidationStatus::Incomplete {
        return Err(format!(
            "status {status:?}, KoSIT {}",
            if wanted.accepted { "accept" } else { "reject" }
        ));
    }
    if xsd > 0 {
        return Ok(Some(
            "schema finding IDs are StrictInvoice's, not Xerces codes",
        ));
    }
    Ok(None)
}

fn finding_file(finding: &strictinvoice::Finding) -> Option<String> {
    finding.source().map(|source| source.file().to_owned())
}
