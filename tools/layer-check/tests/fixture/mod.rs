//! Writes a small workspace with the documented graph, plus chosen mistakes.

use std::fs;
use std::path::{Path, PathBuf};

use layer_check::RULES;

/// A workspace in the target directory. `extra` adds lines to the manifest of
/// one member, and `without` drops one documented edge.
pub fn workspace(test: &str, extra: &[(&str, &str)], without: Option<(&str, &str)>) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
    let mut members = String::new();
    for rule in RULES {
        members.push_str(&format!("\"{}\", ", rule.name));
        let mut manifest = format!(
            "[package]\nname = \"{}\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\
             publish = false\n\n[dependencies]\n",
            rule.name
        );
        for dependency in rule.workspace {
            if without != Some((rule.name, *dependency)) {
                manifest.push_str(&format!(
                    "{dependency} = {{ path = \"../{dependency}\" }}\n"
                ));
            }
        }
        for (_, lines) in extra.iter().filter(|(member, _)| *member == rule.name) {
            manifest.push_str(lines);
            manifest.push('\n');
        }
        write(&root.join(rule.name).join("Cargo.toml"), &manifest);
        write(&root.join(rule.name).join("src/lib.rs"), "");
    }
    write(
        &root.join("Cargo.toml"),
        &format!("[workspace]\nresolver = \"3\"\nmembers = [{members}]\n"),
    );
    root.join("Cargo.toml")
}

pub fn write(path: &Path, text: &str) {
    let parent = path.parent().expect("a file has a parent");
    fs::create_dir_all(parent).expect("create fixture directory");
    fs::write(path, text).expect("write fixture file");
}
