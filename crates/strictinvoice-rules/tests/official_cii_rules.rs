//! Compiles the CEN 1.3.16 and XRechnung 2.6.0 CII rules and compares where
//! their rules fire with the Schematron steps of the KoSIT validator, as the
//! fired-rules baseline records them. Skipped with a message when no extracted
//! XRechnung Schematron release is supplied. This crate must not read ZIP
//! files, so it takes extracted folders from disk.
//!
//! What is compared is rule placement: for each invoice, pattern and rule
//! context, on how many nodes the rule fired. Where a context, or a variable it
//! uses, still needs XPath of a later milestone, the rule's placement is
//! undecided; such a gap is counted and listed, never taken as no match.

mod corpus;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::ExitCode;

use strictinvoice_rules::schematron::{Outcome, Schematron};
use strictinvoice_rules::{Problem, ProblemKind};
use strictinvoice_xml::{Document, Limits};

use corpus::{Invoices, files_below, list, read};

/// The extracted XRechnung Schematron release 2.6.0.
const XRECHNUNG: &str = "STRICTINVOICE_XRECHNUNG_SCHEMATRON_FOLDER";

const CEN_RULES: &str = "EN16931-CII-validation.sch";
const XRECHNUNG_RULES: &str = "cii/XRechnung-CII-validation.sch";
/// Checks in each, as the KoSIT XSLT has them.
const CEN_CHECKS: usize = 806;
const XRECHNUNG_CHECKS: usize = 74;
/// Invoices with fired rules in the baseline, and of them those where a
/// Schematron step stopped with an error, which are not compared.
const FIRED_INVOICES: usize = 66;
const STOPPED: usize = 1;
const STEPS: u64 = 200_000_000;

