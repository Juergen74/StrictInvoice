//! Tests with packages and invoices written for this project.
#![allow(clippy::panic, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};

use strictinvoice::{
    Availability, FindingKind, Gap, GapReason, GapScope, Limits, LoadErrorKind, NotExecutedReason,
    ProblemKind, ProfileId, ResourceRole, Severity, Stage, StageOutcome, StrictInvoice,
    ValidateError, ValidationReport, ValidationStatus, VersionInfo,
};

const ID: &str = "GuidelineSpecifiedDocumentContextParameter";
const SCHEMA: &str = "<xs:schema xmlns:xs='http://www.w3.org/2001/XMLSchema'
    xmlns:i='urn:inv' targetNamespace='urn:inv' elementFormDefault='qualified'>
  <xs:element name='Invoice' type='i:InvoiceType'/>
  <xs:complexType name='InvoiceType'><xs:sequence>
    <xs:element name='GuidelineSpecifiedDocumentContextParameter' type='i:ContextType'/>
    <xs:element name='Line' type='i:LineType' minOccurs='0' maxOccurs='unbounded'/>
  </xs:sequence></xs:complexType>
  <xs:complexType name='ContextType'><xs:sequence>
    <xs:element name='ID' type='i:TextType'/>
  </xs:sequence></xs:complexType>
  <xs:complexType name='LineType'><xs:sequence>
    <xs:element name='Amount' type='i:AmountType' maxOccurs='unbounded'/>
    <xs:element name='Note' type='i:TextType' minOccurs='0'/>
  </xs:sequence></xs:complexType>
  <xs:complexType name='AmountType'><xs:simpleContent><xs:extension base='xs:decimal'>
    <xs:attribute name='unit' type='xs:token'/>
  </xs:extension></xs:simpleContent></xs:complexType>
  <xs:complexType name='TextType'><xs:simpleContent>
    <xs:extension base='xs:string'/></xs:simpleContent></xs:complexType>
</xs:schema>";
/// Three checks for an amount, a warning for a note, and a rule that comes too
/// late for the amounts.
const AMOUNTS: &str = "<pattern>
  <rule context='//i:Amount'>
    <assert id='POSITIVE' test='. > 0'>The amount must
      be positive.</assert>
    <report test='@unit = \"old\"'>The unit is old.</report>
    <assert id='SMALL' flag='warning' test='. &lt; 100'>The amount is large.</assert>
  </rule>
  <rule context='//*'><assert id='ANY' test='true()'/></rule>
</pattern>";

fn rules(content: &str) -> String {
    format!(
        "<schema xmlns='http://purl.oclc.org/dsdl/schematron' queryBinding='xslt2'>
<title>Rules for Factur-X; 1.2.3; Test</title><ns prefix='i' uri='urn:inv'/>
<pattern><rule context='//i:{ID}/i:ID'>
<assert id='ID' test=\"document('codes.xml')/codes/cl[@id='1']/v[@value=current()]\"/></rule></pattern>
{content}</schema>"
    )
    .replace("[@value=current()]", "[@value=$id]")
    .replace("i:ID'>\n", "i:ID'><let name='id' value='.'/>")
}

fn codes(ids: &[&str]) -> String {
    let values: String = ids.iter().map(|id| format!("<v value='{id}'/>")).collect();
    format!("<codes><cl id='1'>{values}</cl></codes>")
}

/// A folder for one test, with the files of some profiles.
fn package(test: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("api")
        .join(test);
    if root.exists() {
        fs::remove_dir_all(&root).expect("remove");
    }
    fs::create_dir_all(&root).expect("create");
    for (path, text) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("a folder")).expect("create");
        fs::write(path, text).expect("write");
    }
    root
}

/// A package with the profile `urn:a`, and the given patterns.
fn with_rules(test: &str, content: &str) -> StrictInvoice {
    let rules = rules(content);
    let codes = codes(&["urn:a", "urn:a:other"]);
    let files = [
        ("S/a/a.sch", rules.as_str()),
        ("S/a/codes.xml", &codes),
        ("S/a/a.xsd", SCHEMA),
    ];
    StrictInvoice::load_package(package(test, &files)).expect("a package")
}

fn id(text: &str) -> ProfileId {
    ProfileId::new(text).expect("an identifier")
}

fn invoice(lines: &str) -> String {
    format!("<i:Invoice xmlns:i='urn:inv'><i:{ID}><i:ID>urn:a</i:ID></i:{ID}>{lines}</i:Invoice>")
}

fn line(amount: &str) -> String {
    format!("<i:Line><i:Amount>{amount}</i:Amount></i:Line>")
}

