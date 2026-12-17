//! `oracle-compare check` compares the official results with the baseline.
//! `oracle-compare record` writes the baseline again.
//! `oracle-compare coverage` compares StrictInvoice with the official results for
//! altered examples, and writes the list of assertions that never fail.
//! `oracle-compare kosit-check` compares the results of the KoSIT validator with
//! its baseline, `kosit-record` writes that baseline again, and
//! `kosit-reports FOLDER` also writes the complete reports to a local folder.
//! `oracle-compare functions-check` runs the reachable XSLT functions of the
//! XRechnung rules in Saxon on generated values and compares the results with
//! their baseline; `functions-record` writes that baseline again.

use std::process::ExitCode;

use oracle_compare::{
    FunctionSetup, KositSetup, PACKAGE_VARIABLE, SCHEMATRON_VARIABLE, Setup, VALIDATOR_VARIABLE,
    baseline_path, compare_altered, compare_kosit_altered, coverage_path, differences,
    documentation_problems, functions_baseline_path, kosit_baseline_path, kosit_coverage_path,
    kosit_fired_path, kosit_problems, split_fired,
};

fn main() -> ExitCode {
    let mode = std::env::args().nth(1).unwrap_or_default();
    match run(&mode) {
        Ok(message) => {
            println!("{message}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run(mode: &str) -> Result<String, String> {
    if mode == "kosit-altered" {
        return kosit_altered();
    }
    if mode.starts_with("kosit-") {
        return kosit(mode);
    }
    if mode.starts_with("functions-") {
        return functions(mode);
    }
    if !["check", "record", "coverage"].contains(&mode) {
        return Err(
            "usage: oracle-compare check | record | coverage | kosit-check | kosit-record \
             | kosit-reports FOLDER | kosit-altered | functions-check | functions-record"
                .into(),
        );
    }
    let setup = Setup::from_environment()?
        .ok_or_else(|| format!("set {PACKAGE_VARIABLE} to the official ZIP"))?;
    if mode == "coverage" {
        return coverage(&setup);
    }
    let result = setup.run()?;
    let problems = documentation_problems(&result);
    if !problems.is_empty() {
        return Err(problems.join("\n"));
    }
    let path = baseline_path();
    if mode == "record" {
        let text = format!("{HEADER}{result}");
        std::fs::write(&path, text).map_err(|error| error.to_string())?;
        return Ok(format!("recorded {}", path.display()));
    }
    let baseline = std::fs::read_to_string(&path).map_err(|error| error.to_string())?;
    let changes = differences(&baseline, &result);
    if changes.is_empty() {
        Ok("the official results equal the recorded baseline".into())
    } else {
        Err(changes.join("\n"))
    }
}

fn kosit(mode: &str) -> Result<String, String> {
    if !["kosit-check", "kosit-record", "kosit-reports"].contains(&mode) {
        return Err(format!("unknown mode {mode}"));
    }
    let setup = KositSetup::from_environment()?
        .ok_or_else(|| format!("set {VALIDATOR_VARIABLE} to the KoSIT validator JAR"))?;
    let folder = std::env::args().nth(2).map(std::path::PathBuf::from);
    if mode == "kosit-reports" && folder.as_ref().is_none_or(|f| !f.is_dir()) {
        return Err("kosit-reports needs an existing local folder".into());
    }
    let reports = if mode == "kosit-reports" {
        folder.as_deref()
    } else {
        None
    };
    let result = setup.run(reports)?;
    let problems = kosit_problems(&result);
    if !problems.is_empty() {
        return Err(problems.join("\n"));
    }
    let (result, fired) = split_fired(&result);
    let (path, fired_path) = (kosit_baseline_path(), kosit_fired_path());
    if mode == "kosit-record" {
        let text = format!("{KOSIT_HEADER}{result}");
        std::fs::write(&path, text).map_err(|error| error.to_string())?;
        let text = format!("{FIRED_HEADER}{fired}");
        std::fs::write(&fired_path, text).map_err(|error| error.to_string())?;
        return Ok(format!(
            "recorded {} and {}",
            path.display(),
            fired_path.display()
        ));
    }
    let baseline = std::fs::read_to_string(&path).map_err(|error| error.to_string())?;
    let mut changes = differences(&baseline, &result);
    let baseline = std::fs::read_to_string(&fired_path).map_err(|error| error.to_string())?;
    changes.extend(differences(&baseline, &fired));
    if changes.is_empty() {
        Ok("the KoSIT results equal the recorded baseline".into())
    } else {
        Err(changes.join("\n"))
    }
}

/// Compares StrictInvoice with KoSIT on the altered copies. Shows every
/// difference, or writes the list of checks that never failed if there is none.
fn kosit_altered() -> Result<String, String> {
    let setup = KositSetup::from_environment()?
        .ok_or_else(|| format!("set {VALIDATOR_VARIABLE} to the KoSIT validator JAR"))?;
    let result = compare_kosit_altered(&setup)?;
    if !result.differences.is_empty() {
        let count = result.differences.len();
        return Err(format!(
            "{}\n{count} differences\n{}",
            result.differences.join("\n"),
            result.summary()
        ));
    }
    let path = kosit_coverage_path();
    let text = format!("{KOSIT_COVERAGE_HEADER}{}", result.coverage);
    std::fs::write(&path, text).map_err(|error| error.to_string())?;
    let mut diagnostics = result.schema_diagnostics.clone();
    diagnostics.sort();
    Ok(format!(
        "{}recorded {}\n\
         copies compared by the outcome of the schema step, whose numbers of findings differ \
         (label, StrictInvoice, KoSIT):\n{}",
        result.summary(),
        path.display(),
        diagnostics.join("\n")
    ))
}

/// The header of the list of checks that never failed.
const KOSIT_COVERAGE_HEADER: &str = "\
# The checks of the CEN and XRechnung CII steps, by KoSIT's step, ID and flag,
# that failed in none of the altered copies where StrictInvoice and KoSIT both
# completed. Written by `oracle-compare kosit-altered`; the test
# `kosit_end_to_end` fails if it changes.
";

fn functions(mode: &str) -> Result<String, String> {
    if !["functions-check", "functions-record"].contains(&mode) {
        return Err(format!("unknown mode {mode}"));
    }
    let setup = FunctionSetup::from_environment()?.ok_or_else(|| {
        format!("set {SCHEMATRON_VARIABLE} to the extracted XRechnung Schematron release")
    })?;
    let result = setup.run()?;
    let path = functions_baseline_path();
    if mode == "functions-record" {
        let text = format!("{FUNCTIONS_HEADER}{result}");
        std::fs::write(&path, text).map_err(|error| error.to_string())?;
        return Ok(format!("recorded {}", path.display()));
    }
    let baseline = std::fs::read_to_string(&path).map_err(|error| error.to_string())?;
    let changes = differences(&baseline, &result);
    if changes.is_empty() {
        Ok("Saxon's results of the XRechnung functions equal the recorded baseline".into())
    } else {
        Err(changes.join("\n"))
    }
}

fn coverage(setup: &Setup) -> Result<String, String> {
    let result = compare_altered(setup)?;
    let summary = result.summary();
    if !result.differences.is_empty() {
        let (count, all) = (result.differences.len(), result.differences.join("\n"));
        return Err(format!("{summary}{count} differences\n{all}"));
    }
    let path = coverage_path();
    let text = format!("{COVERAGE_HEADER}{}", result.coverage);
    std::fs::write(&path, text).map_err(|error| error.to_string())?;
    Ok(format!("{summary}recorded {}", path.display()))
}

const FUNCTIONS_HEADER: &str = "\
# Results of Saxon-HE 12.9 for the XSLT functions of the XRechnung Schematron
# release 2.6.0 that a rule can reach, as its compiled XSLT has them. Written by
# `oracle-compare functions-record`. The values are generated, the expressions
# are written for this comparison; nothing here is official content.
#
# expression, function, the expression on a case element with a v per value
# case, function, Saxon's result or error and the code, values (\\t, \\n, \\r, \\\\)
";

const COVERAGE_HEADER: &str = "\
# Assertions and reports that did not fail in any example or altered copy for
# which both the official process and StrictInvoice have a complete result. This
# is what was observed, not proof that no invoice can make them fail.
# Written by `oracle-compare coverage`. Only names, line numbers and rule IDs.
#
# profile, line in the rule file, ID or -, reason, where Saxon stopped
# reason why it can never fail:
#   always-true: the test is true()
#   schema: the schema already guarantees it, so the rules do not run otherwise
#   -: not known to the tool
# where Saxon stopped:
#   failed-where-saxon-stopped: StrictInvoice found it failing in an invoice where
#     Saxon stopped with an error, so the official process does not confirm it
#   -: not found failing there either
#
# At the end: for each profile, the invoices where Saxon stopped with an error.
# They are not counted above. The outcome of their assertions is not known.
";

const HEADER: &str = "\
# Results of the OFFICIAL validation process, not of StrictInvoice.
# Written by `oracle-compare record`. Only names, hashes, counts and rule IDs.
# meta: name, SHA-256
# source: profile, patterns, rules, asserts, reports, comparison of .sch and XSLT
# example and control: profile, name, SHA-256, XSD, distinct rules fired, rule
#   firings, check instances, failed errors, failed warnings, reports
";

const FIRED_HEADER: &str = "\
# Rules of the KoSIT validator 1.6.3 with the XRechnung configuration of
# 2026-08-31 that fired, from the SVRL of each Schematron step; not of
# StrictInvoice. Written by `oracle-compare kosit-record`. Only labels, pattern
# IDs, hashes and counts; no rule or invoice text.
# fired: label, pattern ID, the rules of the pattern that fired as hash=count,
#   - if none fired. The hash is the high 32 bits of FNV-1a with 64 bits of the
#   rule context with white space collapsed, as 8 hex digits. The count is the
#   number of nodes for which the rule fired.
";

const KOSIT_HEADER: &str = "\
# Results of the KoSIT validator 1.6.3 with the XRechnung configuration of
# 2026-08-31, not of StrictInvoice. Written by `oracle-compare kosit-record`.
# Only names, hashes, codes, levels and counts; no invoice content.
# meta: name, SHA-256 of the supplied file
# scenario: position, name, Schematron steps, overrides as code=level
# invoice: label, SHA-256, guideline IDs (\\s is a space), positions of all
#   scenarios whose match is true (N:error if it could not be evaluated),
#   selected scenario, steps with their valid
#   flag, processing errors, errors/warnings/information after the overrides,
#   each step's errors/warnings/information before the overrides from the
#   report's overview table (- if it has none), assessment in the report,
#   accept recommendation of the Java API
# finding: label, step, code, level in the report, level after the overrides
#   as the report's table shows it, count
";
