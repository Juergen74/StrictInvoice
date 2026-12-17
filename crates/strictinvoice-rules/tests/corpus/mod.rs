//! What the official comparison tests share: the folders of the extracted
//! official files, the invoices of the KoSIT baseline, and the altered copies
//! that `KositRun.java` makes. Nothing official is in the repository.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// The extracted XRechnung test suite of 2026-08-31.
pub const TESTSUITE: &str = "STRICTINVOICE_XRECHNUNG_TESTSUITE_FOLDER";
/// The extracted CEN CII release 1.3.16.
pub const CEN: &str = "STRICTINVOICE_CEN_CII_FOLDER";
/// The extracted ZUGFeRD 2.5.2 package.
pub const ZUGFERD: &str = "STRICTINVOICE_ZUGFERD_FOLDER";

/// The invoice that the altered copies start from.
const BASE: &str = "testsuite/instances/standard/01.01a-INVOICE_uncefact.xml";

/// A folder that `gate` needs. `gate` is the variable that turns the test on.
pub fn folder(gate: &str, variable: &str) -> Result<PathBuf, String> {
    let path = std::env::var_os(variable)
        .map(PathBuf::from)
        .ok_or_else(|| format!("{gate} is set, but {variable} is not"))?;
    if path.is_dir() {
        Ok(path)
    } else {
        Err(format!("{variable} does not name a folder"))
    }
}

/// The baseline file of the KoSIT validator with this name.
pub fn baseline(name: &str) -> Result<String, String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/oracle-compare/baseline")
        .join(name);
    fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))
}

/// The official invoices and the altered copies, by their labels in the
/// baseline.
pub struct Invoices {
    testsuite: PathBuf,
    cen: PathBuf,
    zugferd: Vec<PathBuf>,
    altered: BTreeMap<String, String>,
    /// The altered copies for which KoSIT selected no scenario, or could not
    /// read the XML.
    unvalidated: BTreeMap<String, String>,
}

impl Invoices {
    pub fn from_environment(gate: &str) -> Result<Self, String> {
        let testsuite = folder(gate, TESTSUITE)?;
        let cen = folder(gate, CEN)?;
        let zugferd = files_below(&folder(gate, ZUGFERD)?, "xml")?
            .into_iter()
            .filter(|path| path.to_string_lossy().contains("XRECHNUNG"))
            .collect();
        let base = read(&testsuite.join(BASE.trim_start_matches("testsuite/")))?;
        let base = String::from_utf8(base).map_err(|error| error.to_string())?;
        let altered = altered(&base)?
            .into_iter()
            .map(|(name, text)| (format!("altered/{name}"), text))
            .collect();
        let unvalidated = not_validated(&base)?
            .into_iter()
            .map(|(name, text)| (format!("altered/{name}"), text))
            .collect();
        Ok(Self {
            testsuite,
            cen,
            zugferd,
            altered,
            unvalidated,
        })
    }

    /// The labels of the altered copies that are made.
    pub fn altered_labels(&self) -> impl Iterator<Item = &str> {
        self.altered.keys().map(String::as_str)
    }

    /// The bytes of the invoice with this label.
    pub fn get(&self, label: &str) -> Result<Vec<u8>, String> {
        let path = if let Some(rest) = label.strip_prefix("testsuite/") {
            self.testsuite.join(rest)
        } else if let Some(rest) = label.strip_prefix("cen/") {
            self.cen.join(rest)
        } else if let Some(name) = label.strip_prefix("zugferd/") {
            let found = self.zugferd.iter().find(|path| path.ends_with(name));
            found
                .cloned()
                .ok_or_else(|| format!("{label}: not in {ZUGFERD}"))?
        } else if let Some(text) = self.altered.get(label).or(self.unvalidated.get(label)) {
            return Ok(text.clone().into_bytes());
        } else {
            return Err(format!("{label}: no such invoice is made"));
        };
        read(&path)
    }
}

const CIUS: &str = "urn:cen.eu:en16931:2017#compliant#urn:xeinkauf.de:kosit:xrechnung_3.0";
const EXTENSION: &str = "#conformant#urn:xeinkauf.de:kosit:extension:xrechnung_3.0";
const CVD: &str = "#compliant#urn:xeinkauf.de:kosit:xrechnung:cvd_0.9";
const EN16931: &str = "urn:cen.eu:en16931:2017";

