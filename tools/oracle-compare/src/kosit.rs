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

/// The invoice groups of the baseline: label prefix and number of invoices.
/// 41 + 15 + 4 + 24 = 84.
pub const GROUPS: [(&str, usize); 4] = [
    ("testsuite/", TESTSUITE_INVOICES),
    ("cen/", 15),
    ("zugferd/", 4),
    ("altered/", 24),
];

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

    /// The validator, the configuration, the test suite, the CEN release and
    /// the ZUGFeRD package.
    pub fn files(&self) -> &[PathBuf; 5] {
        &self.files
    }

    /// The `java` program.
    pub fn java(&self) -> &OsString {
        &self.java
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

/// File of the recorded rules that fired, a separate file so that the
/// baseline above keeps its lines.
pub fn kosit_fired_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("baseline/kosit-fired-2026-08-31.tsv")
}

/// The result without its `fired` lines, and those lines, each part with a
/// line break after every line.
pub fn split_fired(result: &str) -> (String, String) {
    let (mut rest, mut fired) = (String::new(), String::new());
    for line in result.lines() {
        let part = if line.starts_with("fired\t") {
            &mut fired
        } else {
            &mut rest
        };
        part.push_str(line);
        part.push('\n');
    }
    (rest, fired)
}

/// Patterns of the CEN rules and of the XRechnung rules, as KoSIT reports
/// them in the `fired` lines.
const CEN_PATTERNS: usize = 3;
const XRECHNUNG_PATTERNS: usize = 7;

/// One `invoice` line.
struct Invoice<'a> {
    label: &'a str,
    matching: Vec<&'a str>,
    scenario: &'a str,
    steps: Vec<(&'a str, bool)>,
    errors: &'a str,
    counts: [usize; 3],
    /// Per step, the counts before the overrides from the report's overview
    /// table, or `None` if the report has no such table.
    summary: Option<Vec<StepCounts<'a>>>,
    assessment: &'a str,
    recommendation: &'a str,
}

