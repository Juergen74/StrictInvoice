//! Compares StrictInvoice with the official process: the examples of every
//! profile, and altered copies of them.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex, PoisonError};

use strictinvoice::{
    Availability, Finding, Gap, GapReason, GapScope, NotExecutedReason, ProfileId, Severity,
    StageOutcome, StrictInvoice, ValidationReport, ValidationStatus,
};

use crate::{EXAMPLES, Setup};

/// The profiles in the order of the official run, with its names for them.
const PROFILES: [(&str, ProfileId); 5] = [
    ("MINIMUM", ProfileId::MINIMUM),
    ("BASIC WL", ProfileId::BASIC_WL),
    ("BASIC", ProfileId::BASIC),
    ("EN 16931", ProfileId::EN16931),
    ("EXTENDED", ProfileId::EXTENDED),
];

/// The result for all profiles.
#[derive(Debug, Default)]
pub struct Comparison {
    /// Each with the label of the invoice.
    pub differences: Vec<String>,
    /// Results by profile and official outcome.
    pub outcomes: BTreeMap<(usize, String), usize>,
    /// Assertions and reports of each profile, and how many of them failed.
    pub assertions: Vec<(usize, usize)>,
    /// Where Saxon has a result and StrictInvoice a gap, which the standard
    /// allows. As the lines of the recorded file of known differences.
    pub known: BTreeSet<String>,
    /// Invoices where Saxon stopped with an error, by profile. The outcome of
    /// their assertions is not known.
    pub stopped: Vec<usize>,
    /// The content of the recorded list: for each assertion that never failed in
    /// an invoice that both completed, the reason, and whether StrictInvoice
    /// found it failing in an invoice where Saxon stopped. Then the number of
    /// those invoices for each profile.
    pub coverage: String,
}

impl Comparison {
    /// One line for each profile.
    pub fn summary(&self) -> String {
        let mut text = String::new();
        for (number, (name, _)) in PROFILES.iter().enumerate() {
            let outcomes = self.outcomes.iter().filter(|it| it.0.0 == number);
            let outcomes = outcomes.map(|((_, outcome), count)| format!("{count} {outcome}"));
            let (all, failed) = self.assertions.get(number).copied().unwrap_or_default();
            let outcomes = outcomes.collect::<Vec<_>>().join(", ");
            text += &format!("{name}: {outcomes}; {failed} of {all} assertions failed\n");
        }
        text += &format!("{} known differences\n", self.known.len());
        text
    }
}

/// An assertion or report of the official rule file.
struct Assertion {
    id: String,
    reason: String,
}

/// What belongs to one profile. The key is the line in the rule file.
#[derive(Default)]
struct Profile {
    assertions: BTreeMap<usize, Assertion>,
}

/// One result of the official process.
struct Job {
    number: usize,
    profile: Arc<Profile>,
    original: Arc<Vec<u8>>,
    line: String,
}

