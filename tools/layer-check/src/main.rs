//! `cargo run -p layer-check` from anywhere in the workspace.

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml");
    let metadata = match layer_check::read_metadata(&manifest) {
        Ok(metadata) => metadata,
        Err(error) => {
            eprintln!("layer check: {error}");
            return ExitCode::FAILURE;
        }
    };
    let outcome = layer_check::check(&metadata);
    for edge in &outcome.edges {
        println!("{edge}");
    }
    for edge in &outcome.unused {
        println!("permitted, not used yet: {edge}");
    }
    if outcome.problems.is_empty() {
        println!("layer check: ok");
        ExitCode::SUCCESS
    } else {
        for problem in &outcome.problems {
            eprintln!("{problem}");
        }
        eprintln!("layer check: {} problem(s)", outcome.problems.len());
        ExitCode::FAILURE
    }
}
