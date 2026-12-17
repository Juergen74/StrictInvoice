//! Tests with a KoSIT configuration and releases written for this project.
#![allow(clippy::panic, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};

use strictinvoice::{
    FindingKind, Limits, LoadErrorKind, NotExecutedReason, ProfileId, Severity, StageOutcome,
    StrictInvoice, ValidateError, ValidationReport, ValidationStatus, VersionInfo,
};

const CII: &str = "urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100";
const CONFIGURATION: &str = "test-validator-configuration-2026-01-02";
const CEN: &str = "en16931-cii-9.8.7";
const XRECHNUNG: &str = "xrechnung-1.2.3-schematron-4.5.6";

fn schema() -> String {
    format!(
        "<xs:schema xmlns:xs='http://www.w3.org/2001/XMLSchema' xmlns:rsm='{CII}'
    targetNamespace='{CII}' elementFormDefault='qualified'>
  <xs:element name='CrossIndustryInvoice'><xs:complexType><xs:sequence>
    <xs:element name='Context' maxOccurs='unbounded'><xs:complexType><xs:sequence>
      <xs:element name='ID' type='xs:string'/></xs:sequence></xs:complexType></xs:element>
    <xs:element name='Amount' type='xs:decimal' minOccurs='0' maxOccurs='unbounded'/>
    <xs:element name='Note' type='xs:string' minOccurs='0'/>
  </xs:sequence></xs:complexType></xs:element>
</xs:schema>"
    )
}

const OTHER_SCHEMA: &str = "<xs:schema xmlns:xs='http://www.w3.org/2001/XMLSchema'
    targetNamespace='urn:other'><xs:element name='Other'/></xs:schema>";

/// A rule file of a release.
fn rules(title: &str, checks: &str) -> String {
    format!(
        "<schema xmlns='http://purl.oclc.org/dsdl/schematron' queryBinding='xslt2'>
<title>{title}</title><ns prefix='rsm' uri='{CII}'/>{checks}</schema>"
    )
}

const CEN_CHECKS: &str = "<pattern><rule context='//rsm:Amount'>
  <assert id='A-1' flag='fatal' test='. &gt; 0'>The amount must be positive.</assert>
  <report id='A-2' flag='warning' test='. &gt; 100'>The amount is large.</report>
</rule></pattern>
<pattern><rule context='//rsm:Context'>
  <assert id='A-3' test='rsm:ID'>The context has an ID.</assert>
</rule></pattern>";
const XRECHNUNG_CHECKS: &str = "<pattern><rule context='//rsm:Note'>
  <assert id='B-1' flag='fatal' test='string-length(.) &lt; 5'>The note is long.</assert>
</rule></pattern>";

/// A change of the text of one file.
type Change = dyn Fn(&str) -> String;

/// A check: element, ID, flag and test.
type Check<'a> = (&'a str, &'a str, &'a str, &'a str);

