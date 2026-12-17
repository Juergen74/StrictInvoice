//! Compares StrictInvoice with the KoSIT validator on altered copies of the
//! CII invoices, for the four CII scenarios: the scenario, every message with
//! its check, element and both levels, and the acceptance.
//!
//! The KoSIT validator runs in Java as a comparison oracle, never as part of
//! StrictInvoice. The copies are made by `KositRun.java` and passed on its
//! output; they are never written to disk.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex, PoisonError};

use strictinvoice::{
    FindingKind, GapReason, GapScope, Severity, StrictInvoice, ValidationReport, ValidationStatus,
};

use crate::KositSetup;

/// Path of the ZIP of the XRechnung Schematron release that the configuration
/// names, for StrictInvoice. KoSIT uses the configuration's compiled XSLT.
pub const XRECHNUNG_SCHEMATRON_VARIABLE: &str = "STRICTINVOICE_XRECHNUNG_SCHEMATRON";

/// The hand-written list of the copies where StrictInvoice and KoSIT differ
/// in a way that is understood.
pub fn kosit_known_differences_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("baseline/kosit-known-differences.tsv")
}

/// The checks of the CII steps that failed in no copy.
pub fn kosit_coverage_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("baseline/kosit-coverage.tsv")
}

/// The result of the comparison.
#[derive(Debug, Default)]
pub struct KositComparison {
    /// Each with the label of the copy.
    pub differences: Vec<String>,
    /// Copies by selected scenario: all, and accepted by KoSIT.
    pub scenarios: BTreeMap<String, (usize, usize)>,
    /// The known differences that were found: step, check ID, error code and
    /// whether KoSIT stopped, with the number of copies.
    pub known: BTreeMap<String, usize>,
    /// The checks of each step: ID and flag, and whether one failed in a copy
    /// that both completed.
    pub checks: BTreeMap<(String, String, String), bool>,
    /// The content of the coverage list.
    pub coverage: String,
    /// Copies with schema findings whose number was compared exactly.
    pub schema_exact: usize,
    /// Copies with one of Xerces's two structural errors, `cvc-complex-type.2.4.a`
    /// or `.2.4.d`, where only the outcome of the schema step is compared, not
    /// the number of its findings.
    pub schema_exempted: usize,
    /// For each exempted copy whose numbers differ: its label, then the
    /// number of findings of StrictInvoice and of KoSIT. Shown, never judged.
    pub schema_diagnostics: Vec<String>,
}

impl KositComparison {
    /// The scenarios, the checks that failed, and the known differences.
    pub fn summary(&self) -> String {
        let mut text = String::new();
        let mut copies = 0;
        for (scenario, (all, accepted)) in &self.scenarios {
            copies += all;
            text += &format!("{scenario}: {all} copies, {accepted} accepted\n");
        }
        let failed = self.checks.values().filter(|it| **it).count();
        text += &format!(
            "{copies} copies; {failed} of {} check IDs failed at least once; {} known differences\n\
             schema findings: {} copies compared by their number; {} copies with {} \
             compared by outcome only, {} of them with another number\n",
            self.checks.len(),
            self.known.len(),
            self.schema_exact,
            self.schema_exempted,
            STRUCTURAL.join(" or "),
            self.schema_diagnostics.len(),
        );
        text
    }
}

impl KositSetup {
    /// Runs the validator on the altered copies and hands each line of its
    /// output to `line`, while it runs.
    pub fn run_altered(&self, mut line: impl FnMut(String)) -> Result<(), String> {
        let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("java/KositRun.java");
        let mut child = Command::new(self.java())
            .arg("-cp")
            .arg(&self.files()[0])
            .arg(program)
            .args(self.files())
            .arg("--altered")
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("cannot run Java: {error}"))?;
        let output = child.stdout.take().ok_or("no output")?;
        for next in BufReader::new(output).lines() {
            line(next.map_err(|error| error.to_string())?);
        }
        let status = child.wait().map_err(|error| error.to_string())?;
        if !status.success() {
            return Err(format!("the KoSIT validator failed: {status}"));
        }
        Ok(())
    }
}

