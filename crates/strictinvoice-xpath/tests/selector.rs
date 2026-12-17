//! Rule contexts: which are accepted, and which elements they select.

// Clippy exempts only `#[test]` functions, not their helpers.
#![allow(clippy::panic)]

use std::collections::BTreeMap;

use strictinvoice_xml::{Document, Limits, Name, Node, NodeKind};
use strictinvoice_xpath::{
    Budget, Cache, CompileErrorKind, DynamicContext, EvaluationError, Expression, Selector,
    StaticContext, Value,
};

const DOCUMENT: &str = "<r xmlns:p='u' k='1'><a k='1'><b>1</b><a><b>2</b><c/></a></a>\
    <p:a><b k='2'>3</b></p:a><b>4<!-- c --></b><c><r><a><b>5</b></a></r></c></r>";

const ACCEPTED: &[&str] = &[
    "/r",
    "/a",
    "//*",
    "/*",
    "//a",
    "//b",
    "/r/a/b",
    "/r//b",
    "//a//b",
    "//a/a/b",
    "//r//a",
    "//r/a/b",
    "//p:a/b",
    "/*/*/b",
    "//a[b]",
    "//a[b=1]//b",
    "//a[@k]/b[.=1]",
    "//b[. > 1][. < 5]",
    "//b[../@k = /r/@k]",
    "//b[not(@k) and ancestor::a]",
    "//r[a]/a[b=5]/b",
    "//b[some $x in (1, 2) satisfies . = $x]",
    "//*[not(*)]",
    "//*[b = 2]",
    "//a/*[b]",
    "//p:*",
    "/r/p:*/b",
    "//*[name() = 'p:a']",
    "//*[ends-with(name(), 'a')]/b",
    "//b[1]",
    "//a/b[2]",
    "//*[1]",
    "//b[. > 1][1]",
    "//a/b[(2, 1)[2]]",
    "//*[(2, 1)[1]]",
    "//a[(b, 1)[1]]",
    "//*[b][1]/b",
    "//b[@k][(1, 2)[2] - 1]",
];

/// Relative contexts and unions, with paths that select the same elements
/// together: a relative context matches wherever its first step stands. The
/// expressions of this crate have no union, so the paths are evaluated one by
/// one.
const MATCH_LIKE: &[(&str, &str)] = &[
    ("a", "//a"),
    ("a/b", "//a/b"),
    ("r//b", "//r//b"),
    ("b[. > 1]", "//b[. > 1]"),
    ("*[b = 2]", "//*[b = 2]"),
    ("//a | //c", "//a | //c"),
    ("a/b | /r/b", "//a/b | /r/b"),
    ("p:a/b | //c | a[c]", "//p:a/b | //c | //a[c]"),
];

fn compile<T, E>(
    source: &str,
    compile: impl Fn(&str, &StaticContext<'_>) -> Result<T, E>,
) -> Result<T, E> {
    let namespaces = BTreeMap::from([("p".to_owned(), "u".to_owned())]);
    let context = StaticContext {
        namespaces: &namespaces,
        variables: &[],
        functions: None,
    };
    compile(source, &context)
}

fn parse(text: &str) -> Document<'_> {
    match Document::parse(text.as_bytes(), &Limits::default()) {
        Ok(document) => document,
        Err(error) => panic!("{error}"),
    }
}

fn selector(source: &str) -> Selector {
    match compile(source, Selector::compile) {
        Ok(selector) => selector,
        Err(error) => panic!("{source}: {error}"),
    }
}

fn expression(source: &str) -> Expression {
    match compile(source, Expression::compile) {
        Ok(expression) => expression,
        Err(error) => panic!("{source}: {error}"),
    }
}

#[test]
fn selects_the_same_elements_as_the_path() {
    let document = parse(DOCUMENT);
    let documents = BTreeMap::new();
    let budget = Budget::new(1_000_000);
    let root = document.root();
    let mut selected = 0;
    let like = MATCH_LIKE.iter().copied();
    for (source, path) in ACCEPTED.iter().map(|it| (*it, *it)).chain(like) {
        let selector = selector(source);
        let paths: Vec<Expression> = path.split(" | ").map(expression).collect();
        let at = |node| DynamicContext {
            node: Some(node),
            variables: &[],
            documents: &documents,
            budget: &budget,
            cache: None,
            functions: None,
        };
        let mut union = Vec::new();
        for path in &paths {
            let nodes = path.evaluate(&at(root)).ok().and_then(|it| it.nodes());
            union.extend(nodes.unwrap_or_else(|| panic!("{source}: no nodes")));
        }
        let all = root.descendants_or_self();
        let expected: Option<Vec<Node<'_, '_>>> =
            Some(all.filter(|node| union.contains(node)).collect());
        let elements = root.descendants_or_self();
        let elements = elements.filter(|node| node.kind() == NodeKind::Element);
        // With a cache, which keeps the conditions of the steps above the
        // last one, the same elements are selected, also a second time.
        let cache = Cache::new();
        let kept = |node| DynamicContext {
            cache: Some(&cache),
            ..at(node)
        };
        let found: Vec<Node<'_, '_>> = elements
            .filter(|node| {
                let matches = selector.matches(&at(*node)) == Ok(true);
                assert_eq!(selector.matches(&kept(*node)), Ok(matches), "{source}");
                assert_eq!(selector.matches(&kept(*node)), Ok(matches), "{source}");
                // The name must never exclude an element that matches.
                assert!(!matches || node.name().is_some_and(|name| selector.may_match(&name)));
                matches
            })
            .collect();
        selected += found.len();
        assert_eq!(Some(found), expected, "{source}");
    }
    assert!(selected > 50);
}