fn main() -> ExitCode {
    let Some(xrechnung) = std::env::var_os(XRECHNUNG) else {
        println!("SKIPPED official_cii_rules: {XRECHNUNG} is not set");
        return ExitCode::SUCCESS;
    };
    match run(Path::new(&xrechnung)) {
        Ok(message) => {
            println!("ok official_cii_rules: {message}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("FAILED official_cii_rules: {error}");
            ExitCode::FAILURE
        }
    }
}

/// One rule file, compiled.
struct Rules {
    name: &'static str,
    schematron: Schematron,
    /// The problems that need XPath of a later milestone.
    later: usize,
}

fn run(xrechnung: &Path) -> Result<String, String> {
    let cen = corpus::folder(XRECHNUNG, corpus::CEN)?;
    let invoices = Invoices::from_environment(XRECHNUNG)?;
    let cen = compile("CEN", &cen.join("schematron"), CEN_RULES, CEN_CHECKS)?;
    let xrechnung = compile(
        "XRechnung",
        &xrechnung.join("schematron"),
        XRECHNUNG_RULES,
        XRECHNUNG_CHECKS,
    )?;
    let deviations: Vec<String> = cen
        .schematron
        .deviations()
        .iter()
        .chain(xrechnung.schematron.deviations())
        .map(|it| format!("{}:{}: {}", it.file, it.position.line, it.message))
        .collect();
    match deviations.as_slice() {
        [one] if one.contains("CII-SR-282") => {}
        _ => return Err(format!("deviations: {deviations:?}")),
    }

    // label -> processing errors of KoSIT, and label -> pattern -> hash -> count.
    let mut stopped = BTreeMap::new();
    for line in corpus::baseline("kosit-xrechnung-2026-08-31.tsv")?.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        if let ["invoice", label, _, _, _, _, _, errors, ..] = fields.as_slice() {
            stopped.insert((*label).to_owned(), *errors != "-");
        }
    }
    let mut fired: BTreeMap<String, BTreeMap<String, BTreeMap<String, usize>>> = BTreeMap::new();
    for line in corpus::baseline("kosit-fired-2026-08-31.tsv")?
        .lines()
        .filter(|line| line.starts_with("fired\t"))
    {
        let fields: Vec<&str> = line.split('\t').collect();
        let ["fired", label, pattern, rules] = fields.as_slice() else {
            return Err(format!("malformed baseline line: {line}"));
        };
        let mut counts = BTreeMap::new();
        for pair in rules.split(',').filter(|pair| *pair != "-") {
            let (hash, count) = pair
                .split_once('=')
                .and_then(|(hash, count)| Some((hash, count.parse::<usize>().ok()?)))
                .ok_or_else(|| format!("malformed baseline line: {line}"))?;
            counts.insert(hash.to_owned(), count);
        }
        let patterns = fired.entry((*label).to_owned()).or_default();
        if patterns.insert((*pattern).to_owned(), counts).is_some() {
            return Err(format!("{label}: pattern {pattern} twice"));
        }
    }
    if fired.len() != FIRED_INVOICES {
        return Err(format!(
            "{} invoices with fired rules, not {FIRED_INVOICES}",
            fired.len()
        ));
    }

    let mut differences = Vec::new();
    let mut gaps = Gaps::default();
    let mut compared = 0;
    let mut skipped = 0;
    for (label, patterns) in &fired {
        if stopped.get(label).copied().unwrap_or(true) {
            skipped += 1;
            continue;
        }
        let bytes = invoices.get(label)?;
        let document = Document::parse(&bytes, &Limits::default())
            .map_err(|error| format!("{label}: {error}"))?;
        let mut seen = BTreeSet::new();
        for rules in [&cen, &xrechnung] {
            let ids = pattern_ids(&rules.schematron);
            let ran: Vec<&String> = patterns.keys().filter(|id| ids.contains(*id)).collect();
            if ran.is_empty() {
                continue;
            }
            if ran.len() != ids.len() {
                return Err(format!(
                    "{label}: KoSIT ran only some patterns of {}",
                    rules.name
                ));
            }
            seen.extend(ran);
            let outcome = rules.schematron.run(&document, STEPS);
            if let Some(gap) = &outcome.stage_gap {
                return Err(format!("{label}: {} stopped: {gap:?}", rules.name));
            }
            compare(
                label,
                &rules.schematron,
                &outcome,
                patterns,
                &mut gaps,
                &mut differences,
            );
        }
        // A pattern without rules, such as one with only global variables,
        // fires nothing and has no rule here.
        let unseen = patterns.iter().filter(|(id, _)| !seen.contains(id));
        for (id, counts) in unseen {
            if !counts.is_empty() {
                return Err(format!(
                    "{label}: KoSIT fired rules of {id}, which has none here"
                ));
            }
        }
        compared += 1;
    }
    if (compared, skipped) != (FIRED_INVOICES - STOPPED, STOPPED) {
        return Err(format!(
            "compared {compared} and skipped {skipped} invoices, not {} and {STOPPED}",
            FIRED_INVOICES - STOPPED
        ));
    }
    if !differences.is_empty() {
        return Err(differences.join("\n"));
    }
    Ok(format!(
        "both rule files compile with no Schematron-level problem ({} and {} problems need \
         XPath of M15); the CII-SR-282 deviation is recorded; in {compared} invoices every \
         decided placement equals KoSIT's fired rules; {}",
        cen.later,
        xrechnung.later,
        gaps.summary()
    ))
}

fn compile(name: &'static str, folder: &Path, main: &str, checks: usize) -> Result<Rules, String> {
    let mut files = BTreeMap::new();
    for extension in ["sch", "xml"] {
        for path in files_below(folder, extension)? {
            let relative = path
                .strip_prefix(folder)
                .map_err(|error| error.to_string())?;
            let relative = relative.to_string_lossy().replace('\\', "/");
            files.insert(relative, read(&path)?);
        }
    }
    let schematron = Schematron::compile(main, &files).map_err(|problems| list(&problems))?;
    let (later, other): (Vec<&Problem>, Vec<&Problem>) =
        schematron.problems().iter().partition(|it| later(it));
    if !other.is_empty() {
        let other: Vec<String> = other.iter().map(ToString::to_string).collect();
        return Err(format!("{name}: problems:\n{}", other.join("\n")));
    }
    if schematron.source_checks() != checks {
        return Err(format!(
            "{name}: {} checks, not {checks}",
            schematron.source_checks()
        ));
    }
    let mut hashes = BTreeMap::new();
    for rule in schematron.rules() {
        let context = collapse(&rule.context);
        if let Some(other) = hashes.insert(hash(&context), context.clone())
            && other != context
        {
            return Err(format!("{name}: two contexts have the same hash"));
        }
    }
    Ok(Rules {
        name,
        later: later.len(),
        schematron,
    })
}

