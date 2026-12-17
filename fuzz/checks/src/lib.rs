//! What the fuzz targets check. Any result of the libraries is accepted,
//! including errors, `Invalid` and `Incomplete`. A failure is a panic, which
//! includes the assertions here, a timeout, or running out of memory.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use strictinvoice::{
    Limits, ProfileId, StageOutcome, StrictInvoice, ValidationReport, ValidationStatus,
};
use strictinvoice_xml::Document;
use strictinvoice_xpath::{
    Budget, Cache, DynamicContext, EvaluationError, Expression, Selector, StaticContext, Value,
};

/// Reads any bytes as XML.
pub fn xml(data: &[u8]) {
    if let Ok(document) = Document::parse(data, &strictinvoice_xml::Limits::default()) {
        // Walking the tree and reading text must work for every document.
        let root = document.root();
        for node in root.descendants_or_self() {
            let _ = node.name();
            let _ = node.string_value();
            let _ = node.position();
        }
    }
}

/// A document for expressions that bring none.
const DOCUMENT: &str = "<r xmlns:p='u' k='1'><a k='1'><b>1</b><a><b>2</b><c/></a></a>\
    <p:a><b k='2'>3.5</b></p:a><b>4<!-- c --></b><c><r><a><b>x</b></a></r></c>\
    <g><h>1</h><h>2</h></g><g><h>3</h><i><h>4</h></i></g></r>";
const CODES: &str = "<codes><cl id='1'><v>A</v><v>B</v></cl><cl id='2'><v>C</v></cl></codes>";

/// An expression, then a zero byte and an optional document. The expression is
/// compiled as an expression and as a rule context, and evaluated for every
/// element of the document with and without a cache, which must give the same
/// result.
pub fn xpath(data: &[u8]) {
    let (source, xml) = match data.iter().position(|byte| *byte == 0) {
        Some(at) => (&data[..at], Some(&data[at + 1..])),
        None => (data, None),
    };
    let Ok(source) = std::str::from_utf8(source) else {
        return;
    };
    let limits = strictinvoice_xml::Limits::default();
    let fixed = Document::parse(DOCUMENT.as_bytes(), &limits);
    let given = xml.and_then(|xml| Document::parse(xml, &limits).ok());
    let (Ok(fixed), Ok(codes)) = (fixed, Document::parse(CODES.as_bytes(), &limits)) else {
        panic!("the fixed documents are XML");
    };
    let document = given.as_ref().unwrap_or(&fixed);
    let documents = BTreeMap::from([("codes.xml".to_owned(), codes)]);
    let namespaces = BTreeMap::from([
        ("p".to_owned(), "u".to_owned()),
        ("q".to_owned(), "v".to_owned()),
    ]);
    let context = StaticContext {
        namespaces: &namespaces,
        variables: &["x"],
    };
    let expression = Expression::compile(source, &context);
    let selector = Selector::compile(
        source,
        &StaticContext {
            variables: &[],
            ..context
        },
    );
    if expression.is_err() && selector.is_err() {
        return;
    }
    let Ok(children) = Expression::compile("*", &context) else {
        panic!("`*` compiles");
    };
    // Shared by all elements, like the rules of one invoice.
    let cache = Cache::new();
    let elements = document.root().descendants_or_self();
    for node in elements.filter(|node| node.name().is_some()).take(50) {
        // The variable is the children of the element.
        let unlimited = Budget::new(u64::MAX);
        let plain = DynamicContext {
            node: Some(node),
            variables: &[],
            documents: &documents,
            budget: &unlimited,
            cache: None,
        };
        let variables = [children.evaluate(&plain).unwrap_or_default()];
        if let Ok(expression) = &expression {
            let run = |cache| {
                let budget = Budget::new(2_000_000);
                let context = DynamicContext {
                    variables: &variables,
                    budget: &budget,
                    cache,
                    ..plain
                };
                text(expression.evaluate(&context))
            };
            let without = run(None);
            let first = run(Some(&cache));
            let again = run(Some(&cache));
            // A limit may be reached at another place with a cache.
            let limited = |text: &str| text.contains("LimitReached");
            if !limited(&without) && !limited(&first) {
                assert_eq!(without, first, "{source}");
            }
            if !limited(&first) && !limited(&again) {
                assert_eq!(first, again, "{source}");
            }
        }
        if let Ok(selector) = &selector {
            let budget = Budget::new(2_000_000);
            let context = DynamicContext {
                budget: &budget,
                ..plain
            };
            let _ = selector.matches(&context);
        }
    }
}

