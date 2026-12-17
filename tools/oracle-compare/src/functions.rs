//! The XSLT functions of the XRechnung rules that a rule can reach, run by
//! Saxon-HE on generated values.
//!
//! Saxon runs the compiled XSLT of the XRechnung Schematron release 2.6.0, as
//! the release ships it, through a small stylesheet written here that imports
//! it and calls each function. The values are made by a fixed generator, so the
//! baseline holds only generated values, the expressions written here and
//! Saxon's results, never official content. The test `official_functions` of
//! the rules crate runs the same expressions in StrictInvoice.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{JARS, JAVA_VARIABLE, SAXON_VARIABLE};

/// The extracted XRechnung Schematron release 2.6.0.
pub const SCHEMATRON_VARIABLE: &str = "STRICTINVOICE_XRECHNUNG_SCHEMATRON_FOLDER";
/// The compiled rules in that release.
const XSLT: &str = "schematron/cii/XRechnung-CII-validation.xsl";

/// Each function, with the expression that calls it on the values of a case,
/// which are its `v` children.
pub const EXPRESSIONS: [(&str, &str); 3] = [
    ("iban", "string(xr:checkIBAN(string(v)))"),
    ("slack", "string(u:slack(v[1], v[2], v[3]))"),
    ("zero", "string(u:decimalOrZero(v))"),
];

/// Cases of each function, as the generator makes them.
pub const CASES: [(&str, usize); 3] = [("iban", 640), ("slack", 400), ("zero", 60)];

/// A call of a function on generated values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Case {
    pub function: &'static str,
    pub values: Vec<String>,
}

#[derive(Debug)]
pub struct FunctionSetup {
    xslt: PathBuf,
    saxon: PathBuf,
    java: OsString,
}

impl FunctionSetup {
    /// `Ok(None)` without the release. With it, a missing Saxon is an error.
    pub fn from_environment() -> Result<Option<Self>, String> {
        let Some(folder) = std::env::var_os(SCHEMATRON_VARIABLE) else {
            return Ok(None);
        };
        let xslt = PathBuf::from(folder).join(XSLT);
        if !xslt.is_file() {
            return Err(format!("{SCHEMATRON_VARIABLE} has no {XSLT}"));
        }
        let saxon = std::env::var_os(SAXON_VARIABLE)
            .map(PathBuf::from)
            .ok_or_else(|| format!("{SCHEMATRON_VARIABLE} is set, but {SAXON_VARIABLE} is not"))?;
        for jar in JARS {
            if !saxon.join(jar).is_file() {
                return Err(format!("{SAXON_VARIABLE} has no {jar}"));
            }
        }
        let java = std::env::var_os(JAVA_VARIABLE).unwrap_or_else(|| "java".into());
        Ok(Some(Self { xslt, saxon, java }))
    }

    /// Runs Saxon on all cases and returns the baseline, without its header.
    /// The stylesheet and the cases are written to a temporary folder, which
    /// is deleted afterwards; neither holds official content.
    pub fn run(&self) -> Result<String, String> {
        let cases = cases();
        let folder =
            std::env::temp_dir().join(format!("strictinvoice-functions-{}", std::process::id()));
        std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
        let result = self.run_in(&folder, &cases);
        let removed = std::fs::remove_dir_all(&folder);
        let results = result?;
        removed.map_err(|error| error.to_string())?;
        Ok(baseline(&cases, &results))
    }