/// Runs both and compares every result.
pub fn compare_altered(setup: &Setup) -> Result<Comparison, String> {
    let validator = StrictInvoice::load_package(setup.package()).map_err(|it| it.to_string())?;
    for (name, id) in &PROFILES {
        let profile = validator.profile(id).ok_or(format!("{name} is missing"))?;
        if profile.availability() != Availability::Ready || !profile.is_identified() {
            return Err(format!("{name}: {profile:?}"));
        }
    }

    let known = std::fs::read_to_string(crate::known_differences_path())
        .map_err(|error| format!("cannot read the known differences: {error}"))?;
    let comparison = Comparison {
        stopped: vec![0; PROFILES.len()],
        ..Comparison::default()
    };
    let lines = vec![BTreeSet::new(); PROFILES.len()];
    let result = Mutex::new((comparison, lines.clone(), lines));
    let lock = || result.lock().unwrap_or_else(PoisonError::into_inner);
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let (send, receive) = sync_channel::<Job>(threads * 4);
    let receive = Arc::new(Mutex::new(receive));
    let mut profiles: Vec<Arc<Profile>> = Vec::new();
    let mut examples = 0;
    std::thread::scope(|scope| {
        for _ in 0..threads {
            let receive = Arc::clone(&receive);
            let (validator, lock) = (&validator, &lock);
            scope.spawn(move || {
                loop {
                    let next = receive
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .recv();
                    let Ok(job) = next else { break };
                    let fields: Vec<&str> = job.line.split('\t').collect();
                    let found = validate(validator, &job, &fields);
                    let label = fields.first().copied().unwrap_or_default();
                    let mut result = lock();
                    let outcome = fields.get(1).copied().unwrap_or_default().to_owned();
                    *result.0.outcomes.entry((job.number, outcome)).or_default() += 1;
                    match found {
                        Ok(found) => {
                            if let Some(all) = result.1.get_mut(job.number) {
                                all.extend(found.failed);
                            }
                            let name = PROFILES.get(job.number).map_or("", |it| it.0);
                            for gap in found.undecided {
                                result.0.known.insert(format!("{name}\t{label}\t{gap}"));
                            }
                            if let Some(lines) = found.stopped {
                                if let Some(all) = result.2.get_mut(job.number) {
                                    all.extend(lines);
                                }
                                if let Some(count) = result.0.stopped.get_mut(job.number) {
                                    *count += 1;
                                }
                            }
                        }
                        Err(reason) => result.0.differences.push(format!("{label}: {reason}")),
                    }
                }
            });
        }
        // The threads that take the jobs stop when the last sender is gone.
        drop(receive);
        let send = send;
        let mut profile = Arc::new(Profile::default());
        let mut reading = Profile::default();
        let mut original = Arc::new(Vec::new());
        setup.run_altered(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            match fields.as_slice() {
                ["meta", ..] => {}
                ["source", ..] => reading = Profile::default(),
                ["assertion", _, line, id, reason] => {
                    let (id, reason) = ((*id).to_owned(), (*reason).to_owned());
                    let assertion = Assertion { id, reason };
                    reading
                        .assertions
                        .insert(number(line).unwrap_or_default(), assertion);
                }
                ["original", xml] => {
                    if !reading.assertions.is_empty() {
                        profile = Arc::new(std::mem::take(&mut reading));
                        profiles.push(Arc::clone(&profile));
                    }
                    original = Arc::new(bytes(xml).unwrap_or_default());
                }
                _ => {
                    examples += usize::from(is_example(&line));
                    let job = Job {
                        number: profiles.len().saturating_sub(1),
                        profile: Arc::clone(&profile),
                        original: Arc::clone(&original),
                        line,
                    };
                    // Fails only if every thread has stopped, which the scope reports.
                    let _ = send.send(job);
                }
            }
        })
    })?;

    let (mut comparison, failed, unconfirmed) =
        result.into_inner().unwrap_or_else(PoisonError::into_inner);
    // Exactly the recorded ones, no more and no fewer.
    let known: BTreeSet<String> = known
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(str::to_owned)
        .collect();
    for line in comparison.known.difference(&known) {
        comparison
            .differences
            .push(format!("an unknown difference: {line}"));
    }
    for line in known.difference(&comparison.known) {
        comparison
            .differences
            .push(format!("a known difference is missing: {line}"));
    }
    if examples != EXAMPLES || profiles.len() != PROFILES.len() {
        let profiles = profiles.len();
        return Err(format!("{examples} examples in {profiles} profiles"));
    }
    let all = profiles
        .iter()
        .zip(&failed)
        .zip(&unconfirmed)
        .zip(&PROFILES);
    for (((profile, failed), unconfirmed), (name, _)) in all {
        comparison
            .assertions
            .push((profile.assertions.len(), failed.len()));
        for (line, assertion) in &profile.assertions {
            if !failed.contains(line) {
                let Assertion { id, reason } = assertion;
                let stopped = match unconfirmed.contains(line) {
                    true => "failed-where-saxon-stopped",
                    false => "-",
                };
                comparison.coverage += &format!("{name}\t{line}\t{id}\t{reason}\t{stopped}\n");
            } else if assertion.reason != "-" {
                let reason = &assertion.reason;
                let message = format!("{name} line {line} failed, but has the reason {reason}");
                comparison.differences.push(message);
            }
        }
    }
    for ((name, _), count) in PROFILES.iter().zip(&comparison.stopped) {
        comparison.coverage += &format!("{name}\tsaxon-stopped\t{count}\n");
    }
    comparison.differences.sort();
    Ok(comparison)
}

fn is_example(line: &str) -> bool {
    let label = line.split('\t').next().unwrap_or_default();
    label.ends_with(" as it is")
}