fn text(result: Result<Value<'_>, EvaluationError>) -> String {
    format!("{result:?}")
}

/// Loads any bytes as a ZIP package. A package that loads is used to validate
/// a small invoice with each of its profiles.
pub fn package(data: &[u8]) {
    let Ok(validator) = StrictInvoice::load_package_bytes_with_limits(data, Limits::default())
    else {
        return;
    };
    for profile in validator.profiles() {
        let _ = profile.problems();
        if let Ok(report) = validator.validate(DOCUMENT.as_bytes(), profile.id()) {
            consistent(&report);
        }
    }
}

/// The official package, from `STRICTINVOICE_ZUGFERD_PACKAGE`. It is loaded once.
fn official() -> Option<&'static StrictInvoice> {
    static VALIDATOR: OnceLock<Option<StrictInvoice>> = OnceLock::new();
    VALIDATOR
        .get_or_init(|| {
            let path = std::env::var_os("STRICTINVOICE_ZUGFERD_PACKAGE")?;
            match StrictInvoice::load_package(path) {
                Ok(validator) => Some(validator),
                Err(error) => panic!("the official package does not load: {error}"),
            }
        })
        .as_ref()
}

/// Whether `validate` can run here.
pub fn has_package() -> bool {
    official().is_some()
}

/// Validates any bytes as an invoice of the official package, with the default
/// limits. The profile is the one the invoice names, which most often reaches
/// the rules, or else one chosen by the length.
///
/// # Panics
///
/// Without the package, so that a campaign never runs without it.
pub fn validate(data: &[u8]) {
    let Some(validator) = official() else {
        panic!("STRICTINVOICE_ZUGFERD_PACKAGE is not set");
    };
    let profiles = [
        ProfileId::MINIMUM,
        ProfileId::BASIC_WL,
        ProfileId::BASIC,
        ProfileId::EN16931,
        ProfileId::EXTENDED,
    ];
    let named = [
        b"minimum".as_slice(),
        b"basicwl",
        b"basic",
        b"en16931",
        b"extended",
    ];
    let found = named
        .iter()
        .position(|name| data.windows(name.len()).any(|window| window == *name));
    let Some(profile) = profiles.get(found.unwrap_or(data.len() % profiles.len())) else {
        return;
    };
    match validator.validate(data, profile) {
        Ok(report) => consistent(&report),
        Err(error) => panic!("{profile}: {error}"),
    }
}

/// What every report must hold, whatever the invoice. Above all, `Valid` only
/// with an answer for everything.
fn consistent(report: &ValidationReport) {
    let stages = report.stages();
    let stages = [stages.xml(), stages.xsd(), stages.schematron()];
    match report.status() {
        ValidationStatus::Valid => {
            assert!(report.failures().is_empty() && report.gaps().is_empty());
            assert!(report.is_complete());
            assert!(stages.iter().all(|it| *it == StageOutcome::Succeeded));
        }
        ValidationStatus::Invalid => assert!(!report.failures().is_empty()),
        ValidationStatus::Incomplete => {
            assert!(report.failures().is_empty());
            assert!(
                !report.is_complete(),
                "incomplete without a gap: {stages:?}"
            );
        }
        other => panic!("unknown status {other:?}"),
    }
    if !report.gaps().is_empty() {
        assert!(!report.is_complete());
    }
    // Every part of the report can be written.
    report.failures().iter().for_each(|it| drop(it.to_string()));
    report.warnings().iter().for_each(|it| drop(it.to_string()));
    report.gaps().iter().for_each(|it| drop(it.to_string()));
}
