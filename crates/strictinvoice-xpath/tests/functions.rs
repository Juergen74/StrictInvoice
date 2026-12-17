//! Functions declared by rules: calls, declared types, bodies and limits.

// Clippy exempts only `#[test]` functions, not their helpers.
#![allow(clippy::panic)]

use std::collections::BTreeMap;

use strictinvoice_xml::{Document, Limits};
use strictinvoice_xpath::{
    Budget, DynamicContext, EvaluationError, Expression, Functions, SequenceType, Source,
    StaticContext, VariableSource,
};

const DOCUMENT: &str = "<r><a>1.50</a><a>2</a><b>x</b><n/></r>";

fn types(text: &[&str]) -> Vec<SequenceType> {
    let namespaces = BTreeMap::new();
    let parse = |text: &&str| match *text {
        "" => SequenceType::any(),
        text => SequenceType::parse(text, &namespaces).unwrap_or_else(|error| panic!("{error}")),
    };
    text.iter().map(parse).collect()
}

/// Declares `f:name` with typed parameters, and defines its body.
fn define(
    functions: &mut Functions,
    name: &str,
    params: &[(&str, &str)],
    result: &str,
    body: &[Source],
) -> usize {
    let declared: Vec<&str> = params.iter().map(|(_, declared)| *declared).collect();
    let result = types(&[result])[0];
    let Some(index) = functions.declare(Some("urn:f"), name, types(&declared), result) else {
        panic!("{name} twice");
    };
    let names: Vec<&str> = params.iter().map(|(name, _)| *name).collect();
    let namespaces = BTreeMap::from([("f".to_owned(), "urn:f".to_owned())]);
    if let Err((tag, error)) = functions.define(index, &names, body, &namespaces) {
        panic!("{name}, instruction {tag}: {error}");
    }
    index
}

fn sequence(select: &str) -> Source {
    Source::Sequence {
        tag: 0,
        select: select.into(),
    }
}

/// The result of `source` at the root element, with `$g` as the global.
fn call(functions: &Functions, source: &str) -> String {
    let document = match Document::parse(DOCUMENT.as_bytes(), &Limits::default()) {
        Ok(document) => document,
        Err(error) => panic!("{error}"),
    };
    let namespaces = BTreeMap::from([("f".to_owned(), "urn:f".to_owned())]);
    let context = StaticContext {
        namespaces: &namespaces,
        variables: &["g"],
        functions: Some(functions),
    };
    let expression = match Expression::compile(source, &context) {
        Ok(expression) => expression,
        Err(error) => return format!("compile: {error}"),
    };
    let documents = BTreeMap::new();
    let budget = Budget::new(1_000_000);
    let constant = Expression::compile("'G'", &context).unwrap_or_else(|error| panic!("{error}"));
    let empty = DynamicContext {
        node: None,
        variables: &[],
        documents: &documents,
        budget: &budget,
        cache: None,
        functions: None,
    };
    let globals = [constant
        .evaluate(&empty)
        .unwrap_or_else(|error| panic!("{error}"))];
    let context = DynamicContext {
        node: Some(document.root_element()),
        variables: &globals,
        documents: &documents,
        budget: &budget,
        cache: None,
        functions: Some(functions),
    };
    match expression.evaluate(&context) {
        Ok(value) => format!("{value:?}"),
        Err(EvaluationError::Dynamic { code, .. }) => code.to_owned(),
        Err(EvaluationError::LimitReached(limit)) => limit.to_owned(),
        Err(EvaluationError::Unsupported(construct)) => construct,
    }
}

#[test]
fn arguments_and_results_take_the_declared_types() {
    let mut functions = Functions::new(&["g"]);
    define(&mut functions, "same", &[("v", "")], "", &[sequence("$v")]);
    define(
        &mut functions,
        "decimal",
        &[("v", "xs:decimal")],
        "xs:decimal",
        &[sequence("$v")],
    );
    define(
        &mut functions,
        "string",
        &[("v", "xs:string?")],
        "xs:string?",
        &[sequence("$v")],
    );
    define(
        &mut functions,
        "integer",
        &[("v", "xs:integer")],
        "",
        &[sequence("$v")],
    );
    define(
        &mut functions,
        "double",
        &[("v", "xs:double")],
        "",
        &[sequence("$v")],
    );
    define(
        &mut functions,
        "boolean",
        &[("v", "xs:boolean+")],
        "",
        &[sequence("$v")],
    );
    define(&mut functions, "wrong", &[], "xs:boolean", &[sequence("1")]);
    for (source, expected) in [
        // Without a type, nodes stay nodes.
        ("f:same(a)", "[a@3, a@14]"),
        ("f:decimal(a[1])", "[decimal 1.5]"),
        ("f:decimal(2)", "[integer 2]"),
        ("f:decimal(b)", "FORG0001"),
        ("f:decimal(a)", "XPTY0004"),
        ("f:decimal(())", "XPTY0004"),
        ("f:decimal(number('1'))", "XPTY0004"),
        ("f:decimal('1')", "XPTY0004"),
        ("f:string(b)", "[string \"x\"]"),
        ("f:string(())", "[]"),
        ("f:string(1)", "XPTY0004"),
        ("f:integer(a[2])", "[integer 2]"),
        ("f:integer(a[1])", "FORG0001"),
        ("f:integer(1.0)", "XPTY0004"),
        ("f:double(a[1])", "[double 1.5]"),
        ("f:double(2)", "[double 2]"),
        ("f:boolean(())", "XPTY0004"),
        (
            "f:boolean((true(), false()))",
            "[boolean true, boolean false]",
        ),
        ("f:wrong()", "XPTY0004"),
        (
            "f:same(1, 2)",
            "compile: function f:same#2 is not supported (at byte 0)",
        ),
    ] {
        assert_eq!(call(&functions, source), expected, "{source}");
    }
}