/// Lines of assertions in the rule file.
#[derive(Default)]
struct Outcome {
    failed: BTreeSet<usize>,
    /// Saxon has a result, and StrictInvoice has a gap: line, ID, path and
    /// error code of each.
    undecided: Vec<String>,
    /// Saxon stopped with an error. The assertions that StrictInvoice found
    /// failing.
    stopped: Option<BTreeSet<usize>>,
}

/// Makes the altered copy, validates it and compares the results.
fn validate(validator: &StrictInvoice, job: &Job, fields: &[&str]) -> Result<Outcome, String> {
    let [
        _,
        outcome,
        rules,
        firings,
        checks,
        errors,
        warnings,
        start,
        changed,
        end,
    ] = fields
    else {
        return Err(format!("{} fields in the official result", fields.len()));
    };
    let original = job.original.as_slice();
    let from = original.len().checked_sub(number(end)?);
    let parts = original
        .get(..number(start)?)
        .zip(from.and_then(|from| original.get(from..)));
    let (start, end) = parts.ok_or("the copy does not fit the original")?;
    let xml = [start, &bytes(changed)?, end].concat();

    let (_, id) = PROFILES.get(job.number).ok_or("an unknown profile")?;
    let report = validator
        .validate(&xml, id)
        .map_err(|error| error.to_string())?;
    if is_example(&job.line) {
        same(
            "status of an example",
            &ValidationStatus::Valid,
            &report.status(),
        )?;
    }
    if let Some(code) = outcome.strip_prefix("error ") {
        return error(&report, code, &job.profile);
    }
    let (ok, failed) = (StageOutcome::Succeeded, StageOutcome::Failed);
    let skipped = StageOutcome::NotExecuted;
    let (status, stages) = match *outcome {
        "not-well-formed" => {
            let skipped = skipped(NotExecutedReason::XmlNotParsed);
            (ValidationStatus::Invalid, [failed, skipped, skipped])
        }
        "xsd-invalid" => {
            let skipped = skipped(NotExecutedReason::XsdFailed);
            (ValidationStatus::Invalid, [ok, failed, skipped])
        }
        "xsd-valid" if errors.is_empty() => (ValidationStatus::Valid, [ok; 3]),
        "xsd-valid" => (ValidationStatus::Invalid, [ok, ok, failed]),
        other => return Err(format!("the outcome {other} is unknown")),
    };
    let own = report.stages();
    let own = [own.xml(), own.xsd(), own.schematron()];
    if *outcome != "xsd-valid" {
        same("status", &status, &report.status())?;
        same("stages", &stages, &own)?;
        same("completeness", &false, &report.is_complete())?;
        return Ok(Outcome::default());
    }
    let accounting = report.accounting();
    let fired = accounting.rules().iter();
    let fired = fired.filter(|rule| rule.placements().fired() > 0);
    let instances = accounting.checks();
    let counts = [
        fired.count(),
        accounting.placements().fired(),
        instances.passed() + instances.failed() + instances.gap(),
    ];
    let official = [number(rules)?, number(firings)?, number(checks)?];
    same("rules, firings and checks", &official, &counts)?;

    let undecided = undecided(&report)?;
    let decided = |findings: &str| {
        let mut findings = sorted(findings);
        findings.retain(|finding| !undecided.contains(finding));
        findings
    };
    let (errors, warnings) = (decided(errors), decided(warnings));
    let (status, stages) = match (undecided.is_empty(), errors.is_empty()) {
        (true, _) => (status, stages),
        (false, true) => (
            ValidationStatus::Incomplete,
            [ok, ok, StageOutcome::Incomplete],
        ),
        (false, false) => (
            ValidationStatus::Invalid,
            [ok, ok, StageOutcome::Incomplete],
        ),
    };
    same("status", &status, &report.status())?;
    same("stages", &stages, &own)?;
    same("completeness", &undecided.is_empty(), &report.is_complete())?;
    let mut result = Outcome::default();
    let (profile, failed) = (&job.profile, &mut result.failed);
    let own = places(report.failures(), Severity::Error, profile, failed)?;
    same("errors", &errors, &own)?;
    let own = places(report.warnings(), Severity::Warning, profile, failed)?;
    same("warnings", &warnings, &own)?;
    result.undecided = undecided_gaps(&report, profile)?;
    Ok(result)
}

