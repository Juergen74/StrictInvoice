//! Tests with rules and documents written for this project.
#![allow(clippy::panic, clippy::expect_used)]

use std::collections::BTreeMap;

use strictinvoice_rules::ProblemKind;
use strictinvoice_rules::schematron::{
    CheckCount, GapReason, Outcome, PlacementCount, Schematron, Severity, StageGap,
};
use strictinvoice_xml::{Document, Limits, NodeKind};

const STEPS: u64 = 1_000_000;
const CODES: &str =
    "<codes><cl id='1'><v value='red'/><v value='blue'/><v value='red'/></cl></codes>";
const ZOO: &str = "<z:Zoo xmlns:z='urn:zoo'>
    <z:Cage size='5'><z:Animal legs='4'>Lion</z:Animal><z:Animal legs='x'>Snake</z:Animal></z:Cage>
    <z:Cage><z:Animal legs='2'>Stork</z:Animal></z:Cage></z:Zoo>";
/// Elements of the zoo.
const ELEMENTS: usize = 6;

fn schema(content: &str) -> String {
    format!(
        "<schema xmlns='http://purl.oclc.org/dsdl/schematron' queryBinding='xslt2'
        schemaVersion='iso'><title>Zoo</title><ns prefix='z' uri='urn:zoo'/>{content}</schema>"
    )
}

fn files(list: &[(&str, &str)]) -> BTreeMap<String, Vec<u8>> {
    let files = list.iter();
    files
        .map(|(name, text)| ((*name).into(), text.as_bytes().to_vec()))
        .collect()
}

fn compile(content: &str) -> Schematron {
    let rules = schema(content);
    let files = files(&[("zoo.sch", &rules), ("codes.xml", CODES)]);
    Schematron::compile("zoo.sch", &files).expect("a usable root element")
}

/// Compiles rules that have no problem.
fn rules(content: &str) -> Schematron {
    let schematron = compile(content);
    assert_eq!(schematron.problems(), []);
    schematron
}

fn problems(schematron: &Schematron) -> Vec<String> {
    let problems = schematron.problems().iter();
    problems.map(ToString::to_string).collect()
}

fn parse(text: &str) -> Document<'_> {
    Document::parse(text.as_bytes(), &Limits::default()).expect("well-formed XML")
}