    fn run_in(&self, folder: &Path, cases: &[Case]) -> Result<Vec<String>, String> {
        let stylesheet = folder.join("functions.xsl");
        let document = folder.join("cases.xml");
        std::fs::write(&stylesheet, wrapper(&file_url(&self.xslt)))
            .map_err(|error| error.to_string())?;
        std::fs::write(&document, cases_document(cases, None))
            .map_err(|error| error.to_string())?;
        let class_path = std::env::join_paths(JARS.iter().map(|jar| self.saxon.join(jar)))
            .map_err(|error| error.to_string())?;
        let mut source = OsString::from("-s:");
        source.push(&document);
        let mut sheet = OsString::from("-xsl:");
        sheet.push(&stylesheet);
        let output = Command::new(&self.java)
            .arg("-cp")
            .arg(class_path)
            .arg("net.sf.saxon.Transform")
            .arg(source)
            .arg(sheet)
            .output()
            .map_err(|error| format!("cannot run Java: {error}"))?;
        if !output.status.success() {
            return Err(format!(
                "Saxon failed to run:\n{}",
                String::from_utf8_lossy(&output.stderr)
            ));
        }
        let text = String::from_utf8(output.stdout).map_err(|error| error.to_string())?;
        let mut results = Vec::new();
        for (index, line) in text.lines().enumerate() {
            let (number, result) = line
                .split_once('\t')
                .ok_or_else(|| format!("malformed Saxon line: {line}"))?;
            if number != (index + 1).to_string() {
                return Err(format!("Saxon gave case {number} at place {}", index + 1));
            }
            results.push(result.to_owned());
        }
        if results.len() != cases.len() {
            return Err(format!(
                "Saxon gave {} results for {} cases",
                results.len(),
                cases.len()
            ));
        }
        Ok(results)
    }
}

/// File of the recorded baseline.
pub fn functions_baseline_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("baseline/xrechnung-functions-2.6.0.tsv")
}

/// A stylesheet that imports the official rules and prints, for each case,
/// its number and the result, or `error` and the error code.
fn wrapper(official: &str) -> String {
    let mut choices = String::new();
    for (function, expression) in EXPRESSIONS {
        let _ = write!(
            choices,
            "<xsl:when test=\"@f = '{function}'\"><xsl:value-of select=\"{expression}\"/></xsl:when>"
        );
    }
    format!(
        "<xsl:stylesheet version=\"3.0\" xmlns:xsl=\"http://www.w3.org/1999/XSL/Transform\"
 xmlns:xs=\"http://www.w3.org/2001/XMLSchema\" xmlns:u=\"utils\" xmlns:xr=\"xrechnung\"
 xmlns:err=\"http://www.w3.org/2005/xqt-errors\" exclude-result-prefixes=\"#all\">
<xsl:import href=\"{official}\"/>
<xsl:output method=\"text\"/>
<xsl:template match=\"/\">
<xsl:for-each select=\"/cases/c\">
<xsl:value-of select=\"position()\"/><xsl:text>&#9;</xsl:text>
<xsl:try><xsl:choose>{choices}</xsl:choose>
<xsl:catch><xsl:value-of select=\"'error ' || local-name-from-QName($err:code)\"/></xsl:catch>
</xsl:try><xsl:text>&#10;</xsl:text>
</xsl:for-each>
</xsl:template>
</xsl:stylesheet>
"
    )
}

/// The cases as a document: a `c` for each, with the function in `f`, the
/// expected result in `r` if given, and a `v` for each value.
pub fn cases_document(cases: &[Case], results: Option<&[String]>) -> String {
    let mut text = String::from("<cases>");
    for (index, case) in cases.iter().enumerate() {
        let _ = write!(text, "<c f=\"{}\"", case.function);
        if let Some(result) = results.and_then(|it| it.get(index)) {
            let _ = write!(text, " r=\"{}\"", escape(result));
        }
        text.push('>');
        for value in &case.values {
            let _ = write!(text, "<v>{}</v>", escape(value));
        }
        text.push_str("</c>");
    }
    text.push_str("</cases>");
    text
}

/// Character references for everything that XML would change or read.
fn escape(text: &str) -> String {
    let mut escaped = String::new();
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\t' | '\n' | '\r' => {
                let _ = write!(escaped, "&#{};", u32::from(c));
            }
            _ => escaped.push(c),
        }
    }
    escaped
}

