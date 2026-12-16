//! Compares StrictInvoice with the official process for the EN 16931 profile:
//! the examples, and copies of them with one change each. Skipped with a message
//! when no package is supplied.
#![allow(clippy::panic, clippy::expect_used)]

use std::collections::BTreeMap;
use std::process::ExitCode;

use oracle_compare::{PACKAGE_VARIABLE, Setup};
use strictinvoice::{
    Availability, Finding, GapReason, NotExecutedReason, ProfileId, StageOutcome, StrictInvoice,
    ValidationReport, ValidationStatus,
};

/// EN 16931 examples in ZUGFeRD 2.5.2.
const EXAMPLES: usize = 25;

fn main() -> ExitCode {
    let setup = match Setup::from_environment() {
        Ok(Some(setup)) => setup,
        Ok(None) => {
            println!("SKIPPED end_to_end: {PACKAGE_VARIABLE} is not set");
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("FAILED end_to_end: {error}");
            return ExitCode::FAILURE;
        }
    };
    let validator = StrictInvoice::load_package(setup.package()).expect("the package");
    let profile = validator.profile(&ProfileId::EN16931).expect("EN 16931");
    assert_eq!(profile.availability(), Availability::Ready);
    assert!(profile.is_identified());

    let official = setup.run_altered().expect("the official results");
    let mut originals = Vec::new();
    let mut copies = Vec::new();
    for line in official.lines() {
        match line.split('\t').collect::<Vec<_>>().as_slice() {
            ["meta" | "source", ..] => {}
            ["original", xml] => originals.push(bytes(xml)),
            fields if fields.len() == 10 => copies.push((originals.len() - 1, fields.to_vec())),
            fields => panic!("{} fields: {line:.200}", fields.len()),
        }
    }
    assert_eq!(originals.len(), EXAMPLES);

    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let different: Vec<String> = std::thread::scope(|scope| {
        let (validator, originals, copies) = (&validator, &originals, &copies);
        let threads: Vec<_> = (0..threads)
            .map(|first| {
                scope.spawn(move || {
                    let copies = copies.iter().skip(first).step_by(threads);
                    let results = copies.map(|(original, fields)| {
                        let found = validate(validator, &originals[*original], fields);
                        found.map_err(|reason| format!("{}: {reason}", fields[0]))
                    });
                    results.filter_map(Result::err).collect::<Vec<_>>()
                })
            })
            .collect();
        let results = threads.into_iter().map(|it| it.join().expect("a result"));
        results.flatten().collect()
    });
    if !different.is_empty() {
        eprintln!("FAILED end_to_end: {} differences", different.len());
        different.iter().take(50).for_each(|it| eprintln!("{it}"));
        return ExitCode::FAILURE;
    }

    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, fields) in &copies {
        let has_findings = !fields[5].is_empty() || !fields[6].is_empty();
        *counts.entry(fields[1]).or_default() += 1;
        *counts.entry("with rule findings").or_default() += usize::from(has_findings);
    }
    for outcome in [
        "xsd-valid",
        "xsd-invalid",
        "not-well-formed",
        "with rule findings",
    ] {
        assert!(counts.get(outcome).is_some_and(|it| *it > 0), "{counts:?}");
    }
    println!(
        "ok end_to_end: {} results are equal: {counts:?}",
        copies.len()
    );
    ExitCode::SUCCESS
}

/// Makes the altered copy of one line, and compares the results.
fn validate(validator: &StrictInvoice, original: &[u8], fields: &[&str]) -> Result<(), String> {
    let (start, end) = (number(fields[7]), original.len() - number(fields[9]));
    let xml = [&original[..start], &bytes(fields[8]), &original[end..]].concat();
    let report = validator.validate(&xml, &ProfileId::EN16931);
    let report = report.map_err(|error| error.to_string())?;
    if fields[0].ends_with(" as it is") {
        same(&ValidationStatus::Valid, &report.status())?;
    }
    compare(&report, fields[1], &fields[2..7])
}

/// Says what is different. `official` has the distinct rules, firings, check
/// instances, errors and warnings.
fn compare(report: &ValidationReport, outcome: &str, official: &[&str]) -> Result<(), String> {
    let stages = report.stages();
    let stages = [stages.xml(), stages.xsd(), stages.schematron()];
    let (ok, failed) = (StageOutcome::Succeeded, StageOutcome::Failed);
    let skipped = StageOutcome::NotExecuted;
    let (status, expected) = match outcome {
        "not-well-formed" => {
            let skipped = skipped(NotExecutedReason::XmlNotParsed);
            (ValidationStatus::Invalid, [failed, skipped, skipped])
        }
        "xsd-invalid" => {
            let skipped = skipped(NotExecutedReason::XsdFailed);
            (ValidationStatus::Invalid, [ok, failed, skipped])
        }
        "xsd-valid" if official[3].is_empty() => (ValidationStatus::Valid, [ok; 3]),
        "xsd-valid" => (ValidationStatus::Invalid, [ok, ok, failed]),
        // Saxon stopped at an error. Only the category is compared, not the code
        // or the place.
        "error" => {
            let mut gaps = report.gaps().iter().map(|gap| gap.reason());
            let has_error = gaps.any(|it| matches!(it, GapReason::DynamicError(_)));
            return if has_error && report.status() != ValidationStatus::Valid {
                Ok(())
            } else {
                Err(format!("{:?} without such an error", report.status()))
            };
        }
        other => return Err(format!("the outcome {other} is unknown")),
    };
    same(&status, &report.status())?;
    same(&expected, &stages)?;
    same(&(outcome == "xsd-valid"), &report.is_complete())?;
    if outcome != "xsd-valid" {
        return Ok(());
    }
    let accounting = report.accounting();
    let rules = accounting.rules().iter();
    let distinct = rules.filter(|rule| rule.placements().fired() > 0).count();
    let checks = accounting.checks();
    let counts = [
        distinct,
        accounting.placements().fired(),
        checks.passed() + checks.failed() + checks.gap(),
    ];
    same(&[0, 1, 2].map(|field| number(official[field])), &counts)?;
    same(&sorted(official[3]), &places(report.failures()))?;
    same(&sorted(official[4]), &places(report.warnings()))
}

fn same<T: PartialEq + std::fmt::Debug>(official: &T, own: &T) -> Result<(), String> {
    if official == own {
        return Ok(());
    }
    Err(format!("official {official:?}, StrictInvoice {own:?}"))
}

fn sorted(findings: &str) -> Vec<String> {
    let mut findings: Vec<_> = findings.split_terminator('|').map(str::to_owned).collect();
    findings.sort();
    findings
}

/// ID and path, written like the official process does it.
fn places(findings: &[Finding]) -> Vec<String> {
    let findings = findings.iter().map(|finding| {
        let id = match finding.rule_id_is_generated() {
            true => "",
            false => finding.rule_id(),
        };
        let path = finding.location().path().expect("a path");
        let steps = path.split("/Q{").skip(1).map(|step| {
            let (namespace, rest) = step.split_once('}').expect("a namespace");
            let (name, number) = rest.split_once('[').expect("a number");
            format!("/*:{name}[namespace-uri()='{namespace}'][{number}")
        });
        format!("{id} {}", steps.collect::<String>())
    });
    let mut findings: Vec<_> = findings.collect();
    findings.sort();
    findings
}

fn number(text: &str) -> usize {
    text.parse().expect("a number")
}

fn bytes(digits: &str) -> Vec<u8> {
    let pairs = (0..digits.len()).step_by(2);
    let byte = |at| u8::from_str_radix(&digits[at..at + 2], 16).expect("two digits");
    pairs.map(byte).collect()
}
