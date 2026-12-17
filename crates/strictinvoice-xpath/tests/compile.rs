//! Which expressions are accepted, how they are read, and what is refused.

// Clippy exempts only `#[test]` functions, not their helpers.
#![allow(clippy::panic)]

use std::collections::BTreeMap;

use strictinvoice_xpath::{CompileError, CompileErrorKind, Expression, StaticContext};

fn compile(source: &str) -> Result<Expression, CompileError> {
    let namespaces = BTreeMap::from([("p".to_owned(), "u".to_owned())]);
    let context = StaticContext {
        namespaces: &namespaces,
        variables: &["x", "y"],
        functions: None,
    };
    Expression::compile(source, &context)
}

/// The expression with all grouping written out.
fn read(source: &str) -> String {
    match compile(source) {
        Ok(expression) => expression.to_string(),
        Err(error) => panic!("{source}: {error}"),
    }
}

fn unsupported(source: &str) -> (String, usize) {
    match compile(source) {
        Err(CompileError {
            kind: CompileErrorKind::Unsupported(construct),
            offset,
        }) => (construct, offset),
        other => panic!("{source}: {other:?}"),
    }
}

fn invalid(source: &str) -> usize {
    match compile(source) {
        Err(CompileError {
            kind: CompileErrorKind::Invalid(_),
            offset,
        }) => offset,
        other => panic!("{source}: {other:?}"),
    }
}

fn limit(source: &str) -> &'static str {
    match compile(source) {
        Err(CompileError {
            kind: CompileErrorKind::LimitReached(limit),
            ..
        }) => limit,
        other => panic!("{other:?}"),
    }
}

#[test]
fn operators_bind_by_precedence() {
    for (source, expected) in [
        (
            "1 or 2 and 3 = 4 + 5 * 6",
            "(1 or (2 and (3 = (4 + (5 * 6)))))",
        ),
        ("1 - 2 - 3 + 4", "(((1 - 2) - 3) + 4)"),
        ("1 * 2 div 3", "((1 * 2) div 3)"),
        ("(1 or 2) or 3", "((1 or 2) or 3)"),
        ("1 + 2 le 3 * 4", "((1 + 2) le (3 * 4))"),
        ("$x eq 1 and $y ne 2", "(($v0 eq 1) and ($v1 ne 2))"),
        (
            "1 != 2 or 3 < 4 or 5 <= 6 or 7 > 8 or 9 >= 0",
            "((1 != 2) or (3 < 4) or (5 <= 6) or (7 > 8) or (9 >= 0))",
        ),
        ("2 * . cast as xs:boolean", "(2 * (. cast as xs:boolean))"),
        ("1, (2, 3), ()", "(1, (2, 3), ())"),
        ("((1))", "1"),
        ("1 + 2 mod 3 * 4", "(1 + ((2 mod 3) * 4))"),
        (
            "1 lt 2 or 3 gt 4 or 5 ge 6",
            "((1 lt 2) or (3 gt 4) or (5 ge 6))",
        ),
        (
            "if (1) then 2 else if (3) then 4 else 5 + 6",
            "(if (1) then 2 else (if (3) then 4 else (5 + 6)))",
        ),
        ("(if (1) then 2 else 3) + 4", "((if (1) then 2 else 3) + 4)"),
        (
            "some $a in 1 satisfies if ($a) then 1 else 2",
            "(some $v2 in 1 satisfies (if ($v2) then 1 else 2))",
        ),
    ] {
        assert_eq!(read(source), expected, "{source}");
    }
}