/// The conditions of the last step are evaluated only for the element itself,
/// and not for each ancestor that the step would also accept.
#[test]
fn last_conditions_are_only_evaluated_for_the_element() {
    let document = parse(DOCUMENT);
    let documents = BTreeMap::new();
    let budget = Budget::new(1_000);
    // The `b` with the text 5. Its ancestors have the same text, except the root.
    let five = document.root().descendants_or_self().find(|node| {
        node.name().is_some_and(|name| name.local == "b") && node.string_value() == "5"
    });
    let Some(five) = five else {
        panic!("no element with the text 5");
    };
    let context = DynamicContext {
        node: Some(five),
        variables: &[],
        documents: &documents,
        budget: &budget,
        cache: None,
        functions: None,
    };
    // For the root, the condition is an error.
    assert_eq!(
        selector("//*[. = '5' or 1 div 0]").matches(&context),
        Ok(true)
    );
}

/// A condition of a step above the last one, such as on the parent of all
/// lines of an invoice, is evaluated once for that element with a cache: the
/// work grows with the lines, not with their square. Conditions with a
/// variable are evaluated each time.
#[test]
fn conditions_above_the_last_step_are_kept() {
    let lines = "<c/>".repeat(400);
    let text = format!("<r><p><x/>{lines}<y/></p></r>");
    let document = parse(&text);
    let documents = BTreeMap::new();
    let selector = selector("p[y]/c");
    let lines: Vec<Node<'_, '_>> = document
        .root()
        .descendants_or_self()
        .filter(|node| node.name().is_some_and(|name| name.local == "c"))
        .collect();
    let cache = Cache::new();
    let steps = |kept: bool| {
        let budget = Budget::new(u64::MAX);
        for line in &lines {
            let context = DynamicContext {
                node: Some(*line),
                variables: &[],
                documents: &documents,
                budget: &budget,
                cache: kept.then_some(&cache),
                functions: None,
            };
            assert_eq!(selector.matches(&context), Ok(true));
        }
        u64::MAX - budget.remaining()
    };
    let (without, with) = (steps(false), steps(true));
    assert!(
        with * 10 < without,
        "{with} steps with the cache, {without} without"
    );

    let namespaces = BTreeMap::new();
    let context = StaticContext {
        namespaces: &namespaces,
        variables: &["v"],
        functions: None,
    };
    let selector = match Selector::compile("p[$v]/c", &context) {
        Ok(selector) => selector,
        Err(error) => panic!("{error}"),
    };
    let cache = Cache::new();
    let budget = Budget::new(u64::MAX);
    let values = [expression("true()"), expression("false()")];
    for (value, expected) in [(&values[0], true), (&values[1], false), (&values[0], true)] {
        let constant = DynamicContext {
            node: None,
            variables: &[],
            documents: &documents,
            budget: &budget,
            cache: None,
            functions: None,
        };
        let variables: [Value<'_>; 1] = match value.evaluate(&constant) {
            Ok(value) => [value],
            Err(error) => panic!("{error}"),
        };
        let context = DynamicContext {
            node: lines.first().copied(),
            variables: &variables,
            documents: &documents,
            budget: &budget,
            cache: Some(&cache),
            functions: None,
        };
        assert_eq!(selector.matches(&context), Ok(expected));
    }
}

#[test]
fn never_matches_other_nodes() {
    let document = parse(DOCUMENT);
    let documents = BTreeMap::new();
    let budget = Budget::new(1_000);
    let root = document.root();
    let attribute = document.root_element().attributes().next();
    let text = root
        .descendants_or_self()
        .find(|it| it.kind() == NodeKind::Text);
    let any = selector("//*");
    for node in [None, Some(root), attribute, text] {
        let context = DynamicContext {
            node,
            variables: &[],
            documents: &documents,
            budget: &budget,
            cache: None,
            functions: None,
        };
        assert_eq!(any.matches(&context), Ok(false));
    }
}

