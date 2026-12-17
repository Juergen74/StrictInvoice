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

/// A document for expressions that bring none: a small invoice in the shape of
/// the cross industry invoice, with a few more elements without a namespace.
const DOCUMENT: &str = r#"<rsm:CrossIndustryInvoice
    xmlns:rsm="urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100"
    xmlns:ram="urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100"
    xmlns:udt="urn:un:unece:uncefact:data:standard:UnqualifiedDataType:100"
    xmlns:qdt="urn:un:unece:uncefact:data:standard:QualifiedDataType:100" xmlns:p="u">
  <rsm:ExchangedDocument><ram:ID>1</ram:ID><ram:TypeCode>380</ram:TypeCode>
    <ram:IssueDateTime><udt:DateTimeString format="102">20261217</udt:DateTimeString></ram:IssueDateTime>
    <ram:IncludedNote><ram:Content> a  note </ram:Content></ram:IncludedNote></rsm:ExchangedDocument>
  <rsm:SupplyChainTradeTransaction>
    <ram:IncludedSupplyChainTradeLineItem>
      <ram:AssociatedDocumentLineDocument><ram:LineID>1</ram:LineID></ram:AssociatedDocumentLineDocument>
      <ram:SpecifiedLineTradeDelivery><ram:BilledQuantity unitCode="H87">2</ram:BilledQuantity></ram:SpecifiedLineTradeDelivery>
      <ram:SpecifiedLineTradeSettlement><ram:ApplicableTradeTax><ram:TypeCode>VAT</ram:TypeCode><ram:CategoryCode>S</ram:CategoryCode><ram:RateApplicablePercent>19</ram:RateApplicablePercent></ram:ApplicableTradeTax>
        <ram:SpecifiedTradeSettlementLineMonetarySummation><ram:LineTotalAmount>10.00</ram:LineTotalAmount></ram:SpecifiedTradeSettlementLineMonetarySummation></ram:SpecifiedLineTradeSettlement>
    </ram:IncludedSupplyChainTradeLineItem>
    <ram:IncludedSupplyChainTradeLineItem>
      <ram:AssociatedDocumentLineDocument><ram:LineID>2</ram:LineID><ram:ParentLineID>1</ram:ParentLineID></ram:AssociatedDocumentLineDocument>
      <ram:SpecifiedLineTradeDelivery><ram:BilledQuantity unitCode="XYZ">1.5</ram:BilledQuantity></ram:SpecifiedLineTradeDelivery>
      <ram:SpecifiedLineTradeSettlement><ram:ApplicableTradeTax><ram:TypeCode>VAT</ram:TypeCode><ram:CategoryCode>Z</ram:CategoryCode></ram:ApplicableTradeTax>
        <ram:SpecifiedTradeSettlementLineMonetarySummation><ram:LineTotalAmount>-3</ram:LineTotalAmount></ram:SpecifiedTradeSettlementLineMonetarySummation></ram:SpecifiedLineTradeSettlement>
    </ram:IncludedSupplyChainTradeLineItem>
    <ram:ApplicableHeaderTradeSettlement><ram:InvoiceCurrencyCode>EUR</ram:InvoiceCurrencyCode>
      <ram:ApplicableTradeTax><ram:CalculatedAmount>1.90</ram:CalculatedAmount><ram:TypeCode>VAT</ram:TypeCode><ram:CategoryCode>S</ram:CategoryCode></ram:ApplicableTradeTax>
      <ram:SpecifiedTradeSettlementHeaderMonetarySummation><ram:TaxTotalAmount currencyID="EUR">1.90</ram:TaxTotalAmount></ram:SpecifiedTradeSettlementHeaderMonetarySummation>
    </ram:ApplicableHeaderTradeSettlement>
  </rsm:SupplyChainTradeTransaction>
  <r k="1"><a k="1"><b>1</b><a><b>2</b><c/></a></a><p:a><b k="2">3.5</b></p:a><b>4<!-- c --></b>
    <g><h>1</h><h>2</h></g><g><h>3</h><i><h>4</h></i></g></r>
</rsm:CrossIndustryInvoice>"#;