#[test]
fn names_stars_and_hyphens_are_told_apart() {
    for (source, expected) in [
        ("* * *", "((child::*) * (child::*))"),
        ("a-b", "(child::Q{}a-b)"),
        ("a - b", "((child::Q{}a) - (child::Q{}b))"),
        ("a -1", "((child::Q{}a) - 1)"),
        (
            "or or and and div",
            "((child::Q{}or) or ((child::Q{}and) and (child::Q{}div)))",
        ),
        ("for", "(child::Q{}for)"),
        ("cast", "(child::Q{}cast)"),
        // A bare word is a child element, not a constant.
        ("false", "(child::Q{}false)"),
        ("false()", "false()"),
        ("p:a/b", "(child::Q{u}a/child::Q{}b)"),
        ("p:*/*", "(child::Q{u}*/child::*)"),
        ("a/text()", "(child::Q{}a/child::text())"),
        ("self::p:a", "(self::Q{u}a)"),
        ("preceding-sibling::*", "(preceding-sibling::*)"),
        ("if", "(child::Q{}if)"),
        ("mod mod mod", "((child::Q{}mod) mod (child::Q{}mod))"),
        ("ö.ä", "(child::Q{}ö.ä)"),
        ("1.5 + .5 + 2.", "((1.5 + .5) + 2.)"),
        ("'a''b' = \"c\"", "('a''b' = 'c')"),
    ] {
        assert_eq!(read(source), expected, "{source}");
    }
}

#[test]
fn paths_are_expanded() {
    let any = "descendant-or-self::node()";
    for (source, expected) in [
        ("/", "(/)".to_owned()),
        ("/p:a", "(/child::Q{u}a)".into()),
        ("//a", format!("(/{any}/child::Q{{}}a)")),
        (".//a", format!("((.)/{any}/child::Q{{}}a)")),
        ("../@b", "(parent::node()/attribute::Q{}b)".into()),
        ("ancestor::p:a", "(ancestor::Q{u}a)".into()),
        ("$x/a", "(($v0)/child::Q{}a)".into()),
        ("a/xs:decimal(.)", "(child::Q{}a/(xs:decimal(.)))".into()),
        ("document('f')/a", "((document('f'))/child::Q{}a)".into()),
        ("/ = 1", "((/) = 1)".into()),
    ] {
        assert_eq!(read(source), expected, "{source}");
    }
}

#[test]
fn predicates_belong_to_the_step_or_to_the_whole_value() {
    for (source, expected) in [
        ("a/b[1]", "(child::Q{}a/child::Q{}b[1])"),
        ("(a/b)[1]", "((child::Q{}a/child::Q{}b))[1]"),
        ("(a)[1]/b", "((((child::Q{}a))[1])/child::Q{}b)"),
        ("a[@b = 1][2]", "(child::Q{}a[((attribute::Q{}b) = 1)][2])"),
        (".[a]", "(.)[(child::Q{}a)]"),
        (
            "a[99999999999999999999999]",
            "(child::Q{}a[18446744073709551615])",
        ),
    ] {
        assert_eq!(read(source), expected, "{source}");
    }
}

#[test]
fn variables_are_numbered_by_scope() {
    for (source, expected) in [
        ("$x + $y", "($v0 + $v1)"),
        (
            "for $a in $x, $b in $a return $a * $b",
            "(for $v2 in $v0, $v3 in $v2 return ($v2 * $v3))",
        ),
        // A value does not see its own variable.
        ("for $x in $x return $x", "(for $v2 in $v0 return $v2)"),
        (
            "some $a in a satisfies every $b in $a satisfies $b = $a",
            "(some $v2 in (child::Q{}a) satisfies (every $v3 in $v2 satisfies ($v3 = $v2)))",
        ),
        (
            "(for $a in 1 return $a) + (for $b in 2 return $b)",
            "((for $v2 in 1 return $v2) + (for $v2 in 2 return $v2))",
        ),
    ] {
        assert_eq!(read(source), expected, "{source}");
    }
    assert_eq!(invalid("(for $a in 1 return $a) + $a"), 27);
    assert_eq!(invalid("$z"), 1);
}

