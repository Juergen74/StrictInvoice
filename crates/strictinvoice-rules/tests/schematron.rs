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

/// Functions as XSLT writes them, in the namespace `urn:f`.
fn functions(list: &str) -> String {
    let declared = list.replace(
        "<function ",
        "<function xmlns='http://www.w3.org/1999/XSL/Transform' \
         xmlns:xs='http://www.w3.org/2001/XMLSchema' ",
    );
    format!("<ns prefix='f' uri='urn:f'/>{declared}")
}

#[test]
fn functions_reached_through_functions_or_variables_are_compiled() {
    let content = functions(
        "<function name='f:legs' as='xs:boolean'><param name='a' as='xs:string'/>
            <sequence select='f:number($a) ge $least'/></function>
         <function name='f:number'><param name='a'/>
            <variable name='n' select='number($a)'/><sequence select='$n'/></function>
         <function name='f:plus' as='xs:integer'><param name='x' as='xs:integer'/>
            <choose><when test='$x lt 0'><sequence select='0'/></when>
            <otherwise><sequence select='$x + 1'/></otherwise></choose></function>
         <function name='f:unused' as='xs:date'><param name='x'/>
            <message>never compiled</message><sequence select='$x to 3'/></function>
         <let name='least' value='f:plus(1)'/>
         <pattern><rule context='//z:Animal'>
            <assert id='legs' test='f:legs(@legs)'/></rule></pattern>",
    );
    let schematron = rules(&content);
    assert_eq!(schematron.unused_functions(), ["f:unused#1"]);
    assert_eq!(failures(&schematron), ["legs Snake"]);
}

#[test]
fn a_reached_function_that_is_not_supported_leaves_its_checks_open() {
    for (body, construct) in [
        ("<message>no</message>", "xsl:message in xsl:function"),
        (
            "<sequence select='1 to 3'/>",
            "operator to, in select of xsl:sequence at byte 2,",
        ),
    ] {
        let content = functions(&format!(
            "<function name='f:bad'><param name='x'/>{body}</function>
             <function name='f:outer'><param name='x'/>
                <sequence select='f:bad($x)'/></function>
             <let name='late' value='f:outer(1)'/>
             <pattern><rule context='/z:Zoo'>
                <assert id='direct' test='f:outer(1)'/>
                <assert id='through-variable' test='$late'/>
                <assert id='other' test='false()'/></rule></pattern>"
        ));
        let schematron = compile(&content);
        let found = schematron.problems();
        let expected = ProblemKind::Unsupported(construct.into());
        assert!(
            found
                .iter()
                .any(|it| it.kind == expected && it.position.is_some()),
            "{found:?}"
        );
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(schematron.unused_functions().is_empty());
        run(&schematron, ZOO, STEPS, |outcome| {
            assert!(!outcome.is_valid() && !outcome.is_complete());
            let failed = outcome.failures.iter().map(|it| it.check.id.as_str());
            assert_eq!(failed.collect::<Vec<_>>(), ["other"]);
            assert_eq!(outcome.check_gaps.len(), 2);
        });
    }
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
            format!("<pattern id='p'>{rule}</pattern><phase id='a'>{pattern}</phase>"),
            "pattern in phase",
            true,
        ),
        (
            format!("<include href='http://example.org/a.sch'/>{pattern}"),
            "include of \"http://example.org/a.sch\", which is not a relative path",
            true,
        ),
        (
            format!("<include href='/a.sch'/>{pattern}"),
            "include of \"/a.sch\", which is not a relative path",
            true,
        ),
        (
            format!("<include href='../a.sch'/>{pattern}"),
            "include of \"../a.sch\", which leaves the files of the rules",
            true,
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
        (in_assert("<emph>a</emph>"), "emph in assert", false),
        (
            in_assert("<value-of select='.'><x/></value-of>"),
            "x in value-of",
            false,
        ),
        (in_rule("<let name='a'><x/></let>"), "x in let", false),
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
            pattern.replace("<rule", "<rule flag='info'"),
            "flag=\"info\"",
            true,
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
    let expected = "a rule file with more than 20000 assertions";
    assert_eq!(problem.kind, ProblemKind::Unsupported(expected.into()));
    assert_eq!(problem.file, "zoo.sch");
    // The first one beyond the limit.
    let position = problem.position.expect("a place");
    assert_eq!(
        text.get(position.byte..),
        text.rfind("<assert").and_then(|at| text.get(at..))
    );
}