/// Validates against `urn:a`, and checks what must hold for every report.
#[track_caller]
fn run(validator: &StrictInvoice, xml: &str) -> ValidationReport {
    let report = validator
        .validate(xml.as_bytes(), &id("urn:a"))
        .expect("a report");
    check(validator, &report);
    report
}

#[track_caller]
fn check(validator: &StrictInvoice, report: &ValidationReport) {
    let complete = report.gaps().is_empty();
    assert_eq!(report.is_complete(), complete);
    let expected = match (report.failures().is_empty(), complete) {
        (false, _) => ValidationStatus::Invalid,
        (true, false) => ValidationStatus::Incomplete,
        (true, true) => ValidationStatus::Valid,
    };
    assert_eq!(report.status(), expected);
    assert!(
        report
            .failures()
            .iter()
            .all(|it| it.severity() == Severity::Error)
    );
    assert!(
        report
            .warnings()
            .iter()
            .all(|it| it.severity() == Severity::Warning)
    );
    let accounting = report.accounting();
    let count = |scope: fn(&GapScope) -> bool| {
        let gaps = report.gaps().iter();
        gaps.filter(|gap| scope(gap.scope())).count()
    };
    assert_eq!(
        accounting.checks().gap(),
        count(|it| matches!(it, GapScope::Check(..)))
    );
    let stages = [Stage::Xml, Stage::Xsd, Stage::Schematron];
    let outcomes = [
        report.stages().xml(),
        report.stages().xsd(),
        report.stages().schematron(),
    ];
    for (stage, outcome) in stages.into_iter().zip(outcomes) {
        let gaps = report.gaps().iter();
        let gaps = gaps.filter(|gap| matches!(gap.scope(), GapScope::Stage(it) if *it == stage));
        let gaps = gaps.count();
        assert!(gaps <= 1);
        let is_skipped = matches!(outcome, StageOutcome::NotExecuted(_));
        assert!(!is_skipped || gaps == 1);
        assert!(gaps == 0 || is_skipped || outcome == StageOutcome::Incomplete);
    }
    let [_, xsd, schematron] = outcomes;
    if count(|it| matches!(it, GapScope::XsdNode(_))) > 0 {
        assert_eq!(xsd, StageOutcome::Incomplete);
    }
    if count(|it| matches!(it, GapScope::Placement(_) | GapScope::Check(..))) > 0 {
        assert_eq!(schematron, StageOutcome::Incomplete);
    }
    let was_executed = !matches!(report.stages().schematron(), StageOutcome::NotExecuted(_));
    let skipped = accounting.assertions_not_executed();
    assert_eq!(
        skipped,
        if was_executed {
            0
        } else {
            accounting.source_assertions()
        }
    );
    let profile = validator
        .profiles()
        .iter()
        .find(|it| it.provenance() == report.provenance().profile());
    let is_ready = profile.expect("the profile").availability() == Availability::Ready;
    assert_eq!(is_ready, count(|it| matches!(it, GapScope::Profile)) == 0);
}

fn gaps(report: &ValidationReport) -> Vec<String> {
    report.gaps().iter().map(Gap::to_string).collect()
}

/// Profile gaps, stage gaps, placement gaps, check gaps and schema gaps.
fn gap_counts(report: &ValidationReport) -> [usize; 5] {
    let mut counts = [0; 5];
    for gap in report.gaps() {
        counts[match gap.scope() {
            GapScope::Profile => 0,
            GapScope::Stage(_) => 1,
            GapScope::Placement(_) => 2,
            GapScope::Check(..) => 3,
            GapScope::XsdNode(_) => 4,
            _ => panic!("{gap}"),
        }] += 1;
    }
    counts
}

#[test]
fn a_valid_invoice_has_an_answer_for_every_check() {
    let validator = with_rules("valid", AMOUNTS);
    let report = run(&validator, &invoice(&(line("5") + &line("7.5"))));
    assert_eq!(report.status(), ValidationStatus::Valid);
    let stages = report.stages();
    let outcomes = [stages.xml(), stages.xsd(), stages.schematron()];
    assert_eq!(outcomes, [StageOutcome::Succeeded; 3]);

    let accounting = report.accounting();
    assert_eq!(accounting.source_assertions(), 5);
    // 7 elements: ID once, the amounts twice, and the others five times.
    let checks = accounting.checks();
    assert_eq!(
        (checks.passed(), checks.failed(), checks.gap()),
        (1 + 2 * 3 + 5, 0, 0)
    );
    let placements = accounting.placements();
    assert_eq!((placements.fired(), placements.preempted()), (1 + 2 + 5, 2));
    assert_eq!(placements.no_match(), 3 * 7 - 8 - 2);
    assert_eq!((placements.undecided(), placements.not_reached()), (0, 0));
    let xsd = accounting.xsd();
    assert_eq!((xsd.valid(), xsd.violating(), xsd.undecided()), (7, 0, 0));
    let amounts = &accounting.rules()[1];
    assert_eq!(
        amounts.rule().source().expect("a rule").text(),
        "//i:Amount"
    );
    assert_eq!(
        (amounts.rule().pattern(), amounts.placements().fired()),
        (1, 2)
    );
    assert_eq!(amounts.checks().passed(), 6);
}

