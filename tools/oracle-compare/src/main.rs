//! `oracle-compare check` compares the official results with the baseline.
//! `oracle-compare record` writes the baseline again.

use std::process::ExitCode;

use oracle_compare::{PACKAGE_VARIABLE, Setup, baseline_path, differences, documentation_problems};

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
    if mode != "check" && mode != "record" {
        return Err("usage: oracle-compare check | record".into());
    }
    let setup = Setup::from_environment()?
        .ok_or_else(|| format!("set {PACKAGE_VARIABLE} to the official ZIP"))?;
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

const HEADER: &str = "\
# Results of the OFFICIAL validation process, not of StrictInvoice.
# Written by `oracle-compare record`. Only names, hashes, counts and rule IDs.
# meta: name, SHA-256
# source: profile, patterns, rules, asserts, reports, comparison of .sch and XSLT
# example and control: profile, name, SHA-256, XSD, distinct rules fired, rule
#   firings, check instances, failed errors, failed warnings, reports
";
