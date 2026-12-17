//! Compiles the CII D16B schema of the KoSIT XRechnung configuration and
//! compares its results with the schema step of the KoSIT validator, as the M12
//! baseline records it. Skipped with a message when no extracted configuration
//! is supplied. This crate must not read ZIP files, so it takes extracted
//! folders from disk.

mod corpus;

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

use strictinvoice_rules::xsd::Schema;
use strictinvoice_xml::{Document, Limits};

use corpus::{Invoices, entries, list, read};

/// The extracted configuration of 2026-08-31.
const CONFIGURATION: &str = "STRICTINVOICE_KOSIT_FOLDER";

const SCHEMA_FOLDER: &str = "resources/cii/16b/xsd";
/// Official invoices for which KoSIT ran its schema step, and altered copies
/// that this test makes in the same way as `KositRun.java`.
const OFFICIAL: usize = 56;
const ALTERED: usize = 13;

fn main() -> ExitCode {
    let Some(configuration) = std::env::var_os(CONFIGURATION) else {
        println!("SKIPPED official_d16b: {CONFIGURATION} is not set");
        return ExitCode::SUCCESS;
    };
    match run(Path::new(&configuration)) {
        Ok(message) => {
            println!("ok official_d16b: {message}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("FAILED official_d16b: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(configuration: &Path) -> Result<String, String> {
    let invoices = Invoices::from_environment(CONFIGURATION)?;

    let mut files = BTreeMap::new();
    for path in entries(&configuration.join(SCHEMA_FOLDER))? {
        if path.extension().is_some_and(|found| found == "xsd") {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            files.insert(name.into_owned(), read(&path)?);
        }
    }
    if files.len() != 4 {
        return Err(format!("{} schema files, not 4", files.len()));
    }
    let schema = match Schema::compile(&files) {
        Ok(schema) if schema.problems().is_empty() => schema,
        Ok(schema) => return Err(list(schema.problems())),
        Err(problems) => return Err(list(&problems)),
    };

    // label -> whether KoSIT's schema step found the invoice valid.
    let baseline = corpus::baseline("kosit-xrechnung-2026-08-31.tsv")?;
    let mut expected = BTreeMap::new();
    for line in baseline
        .lines()
        .filter(|line| line.starts_with("invoice\t"))
    {
        let fields: Vec<&str> = line.split('\t').collect();
        let (Some(label), Some(steps)) = (fields.get(1), fields.get(6)) else {
            return Err(format!("malformed baseline line: {line}"));
        };
        for step in steps.split(',') {
            if let Some(valid) = step.strip_prefix("val-xsd=") {
                expected.insert((*label).to_owned(), valid == "true");
            }
        }
    }

    let mut compared = (0, 0);
    let mut differences = Vec::new();
    for (label, valid) in &expected {
        let bytes = invoices.get(label)?;
        if label.starts_with("altered/") {
            compared.1 += 1;
        } else {
            compared.0 += 1;
        }
        if let Some(difference) = compare(&schema, label, &bytes, *valid)? {
            differences.push(difference);
        }
    }
    for label in invoices.altered_labels() {
        if !expected.contains_key(label) {
            return Err(format!("{label}: not in the baseline"));
        }
    }
    if compared != (OFFICIAL, ALTERED) {
        return Err(format!(
            "compared {compared:?} official and altered invoices, not {:?}",
            (OFFICIAL, ALTERED)
        ));
    }
    if !differences.is_empty() {
        return Err(differences.join("\n"));
    }
    Ok(format!(
        "the D16B schema compiles without problems; {OFFICIAL} official and {ALTERED} altered invoices equal KoSIT's schema step, with no undecided node"
    ))
}

/// A difference from KoSIT, if there is one, and any undecided node. A valid
/// result needs a complete decision; an invalid one needs a violation. Either
/// way no node may stay undecided.
fn compare(
    schema: &Schema,
    label: &str,
    bytes: &[u8],
    valid: bool,
) -> Result<Option<String>, String> {
    let document =
        Document::parse(bytes, &Limits::default()).map_err(|error| format!("{label}: {error}"))?;
    let outcome = schema.validate(&document);
    let own = if outcome.is_valid() {
        "valid"
    } else if !outcome.violations.is_empty() {
        "invalid"
    } else {
        "undecided"
    };
    let kosit = if valid { "valid" } else { "invalid" };
    let mut differences = Vec::new();
    if own != kosit {
        differences.push(format!("{label}: KoSIT {kosit}, StrictInvoice {own}"));
    }
    // Independent of the comparison: every node must be decided, also in an
    // invoice that is invalid. An undecided node means the schema check is
    // incomplete, whatever the aggregate says.
    if outcome.undecided_count != 0 {
        let nodes: Vec<String> = outcome
            .undecided
            .iter()
            .map(|(node, reason)| {
                let name = node.name().map_or("?", |name| name.local);
                format!("{name} at {} ({reason:?})", node.position())
            })
            .collect();
        differences.push(format!(
            "{label}: {} undecided nodes: {}",
            outcome.undecided_count,
            nodes.join(", ")
        ));
    }
    Ok((!differences.is_empty()).then(|| differences.join("\n")))
}
