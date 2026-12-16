//! Repeats the official validation twice and compares both runs with the
//! recorded baseline. Skipped with a message when no package is supplied.

use std::process::ExitCode;

use oracle_compare::{PACKAGE_VARIABLE, Setup, baseline_path, differences, documentation_problems};

fn main() -> ExitCode {
    match run() {
        Ok(message) => {
            println!("{message}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("FAILED official_package: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<String, String> {
    let Some(setup) = Setup::from_environment()? else {
        return Ok(format!(
            "SKIPPED official_package: {PACKAGE_VARIABLE} is not set"
        ));
    };
    let baseline = std::fs::read_to_string(baseline_path()).map_err(|error| error.to_string())?;
    for run in 1..=2 {
        let result = setup.run()?;
        let mut problems = documentation_problems(&result);
        problems.extend(differences(&baseline, &result));
        if !problems.is_empty() {
            return Err(format!("run {run}:\n{}", problems.join("\n")));
        }
    }
    Ok("ok official_package: two runs equal the baseline".into())
}
