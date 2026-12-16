//! The real workspace passes, and each kind of forbidden edge is rejected.

// Clippy exempts only `#[test]` functions, not their helpers.
#![allow(clippy::expect_used)]

mod fixture;

use std::path::Path;

use layer_check::{check, read_metadata};

fn problems(test: &str, extra: &[(&str, &str)], without: Option<(&str, &str)>) -> Vec<String> {
    let manifest = fixture::workspace(test, extra, without);
    check(&read_metadata(&manifest).expect("fixture metadata")).problems
}

#[test]
fn this_workspace_has_the_documented_graph() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml");
    let outcome = check(&read_metadata(&manifest).expect("metadata"));
    assert_eq!(outcome.problems, Vec::<String>::new());
}

#[test]
fn the_documented_graph_is_accepted() {
    assert_eq!(problems("accepted", &[], None), Vec::<String>::new());
}

#[test]
fn a_forbidden_workspace_edge_is_rejected() {
    assert_eq!(
        problems(
            "workspace_edge",
            &[(
                "strictinvoice-package",
                "strictinvoice-rules = { path = \"../strictinvoice-rules\" }"
            )],
            None
        ),
        ["strictinvoice-package: forbidden workspace normal dependency `strictinvoice-rules`"]
    );
}

#[test]
fn a_forbidden_external_edge_is_rejected() {
    assert_eq!(
        problems(
            "external_edge",
            &[("strictinvoice-rules", "roxmltree = \"0.21\"")],
            None
        ),
        ["strictinvoice-rules: forbidden external normal dependency `roxmltree`"]
    );
}

#[test]
fn a_permitted_external_edge_is_accepted() {
    assert_eq!(
        problems(
            "permitted_external",
            &[("strictinvoice-xml", "roxmltree = \"0.21\"")],
            None
        ),
        Vec::<String>::new()
    );
}

#[test]
fn dev_build_and_target_dependencies_are_checked() {
    assert_eq!(
        problems(
            "other_kinds",
            &[(
                "strictinvoice-xml",
                "[dev-dependencies]\nzip = \"9\"\n\
                 [build-dependencies]\nregex = \"1\"\n\
                 [target.'cfg(unix)'.dependencies]\nsha2 = \"0.11\""
            )],
            None
        )
        .len(),
        3
    );
}

#[test]
fn renaming_does_not_hide_an_edge() {
    assert_eq!(
        problems(
            "renamed",
            &[(
                "strictinvoice",
                "harmless = { package = \"zip\", version = \"9\" }"
            )],
            None
        ),
        ["strictinvoice: forbidden external normal dependency `zip`"]
    );
}

#[test]
fn a_permitted_crate_from_another_source_is_rejected() {
    assert_eq!(
        problems(
            "other_source",
            &[(
                "strictinvoice-xml",
                "roxmltree = { git = \"https://example.invalid/roxmltree\" }"
            )],
            None
        ),
        ["strictinvoice-xml: external normal dependency `roxmltree` does not come from crates.io"]
    );
}

#[test]
fn a_missing_documented_edge_is_rejected() {
    assert_eq!(
        problems(
            "missing_edge",
            &[],
            Some(("strictinvoice-rules", "strictinvoice-xml"))
        ),
        ["strictinvoice-rules: documented workspace dependency `strictinvoice-xml` is missing"]
    );
}

#[test]
fn unknown_and_missing_members_are_rejected() {
    let metadata = serde_json::json!({"packages": [{"name": "other", "dependencies": []}]});
    let problems = check(&metadata).problems;
    assert!(problems.contains(&"other: not a known workspace member".to_string()));
    assert!(problems.contains(&"strictinvoice: missing from the workspace".to_string()));
}
