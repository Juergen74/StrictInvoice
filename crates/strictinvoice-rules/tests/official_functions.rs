//! Runs the XSLT functions of the XRechnung rules that a rule can reach,
//! `xr:checkIBAN`, `u:slack` and `u:decimalOrZero`, on the generated values of
//! the baseline that `oracle-compare functions-record` writes, and compares
//! each result with Saxon's. Skipped with a message when no extracted
//! XRechnung Schematron release is supplied.
//!
//! The official rule file is compiled as it is, with one more pattern added in
//! memory that calls each function as the baseline's expression does and
//! asserts that the result is Saxon's. Where Saxon stopped with an error, the
//! check must have no answer, with the same error code.
//!
//! The calling expressions and the number of cases come from the definition
//! that `oracle-compare` itself uses, and the baseline must hold exactly
//! those expressions, so a changed baseline cannot change what is tested.

mod corpus;
/// The definition of `oracle-compare`, compiled here because a dependency on
/// that tool would break the layering.
#[path = "../../../tools/oracle-compare/src/expressions.rs"]
mod oracle;

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

use strictinvoice_rules::schematron::{GapReason, Schematron};
use strictinvoice_xml::{Document, Limits};

use corpus::{baseline, files_below, list, read};

const XRECHNUNG: &str = "STRICTINVOICE_XRECHNUNG_SCHEMATRON_FOLDER";
const RULES: &str = "cii/XRechnung-CII-validation.sch";
const BASELINE: &str = "xrechnung-functions-2.6.0.tsv";
const STEPS: u64 = 200_000_000;

