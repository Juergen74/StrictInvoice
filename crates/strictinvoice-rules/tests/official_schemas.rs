//! Compiles the official schemas and validates the official examples. Skipped
//! with a message when no extracted package is supplied. The package is a ZIP,
//! and this crate must not read ZIP files, so it takes the folder from disk.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use strictinvoice_rules::xsd::Schema;
use strictinvoice_xml::{Document, Limits};

const VARIABLE: &str = "STRICTINVOICE_ZUGFERD_FOLDER";
/// Factur-X examples of each profile in ZUGFeRD 2.5.2, all of them valid. The
/// folders of schemas and examples begin with the same digit.
const EXAMPLES: [(&str, usize); 5] = [("0", 2), ("1", 2), ("2", 3), ("3", 25), ("4", 25)];

fn main() -> ExitCode {
    let Some(folder) = std::env::var_os(VARIABLE) else {
        println!("SKIPPED official_schemas: {VARIABLE} is not set");
        return ExitCode::SUCCESS;
    };
    match run(Path::new(&folder)) {
        Ok(nodes) => {
            println!("ok official_schemas: 5 schemas, 57 examples, {nodes} nodes valid");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("FAILED official_schemas: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(folder: &Path) -> Result<usize, String> {
    let mut nodes = 0;
    for (digit, expected) in EXAMPLES {
        let mut files = BTreeMap::new();
        for path in files_below(&profile(&folder.join("Schema"), digit)?, "xsd")? {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            files.insert(name.into_owned(), read(&path)?);
        }
        let schema = Schema::compile(&files);
        let list = match &schema {
            Ok(schema) => schema.problems(),
            Err(problems) => problems,
        };
        if !list.is_empty() {
            let list: Vec<_> = list.iter().map(ToString::to_string).collect();
            return Err(list.join("\n"));
        }
        let Ok(schema) = schema else {
            return Err(format!("profile {digit} has no schema"));
        };

        let mut count = 0;
        for path in files_below(&profile(&folder.join("Beispiele"), digit)?, "xml")? {
            let bytes = read(&path)?;
            let document = Document::parse(&bytes, &Limits::default())
                .map_err(|error| format!("{}: {error}", path.display()))?;
            let outcome = schema.validate(&document);
            if !outcome.is_valid() {
                return Err(format!("{}: {outcome:?}", path.display()));
            }
            nodes += outcome.nodes;
            count += 1;
        }
        if count != expected {
            return Err(format!(
                "{count} examples of profile {digit}, not {expected}"
            ));
        }
    }
    Ok(nodes)
}

fn profile(folder: &Path, digit: &str) -> Result<PathBuf, String> {
    let mut entries = entries(folder)?.into_iter();
    let found = entries.find(|path| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        path.is_dir() && name.starts_with(digit)
    });
    found.ok_or_else(|| format!("{}: no folder for profile {digit}", folder.display()))
}

fn files_below(folder: &Path, extension: &str) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    for path in entries(folder)? {
        if path.is_dir() {
            files.extend(files_below(&path, extension)?);
        } else if path.extension().is_some_and(|found| found == extension) {
            files.push(path);
        }
    }
    Ok(files)
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|error| format!("{}: {error}", path.display()))
}

fn entries(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let read = || -> std::io::Result<Vec<PathBuf>> {
        fs::read_dir(folder)?
            .map(|entry| Ok(entry?.path()))
            .collect()
    };
    read().map_err(|error| format!("{}: {error}", folder.display()))
}
