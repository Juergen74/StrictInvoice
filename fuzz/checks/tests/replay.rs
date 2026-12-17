//! Replays the saved inputs in fuzz/regressions on stable Rust. Each one once
//! made a target fail. Validation inputs need the official package, or the
//! KoSIT configuration, and are skipped without it.

use std::fs;
use std::path::Path;

type Check = fn(&[u8]);

#[test]
fn saved_inputs_pass() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../regressions");
    let targets: [(&str, Check); 5] = [
        ("xml", checks::xml),
        ("xpath", checks::xpath),
        ("package", checks::package),
        ("validate", checks::validate),
        ("kosit", checks::kosit),
    ];
    let mut replayed = 0;
    for (target, check) in targets {
        let Ok(entries) = fs::read_dir(folder.join(target)) else {
            continue;
        };
        let mut inputs: Vec<_> = entries.filter_map(Result::ok).map(|it| it.path()).collect();
        inputs.retain(|path| path.file_name().is_some_and(|name| name != ".gitkeep"));
        inputs.sort();
        if target == "validate" && !inputs.is_empty() && !checks::has_package() {
            println!(
                "SKIPPED {} validation inputs: STRICTINVOICE_ZUGFERD_PACKAGE is not set",
                inputs.len()
            );
            continue;
        }
        if target == "kosit" && !inputs.is_empty() && !checks::has_kosit() {
            println!(
                "SKIPPED {} KoSIT inputs: STRICTINVOICE_KOSIT_CONFIGURATION is not set",
                inputs.len()
            );
            continue;
        }
        for input in inputs {
            let data =
                fs::read(&input).unwrap_or_else(|error| panic!("{}: {error}", input.display()));
            println!("{target}: {}", input.display());
            check(&data);
            replayed += 1;
        }
    }
    println!("{replayed} inputs replayed");
}
