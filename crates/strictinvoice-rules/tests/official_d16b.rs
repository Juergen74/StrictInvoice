//! Compiles the CII D16B schema of the KoSIT XRechnung configuration and
//! compares its results with the schema step of the KoSIT validator, as the M12
//! baseline records it. Skipped with a message when no extracted configuration
//! is supplied. This crate must not read ZIP files, so it takes extracted
//! folders from disk.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use strictinvoice_rules::xsd::Schema;
use strictinvoice_xml::{Document, Limits};

/// The extracted configuration of 2026-08-31.
const CONFIGURATION: &str = "STRICTINVOICE_KOSIT_FOLDER";
/// The extracted XRechnung test suite of 2026-08-31.
const TESTSUITE: &str = "STRICTINVOICE_XRECHNUNG_TESTSUITE_FOLDER";
/// The extracted CEN CII release 1.3.16.
const CEN: &str = "STRICTINVOICE_CEN_CII_FOLDER";
/// The extracted ZUGFeRD 2.5.2 package.
const ZUGFERD: &str = "STRICTINVOICE_ZUGFERD_FOLDER";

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

fn folder(variable: &str) -> Result<PathBuf, String> {
    let path = std::env::var_os(variable)
        .map(PathBuf::from)
        .ok_or_else(|| format!("{CONFIGURATION} is set, but {variable} is not"))?;
    if path.is_dir() {
        Ok(path)
    } else {
        Err(format!("{variable} does not name a folder"))
    }
}

