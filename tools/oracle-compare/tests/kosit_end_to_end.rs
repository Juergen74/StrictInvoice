//! Compares StrictInvoice with the KoSIT validator on altered copies of the CII
//! invoices, for the four CII scenarios. The known differences and the checks
//! that never fail must be those in the recorded lists. Skipped with a message
//! when no validator is supplied.

use std::process::ExitCode;

use oracle_compare::{
    KositSetup, VALIDATOR_VARIABLE, compare_kosit_altered, differences, kosit_coverage_path,
};

fn main() -> ExitCode {
    match run() {
        Ok(message) => {
            println!("{message}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("FAILED kosit_end_to_end: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<String, String> {
    let Some(setup) = KositSetup::from_environment()? else {
        return Ok(format!(
            "SKIPPED kosit_end_to_end: {VALIDATOR_VARIABLE} is not set"
        ));
    };
    let result = compare_kosit_altered(&setup)?;
    if !result.differences.is_empty() {
        let first: Vec<_> = result.differences.iter().take(50).cloned().collect();
        let (count, first) = (result.differences.len(), first.join("\n"));
        return Err(format!("{count} differences\n{first}"));
    }
    let recorded =
        std::fs::read_to_string(kosit_coverage_path()).map_err(|error| error.to_string())?;
    let changes = differences(&recorded, &result.coverage);
    if !changes.is_empty() {
        return Err(format!("the list has changed:\n{}", changes.join("\n")));
    }
    // Shown, never judged: copies compared by the outcome of the schema
    // step whose numbers of findings differ. `kosit-altered` lists all.
    let mut diagnostics = result.schema_diagnostics.clone();
    diagnostics.sort();
    let first: Vec<_> = diagnostics.iter().take(10).cloned().collect();
    Ok(format!(
        "ok kosit_end_to_end: all results are equal\n{}\
         first of them (label, StrictInvoice, KoSIT):\n{}",
        result.summary(),
        first.join("\n")
    ))
}