#[test]
fn every_function_is_accepted_with_its_arguments() {
    for source in [
        "abs(1)",
        "concat('a', 'b')",
        "concat('a', 'b', 'c')",
        "contains('a', 'b')",
        "count(.)",
        "document('f')",
        "exists(.)",
        "false()",
        "matches('a', '\\s')",
        "name()",
        "name(.)",
        "normalize-space()",
        "normalize-space(.)",
        "not(.)",
        "number(.)",
        "round(.)",
        "string-length(.)",
        "substring('a', 1, 2)",
        "substring-after('a', 'b')",
        "sum(.)",
        "tokenize('a', '\\s')",
        "true()",
        "upper-case('a')",
        "xs:decimal(.)",
        "boolean(.)",
        "distinct-values(.)",
        "ends-with('a', 'b')",
        "starts-with('a', 'b')",
        "xs:integer(.)",
        "replace('a', 'b', 'c')",
        "string()",
        "string(.)",
        "string-join(., ',')",
        "string-to-codepoints('a')",
        "substring('a', 1)",
    ] {
        assert_eq!(read(source), source);
    }
}

#[test]
fn unused_constructs_are_refused_by_name_and_position() {
    for (source, construct, offset) in [
        ("a idiv b", "operator idiv", 2),
        ("1 to 2", "operator to", 2),
        ("a | b", "operator |", 2),
        ("a union b", "operator union", 2),
        ("a intersect b", "operator intersect", 2),
        ("a except b", "operator except", 2),
        ("a instance of xs:string", "operator instance", 2),
        ("a treat as xs:string", "operator treat", 2),
        ("a castable as xs:string", "operator castable", 2),
        ("a is b", "operator is", 2),
        ("a << b", "operator <<", 2),
        ("a >> b", "operator >>", 2),
        ("a cast as xs:string", "cast as xs:string", 2),
        ("a cast as xs:boolean?", "cast as xs:boolean?", 2),
        ("1 + -2", "unary -", 4),
        ("+2", "unary +", 0),
        ("1e3", "double literal", 0),
        ("1.5E-3", "double literal", 0),
        ("a[position() = 1]", "function position#0", 2),
        ("a[last() - 1]", "function last#0", 2),
        ("last()", "function last#0", 0),
        ("current-date()", "function current-date#0", 0),
        ("xs:date('2026-01-01')", "function xs:date#1", 0),
        ("p:f()", "function p:f#0", 0),
        ("string-length()", "function string-length#0", 0),
        ("matches('a', 'b', 'i')", "function matches#3", 0),
        ("replace('a', 'b', 'c', 'i')", "function replace#4", 0),
        ("replace('a', 'b', '$1')", "a replacement with $ or \\", 18),
        ("replace('a', 'b', '\\')", "a replacement with $ or \\", 18),
        (
            "replace('a', $x, '')",
            "function replace#3 with a computed argument 2",
            0,
        ),
        ("string-join(a)", "function string-join#1", 0),
        ("distinct-values(a, 'c')", "function distinct-values#2", 0),
        ("xs:integer(1, 2)", "function xs:integer#2", 0),
        (
            "document($x)",
            "function document#1 with a computed argument 1",
            0,
        ),
        ("child::a", "axis child::", 0),
        ("a/descendant::b", "axis descendant::", 2),
        ("following-sibling::a", "axis following-sibling::", 0),
        ("a/node()", "kind test node()", 2),
        ("ancestor::node()", "kind test node()", 10),
        ("@*", "wildcard @*", 1),
        ("*:a", "wildcard *:name", 0),
        ("1 (: one :)", "XPath comment", 2),
        ("$p:x", "variable name with a prefix, $p:x,", 1),
    ] {
        assert_eq!(
            unsupported(source),
            (construct.to_owned(), offset),
            "{source}"
        );
    }
}

/// Such a predicate is a position if its value is a number, and a condition
/// otherwise; that is decided for each item.
#[test]
fn predicates_that_may_be_numbers_are_decided_when_evaluated() {
    for source in [
        "a[1 + 1]",
        "a[1.0]",
        "a[(1)]",
        "a[count(b)]",
        "a[$x]",
        "a[.]",
        "a[b/xs:decimal(.)]",
        "a[for $z in b return $z]",
        "a[(b, 1)]",
        "a[(1)[true()]]",
    ] {
        assert!(read(source).contains("[value "), "{source}");
    }
    assert_eq!(read("a[last()]"), "(child::Q{}a[last()])");
    for source in [
        "a[b]",
        "a['']",
        "a[()]",
        "a[not(1)]",
        "a[b = 1]",
        "a[some $z in b satisfies $z]",
        "a[some $z in b satisfies c[$z]]",
        "a[document('f')]",
        "a[(b)[1]]",
    ] {
        read(source);
    }
}