#[test]
fn findings_say_what_is_wrong_and_where() {
    let validator = with_rules("findings", AMOUNTS);
    let lines = line("500") + &line("5</i:Amount><i:Amount unit='old'>-1");
    let xml = invoice(&lines);
    let report = run(&validator, &xml);
    assert_eq!(report.status(), ValidationStatus::Invalid);
    assert!(report.is_complete());
    assert_eq!(report.stages().schematron(), StageOutcome::Failed);

    let [positive, old] = report.failures() else {
        panic!("{:?}", report.failures());
    };
    assert_eq!(
        (positive.rule_id(), positive.rule_id_is_generated()),
        ("POSITIVE", false)
    );
    assert_eq!(positive.message(), "The amount must be positive.");
    assert_eq!(positive.kind(), FindingKind::Schematron);
    let location = positive.location();
    assert_eq!(&xml[location.span()], "<i:Amount unit='old'>-1</i:Amount>");
    assert_eq!(location.position().byte(), location.span().start);
    assert_eq!(
        (location.position().line(), location.position().column()),
        (1, location.span().start + 1)
    );
    let path = "/Q{urn:inv}Invoice[1]/Q{urn:inv}Line[2]/Q{urn:inv}Amount[2]";
    assert_eq!(location.path().as_deref(), Some(path));
    let source = positive.source().expect("an assertion");
    assert_eq!((source.file(), source.position().line()), ("a/a.sch", 6));
    assert_eq!(source.text(), ". > 0");

    assert!(
        old.rule_id_is_generated() && old.rule_id().starts_with("SI-"),
        "{old}"
    );
    assert_eq!(old.location(), location);
    assert!(
        old.to_string()
            .ends_with(&format!("error {}: The unit is old.", old.rule_id()))
    );
    let [large] = report.warnings() else {
        panic!("{:?}", report.warnings());
    };
    assert_eq!(
        (large.rule_id(), large.severity()),
        ("SMALL", Severity::Warning)
    );
}

#[test]
fn warnings_do_not_change_the_status() {
    let validator = with_rules("warnings", AMOUNTS);
    let report = run(&validator, &invoice(&line("500")));
    assert_eq!(report.status(), ValidationStatus::Valid);
    assert_eq!(report.warnings().len(), 1);
}

#[test]
fn findings_are_in_document_order() {
    let patterns = "<pattern><rule context='//i:Amount'><assert id='P1' test='false()'/>
        <assert id='P2' test='false()'/></rule></pattern>
        <pattern><rule context='//i:Line'><assert id='P3' test='false()'/></rule>
        <rule context='//i:Amount'><assert id='P4' test='false()'/></rule></pattern>";
    let validator = with_rules("order", patterns);
    let report = run(&validator, &invoice(&(line("1") + &line("2"))));
    let ids: Vec<_> = report.failures().iter().map(|it| it.rule_id()).collect();
    assert_eq!(ids, ["P3", "P1", "P2", "P4", "P3", "P1", "P2", "P4"]);
}

#[test]
fn schema_violations_stop_the_rules() {
    let validator = with_rules("schema_violations", AMOUNTS);
    let lines = "<i:Line><i:Amount code='1'>-5 EUR</i:Amount></i:Line><i:Other/>";
    let report = run(&validator, &invoice(lines));
    assert_eq!(report.status(), ValidationStatus::Invalid);
    assert!(!report.is_complete());
    assert_eq!(report.stages().xsd(), StageOutcome::Failed);
    let reason = NotExecutedReason::XsdFailed;
    assert_eq!(
        report.stages().schematron(),
        StageOutcome::NotExecuted(reason)
    );
    assert_eq!(gaps(&report), ["stage Schematron: not executed, XsdFailed"]);
    let accounting = report.accounting();
    assert_eq!(accounting.assertions_not_executed(), 5);
    assert_eq!(
        (
            accounting.checks().passed(),
            accounting.placements().no_match()
        ),
        (0, 0)
    );

    let found: Vec<_> = report.failures().iter().map(|it| it.rule_id()).collect();
    let expected = [
        "SI-XSD-INVALID-VALUE",
        "SI-XSD-UNEXPECTED-ATTRIBUTE",
        "SI-XSD-UNEXPECTED-ELEMENT",
    ];
    assert_eq!(found, expected);
    let attribute = &report.failures()[1];
    let path = "/Q{urn:inv}Invoice[1]/Q{urn:inv}Line[1]/Q{urn:inv}Amount[1]/@code";
    assert_eq!(attribute.location().path().as_deref(), Some(path));
    assert!(attribute.rule_id_is_generated());
    assert_eq!(attribute.kind(), FindingKind::Xsd);
    let source = attribute.source().expect("a component");
    assert_eq!(
        (source.file(), source.text()),
        ("a/a.xsd", "complexType AmountType")
    );
}