/// A `file:` URL with every byte outside a few safe ones encoded.
fn file_url(path: &Path) -> String {
    let mut url = String::from("file://");
    for byte in path.to_string_lossy().bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.~".contains(&byte) {
            url.push(char::from(byte));
        } else {
            let _ = write!(url, "%{byte:02X}");
        }
    }
    url
}

/// Tab, line feed, carriage return and backslash, written as `\t`, `\n`, `\r`
/// and `\\`, so that a value fits in a field of the baseline.
pub fn field(value: &str) -> String {
    let mut text = String::new();
    for c in value.chars() {
        match c {
            '\t' => text.push_str("\\t"),
            '\n' => text.push_str("\\n"),
            '\r' => text.push_str("\\r"),
            '\\' => text.push_str("\\\\"),
            _ => text.push(c),
        }
    }
    text
}

/// The baseline lines: the expressions, then each case with its result.
fn baseline(cases: &[Case], results: &[String]) -> String {
    let mut text = String::new();
    for (function, expression) in EXPRESSIONS {
        let _ = writeln!(text, "expression\t{function}\t{expression}");
    }
    for (case, result) in cases.iter().zip(results) {
        let _ = write!(text, "case\t{}\t{}", case.function, field(result));
        for value in &case.values {
            let _ = write!(text, "\t{}", field(value));
        }
        text.push('\n');
    }
    text
}

/// A fixed sequence of numbers, so that the cases are the same on every run.
struct Numbers(u64);

impl Numbers {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, limit: usize) -> usize {
        let limit = u64::try_from(limit.max(1)).unwrap_or(u64::MAX);
        usize::try_from(self.next() % limit).unwrap_or_default()
    }

    fn pick<'a>(&mut self, list: &[&'a str]) -> &'a str {
        list.get(self.below(list.len()))
            .copied()
            .unwrap_or_default()
    }

    fn digits(&mut self, count: usize) -> String {
        (0..count)
            .map(|_| char::from(b'0' + (self.below(10) as u8)))
            .collect()
    }
}

/// All cases, in the order of the baseline.
pub fn cases() -> Vec<Case> {
    let mut numbers = Numbers(0x5eed_1ba7_0000_2026);
    let mut cases = Vec::new();
    let mut add = |function: &'static str, values: Vec<String>| {
        cases.push(Case { function, values });
    };
    for iban in ibans(&mut numbers) {
        add("iban", vec![iban]);
    }
    for values in slacks(&mut numbers) {
        add("slack", values);
    }
    for values in zeros(&mut numbers) {
        add("zero", values);
    }
    cases
}

/// Countries with the length of their IBAN, and where letters may stand.
const COUNTRIES: [(&str, usize, &[usize]); 12] = [
    ("DE", 22, &[]),
    ("AT", 20, &[]),
    ("FR", 27, &[14, 15, 16]),
    ("GB", 22, &[0, 1, 2, 3]),
    ("NL", 18, &[0, 1, 2, 3]),
    ("IT", 27, &[0]),
    ("CH", 21, &[10, 11]),
    ("BE", 16, &[]),
    ("NO", 15, &[]),
    ("MT", 31, &[0, 1, 2, 3, 12, 13]),
    ("LC", 32, &[0, 1, 2, 3]),
    ("PL", 28, &[]),
];

/// The check digits of an IBAN with this country and account.
fn check_digits(country: &str, account: &str) -> u32 {
    let mut rest = 0u32;
    for c in account.chars().chain(country.chars()).chain("00".chars()) {
        let value = match c.to_digit(36) {
            Some(value) => value,
            None => return 0,
        };
        for digit in value.to_string().chars() {
            rest = (rest * 10 + digit.to_digit(10).unwrap_or_default()) % 97;
        }
    }
    98 - rest
}