const SCHEMA_START: &str = "<schema xmlns='http://purl.oclc.org/dsdl/schematron' queryBinding='xslt2'>\
    <ns prefix='z' uri='urn:zoo'/>";

/// The IDs of the failures.
fn failed_ids(schematron: &Schematron) -> Vec<String> {
    let failed = failures(schematron);
    let ids = failed.iter().filter_map(|it| it.split(' ').next());
    ids.map(str::to_owned).collect()
}

/// Compiles a set of files whose main file is `main.sch`.
fn compile_files(list: &[(&str, &str)]) -> Schematron {
    Schematron::compile("rules/main.sch", &files(list)).expect("a usable root element")
}

#[test]
fn includes_files_relative_to_the_including_file() {
    let main = format!(
        "{SCHEMA_START}<include href='parts/patterns.sch'/><include href='./../shared/lets.sch'/></schema>"
    );
    let patterns = "<pattern xmlns='http://purl.oclc.org/dsdl/schematron' id='p'>\
        <include href='rule.sch'/></pattern>";
    let rule = "<rule xmlns='http://purl.oclc.org/dsdl/schematron' context='//z:Cage'>\
        <assert id='big' test='@size &gt; $least'/></rule>";
    let lets = "<let xmlns='http://purl.oclc.org/dsdl/schematron' name='least' value='3'/>";
    let schematron = compile_files(&[
        ("rules/main.sch", &main),
        ("rules/parts/patterns.sch", patterns),
        ("rules/parts/rule.sch", rule),
        ("shared/lets.sch", lets),
    ]);
    assert_eq!(schematron.problems(), []);
    assert_eq!(schematron.source_checks(), 1);
    let [rule] = schematron.rules() else {
        panic!("one rule");
    };
    assert_eq!(
        (rule.file.as_str(), rule.pattern_id.as_deref()),
        ("rules/parts/rule.sch", Some("p"))
    );
    // The cage without a size fails: an empty sequence is not greater.
    assert_eq!(failures(&schematron), ["big Stork"]);
}

#[test]
fn includes_that_cannot_be_used_are_problems() {
    let main = |href: &str| format!("{SCHEMA_START}<include href='{href}'/></schema>");
    let me = main("main.sch");
    let found = problems(&compile_files(&[("rules/main.sch", &me)]));
    assert!(
        found.len() == 1 && found[0].ends_with(": a file includes itself"),
        "{found:?}"
    );

    let missing = main("gone.sch");
    let found = problems(&compile_files(&[("rules/main.sch", &missing)]));
    assert!(
        found.len() == 1 && found[0].ends_with(": the file rules/gone.sch is missing"),
        "{found:?}"
    );

    let broken = main("broken.sch");
    let found = problems(&compile_files(&[
        ("rules/main.sch", &broken),
        ("rules/broken.sch", "<rule"),
    ]));
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found[0].starts_with("rules/broken.sch:"), "{found:?}");
    assert!(found[1].ends_with("the file rules/broken.sch cannot be read"));
}

#[test]
fn a_problem_in_an_included_file_names_that_file() {
    let main = format!("{SCHEMA_START}<include href='p.sch'/></schema>");
    let pattern = "<pattern xmlns='http://purl.oclc.org/dsdl/schematron'>\n\
        <rule context='//z:Cage'><assert test='unknown-function()'/></rule></pattern>";
    let schematron = compile_files(&[("rules/main.sch", &main), ("rules/p.sch", pattern)]);
    let found = problems(&schematron);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("rules/p.sch:2:"), "{found:?}");
}