/// A step and its errors/warnings/information, `None` if they cannot be read.
type StepCounts<'a> = (&'a str, Option<[usize; 3]>);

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
    // K0: the complete corpus, each group with its number of invoices.
    let mut labels = BTreeSet::new();
    for i in &invoices {
        claim(
            "K0",
            labels.insert(i.label),
            format!("{}: the label occurs more than once", i.label),
        );
        claim(
            "K0",
            GROUPS.iter().any(|(prefix, _)| i.label.starts_with(prefix)),
            format!("{}: the label belongs to no group", i.label),
        );
    }
    for (prefix, expected) in GROUPS {
        let found = invoices
            .iter()
            .filter(|i| i.label.starts_with(prefix))
            .count();
        claim(
            "K0",
            found == expected,
            format!("{found} invoices in {prefix}, not {expected}"),
        );
    }
    let total: usize = GROUPS.iter().map(|(_, n)| n).sum();
    claim(
        "K0",
        invoices.len() == total,
        format!("{} invoices, not {total}", invoices.len()),
    );
    let testsuite = invoices
        .iter()
        .filter(|i| i.label.starts_with("testsuite/"))
        .collect::<Vec<_>>();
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
        // A match that could not be evaluated (`6:error`) is not a true match;
        // it stays in the baseline so that it can be seen.
        let true_matches: Vec<&str> = i
            .matching
            .iter()
            .copied()
            .filter(|m| well_formed && *m != "-" && !m.contains(':'))
            .collect();
        let expected = match true_matches.as_slice() {
            [one] => scenarios.get(one).copied().unwrap_or("?"),
            _ => "-",
        };
        claim(
            "K1",
            i.scenario == expected,
            format!("{label}: matches {:?}, selected {}", i.matching, i.scenario),
        );
        if true_matches.len() > 1 {
            seen.insert("several");
        }
        if well_formed && true_matches.is_empty() {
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
        // K7: the report's overview table counts each step's messages by their
        // level before the overrides. It is there only when there are messages.
        match &i.summary {
            None => claim(
                "K7",
                own.is_empty(),
                format!("{label}: messages, but no overview table"),
            ),
            Some(steps) => {
                seen.insert("summary");
                for (step, shown) in steps {
                    let mut original = [0; 3];
                    for f in own.iter().filter(|f| f.step == *step) {
                        if let Some(slot) = LEVELS.iter().position(|l| *l == f.level) {
                            original[slot] += f.count;
                        }
                    }
                    claim(
                        "K7",
                        *shown == Some(original),
                        format!("{label}: {step} shows {shown:?}, messages give {original:?}"),
                    );
                }
                claim(
                    "K7",
                    steps.len() == i.steps.len(),
                    format!("{label}: the overview table does not list every step"),
                );
            }
        }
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

    // K11: each Schematron step that ran reports all of its patterns, once,
    // with rules that fired as hash=count. A step that stopped with an error
    // may report less.
    for i in &invoices {
        let rows: Vec<&Vec<&str>> = rows
            .iter()
            .filter(|r| r[0] == "fired" && r.get(1) == Some(&i.label))
            .collect();
        let mut patterns = BTreeSet::new();
        for row in &rows {
            let well_formed = row.len() == 4
                && (row[3] == "-" || row[3].split(',').all(|pair| fired_pair(pair).is_some()));
            claim(
                "K11",
                well_formed && patterns.insert(row[2]),
                format!(
                    "{}: malformed or repeated fired line for {}",
                    i.label, row[2]
                ),
            );
        }
        let steps = i
            .steps
            .iter()
            .filter(|(id, _)| id.starts_with("val-sch"))
            .count();
        let expected = match steps {
            0 => 0,
            1 => CEN_PATTERNS,
            _ => CEN_PATTERNS + XRECHNUNG_PATTERNS,
        };
        if i.errors == "-" {
            claim(
                "K11",
                patterns.len() == expected,
                format!(
                    "{}: {} patterns fired, not {expected}",
                    i.label,
                    patterns.len()
                ),
            );
        }
    }
    let labels: BTreeSet<&str> = invoices.iter().map(|i| i.label).collect();
    for row in rows.iter().filter(|r| r[0] == "fired") {
        claim(
            "K11",
            row.get(1).is_some_and(|label| labels.contains(label)),
            format!("fired line for an unknown invoice: {}", row.join(" ")),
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
        "summary",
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
        summary,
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
    let summary = match *summary {
        "-" => None,
        text => {
            let mut parsed = Vec::new();
            for step in text.split(',') {
                let (id, shown) = step.split_once(':')?;
                parsed.push((id, three(shown)));
            }
            Some(parsed)
        }
    };
    Some(Invoice {
        label,
        summary,
        matching: matching.split(',').collect(),
        scenario,
        steps: parsed_steps,
        errors,
        counts: three(counts)?,
        assessment,
        recommendation,
    })
}

/// Errors/warnings/information written as `e/w/i`.
/// A context hash of 8 hex digits and a positive count.
fn fired_pair(pair: &str) -> Option<(&str, usize)> {
    let (hash, count) = pair.split_once('=')?;
    let count: usize = count.parse().ok()?;
    let hex = hash.len() == 8 && hash.bytes().all(|b| b.is_ascii_hexdigit());
    (hex && count > 0).then_some((hash, count))
}

fn three(text: &str) -> Option<[usize; 3]> {
    let numbers: Vec<usize> = text
        .split('/')
        .map(|n| n.parse().ok())
        .collect::<Option<_>>()?;
    numbers.try_into().ok()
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

    /// Both recorded files, as one run prints them.
    fn recorded() -> String {
        let text = std::fs::read_to_string(kosit_baseline_path()).expect("baseline");
        let fired = std::fs::read_to_string(kosit_fired_path()).expect("fired baseline");
        let lines = text.lines().chain(fired.lines());
        let lines: Vec<&str> = lines.filter(|l| !l.starts_with('#')).collect();
        lines.join("\n")
    }

    #[test]
    fn k11_notices_missing_or_malformed_fired_lines() {
        let text = recorded();
        let mut lines: Vec<&str> = text.lines().collect();
        let first = lines.iter().position(|l| l.starts_with("fired\t"));
        lines.remove(first.expect("a fired line"));
        let found = claims(&lines.join("\n"), "K11");
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("patterns fired, not"), "{found:?}");

        let malformed = format!("{text}\nfired\taltered/guideline-cius\tp\tzz=1");
        let found = claims(&malformed, "K11");
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("malformed"), "{found:?}");

        let unknown = format!("{text}\nfired\tnowhere\tp\t-");
        assert_eq!(claims(&unknown, "K11").len(), 1);
    }

    #[test]
    fn the_recorded_baseline_shows_the_documented_semantics() {
        assert_eq!(kosit_problems(&recorded()), Vec::<String>::new());
    }

    /// The recorded baseline with each `invoice` line changed by `change`, which
    /// gets the fields and returns the new lines.
    fn with_invoices(change: impl Fn(Vec<String>) -> Vec<Vec<String>>) -> String {
        let mut lines = Vec::new();
        for line in recorded().lines() {
            if line.starts_with("invoice\t") {
                let fields = line.split('\t').map(str::to_owned).collect();
                lines.extend(change(fields).into_iter().map(|f| f.join("\t")));
            } else {
                lines.push(line.to_owned());
            }
        }
        lines.join("\n")
    }

    fn claims(text: &str, id: &str) -> Vec<String> {
        let prefix = format!("{id}:");
        kosit_problems(text)
            .into_iter()
            .filter(|p| p.starts_with(&prefix))
            .collect()
    }

    #[test]
    fn a_missing_invoice_breaks_the_corpus() {
        let text = with_invoices(|f| {
            if f[1] == "cen/examples/CII_example1.xml" {
                Vec::new()
            } else {
                vec![f]
            }
        });
        let problems = claims(&text, "K0");
        assert!(problems.iter().any(|p| p.contains("14 invoices in cen/")));
        assert!(problems.iter().any(|p| p.contains("83 invoices, not 84")));
    }

    #[test]
    fn a_duplicate_label_breaks_the_corpus() {
        let text = with_invoices(|f| {
            if f[1] == "altered/guideline-cius" {
                vec![f.clone(), f]
            } else {
                vec![f]
            }
        });
        let problems = claims(&text, "K0");
        assert!(problems.iter().any(|p| p.contains("occurs more than once")));
        assert!(problems.iter().any(|p| p.contains("85 invoices, not 84")));
    }

    #[test]
    fn a_wrong_group_count_breaks_the_corpus() {
        // Same total, but one CEN example counted as a ZUGFeRD example.
        let text = with_invoices(|mut f| {
            if f[1] == "cen/examples/CII_example1.xml" {
                f[1] = "zugferd/CII_example1.xml".into();
            }
            vec![f]
        });
        let problems = claims(&text, "K0");
        assert!(problems.iter().any(|p| p.contains("14 invoices in cen/")));
        assert!(
            problems
                .iter()
                .any(|p| p.contains("5 invoices in zugferd/"))
        );
        // A label outside the four groups.
        let text = with_invoices(|mut f| {
            if f[1] == "altered/guideline-cius" {
                f[1] = "other/guideline-cius".into();
            }
            vec![f]
        });
        assert!(
            claims(&text, "K0")
                .iter()
                .any(|p| p.contains("belongs to no group"))
        );
    }

    #[test]
    fn a_match_that_could_not_be_evaluated_is_not_a_true_match() {
        // One true match and one match error: the true match is selected.
        let text = with_invoices(|mut f| {
            if f[1] == "altered/guideline-cius" {
                assert_eq!(f[4], "6");
                f[4] = "6,7:error".into();
            }
            vec![f]
        });
        assert_eq!(claims(&text, "K1"), Vec::<String>::new());
        // Only a match error: nothing may be selected.
        let text = with_invoices(|mut f| {
            if f[1] == "altered/guideline-cius" {
                f[4] = "6:error".into();
            }
            vec![f]
        });
        assert_eq!(claims(&text, "K1").len(), 1);
    }

    #[test]
    fn the_overview_counts_are_checked_against_the_original_levels() {
        // CII-SR-465 is a warning in the overview, but an error after the override.
        let text = with_invoices(|mut f| {
            if f[1] == "zugferd/XRECHNUNG_Einfach.xml" {
                assert!(f[9].contains("val-sch.1:0/1/0"));
                f[9] = f[9].replace("val-sch.1:0/1/0", "val-sch.1:1/0/0");
            }
            vec![f]
        });
        assert_eq!(claims(&text, "K7").len(), 1);
        // A report with messages must have the overview table.
        let text = with_invoices(|mut f| {
            if f[1] == "zugferd/XRECHNUNG_Einfach.xml" {
                f[9] = "-".into();
            }
            vec![f]
        });
        assert_eq!(claims(&text, "K7").len(), 1);
        // A step missing from the overview table.
        let text = with_invoices(|mut f| {
            if f[1] == "zugferd/XRECHNUNG_Einfach.xml" {
                f[9] = f[9].replace("val-sch.2:0/0/0", "val-sch.2:missing");
            }
            vec![f]
        });
        assert_eq!(claims(&text, "K7").len(), 1);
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