/// Runs the rules and repeats the checks of the numbers from outside.
fn run<T>(schematron: &Schematron, text: &str, steps: u64, look: impl Fn(&Outcome<'_>) -> T) -> T {
    let document = parse(text);
    let outcome = schematron.run(&document, steps);
    let nodes = document.root().descendants_or_self();
    let elements = nodes
        .filter(|node| node.kind() == NodeKind::Element)
        .count();
    assert_eq!(outcome.elements, elements);
    assert!(
        !matches!(outcome.stage_gap, Some(StageGap::Internal(_))),
        "{outcome:?}"
    );
    for ((rule, place), checks) in schematron
        .rules()
        .iter()
        .zip(&outcome.placements)
        .zip(&outcome.checks)
    {
        let placed =
            place.fired + place.no_match + place.preempted + place.undecided + place.not_reached;
        assert_eq!(placed, elements, "{}", rule.context);
        let answered = checks.passed + checks.failed + checks.gaps;
        assert_eq!(
            answered,
            place.fired * rule.checks.len(),
            "{}",
            rule.context
        );
    }
    look(&outcome)
}

/// The IDs of the failures with the text of their elements.
fn failures(schematron: &Schematron) -> Vec<String> {
    run(schematron, ZOO, STEPS, |outcome| {
        assert!(outcome.is_complete());
        let failures = outcome.failures.iter();
        failures
            .map(|it| format!("{} {}", it.check.id, it.node.string_value().trim()))
            .collect()
    })
}

fn placement(fired: usize, no_match: usize, preempted: usize, undecided: usize) -> PlacementCount {
    PlacementCount {
        fired,
        no_match,
        preempted,
        undecided,
        not_reached: 0,
    }
}

fn checks(passed: usize, failed: usize, gaps: usize) -> CheckCount {
    CheckCount {
        passed,
        failed,
        gaps,
    }
}

#[test]
fn the_first_match_of_each_pattern_fires() {
    let schematron = rules(
        "<pattern>
          <rule context='//z:Animal[@legs=&quot;4&quot;]'><assert id='a' test='false()'/></rule>
          <rule context='//z:Animal'><assert id='b' test='false()'/></rule>
          <rule context='//z:Animal[@legs=&quot;2&quot;]'><assert id='c' test='false()'/></rule>
        </pattern>
        <pattern><rule context='//z:Animal[@legs=&quot;4&quot;]'><assert id='d' test='false()'/></rule></pattern>",
    );
    assert_eq!(
        failures(&schematron),
        ["a Lion", "b Snake", "b Stork", "d Lion"]
    );
    run(&schematron, ZOO, STEPS, |outcome| {
        assert_eq!(
            outcome.placements,
            [
                placement(1, 5, 0, 0),
                placement(2, 3, 1, 0),
                placement(0, 3, 3, 0),
                placement(1, 5, 0, 0),
            ]
        );
        assert_eq!(
            outcome.checks,
            [
                checks(0, 1, 0),
                checks(0, 2, 0),
                checks(0, 0, 0),
                checks(0, 1, 0)
            ]
        );
        assert!(!outcome.is_valid());
    });
}

#[test]
fn asserts_and_reports_are_opposites() {
    let schematron = rules(
        "<pattern><rule context='/z:Zoo'>
          <assert id='a' test='z:Cage'/><assert id='b' test='z:Pool'/>
          <report id='c' test='z:Cage'/><report id='d' test='z:Pool'/>
        </rule></pattern>",
    );
    let failed: Vec<_> = failures(&schematron);
    let ids: Vec<_> = failed
        .iter()
        .filter_map(|it| it.split(' ').next())
        .collect();
    assert_eq!(ids, ["b", "c"]);
}

#[test]
fn variables_are_visible_to_later_checks() {
    let schematron = rules(
        "<pattern><rule context='//z:Animal'>
          <let name='legs' value='@legs'/><let name='twice' value='($legs, $legs)'/>
          <assert id='a' test='$legs = 4 or $legs = 2'/>
          <let name='legs' value='1'/><assert id='b' test='$legs = 1 and count($twice) = 2'/>
        </rule></pattern>",
    );
    // `x = 4` compares a text that is no number, which is an error.
    run(&schematron, ZOO, STEPS, |outcome| {
        assert_eq!(outcome.checks, [checks(5, 0, 1)]);
    });

    let schematron = compile(
        "<pattern><rule context='/z:Zoo'><assert test='$later'/><let name='later' value='1'/></rule>
        <rule context='/z:Zoo'><assert test='$later'/></rule></pattern>",
    );
    assert_eq!(schematron.problems().len(), 2);
}

#[test]
fn warnings_do_not_make_a_document_invalid() {
    let schematron = rules(
        "<pattern><rule context='/z:Zoo'><assert id='a' flag='warning' test='false()'>
          Feed   the\n lions </assert></rule></pattern>",
    );
    run(&schematron, ZOO, STEPS, |outcome| {
        assert!(outcome.is_valid());
        let failures: Vec<_> = outcome.failures.iter().map(|it| it.check).collect();
        assert!(matches!(failures.as_slice(), [check]
            if check.severity == Severity::Warning && check.message == "Feed the lions"));
    });
}

#[test]
fn another_flag_is_a_problem_and_counts_as_an_error() {
    let schematron = compile(
        "<pattern><rule context='/z:Zoo'><assert id='a' flag='info' test='false()'/></rule></pattern>",
    );
    assert_eq!(
        problems(&schematron),
        ["zoo.sch:2:109: flag=\"info\" is not supported"]
    );
    run(&schematron, ZOO, STEPS, |outcome| {
        assert_eq!(outcome.checks, [checks(0, 1, 0)]);
        assert!(!outcome.is_valid() && !outcome.is_complete());
    });
}

#[test]
fn generated_ids_do_not_depend_on_the_place() {
    let one = "<rule context='//z:Cage'><report test='@size'/></rule>";
    let two = "<rule context='//z:Cage'><report test='@name'/></rule>";
    let three = "<rule context='//z:Animal'><report test='@size'/></rule>";
    let ids = |content: &str| {
        let schematron = rules(&format!("<pattern>{content}</pattern>"));
        let checks = schematron.rules().iter().flat_map(|rule| &rule.checks);
        let ids: Vec<_> = checks
            .map(|it| (it.id_is_generated, it.id.clone()))
            .collect();
        ids
    };
    let forwards = ids(&format!("{one}{two}{three}"));
    let mut backwards = ids(&format!("{three}{two}{one}"));
    backwards.reverse();
    assert_eq!(forwards, backwards);
    let distinct: std::collections::BTreeSet<_> = forwards.iter().collect();
    assert_eq!(distinct.len(), 3);
    // The IDs may be stored by programs, so they must never change.
    assert_eq!(
        forwards.first(),
        Some(&(true, "SI-ecb3174529720702".into()))
    );
    assert_eq!(
        ids("<rule context='/z:Zoo'><report id='own' test='z:Cage'/></rule>"),
        [(false, "own".into())]
    );
}

#[test]
fn reads_the_guideline_identifiers() {
    let parameter = "//z:GuidelineSpecifiedDocumentContextParameter";
    let list = "document('codes.xml')/codes/cl[@id=1]/v";
    let test = format!("string-length($c)=0 or {list}[@value=$c]");
    let rule = |context: &str, test: &str| {
        rules(&format!(
            "<pattern><rule context='{context}'><let name='c' value='.'/>
            <assert test=\"{test}\"/><report test='@x'/></rule></pattern>"
        ))
    };
    let found = rule(&format!("{parameter}/z:ID"), &test);
    assert_eq!(found.guidelines(), ["red", "blue"]);
    let none: [String; 0] = [];
    assert_eq!(
        rule(&format!("{parameter}/z:Name"), &test).guidelines(),
        none
    );
    assert_eq!(rule("//z:ID", &test).guidelines(), none);
    assert_eq!(
        rule(&format!("{parameter}/z:ID"), "$c != ''").guidelines(),
        none
    );
}

#[test]
fn looks_up_code_lists() {
    let schematron = rules(
        "<pattern><rule context='//z:Animal'><let name='c' value='.'/><assert id='a'
        test=\"document('codes.xml')/codes/cl[@id=1]/v[@value=$c]\"/></rule></pattern>",
    );
    let text = "<z:Zoo xmlns:z='urn:zoo'><z:Animal>red</z:Animal><z:Animal> red</z:Animal></z:Zoo>";
    run(&schematron, text, STEPS, |outcome| {
        assert_eq!(outcome.checks, [checks(1, 1, 0)]);
    });
}

// The rows of the gap table in ARCHITECTURE.md, section 8.

#[test]
fn gap_for_an_unsupported_check_of_a_rule_that_fires() {
    let schematron = compile(
        "<pattern><rule context='//z:Cage'><assert id='a' test='position() = 1'/>
        <assert id='b' test='z:Animal'/></rule></pattern>",
    );
    assert_eq!(schematron.problems().len(), 1);
    run(&schematron, ZOO, STEPS, |outcome| {
        assert_eq!(outcome.checks, [checks(2, 0, 2)]);
        let gaps = outcome.check_gaps.iter();
        let gaps: Vec<_> = gaps.map(|it| (it.check.id.as_str(), &it.reason)).collect();
        assert_eq!(
            gaps,
            [
                ("a", &GapReason::Unsupported),
                ("a", &GapReason::Unsupported)
            ]
        );
        assert!(outcome.placement_gaps.is_empty() && outcome.stage_gap.is_none());
        assert!(!outcome.is_valid() && !outcome.is_complete());
    });
}

#[test]
fn no_gap_for_an_unsupported_check_of_a_rule_that_never_fires() {
    let schematron = compile(
        "<pattern><rule context='//z:Pool'><assert test='position() = 1'/></rule></pattern>",
    );
    assert_eq!(schematron.problems().len(), 1);
    run(&schematron, ZOO, STEPS, |outcome| {
        assert!(outcome.check_gaps.is_empty() && outcome.placement_gaps.is_empty());
        // The problem alone prevents success.
        assert!(!outcome.is_valid() && !outcome.is_complete());
    });
}

#[test]
fn gap_for_each_element_that_reaches_an_unsupported_context() {
    let schematron = compile(
        "<pattern><rule context='//z:Cage'><assert test='true()'/></rule>
        <rule context='//z:Animal/@legs'><assert test='true()'/></rule>
        <rule context='//z:Animal'><assert test='true()'/></rule></pattern>
        <pattern><rule context='//z:Animal'><assert test='true()'/></rule></pattern>",
    );
    assert_eq!(
        problems(&schematron),
        [
            "zoo.sch:3:9: context that selects attributes, in context of rule at byte 0, is not supported"
        ]
    );
    run(&schematron, ZOO, STEPS, |outcome| {
        assert_eq!(
            outcome.placements,
            [
                placement(2, 4, 0, 0),
                placement(0, 0, 2, 4),
                placement(0, 0, 2, 4),
                placement(3, 3, 0, 0),
            ]
        );
        // One for each element, however many rules follow.
        assert_eq!(outcome.placement_gaps.len(), ELEMENTS - 2);
        assert!(outcome.check_gaps.is_empty() && !outcome.is_complete());
    });
}

#[test]
fn gap_for_a_missing_code_list() {
    let schematron = compile(
        "<pattern><rule context='/z:Zoo'>
        <assert id='a' test=\"document('lost.xml')/codes\"/><assert id='b' test='true()'/>
        <assert id='c' test=\"document('lost.xml')/other\"/></rule></pattern>",
    );
    assert_eq!(
        problems(&schematron),
        ["zoo.sch:3:9: the file lost.xml is missing"]
    );
    run(&schematron, ZOO, STEPS, |outcome| {
        assert_eq!(outcome.checks, [checks(1, 0, 2)]);
        let missing = GapReason::MissingResource("lost.xml".into());
        assert!(outcome.check_gaps.iter().all(|it| it.reason == missing));
    });
}

#[test]
fn gap_for_a_dynamic_error() {
    let schematron = rules(
        "<pattern><rule context='//z:Animal'><assert id='a' test='@legs &lt; 5'/>
        <assert id='b' test='true()'/></rule></pattern>",
    );
    run(&schematron, ZOO, STEPS, |outcome| {
        assert_eq!(outcome.checks, [checks(5, 0, 1)]);
        assert!(matches!(outcome.check_gaps.as_slice(), [gap]
            if matches!(gap.reason, GapReason::DynamicError("FORG0001", _))
                && gap.node.string_value() == "Snake"));
        assert!(!outcome.is_valid());
    });
}

#[test]
fn a_dynamic_error_in_a_context_is_a_placement_gap() {
    let schematron = rules(
        "<pattern><rule context='//z:Animal[@legs + 0 = 4]'><assert test='true()'/></rule>
        <rule context='//z:Animal'><assert test='true()'/></rule></pattern>",
    );
    run(&schematron, ZOO, STEPS, |outcome| {
        assert!(matches!(outcome.placement_gaps.as_slice(), [gap]
            if matches!(gap.reason, GapReason::DynamicError(..))));
        let expected = [placement(1, 4, 0, 1), placement(1, 3, 1, 1)];
        assert_eq!(outcome.placements, expected);
        assert!(!outcome.is_complete() && !outcome.is_valid());
    });
}

#[test]
fn a_variable_without_a_value_leaves_the_checks_open() {
    let schematron = rules(
        "<pattern><rule context='//z:Animal'><let name='n' value='xs:decimal(@legs)'/>
        <assert test='$n > 0'/><assert test='true()'/></rule></pattern>",
    );
    run(&schematron, ZOO, STEPS, |outcome| {
        assert_eq!(outcome.checks, [checks(4, 0, 2)]);
    });
}

#[test]
fn the_step_limit_stops_the_stage_at_any_place() {
    let schematron = rules(
        "<pattern><rule context='//z:Animal[@legs=&quot;4&quot;]'><let name='l' value='@legs'/>
          <assert test='count(//*) = 6'/><assert test='$l = 4'/></rule>
          <rule context='//z:Animal'><assert test='true()'/></rule></pattern>
        <pattern><rule context='//z:Cage'><assert test='//z:Animal'/></rule></pattern>",
    );
    let mut stopped = 0;
    let mut gaps = 0;
    for steps in 0..1_000 {
        run(&schematron, ZOO, steps, |outcome| {
            let reached = outcome.placements.iter().all(|it| it.not_reached == 0);
            match &outcome.stage_gap {
                None => {
                    assert!(outcome.is_valid() && reached);
                    return;
                }
                Some(gap) => assert_eq!(*gap, StageGap::LimitReached("evaluation steps")),
            }
            assert!(!outcome.is_valid() && !outcome.is_complete());
            assert!(outcome.placement_gaps.is_empty());
            let mut reasons = outcome.check_gaps.iter().map(|it| &it.reason);
            assert!(reasons.all(|it| matches!(it, GapReason::LimitReached(_))));
            stopped_at_least_once(&outcome.placements, &outcome.check_gaps.len());
        });
        let (stop, gap) = run(&schematron, ZOO, steps, |outcome| {
            (outcome.stage_gap.is_some(), outcome.check_gaps.len())
        });
        stopped += usize::from(stop);
        gaps += gap;
    }
    assert!(
        stopped > 50 && stopped < 1_000 && gaps > 0,
        "{stopped} {gaps}"
    );
}

/// A stopped run leaves either a rule that was not reached or an open check.
fn stopped_at_least_once(placements: &[PlacementCount], gaps: &usize) {
    assert!(placements.iter().any(|it| it.not_reached > 0) || *gaps > 0);
}

#[test]
fn names_everything_that_is_not_supported() {
    let rule = "<rule context='/z:Zoo'><assert test='true()'/></rule>";
    let pattern = format!("<pattern>{rule}</pattern>");
    let in_pattern = |extra: &str| format!("<pattern>{extra}{rule}</pattern>");
    let in_rule = |extra: &str| {
        format!("<pattern><rule context='/z:Zoo'>{extra}<assert test='true()'/></rule></pattern>")
    };
    let in_assert = |extra: &str| {
        format!(
            "<pattern><rule context='/z:Zoo'><assert test='true()'>{extra}</assert></rule></pattern>"
        )
    };
    // The second part says whether the rule can still answer.
    for (content, construct, answers) in [
        (
            format!("<let name='a' value='1'/>{pattern}"),
            "let in schema",
            true,
        ),
        (format!("<phase id='p'/>{pattern}"), "phase in schema", true),
        (
            format!("<include href='a'/>{pattern}"),
            "include in schema",
            true,
        ),
        (
            format!("<diagnostics/>{pattern}"),
            "diagnostics in schema",
            true,
        ),
        (format!("<p>text</p>{pattern}"), "p in schema", true),
        (
            format!("<x xmlns='urn:x'/>{pattern}"),
            "foreign element x in schema",
            true,
        ),
        (
            format!("<phase>{pattern}</phase>{pattern}"),
            "phase in schema",
            true,
        ),
        (
            in_pattern("<let name='a' value='1'/>"),
            "let in pattern",
            false,
        ),
        (
            in_pattern("<param name='a' value='1'/>"),
            "param in pattern",
            false,
        ),
        (
            in_pattern("<assert test='true()'/>"),
            "assert in pattern",
            false,
        ),
        (in_rule("<extends rule='a'/>"), "extends in rule", false),
        (in_rule("<rule context='/'/>"), "rule in rule", false),
        (
            in_assert("<value-of select='.'/>"),
            "value-of in assert",
            false,
        ),
        (in_assert("<name/>"), "name in assert", false),
        (
            pattern.replace("<pattern", "<pattern abstract='true'"),
            "attribute abstract of pattern",
            false,
        ),
        (
            pattern.replace("<pattern", "<pattern is-a='a'"),
            "attribute is-a of pattern",
            false,
        ),
        (
            pattern.replace("<rule", "<rule abstract='true'"),
            "attribute abstract of rule",
            false,
        ),
        (
            pattern.replace("<rule", "<rule role='a'"),
            "attribute role of rule",
            false,
        ),
        (
            pattern.replace("<assert", "<assert role='a'"),
            "attribute role of assert",
            false,
        ),
        (
            pattern.replace("<assert", "<assert subject='a'"),
            "attribute subject of assert",
            false,
        ),
        (
            in_rule("<let name='a' value='1' as='x'/>"),
            "attribute as of let",
            false,
        ),
    ] {
        let schematron = compile(&content);
        let expected = ProblemKind::Unsupported(construct.into());
        let found = schematron.problems();
        assert!(
            found
                .iter()
                .any(|it| it.kind == expected && it.position.is_some()),
            "{content}: {found:?}"
        );
        let mut kinds = found.iter().map(|it| &it.kind);
        assert!(
            kinds.all(|kind| !matches!(kind, ProblemKind::Internal(_))),
            "{found:?}"
        );
        run(&schematron, ZOO, STEPS, |outcome| {
            assert!(!outcome.is_valid(), "{content}");
            let gaps = outcome.check_gaps.len() + outcome.placement_gaps.len();
            assert_eq!(gaps == 0, answers, "{content}");
        });
    }
}

#[test]
fn names_everything_that_is_wrong() {
    let rule = |content: &str| format!("<pattern>{content}</pattern>");
    for (content, message) in [
        (
            rule("<rule context='//q:Zoo'/>"),
            "in context of rule at byte 2",
        ),
        (rule("<rule/>"), "in context of rule at byte 0"),
        (
            rule("<rule context='/z:Zoo'><assert/></rule>"),
            "assert without test",
        ),
        (
            rule("<rule context='/z:Zoo'><report test='1 +'/></rule>"),
            "in test of report at byte 3",
        ),
        (
            rule("<rule context='/z:Zoo'><let value='1'/></rule>"),
            "let without name",
        ),
        (
            rule("<rule context='/z:Zoo'><let name='a'/></rule>"),
            "let without value",
        ),
        (
            rule("<rule context='/z:Zoo'>text</rule>"),
            "rule contains text",
        ),
        (rule("text"), "pattern contains text"),
        ("text".into(), "schema contains text"),
        ("<ns prefix='a'/>".into(), "ns without prefix or uri"),
        (
            "<ns prefix='z' uri='urn:other'/>".into(),
            "the prefix z is declared twice",
        ),
    ] {
        let found = problems(&compile(&content));
        assert!(
            found.iter().any(|it| it.ends_with(message)),
            "{content}: {found:?}"
        );
    }
}

#[test]
fn refuses_files_that_are_no_rules() {
    let compile = |name: &str, text: &str| {
        let problems = Schematron::compile(name, &files(&[("a.sch", text)])).err();
        let problems = problems.unwrap_or_default();
        problems
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    };
    let good = schema("");
    assert_eq!(compile("a.sch", &good), "");
    assert!(compile("b.sch", &good).contains("the file b.sch is missing"));
    assert!(compile("a.sch", "<schema").contains("cannot be read"));
    assert!(compile("a.sch", "<schema/>").contains("not a Schematron schema"));
    for binding in ["queryBinding='xslt'", "queryBinding='xslt3'", ""] {
        let other = good.replace("queryBinding='xslt2'", binding);
        assert!(compile("a.sch", &other).contains("queryBinding other than xslt2"));
    }
}

#[test]
fn an_unreadable_code_list_is_named_once() {
    let rules = schema(
        "<pattern><rule context='/z:Zoo'><assert test=\"document('codes.xml')/a\"/>
        <assert test=\"document('codes.xml')/b\"/></rule></pattern>",
    );
    let files = files(&[("zoo.sch", &rules), ("codes.xml", "<codes>")]);
    let schematron = Schematron::compile("zoo.sch", &files).expect("a usable root element");
    let found = problems(&schematron);
    assert!(
        matches!(found.as_slice(), [one] if one.starts_with("codes.xml:1:")),
        "{found:?}"
    );
    run(&schematron, ZOO, STEPS, |outcome| {
        assert_eq!(outcome.checks, [checks(0, 0, 2)])
    });
}

#[test]
fn damaged_rules_never_succeed_silently() {
    let content = "<pattern><rule context=\"//z:Animal[@legs='4']\"><let name='l' value='@legs'/>
        <assert id='a' test='$l = 4'>Text</assert><report test='@x'>Text</report></rule>
        <rule context='//z:Cage'><assert flag='warning' test='z:Animal'/></rule></pattern>";
    let source = schema(content);
    let document = parse(ZOO);
    for place in 0..source.len() {
        for (length, new) in [(1, ""), (1, "x"), (8, ""), (0, "<a/>"), (0, "'")] {
            let end = (place + length).min(source.len());
            let damaged = format!("{}{new}{}", &source[..place], &source[end..]);
            let files = files(&[("zoo.sch", &damaged)]);
            let Ok(schematron) = Schematron::compile("zoo.sch", &files) else {
                continue;
            };
            let outcome = schematron.run(&document, STEPS);
            let internal = matches!(outcome.stage_gap, Some(StageGap::Internal(_)));
            assert!(!internal, "{damaged}: {outcome:?}");
            assert!(schematron.problems().is_empty() || !outcome.is_valid());
        }
    }
}

#[test]
fn a_file_of_more_than_16_mb_is_refused() {
    let name = "zoo.sch";
    let rules = schema("<pattern><rule context='a'><assert test='b'/></rule></pattern>");
    let mut files = files(&[(name, &rules)]);
    let rules = files.get_mut(name).expect("the rules");
    rules.resize(16_000_000, b' ');
    assert!(Schematron::compile(name, &files).is_ok());
    files.get_mut(name).expect("the rules").push(b' ');
    let problems = Schematron::compile(name, &files).expect_err("too large");
    assert!(
        matches!(problems.as_slice(), [it] if matches!(it.kind, ProblemKind::Unreadable(_))),
        "{problems:?}"
    );
}

#[test]
fn too_many_assertions_are_refused_before_any_expression_is_compiled() {
    // Assertions and reports, one in each line, all with an unsupported function.
    let many = |count: usize| {
        let pair = "<assert test='last() = 1'/>\n<report test='last() = 2'/>\n";
        let checks = pair.repeat(count / 2) + &"<assert test='last()'/>".repeat(count % 2);
        schema(&format!(
            "<pattern><rule context='//z:Cage[last()]'>\n{checks}</rule></pattern>"
        ))
    };
    let compile = |text: &str| Schematron::compile("zoo.sch", &files(&[("zoo.sch", text)]));

    // At the limit, each expression has its own problem, and the context too.
    let schematron = compile(&many(20_000)).expect("within the limit");
    assert_eq!(schematron.problems().len(), 20_001);

    let text = many(20_001);
    let problems = compile(&text).expect_err("more than the limit");
    let [problem] = problems.as_slice() else {
        panic!("{} problems", problems.len());
    };
    let expected = "a rule file with 20001 assertions, more than the limit of 20000,";
    assert_eq!(problem.kind, ProblemKind::Unsupported(expected.into()));
    assert_eq!(problem.file, "zoo.sch");
    // The first one beyond the limit.
    let position = problem.position.expect("a place");
    assert_eq!(
        text.get(position.byte..),
        text.rfind("<assert").and_then(|at| text.get(at..))
    );
}