/// Every document that an expression names is this code list.
const CODES: &str = "<codedb><cl id='1'><enumeration value='A'/><enumeration value='B'/></cl>\
    <cl id='8'><enumeration value='H87'/><enumeration value='C62'/></cl>\
    <cl id='2'><enumeration value='EUR'/><enumeration value='1'/></cl></codedb>";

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
    let Ok(fixed) = fixed else {
        panic!("the fixed document is XML");
    };
    let document = given.as_ref().unwrap_or(&fixed);
    let standard = "urn:un:unece:uncefact:data:standard:";
    let namespaces = BTreeMap::from([
        ("p".to_owned(), "u".to_owned()),
        ("q".to_owned(), "v".to_owned()),
        (
            "rsm".to_owned(),
            format!("{standard}CrossIndustryInvoice:100"),
        ),
        (
            "ram".to_owned(),
            format!("{standard}ReusableAggregateBusinessInformationEntity:100"),
        ),
        (
            "udt".to_owned(),
            format!("{standard}UnqualifiedDataType:100"),
        ),
        ("qdt".to_owned(), format!("{standard}QualifiedDataType:100")),
    ]);
    // Every name after a `$` is a variable from outside, as the variables of
    // a rule are, so that the expressions of the official rules compile.
    let mut variables: Vec<&str> = vec!["x"];
    for (at, _) in source.match_indices('$') {
        let rest = &source[at + 1..];
        let end = rest
            .find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '.')))
            .unwrap_or(rest.len());
        let name = &rest[..end];
        if !name.is_empty() && !variables.contains(&name) && variables.len() < 8 {
            variables.push(name);
        }
    }
    let context = StaticContext {
        namespaces: &namespaces,
        variables: &variables,
        functions: None,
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
    let mut names = vec!["codes.xml".to_owned()];
    if let Ok(expression) = &expression {
        names.extend(expression.documents().into_iter().map(str::to_owned));
    }
    let mut documents = BTreeMap::new();
    for name in names {
        let Ok(codes) = Document::parse(CODES.as_bytes(), &limits) else {
            panic!("the code list is XML");
        };
        documents.insert(name, codes);
    }
    // The values of the variables, in turn.
    let values: Vec<Expression> = ["*", "normalize-space()", "@unitCode", "count(*)"]
        .iter()
        .map(|source| match Expression::compile(source, &context) {
            Ok(expression) => expression,
            Err(error) => panic!("{source}: {error}"),
        })
        .collect();
    // Shared by all elements, like the rules of one invoice.
    let cache = Cache::new();
    // The steps of all evaluations of this input. Each costs about 25 ns, so
    // that one input stays well within the time limit of a campaign.
    let spent = std::cell::Cell::new(0_u64);
    let elements = document.root().descendants_or_self();
    for node in elements.filter(|node| node.name().is_some()).take(50) {
        if spent.get() > 20_000_000 {
            break;
        }
        let unlimited = Budget::new(u64::MAX);
        let plain = DynamicContext {
            node: Some(node),
            variables: &[],
            documents: &documents,
            budget: &unlimited,
            cache: None,
            functions: None,
        };
        let variables: Vec<Value<'_>> = (0..variables.len())
            .map(|number| {
                let value = &values[number % values.len()];
                value.evaluate(&plain).unwrap_or_default()
            })
            .collect();
        if let Ok(expression) = &expression {
            let run = |cache| {
                let budget = Budget::new(2_000_000);
                let context = DynamicContext {
                    variables: &variables,
                    budget: &budget,
                    cache,
                    ..plain
                };
                let result = text(expression.evaluate(&context));
                spent.set(spent.get() + 2_000_000 - budget.remaining());
                result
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
            // With a cache, which keeps the conditions of the steps above the
            // last one for each element, the answer is the same.
            let run = |cache| {
                let budget = Budget::new(2_000_000);
                let context = DynamicContext {
                    budget: &budget,
                    cache,
                    ..plain
                };
                let result = format!("{:?}", selector.matches(&context));
                spent.set(spent.get() + 2_000_000 - budget.remaining());
                result
            };
            let without = run(None);
            let with = run(Some(&cache));
            let limited = |text: &str| text.contains("LimitReached");
            if !limited(&without) && !limited(&with) {
                assert_eq!(without, with, "{source}");
            }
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

/// The KoSIT configuration with the CEN and XRechnung releases it names, from
/// `STRICTINVOICE_KOSIT_CONFIGURATION`, `STRICTINVOICE_CEN_CII` and
/// `STRICTINVOICE_XRECHNUNG_SCHEMATRON`. Loaded once.
fn kosit_official() -> Option<&'static StrictInvoice> {
    static VALIDATOR: OnceLock<Option<StrictInvoice>> = OnceLock::new();
    VALIDATOR
        .get_or_init(|| {
            let path = |name| std::env::var_os(name);
            let configuration = path("STRICTINVOICE_KOSIT_CONFIGURATION")?;
            let cen = path("STRICTINVOICE_CEN_CII")?;
            let xrechnung = path("STRICTINVOICE_XRECHNUNG_SCHEMATRON")?;
            match StrictInvoice::load_kosit(configuration, cen, xrechnung) {
                Ok(validator) => Some(validator),
                Err(error) => panic!("the KoSIT configuration does not load: {error}"),
            }
        })
        .as_ref()
}

/// Whether `kosit` can run here.
pub fn has_kosit() -> bool {
    kosit_official().is_some()
}

/// Validates any bytes with the KoSIT configuration: the scenario is chosen
/// from the invoice, as KoSIT chooses it.
///
/// # Panics
///
/// Without the configuration, so that a campaign never runs without it.
pub fn kosit(data: &[u8]) {
    let Some(validator) = kosit_official() else {
        panic!("STRICTINVOICE_KOSIT_CONFIGURATION is not set");
    };
    let report = match validator.validate_scenario(data) {
        Ok(report) => report,
        Err(error) => panic!("{error}"),
    };
    consistent(&report);
    // `Valid` only with exactly one scenario that matched without an error
    // or a doubt, and was chosen.
    if report.status() == ValidationStatus::Valid {
        let Some(selection) = report.scenario() else {
            panic!("valid without a scenario");
        };
        assert_eq!(selection.matched().len(), 1);
        assert!(selection.errors().is_empty() && selection.undecided().is_empty());
        assert_eq!(
            selection.selected(),
            selection.matched().first().map(String::as_str)
        );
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
