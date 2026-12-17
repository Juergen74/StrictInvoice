//! Reference results of the KoSIT validator with the XRechnung configuration.
//!
//! Development tooling only. The validator runs in Java as a comparison oracle
//! and is never part of StrictInvoice. All official files are supplied locally;
//! the recorded baseline holds only names, hashes, codes, levels and counts.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{JAVA_VARIABLE, PACKAGE_VARIABLE};

/// Path of the KoSIT validator 1.6.3 standalone JAR. Without it, the check is skipped.
pub const VALIDATOR_VARIABLE: &str = "STRICTINVOICE_KOSIT_VALIDATOR";
/// Path of the ZIP of the KoSIT XRechnung configuration.
pub const CONFIGURATION_VARIABLE: &str = "STRICTINVOICE_KOSIT_CONFIGURATION";
/// Path of the ZIP of the XRechnung test suite.
pub const TESTSUITE_VARIABLE: &str = "STRICTINVOICE_XRECHNUNG_TESTSUITE";
/// Path of the ZIP of the CEN CII release that the configuration uses.
pub const CEN_VARIABLE: &str = "STRICTINVOICE_CEN_CII";

/// CII instances in the XRechnung test suite of 2026-08-31.
pub const TESTSUITE_INVOICES: usize = 41;

/// Where the official files and programs are.
#[derive(Debug)]
pub struct KositSetup {
    files: [PathBuf; 5],
    java: OsString,
}

impl KositSetup {
    /// Reads the environment. `Ok(None)` means that no validator was supplied.
    /// A validator without the other files is an error, not a skip.
    pub fn from_environment() -> Result<Option<Self>, String> {
        let Some(validator) = std::env::var_os(VALIDATOR_VARIABLE) else {
            return Ok(None);
        };
        let mut files = Vec::new();
        for (variable, value) in [
            (VALIDATOR_VARIABLE, Some(validator)),
            (
                CONFIGURATION_VARIABLE,
                std::env::var_os(CONFIGURATION_VARIABLE),
            ),
            (TESTSUITE_VARIABLE, std::env::var_os(TESTSUITE_VARIABLE)),
            (CEN_VARIABLE, std::env::var_os(CEN_VARIABLE)),
            (PACKAGE_VARIABLE, std::env::var_os(PACKAGE_VARIABLE)),
        ] {
            let path = value
                .map(PathBuf::from)
                .ok_or_else(|| format!("{VALIDATOR_VARIABLE} is set, but {variable} is not"))?;
            if !path.is_file() {
                return Err(format!("{variable} does not name a file"));
            }
            files.push(path);
        }
        let files: [PathBuf; 5] = files
            .try_into()
            .map_err(|_| "five files are needed".to_owned())?;
        let java = std::env::var_os(JAVA_VARIABLE).unwrap_or_else(|| "java".into());
        Ok(Some(Self { files, java }))
    }

    /// Runs the validator and returns its result lines. With `reports`, the
    /// complete reports are also written to that local folder, for inspection.
    pub fn run(&self, reports: Option<&Path>) -> Result<String, String> {
        let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("java/KositRun.java");
        let mut command = Command::new(&self.java);
        command
            .arg("-cp")
            .arg(&self.files[0])
            .arg(program)
            .args(&self.files);
        if let Some(folder) = reports {
            command.arg(folder);
        }
        let output = command
            .output()
            .map_err(|error| format!("cannot run Java: {error}"))?;
        if !output.status.success() {
            let messages = String::from_utf8_lossy(&output.stderr);
            let lines: Vec<_> = messages.lines().collect();
            let last = lines
                .get(lines.len().saturating_sub(30)..)
                .unwrap_or_default();
            return Err(format!(
                "the KoSIT validator failed to run:\n{}",
                last.join("\n")
            ));
        }
        String::from_utf8(output.stdout).map_err(|error| error.to_string())
    }
}

/// File of the recorded KoSIT baseline.
pub fn kosit_baseline_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("baseline/kosit-xrechnung-2026-08-31.tsv")
}

/// One `invoice` line.
struct Invoice<'a> {
    label: &'a str,
    matching: Vec<&'a str>,
    scenario: &'a str,
    steps: Vec<(&'a str, bool)>,
    errors: &'a str,
    counts: [usize; 3],
    assessment: &'a str,
    recommendation: &'a str,
}

/// One `finding` line.
struct Finding<'a> {
    label: &'a str,
    step: &'a str,
    level: &'a str,
    effective: &'a str,
    count: usize,
}

const LEVELS: [&str; 3] = ["error", "warning", "information"];

