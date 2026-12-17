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
    // Without the official files too.
    if let Err(error) = self_check() {
        eprintln!("FAILED official_kosit: {error}");
        return ExitCode::FAILURE;
    }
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
#[derive(Debug, Default, Clone)]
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
        match judge(label, &observe(&report, &names), wanted) {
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

/// A finding by KoSIT's step, its ID, and its level before and after the
/// overrides.
type Key = (String, String, String, String);

/// The one dynamic error that KoSIT and StrictInvoice treat differently
/// (claim K5): step, rule file, check ID and error code.
const K5: (&str, &str, &str, &str) = (
    "val-sch.1",
    "cen/schematron/EN16931-CII-validation.sch",
    "BR-01",
    "XPTY0004",
);

/// What StrictInvoice gave for one invoice, in the terms of the baseline.
#[derive(Debug, Clone, Default)]
struct Observed {
    matches: String,
    selected: String,
    /// The matches with an error or without an answer.
    match_problems: Vec<String>,
    findings: BTreeMap<Key, usize>,
    /// Schema findings: their IDs are StrictInvoice's.
    xsd: usize,
    /// Each dynamic error: step, main rule file, check ID and code.
    dynamic: Vec<(String, String, String, String)>,
    /// Every other gap.
    other_gaps: Vec<String>,
    status: Option<ValidationStatus>,
}

/// KoSIT's step for a rule file.
fn step(file: &str) -> &'static str {
    if file.starts_with("cen/") {
        "val-sch.1"
    } else {
        "val-sch.2"
    }
}

fn observe(report: &ValidationReport, names: &BTreeMap<String, String>) -> Observed {
    let mut observed = Observed {
        status: Some(report.status()),
        ..Observed::default()
    };
    let selection = report.scenario();
    observed.matches = match selection {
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
    if let Some(selection) = selection {
        let problems = selection.errors().iter().chain(selection.undecided());
        observed.match_problems = problems
            .map(|(name, why)| format!("{name}: {why}"))
            .collect();
    }
    observed.selected = selection
        .and_then(|it| it.selected())
        .unwrap_or("-")
        .to_owned();

    for finding in report.failures().iter().chain(report.warnings()) {
        let key = match finding.kind() {
            // KoSIT names the parser's error; one finding of the step compares.
            FindingKind::Xml => (
                "val-xml".to_owned(),
                "not-well-formed".to_owned(),
                "error".to_owned(),
                "error".to_owned(),
            ),
            FindingKind::Xsd => {
                observed.xsd += 1;
                continue;
            }
            FindingKind::Schematron => {
                let rule = finding.rule_id().to_owned();
                let file = finding.source().map_or("", |it| it.file());
                (
                    step(file).to_owned(),
                    rule,
                    level(finding.original_severity()).to_owned(),
                    level(finding.severity()).to_owned(),
                )
            }
            // Selection failures are not KoSIT messages: the scenario and the
            // acceptance compare them.
            _ => continue,
        };
        *observed.findings.entry(key).or_default() += 1;
    }
    for gap in report.gaps() {
        match (gap.scope(), gap.reason()) {
            (GapScope::Check(check, _), GapReason::DynamicError(error)) => {
                let file = check.rule().rule_file().to_owned();
                observed.dynamic.push((
                    step(&file).to_owned(),
                    file,
                    check.rule_id().to_owned(),
                    error.code().to_owned(),
                ));
            }
            // A stage that did not run after a failed XML or schema step,
            // as in KoSIT (K3, K4); the stages themselves are compared by the
            // findings and the acceptance.
            (GapScope::Stage(_), GapReason::NotExecuted(_)) => {}
            _ => observed.other_gaps.push(gap.to_string()),
        }
    }
    observed
}

/// `None` if equal, or the known difference that explains it.
fn judge(
    label: &str,
    observed: &Observed,
    wanted: &Expected,
) -> Result<Option<&'static str>, String> {
    if observed.matches != wanted.matches {
        return Err(format!(
            "matches {}, KoSIT {}",
            observed.matches, wanted.matches
        ));
    }
    if !observed.match_problems.is_empty() {
        return Err(format!("match problems {:?}", observed.match_problems));
    }
    if observed.selected != wanted.selected {
        return Err(format!(
            "selected {}, KoSIT {}",
            observed.selected, wanted.selected
        ));
    }

    let mut wanted_findings = wanted.findings.clone();
    let wanted_xsd = schema_count(label, &wanted_findings);
    wanted_findings.retain(|key, _| key.0 != "val-xsd");
    let wanted_findings: BTreeMap<Key, usize> = wanted_findings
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

    // The number of schema findings must be equal; only their IDs differ.
    if observed.xsd != wanted_xsd {
        return Err(format!(
            "{} schema findings, KoSIT {wanted_xsd}",
            observed.xsd
        ));
    }

    if !observed.dynamic.is_empty() {
        return k5(observed, wanted, &wanted_findings);
    }
    if observed.findings != wanted_findings {
        return Err(format!(
            "findings {:?}, KoSIT {wanted_findings:?}",
            observed.findings
        ));
    }

    // The acceptance: Valid is KoSIT's acceptance.
    let status = observed.status;
    let accepted = status == Some(ValidationStatus::Valid);
    if accepted != wanted.accepted
        || status == Some(ValidationStatus::Incomplete)
        || !observed.other_gaps.is_empty()
    {
        return Err(format!(
            "status {status:?} with gaps {:?}, KoSIT {}",
            observed.other_gaps,
            if wanted.accepted { "accept" } else { "reject" }
        ));
    }
    if observed.xsd > 0 {
        return Ok(Some(
            "schema finding IDs are StrictInvoice's, not Xerces codes",
        ));
    }
    Ok(None)
}

