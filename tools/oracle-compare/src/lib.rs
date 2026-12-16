//! Reference results of the official validation process.
//!
//! Development tooling only. It runs the official files of a locally supplied
//! package through Xerces and Saxon-HE and compares the outcome with a recorded
//! baseline. The test `end_to_end` compares StrictInvoice with the same process.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Path of the official ZIP. Without it, the check is skipped.
pub const PACKAGE_VARIABLE: &str = "STRICTINVOICE_ZUGFERD_PACKAGE";
/// Directory with the three Saxon-HE JAR files.
pub const SAXON_VARIABLE: &str = "STRICTINVOICE_SAXON_DIR";
/// Optional path of the `java` program, version 17 or later.
pub const JAVA_VARIABLE: &str = "STRICTINVOICE_JAVA";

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
        self.java(&[])
    }

    /// Runs the official validation on altered copies of the EN 16931 examples,
    /// which are made in memory. A line `original` has an example in hexadecimal
    /// digits. The lines after it have a label, the outcome, distinct rules,
    /// firings, check instances, errors, warnings, and the altered copy: bytes
    /// from the start of the original, new bytes, and bytes from its end.
    pub fn run_altered(&self) -> Result<String, String> {
        self.java(&["altered"])
    }

    /// Path of the official ZIP.
    pub fn package(&self) -> &Path {
        &self.package
    }

    fn java(&self, arguments: &[&str]) -> Result<String, String> {
        let class_path = std::env::join_paths(JARS.iter().map(|jar| self.saxon.join(jar)))
            .map_err(|error| error.to_string())?;
        let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("java/OfficialRun.java");
        let output = Command::new(&self.java)
            .arg("-cp")
            .arg(class_path)
            .arg(program)
            .arg(&self.package)
            .args(arguments)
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
}

/// File of the recorded baseline.
pub fn baseline_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("baseline/zugferd-2.5.2.tsv")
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