/// Loads StrictInvoice with the configuration and the two releases.
pub fn kosit_validator(setup: &KositSetup) -> Result<StrictInvoice, String> {
    let xrechnung = std::env::var_os(XRECHNUNG_SCHEMATRON_VARIABLE)
        .ok_or(format!("{XRECHNUNG_SCHEMATRON_VARIABLE} is not set"))?;
    let files = setup.files();
    StrictInvoice::load_kosit(&files[1], &files[3], PathBuf::from(xrechnung))
        .map_err(|error| error.to_string())
}

/// One copy and the original it was made from.
struct Job {
    original: Arc<Vec<u8>>,
    line: String,
}

/// What both found in one copy.
#[derive(Default)]
struct Found {
    scenario: String,
    accepted: bool,
    /// The known difference, if this copy has one.
    known: Vec<String>,
    /// Step and ID of each check that failed, if both completed.
    failed: BTreeSet<(String, String)>,
    /// How the schema findings were compared.
    schema: SchemaComparison,
}

/// How the schema findings of one copy were compared.
#[derive(Default, Debug, PartialEq)]
enum SchemaComparison {
    /// Neither has a schema finding.
    #[default]
    None,
    /// Both have findings, and the same number.
    Exact,
    /// Both have findings and KoSIT one of the [`STRUCTURAL`] errors: only
    /// the outcome is compared. The numbers of StrictInvoice and of KoSIT.
    Exempted(usize, usize),
}

/// Runs both on every copy and compares.
pub fn compare_kosit_altered(setup: &KositSetup) -> Result<KositComparison, String> {
    let validator = kosit_validator(setup)?;
    let known = std::fs::read_to_string(kosit_known_differences_path())
        .map_err(|error| format!("cannot read the known differences: {error}"))?;
    let result = Mutex::new(KositComparison::default());
    let lock = || result.lock().unwrap_or_else(PoisonError::into_inner);
    let names: Mutex<BTreeMap<String, String>> = Mutex::default();
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let (send, receive) = sync_channel::<Job>(threads * 4);
    let receive = Arc::new(Mutex::new(receive));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            let receive = Arc::clone(&receive);
            let (validator, lock, names) = (&validator, &lock, &names);
            scope.spawn(move || {
                loop {
                    let next = receive
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .recv();
                    let Ok(job) = next else { break };
                    let names = names.lock().unwrap_or_else(PoisonError::into_inner).clone();
                    let fields: Vec<&str> = job.line.split('\t').collect();
                    let label = fields.get(2).copied().unwrap_or_default();
                    let found = copy(validator, &job, &fields, &names);
                    let mut result = lock();
                    match found {
                        Ok(found) => {
                            let entry = result.scenarios.entry(found.scenario).or_default();
                            entry.0 += 1;
                            entry.1 += usize::from(found.accepted);
                            match found.schema {
                                SchemaComparison::None => {}
                                SchemaComparison::Exact => result.schema_exact += 1,
                                SchemaComparison::Exempted(ours, theirs) => {
                                    result.schema_exempted += 1;
                                    if ours != theirs {
                                        result
                                            .schema_diagnostics
                                            .push(format!("{label}\t{ours}\t{theirs}"));
                                    }
                                }
                            }
                            for key in found.known {
                                *result.known.entry(key).or_default() += 1;
                            }
                            for (step, id) in found.failed {
                                for (key, failed) in result.checks.iter_mut() {
                                    if key.0 == step && key.1 == id {
                                        *failed = true;
                                    }
                                }
                            }
                        }
                        Err(reason) => result.differences.push(format!("{label}: {reason}")),
                    }
                }
            });
        }
        drop(receive);
        let send = send;
        let mut original = Arc::new(Vec::new());
        setup.run_altered(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            match fields.as_slice() {
                ["scenario", position, name, ..] => {
                    let mut names = names.lock().unwrap_or_else(PoisonError::into_inner);
                    names.insert((*position).to_owned(), (*name).to_owned());
                }
                ["check", step, id, flag, _] => {
                    let key = ((*step).to_owned(), (*id).to_owned(), (*flag).to_owned());
                    lock().checks.insert(key, false);
                }
                ["original", _, _, xml] => {
                    original = Arc::new(bytes(xml).unwrap_or_default());
                }
                ["copy", ..] => {
                    let job = Job {
                        original: Arc::clone(&original),
                        line,
                    };
                    // Fails only if every thread has stopped, which the scope reports.
                    let _ = send.send(job);
                }
                _ => {}
            }
        })
    })?;

    let mut comparison = result.into_inner().unwrap_or_else(PoisonError::into_inner);
    let known: BTreeSet<String> = known
        .lines()
        .filter(|line| !line.starts_with('#') && !line.is_empty())
        .map(str::to_owned)
        .collect();
    let found: BTreeSet<String> = comparison
        .known
        .iter()
        .map(|(key, count)| format!("{key}\t{count}"))
        .collect();
    for line in found.difference(&known) {
        comparison
            .differences
            .push(format!("an unknown difference: {line}"));
    }
    for line in known.difference(&found) {
        comparison
            .differences
            .push(format!("a known difference was not found: {line}"));
    }
    let mut coverage = String::new();
    for ((step, id, flag), failed) in &comparison.checks {
        if !failed {
            coverage += &format!("{step}\t{id}\t{flag}\n");
        }
    }
    comparison.coverage = coverage;
    comparison.differences.sort();
    Ok(comparison)
}

