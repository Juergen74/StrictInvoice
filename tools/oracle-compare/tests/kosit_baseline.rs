//! Runs the KoSIT validator twice and compares both runs with the recorded
//! baseline. Skipped with a message when no validator is supplied.

use std::process::ExitCode;

use oracle_compare::{
    KositSetup, VALIDATOR_VARIABLE, differences, kosit_baseline_path, kosit_problems,
};

fn main() -> ExitCode {
    match run() {
        Ok(message) => {
            println!("{message}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("FAILED kosit_baseline: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<String, String> {
    let Some(setup) = KositSetup::from_environment()? else {
        return Ok(format!(
            "SKIPPED kosit_baseline: {VALIDATOR_VARIABLE} is not set"
        ));
    };
    let baseline =
        std::fs::read_to_string(kosit_baseline_path()).map_err(|error| error.to_string())?;
    for run in 1..=2 {
        let result = setup.run(None)?;
        let mut problems = kosit_problems(&result);
        problems.extend(differences(&baseline, &result));
        if !problems.is_empty() {
            return Err(format!("run {run}:\n{}", problems.join("\n")));
        }
    }
    Ok("ok kosit_baseline: two runs equal the baseline".into())
}