/// Checks a result against the semantics that `VALIDATION_REQUIREMENTS.md`,
/// section 9, records as verified. Each problem names the claim it breaks.
pub fn kosit_problems(result: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let rows: Vec<Vec<&str>> = result.lines().map(|l| l.split('\t').collect()).collect();
    let scenarios: BTreeMap<&str, &str> = rows
        .iter()
        .filter(|r| r[0] == "scenario" && r.len() >= 4)
        .map(|r| (r[1], r[2]))
        .collect();
    let mut invoices = Vec::new();
    for row in rows.iter().filter(|r| r[0] == "invoice") {
        match invoice(row) {
            Some(found) => invoices.push(found),
            None => problems.push(format!("malformed line: {}", row.join(" "))),
        }
    }
    let mut findings = Vec::new();
    for row in rows.iter().filter(|r| r[0] == "finding") {
        match finding(row) {
            Some(found) => findings.push(found),
            None => problems.push(format!("malformed line: {}", row.join(" "))),
        }
    }
    let mut seen = BTreeSet::new();
    let mut claim = |id: &'static str, holds: bool, what: String| {
        if !holds {
            problems.push(format!("{id}: {what}"));
        }
    };

    if scenarios.len() != 11 {
        claim(
            "K0",
            false,
            format!("{} scenarios, not 11", scenarios.len()),
        );
    }
    let testsuite = invoices
        .iter()
        .filter(|i| i.label.starts_with("testsuite/"))
        .collect::<Vec<_>>();
    claim(
        "K0",
        testsuite.len() == TESTSUITE_INVOICES,
        format!(
            "{} test suite invoices, not {TESTSUITE_INVOICES}",
            testsuite.len()
        ),
    );
    for i in &testsuite {
        claim(
            "K0",
            i.assessment == "accept",
            format!("{}: the test suite invoice is not accepted", i.label),
        );
    }

    for i in &invoices {
        let label = i.label;
        let own: Vec<&Finding> = findings.iter().filter(|f| f.label == label).collect();
        let processing_error = i.errors != "-";
        let well_formed = i.matching != ["not-well-formed"];
        // K1: a scenario is selected if and only if exactly one match is true.
        let expected = match i.matching.as_slice() {
            [one] if well_formed && *one != "-" && !one.contains(':') => {
                scenarios.get(one).copied().unwrap_or("?")
            }
            _ => "-",
        };
        claim(
            "K1",
            i.scenario == expected,
            format!("{label}: matches {:?}, selected {}", i.matching, i.scenario),
        );
        if i.matching.len() > 1 {
            seen.insert("several");
        }
        if well_formed && i.matching == ["-"] {
            seen.insert("none");
        }
        // K2: without a scenario only the XML step runs, and the invoice is rejected.
        if i.scenario == "-" {
            let only_xml = i.steps.iter().all(|(id, _)| *id == "val-xml");
            claim(
                "K2",
                only_xml && i.assessment == "reject",
                format!("{label}: no scenario, but steps or acceptance differ"),
            );
        }
        // K3: a document that is not well-formed fails the XML step.
        if !well_formed {
            seen.insert("not-well-formed");
            claim(
                "K3",
                i.steps == [("val-xml", false)] && i.assessment == "reject",
                format!("{label}: not well-formed, but not rejected at the XML step"),
            );
        }
        // K4: after an XSD error no Schematron step runs.
        if i.steps.contains(&("val-xsd", false)) {
            seen.insert("xsd");
            let schematron = i.steps.iter().any(|(id, _)| id.starts_with("val-sch"));
            claim(
                "K4",
                !schematron && i.assessment == "reject",
                format!("{label}: XSD error, but Schematron ran or the invoice was accepted"),
            );
        }
        // K5: an error while a Schematron step runs rejects, and the Java API then
        // gives no recommendation. Otherwise the API follows the report.
        if i.errors.contains("schematron-dynamic-error") {
            seen.insert("processing");
            claim(
                "K5",
                i.assessment == "reject" && i.recommendation == "UNDEFINED",
                format!(
                    "{label}: dynamic error, but {} {}",
                    i.assessment, i.recommendation
                ),
            );
        } else {
            let same = matches!(
                (i.assessment, i.recommendation),
                ("accept", "ACCEPTABLE") | ("reject", "REJECT")
            );
            claim(
                "K5",
                same,
                format!(
                    "{label}: report {} but API {}",
                    i.assessment, i.recommendation
                ),
            );
        }
        // K6: with a scenario and no processing error, accepted if and only if
        // no message has the effective level error.
        if i.scenario != "-" && !processing_error {
            claim(
                "K6",
                (i.assessment == "accept") == (i.counts[0] == 0),
                format!("{label}: {} with counts {:?}", i.assessment, i.counts),
            );
            if i.assessment == "accept" && i.counts[1] > 0 {
                seen.insert("accepted-warning");
            }
            if i.assessment == "accept" && i.counts[2] > 0 {
                seen.insert("accepted-information");
            }
        }
        // K7: the counts are the findings by effective level.
        let mut counts = [0; 3];
        for f in &own {
            if let Some(slot) = LEVELS.iter().position(|l| *l == f.effective) {
                counts[slot] += f.count;
            }
        }
        claim(
            "K7",
            counts == i.counts,
            format!("{label}: counts {:?}, findings give {counts:?}", i.counts),
        );
        // K8: a Schematron step is valid if and only if none of its messages has
        // the level error or warning before the overrides.
        for (step, valid) in i.steps.iter().filter(|(id, _)| id.starts_with("val-sch")) {
            let failing = own
                .iter()
                .any(|f| f.step == *step && (f.level == "error" || f.level == "warning"));
            claim(
                "K8",
                *valid != failing,
                format!("{label}: {step} valid={valid}, failing messages {failing}"),
            );
        }
        for f in &own {
            if f.level != f.effective {
                let raised = f.effective == "error";
                seen.insert(if raised { "raised" } else { "lowered" });
                if raised && i.assessment == "reject" && i.counts[0] == f.count {
                    seen.insert("rejected-by-override");
                }
            }
        }
    }

    // K9: the guideline ID is compared with each text node of the ID element.
    for (label, selected) in [
        ("altered/guideline-cdata", true),
        ("altered/guideline-character-reference", true),
        ("altered/guideline-comment-inside", false),
        ("altered/guideline-spaces-around", false),
    ] {
        let found = invoices.iter().find(|i| i.label == label);
        claim(
            "K9",
            found.is_some_and(|i| (i.scenario != "-") == selected),
            format!("{label}: scenario selected should be {selected}"),
        );
    }

    for case in [
        "several",
        "none",
        "not-well-formed",
        "xsd",
        "processing",
        "accepted-warning",
        "accepted-information",
        "raised",
        "lowered",
        "rejected-by-override",
    ] {
        claim(
            "K10",
            seen.contains(case),
            format!("no invoice shows the case {case}"),
        );
    }
    problems
}