/// The copy's bytes, StrictInvoice's report, and the comparison.
fn copy(
    validator: &StrictInvoice,
    job: &Job,
    fields: &[&str],
    names: &BTreeMap<String, String>,
) -> Result<Found, String> {
    let [
        _,
        _,
        _,
        start,
        changed,
        end,
        matches,
        selected,
        errors,
        recommendation,
        messages,
    ] = fields
    else {
        return Err(format!("{} fields in KoSIT's result", fields.len()));
    };
    let original = job.original.as_slice();
    let from = original.len().checked_sub(number(end)?);
    let parts = original
        .get(..number(start)?)
        .zip(from.and_then(|from| original.get(from..)));
    let (start, end) = parts.ok_or("the copy does not fit the original")?;
    let xml = [start, &bytes(changed)?, end].concat();
    let report = validator
        .validate_scenario(&xml)
        .map_err(|error| error.to_string())?;
    let kosit = Kosit {
        matches,
        selected,
        errors,
        recommendation,
        messages,
    };
    judge(&kosit, &observe(&report, names))
}

/// KoSIT's result for one copy, as `KositRun.java` prints it.
struct Kosit<'a> {
    matches: &'a str,
    selected: &'a str,
    errors: &'a str,
    recommendation: &'a str,
    messages: &'a str,
}

/// StrictInvoice's result in the same terms.
#[derive(Debug, Default, Clone)]
struct Observed {
    matches: String,
    selected: String,
    match_problems: Vec<String>,
    xml: usize,
    xsd: usize,
    /// "step code level shown path", sorted.
    messages: Vec<String>,
    /// Step, check ID and code of each dynamic error.
    dynamic: Vec<(String, String, String)>,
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

fn level(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        _ => "information",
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
        match finding.kind() {
            FindingKind::Xml => observed.xml += 1,
            FindingKind::Xsd => observed.xsd += 1,
            FindingKind::Schematron => {
                let file = finding.source().map_or("", |it| it.file());
                let id = if finding.rule_id_is_generated() {
                    "-"
                } else {
                    finding.rule_id()
                };
                let path = finding.location().path().unwrap_or_else(|| "-".into());
                observed.messages.push(format!(
                    "{} {id} {} {} {path}",
                    step(file),
                    level(finding.original_severity()),
                    level(finding.severity())
                ));
            }
            _ => {}
        }
    }
    observed.messages.sort();
    for gap in report.gaps() {
        match (gap.scope(), gap.reason()) {
            (GapScope::Check(check, _), GapReason::DynamicError(error)) => {
                observed.dynamic.push((
                    step(check.rule().rule_file()).to_owned(),
                    check.rule_id().to_owned(),
                    error.code().to_owned(),
                ));
            }
            // A stage that did not run after a failed XML or schema step, as
            // in KoSIT; the findings and the acceptance compare the stages.
            (GapScope::Stage(_), GapReason::NotExecuted(_)) => {}
            _ => observed.other_gaps.push(gap.to_string()),
        }
    }
    observed.dynamic.sort();
    observed.dynamic.dedup();
    observed
}