#[test]
fn an_unknown_root_has_no_source() {
    let validator = with_rules("unknown_root", AMOUNTS);
    let report = run(&validator, "<a/>");
    assert_eq!(report.failures()[0].rule_id(), "SI-XSD-UNKNOWN-ROOT");
    assert_eq!(report.failures()[0].source(), None);
    assert_eq!(
        report.failures()[0].location().path().as_deref(),
        Some("/a[1]")
    );
}

#[test]
fn xml_that_cannot_be_read_gives_a_report() {
    let validator = with_rules("unreadable_xml", AMOUNTS);
    let skipped = StageOutcome::NotExecuted(NotExecutedReason::XmlNotParsed);
    let broken = run(&validator, "<a>\n</b>");
    assert_eq!(broken.status(), ValidationStatus::Invalid);
    let failure = &broken.failures()[0];
    assert_eq!(
        (failure.kind(), failure.rule_id()),
        (FindingKind::Xml, "SI-XML-NOT-WELL-FORMED")
    );
    assert_eq!(
        (
            failure.location().position().line(),
            failure.location().path()
        ),
        (2, None)
    );
    assert_eq!(broken.stages().xml(), StageOutcome::Failed);
    assert_eq!(gap_counts(&broken), [0, 2, 0, 0, 0]);

    for (xml, expected) in [
        (
            "<!DOCTYPE a><a/>",
            "stage Xml: not supported: document type declaration",
        ),
        (
            "<?xml version='1.0' encoding='UTF-16'?><a/>",
            "stage Xml: not supported: encoding UTF-16",
        ),
        (
            "<?xml version='1.1'?><a/>",
            "stage Xml: not supported: XML version 1.1",
        ),
    ] {
        let report = run(&validator, xml);
        assert_eq!(report.status(), ValidationStatus::Incomplete, "{xml}");
        assert_eq!(report.stages().xml(), StageOutcome::Incomplete);
        assert_eq!(
            [report.stages().xsd(), report.stages().schematron()],
            [skipped; 2]
        );
        assert_eq!(gaps(&report)[0], expected);
    }
}

/// The table in `docs/ARCHITECTURE.md`, section 8.
#[test]
fn each_kind_of_gap_is_reported_once_for_its_unit() {
    let two_lines = invoice(&(line("5") + &line("6")));
    let assertion = |context: &str, test: &str| {
        format!(
            "<pattern><rule context='{context}'><assert id='X' test=\"{test}\"/></rule></pattern>"
        )
    };
    // Problems, and then profile, stage, placement, check and schema gaps.
    for (name, rules, problems, expected) in [
        (
            "fires",
            assertion("//i:Amount", "format-number(., '0')"),
            1,
            [1, 0, 0, 2, 0],
        ),
        (
            "never",
            assertion("//i:Note", "format-number(., '0')"),
            1,
            [1, 0, 0, 0, 0],
        ),
        (
            "context",
            assertion("//i:Line[last()]", "true()"),
            1,
            // Every element.
            [1, 0, 7, 0, 0],
        ),
        (
            "list",
            assertion("/i:Invoice", "document('no.xml')/a"),
            1,
            [1, 0, 0, 1, 0],
        ),
        (
            "error",
            assertion("/i:Invoice", "xs:decimal('x') = 1"),
            0,
            [0, 0, 0, 1, 0],
        ),
    ] {
        let validator = with_rules(&format!("gaps_{name}"), &rules);
        let profile = &validator.profiles()[0];
        assert_eq!(profile.problems().len(), problems, "{name}: {profile:?}");
        let report = run(&validator, &two_lines);
        assert_eq!(report.status(), ValidationStatus::Incomplete, "{name}");
        assert_eq!(gap_counts(&report), expected, "{name}: {:?}", gaps(&report));
        match report.gaps().last().expect("a gap").reason() {
            GapReason::Unsupported(feature) => {
                assert_eq!(feature.problem(), profile.problems().first(), "{name}");
                assert_eq!(feature.name(), profile.problems()[0].message());
            }
            GapReason::MissingResource(file) => {
                assert_eq!((name, file.as_str()), ("list", "no.xml"))
            }
            GapReason::DynamicError(error) => {
                assert_eq!((name, error.code()), ("error", "FORG0001"))
            }
            GapReason::ProfilePartial => assert_eq!(name, "never"),
            other => panic!("{name}: {other:?}"),
        }
    }
}

