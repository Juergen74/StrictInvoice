//! Mechanical enforcement of the dependency graph in `docs/ARCHITECTURE.md`,
//! section 4, based on `cargo metadata`.
//!
//! Workspace edges must match [`RULES`] exactly: a missing edge is an error
//! too. External crates must be permitted for the crate that uses them. A
//! permitted external crate that is not used yet is reported as a note.
//! Normal, dev, build and target-specific dependencies are all checked.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use serde_json::Value;

/// The dependencies one workspace member may have.
#[derive(Debug, Clone, Copy)]
pub struct Rule {
    pub name: &'static str,
    /// Exactly these workspace members.
    pub workspace: &'static [&'static str],
    /// At most these external crates.
    pub external: &'static [&'static str],
}

/// The graph of `docs/ARCHITECTURE.md`, section 4, and the development tools.
pub const RULES: &[Rule] = &[
    Rule {
        name: "strictinvoice",
        workspace: &[
            "strictinvoice-package",
            "strictinvoice-rules",
            "strictinvoice-xml",
        ],
        external: &[],
    },
    Rule {
        name: "strictinvoice-package",
        workspace: &["strictinvoice-xml"],
        external: &["sha2", "zip"],
    },
    Rule {
        name: "strictinvoice-rules",
        workspace: &["strictinvoice-xml", "strictinvoice-xpath"],
        external: &[],
    },
    Rule {
        name: "strictinvoice-xpath",
        workspace: &["strictinvoice-xml"],
        external: &["bigdecimal", "regex"],
    },
    Rule {
        name: "strictinvoice-xml",
        workspace: &[],
        external: &["roxmltree"],
    },
    Rule {
        name: "layer-check",
        workspace: &[],
        external: &["serde_json"],
    },
    // Gets the edge to `strictinvoice` when there is a validator to compare.
    Rule {
        name: "oracle-compare",
        workspace: &[],
        external: &[],
    },
];

const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";

/// What a check found.
#[derive(Debug, Default)]
pub struct Outcome {
    /// Violations. Any entry means failure.
    pub problems: Vec<String>,
    /// The edges that were found, as `from -> to`.
    pub edges: Vec<String>,
    /// Permitted external crates that are not used yet.
    pub unused: Vec<String>,
}

/// Runs `cargo metadata` for a manifest, without resolving dependencies.
pub fn read_metadata(manifest: &Path) -> Result<Value, String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .arg("--manifest-path")
        .arg(manifest)
        .output()
        .map_err(|error| format!("cannot run cargo metadata: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("cargo metadata is not valid JSON: {error}"))
}

/// Compares the metadata of a workspace with [`RULES`].
pub fn check(metadata: &Value) -> Outcome {
    let mut outcome = Outcome::default();
    let Some(packages) = metadata["packages"].as_array() else {
        outcome.problems.push("metadata has no packages".into());
        return outcome;
    };
    for rule in RULES {
        if !packages.iter().any(|p| p["name"] == rule.name) {
            outcome
                .problems
                .push(format!("{}: missing from the workspace", rule.name));
        }
    }
    for package in packages {
        let name = package["name"].as_str().unwrap_or("?");
        match RULES.iter().find(|rule| rule.name == name) {
            Some(rule) => check_package(rule, package, &mut outcome),
            None => outcome
                .problems
                .push(format!("{name}: not a known workspace member")),
        }
    }
    outcome
}

fn check_package(rule: &Rule, package: &Value, outcome: &mut Outcome) {
    let name = rule.name;
    let Some(dependencies) = package["dependencies"].as_array() else {
        outcome
            .problems
            .push(format!("{name}: metadata has no dependency list"));
        return;
    };
    let mut seen = BTreeSet::new();
    for dependency in dependencies {
        // `name` is the real package name, also when the dependency is renamed.
        let target = dependency["name"].as_str().unwrap_or("?");
        let kind = dependency["kind"].as_str().unwrap_or("normal");
        let is_member =
            dependency["path"].is_string() && RULES.iter().any(|rule| rule.name == target);
        let permitted = if is_member {
            rule.workspace.contains(&target)
        } else {
            if dependency["source"].as_str() != Some(CRATES_IO) {
                outcome.problems.push(format!(
                    "{name}: external {kind} dependency `{target}` does not come from crates.io"
                ));
            }
            rule.external.contains(&target)
        };
        if !permitted {
            let origin = if is_member { "workspace" } else { "external" };
            outcome.problems.push(format!(
                "{name}: forbidden {origin} {kind} dependency `{target}`"
            ));
        }
        if seen.insert(target) {
            outcome.edges.push(format!("{name} -> {target}"));
        }
    }
    for expected in rule.workspace {
        if !seen.contains(expected) {
            outcome.problems.push(format!(
                "{name}: documented workspace dependency `{expected}` is missing"
            ));
        }
    }
    for allowed in rule.external {
        if !seen.contains(allowed) {
            outcome.unused.push(format!("{name} -> {allowed}"));
        }
    }
}