fn ibans(numbers: &mut Numbers) -> Vec<String> {
    let mut list = Vec::new();
    for round in 0..40 {
        let (country, length, letters) = COUNTRIES[round % COUNTRIES.len()];
        let mut account: Vec<char> = numbers.digits(length - 4).chars().collect();
        for at in letters {
            if let Some(c) = account.get_mut(*at) {
                *c = char::from(b'A' + (numbers.below(26) as u8));
            }
        }
        let account: String = account.into_iter().collect();
        let check = check_digits(country, &account);
        let valid = format!("{country}{check:02}{account}");
        let grouped: Vec<String> = valid
            .chars()
            .collect::<Vec<_>>()
            .chunks(4)
            .map(|chunk| chunk.iter().collect())
            .collect();
        let wrong = format!("{country}{:02}{account}", (check + 1) % 100);
        let mut swapped: Vec<char> = valid.chars().collect();
        let at = 4 + numbers.below(length - 5);
        swapped.swap(at, at + 1);
        let mut changed: Vec<char> = valid.chars().collect();
        if let Some(last) = changed.last_mut() {
            *last = if *last == '7' { '3' } else { '7' };
        }
        let separator = numbers.pick(&[" ", "\t", "\n", "\u{a0}", "-", "  "]);
        list.extend([
            valid.clone(),
            grouped.join(" "),
            grouped.join(separator),
            format!(" {valid} "),
            valid.to_lowercase(),
            format!("{}{}", country.to_lowercase(), &valid[2..]),
            wrong,
            swapped.into_iter().collect(),
            changed.into_iter().collect(),
            valid[..valid.len() - 1].to_owned(),
            format!("{valid}{}", numbers.digits(1)),
            format!("{country}00{account}"),
            format!(
                "{country}{check:02}{}",
                account.replacen(
                    |c: char| c.is_ascii_digit(),
                    numbers.pick(&["Ä", "x", "/", "0"]),
                    1,
                )
            ),
            format!(
                "{}{check:02}{account}",
                numbers.pick(&["XX", "D1", "1E", "ZZ", "de"])
            ),
            format!("{country}{check:02}"),
            {
                let count = numbers.below(40);
                format!("{country}{}", numbers.digits(count))
            },
        ]);
    }
    list.extend(
        [
            "",
            " ",
            "DE",
            "DE89",
            "DE89370400440532013000",
            "GB82WEST12345698765432",
            "NO9386011117947",
            "LC55HEMM000100010012001200023015",
            "DE89370400440532013000DE89370400440532013000",
            "DE893704004405320130",
            "1234",
        ]
        .map(str::to_owned),
    );
    while list.len() < 640 {
        let (country, length, _) = COUNTRIES[numbers.below(COUNTRIES.len())];
        let account = numbers.digits(length - 4);
        let check = numbers.below(100);
        list.push(format!("{country}{check:02}{account}"));
    }
    list.truncate(640);
    list
}

/// A decimal number as text, in one of the forms that a cast accepts.
fn decimal(numbers: &mut Numbers) -> String {
    let count = 1 + numbers.below(5);
    let whole = numbers.digits(count);
    let count = numbers.below(5);
    let fraction = numbers.digits(count);
    let sign = numbers.pick(&["", "", "", "-", "+"]);
    match (fraction.is_empty(), numbers.below(8)) {
        (true, _) => format!("{sign}{whole}"),
        (false, 0) => format!("{sign}.{fraction}"),
        (false, 1) => format!(" {sign}{whole}.{fraction} "),
        _ => format!("{sign}{whole}.{fraction}"),
    }
}

/// Adds `delta` units of the `scale`th decimal place, such as hundredths for
/// 2, to a decimal text. The result is in plain form.
fn shifted(text: &str, delta: i64, scale: u32) -> String {
    let trimmed = text.trim();
    let (negative, digits) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed.trim_start_matches('+')),
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let mut fraction = fraction.to_owned();
    while fraction.len() < 4 {
        fraction.push('0');
    }
    let whole: i64 = whole.parse().unwrap_or_default();
    let fraction: i64 = fraction[..4].parse().unwrap_or_default();
    let mut value = whole * 10_000 + fraction;
    if negative {
        value = -value;
    }
    value += delta * 10_i64.pow(4 - scale);
    let sign = if value < 0 { "-" } else { "" };
    let value = value.abs();
    format!("{sign}{}.{:04}", value / 10_000, value % 10_000)
}