/// The assertions without a result, as line and path. If one operand of `and` is
/// false and another one is an error, the standard allows both results.
/// StrictInvoice goes from left to right, and Saxon chooses another order. So
/// Saxon can have a result where StrictInvoice has a gap. Any gap of another kind
/// is a difference here, and each dynamic error must be one of the recorded
/// known differences.
fn undecided(report: &ValidationReport) -> Result<BTreeSet<String>, String> {
    let place = |gap: &Gap| match (gap.scope(), gap.reason()) {
        (GapScope::Check(check, location), GapReason::DynamicError(_)) => {
            let line = check.source()?.position().line();
            Some(format!("{line} {}", location.path()?))
        }
        _ => None,
    };
    let places: Option<_> = report.gaps().iter().map(place).collect();
    places.ok_or_else(|| format!("gaps {:?}", gaps(report)))
}

/// Line, ID, path and error code of each of these gaps. Only those in the
/// recorded file of known differences are accepted.
fn undecided_gaps(report: &ValidationReport, profile: &Profile) -> Result<Vec<String>, String> {
    let mut found = Vec::new();
    for gap in report.gaps() {
        if let (GapScope::Check(check, location), GapReason::DynamicError(error)) =
            (gap.scope(), gap.reason())
        {
            let line = check
                .source()
                .ok_or("a check without a source")?
                .position()
                .line();
            let id = profile
                .assertions
                .get(&line)
                .map_or("-", |it| it.id.as_str());
            let path = location.path().ok_or("a gap without a path")?;
            found.push(format!("{line}\t{id}\t{path}\t{}", error.code()));
        }
    }
    found.sort();
    Ok(found)
}

/// Saxon stops at an error, so there is nothing else to compare. Returns the
/// assertions that StrictInvoice found failing, which Saxon cannot confirm.
fn error(report: &ValidationReport, code: &str, profile: &Profile) -> Result<Outcome, String> {
    let mut reasons = report.gaps().iter().map(|gap| gap.reason());
    let has_error =
        reasons.any(|it| matches!(it, GapReason::DynamicError(it) if it.code() == code));
    if has_error && !report.is_complete() && report.status() != ValidationStatus::Valid {
        let mut lines = BTreeSet::new();
        places(report.failures(), Severity::Error, profile, &mut lines)?;
        places(report.warnings(), Severity::Warning, profile, &mut lines)?;
        let stopped = Some(lines);
        return Ok(Outcome {
            stopped,
            ..Outcome::default()
        });
    }
    Err(format!(
        "official error {code}, StrictInvoice {:?}, gaps {:?}",
        report.status(),
        gaps(report)
    ))
}

fn gaps(report: &ValidationReport) -> Vec<String> {
    report.gaps().iter().map(ToString::to_string).collect()
}

fn same<T: PartialEq + std::fmt::Debug>(what: &str, official: &T, own: &T) -> Result<(), String> {
    if official == own {
        return Ok(());
    }
    Err(format!(
        "{what}: official {official:?}, StrictInvoice {own:?}"
    ))
}

fn sorted(findings: &str) -> Vec<String> {
    let mut findings: Vec<_> = findings.split_terminator('|').map(str::to_owned).collect();
    findings.sort();
    findings
}

/// Line of the assertion and path of the element. The ID is compared with the
/// official one on that line.
fn places(
    findings: &[Finding],
    severity: Severity,
    profile: &Profile,
    lines: &mut BTreeSet<usize>,
) -> Result<Vec<String>, String> {
    let mut places = Vec::with_capacity(findings.len());
    for finding in findings {
        let source = finding.source().ok_or("a finding without a source")?;
        let line = source.position().line();
        let official = profile.assertions.get(&line);
        let official = official.ok_or(format!("no assertion on line {line}"))?;
        let id = match finding.rule_id_is_generated() {
            true => "-",
            false => finding.rule_id(),
        };
        same("ID", &official.id.as_str(), &id)?;
        same("severity", &severity, &finding.severity())?;
        let path = finding
            .location()
            .path()
            .ok_or("a finding without a path")?;
        lines.insert(line);
        places.push(format!("{line} {path}"));
    }
    places.sort();
    Ok(places)
}

fn number(text: &str) -> Result<usize, String> {
    let number = text.parse();
    number.map_err(|_| format!("{text} is not a number"))
}

fn bytes(digits: &str) -> Result<Vec<u8>, String> {
    let digits = digits.as_bytes().chunks(2);
    let byte = |pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok();
    let bytes: Option<_> = digits.map(byte).collect();
    bytes.ok_or_else(|| "not hexadecimal digits".into())
}
