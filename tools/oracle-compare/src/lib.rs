//! Reference results of the official validation process.
//!
//! Development tooling only. It runs the official files of a locally supplied
//! package through Xerces and Saxon-HE and compares the outcome with a recorded
//! baseline. The test `end_to_end` compares StrictInvoice with the same process,
//! also for altered copies of the examples.
//!
//! For XRechnung it runs the KoSIT validator with the official configuration, as
//! a comparison oracle, and records a compact baseline of its results.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Path of the official ZIP. Without it, the check is skipped.
pub const PACKAGE_VARIABLE: &str = "STRICTINVOICE_ZUGFERD_PACKAGE";
/// Directory with the three Saxon-HE JAR files.
pub const SAXON_VARIABLE: &str = "STRICTINVOICE_SAXON_DIR";
/// Optional path of the `java` program, version 17 or later.
pub const JAVA_VARIABLE: &str = "STRICTINVOICE_JAVA";

mod compare;
mod expressions;
mod functions;
mod kosit;
mod kosit_altered;

pub use compare::{Comparison, compare_altered};
pub use functions::{
    CASES, Case, EXPRESSIONS, FunctionSetup, SCHEMATRON_VARIABLE, cases, cases_document,
    functions_baseline_path,
};
pub use kosit::{
    CEN_VARIABLE, CONFIGURATION_VARIABLE, GROUPS, KositSetup, TESTSUITE_INVOICES,
    TESTSUITE_VARIABLE, VALIDATOR_VARIABLE, kosit_baseline_path, kosit_fired_path, kosit_problems,
    split_fired,
};
pub use kosit_altered::{
    KositComparison, XRECHNUNG_SCHEMATRON_VARIABLE, compare_kosit_altered, kosit_coverage_path,
    kosit_known_differences_path, kosit_validator,
};

const JARS: [&str; 3] = [
    "Saxon-HE-12.9.jar",
    "xmlresolver-5.3.3.jar",
    "xmlresolver-5.3.3-data.jar",
];

/// Number of official Factur-X examples.
pub const EXAMPLES: usize = 57;

/// The table in `docs/ARCHITECTURE.md`, section 8: end of the example name,
/// rules in the profile, distinct rules fired, rule firings, check instances.
pub const DOCUMENTED: [(&str, [usize; 4]); 6] = [
    ("/MINIMUM_Rechnung.xml", [39, 27, 27, 54]),
    ("/BASIC-WL_Einfach.xml", [179, 45, 47, 129]),
    ("/B01_01_Einfach.xml", [248, 70, 71, 187]),
    ("/E05_01_Einfach.xml", [373, 75, 108, 279]),
    ("/E19_01_Rabatte.xml", [373, 97, 185, 444]),
    ("/X19_01_Warenrechnung.xml", [982, 127, 306, 679]),
];

/// Where the official files and programs are.
#[derive(Debug)]
pub struct Setup {
    package: PathBuf,
    saxon: PathBuf,
    java: OsString,
}

impl Setup {
    /// Reads the environment. `Ok(None)` means that no package was supplied.
    /// A package without the other requirements is an error, not a skip.
    pub fn from_environment() -> Result<Option<Self>, String> {
        let Some(package) = std::env::var_os(PACKAGE_VARIABLE) else {
            return Ok(None);
        };
        let package = PathBuf::from(package);
        if !package.is_file() {
            return Err(format!("{PACKAGE_VARIABLE} does not name a file"));
        }
        let saxon = std::env::var_os(SAXON_VARIABLE)
            .map(PathBuf::from)
            .ok_or_else(|| format!("{PACKAGE_VARIABLE} is set, but {SAXON_VARIABLE} is not"))?;
        for jar in JARS {
            if !saxon.join(jar).is_file() {
                return Err(format!("{SAXON_VARIABLE} has no {jar}"));
            }
        }
        let java = std::env::var_os(JAVA_VARIABLE).unwrap_or_else(|| "java".into());
        Ok(Some(Self {
            package,
            saxon,
            java,
        }))
    }

    /// Runs the official validation and returns its result lines.
    pub fn run(&self) -> Result<String, String> {
        let output = self
            .java()?
            .output()
            .map_err(|error| format!("cannot run Java: {error}"))?;
        let messages = String::from_utf8_lossy(&output.stderr);
        if !output.status.success() {
            return Err(format!(
                "the official validation failed to run:\n{messages}"
            ));
        }
        eprint!("{messages}");
        String::from_utf8(output.stdout).map_err(|error| error.to_string())
    }