/// A problem that M15 removes: an XPath construct that is not supported yet,
/// or an XSLT function in the rule file.
fn later(problem: &Problem) -> bool {
    match &problem.kind {
        ProblemKind::Unsupported(construct) => {
            let xpath = [
                ", in test of assert at byte ",
                ", in test of report at byte ",
                ", in context of rule at byte ",
                ", in value of let at byte ",
                ", in select of value-of at byte ",
            ];
            xpath.iter().any(|place| construct.contains(place))
                || construct == "foreign element function in schema"
        }
        _ => false,
    }
}

fn pattern_ids(schematron: &Schematron) -> BTreeSet<String> {
    let ids = schematron.rules().iter();
    ids.filter_map(|rule| rule.pattern_id.clone()).collect()
}

/// Placement gaps, by rule file and context hash.
#[derive(Default)]
struct Gaps {
    /// Rules of an invoice compared exactly, and those only within bounds.
    exact: usize,
    bounded: usize,
    /// Nodes undecided at a rule.
    nodes: usize,
    invoices: BTreeSet<String>,
    contexts: BTreeSet<String>,
}

impl Gaps {
    fn summary(&self) -> String {
        let compared = format!(
            "{} rule placements equal exactly, {} within the bounds of their gaps",
            self.exact, self.bounded
        );
        if self.nodes == 0 {
            return format!("{compared}; no placement gap");
        }
        format!(
            "{compared}; {} undecided placements (M15) in {} invoices, at {} contexts: {}",
            self.nodes,
            self.invoices.len(),
            self.contexts.len(),
            self.contexts.iter().cloned().collect::<Vec<_>>().join(" ")
        )
    }
}

/// Compares one rule file's placements with the baseline, pattern by pattern.
/// Where a pattern has no undecided placement, the counts must be equal. Where
/// it has, a rule fires at least where StrictInvoice decided that it fires,
/// and at most there and on the nodes that were undecided at it or an earlier
/// rule of the pattern.
fn compare(
    label: &str,
    schematron: &Schematron,
    outcome: &Outcome<'_>,
    patterns: &BTreeMap<String, BTreeMap<String, usize>>,
    gaps: &mut Gaps,
    differences: &mut Vec<String>,
) {
    let rules = schematron.rules().iter().zip(&outcome.placements);
    let mut by_pattern: BTreeMap<&str, Vec<(String, usize, usize)>> = BTreeMap::new();
    for (rule, place) in rules {
        if place.not_reached > 0 {
            differences.push(format!("{label}: a rule was not reached"));
        }
        let id = rule.pattern_id.as_deref().unwrap_or("");
        let entry = (hash(&collapse(&rule.context)), place.fired, place.undecided);
        by_pattern.entry(id).or_default().push(entry);
    }
    for (id, official) in patterns {
        let Some(rules) = by_pattern.get(id.as_str()) else {
            continue;
        };
        let known: BTreeSet<&String> = rules.iter().map(|(hash, ..)| hash).collect();
        for hash in official.keys().filter(|hash| !known.contains(hash)) {
            differences.push(format!(
                "{label}: {id}: KoSIT fired a rule {hash} that is not here"
            ));
        }
        let mut undecided_so_far = 0;
        for (hash, fired, undecided) in rules {
            undecided_so_far += undecided;
            if *undecided > 0 {
                gaps.nodes += undecided;
                gaps.invoices.insert(label.to_owned());
                gaps.contexts.insert(hash.clone());
            }
            if undecided_so_far == 0 {
                gaps.exact += 1;
            } else {
                gaps.bounded += 1;
            }
            let expected = official.get(hash).copied().unwrap_or(0);
            if expected < *fired || expected > fired + undecided_so_far {
                differences.push(format!(
                    "{label}: {id}: rule {hash} fired {fired} times with {undecided_so_far} \
                     undecided, KoSIT {expected}"
                ));
            }
        }
    }
}

fn collapse(text: &str) -> String {
    let words: Vec<&str> = text
        .split([' ', '\t', '\r', '\n'])
        .filter(|word| !word.is_empty())
        .collect();
    words.join(" ")
}

/// The high 32 bits of FNV-1a with 64 bits, as `KositRun.java` writes them.
fn hash(context: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in context.bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    format!("{:08x}", hash >> 32)
}
