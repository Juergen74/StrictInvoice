//! Runs the KoSIT validator twice and compares both runs with the recorded
//! baseline. Skipped with a message when no validator is supplied.

use std::process::ExitCode;

use oracle_compare::{
    KositSetup, VALIDATOR_VARIABLE, differences, kosit_baseline_path, kosit_fired_path,
    kosit_problems, split_fired,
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
    let read = |path| std::fs::read_to_string(path).map_err(|error| error.to_string());
    let baseline = read(kosit_baseline_path())?;
    let fired_baseline = read(kosit_fired_path())?;
    for run in 1..=2 {
        let result = setup.run(None)?;
        let mut problems = kosit_problems(&result);
        let (result, fired) = split_fired(&result);
        problems.extend(differences(&baseline, &result));
        problems.extend(differences(&fired_baseline, &fired));
        if !problems.is_empty() {
            return Err(format!("run {run}:\n{}", problems.join("\n")));
        }
    }
    Ok("ok kosit_baseline: two runs equal the baseline".into())
}