    /// Runs the official validation on altered copies of the examples, which are
    /// made in memory, and gives each result line to `take`. A line can be
    ///
    /// - `source`: a profile, as in the baseline. What follows belongs to it.
    /// - `assertion`: profile, line in the rule file, ID, and why it can never
    ///   fail, if that is known.
    /// - `original`: an example in hexadecimal digits.
    /// - any other: a label, the outcome, distinct rules, firings, check instances,
    ///   errors, warnings, and the altered copy of the original before: bytes from
    ///   its start, new bytes, and bytes from its end.
    pub(crate) fn run_altered(&self, mut take: impl FnMut(String)) -> Result<(), String> {
        let mut command = self.java()?;
        command.arg("altered").stderr(Stdio::piped());
        let mut child = command
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|error| format!("cannot run Java: {error}"))?;
        let output = child.stdout.take().ok_or("Java has no output")?;
        let mut messages = child.stderr.take().ok_or("Java has no error output")?;
        // Read at the same time, because Java waits when nobody reads.
        let messages = std::thread::spawn(move || {
            let mut text = Vec::new();
            messages.read_to_end(&mut text).map(|_| text)
        });
        for line in BufReader::new(output).lines() {
            take(line.map_err(|error| error.to_string())?);
        }
        let status = child.wait().map_err(|error| error.to_string())?;
        if !status.success() {
            // Saxon also writes about each error in an invoice, so only the end is shown.
            let text = match messages.join() {
                Ok(Ok(text)) => String::from_utf8_lossy(&text).into_owned(),
                _ => "its messages cannot be read".to_owned(),
            };
            let lines: Vec<_> = text.lines().collect();
            let last = lines
                .get(lines.len().saturating_sub(20)..)
                .unwrap_or_default();
            return Err(format!(
                "the official validation of altered examples failed to run:\n{}",
                last.join("\n")
            ));
        }
        Ok(())
    }

    /// Path of the official ZIP.
    pub fn package(&self) -> &Path {
        &self.package
    }

    fn java(&self) -> Result<Command, String> {
        let class_path = std::env::join_paths(JARS.iter().map(|jar| self.saxon.join(jar)))
            .map_err(|error| error.to_string())?;
        let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("java/OfficialRun.java");
        let mut command = Command::new(&self.java);
        command
            .arg("-cp")
            .arg(class_path)
            .arg(program)
            .arg(&self.package);
        Ok(command)
    }
}

/// File of the recorded baseline.
pub fn baseline_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("baseline/zugferd-2.5.2.tsv")
}

/// File with the assertions that no example and no altered copy makes fail.
pub fn coverage_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("baseline/coverage.tsv")
}

/// File with the differences that the XPath standard allows, written by hand.
pub fn known_differences_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("baseline/known-differences.tsv")
}

/// Lines that differ, with `-` for the baseline and `+` for the new result.
pub fn differences(baseline: &str, actual: &str) -> Vec<String> {
    let expected: Vec<&str> = baseline.lines().filter(|l| !l.starts_with('#')).collect();
    let found: Vec<&str> = actual.lines().collect();
    let missing = expected.iter().filter(|line| !found.contains(line));
    let added = found.iter().filter(|line| !expected.contains(line));
    let mut result: Vec<String> = missing.map(|line| format!("- {line}")).collect();
    result.extend(added.map(|line| format!("+ {line}")));
    if result.is_empty() && expected != found {
        result.push("the same lines occur in another order or number".into());
    }
    result
}

/// Checks a result against what the project documents state.
pub fn documentation_problems(result: &str) -> Vec<String> {
    let rows: Vec<Vec<&str>> = result.lines().map(|l| l.split('\t').collect()).collect();
    let mut problems = Vec::new();

    let examples: Vec<&Vec<&str>> = rows.iter().filter(|r| r[0] == "example").collect();
    if examples.len() != EXAMPLES {
        problems.push(format!("{} examples, not {EXAMPLES}", examples.len()));
    }
    for row in &examples {
        // Fields: kind, profile, name, hash, XSD, distinct rules, firings,
        // check instances, failed errors, failed warnings, reports.
        if row.len() != 11 || row[4] != "xsd-valid" || row[8] != "-" || row[10] != "0" {
            problems.push(format!("not valid in the official run: {}", row.join(" ")));
        }
    }
    for row in rows.iter().filter(|r| r[0] == "source") {
        if row.last() != Some(&"xslt-tests-equal") {
            problems.push(format!("{}: XSLT and Schematron differ", row[1]));
        }
    }
    for (name, expected) in DOCUMENTED {
        let found = examples
            .iter()
            .find(|row| row.len() == 11 && row[2].ends_with(name))
            .and_then(|row| {
                let rules = rows.iter().find(|r| r[0] == "source" && r[1] == row[1])?;
                let number = |text: &str| text.parse::<usize>().ok();
                Some([
                    number(rules.get(3)?)?,
                    number(row[5])?,
                    number(row[6])?,
                    number(row[7])?,
                ])
            });
        if found != Some(expected) {
            problems.push(format!("{name}: {found:?}, documented as {expected:?}"));
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_results_have_no_differences() {
        assert!(differences("# note\na\tb\n", "a\tb\n").is_empty());
    }

    #[test]
    fn changed_missing_and_reordered_lines_are_reported() {
        assert_eq!(differences("a\nb\n", "a\nc\n"), ["- b", "+ c"]);
        assert_eq!(differences("a\nb\n", "b\na\n").len(), 1);
        assert_eq!(differences("a\n", "a\na\n").len(), 1);
    }

    #[test]
    fn the_recorded_baseline_matches_the_documents() {
        let text = std::fs::read_to_string(baseline_path()).expect("baseline");
        let lines: Vec<&str> = text.lines().filter(|l| !l.starts_with('#')).collect();
        assert_eq!(
            documentation_problems(&lines.join("\n")),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_wrong_count_or_failure_contradicts_the_documents() {
        let text = std::fs::read_to_string(baseline_path()).expect("baseline");
        let lines: Vec<&str> = text.lines().filter(|l| !l.starts_with('#')).collect();
        let text = lines.join("\n");
        let wrong_count = text.replace("\t108\t279\t", "\t108\t278\t");
        assert_eq!(documentation_problems(&wrong_count).len(), 1);
        let wrong_xsd = text.replacen("xsd-valid", "xsd-violations:1", 1);
        assert!(!documentation_problems(&wrong_xsd).is_empty());
        assert!(!documentation_problems("").is_empty());
    }
}