/// Equal, a known difference, or a difference.
fn judge(kosit: &Kosit<'_>, observed: &Observed) -> Result<Found, String> {
    let mut found = Found {
        scenario: kosit.selected.to_owned(),
        accepted: kosit.recommendation == "ACCEPTABLE",
        ..Found::default()
    };
    if observed.matches != kosit.matches {
        return Err(format!(
            "matches {}, KoSIT {}",
            observed.matches, kosit.matches
        ));
    }
    if !observed.match_problems.is_empty() {
        return Err(format!("match problems {:?}", observed.match_problems));
    }
    if observed.selected != kosit.selected {
        return Err(format!(
            "selected {}, KoSIT {}",
            observed.selected, kosit.selected
        ));
    }
    let mut xml = 0;
    let mut schema = Vec::new();
    let mut messages = Vec::new();
    for message in kosit.messages.split_terminator('|') {
        match message.split(' ').next() {
            Some("val-xml") => xml += 1,
            Some("val-xsd") => schema.push(message),
            _ => messages.push(message.to_owned()),
        }
    }
    messages.sort();
    let xsd = schema_values(&schema);
    if (observed.xml > 0) != (xml > 0) {
        return Err(format!("{} XML findings, KoSIT {xml}", observed.xml));
    }
    found.schema = schema_comparison(&schema, observed.xsd, xsd)?;
    let stopped = kosit
        .errors
        .split(',')
        .any(|it| it == "schematron-dynamic-error");
    if stopped && observed.dynamic.is_empty() {
        return Err("KoSIT stopped on a dynamic error, StrictInvoice has none".into());
    }
    if !observed.dynamic.is_empty() {
        dynamic(kosit, observed, &messages, stopped)?;
        for (step, id, code) in &observed.dynamic {
            found
                .known
                .push(format!("{step}\t{id}\t{code}\tKoSIT stopped"));
        }
        return Ok(found);
    }
    if observed.messages != messages {
        let ours: BTreeSet<&String> = observed.messages.iter().collect();
        let theirs: BTreeSet<&String> = messages.iter().collect();
        let only_ours: Vec<_> = ours.difference(&theirs).take(5).collect();
        let only_theirs: Vec<_> = theirs.difference(&ours).take(5).collect();
        return Err(format!(
            "messages differ: only StrictInvoice {only_ours:?}, only KoSIT {only_theirs:?}"
        ));
    }
    let status = observed.status;
    if (status == Some(ValidationStatus::Valid)) != found.accepted
        || status == Some(ValidationStatus::Incomplete)
        || !observed.other_gaps.is_empty()
    {
        return Err(format!(
            "status {status:?} with gaps {:?}, KoSIT {}",
            observed.other_gaps, kosit.recommendation
        ));
    }
    for message in &messages {
        let mut parts = message.split(' ');
        if let (Some(step), Some(id)) = (parts.next(), parts.next()) {
            found.failed.insert((step.to_owned(), id.to_owned()));
        }
    }
    Ok(found)
}

/// Xerces's codes for an element in a place where the schema does not allow
/// it. After one, Xerces still checks that element's content, and StrictInvoice
/// does not, so the numbers of findings may differ. Only these two codes, by
/// exact match: any other recovery of Xerces needs its own assessment.
pub const STRUCTURAL: [&str; 2] = ["cvc-complex-type.2.4.a", "cvc-complex-type.2.4.d"];

/// Compares the schema step of one copy: its outcome always, and the number
/// of findings unless KoSIT's messages of this copy have a [`STRUCTURAL`]
/// code. `messages` are KoSIT's schema messages, `xsd` their number as
/// [`schema_values`] counts them.
fn schema_comparison(
    messages: &[&str],
    ours: usize,
    xsd: usize,
) -> Result<SchemaComparison, String> {
    if (ours > 0) != (xsd > 0) {
        return Err(format!("{ours} schema findings, KoSIT {xsd}"));
    }
    if ours == 0 {
        return Ok(SchemaComparison::None);
    }
    let structural = messages.iter().any(|it| {
        it.split(' ')
            .nth(1)
            .is_some_and(|code| STRUCTURAL.contains(&code))
    });
    if structural {
        Ok(SchemaComparison::Exempted(ours, xsd))
    } else if ours == xsd {
        Ok(SchemaComparison::Exact)
    } else {
        Err(format!("{ours} schema findings, KoSIT {xsd}"))
    }
}