fn run(configuration: &Path) -> Result<String, String> {
    let testsuite = folder(TESTSUITE)?;
    let cen = folder(CEN)?;
    let zugferd = folder(ZUGFERD)?;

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
    let baseline = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/oracle-compare/baseline/kosit-xrechnung-2026-08-31.tsv");
    let baseline = fs::read_to_string(&baseline).map_err(|error| error.to_string())?;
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

    let zugferd_files: Vec<PathBuf> = files_below(&zugferd, "xml")?
        .into_iter()
        .filter(|path| path.to_string_lossy().contains("XRECHNUNG"))
        .collect();
    let mut compared = (0, 0);
    let mut differences = Vec::new();
    let mut base = None;
    for (label, valid) in &expected {
        let path = if let Some(rest) = label.strip_prefix("testsuite/") {
            testsuite.join(rest)
        } else if let Some(rest) = label.strip_prefix("cen/") {
            cen.join(rest)
        } else if let Some(name) = label.strip_prefix("zugferd/") {
            let found = zugferd_files.iter().find(|path| path.ends_with(name));
            found
                .cloned()
                .ok_or_else(|| format!("{label}: not in {ZUGFERD}"))?
        } else {
            continue;
        };
        let bytes = read(&path)?;
        if label == "testsuite/instances/standard/01.01a-INVOICE_uncefact.xml" {
            base = Some(String::from_utf8(bytes.clone()).map_err(|error| error.to_string())?);
        }
        compared.0 += 1;
        if let Some(difference) = compare(&schema, label, &bytes, *valid)? {
            differences.push(difference);
        }
    }
    let base = base.ok_or("the baseline has no test suite invoice 01.01a")?;
    for (name, text) in altered(&base)? {
        let label = format!("altered/{name}");
        let valid = expected
            .get(&label)
            .ok_or_else(|| format!("{label}: not in the baseline"))?;
        compared.1 += 1;
        if let Some(difference) = compare(&schema, &label, text.as_bytes(), *valid)? {
            differences.push(difference);
        }
    }
    let altered_labels = expected
        .keys()
        .filter(|label| label.starts_with("altered/"));
    if altered_labels.count() != compared.1 {
        return Err("the baseline has altered invoices that this test does not make".into());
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

const CIUS: &str = "urn:cen.eu:en16931:2017#compliant#urn:xeinkauf.de:kosit:xrechnung_3.0";
const EXTENSION: &str = "#conformant#urn:xeinkauf.de:kosit:extension:xrechnung_3.0";
const CVD: &str = "#compliant#urn:xeinkauf.de:kosit:xrechnung:cvd_0.9";
const EN16931: &str = "urn:cen.eu:en16931:2017";

/// The altered copies of `KositRun.java` for which KoSIT ran its schema step,
/// made with the same replacements.
fn altered(base: &str) -> Result<Vec<(&'static str, String)>, String> {
    let id = format!("<ram:ID>{CIUS}</ram:ID>");
    let with_id =
        |text: &str, guideline: &str| text.replace(&id, &format!("<ram:ID>{guideline}</ram:ID>"));
    let extension = format!("{CIUS}{EXTENSION}");
    let parameter = {
        let open = "<ram:GuidelineSpecifiedDocumentContextParameter>";
        let close = "</ram:GuidelineSpecifiedDocumentContextParameter>";
        let start = base.find(open).ok_or("no guideline parameter")?;
        let end = start
            + base[start..]
                .find(close)
                .ok_or("no guideline parameter end")?
            + close.len();
        let found = &base[start..end];
        let inner = found[open.len()..found.len() - close.len()].trim();
        if inner != id {
            return Err("the guideline parameter is not in the expected form".into());
        }
        found.to_owned()
    };
    let amount = {
        let start = "<ram:LineTotalAmount>";
        let at = base.find(start).ok_or("no line total amount")? + start.len();
        let point = at + base[at..].find('.').ok_or("no decimal point")?;
        format!("{},{}", &base[..point], &base[point + 1..])
    };
    let currency = base.replace(
        "<ram:InvoiceCurrencyCode>EUR</ram:InvoiceCurrencyCode>",
        "<ram:InvoiceCurrencyCode>ZZZ</ram:InvoiceCurrencyCode>",
    );
    let cases = vec![
        ("guideline-cius", base.to_owned()),
        ("guideline-extension", with_id(base, &extension)),
        ("guideline-cvd", with_id(base, &format!("{CIUS}{CVD}"))),
        ("guideline-en16931", with_id(base, EN16931)),
        (
            "guideline-cdata",
            with_id(base, &format!("<![CDATA[{CIUS}]]>")),
        ),
        (
            "guideline-character-reference",
            with_id(base, &CIUS.replace('#', "&#x23;")),
        ),
        (
            "guideline-two-unknown-then-cius",
            base.replace(
                &parameter,
                &format!(
                    "{}{parameter}",
                    parameter.replace(&format!("{CIUS}<"), "urn:example:not-a-guideline<")
                ),
            ),
        ),
        (
            "warning-test-indicator",
            base.replace(
                "<rsm:ExchangedDocumentContext>",
                "<rsm:ExchangedDocumentContext><ram:TestIndicator><udt:Indicator>true</udt:Indicator></ram:TestIndicator>",
            ),
        ),
        ("error-currency-code", currency.clone()),
        ("extension-error-currency-code", with_id(&currency, &extension)),
        (
            "xsd-unknown-element",
            base.replace("<ram:TypeCode>", "<ram:Unknown/><ram:TypeCode>"),
        ),
        (
            "xsd-unknown-attribute",
            base.replace("<ram:TypeCode>", "<ram:TypeCode unknown=\"1\">"),
        ),
        ("xsd-amount-with-comma", amount),
    ];
    for (name, text) in &cases {
        if *name != "guideline-cius" && text == base {
            return Err(format!("{name} changed nothing"));
        }
    }
    Ok(cases)
}

fn list(problems: &[strictinvoice_rules::Problem]) -> String {
    let list: Vec<_> = problems.iter().map(ToString::to_string).collect();
    list.join("\n")
}

fn files_below(folder: &Path, extension: &str) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    for path in entries(folder)? {
        if path.is_dir() {
            files.extend(files_below(&path, extension)?);
        } else if path.extension().is_some_and(|found| found == extension) {
            files.push(path);
        }
    }
    Ok(files)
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
