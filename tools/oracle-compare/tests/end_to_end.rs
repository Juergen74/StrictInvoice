//! Compares StrictInvoice with the official process for all profiles: the
//! examples, and altered copies of them. The assertions that never fail must be
//! those in the recorded list. Skipped with a message when no package is supplied.

use std::process::ExitCode;

use oracle_compare::{PACKAGE_VARIABLE, Setup, compare_altered, coverage_path, differences};

fn main() -> ExitCode {
    match run() {
        Ok(message) => {
            println!("{message}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("FAILED end_to_end: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<String, String> {
    let Some(setup) = Setup::from_environment()? else {
        return Ok(format!("SKIPPED end_to_end: {PACKAGE_VARIABLE} is not set"));
    };
    let result = compare_altered(&setup)?;
    if !result.differences.is_empty() {
        let first: Vec<_> = result.differences.iter().take(50).cloned().collect();
        let (count, first) = (result.differences.len(), first.join("\n"));
        return Err(format!("{count} differences\n{first}"));
    }
    let recorded = std::fs::read_to_string(coverage_path()).map_err(|error| error.to_string())?;
    let changes = differences(&recorded, &result.coverage);
    if !changes.is_empty() {
        return Err(format!("the list has changed:\n{}", changes.join("\n")));
    }
    Ok(format!(
        "ok end_to_end: all results are equal\n{}",
        result.summary()
    ))
}