fn main() -> ExitCode {
    let Some(folder) = std::env::var_os(XRECHNUNG) else {
        println!("SKIPPED official_functions: {XRECHNUNG} is not set");
        return ExitCode::SUCCESS;
    };
    match run(Path::new(&folder)) {
        Ok(message) => {
            println!("ok official_functions: {message}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("FAILED official_functions: {error}");
            ExitCode::FAILURE
        }
    }
}

struct Case {
    function: String,
    result: String,
    values: Vec<String>,
}

fn run(folder: &Path) -> Result<String, String> {
    let (expressions, cases) = read_baseline()?;
    let expected: Expressions = oracle::EXPRESSIONS
        .iter()
        .map(|(function, expression)| ((*function).to_owned(), (*expression).to_owned()))
        .collect();
    if expressions != expected {
        return Err(format!(
            "the baseline's expressions are not those of oracle-compare:\n\
             baseline:       {expressions:?}\n\
             oracle-compare: {expected:?}"
        ));
    }
    for (function, count) in oracle::CASES {
        let found = cases.iter().filter(|it| it.function == function).count();
        if found != count {
            return Err(format!(
                "the baseline has {found} cases of {function}, not {count}"
            ));
        }
    }
    if cases.len() != oracle::CASES.iter().map(|it| it.1).sum::<usize>() {
        return Err(format!(
            "the baseline has cases of other functions: {}",
            cases.len()
        ));
    }

    let folder = folder.join("schematron");
    let mut files = BTreeMap::new();
    for extension in ["sch", "xml"] {
        for path in files_below(&folder, extension)? {
            let relative = path
                .strip_prefix(&folder)
                .map_err(|error| error.to_string())?;
            let relative = relative.to_string_lossy().replace('\\', "/");
            files.insert(relative, read(&path)?);
        }
    }
    let rules = files
        .get_mut(RULES)
        .ok_or_else(|| format!("the release has no {RULES}"))?;
    let text = String::from_utf8(rules.clone()).map_err(|error| error.to_string())?;
    let end = text
        .rfind("</schema>")
        .ok_or("the rule file does not end its schema")?;
    *rules = format!("{}{}{}", &text[..end], pattern(&expressions), &text[end..]).into_bytes();

    let schematron = Schematron::compile(RULES, &files).map_err(|problems| list(&problems))?;
    if !schematron.problems().is_empty() {
        return Err(format!("problems:\n{}", list(schematron.problems())));
    }
    let text = document(&cases);
    let document =
        Document::parse(text.as_bytes(), &Limits::default()).map_err(|error| error.to_string())?;
    let outcome = schematron.run(&document, STEPS);
    if let Some(gap) = &outcome.stage_gap {
        return Err(format!("the run stopped: {gap:?}"));
    }

    // What StrictInvoice says at each case, by the place of its element.
    let mut found: BTreeMap<usize, String> = BTreeMap::new();
    for failure in &outcome.failures {
        if failure.check.id.starts_with("si-") {
            let text = format!("{:?}", failure.message);
            found.insert(failure.node.position().byte, text);
        }
    }
    for gap in &outcome.check_gaps {
        if gap.check.id.starts_with("si-") {
            let text = match &gap.reason {
                GapReason::DynamicError(code, _) => format!("error {code}"),
                other => format!("{other:?}"),
            };
            found.insert(gap.node.position().byte, text);
        }
    }
    let elements = document.root_element().children();
    let elements: Vec<_> = elements.filter(|it| it.name().is_some()).collect();
    if elements.len() != cases.len() {
        return Err("the cases are not all in the document".into());
    }
    let mut differences = Vec::new();
    let mut errors = 0;
    for (case, element) in cases.iter().zip(&elements) {
        let ours = found.get(&element.position().byte);
        let equal = match (case.result.starts_with("error "), ours) {
            (false, None) => true,
            (true, Some(ours)) => *ours == case.result,
            _ => false,
        };
        errors += usize::from(case.result.starts_with("error "));
        if !equal {
            differences.push(format!(
                "{} {:?}: Saxon {:?}, StrictInvoice {}",
                case.function,
                case.values,
                case.result,
                ours.map_or("the same value", String::as_str)
            ));
        }
    }
    if !differences.is_empty() {
        return Err(format!(
            "{} of {} results differ:\n{}",
            differences.len(),
            cases.len(),
            differences.join("\n")
        ));
    }
    Ok(format!(
        "the {} reachable functions give Saxon's result for all {} generated cases, \
         {errors} of them the same error",
        expressions.len(),
        cases.len()
    ))
}

type Expressions = BTreeMap<String, String>;

fn read_baseline() -> Result<(Expressions, Vec<Case>), String> {
    let mut expressions = BTreeMap::new();
    let mut cases = Vec::new();
    for line in baseline(BASELINE)?.lines() {
        if line.starts_with('#') {
            continue;
        }
        let fields: Vec<String> = line.split('\t').map(unescape).collect();
        match fields.as_slice() {
            [kind, function, expression] if kind == "expression" => {
                if expressions
                    .insert(function.clone(), expression.clone())
                    .is_some()
                {
                    return Err(format!("the baseline has two expressions for {function}"));
                }
            }
            [kind, function, result, values @ ..] if kind == "case" => cases.push(Case {
                function: function.clone(),
                result: result.clone(),
                values: values.to_vec(),
            }),
            _ => return Err(format!("malformed baseline line: {line}")),
        }
    }
    Ok((expressions, cases))
}

fn unescape(field: &str) -> String {
    let mut text = String::new();
    let mut chars = field.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            text.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => text.push('\t'),
            Some('n') => text.push('\n'),
            Some('r') => text.push('\r'),
            Some(other) => text.push(other),
            None => text.push('\\'),
        }
    }
    text
}

/// A rule for each function that asserts Saxon's result, which is in `r`.
fn pattern(expressions: &Expressions) -> String {
    let mut text = String::from("<pattern id='strictinvoice-functions'>");
    for (function, expression) in expressions {
        let expression = escape(expression);
        text.push_str(&format!(
            "<rule context=\"/cases/c[@f = '{function}']\">\
             <assert id='si-{function}' test=\"{expression} = string(@r)\">\
             <value-of select=\"{expression}\"/></assert></rule>"
        ));
    }
    text.push_str("</pattern>");
    text
}

/// The cases, as `oracle-compare` gives them to Saxon, with Saxon's result.
fn document(cases: &[Case]) -> String {
    let mut text = String::from("<cases>");
    for case in cases {
        text.push_str(&format!(
            "<c f=\"{}\" r=\"{}\">",
            case.function,
            escape(&case.result)
        ));
        for value in &case.values {
            text.push_str(&format!("<v>{}</v>", escape(value)));
        }
        text.push_str("</c>");
    }
    text.push_str("</cases>");
    text
}

fn escape(text: &str) -> String {
    let mut escaped = String::new();
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\t' | '\n' | '\r' => escaped.push_str(&format!("&#{};", u32::from(c))),
            _ => escaped.push(c),
        }
    }
    escaped
}
