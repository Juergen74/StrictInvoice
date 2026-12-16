//! Runs the official rules on the official examples and compares with the
//! recorded results of the official process. Skipped with a message when no
//! extracted package is supplied. This crate must not read ZIP files, so it
//! takes the folder from disk.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use strictinvoice_rules::schematron::{Outcome, Schematron, Severity};
use strictinvoice_xml::{Document, Limits};

const VARIABLE: &str = "STRICTINVOICE_ZUGFERD_FOLDER";
const BASELINE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tools/oracle-compare/baseline/zugferd-2.5.2.tsv"
);
/// In the order of the folders, each of which begins with its number.
const PROFILES: [&str; 5] = ["MINIMUM", "BASIC WL", "BASIC", "EN 16931", "EXTENDED"];
const STEPS: u64 = 500_000_000;

fn main() -> ExitCode {
    let Some(folder) = std::env::var_os(VARIABLE) else {
        println!("SKIPPED official_rules: {VARIABLE} is not set");
        return ExitCode::SUCCESS;
    };
    match run(Path::new(&folder)) {
        Ok((examples, checks)) => {
            println!("ok official_rules: {examples} examples, {checks} checks equal the baseline");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("FAILED official_rules: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(folder: &Path) -> Result<(usize, usize), String> {
    let mut profiles = BTreeMap::new();
    for (number, profile) in PROFILES.iter().enumerate() {
        profiles.insert(*profile, compile(&folder.join("Schema"), number)?);
    }
    let baseline = fs::read_to_string(BASELINE).map_err(|error| error.to_string())?;
    let mut examples = 0;
    let mut checks = 0;
    for line in baseline.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        match fields.as_slice() {
            ["source", profile, patterns, rules, asserts, reports, _] => {
                let schematron = profiles.get(profile).ok_or("unknown profile")?;
                let found = source_counts(schematron);
                let expected = [patterns, rules, asserts, reports].map(|it| (*it).to_owned());
                if found != expected {
                    return Err(format!("{profile}: {found:?}, not {expected:?}"));
                }
            }
            ["example", profile, path, _, _, expected @ ..] => {
                let schematron = profiles.get(profile).ok_or("unknown profile")?;
                let bytes = read(&folder.join(path))?;
                let document = Document::parse(&bytes, &Limits::default())
                    .map_err(|error| format!("{path}: {error}"))?;
                let outcome = schematron.run(&document, STEPS);
                let found = result(&outcome);
                if found != expected || !outcome.is_valid() {
                    return Err(format!("{path}: {found:?}, not {expected:?}"));
                }
                examples += 1;
                checks += check_count(&outcome);
            }
            _ => {}
        }
    }
    if examples != 57 {
        return Err(format!("{examples} examples, not 57"));
    }
    Ok((examples, checks))
}

fn compile(folder: &Path, number: usize) -> Result<Schematron, String> {
    let mut folders = entries(folder)?.into_iter();
    let folder = folders.find(|path| name(path).starts_with(&number.to_string()));
    let folder = folder.ok_or("a folder is missing")?;
    let mut files = BTreeMap::new();
    for path in entries(&folder)? {
        if path.is_file() {
            files.insert(name(&path), read(&path)?);
        }
    }
    let rules = files.keys().find(|name| name.ends_with(".sch"));
    let rules = rules.ok_or("a rule file is missing")?.clone();
    let compiled = Schematron::compile(&rules, &files);
    let problems = match &compiled {
        Ok(schematron) => schematron.problems(),
        Err(problems) => problems,
    };
    if !problems.is_empty() {
        let problems: Vec<_> = problems.iter().map(ToString::to_string).collect();
        return Err(problems.join("\n"));
    }
    match compiled {
        Ok(schematron) if schematron.guidelines().is_empty() => {
            Err(format!("{rules}: no guideline identifier"))
        }
        Ok(schematron) => Ok(schematron),
        Err(_) => Err(format!("{rules}: not compiled")),
    }
}

/// Patterns, rules, asserts and reports. Only reports have no ID.
fn source_counts(schematron: &Schematron) -> [String; 4] {
    let rules = schematron.rules();
    let patterns: BTreeSet<_> = rules.iter().map(|rule| rule.pattern).collect();
    let checks = || rules.iter().flat_map(|rule| &rule.checks);
    let reports = checks().filter(|check| check.id_is_generated).count();
    let counts = [
        patterns.len(),
        rules.len(),
        checks().count() - reports,
        reports,
    ];
    counts.map(|count| count.to_string())
}

/// The last columns of the baseline: distinct rules fired, firings, checks,
/// failed errors, failed warnings and failed reports.
fn result(outcome: &Outcome<'_>) -> Vec<String> {
    let fired = outcome.placements.iter().map(|it| it.fired);
    let failed = |severity| {
        let failures = outcome.failures.iter().map(|it| it.check);
        let failures = failures.filter(|it| it.severity == severity && !it.id_is_generated);
        let ids: BTreeSet<_> = failures.map(|it| it.id.as_str()).collect();
        let ids: Vec<_> = ids.into_iter().collect();
        if ids.is_empty() {
            "-".to_owned()
        } else {
            ids.join(",")
        }
    };
    let reports = outcome
        .failures
        .iter()
        .filter(|it| it.check.id_is_generated);
    vec![
        fired.clone().filter(|count| *count > 0).count().to_string(),
        fired.sum::<usize>().to_string(),
        check_count(outcome).to_string(),
        failed(Severity::Error),
        failed(Severity::Warning),
        reports.count().to_string(),
    ]
}

fn check_count(outcome: &Outcome<'_>) -> usize {
    let checks = outcome.checks.iter();
    checks.map(|it| it.passed + it.failed + it.gaps).sum()
}

fn name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|error| format!("{}: {error}", path.display()))
}

fn entries(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let read = || -> std::io::Result<Vec<PathBuf>> {
        fs::read_dir(folder)?
            .map(|entry| Ok(entry?.path()))
            .collect()
    };
    read().map_err(|error| format!("{}: {error}", folder.display()))
}