/// Schema messages: code and count.
type Messages = [(&'static str, usize)];

/// The one invoice where Xerces reports one invalid value twice: once as a
/// datatype error and once more for the element's content. StrictInvoice
/// reports that value once. Observed only here, and accepted only here.
const REPEATED_VALUE: &str = "altered/xsd-amount-with-comma";

/// KoSIT's schema messages for [`REPEATED_VALUE`], exactly: code and count.
const REPEATED_MESSAGES: [(&str, usize); 2] =
    [("cvc-complex-type.2.2", 1), ("cvc-datatype-valid.1.2.1", 1)];

/// The number of KoSIT's schema findings that StrictInvoice must give: every
/// message counts, except that the two messages of [`REPEATED_VALUE`] count
/// as one, and only if they are exactly those two, at error level, with no
/// other schema message.
fn schema_count(label: &str, findings: &BTreeMap<Key, usize>) -> usize {
    let schema: Vec<(&Key, usize)> = findings
        .iter()
        .filter(|(key, _)| key.0 == "val-xsd")
        .map(|(key, count)| (key, *count))
        .collect();
    let all = schema.iter().map(|(_, count)| count).sum();
    let exact = schema.len() == REPEATED_MESSAGES.len()
        && schema
            .iter()
            .zip(REPEATED_MESSAGES)
            .all(|((key, count), (code, wanted))| {
                key.1 == code && key.2 == "error" && key.3 == "error" && *count == wanted
            });
    if label == REPEATED_VALUE && exact {
        1
    } else {
        all
    }
}

/// K5: KoSIT drops all messages of the CEN step when BR-01 raises XPTY0004, and
/// rejects with UNDEFINED. StrictInvoice makes that one check a gap and keeps
/// the step's other results. Only exactly this case is accepted: any other or
/// further dynamic error fails the comparison.
fn k5(
    observed: &Observed,
    wanted: &Expected,
    wanted_findings: &BTreeMap<Key, usize>,
) -> Result<Option<&'static str>, String> {
    let (step, file, id, code) = K5;
    let expected = [(
        step.to_owned(),
        file.to_owned(),
        id.to_owned(),
        code.to_owned(),
    )];
    if observed.dynamic != expected {
        return Err(format!(
            "dynamic errors {:?}, only {expected:?} is known",
            observed.dynamic
        ));
    }
    if wanted.recommendation != "UNDEFINED" || wanted.accepted {
        return Err(format!(
            "a dynamic error where KoSIT gives {} and {}",
            wanted.recommendation,
            if wanted.accepted { "accept" } else { "reject" }
        ));
    }
    if !observed.other_gaps.is_empty() {
        return Err(format!("further gaps {:?}", observed.other_gaps));
    }
    // KoSIT has no message of the stopped step; every other step is equal.
    if wanted_findings.keys().any(|key| key.0 == step) {
        return Err(format!("KoSIT has messages of {step}"));
    }
    let kept: BTreeMap<Key, usize> = observed
        .findings
        .iter()
        .filter(|(key, _)| key.0 != step)
        .map(|(key, count)| (key.clone(), *count))
        .collect();
    if &kept != wanted_findings {
        return Err(format!(
            "findings {:?}, KoSIT {wanted_findings:?}",
            observed.findings
        ));
    }
    if observed.status == Some(ValidationStatus::Valid) {
        return Err("valid, but KoSIT rejects".into());
    }
    Ok(Some(
        "dynamic error (K5): KoSIT drops the CEN step's messages; StrictInvoice makes BR-01 a gap \
         and keeps the others",
    ))
}

/// The comparison itself must catch what it is meant to: checked on cases
/// made from the K5 invoice and a schema invoice, without the official files.
fn self_check() -> Result<(), String> {
    let finding = |step: &str, id: &str| (step.into(), id.into(), "error".into(), "error".into());
    let information = (
        "val-sch.2".to_owned(),
        "BR-DE-TMP-32".to_owned(),
        "information".to_owned(),
        "information".to_owned(),
    );
    let k5_wanted = Expected {
        matches: "6".into(),
        selected: "EN16931 XRechnung (CII)".into(),
        recommendation: "UNDEFINED".into(),
        findings: BTreeMap::from([(information.clone(), 1)]),
        ..Expected::default()
    };
    let (step, file, id, code) = K5;
    let k5_observed = Observed {
        matches: "6".into(),
        selected: "EN16931 XRechnung (CII)".into(),
        findings: BTreeMap::from([
            (finding("val-sch.1", "CII-SR-009"), 1),
            (finding("val-sch.1", "CII-SR-010"), 1),
            (information, 1),
        ]),
        dynamic: vec![(step.into(), file.into(), id.into(), code.into())],
        status: Some(ValidationStatus::Invalid),
        ..Observed::default()
    };
    if judge(
        "altered/guideline-two-unknown-then-cius",
        &k5_observed,
        &k5_wanted,
    )
    .is_err()
    {
        return Err("self-check: the known K5 case is not accepted".into());
    }
    let xrechnung = "xrechnung/schematron/cii/XRechnung-CII-validation.sch";
    let mut refused: Vec<(&str, Observed)> = Vec::new();
    let mut more = k5_observed.clone();
    more.dynamic
        .push((step.into(), file.into(), "BR-CO-10".into(), code.into()));
    refused.push(("a second dynamic error in the CEN step", more));
    let mut other = k5_observed.clone();
    other.dynamic.push((
        "val-sch.2".into(),
        xrechnung.into(),
        "BR-DE-1".into(),
        code.into(),
    ));
    refused.push(("a dynamic error in the XRechnung step", other));
    let mut code_changed = k5_observed.clone();
    code_changed.dynamic[0].3 = "FORG0001".into();
    refused.push(("another error code", code_changed));
    let mut check = k5_observed.clone();
    check.dynamic[0].2 = "BR-02".into();
    refused.push(("another check", check));
    let mut gap = k5_observed.clone();
    gap.other_gaps.push("a placement gap".into());
    refused.push(("a further gap", gap));
    let mut lost = k5_observed.clone();
    lost.findings.clear();
    refused.push(("a lost finding of the XRechnung step", lost));
    for (case, observed) in refused {
        if judge(
            "altered/guideline-two-unknown-then-cius",
            &observed,
            &k5_wanted,
        )
        .is_ok()
        {
            return Err(format!("self-check: {case} is hidden by the K5 exception"));
        }
    }
    let mut not_undefined = k5_wanted.clone();
    not_undefined.recommendation = "REJECT".into();
    if judge(
        "altered/guideline-two-unknown-then-cius",
        &k5_observed,
        &not_undefined,
    )
    .is_ok()
    {
        return Err("self-check: K5 is accepted where KoSIT did not stop".into());
    }

    // Schema findings: the same count, or a failure.
    let schema_key = (
        "val-xsd".to_owned(),
        "cvc-x".to_owned(),
        "error".to_owned(),
        "error".to_owned(),
    );
    let schema_wanted = Expected {
        matches: "6".into(),
        selected: "EN16931 XRechnung (CII)".into(),
        recommendation: "REJECT".into(),
        findings: BTreeMap::from([(schema_key, 2)]),
        ..Expected::default()
    };
    let schema = |count| Observed {
        matches: "6".into(),
        selected: "EN16931 XRechnung (CII)".into(),
        xsd: count,
        status: Some(ValidationStatus::Invalid),
        ..Observed::default()
    };
    // The one repeated value: Xerces reports it twice, StrictInvoice once.
    let messages = |codes: &[(&str, usize)]| -> BTreeMap<Key, usize> {
        codes
            .iter()
            .map(|(code, count)| {
                let key = (
                    "val-xsd".into(),
                    (*code).into(),
                    "error".into(),
                    "error".into(),
                );
                (key, *count)
            })
            .collect()
    };
    let with = |codes: &[(&str, usize)]| Expected {
        findings: messages(codes),
        ..schema_wanted.clone()
    };
    let pair = with(&[("cvc-datatype-valid.1.2.1", 1), ("cvc-complex-type.2.2", 1)]);
    if judge(REPEATED_VALUE, &schema(1), &pair).is_err() {
        return Err("self-check: the repeated value is not one finding".into());
    }
    if judge(REPEATED_VALUE, &schema(2), &pair).is_ok() {
        return Err("self-check: two findings equal the one repeated value".into());
    }
    // The same two messages elsewhere are two findings.
    let other = "altered/xsd-unknown-element";
    if judge(other, &schema(1), &pair).is_ok() || judge(other, &schema(2), &pair).is_err() {
        return Err("self-check: the exception applies to another invoice".into());
    }
    // Unrelated messages whose totals would have paired up are each counted,
    // as is anything beyond the exact two messages.
    let unrelated: [(&str, &Messages, usize); 5] = [
        (
            "another datatype code",
            &[("cvc-datatype-valid.1.2.3", 1), ("cvc-complex-type.2.2", 1)],
            2,
        ),
        (
            "another repeat code",
            &[("cvc-datatype-valid.1.2.1", 1), ("cvc-type.3.1.3", 1)],
            2,
        ),
        (
            "two values and two repeats",
            &[("cvc-datatype-valid.1.2.1", 2), ("cvc-complex-type.2.2", 2)],
            4,
        ),
        (
            "a further message",
            &[
                ("cvc-datatype-valid.1.2.1", 1),
                ("cvc-complex-type.2.2", 1),
                ("cvc-complex-type.2.4.a", 1),
            ],
            3,
        ),
        ("a repeat alone", &[("cvc-complex-type.2.2", 1)], 1),
    ];
    for (case, codes, count) in unrelated {
        let wanted = with(codes);
        if judge(REPEATED_VALUE, &schema(count), &wanted).is_err()
            || judge(REPEATED_VALUE, &schema(count - 1), &wanted).is_ok()
        {
            return Err(format!(
                "self-check: {case} is not counted message by message"
            ));
        }
    }
    if judge("altered/xsd-unknown-element", &schema(2), &schema_wanted).is_err() {
        return Err("self-check: an equal count of schema findings is not accepted".into());
    }
    for count in [1, 3] {
        if judge(
            "altered/xsd-unknown-element",
            &schema(count),
            &schema_wanted,
        )
        .is_ok()
        {
            return Err(format!(
                "self-check: {count} schema findings equal KoSIT's 2"
            ));
        }
    }
    Ok(())
}