#[test]
fn bodies_have_variables_choices_and_globals_but_no_context() {
    let mut functions = Functions::new(&["g"]);
    let body = [
        Source::Variable {
            tag: 1,
            name: "twice".into(),
            declared: None,
            value: VariableSource::Select("$v * 2".into()),
        },
        Source::Variable {
            tag: 2,
            name: "letters".into(),
            declared: None,
            value: VariableSource::Text("ABC".into()),
        },
        Source::Variable {
            tag: 3,
            name: "sum".into(),
            declared: Some(types(&["xs:integer"])[0]),
            value: VariableSource::Content(vec![sequence("$twice + 1")]),
        },
        Source::Choose {
            whens: vec![
                (4, "$v = 0".into(), vec![sequence("'zero'")]),
                (
                    5,
                    "$v = 1".into(),
                    vec![
                        Source::Variable {
                            tag: 6,
                            name: "inner".into(),
                            declared: None,
                            value: VariableSource::Select("concat($g, $letters)".into()),
                        },
                        sequence("$inner"),
                    ],
                ),
            ],
            otherwise: vec![sequence("$sum"), sequence("$twice")],
        },
    ];
    define(&mut functions, "body", &[("v", "xs:integer")], "", &body);
    define(&mut functions, "context", &[], "", &[sequence(".")]);
    define(&mut functions, "path", &[], "", &[sequence("/r")]);
    define(
        &mut functions,
        "calls",
        &[("v", "")],
        "",
        &[sequence("f:body($v)")],
    );
    for (source, expected) in [
        ("f:body(0)", "[string \"zero\"]"),
        ("f:body(1)", "[string \"GABC\"]"),
        ("f:body(4)", "[integer 9, integer 8]"),
        ("f:calls(4)", "[integer 9, integer 8]"),
        // The caller's variables are not visible, nor its context item.
        ("f:context()", "XPDY0002"),
        ("f:path()", "XPDY0002"),
    ] {
        assert_eq!(call(&functions, source), expected, "{source}");
    }
    // A variable inside a choice is not known behind it.
    let mut other = Functions::new(&[]);
    let index = other.declare(None, "x", Vec::new(), SequenceType::any());
    let body = [
        Source::Choose {
            whens: vec![(
                7,
                "true()".into(),
                vec![Source::Variable {
                    tag: 8,
                    name: "inner".into(),
                    declared: None,
                    value: VariableSource::Select("1".into()),
                }],
            )],
            otherwise: Vec::new(),
        },
        Source::Sequence {
            tag: 9,
            select: "$inner".into(),
        },
    ];
    let result = other.define(index.unwrap_or_default(), &[], &body, &BTreeMap::new());
    assert!(matches!(result, Err((9, _))), "{result:?}");
}

#[test]
fn references_name_calls_and_globals() {
    let mut functions = Functions::new(&["a", "b"]);
    let first = define(
        &mut functions,
        "first",
        &[("v", "")],
        "",
        &[sequence("$v + $b")],
    );
    let second = define(
        &mut functions,
        "second",
        &[("a", "")],
        "",
        // The parameter hides the global of the same name.
        &[sequence("f:first($a) + (for $b in 1 return $b)")],
    );
    let (calls, globals) = functions.references(second);
    assert_eq!(
        (calls.into_iter().collect::<Vec<_>>(), globals.len()),
        (vec![first], 0)
    );
    let (calls, globals) = functions.references(first);
    assert_eq!(
        (calls.len(), globals.into_iter().collect::<Vec<_>>()),
        (0, vec![1])
    );
    let context = StaticContext {
        namespaces: &BTreeMap::from([("f".to_owned(), "urn:f".to_owned())]),
        variables: &["a", "b"],
        functions: Some(&functions),
    };
    let expression = Expression::compile("f:second(1) + f:first(2)", &context);
    let called = expression.map(|it| it.functions().into_iter().collect::<Vec<_>>());
    assert_eq!(called, Ok(vec![first, second]));
    assert!(
        functions
            .declare(Some("urn:f"), "first", types(&[""]), SequenceType::any())
            .is_none()
    );
    assert!(
        functions
            .declare(Some("urn:f"), "first", Vec::new(), SequenceType::any())
            .is_some()
    );
}

#[test]
fn recursion_stops_at_the_limit_of_nested_calls() {
    let mut functions = Functions::new(&["g"]);
    // Each call also nests a deep expression, to show that the stack holds.
    let deep = "(".repeat(60) + "$v" + &")".repeat(60);
    let select = format!("if ({deep} = 0) then 0 else f:down({deep} - 1)");
    define(
        &mut functions,
        "down",
        &[("v", "xs:integer")],
        "",
        &[Source::Sequence {
            tag: 0,
            select: select.clone(),
        }],
    );
    assert_eq!(call(&functions, "f:down(31)"), "[integer 0]");
    assert_eq!(call(&functions, "f:down(32)"), "nesting of function calls");
    assert_eq!(
        call(&functions, "f:down(100000)"),
        "nesting of function calls"
    );
}

#[test]
fn types_outside_the_subset_are_named() {
    let namespaces = BTreeMap::from([("p".to_owned(), "urn:p".to_owned())]);
    for text in [
        "xs:date",
        "xs:string??",
        "element()",
        "p:t",
        "q:string",
        "string",
    ] {
        let error = SequenceType::parse(text, &namespaces);
        assert_eq!(error, Err(format!("the type {text}")), "{text}");
    }
    assert!(SequenceType::parse(" xs:decimal* ", &namespaces).is_ok());
}