#[test]
fn the_reason_of_a_gap_is_the_problem_of_its_rule() {
    let patterns = "<pattern>
        <rule context='//i:Line'><assert id='A' test='position()'/></rule>
        <rule context='//i:Amount'><let name='v' value='last()'/><assert id='B' test='$v'/>
          <assert id='C' test='true()'/>
          <let name='w' value='position()'/></rule></pattern>";
    let validator = with_rules("reasons", patterns);
    let report = run(&validator, &invoice(&line("5")));
    let names = report
        .gaps()
        .iter()
        .filter_map(|gap| match (gap.scope(), gap.reason()) {
            (GapScope::Check(check, _), GapReason::Unsupported(feature)) => {
                let line = feature.problem()?.position()?.line();
                Some((check.rule_id().to_owned(), line))
            }
            _ => None,
        });
    let expected = [("A", 5), ("B", 6), ("C", 6)].map(|(id, line)| (id.to_owned(), line));
    assert_eq!(names.collect::<Vec<_>>(), expected);
}

#[test]
fn a_partial_profile_can_find_an_invoice_invalid() {
    let rules = format!(
        "{AMOUNTS}<pattern><rule context='//i:Note'><assert test='last()'/></rule></pattern>"
    );
    let validator = with_rules("partial_invalid", &rules);
    assert_eq!(
        validator.profiles()[0].availability(),
        Availability::Partial
    );
    let report = run(&validator, &invoice(&line("-5")));
    assert_eq!(report.status(), ValidationStatus::Invalid);
    assert!(!report.is_complete());
}

#[test]
fn a_schema_with_a_problem_never_succeeds() {
    let schema = SCHEMA.replace(
        "<xs:element name='Note' type='i:TextType' minOccurs='0'/>",
        "<xs:element name='Note' type='i:NoteType' minOccurs='0'/>",
    );
    let schema = schema.replace(
        "</xs:schema>",
        "<xs:complexType name='NoteType'><xs:all/></xs:complexType></xs:schema>",
    );
    let rules = rules(AMOUNTS);
    let codes = codes(&["urn:a"]);
    let files = [
        ("S/a/a.sch", rules.as_str()),
        ("S/a/codes.xml", &codes),
        ("S/a/a.xsd", &schema),
    ];
    let validator =
        StrictInvoice::load_package(package("partial_schema", &files)).expect("a package");
    let skipped = StageOutcome::NotExecuted(NotExecutedReason::XsdIncomplete);

    // Nothing in this invoice needs the unsupported type.
    let report = run(&validator, &invoice(&line("5")));
    assert_eq!(report.status(), ValidationStatus::Incomplete);
    assert_eq!(report.stages().xsd(), StageOutcome::Incomplete);
    assert_eq!(report.stages().schematron(), skipped);
    assert_eq!(gap_counts(&report), [1, 1, 0, 0, 0]);

    let note = "<i:Line><i:Amount>5</i:Amount><i:Note>a</i:Note></i:Line>";
    let report = run(&validator, &invoice(note));
    assert_eq!(gap_counts(&report), [1, 1, 0, 0, 1]);
    let report = run(&validator, &invoice("<i:Line/>"));
    assert_eq!(report.status(), ValidationStatus::Invalid);
}

#[test]
fn an_instance_type_is_undecided() {
    let validator = with_rules("instance_type", AMOUNTS);
    let xsi = "xmlns:xsi='http://www.w3.org/2001/XMLSchema-instance'";
    let lines = format!("<i:Line {xsi} xsi:type='i:LineType'><i:Amount>5</i:Amount></i:Line>");
    let report = run(&validator, &invoice(&lines));
    assert_eq!(report.status(), ValidationStatus::Incomplete);
    assert_eq!(gap_counts(&report), [0, 1, 0, 0, 1]);
    assert!(gaps(&report)[1].ends_with("schema: not supported: xsi:type"));
}

