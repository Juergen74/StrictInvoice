//! Compiles every expression of the official Schematron files. Skipped with a
//! message when no extracted package is supplied. The package is a ZIP, and this
//! crate must not read ZIP files, so it takes the folder `Schema` from disk.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use strictinvoice_xml::{Document, Limits, Name, Node};
use strictinvoice_xpath::{Expression, StaticContext};

const VARIABLE: &str = "STRICTINVOICE_ZUGFERD_FOLDER";
const SCHEMATRON: &str = "http://purl.oclc.org/dsdl/schematron";
/// Tests, contexts and variable values in the five files of ZUGFeRD 2.5.2.
const EXPRESSIONS: usize = 5153;

fn main() -> ExitCode {
    let Some(folder) = std::env::var_os(VARIABLE) else {
        println!("SKIPPED official_expressions: {VARIABLE} is not set");
        return ExitCode::SUCCESS;
    };
    match run(Path::new(&folder)) {
        Ok(()) => {
            println!("ok official_expressions: {EXPRESSIONS} expressions compiled");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("FAILED official_expressions: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(folder: &Path) -> Result<(), String> {
    let mut count = 0;
    let mut problems = Vec::new();
    for profile in entries(&folder.join("Schema"))? {
        if !profile.is_dir() {
            continue;
        }
        for file in entries(&profile)? {
            if file.extension().is_some_and(|extension| extension == "sch") {
                let bytes = fs::read(&file).map_err(|error| error.to_string())?;
                let limits = Limits::default();
                let document = Document::parse(&bytes, &limits)
                    .map_err(|error| format!("{}: {error}", file.display()))?;
                count += check(&document, &file, &mut problems);
            }
        }
    }
    if !problems.is_empty() {
        return Err(problems.join("\n"));
    }
    if count != EXPRESSIONS {
        return Err(format!("{count} expressions, not {EXPRESSIONS}"));
    }
    Ok(())
}

fn entries(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let read = || -> std::io::Result<Vec<PathBuf>> {
        fs::read_dir(folder)?
            .map(|entry| Ok(entry?.path()))
            .collect()
    };
    read().map_err(|error| format!("{}: {error}", folder.display()))
}

fn check(document: &Document<'_>, file: &Path, problems: &mut Vec<String>) -> usize {
    let mut namespaces = BTreeMap::new();
    for node in document.root().descendants_or_self() {
        if is(&node, "ns")
            && let (Some(prefix), Some(uri)) = (attribute(&node, "prefix"), attribute(&node, "uri"))
        {
            namespaces.insert(prefix, uri);
        }
    }
    let mut count = 0;
    let mut compile = |node: &Node<'_, '_>, name: &str, variables: &[&str]| {
        let Some(source) = attribute(node, name) else {
            return;
        };
        count += 1;
        let context = StaticContext {
            namespaces: &namespaces,
            variables,
            functions: None,
        };
        if let Err(error) = Expression::compile(&source, &context) {
            let line = node.position().line;
            problems.push(format!("{}:{line}: {name}: {error}", file.display()));
        }
    };
    for rule in document.root().descendants_or_self() {
        if !is(&rule, "rule") {
            continue;
        }
        compile(&rule, "context", &[]);
        let mut variables: Vec<String> = Vec::new();
        for child in rule.children() {
            let known: Vec<&str> = variables.iter().map(String::as_str).collect();
            if is(&child, "let") {
                compile(&child, "value", &known);
                variables.extend(attribute(&child, "name"));
            } else {
                compile(&child, "test", &known);
            }
        }
    }
    count
}

fn is(node: &Node<'_, '_>, local: &str) -> bool {
    node.name()
        == Some(Name {
            namespace: Some(SCHEMATRON),
            local,
        })
}

fn attribute(node: &Node<'_, '_>, local: &str) -> Option<String> {
    let wanted = Name {
        namespace: None,
        local,
    };
    let mut attributes = node.attributes();
    let found = attributes.find(|attribute| attribute.name() == Some(wanted))?;
    Some(found.string_value().into_owned())
}