/// The altered copies of `KositRun.java` for which KoSIT ran its schema step,
/// made with the same replacements.
pub fn altered(base: &str) -> Result<Vec<(&'static str, String)>, String> {
    let id = format!("<ram:ID>{CIUS}</ram:ID>");
    let with_id =
        |text: &str, guideline: &str| text.replace(&id, &format!("<ram:ID>{guideline}</ram:ID>"));
    let extension = format!("{CIUS}{EXTENSION}");
    let parameter = {
        let open = "<ram:GuidelineSpecifiedDocumentContextParameter>";
        let close = "</ram:GuidelineSpecifiedDocumentContextParameter>";
        let start = base.find(open).ok_or("no guideline parameter")?;
        let end = start
            + base[start..]
                .find(close)
                .ok_or("no guideline parameter end")?
            + close.len();
        let found = &base[start..end];
        let inner = found[open.len()..found.len() - close.len()].trim();
        if inner != id {
            return Err("the guideline parameter is not in the expected form".into());
        }
        found.to_owned()
    };
    let amount = {
        let start = "<ram:LineTotalAmount>";
        let at = base.find(start).ok_or("no line total amount")? + start.len();
        let point = at + base[at..].find('.').ok_or("no decimal point")?;
        format!("{},{}", &base[..point], &base[point + 1..])
    };
    let currency = base.replace(
        "<ram:InvoiceCurrencyCode>EUR</ram:InvoiceCurrencyCode>",
        "<ram:InvoiceCurrencyCode>ZZZ</ram:InvoiceCurrencyCode>",
    );
    let cases = vec![
        ("guideline-cius", base.to_owned()),
        ("guideline-extension", with_id(base, &extension)),
        ("guideline-cvd", with_id(base, &format!("{CIUS}{CVD}"))),
        ("guideline-en16931", with_id(base, EN16931)),
        (
            "guideline-cdata",
            with_id(base, &format!("<![CDATA[{CIUS}]]>")),
        ),
        (
            "guideline-character-reference",
            with_id(base, &CIUS.replace('#', "&#x23;")),
        ),
        (
            "guideline-two-unknown-then-cius",
            base.replace(
                &parameter,
                &format!(
                    "{}{parameter}",
                    parameter.replace(&format!("{CIUS}<"), "urn:example:not-a-guideline<")
                ),
            ),
        ),
        (
            "warning-test-indicator",
            base.replace(
                "<rsm:ExchangedDocumentContext>",
                "<rsm:ExchangedDocumentContext><ram:TestIndicator><udt:Indicator>true</udt:Indicator></ram:TestIndicator>",
            ),
        ),
        ("error-currency-code", currency.clone()),
        ("extension-error-currency-code", with_id(&currency, &extension)),
        (
            "xsd-unknown-element",
            base.replace("<ram:TypeCode>", "<ram:Unknown/><ram:TypeCode>"),
        ),
        (
            "xsd-unknown-attribute",
            base.replace("<ram:TypeCode>", "<ram:TypeCode unknown=\"1\">"),
        ),
        ("xsd-amount-with-comma", amount),
    ];
    for (name, text) in &cases {
        if *name != "guideline-cius" && text == base {
            return Err(format!("{name} changed nothing"));
        }
    }
    Ok(cases)
}

/// The other altered copies of `KositRun.java`: for these KoSIT selected no
/// scenario, or could not read the XML, so that its schema step did not run.
pub fn not_validated(base: &str) -> Result<Vec<(&'static str, String)>, String> {
    let id = format!("<ram:ID>{CIUS}</ram:ID>");
    let with_id =
        |text: &str, guideline: &str| text.replace(&id, &format!("<ram:ID>{guideline}</ram:ID>"));
    let open = "<ram:GuidelineSpecifiedDocumentContextParameter>";
    let close = "</ram:GuidelineSpecifiedDocumentContextParameter>";
    let start = base.find(open).ok_or("no guideline parameter")?;
    let end = start
        + base[start..]
            .find(close)
            .ok_or("no guideline parameter end")?
        + close.len();
    let parameter = &base[start..end];
    let extension = format!("{CIUS}{EXTENSION}");
    let other = |guideline: &str| parameter.replace(&format!("{CIUS}<"), &format!("{guideline}<"));
    let two = |first: String, second: String| base.replace(parameter, &format!("{first}{second}"));
    let cases = vec![
        (
            "guideline-unknown",
            with_id(base, "urn:example:not-a-guideline"),
        ),
        (
            "guideline-xrechnung-2.3",
            with_id(
                base,
                "urn:cen.eu:en16931:2017#compliant#urn:xoev-de:kosit:standard:xrechnung_2.3",
            ),
        ),
        (
            "guideline-factur-x-basic",
            with_id(
                base,
                "urn:cen.eu:en16931:2017#compliant#urn:factur-x.eu:1p0:basic",
            ),
        ),
        (
            "guideline-spaces-around",
            with_id(base, &format!(" {CIUS} ")),
        ),
        (
            "guideline-comment-inside",
            with_id(base, &format!("{}<!-- c -->{}", &CIUS[..20], &CIUS[20..])),
        ),
        ("guideline-empty", with_id(base, "")),
        (
            "guideline-two-cius-then-extension",
            two(parameter.to_owned(), other(&extension)),
        ),
        (
            "guideline-two-extension-then-cius",
            two(other(&extension), parameter.to_owned()),
        ),
        (
            "guideline-two-en16931-then-cius",
            two(other(EN16931), parameter.to_owned()),
        ),
        (
            "root-other-namespace",
            base.replace(
                "urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100",
                "urn:example:other",
            ),
        ),
        (
            "not-well-formed",
            base.replace("</rsm:CrossIndustryInvoice>", ""),
        ),
    ];
    for (name, text) in &cases {
        if text == base {
            return Err(format!("{name} changed nothing"));
        }
    }
    Ok(cases)
}

pub fn list(problems: &[strictinvoice_rules::Problem]) -> String {
    let list: Vec<_> = problems.iter().map(ToString::to_string).collect();
    list.join("\n")
}

pub fn files_below(folder: &Path, extension: &str) -> Result<Vec<PathBuf>, String> {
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

pub fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|error| format!("{}: {error}", path.display()))
}

pub fn entries(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let read = || -> std::io::Result<Vec<PathBuf>> {
        fs::read_dir(folder)?
            .map(|entry| Ok(entry?.path()))
            .collect()
    };
    read().map_err(|error| format!("{}: {error}", folder.display()))
}