#[test]
fn a_limit_gives_a_gap() {
    let files = [
        ("S/a/a.sch", rules(AMOUNTS)),
        ("S/a/codes.xml", codes(&["urn:a"])),
        ("S/a/a.xsd", SCHEMA.to_owned()),
    ];
    let files = files.each_ref().map(|(path, text)| (*path, text.as_str()));
    let root = package("limits", &files);
    let xml = invoice(&line("5"));
    let load = |limits| StrictInvoice::load_package_with_limits(&root, limits);

    let validator = load(Limits::default().with_max_steps(20)).expect("a package");
    let report = run(&validator, &xml);
    assert_eq!(report.status(), ValidationStatus::Incomplete);
    assert_eq!(report.stages().schematron(), StageOutcome::Incomplete);
    assert_eq!(
        gaps(&report)[0],
        "stage Schematron: limit reached: evaluation steps"
    );
    assert!(report.accounting().placements().not_reached() > 0);

    for (limits, expected) in [
        (
            Limits::default().with_max_xml_bytes(xml.len() - 1),
            "bytes of the invoice",
        ),
        (
            Limits::default().with_max_xml_nodes(5),
            "nodes of the invoice",
        ),
    ] {
        let report = run(&load(limits).expect("a package"), &xml);
        assert_eq!(report.status(), ValidationStatus::Incomplete);
        assert_eq!(
            gaps(&report)[0],
            format!("stage Xml: limit reached: {expected}")
        );
    }
    for limits in [
        Limits::default().with_max_entries(3),
        Limits::default().with_max_total_bytes(9),
    ] {
        assert_eq!(
            load(limits).expect_err("a limit").kind(),
            LoadErrorKind::LimitReached
        );
    }
}