fn slacks(numbers: &mut Numbers) -> Vec<Vec<String>> {
    let mut list = Vec::new();
    let slack_values = ["0", "0.01", "0.02", "0.05", "1", "0.005", "-0.01"];
    while list.len() < 300 {
        let expected = decimal(numbers);
        let slack = numbers.pick(&slack_values).to_owned();
        let delta = i64::try_from(numbers.below(13)).unwrap_or_default() - 6;
        let scale = if numbers.below(3) == 0 { 3 } else { 2 };
        let value = shifted(&expected, delta, scale);
        list.push(vec![expected, value, slack]);
    }
    // Exactly at the edges, and just beyond.
    for slack in ["0.01", "0.02", "0.5"] {
        let expected = decimal(numbers);
        let slack_hundredths = (slack.parse::<f64>().unwrap_or_default() * 100.0).round() as i64;
        for delta in [slack_hundredths, -slack_hundredths] {
            list.push(vec![
                expected.clone(),
                shifted(&expected, delta, 2),
                slack.into(),
            ]);
        }
        let thousandths = slack_hundredths * 10 + 1;
        list.push(vec![
            expected.clone(),
            shifted(&expected, thousandths, 3),
            slack.into(),
        ]);
        list.push(vec![
            expected.clone(),
            shifted(&expected, -thousandths, 3),
            slack.into(),
        ]);
    }
    let odd = [
        "",
        " ",
        "abc",
        "1e2",
        "1E-2",
        "INF",
        "-INF",
        "NaN",
        "1,5",
        "5.",
        ".5",
        "+.5",
        "-0",
        "00012.3400",
        "123456789012345678901234567890.123456789",
        "0.000000000000000000000000001",
        "1 2",
        "١٢",
        "0x10",
        "+-1",
    ];
    while list.len() < 400 {
        let mut values: Vec<String> = (0..3).map(|_| decimal(numbers)).collect();
        let at = numbers.below(3);
        if let Some(value) = values.get_mut(at) {
            *value = numbers.pick(&odd).to_owned();
        }
        list.push(values);
    }
    list
}

fn zeros(numbers: &mut Numbers) -> Vec<Vec<String>> {
    let mut list = vec![Vec::new(), Vec::new()];
    let odd = [
        "", " ", "abc", "1e2", "NaN", "-0", "5.", ".5", " 3.10 ", "١",
    ];
    while list.len() < 40 {
        list.push(vec![decimal(numbers)]);
    }
    for value in odd {
        list.push(vec![value.to_owned()]);
    }
    while list.len() < 60 {
        list.push(vec![decimal(numbers), decimal(numbers)]);
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cases_are_the_same_on_every_run() {
        let cases = cases();
        assert_eq!(cases, super::cases());
        for (function, count) in CASES {
            let found = cases.iter().filter(|it| it.function == function).count();
            assert_eq!(found, count, "{function}");
        }
        assert_eq!(cases.len(), CASES.iter().map(|it| it.1).sum::<usize>());
    }

    #[test]
    fn generated_ibans_have_correct_check_digits() {
        // The example of ISO 13616.
        assert_eq!(check_digits("GB", "WEST12345698765432"), 82);
        assert_eq!(check_digits("DE", "370400440532013000"), 89);
    }

    #[test]
    fn values_with_special_characters_survive_the_document_and_the_baseline() {
        let case = Case {
            function: "iban",
            values: vec!["a\tb\nc\r&<\"\\".into()],
        };
        let document = cases_document(&[case], Some(&["error X".into()]));
        assert_eq!(
            document,
            "<cases><c f=\"iban\" r=\"error X\"><v>a&#9;b&#10;c&#13;&amp;&lt;&quot;\\</v></c></cases>"
        );
        assert_eq!(field("a\tb\nc\r\\"), "a\\tb\\nc\\r\\\\");
    }
}