#[test]
fn refuses_contexts_that_do_not_select_elements() {
    for (source, construct) in [
        ("/", "context that selects the document node"),
        ("//a/@k", "context that selects attributes"),
        ("//@k", "context that selects attributes"),
        ("//@*", "wildcard @*"),
        (".", "context that is not a path"),
        ("(//a)", ""),
        ("//a[last()]", "last() in the path of a context"),
        ("//a/..", "context with a step that is not a child element"),
        (
            "//a/ancestor::b",
            "context with a step that is not a child element",
        ),
        (
            "//a/number(.)",
            "context with a step that is not a child element",
        ),
        ("'a'", "context that is not a path"),
        ("//a = 1", "context that is not a path"),
        ("//text()", ""),
        ("//comment()", ""),
        ("//processing-instruction()", ""),
        ("//node()", ""),
        ("//a | /", "context that selects the document node"),
        ("//a | //b[last()]", "last() in the path of a context"),
        ("//a/(b)", ""),
    ] {
        let error = compile(source, Selector::compile).map_err(|error| error.kind);
        match (error, construct) {
            (Err(CompileErrorKind::Unsupported(_)), "") => {}
            (Err(CompileErrorKind::Unsupported(found)), _) => {
                assert_eq!(found, construct, "{source}")
            }
            // Grouping has no meaning of its own.
            (Ok(selector), "") if source == "(//a)" => {
                assert!(selector.names_from_the_end().eq([Some("a")]))
            }
            (other, _) => panic!("{source}: {other:?}"),
        }
    }
    let error = compile("//q:a", Selector::compile).map_err(|error| error.kind);
    assert!(matches!(error, Err(CompileErrorKind::Invalid(_))));
}

#[test]
fn evaluates_conditions_only_where_the_names_fit() {
    let document = parse("<r><a k='x'><b/><d><b/></d></a><c k='x'><b/></c><a k='1'><b/></a></r>");
    let documents = BTreeMap::new();
    let budget = Budget::new(1_000);
    let selector = selector("/r/a[number(@k) + xs:decimal(@k) = 2]/b");
    let nodes = document.root().descendants_or_self();
    let results: Vec<_> = nodes
        .filter(|node| node.name().is_some_and(|name| name.local == "b"))
        .map(|node| {
            let result = selector.matches(&DynamicContext {
                node: Some(node),
                variables: &[],
                documents: &documents,
                budget: &budget,
                cache: None,
                functions: None,
            });
            result.map_err(|error| match error {
                EvaluationError::Dynamic { code, .. } => code,
                EvaluationError::LimitReached(limit) => limit,
                EvaluationError::Unsupported(_) => "unsupported",
            })
        })
        .collect();
    assert_eq!(results, [Err("FORG0001"), Ok(false), Ok(false), Ok(true)]);
}

#[test]
fn stops_when_the_budget_is_spent() {
    let document = parse(DOCUMENT);
    let context = DynamicContext {
        node: Some(document.root_element()),
        variables: &[],
        documents: &BTreeMap::new(),
        budget: &Budget::new(1),
        cache: None,
        functions: None,
    };
    let result = selector("/r").matches(&context);
    assert_eq!(
        result,
        Err(EvaluationError::LimitReached("evaluation steps"))
    );
}

#[test]
fn gives_the_names_of_the_path() {
    let selector = selector("/r//p:a/*[b='document']/c");
    let names: Vec<_> = selector.names_from_the_end().collect();
    assert_eq!(names, [Some("c"), None, Some("a"), Some("r")]);
    let name = |namespace, local| Name { namespace, local };
    assert!(selector.may_match(&name(None, "c")));
    assert!(!selector.may_match(&name(Some("u"), "c")));
    assert!(!selector.may_match(&name(None, "a")));
}

#[test]
fn finds_documents_and_their_lists() {
    let test = expression(
        "not(a[document('x.xml')/l/v[@k=1]]) or (1, count(document('y.xml')/l[@id=2]/v)) = 1
        or (some $a in b satisfies document('z.xml')/l[@id=3]/v[@k=$a][. != ''])",
    );
    assert_eq!(test.documents(), ["x.xml", "y.xml", "z.xml"]);
    let lists: Vec<_> = test
        .document_lists()
        .iter()
        .map(ToString::to_string)
        .collect();
    let expected = ["document('x.xml')/l/v", "document('z.xml')/l[@id=3]/v"];
    assert_eq!(lists, expected.map(|source| expression(source).to_string()));
    assert_eq!(
        selector("//a[b = document('x.xml')/l/v]/c[document('y.xml')]").documents(),
        ["x.xml", "y.xml"]
    );
}