#[test]
fn the_package_decides_which_profiles_exist() {
    let rules = rules(AMOUNTS);
    let (a, b) = (
        codes(&["urn:a", "urn:a:other"]),
        codes(&["urn:new:profile"]),
    );
    let files = [
        ("S/1/a.sch", rules.as_str()),
        ("S/1/codes.xml", &a),
        ("S/1/a.xsd", SCHEMA),
        ("S/2/b.sch", &rules),
        ("S/2/codes.xml", &b),
        ("S/2/b.xsd", SCHEMA),
    ];
    let root = package("new_profile", &files);
    let validator = StrictInvoice::load_package(&root).expect("a package");
    let [first, second] = validator.profiles() else {
        panic!("{validator:?}");
    };
    assert_eq!(
        (first.id(), first.aliases()),
        (&id("urn:a"), &[id("urn:a:other")][..])
    );
    assert_eq!(first.title(), Some("Rules for Factur-X; 1.2.3; Test"));
    assert_eq!(second.id().as_str(), "urn:new:profile");
    assert!(second.is_identified());
    assert_eq!(second.availability(), Availability::Ready);
    assert_eq!(
        validator
            .profile(&id("urn:a:other"))
            .expect("a profile")
            .id(),
        first.id()
    );

    let xml = invoice(&line("5")).replace("urn:a<", "urn:new:profile<");
    let report = validator
        .validate(xml.as_bytes(), &id("urn:new:profile"))
        .expect("a report");
    assert_eq!(report.status(), ValidationStatus::Valid);
    // The caller selects the profile, not the invoice.
    let report = run(&validator, &xml);
    assert_eq!(report.failures()[0].rule_id(), "ID");
    match validator.validate(xml.as_bytes(), &ProfileId::EN16931) {
        Err(ValidateError::UnknownProfile {
            profile, available, ..
        }) => {
            assert_eq!(profile, ProfileId::EN16931);
            assert_eq!(available, [id("urn:a"), id("urn:new:profile")]);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn two_profiles_with_one_identifier_are_ambiguous() {
    let rules = rules(AMOUNTS);
    let (a, b) = (codes(&["urn:a", "urn:both"]), codes(&["urn:b", "urn:both"]));
    let files = [
        ("S/1/a.sch", rules.as_str()),
        ("S/1/codes.xml", &a),
        ("S/1/a.xsd", SCHEMA),
        ("S/2/b.sch", &rules),
        ("S/2/codes.xml", &b),
        ("S/2/b.xsd", SCHEMA),
    ];
    let validator = StrictInvoice::load_package(package("ambiguous", &files)).expect("a package");
    let both = id("urn:both");
    assert!(validator.profile(&both).is_none());
    let result = validator.validate(b"<a/>", &both);
    assert!(
        matches!(result, Err(ValidateError::AmbiguousProfile { profile, .. }) if profile == both)
    );
    run(&validator, &invoice(""));
}

#[test]
fn a_broken_profile_leaves_the_others_ready() {
    let good = rules(AMOUNTS);
    let list = codes(&["urn:a"]);
    let files = [
        ("S/1/a.sch", good.as_str()),
        ("S/1/codes.xml", &list),
        ("S/1/a.xsd", SCHEMA),
        // No list, so the rules name no identifier.
        ("S/2/b.sch", &good),
        ("S/2/b.xsd", SCHEMA),
        // Rules that cannot be read.
        ("S/3/c.sch", "<schema"),
        ("S/3/c.xsd", SCHEMA),
        // A schema that cannot be read, and none at all.
        ("S/4/d.sch", &good.replace("codes.xml", "d.xml")),
        ("S/4/d.xml", &codes(&["urn:d"])),
        ("S/4/d.xsd", "<a"),
        ("S/5/e.sch", &good),
        // Two rule files.
        ("S/6/f.sch", &good),
        ("S/6/g.sch", &good),
        ("S/6/f.xsd", SCHEMA),
        // Rules without any identifier.
        (
            "S/7/h.sch",
            "<schema xmlns='http://purl.oclc.org/dsdl/schematron' queryBinding='xslt2'/>",
        ),
        ("S/7/h.xsd", SCHEMA),
    ];
    let validator = StrictInvoice::load_package(package("broken", &files)).expect("a package");
    let found = validator.profiles().iter().map(|profile| {
        (
            profile.id().as_str(),
            profile.is_identified(),
            profile.availability(),
        )
    });
    let expected = [
        ("urn:a", true, Availability::Ready),
        ("2", false, Availability::Partial),
        ("3", false, Availability::Unavailable),
        ("urn:d", true, Availability::Unavailable),
        ("5", false, Availability::Unavailable),
        ("6", false, Availability::Unavailable),
        ("7", false, Availability::Ready),
    ];
    assert_eq!(found.collect::<Vec<_>>(), expected);
    let report = run(&validator, &invoice(&line("5")));
    assert_eq!(report.status(), ValidationStatus::Valid);

    let problem = &validator.profiles()[2].problems()[0];
    assert_eq!(
        (problem.kind(), problem.file()),
        (ProblemKind::Unreadable, Some("3/c.sch"))
    );
    assert_eq!(problem.excerpt(), Some("<schema"));
    let missing = &validator.profiles()[1].problems()[0];
    assert_eq!(missing.kind(), ProblemKind::MissingFile);
    assert_eq!(missing.position().expect("a place").line(), 3);
    assert!(
        missing
            .excerpt()
            .expect("a line")
            .starts_with("<pattern><rule context="),
        "{missing:?}"
    );
    match validator.validate(b"<a/>", &id("urn:d")) {
        Err(ValidateError::ProfileUnavailable { problems, .. }) => {
            assert_eq!(problems, validator.profiles()[3].problems());
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_rule_file_can_be_the_whole_package() {
    let files = [("a.sch", "<a/>"), ("a.xsd", SCHEMA)];
    let validator = StrictInvoice::load_package(package("flat", &files)).expect("a package");
    assert_eq!(validator.profiles()[0].id().as_str(), "a.sch");
}

#[test]
fn an_identifier_must_be_usable() {
    let rules = rules(AMOUNTS);
    let codes = codes(&[" urn:a", "", "urn:a"]);
    let files = [
        ("S/a/a.sch", rules.as_str()),
        ("S/a/codes.xml", &codes),
        ("S/a/a.xsd", SCHEMA),
    ];
    let validator = StrictInvoice::load_package(package("identifier", &files)).expect("a package");
    let profile = &validator.profiles()[0];
    assert_eq!(
        (profile.id().as_str(), profile.problems().len()),
        ("urn:a", 2)
    );
    for text in ["", " a", "a ", "a\nb"] {
        assert!(ProfileId::new(text).is_err(), "{text:?}");
    }
    assert_eq!(id("urn:cen.eu:en16931:2017"), ProfileId::EN16931);
}

#[test]
fn more_than_20_000_assertions_are_refused() {
    let many = |count: usize| {
        let checks = "<assert test='true()'/>".repeat(count - 1);
        format!("<pattern><rule context='//i:Note'>{checks}</rule></pattern>")
    };
    let validator = with_rules("assertions", &many(20_000));
    assert_eq!(validator.profiles()[0].availability(), Availability::Ready);
    let validator = with_rules("assertions", &many(20_001));
    let profile = &validator.profiles()[0];
    assert_eq!(profile.availability(), Availability::Unavailable);
    let [problem] = profile.problems() else {
        panic!("{profile:?}");
    };
    assert!(
        problem.message().contains("more than 20000 assertions"),
        "{problem}"
    );
    assert_eq!(problem.file(), Some("a/a.sch"));
    // Nothing was compiled, so the rules name no identifier.
    assert_eq!(
        (profile.id().as_str(), profile.is_identified()),
        ("a", false)
    );
}

#[test]
fn the_report_says_what_it_was_made_with() {
    let validator = with_rules("provenance", AMOUNTS);
    let report = run(&validator, &invoice(""));
    let provenance = report.provenance();
    assert_eq!(provenance.package(), validator.package());
    assert_eq!(provenance.package().archive_sha256(), None);
    assert!(matches!(
        provenance.package().release(),
        VersionInfo::Unknown { .. }
    ));
    assert_eq!(provenance.engine_version(), env!("CARGO_PKG_VERSION"));
    let profile = provenance.profile();
    match profile.schema_version() {
        VersionInfo::Known {
            value, evidence, ..
        } => {
            assert_eq!((value.as_str(), evidence.len()), ("1.2.3", 1));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(profile.resource_set_sha256().len(), 64);
    let files: Vec<_> = profile
        .resources()
        .iter()
        .map(|it| (it.path(), it.role()))
        .collect();
    let expected = [
        ("a/a.sch", ResourceRole::Schematron),
        ("a/a.xsd", ResourceRole::Schema),
        ("a/codes.xml", ResourceRole::CodeList),
    ];
    assert_eq!(files, expected);
}

#[test]
fn loading_can_fail() {
    let kind = |result: Result<StrictInvoice, _>| match result {
        Err(error) => {
            let error: strictinvoice::LoadError = error;
            error.kind()
        }
        Ok(_) => panic!("loaded"),
    };
    assert_eq!(
        kind(StrictInvoice::load_package("does/not/exist")),
        LoadErrorKind::Io
    );
    assert_eq!(
        kind(StrictInvoice::load_package_bytes(b"no")),
        LoadErrorKind::NotReadable
    );
    let small = Limits::default().with_max_archive_bytes(1);
    assert_eq!(
        kind(StrictInvoice::load_package_bytes_with_limits(b"no", small)),
        LoadErrorKind::LimitReached
    );
    let empty = package("empty", &[("a.txt", "")]);
    assert_eq!(
        kind(StrictInvoice::load_package(empty)),
        LoadErrorKind::NoResources
    );
    // A backslash in a file name. On Windows it separates folders, so such a
    // name cannot be made there.
    if cfg!(not(windows)) {
        let unsafe_path = package("unsafe", &[("a.sch", ""), ("b\\c", "")]);
        assert_eq!(
            kind(StrictInvoice::load_package(unsafe_path)),
            LoadErrorKind::Unsafe
        );
    }
}

#[test]
fn a_validator_can_be_shared() {
    fn shared<T: Send + Sync + Clone + 'static>(value: &T) -> T {
        value.clone()
    }
    let validator = with_rules("shared", AMOUNTS);
    let xml = invoice(&line("-5"));
    let threads = [1, 2, 3].map(|_| {
        let (validator, xml) = (shared(&validator), xml.clone());
        std::thread::spawn(move || shared(&run(&validator, &xml)).failures().len())
    });
    for thread in threads {
        assert_eq!(thread.join().expect("a result"), 1);
    }
}

#[test]
fn damaged_invoices_always_give_a_consistent_report() {
    let validator = with_rules("damaged", AMOUNTS);
    let xml = invoice(&(line("5") + &line("500") + &line("-5")));
    let mut state = 1_u64;
    let mut next = |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % below as u64) as usize
    };
    let mut statuses = [0; 3];
    for _ in 0..5_000 {
        let mut damaged = xml.clone();
        let parts = [
            "<",
            ">",
            "/",
            "i:",
            "5",
            "-",
            " ",
            "<i:Line>",
            "</i:Line>",
            "<i:Note/>",
            "é",
        ];
        for _ in 0..=next(2) {
            let at = next(damaged.len());
            if !damaged.is_char_boundary(at) || !damaged.is_char_boundary(at + 1) {
                continue;
            }
            match next(3) {
                0 => drop(damaged.remove(at)),
                1 => damaged.insert_str(at, parts[next(parts.len())]),
                _ => damaged.replace_range(at..=at, parts[next(parts.len())]),
            }
        }
        let report = run(&validator, &damaged);
        statuses[match report.status() {
            ValidationStatus::Valid => 0,
            ValidationStatus::Invalid => 1,
            _ => 2,
        }] += 1;
    }
    assert!(statuses[0] > 0 && statuses[1] > 1_000, "{statuses:?}");
}