/// What SchXslt makes of the rule file, as far as the comparison reads it:
/// for each rule, given with its pattern and context, a template with a
/// branch for a rule that an earlier one shadowed and one where it fires.
fn compiled(rules: &[(&str, &str, &[Check<'_>])]) -> String {
    let rules: String = rules
        .iter()
        .map(|(pattern, context, checks)| {
            let checks: String = checks
                .iter()
                .map(|(element, id, flag, test)| {
                    format!(
                        "<xsl:if test='x'><svrl:{element} location='{{.}}' flag='{flag}' id='{id}'>\
                         <xsl:attribute name='test'>{test}</xsl:attribute>\
                         <svrl:text>t</svrl:text></svrl:{element}></xsl:if>"
                    )
                })
                .collect();
            format!(
                "<xsl:template match='{context}' mode='m'><xsl:choose><xsl:when test='x'>\
                 <schxslt:rule pattern='{pattern}'><svrl:suppressed-rule>\
                 <xsl:attribute name='context'>{context}</xsl:attribute></svrl:suppressed-rule>\
                 </schxslt:rule></xsl:when><xsl:otherwise><schxslt:rule pattern='{pattern}'>\
                 <svrl:fired-rule><xsl:attribute name='context'>{context}</xsl:attribute>\
                 </svrl:fired-rule>{checks}</schxslt:rule></xsl:otherwise></xsl:choose></xsl:template>"
            )
        })
        .collect();
    format!(
        "<xsl:stylesheet xmlns:xsl='http://www.w3.org/1999/XSL/Transform'
    xmlns:svrl='http://purl.oclc.org/dsdl/svrl'
    xmlns:schxslt='https://doi.org/10.5281/zenodo.1495494' version='2.0'>{rules}</xsl:stylesheet>"
    )
}

fn cen_compiled() -> String {
    compiled(&[
        (
            "d1",
            "//rsm:Amount",
            &[
                ("failed-assert", "A-1", "fatal", ". &gt; 0"),
                ("successful-report", "A-2", "warning", ". &gt; 100"),
            ],
        ),
        (
            "d2",
            "//rsm:Context",
            &[("failed-assert", "A-3", "fatal", "rsm:ID")],
        ),
    ])
}

fn xrechnung_compiled() -> String {
    compiled(&[(
        "d1",
        "//rsm:Note",
        &[("failed-assert", "B-1", "fatal", "string-length(.) &lt; 5")],
    )])
}

fn scenario(name: &str, matches: &str, schema: &str, steps: &[&str], levels: &str) -> String {
    let steps: String = steps
        .iter()
        .map(|step| {
            format!(
                "<validateWithSchematron><resource><name>{step}</name>\
                 <location>resources/xsl/{step}.xsl</location></resource></validateWithSchematron>"
            )
        })
        .collect();
    format!(
        "<scenario><name>{name}</name><description><p>A test.</p></description>
<namespace prefix='rsm'>{CII}</namespace><namespace prefix='o'>urn:other</namespace>
<namespace prefix='rep'>http://www.xoev.de/de/validator/varl/1</namespace>
<match>{matches}</match>
<validateWithXmlSchema><resource><name>s</name><location>resources/{schema}</location></resource>
</validateWithXmlSchema>{steps}
<createReport><resource><name>r</name><location>resources/report.xsl</location></resource>{levels}
</createReport><acceptMatch>/rep:report/rep:assessment[1]/rep:accept[1]</acceptMatch></scenario>"
    )
}

fn guideline(id: &str) -> String {
    format!("exists(/rsm:CrossIndustryInvoice[rsm:Context/rsm:ID/text() = '{id}'])")
}

fn scenarios(cen: &str, xrechnung: &str) -> String {
    let both = ["EN16931-CII-validation", "XRechnung-CII-validation"];
    let list = [
        scenario("Other", "exists(/o:Other)", "other.xsd", &both[..1], ""),
        scenario(
            "Strict (CII)",
            &guideline("urn:strict"),
            "cii/cii.xsd",
            &both,
            "<customLevel level='warning'>A-1</customLevel>\
             <customLevel level='information'>B-1</customLevel>",
        ),
        scenario(
            "Loose (CII)",
            &guideline("urn:loose"),
            "cii/cii.xsd",
            &both[..1],
            "",
        ),
        scenario(
            "Noted (CII)",
            "exists(/rsm:CrossIndustryInvoice[rsm:Note = concat('bo', 'th')])",
            "cii/cii.xsd",
            &both[..1],
            "",
        ),
        scenario(
            "Normalized (CII)",
            "normalize-space(/rsm:CrossIndustryInvoice/rsm:Context/rsm:ID) = 'urn:normalized'",
            "cii/cii.xsd",
            &both[..1],
            "",
        ),
    ];
    format!(
        "<scenarios xmlns='http://www.xoev.de/de/validator/framework/1/scenarios' frameworkVersion='1.0.0'>
<name>Test configuration</name><date>2026-01-02</date>
<description><p>Uses {cen}.zip and {xrechnung}.zip.</p></description>
{}<noScenarioReport><resource><name>Default Report</name><location>resources/default.xsl</location>
</resource></noScenarioReport></scenarios>",
        list.concat()
    )
}

/// Writes the three folders. `change` can alter a file before it is written.
fn sources(test: &str, change: impl Fn(&str, String) -> String) -> [PathBuf; 3] {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("kosit")
        .join(test);
    if root.exists() {
        fs::remove_dir_all(&root).expect("remove");
    }
    let files = [
        (
            format!("{CONFIGURATION}/scenarios.xml"),
            scenarios(CEN, XRECHNUNG),
        ),
        (format!("{CONFIGURATION}/resources/cii/cii.xsd"), schema()),
        (
            format!("{CONFIGURATION}/resources/other.xsd"),
            OTHER_SCHEMA.to_owned(),
        ),
        (
            format!("{CONFIGURATION}/resources/xsl/EN16931-CII-validation.xsl"),
            cen_compiled(),
        ),
        (
            format!("{CONFIGURATION}/resources/xsl/XRechnung-CII-validation.xsl"),
            xrechnung_compiled(),
        ),
        (
            format!("{CEN}/schematron/EN16931-CII-validation.sch"),
            rules("EN 16931", CEN_CHECKS),
        ),
        (
            format!("{XRECHNUNG}/schematron/cii/XRechnung-CII-validation.sch"),
            rules(
                "Schematron Version 4.5.6 - XRechnung 1.2.3 compatible - CII",
                XRECHNUNG_CHECKS,
            ),
        ),
    ];
    for (path, text) in files {
        let text = change(&path, text);
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("a folder")).expect("create");
        fs::write(path, text).expect("write");
    }
    [CONFIGURATION, CEN, XRECHNUNG].map(|name| root.join(name))
}

fn load(test: &str) -> StrictInvoice {
    let [configuration, cen, xrechnung] = sources(test, |_, text| text);
    StrictInvoice::load_kosit(configuration, cen, xrechnung).expect("load")
}

fn invoice(ids: &[&str], amount: &str, note: Option<&str>) -> Vec<u8> {
    let contexts: String = ids
        .iter()
        .map(|id| format!("<rsm:Context><rsm:ID>{id}</rsm:ID></rsm:Context>"))
        .collect();
    let note = note
        .map(|it| format!("<rsm:Note>{it}</rsm:Note>"))
        .unwrap_or_default();
    format!(
        "<rsm:CrossIndustryInvoice xmlns:rsm='{CII}'>{contexts}<rsm:Amount>{amount}</rsm:Amount>{note}</rsm:CrossIndustryInvoice>"
    )
    .into_bytes()
}

fn ids(report: &ValidationReport) -> Vec<(String, Severity, Severity)> {
    let findings = report.failures().iter().chain(report.warnings());
    let ids = findings.map(|it| {
        (
            it.rule_id().to_owned(),
            it.original_severity(),
            it.severity(),
        )
    });
    ids.collect()
}

#[test]
fn loads_the_scenarios_for_cii_as_profiles_and_records_the_sources() {
    let validator = load("loads");
    let titles: Vec<_> = validator.profiles().iter().map(|it| it.title()).collect();
    let expected = [
        "Strict (CII)",
        "Loose (CII)",
        "Noted (CII)",
        "Normalized (CII)",
    ];
    assert_eq!(titles, expected.map(Some));
    let strict = validator.profile(&ProfileId::new("urn:strict").expect("id"));
    assert!(strict.is_some_and(|it| it.problems().is_empty()));
    // A match without exactly one string gives no guideline ID.
    let noted = &validator.profiles()[2];
    assert!(!noted.is_identified());

    let kosit = validator.package().kosit().expect("KoSIT provenance");
    let value = |version: &VersionInfo| match version {
        VersionInfo::Known { value, .. } => value.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(value(kosit.configuration().version()), "2026-01-02");
    assert_eq!(value(kosit.cen().version()), "9.8.7");
    assert_eq!(value(kosit.xrechnung().version()), "4.5.6");
    assert_eq!(value(kosit.xrechnung_specification()), "1.2.3");
    assert_eq!(kosit.cen().files_sha256().len(), 64);
    assert!(kosit.cen().archive_sha256().is_none());
}

#[test]
fn selects_the_only_matching_scenario_and_applies_its_levels() {
    let validator = load("selects");
    let report = validator
        .validate_scenario(&invoice(&["urn:strict"], "-1", Some("long note")))
        .expect("report");
    let selection = report.scenario().expect("a selection");
    assert_eq!(selection.matched(), ["Strict (CII)"]);
    assert_eq!(selection.selected(), Some("Strict (CII)"));
    // Both errors are lowered by the scenario: KoSIT accepts the invoice.
    assert_eq!(
        ids(&report),
        [
            ("A-1".into(), Severity::Error, Severity::Warning),
            ("B-1".into(), Severity::Error, Severity::Information),
        ]
    );
    assert_eq!(report.status(), ValidationStatus::Valid);

    // Each rule file has its own accounting and names its file.
    let accounting = report.accounting();
    assert_eq!(accounting.source_assertions(), 4);
    assert_eq!(accounting.assertions_not_executed(), 0);
    let files: Vec<_> = accounting
        .rules()
        .iter()
        .map(|it| it.rule().rule_file())
        .collect();
    assert_eq!(
        files,
        [
            "cen/schematron/EN16931-CII-validation.sch",
            "cen/schematron/EN16931-CII-validation.sch",
            "xrechnung/schematron/cii/XRechnung-CII-validation.sch"
        ]
    );
    assert_eq!(accounting.checks().failed(), 2);

    // Without the overrides the same failure is an error.
    let report = validator
        .validate_scenario(&invoice(&["urn:loose"], "-1", None))
        .expect("report");
    assert_eq!(
        ids(&report),
        [("A-1".into(), Severity::Error, Severity::Error)]
    );
    assert_eq!(report.status(), ValidationStatus::Invalid);
    assert_eq!(report.accounting().source_assertions(), 3);
}

#[test]
fn rejects_an_invoice_without_exactly_one_scenario() {
    let validator = load("rejects");
    let none = validator
        .validate_scenario(&invoice(&["urn:unknown"], "1", None))
        .expect("report");
    let several = validator
        .validate_scenario(&invoice(&["urn:strict"], "1", Some("both")))
        .expect("report");
    for (report, id) in [
        (none, "SI-KOSIT-NO-SCENARIO"),
        (several, "SI-KOSIT-SEVERAL-SCENARIOS"),
    ] {
        assert_eq!(report.status(), ValidationStatus::Invalid);
        let failure = &report.failures()[0];
        assert_eq!(
            (failure.kind(), failure.rule_id()),
            (FindingKind::Scenario, id)
        );
        let skipped = StageOutcome::NotExecuted(NotExecutedReason::NoScenario);
        assert_eq!(report.stages().xsd(), skipped);
        assert_eq!(report.stages().schematron(), skipped);
        assert_eq!(report.scenario().and_then(|it| it.selected()), None);
        assert!(report.gaps().is_empty());
    }
}

#[test]
fn a_match_with_an_error_is_not_true() {
    let validator = load("error");
    let report = validator
        .validate_scenario(&invoice(&["urn:strict", "urn:other"], "1", None))
        .expect("report");
    let selection = report.scenario().expect("a selection");
    assert_eq!(selection.selected(), Some("Strict (CII)"));
    assert_eq!(selection.errors().len(), 1);
    assert_eq!(selection.errors()[0].0, "Normalized (CII)");
    assert!(selection.errors()[0].1.starts_with("XPTY0004"));
    assert_eq!(report.status(), ValidationStatus::Valid);
}

#[test]
fn a_scenario_that_is_not_for_cii_is_named_and_incomplete() {
    let validator = load("other");
    let report = validator
        .validate_scenario(b"<o:Other xmlns:o='urn:other'/>")
        .expect("report");
    assert_eq!(
        report.scenario().and_then(|it| it.selected()),
        Some("Other")
    );
    assert_eq!(report.status(), ValidationStatus::Incomplete);
    let skipped = StageOutcome::NotExecuted(NotExecutedReason::ScenarioUnsupported);
    assert_eq!(report.stages().xsd(), skipped);
    assert!(report.gaps()[0].to_string().contains("not for CII"));
}

#[test]
fn a_profile_asked_for_must_be_the_selected_scenario() {
    let validator = load("asked");
    let loose = ProfileId::new("urn:loose").expect("id");
    let report = validator
        .validate(&invoice(&["urn:strict"], "1", None), &loose)
        .expect("report");
    assert_eq!(report.failures()[0].rule_id(), "SI-KOSIT-OTHER-SCENARIO");
    assert_eq!(report.status(), ValidationStatus::Invalid);
    let report = validator
        .validate(&invoice(&["urn:loose"], "1", None), &loose)
        .expect("report");
    assert_eq!(report.status(), ValidationStatus::Valid);
}

#[test]
fn xml_that_is_not_well_formed_has_no_selection() {
    let validator = load("xml");
    let report = validator.validate_scenario(b"<a>").expect("report");
    assert!(report.scenario().is_none());
    assert_eq!(report.failures()[0].kind(), FindingKind::Xml);
    assert_eq!(report.status(), ValidationStatus::Invalid);
}

#[test]
fn refuses_releases_that_the_configuration_does_not_name_or_that_differ() {
    let refused = |test: &str, change: &dyn Fn(&str, String) -> String| {
        let [configuration, cen, xrechnung] = sources(test, change);
        let error = StrictInvoice::load_kosit(configuration, cen, xrechnung).expect_err("refused");
        assert_eq!(
            error.kind(),
            LoadErrorKind::KositMismatch,
            "{test}: {error}"
        );
        error.to_string()
    };
    // The configuration names another CEN release.
    let message = refused("version", &|path, text| {
        if path.ends_with("scenarios.xml") {
            text.replace("en16931-cii-9.8.7", "en16931-cii-9.8.8")
        } else {
            text
        }
    });
    assert!(message.contains("9.8.8"), "{message}");
    // The configuration's copy has another test than the release.
    let message = refused("test", &|path, text| {
        if path.ends_with("EN16931-CII-validation.xsl") {
            text.replace(". &gt; 0", ". &gt;= 0")
        } else {
            text
        }
    });
    assert!(message.contains("differs"), "{message}");
    // A check of the release is a report, not an assert.
    let message = refused("missing", &|path, text| {
        if path.ends_with("XRechnung-CII-validation.sch") {
            text.replace("assert", "report")
        } else {
            text
        }
    });
    assert!(message.contains("differs"), "{message}");
}

/// The release changes a rule, but every check stays as it was. Loading must
/// be refused all the same.
#[test]
fn refuses_a_release_whose_rules_differ_while_the_checks_are_the_same() {
    let cases: [(&str, &str, &Change); 4] = [
        // Another context.
        ("context", "has the context", &|text| {
            text.replace("context='//rsm:Amount'", "context='//rsm:Note'")
        }),
        // The same context, written differently in effect.
        ("narrower", "has the context", &|text| {
            text.replace("context='//rsm:Amount'", "context='//rsm:Amount[1]'")
        }),
        // Both rules in one pattern: the first now pre-empts the second.
        ("pattern", "another pattern", &|text| {
            text.replace("</rule></pattern>\n<pattern><rule", "</rule><rule")
        }),
        // The two patterns in the other order.
        ("order", "has the context", &|text| {
            let (first, second) = text.split_once("\n<pattern>").expect("two patterns");
            let (head, first) = first.split_once("<pattern>").expect("a pattern");
            let (second, tail) = second.split_once("</pattern>").expect("an end");
            format!("{head}<pattern>{second}</pattern>\n<pattern>{first}{tail}")
        }),
    ];
    for (test, reason, change) in cases {
        let [configuration, cen, xrechnung] = sources(&format!("rules-{test}"), |path, text| {
            if path.ends_with("EN16931-CII-validation.sch") {
                let changed = change(&text);
                assert_ne!(changed, text, "{test} changed nothing");
                changed
            } else {
                text
            }
        });
        let error = StrictInvoice::load_kosit(configuration, cen, xrechnung).expect_err("refused");
        assert_eq!(
            error.kind(),
            LoadErrorKind::KositMismatch,
            "{test}: {error}"
        );
        assert!(error.to_string().contains(reason), "{test}: {error}");
    }
}

/// The configuration's XSLT is checked as well: a rule that is not in
/// SchXslt's form, or that lacks its context, refuses the load.
#[test]
fn refuses_compiled_xslt_without_the_rule_form() {
    let cases: [(&str, &Change); 2] = [
        ("no-context", &|text| {
            text.replace("name='context'", "name='other'")
        }),
        ("check-outside", &|text| {
            text.replace("</xsl:stylesheet>", "<xsl:template match='/'><svrl:failed-assert id='X'><xsl:attribute name='test'>t</xsl:attribute></svrl:failed-assert></xsl:template></xsl:stylesheet>")
        }),
    ];
    for (test, change) in cases {
        let [configuration, cen, xrechnung] = sources(&format!("xslt-{test}"), |path, text| {
            if path.ends_with("EN16931-CII-validation.xsl") {
                change(&text)
            } else {
                text
            }
        });
        let error = StrictInvoice::load_kosit(configuration, cen, xrechnung).expect_err("refused");
        assert_eq!(
            error.kind(),
            LoadErrorKind::KositMismatch,
            "{test}: {error}"
        );
    }
}

#[test]
fn a_package_has_no_scenarios() {
    // The CEN release, loaded as a package of its own.
    let [_, cen, _] = sources("package", |_, text| text);
    let package = StrictInvoice::load_package(cen).expect("load");
    assert!(package.package().kosit().is_none());
    let result = package.validate_scenario(b"<a/>");
    assert!(matches!(result, Err(ValidateError::NoScenarios)));
}

#[test]
fn a_match_that_reaches_a_limit_leaves_the_invoice_incomplete() {
    let [configuration, cen, xrechnung] = sources("limit", |_, text| text);
    let limits = Limits::default().with_max_steps(2);
    let validator =
        StrictInvoice::load_kosit_with_limits(configuration, cen, xrechnung, limits).expect("load");
    let report = validator
        .validate_scenario(&invoice(&["urn:loose"], "1", None))
        .expect("report");
    let selection = report.scenario().expect("a selection");
    assert!(!selection.undecided().is_empty());
    assert_eq!(selection.selected(), None);
    assert_eq!(report.status(), ValidationStatus::Incomplete);
    let skipped = StageOutcome::NotExecuted(NotExecutedReason::ScenarioUndecided);
    assert_eq!(report.stages().xsd(), skipped);
}