#[test]
fn mistakes_are_refused_with_their_position() {
    for (source, offset) in [
        ("", 0),
        ("  ", 2),
        ("1 +", 3),
        ("(1", 2),
        ("1)", 1),
        ("a[1", 3),
        ("a b", 2),
        ("1 = 2 = 3", 6),
        ("1 eq 2 eq 3", 7),
        ("a//", 3),
        ("//", 2),
        ("a/", 2),
        ("'a", 0),
        ("1a", 1),
        ("p:b:c", 3),
        ("q:a", 0),
        ("q:f()", 0),
        ("@q:a", 1),
        ("a cast as q:b", 10),
        ("a#b", 1),
        ("a\u{a0}", 1),
        ("a, ", 3),
        ("f(1,)", 4),
        ("for $a in 1", 11),
        ("for $a return 1", 7),
        ("some $a in 1 return 1", 13),
        ("$ 1", 2),
        ("@", 1),
        ("ancestor::", 10),
        ("1 cast 2", 2),
    ] {
        assert_eq!(invalid(source), offset, "{source}");
    }
    // Comments are not in the node model, so this could count too little.
    for source in ["//.", "a//xs:decimal(.)"] {
        let construct = "a step behind // that is not a name";
        assert_eq!(unsupported(source).0, construct, "{source}");
    }
    // Only nodes have anything below them.
    for source in [
        "1/a",
        "'a'/b",
        "a/xs:decimal(.)/b",
        "a/count(b)//c",
        "(1, 2)/a",
    ] {
        assert_eq!(
            unsupported(source).0,
            "a step before / that does not select nodes",
            "{source}"
        );
    }
}

#[test]
fn limits_are_exact() {
    let nested = |n: usize| "(".repeat(n) + "1" + &")".repeat(n);
    assert_eq!(read(&nested(63)), "1");
    assert_eq!(limit(&nested(64)), "nesting of an expression");
    let binders = |n: usize| "some $a in 1 satisfies ".repeat(n) + "1";
    read(&binders(63));
    assert_eq!(limit(&binders(64)), "nesting of an expression");
    limit(&nested(4000));
    limit(&("a[".repeat(1000) + "b" + &"]".repeat(1000)));
    limit(&("not(".repeat(1000) + "1" + &")".repeat(1000)));

    // With the end, 10,000 tokens. Long chains do not nest.
    for operator in ["+", "or", "and", "*", "/", ",", "//"] {
        let chain = format!("a {operator} ").repeat(4999) + "a";
        read(&chain);
        let longer = format!("{chain} {operator} a");
        assert_eq!(limit(&longer), "tokens in an expression");
    }
}

/// Every damaged form gives a result, never a panic, and an accepted one can
/// be written out.
#[test]
fn damaged_expressions_never_panic() {
    let source = "for $a in //p:x[@y = 'ä']/xs:decimal(.), $b in 1.5 return \
                  (matches($a, '^x*(\\d{2}|\\s)[a-c]$') or $b * 2 le 0.01) cast as xs:boolean";
    let pieces = [
        "", "(", ")", "[", "]", "'", "$", "/", "*", ":", "-", ".", "1", "e", " ", "ä", ",",
    ];
    let places: Vec<usize> = source.char_indices().map(|(at, _)| at).collect();
    let mut accepted = 0;
    for (index, start) in places.iter().enumerate() {
        for end in places[index..].iter().take(4) {
            for piece in pieces {
                let damaged = format!("{}{piece}{}", &source[..*start], &source[*end..]);
                match compile(&damaged) {
                    Ok(expression) => {
                        accepted += 1;
                        assert!(!expression.to_string().is_empty());
                    }
                    Err(error) => assert!(error.offset <= damaged.len()),
                }
            }
        }
    }
    assert!(accepted > 100);
}