#[test]
fn reads_rule_files_in_iso_8859_1_with_only_ascii() {
    let main = format!(
        "<?xml version='1.0' encoding='ISO-8859-1'?>{SCHEMA_START}\
         <pattern><rule context='/z:Zoo'><assert id='a' test='false()'/></rule></pattern></schema>"
    );
    let schematron = compile_files(&[("rules/main.sch", &main)]);
    assert_eq!(schematron.problems(), []);
    assert_eq!(failed_ids(&schematron), ["a"]);

    // With a character beyond ASCII the bytes are read as they are, and refused.
    let mut latin = main.clone().into_bytes();
    let at = latin.len() - "</schema>".len();
    latin.splice(at..at, [b'<', b'!', b'-', b'-', 0xE4, b'-', b'-', b'>']);
    let files = BTreeMap::from([("rules/main.sch".to_owned(), latin)]);
    let found = Schematron::compile("rules/main.sch", &files).expect_err("refused");
    assert!(
        matches!(&found[0].kind, ProblemKind::Unreadable(text) if text.contains("ISO-8859-1")),
        "{found:?}"
    );
}

#[test]
fn phases_must_name_patterns_that_are_there() {
    let pattern = "<pattern id='p'><rule context='/z:Zoo'><assert test='true()'/></rule></pattern>";
    let schematron = rules(&format!(
        "{pattern}<phase id='all'><active pattern='p'/></phase>"
    ));
    assert_eq!(schematron.rules().len(), 1);

    let found = problems(&compile(&format!(
        "{pattern}<phase id='x'><active pattern='q'/></phase>"
    )));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].ends_with("the phase names a pattern \"q\" that is not there"));
}

#[test]
fn only_a_default_phase_with_all_patterns_is_supported() {
    let patterns = "<pattern id='p'><rule context='/z:Zoo'><assert test='true()'/></rule></pattern>\
        <pattern id='q'><rule context='/z:Zoo'><assert test='true()'/></rule></pattern>";
    let with_default = |default: &str, phase: &str| {
        let text = format!(
            "<schema xmlns='http://purl.oclc.org/dsdl/schematron' queryBinding='xslt2' \
             defaultPhase='{default}'><ns prefix='z' uri='urn:zoo'/>{patterns}{phase}</schema>"
        );
        let files = files(&[("zoo.sch", &text)]);
        let schematron = Schematron::compile("zoo.sch", &files).expect("usable");
        problems(&schematron)
    };
    let both = "<phase id='both'><active pattern='p'/><active pattern='q'/></phase>";
    assert_eq!(with_default("#ALL", ""), Vec::<String>::new());
    assert_eq!(with_default("both", both), Vec::<String>::new());
    let one = "<phase id='one'><active pattern='p'/></phase>";
    let found = with_default("one", one);
    assert!(
        found.len() == 1
            && found[0].ends_with("a default phase that leaves patterns out is not supported"),
        "{found:?}"
    );
    let found = with_default("none", "");
    assert!(
        found.len() == 1 && found[0].ends_with("the default phase none is not there"),
        "{found:?}"
    );
}

#[test]
fn abstract_patterns_are_compiled_for_each_instance() {
    let schematron = rules(
        "<pattern abstract='true' id='base'>
          <rule context='$place'><assert id='a' test='$test'>$test failed</assert></rule>
        </pattern>
        <pattern is-a='base' id='cages'>
          <param name='place ' value='//z:Cage'/><param name='test' value='@size'/>
        </pattern>
        <pattern is-a='base' id='animals'>
          <param name='place' value='//z:Animal'/><param name='test' value='$test-legs = 4'/>
        </pattern>
        <let name='test-legs' value='4'/>",
    );
    let contexts: Vec<_> = schematron
        .rules()
        .iter()
        .map(|rule| (rule.pattern_id.as_deref(), rule.context.as_str()))
        .collect();
    assert_eq!(
        contexts,
        [(Some("cages"), "//z:Cage"), (Some("animals"), "//z:Animal")]
    );
    // An abstract pattern counts once for each instance, not for itself.
    assert_eq!(schematron.source_checks(), 2);
    let tests: Vec<_> = schematron
        .rules()
        .iter()
        .map(|rule| rule.checks[0].test.as_str())
        .collect();
    // A parameter is replaced by its whole name only: `$test-legs` stays.
    assert_eq!(tests, ["@size", "$test-legs = 4"]);
    // The text of a check is not an expression and keeps its `$`.
    assert_eq!(schematron.rules()[0].checks[0].message, "$test failed");
    assert_eq!(failures(&schematron), ["a Stork"]);
}