fn invoice<'a>(row: &[&'a str]) -> Option<Invoice<'a>> {
    let [
        _,
        label,
        _,
        _,
        matching,
        scenario,
        steps,
        errors,
        counts,
        assessment,
        recommendation,
    ] = row
    else {
        return None;
    };
    let mut parsed_steps = Vec::new();
    for step in steps.split(',') {
        let (id, valid) = step.split_once('=')?;
        parsed_steps.push((id, valid == "true"));
    }
    let numbers: Vec<usize> = counts
        .split('/')
        .map(|n| n.parse().ok())
        .collect::<Option<_>>()?;
    Some(Invoice {
        label,
        matching: matching.split(',').collect(),
        scenario,
        steps: parsed_steps,
        errors,
        counts: numbers.try_into().ok()?,
        assessment,
        recommendation,
    })
}

fn finding<'a>(row: &[&'a str]) -> Option<Finding<'a>> {
    let [_, label, step, _, level, effective, count] = row else {
        return None;
    };
    Some(Finding {
        label,
        step,
        level,
        effective,
        count: count.parse().ok()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recorded() -> String {
        let text = std::fs::read_to_string(kosit_baseline_path()).expect("baseline");
        let lines: Vec<&str> = text.lines().filter(|l| !l.starts_with('#')).collect();
        lines.join("\n")
    }

    #[test]
    fn the_recorded_baseline_shows_the_documented_semantics() {
        assert_eq!(kosit_problems(&recorded()), Vec::<String>::new());
    }

    #[test]
    fn a_changed_outcome_contradicts_the_documented_semantics() {
        let text = recorded();
        let several = text.replace("\t6,7\t-\t", "\t6,7\tEN16931 XRechnung (CII)\t");
        assert!(
            kosit_problems(&several)
                .iter()
                .any(|p| p.starts_with("K1:"))
        );
        let lowered = text.replacen("\taccept\tACCEPTABLE", "\treject\tREJECT", 1);
        assert!(
            kosit_problems(&lowered)
                .iter()
                .any(|p| p.starts_with("K6:"))
        );
        let undefined = text.replace("\treject\tUNDEFINED", "\treject\tREJECT");
        assert!(
            kosit_problems(&undefined)
                .iter()
                .any(|p| p.starts_with("K5:"))
        );
        assert!(!kosit_problems("").is_empty());
    }
}