/// Xerces's codes that report again, for the element's content, an invalid
/// value that a `cvc-datatype-valid` message reported at the same place.
const REPEATS: [&str; 2] = ["cvc-complex-type.2.2", "cvc-type.3.1.3"];

/// The number of KoSIT's schema messages as StrictInvoice counts them: one
/// for each invalid value. Xerces reports an invalid value twice, at the same
/// line and column: as `cvc-datatype-valid` and again as one of [`REPEATS`].
/// Only such a verified pair, exactly one of each at one place, counts once;
/// every other message counts on its own.
fn schema_values(messages: &[&str]) -> usize {
    let mut places: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for message in messages {
        let parts: Vec<&str> = message.split(' ').collect();
        let code = parts.get(1).copied().unwrap_or("");
        let place = parts.get(4).copied().unwrap_or("-");
        places.entry(place).or_default().push(code);
    }
    let mut count = 0;
    for (place, codes) in places {
        let values = codes
            .iter()
            .filter(|it| it.starts_with("cvc-datatype-valid."))
            .count();
        let repeats = codes.iter().filter(|it| REPEATS.contains(it)).count();
        let pair = place != "-" && codes.len() == 2 && values == 1 && repeats == 1;
        count += if pair { 1 } else { codes.len() };
    }
    count
}

/// A copy where StrictInvoice has a dynamic error. Accepted only where KoSIT
/// stopped the step, as in claim K5: KoSIT has no message of that step and
/// does not accept, StrictInvoice is not `Valid` and has no other gap, and
/// every other step is equal. A dynamic error where KoSIT has a result is a
/// difference, until that case has been assessed on its own: none was seen.
fn dynamic(
    kosit: &Kosit<'_>,
    observed: &Observed,
    messages: &[String],
    stopped: bool,
) -> Result<(), String> {
    if !stopped {
        return Err(format!(
            "dynamic errors {:?} where KoSIT has a result",
            observed.dynamic
        ));
    }
    let in_stopped_step = |message: &String| {
        let step = message.split(' ').next().unwrap_or("");
        observed.dynamic.iter().any(|it| it.0 == step)
    };
    if messages.iter().any(in_stopped_step) {
        return Err("KoSIT stopped, but has messages of the step".into());
    }
    let kept = |list: &[String]| -> Vec<String> {
        list.iter()
            .filter(|it| !in_stopped_step(it))
            .cloned()
            .collect()
    };
    if kept(&observed.messages) != kept(messages) {
        return Err(format!(
            "beside the dynamic errors {:?}: {:?}, KoSIT {:?}",
            observed.dynamic,
            kept(&observed.messages),
            kept(messages)
        ));
    }
    if observed.status == Some(ValidationStatus::Valid) || !observed.other_gaps.is_empty() {
        return Err(format!("status {:?} with a dynamic error", observed.status));
    }
    if kosit.recommendation == "ACCEPTABLE" {
        return Err("KoSIT stopped and accepts".into());
    }
    Ok(())
}

fn number(text: &str) -> Result<usize, String> {
    text.parse().map_err(|_| format!("{text} is not a number"))
}