#[test]
fn a_duplicated_parameter_is_a_problem() {
    let base = "<pattern abstract='true' id='base'><rule context='/z:Zoo'><assert test='$t'/></rule></pattern>";
    let found = problems(&compile(&format!(
        "{base}<pattern is-a='base' id='i'><param name='t' value='1'/><param name='t' value='2'/></pattern>"
    )));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].ends_with("the parameter t is declared twice"));

    let found = problems(&compile(&format!(
        "{base}<pattern is-a='other' id='i'><param name='t' value='1'/></pattern>"
    )));
    assert!(
        found
            .iter()
            .any(|it| it.ends_with("the abstract pattern other is not there")),
        "{found:?}"
    );
}

#[test]
fn the_known_duplicate_follows_kosit_and_is_a_deviation() {
    // The names of the one case, with rules of this project.
    let schematron = rules(
        "<pattern abstract='true' id='EN16931-CII'>
          <rule context='/z:Zoo'><assert id='x' test='$CII-SR-282'/></rule>
        </pattern>
        <pattern is-a='EN16931-CII' id='EN16931-CII-Syntax'>
          <param name='CII-SR-282' value='false()'/><param name='CII-SR-282' value='true()'/>
        </pattern>",
    );
    assert_eq!(schematron.rules()[0].checks[0].test, "false()");
    let [deviation] = schematron.deviations() else {
        panic!("one deviation");
    };
    assert!(deviation.message.contains("CII-SR-282"));
    assert_eq!(failed_ids(&schematron), ["x"]);
}

#[test]
fn global_variables_are_evaluated_in_dependency_order() {
    let schematron = rules(
        "<let name='big' value='$small + 1'/>
        <pattern id='p'>
          <let name='small' value='count(//z:Cage)'/>
          <rule context='//z:Cage[$big = 3]'><assert id='a' test='false()'/></rule>
          <rule context='//z:Animal'><assert id='b' test='$small = 2 and $big = 3'/></rule>
        </pattern>",
    );
    assert_eq!(failures(&schematron), ["a LionSnake", "a Stork"]);

    let found = problems(&compile(
        "<let name='a' value='$b'/><let name='b' value='$a'/>
        <pattern><rule context='/z:Zoo'><assert test='true()'/></rule></pattern>",
    ));
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found.iter().all(|it| it.contains("depends on itself")));

    let found = problems(&compile(
        "<let name='a' value='1'/><pattern><let name='a' value='2'/>
        <rule context='/z:Zoo'><assert test='true()'/></rule></pattern>",
    ));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].ends_with("the variable $a is declared twice"));
}

#[test]
fn a_global_without_a_value_leaves_open_only_what_uses_it() {
    let schematron = rules(
        "<let name='broken' value='xs:decimal(&quot;x&quot;)'/><let name='later' value='$broken'/>
        <pattern>
          <rule context='//z:Cage[$later = 1]'><assert id='a' test='true()'/></rule>
          <rule context='//z:Animal'><assert id='b' test='$broken'/><assert id='c' test='false()'/></rule>
        </pattern>",
    );
    run(&schematron, ZOO, STEPS, |outcome| {
        assert_eq!(outcome.placements[0], placement(0, 4, 0, 2));
        assert_eq!(outcome.checks[1], checks(0, 3, 3));
        assert!(!outcome.is_complete());
    });
}

#[test]
fn fatal_is_an_error_and_information_is_not() {
    let schematron = rules(
        "<pattern><rule context='/z:Zoo' flag='fatal'>
          <assert id='a' flag='information' test='false()'/>
          <assert id='b' flag='fatal' test='true()'/>
        </rule></pattern>",
    );
    let severities: Vec<_> = schematron.rules()[0]
        .checks
        .iter()
        .map(|it| it.severity)
        .collect();
    assert_eq!(severities, [Severity::Information, Severity::Error]);
    run(&schematron, ZOO, STEPS, |outcome| {
        assert_eq!(outcome.failures.len(), 1);
        assert!(outcome.is_valid());
    });
}

