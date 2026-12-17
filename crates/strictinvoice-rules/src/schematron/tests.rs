//! Each invariant with a deliberate fault that breaks it.

#![allow(clippy::panic)]

use std::collections::BTreeMap;

use strictinvoice_xml::{Document, Limits};
use strictinvoice_xpath::{Budget, EvaluationError, Expression, StaticContext};

use super::compile::{ListError, compile_within, list_values};
use super::run::run_within;
use super::{Schematron, StageGap};

const RULES: &str = "<schema xmlns='http://purl.oclc.org/dsdl/schematron' queryBinding='xslt2'>
    <pattern><rule context='//a'><assert test='b'/><report test='c'/></rule>
    <rule context='//b'><assert test='false()'/></rule></pattern>
    <pattern><rule context='/a'><assert test='true()'/></rule></pattern></schema>";

fn rules() -> Schematron {
    let files = BTreeMap::from([("r.sch".to_owned(), RULES.as_bytes().to_vec())]);
    match Schematron::compile("r.sch", &files) {
        Ok(schematron) => schematron,
        Err(problems) => panic!("{problems:?}"),
    }
}

/// The internal error that the run reports.
fn fault(schematron: &Schematron, damage: impl Fn(&mut super::Outcome<'_>)) -> Option<String> {
    let document = match Document::parse(b"<a><b/><a/></a>", &Limits::default()) {
        Ok(document) => document,
        Err(error) => panic!("{error}"),
    };
    let mut outcome = schematron.run(&document, 10_000);
    damage(&mut outcome);
    let outcome = outcome.finish();
    match &outcome.stage_gap {
        Some(StageGap::Internal(message)) => {
            assert!(!outcome.is_complete() && !outcome.is_valid());
            Some(message.clone())
        }
        _ => None,
    }
}

#[test]
fn the_numbers_add_up_without_a_fault() {
    assert_eq!(rules().check_source(), Ok(()));
    assert_eq!(fault(&rules(), |_| {}), None);
}

#[test]
fn invariant_1_notices_lost_rules_checks_and_patterns() {
    let mut schematron = rules();
    schematron.rules.pop();
    let message = "3 rules in the file, but 2 accounted for";
    assert_eq!(schematron.check_source(), Err(message.into()));
    assert_eq!(fault(&schematron, |_| {}), Some(message.into()));

    let mut schematron = rules();
    if let Some(rule) = schematron.rules.first_mut() {
        rule.checks.pop();
    }
    let message = "4 checks in the file, but 3 accounted for";
    assert_eq!(fault(&schematron, |_| {}), Some(message.into()));

    let mut schematron = rules();
    schematron.patterns = 1;
    let message = "2 patterns in the file, but 1 accounted for";
    assert_eq!(fault(&schematron, |_| {}), Some(message.into()));
}

#[test]
fn invariant_2_notices_a_lost_placement() {
    let found = fault(&rules(), |outcome| {
        if let Some(place) = outcome.placements.get_mut(1) {
            place.preempted -= 1;
        }
    });
    assert_eq!(found, Some("rule 1 has 2 placements for 3 elements".into()));
    let found = fault(&rules(), |outcome| {
        outcome.placements.pop();
        outcome.checks.pop();
    });
    assert_eq!(found, Some("not every rule has a result".into()));
}

#[test]
fn invariant_3_notices_a_lost_check() {
    let found = fault(&rules(), |outcome| {
        if let Some(checks) = outcome.checks.first_mut() {
            checks.passed -= 1;
        }
    });
    let message = "rule 0 fired 2 times with 2 checks, but has 3 results";
    assert_eq!(found, Some(message.into()));
    let found = fault(&rules(), |outcome| {
        outcome.failures.pop();
    });
    let message = "2 failed checks and 0 gaps, but 1 and 0 reported";
    assert_eq!(found, Some(message.into()));
}

#[test]
fn invariant_3_uses_the_source_and_not_the_compiled_rule() {
    // A check moves to another rule, so that the totals are still right.
    let mut schematron = rules();
    let moved = schematron
        .rules
        .first_mut()
        .and_then(|rule| rule.checks.pop());
    if let Some(rule) = schematron.rules.last_mut() {
        rule.checks.extend(moved);
    }
    assert_eq!(schematron.check_source(), Ok(()));
    let message = "rule 0 fired 2 times with 2 checks, but has 2 results";
    assert_eq!(fault(&schematron, |_| {}), Some(message.into()));
}

#[test]
fn invariant_4_notices_a_stop_without_a_reason() {
    let found = fault(&rules(), |outcome| {
        if let Some(place) = outcome.placements.last_mut() {
            place.no_match -= 1;
            place.not_reached += 1;
        }
    });
    let message = "rule 2 was not reached for an unknown reason";
    assert_eq!(found, Some(message.into()));
}

#[test]
fn the_run_stops_at_the_limit_of_findings() {
    let text = format!("<a>{}</a>", "<b/>".repeat(20));
    let document = match Document::parse(text.as_bytes(), &Limits::default()) {
        Ok(document) => document,
        Err(error) => panic!("{error}"),
    };
    let schematron = rules();
    let outcome = run_within(&schematron, &document, 10_000, 5);
    assert_eq!(outcome.failures.len(), 5);
    assert_eq!(outcome.stage_gap, Some(StageGap::LimitReached("findings")));
    let not_reached: Vec<_> = outcome.placements.iter().map(|it| it.not_reached).collect();
    assert_eq!(not_reached, [15, 15, 21]);
    let outcome = run_within(&schematron, &document, 10_000, 21);
    assert_eq!((outcome.failures.len(), outcome.stage_gap), (20, None));
}

/// A profile whose only rule takes the identifiers from this path.
fn with_guidelines(path: &str, codes: &str, steps: u64) -> Schematron {
    let rules = format!(
        "<schema xmlns='http://purl.oclc.org/dsdl/schematron' queryBinding='xslt2'><pattern>
        <rule context='//GuidelineSpecifiedDocumentContextParameter/ID'><let name='c' value='.'/>
        <assert test=\"document('codes.xml')/{path}[@value=$c]\"/></rule></pattern></schema>"
    );
    let files = BTreeMap::from([
        ("r.sch".to_owned(), rules.into_bytes()),
        ("codes.xml".to_owned(), codes.as_bytes().to_vec()),
    ]);
    match compile_within("r.sch", &files, steps) {
        Ok(schematron) => schematron,
        Err(problems) => panic!("{problems:?}"),
    }
}

const CODES: &str = "<codes><cl id='1'><v value='one'/><v value='two'/></cl>
    <cl id='x'><v/></cl></codes>";

#[test]
fn guidelines_that_cannot_be_read_are_a_problem() {
    let good = with_guidelines("codes/cl[@id='1']/v", CODES, 1_000);
    assert_eq!(
        (good.guidelines(), good.problems()),
        (&["one".into(), "two".into()][..], &[][..])
    );

    for (path, steps, reason) in [
        ("codes/cl[xs:decimal(@id)=1]/v", 1_000, "FORG0001: "),
        ("codes/cl[@id=$c]/v", 1_000, "XPDY0002: "),
        ("codes/cl[@id='1']/v", 5, "limit reached: evaluation steps"),
        (
            "codes/cl[@id='x']/v",
            1_000,
            "the entry at 2:16 of the code list has no value",
        ),
        ("codes/cl[@id='3']/v", 1_000, "the code list has no entries"),
    ] {
        let schematron = with_guidelines(path, CODES, steps);
        assert_eq!(schematron.guidelines(), [] as [&str; 0], "{path}");
        let problems: Vec<_> = schematron
            .problems()
            .iter()
            .map(ToString::to_string)
            .collect();
        // The place of the assertion that names the code list.
        let start = format!("r.sch:3:9: the guideline identifiers cannot be read: {reason}");
        assert!(
            matches!(problems.as_slice(), [one] if one.starts_with(&start)),
            "{path}: {problems:?}"
        );
        // Without the problem, this document would be valid.
        let document = match Document::parse(b"<a/>", &Limits::default()) {
            Ok(document) => document,
            Err(error) => panic!("{error}"),
        };
        let outcome = schematron.run(&document, 1_000);
        assert!(outcome.check_gaps.is_empty() && outcome.placement_gaps.is_empty());
        assert!(!outcome.is_complete() && !outcome.is_valid(), "{path}");
    }
}

#[test]
fn list_values_keep_the_reason_of_a_failure() {
    let documents = match Document::parse(CODES.as_bytes(), &Limits::default()) {
        Ok(document) => BTreeMap::from([("codes.xml".to_owned(), document)]),
        Err(error) => panic!("{error}"),
    };
    let values = |source: &str, steps: u64| {
        let context = StaticContext {
            namespaces: &BTreeMap::new(),
            variables: &[],
            functions: None,
        };
        match Expression::compile(source, &context) {
            Ok(list) => list_values(&list, &documents, &Budget::new(steps)),
            Err(error) => panic!("{source}: {error}"),
        }
    };
    let list = "document('codes.xml')/codes/cl[@id='1']/v";
    assert_eq!(values(list, 1_000), Ok(vec!["one".into(), "two".into()]));
    assert_eq!(
        values(&format!("count({list})"), 1_000),
        Err(ListError::NotNodes)
    );
    assert_eq!(values("'text'", 1_000), Err(ListError::NotNodes));
    let limit = EvaluationError::LimitReached("evaluation steps");
    assert_eq!(values(list, 5), Err(ListError::Evaluation(limit)));
    assert!(matches!(
        values("xs:decimal('x')", 1_000),
        Err(ListError::Evaluation(EvaluationError::Dynamic {
            code: "FORG0001",
            ..
        }))
    ));
}
