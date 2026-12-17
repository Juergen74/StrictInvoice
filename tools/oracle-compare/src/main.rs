//! `oracle-compare check` compares the official results with the baseline.
//! `oracle-compare record` writes the baseline again.
//! `oracle-compare coverage` compares StrictInvoice with the official results for
//! altered examples, and writes the list of assertions that never fail.

use std::process::ExitCode;

use oracle_compare::{
    PACKAGE_VARIABLE, Setup, baseline_path, compare_altered, coverage_path, differences,
    documentation_problems,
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
    if !["check", "record", "coverage"].contains(&mode) {
        return Err("usage: oracle-compare check | record | coverage".into());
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