#[test]
fn messages_contain_values_and_names() {
    let schematron = rules(
        "<pattern><rule context='//z:Animal'>
          <let name='kind' value='.'/>
          <assert id='a' test='@legs = 4'>The <name/>   <value-of select='$kind'/> has
            <value-of select='@legs'/> legs in its <name path='..'/>.</assert>
        </rule></pattern>",
    );
    let zoo = ZOO.replace("legs='x'", "legs='0'");
    run(&schematron, &zoo, STEPS, |outcome| {
        let messages: Vec<_> = outcome
            .failures
            .iter()
            .map(|it| it.message.as_str())
            .collect();
        assert_eq!(
            messages,
            [
                "The z:Animal Snake has 0 legs in its z:Cage.",
                "The z:Animal Stork has 2 legs in its z:Cage."
            ]
        );
    });
    // The text without what is computed.
    assert_eq!(
        schematron.rules()[0].checks[0].message,
        "The has legs in its ."
    );
}

#[test]
fn a_message_that_cannot_be_made_leaves_the_check_open() {
    let schematron = rules(
        "<pattern><rule context='//z:Cage'>
          <assert id='a' test='false()'><value-of select='xs:decimal(@size)'/></assert>
        </rule></pattern>",
    );
    // The cage without a size gives an empty value; text cannot be a decimal.
    let zoo = ZOO.replace("size='5'", "size='x'");
    run(&schematron, &zoo, STEPS, |outcome| {
        assert_eq!(outcome.checks, [checks(0, 1, 1)]);
        assert!(!outcome.is_complete());
    });
}

#[test]
fn contexts_may_be_relative_and_unions() {
    let schematron = rules(
        "<let name='four' value='&quot;4&quot;'/>
        <pattern>
          <rule context='z:Cage/z:Animal[@legs = $four] | /z:Zoo'><assert id='a' test='false()'/></rule>
          <rule context='z:Animal'><assert id='b' test='false()'/></rule>
        </pattern>",
    );
    assert_eq!(failed_ids(&schematron), ["a", "a", "b", "b"]);
    run(&schematron, ZOO, STEPS, |outcome| {
        assert_eq!(
            outcome.placements,
            [placement(2, 4, 0, 0), placement(2, 2, 2, 0)]
        );
    });
}

#[test]
fn includes_that_repeat_a_file_stop_at_the_expansion_limit() {
    // Each file includes the next one twice: 30 files expand to more than a
    // billion elements. Without a limit on the total this test would not end.
    let mut list = Vec::new();
    let main = format!("{SCHEMA_START}<pattern><include href='d1.sch'/></pattern></schema>");
    list.push(("rules/main.sch".to_owned(), main));
    for level in 1..=30 {
        let next = format!("d{}.sch", level + 1);
        let text = if level == 30 {
            "<p xmlns='http://purl.oclc.org/dsdl/schematron'/>".to_owned()
        } else {
            format!(
                "<p xmlns='http://purl.oclc.org/dsdl/schematron'>\
                 <include href='{next}'/><include href='{next}'/></p>"
            )
        };
        list.push((format!("rules/d{level}.sch"), text));
    }
    let list: Vec<(&str, &str)> = list.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
    let problems = Schematron::compile("rules/main.sch", &files(&list)).expect_err("refused");
    let [problem] = problems.as_slice() else {
        panic!("{problems:?}");
    };
    let expected = "a rule file that expands to more than 100000 elements";
    assert_eq!(problem.kind, ProblemKind::Unsupported(expected.into()));
    assert!(problem.position.is_some());
}

#[test]
fn nesting_across_files_beyond_the_limit_is_refused() {
    // Each file nests 30 elements, within what the XML parser allows; three of
    // them nest 90 when included into each other.
    let nested = |inner: &str| {
        let open = "<p xmlns='http://purl.oclc.org/dsdl/schematron'>".repeat(30);
        format!("{open}{inner}{}", "</p>".repeat(30))
    };
    let main = format!("{SCHEMA_START}<pattern><include href='a.sch'/></pattern></schema>");
    let a = nested("<include href='b.sch'/>");
    let b = nested("<include href='c.sch'/>");
    let c = nested("");
    let list = [
        ("rules/main.sch", main.as_str()),
        ("rules/a.sch", &a),
        ("rules/b.sch", &b),
        ("rules/c.sch", &c),
    ];
    let problems = Schematron::compile("rules/main.sch", &files(&list)).expect_err("refused");
    let [problem] = problems.as_slice() else {
        panic!("{problems:?}");
    };
    let expected = "nesting deeper than 64 elements";
    assert_eq!(problem.kind, ProblemKind::Unsupported(expected.into()));
    assert_eq!(problem.file, "rules/c.sch");
}