fn bytes(digits: &str) -> Result<Vec<u8>, String> {
    let digits = digits.as_bytes().chunks(2);
    let byte = |pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok();
    let bytes: Option<_> = digits.map(byte).collect();
    bytes.ok_or_else(|| "not hexadecimal digits".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_only_a_value_and_its_repeat_at_one_place() {
        let value = "val-xsd cvc-datatype-valid.1.2.1 error error";
        let repeat = "val-xsd cvc-complex-type.2.2 error error";
        let other = "val-xsd cvc-complex-type.2.4.a error error";
        let cases: [(&[String], usize); 8] = [
            // One invalid value, reported twice at one place.
            (&[format!("{value} 4:7"), format!("{repeat} 4:7")], 1),
            (
                &[
                    format!("{value} 4:7"),
                    "val-xsd cvc-type.3.1.3 error error 4:7".into(),
                ],
                1,
            ),
            // The same codes at two places are two messages.
            (&[format!("{value} 4:7"), format!("{repeat} 5:7")], 2),
            // Totals that would pair up, at other places.
            (
                &[
                    format!("{value} 4:7"),
                    format!("{value} 6:1"),
                    format!("{repeat} 5:7"),
                    format!("{repeat} 7:1"),
                ],
                4,
            ),
            // Another code beside the value.
            (&[format!("{value} 4:7"), format!("{other} 4:7")], 2),
            // A third message at the place.
            (
                &[
                    format!("{value} 4:7"),
                    format!("{repeat} 4:7"),
                    format!("{other} 4:7"),
                ],
                3,
            ),
            // Two repeats, or a repeat alone.
            (&[format!("{repeat} 4:7"), format!("{repeat} 4:7")], 2),
            // Without a place, nothing is paired.
            (&[format!("{value} -"), format!("{repeat} -")], 2),
        ];
        for (messages, count) in cases {
            let messages: Vec<&str> = messages.iter().map(String::as_str).collect();
            assert_eq!(schema_values(&messages), count, "{messages:?}");
        }
    }

    #[test]
    fn only_the_two_structural_codes_exempt_the_number() {
        let at = |code: &str| format!("val-xsd {code} error error 4:7");
        let a = at("cvc-complex-type.2.4.a");
        let d = at("cvc-complex-type.2.4.d");
        let value = at("cvc-datatype-valid.1.2.1");
        let compare = |messages: &[&String], ours| {
            let messages: Vec<&str> = messages.iter().map(|it| it.as_str()).collect();
            schema_comparison(&messages, ours, schema_values(&messages))
        };
        // Either code exempts the number of this copy, and keeps it visible.
        assert_eq!(
            compare(&[&a, &value], 1),
            Ok(SchemaComparison::Exempted(1, 2))
        );
        assert_eq!(compare(&[&d], 3), Ok(SchemaComparison::Exempted(3, 1)));
        assert_eq!(compare(&[&a], 1), Ok(SchemaComparison::Exempted(1, 1)));
        // The outcome is still compared: valid against invalid fails.
        assert!(compare(&[&a], 0).is_err());
        assert!(compare(&[], 1).is_err());
        // Other codes of the same family, a code that merely starts or ends
        // like one, or one in another field, exempt nothing.
        for code in [
            "cvc-complex-type.2.4.b",
            "cvc-complex-type.2.4.c",
            "cvc-complex-type.2.4.",
            "cvc-complex-type.2.4.ab",
            "xcvc-complex-type.2.4.a",
        ] {
            assert!(compare(&[&at(code)], 2).is_err(), "{code}");
            assert_eq!(
                compare(&[&at(code)], 1),
                Ok(SchemaComparison::Exact),
                "{code}"
            );
        }
        let elsewhere = "val-xsd cvc-type.3.1.3 cvc-complex-type.2.4.a error 4:7".to_owned();
        assert!(compare(&[&elsewhere], 2).is_err());
        assert_eq!(compare(&[], 0), Ok(SchemaComparison::None));
    }

    #[test]
    fn an_exempted_number_never_hides_the_acceptance() {
        // A copy that KoSIT accepts has no schema message, so an exemption
        // cannot apply; and with an exemption StrictInvoice must not be Valid.
        let structural = "val-xsd cvc-complex-type.2.4.a error error 4:7";
        let mut ours = observed(&[], &[]);
        ours.xsd = 2;
        ours.status = Some(ValidationStatus::Valid);
        assert!(judge(&kosit("", structural), &ours).is_err());
        ours.status = Some(ValidationStatus::Invalid);
        let found = judge(&kosit("", structural), &ours);
        assert_eq!(
            found.map(|it| it.schema),
            Ok(SchemaComparison::Exempted(2, 1))
        );
        let mut accepted = kosit("", structural);
        accepted.recommendation = "ACCEPTABLE";
        assert!(judge(&accepted, &ours).is_err());
    }

    fn observed(messages: &[&str], dynamic: &[(&str, &str)]) -> Observed {
        Observed {
            matches: "6".into(),
            selected: "S".into(),
            messages: messages.iter().map(|it| (*it).to_owned()).collect(),
            dynamic: dynamic
                .iter()
                .map(|(step, id)| ((*step).into(), (*id).into(), "XPTY0004".into()))
                .collect(),
            status: Some(ValidationStatus::Invalid),
            ..Observed::default()
        }
    }

    fn kosit<'a>(errors: &'a str, messages: &'a str) -> Kosit<'a> {
        Kosit {
            matches: "6",
            selected: "S",
            errors,
            recommendation: "REJECT",
            messages,
        }
    }

    #[test]
    fn a_dynamic_error_hides_nothing_else() {
        let stopped = "schematron-dynamic-error";
        let cen = "val-sch.1 BR-CO-10 error error /a[1]";
        let xrechnung = "val-sch.2 BR-DE-1 error error /a[1]";
        // KoSIT drops the CEN step; everything else is equal.
        let equal = observe_judge(
            &kosit(stopped, xrechnung),
            &observed(&[cen, xrechnung], &[("val-sch.1", "BR-01")]),
        );
        assert!(equal.is_ok(), "{equal:?}");
        // KoSIT has a message of the step it stopped.
        let both = format!("{cen}|{xrechnung}");
        let kept = observe_judge(
            &kosit(stopped, &both),
            &observed(&[cen, xrechnung], &[("val-sch.1", "BR-01")]),
        );
        assert!(kept.is_err());
        // A message of the other step is missing.
        let lost = observe_judge(
            &kosit(stopped, xrechnung),
            &observed(&[cen], &[("val-sch.1", "BR-01")]),
        );
        assert!(lost.is_err());
        // KoSIT stopped, StrictInvoice has no dynamic error.
        let none = observe_judge(&kosit(stopped, xrechnung), &observed(&[xrechnung], &[]));
        assert!(none.is_err());
        // KoSIT has a result: a difference, whatever the messages.
        let result = observe_judge(
            &kosit("-", &both),
            &observed(&[cen, xrechnung], &[("val-sch.1", "BR-01")]),
        );
        assert!(result.is_err(), "{result:?}");
        // Never Valid with a dynamic error.
        let mut valid = observed(&[cen, xrechnung], &[("val-sch.1", "BR-01")]);
        valid.status = Some(ValidationStatus::Valid);
        assert!(observe_judge(&kosit(stopped, xrechnung), &valid).is_err());
    }

    /// A dynamic error where KoSIT did not stop the step is never accepted:
    /// not when KoSIT accepts, and not when the check has findings for other
    /// elements than the one with the error, which leaving out the check by
    /// its ID would hide.
    #[test]
    fn a_dynamic_error_without_a_stop_is_a_difference() {
        let error = [("val-sch.1", "BR-CO-10")];
        let mut accepted = kosit("-", "");
        accepted.recommendation = "ACCEPTABLE";
        let found = observe_judge(&accepted, &observed(&[], &error));
        assert!(found.is_err_and(|it| it.contains("KoSIT has a result")));
        // KoSIT reports BR-CO-10 for a second element; StrictInvoice has a
        // gap for it at one element and has lost the other finding.
        let other = "val-sch.1 BR-CO-10 error error /a[2]";
        let hidden = observe_judge(&kosit("-", other), &observed(&[], &error));
        assert!(hidden.is_err_and(|it| it.contains("KoSIT has a result")));
        // The same, with StrictInvoice's finding for the second element.
        let both = observe_judge(&kosit("-", other), &observed(&[other], &error));
        assert!(both.is_err());
        // Where KoSIT stopped, the copy is a known difference, and it never
        // accepts.
        let stopped = "schematron-dynamic-error";
        let known = observe_judge(&kosit(stopped, ""), &observed(&[], &error));
        assert_eq!(
            known,
            Ok(vec![
                "val-sch.1\tBR-CO-10\tXPTY0004\tKoSIT stopped".to_owned()
            ])
        );
        let mut stopped_accepts = kosit(stopped, "");
        stopped_accepts.recommendation = "ACCEPTABLE";
        assert!(observe_judge(&stopped_accepts, &observed(&[], &error)).is_err());
    }

    fn observe_judge(kosit: &Kosit<'_>, observed: &Observed) -> Result<Vec<String>, String> {
        judge(kosit, observed).map(|found| found.known)
    }
}
