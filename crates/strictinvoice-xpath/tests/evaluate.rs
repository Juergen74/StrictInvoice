//! The semantics in docs/VALIDATION_REQUIREMENTS.md, sections 4 and 5.

// Clippy exempts only `#[test]` functions, not their helpers.
#![allow(clippy::panic)]

use std::collections::BTreeMap;

use strictinvoice_xml::{Document, Limits};
use strictinvoice_xpath::{
    Budget, Cache, DynamicContext, EvaluationError, Expression, StaticContext, Value,
};

/// `c` selects two elements, `zz` nothing, `e` is empty.
const DOCUMENT: &str = "<r xmlns:p='u'><c>0.1</c><c>0.2</c><b>119.1</b><e/><t>true</t>\
    <s> 5 </s><n a='x' b='1'>  one\u{a0}two \n three </n><p:q>Q</p:q>\
    <g><h>1</h><h>2</h></g><g><h>3</h><i><h>4</h></i></g></r>";
const CODES: &str = "<codes><cl id='1'><v>A</v><v>B</v></cl><cl id='2'><v>C</v></cl></codes>";

fn evaluate_with<T>(
    source: &str,
    budget: u64,
    result: impl Fn(Result<Value<'_>, EvaluationError>) -> T,
) -> T {
    let parse = |text: &'static str| match Document::parse(text.as_bytes(), &Limits::default()) {
        Ok(document) => document,
        Err(error) => panic!("{error}"),
    };
    let document = parse(DOCUMENT);
    let documents = BTreeMap::from([("codes.xml".to_owned(), parse(CODES))]);
    let namespaces = BTreeMap::from([("p".to_owned(), "u".to_owned())]);
    let compile = |source: &str, variables: &[&str]| {
        let context = StaticContext {
            namespaces: &namespaces,
            variables,
            functions: None,
        };
        match Expression::compile(source, &context) {
            Ok(expression) => expression,
            Err(error) => panic!("{source}: {error}"),
        }
    };
    let unlimited = Budget::new(u64::MAX);
    let context = DynamicContext {
        node: Some(document.root_element()),
        variables: &[],
        documents: &documents,
        budget: &unlimited,
        cache: None,
        functions: None,
    };
    let variable = compile("c", &[]);
    let variables = match variable.evaluate(&context) {
        Ok(value) => [value],
        Err(error) => panic!("{error}"),
    };
    let expression = compile(source, &["x"]);
    // Without a cache, and twice with one: the second time, the parts that do
    // not depend on the context are taken from it. The results are the same.
    let cache = Cache::new();
    let results = [None, Some(&cache), Some(&cache)].map(|cache| {
        let budget = Budget::new(budget);
        let context = DynamicContext {
            variables: &variables,
            budget: &budget,
            cache,
            ..context
        };
        expression.evaluate(&context)
    });
    let [first, second, third] = &results;
    let text = |result: &Result<Value<'_>, EvaluationError>| format!("{result:?}");
    assert_eq!(text(first), text(second), "{source}");
    assert_eq!(text(first), text(third), "{source}");
    let [first, ..] = results;
    result(first)
}

/// Types and values of the result, or the code of the error.
fn evaluate(source: &str) -> String {
    evaluate_with(source, 1_000_000, |result| match result {
        Ok(value) => {
            let text = format!("{value:?}");
            text.trim_start_matches('[')
                .trim_end_matches(']')
                .to_owned()
        }
        Err(EvaluationError::Dynamic { code, .. }) => code.to_owned(),
        Err(EvaluationError::LimitReached(limit)) => limit.to_owned(),
        Err(EvaluationError::Unsupported(construct)) => construct,
    })
}

fn check(rows: &[(&str, &str)]) {
    for (source, expected) in rows {
        assert_eq!(evaluate(source), *expected, "{source}");
    }
}

#[test]
fn several_items_are_an_error_where_one_is_expected() {
    for source in [
        "string-length(c)",
        "concat('a', c)",
        "xs:decimal(c)",
        "c - 1",
        "c eq '0.1'",
        "number(c)",
        "round(c)",
        "abs(c)",
        "contains(c, 'a')",
        "normalize-space(c)",
        "substring(c, 1, 2)",
        "matches(c, 'a')",
        "c cast as xs:boolean",
    ] {
        assert_eq!(evaluate(source), "XPTY0004", "{source}");
    }
}

#[test]
fn text_of_nodes_is_untyped() {
    check(&[
        (
            "for $v in (b, 'x', 1, 1.5) return $v",
            "b@35, string \"x\", integer 1, decimal 1.5",
        ),
        ("(1, (2, 3), ())", "integer 1, integer 2, integer 3"),
        ("count((c, c))", "integer 4"),
        // Nodes of a path are in document order and without duplicates.
        ("count((c, c)/.)", "integer 2"),
        (
            "(b, c)/xs:decimal(.)",
            "decimal 0.1, decimal 0.2, decimal 119.1",
        ),
        ("$x/..", "r@0"),
    ]);
}

#[test]
fn empty_sequences() {
    check(&[
        ("xs:decimal(zz)", ""),
        ("round(zz)", ""),
        ("abs(zz)", ""),
        ("zz - 1", ""),
        ("1 - zz", ""),
        ("zz eq 'a'", ""),
        ("tokenize(zz, 'a')", ""),
        ("sum(zz)", "integer 0"),
        ("count(zz)", "integer 0"),
        ("string-length(zz)", "integer 0"),
        ("normalize-space(zz)", "string \"\""),
        ("upper-case(zz)", "string \"\""),
        ("substring-after(zz, '.')", "string \"\""),
        ("substring(zz, 1, 2)", "string \"\""),
        ("substring('a', zz, 2)", "XPTY0004"),
        ("concat('a', zz, 'b')", "string \"ab\""),
        ("number(zz)", "double NaN"),
        ("matches(zz, '^$')", "boolean true"),
        ("zz cast as xs:boolean", "XPTY0004"),
        ("every $v in zz satisfies false()", "boolean true"),
        ("some $v in zz satisfies true()", "boolean false"),
        ("for $v in zz return true()", ""),
        ("exists(zz)", "boolean false"),
    ]);
}

#[test]
fn effective_boolean_values() {
    check(&[
        ("not(zz)", "boolean true"),
        ("not(e)", "boolean false"),
        ("not((c, 1))", "boolean false"),
        ("not(false())", "boolean true"),
        ("not('')", "boolean true"),
        ("not('false')", "boolean false"),
        ("not(0)", "boolean true"),
        ("not(0.0)", "boolean true"),
        ("not(number('x'))", "boolean true"),
        ("not(0.1)", "boolean false"),
        ("not((1, 2))", "FORG0006"),
        ("not((1, c))", "FORG0006"),
        // A bare word is a path to a child element.
        ("not(false)", "boolean true"),
    ]);
    let test = |source| evaluate_with(source, 1000, |value| value.map(|v| v.effective_boolean()));
    assert_eq!(test("c"), Ok(Ok(true)));
    assert_eq!(test("false"), Ok(Ok(false)));
}

#[test]
fn general_comparisons_ask_for_any_pair() {
    check(&[
        ("c = '0.2'", "boolean true"),
        ("c != '0.2'", "boolean true"),
        ("not(c = '0.2')", "boolean false"),
        ("zz = 'a'", "boolean false"),
        ("zz != 'a'", "boolean false"),
        // Two untyped values are compared as strings.
        ("g/h = c", "boolean false"),
        ("s = '5'", "boolean false"),
        ("s = 5", "boolean true"),
        ("s = 5.0", "boolean true"),
        ("t = true()", "boolean true"),
        ("n/@b = true()", "boolean true"),
        ("e = 0", "FORG0001"),
        ("'yes' = true()", "XPTY0004"),
        ("e = true()", "FORG0001"),
        ("1 = '1'", "XPTY0004"),
        ("'20260102' >= '20251231'", "boolean true"),
        ("'a' < 'B'", "boolean false"),
        ("false() < true()", "boolean true"),
        // The first true pair ends the comparison.
        ("(5, 'a') = 5", "boolean true"),
        ("('a', 5) = 5", "XPTY0004"),
        ("number('x') = number('x')", "boolean false"),
        ("number('x') != number('x')", "boolean true"),
        ("number('x') >= 1", "boolean false"),
        ("1 < 2 and 2 <= 2 and 3 > 2 and 2 >= 2", "boolean true"),
    ]);
}

#[test]
fn value_comparisons_take_untyped_text_as_a_string() {
    check(&[
        ("b eq 119.1", "XPTY0004"),
        ("b eq '119.1'", "boolean true"),
        ("b ne '119.10'", "boolean true"),
        ("xs:decimal(b) le 119.1", "boolean true"),
        ("1 eq 1.0", "boolean true"),
    ]);
}

#[test]
fn numbers_have_the_documented_types() {
    check(&[
        ("c[1] + 1", "double 1.1"),
        ("1.5 + 1", "decimal 2.5"),
        ("1.5 + number('1')", "double 2.5"),
        ("2 * 3", "integer 6"),
        ("6 div 2", "decimal 3"),
        ("sum(c)", "double 0.30000000000000004"),
        ("sum(c/xs:decimal(.))", "decimal 0.3"),
        ("sum((1, 2))", "integer 3"),
        ("sum((1, 'a'))", "FORG0006"),
        ("sum(e)", "FORG0001"),
        ("round(2.5)", "decimal 3"),
        ("round(0 - 2.5)", "decimal -2"),
        ("round(0 - 2.51)", "decimal -3"),
        ("round(2)", "integer 2"),
        ("round(b)", "double 119"),
        ("round(number('0.49999999999999994'))", "double 0"),
        ("round(number('-0.5'))", "double -0"),
        ("round(number('-2.5'))", "double -2"),
        ("abs(0 - 1.5)", "decimal 1.5"),
        ("abs(number('-1'))", "double 1"),
        ("1 div 0", "FOAR0001"),
        ("1.5 div 0.0", "FOAR0001"),
        ("number('1') div 0", "double INF"),
        ("number('0') div 0", "double NaN"),
        ("'1' + 1", "XPTY0004"),
        ("true() + 1", "XPTY0004"),
        ("100 div 3", "decimal 33.333333333333333333"),
        ("200 div 3", "decimal 66.666666666666666667"),
        ("(0 - 200) div 3", "decimal -66.666666666666666667"),
        (
            "1.12345678901234567890123 div 1",
            "decimal 1.12345678901234567890123",
        ),
    ]);
}

#[test]
fn doubles_become_decimals_exactly() {
    check(&[
        (
            "xs:decimal(number('119.1'))",
            "decimal 119.099999999999994315658113919198513031005859375",
        ),
        ("xs:decimal(number('119.1')) = 119.1", "boolean false"),
        ("xs:decimal('119.1') = number('119.1')", "boolean true"),
        ("xs:decimal(b) = 119.1", "boolean true"),
        ("xs:decimal(number('x'))", "FOCA0002"),
        ("xs:decimal(true())", "decimal 1"),
    ]);
}

#[test]
fn numbers_are_read_strictly() {
    check(&[
        ("xs:decimal(' +1.50 ')", "decimal 1.5"),
        ("xs:decimal('.5')", "decimal 0.5"),
        ("xs:decimal('5.')", "decimal 5"),
        ("number(' 1.5E+3 ')", "double 1500"),
        ("number('-INF')", "double -INF"),
        ("number(true())", "double 1"),
    ]);
    for text in [
        "", ".", "1e3", "1,5", "+-1", "1 2", "0x1", "\u{a0}1", "\u{661}", "INF",
    ] {
        assert_eq!(
            evaluate(&format!("xs:decimal('{text}')")),
            "FORG0001",
            "{text}"
        );
    }
    for text in [
        "", ".", "1e", "e5", "inf", "nan", "infinity", "1e1.5", "\u{a0}1",
    ] {
        assert_eq!(
            evaluate(&format!("number('{text}')")),
            "double NaN",
            "{text}"
        );
        assert_eq!(
            evaluate(&format!("'{text}' cast as xs:boolean")),
            "FORG0001"
        );
    }
}

#[test]
fn numbers_are_written_like_in_xpath() {
    check(&[
        (
            "concat(1.50, '|', 3.0, '|', true())",
            "string \"1.5|3|true\"",
        ),
        ("concat(number('1e6'), '|')", "string \"1.0E6|\""),
        ("concat(number('1.5e-7'), '|')", "string \"1.5E-7|\""),
        ("concat(number('999999.5'), '|')", "string \"999999.5|\""),
        ("concat(number('0.000001'), '|')", "string \"0.000001|\""),
    ]);
}

#[test]
fn positions_count_per_step_or_over_the_result() {
    check(&[
        ("g/h[1]", "h@125, h@148"),
        ("(g/h)[1]", "h@125"),
        (".//h[1]", "h@125, h@148, h@159"),
        ("(.//h)[1]", "h@125"),
        ("(.//h)[4]", "h@159"),
        ("(.//h)[9]", ""),
        ("(.//h)[0]", ""),
        // The nearest ancestor is the first, but only without parentheses.
        ("g/i/h/ancestor::*[1]", "i@156"),
        ("(g/i/h/ancestor::*)[1]", "r@0"),
        ("g/i/h/ancestor::*", "r@0, g@145, i@156"),
        ("g[h = 3]/h", "h@148"),
        ("g[2][h]", "g@145"),
        ("g[h][2]", "g@145"),
    ]);
}

#[test]
fn steps_select_by_kind_and_expanded_name() {
    check(&[
        ("p:q", "q@110"),
        ("q", ""),
        ("n/@a", "@a@75"),
        ("n/a", ""),
        ("count(*)", "integer 10"),
        ("/*", "r@0"),
        ("/", "document"),
        ("/..", ""),
        ("n/@a/..", "n@72"),
        ("1[b]", "XPTY0020"),
        ("document('codes.xml')/codes/cl[@id = 2]/v", "v@50"),
        ("document('codes.xml')//v[. = 'B']/../@id", "@id@11"),
        ("document('other.xml')", "FODC0002"),
    ]);
}

#[test]
fn logic_stops_early_from_left_to_right() {
    check(&[
        ("true() or 1 div 0", "boolean true"),
        ("1 div 0 or true()", "FOAR0001"),
        ("false() and 1 div 0", "boolean false"),
        ("1 div 0 and false()", "FOAR0001"),
        ("some $v in (1, 0) satisfies 1 div $v", "boolean true"),
        ("every $v in (1, 0) satisfies 1 div $v", "FOAR0001"),
        (
            "for $v in (1, 2), $w in ($v, 5) return $v * $w",
            "integer 1, integer 5, integer 4, integer 10",
        ),
        ("some $v in c, $w in c satisfies $v > $w", "boolean true"),
    ]);
}

#[test]
fn text_functions_count_characters() {
    check(&[
        ("string-length('a\u{1f600}ß')", "integer 3"),
        ("substring('a\u{1f600}ßb', 2, 2)", "string \"\u{1f600}ß\""),
        ("substring('12345', 1.5, 2.6)", "string \"234\""),
        ("substring('12345', 0, 3)", "string \"12\""),
        ("substring('12345', number('x'), 3)", "string \"\""),
        ("substring-after('a.b.c', '.')", "string \"b.c\""),
        ("substring-after('a', '.')", "string \"\""),
        ("substring-after('a', '')", "string \"a\""),
        ("contains('abc', 'bc')", "boolean true"),
        ("contains('abc', '')", "boolean true"),
        ("n/normalize-space()", "string \"one\\u{a0}two three\""),
        ("normalize-space('\t a \r\n b ')", "string \"a b\""),
        ("upper-case('straße')", "string \"STRASSE\""),
        ("string-length(1)", "XPTY0004"),
    ]);
}

#[test]
fn regular_expressions() {
    check(&[
        (r"matches('a b', '\s')", "boolean true"),
        ("matches('a\u{a0}b', '\\s')", "boolean false"),
        ("matches('\u{663}', '^\\d$')", "boolean true"),
        ("matches('a\n', 'a$')", "boolean false"),
        ("matches('xay', 'a')", "boolean true"),
        (r"tokenize('30 58', '\s')", "string \"30\", string \"58\""),
        (
            r"tokenize(' a  b', '\s')",
            "string \"\", string \"a\", string \"\", string \"b\"",
        ),
        (r"tokenize('', '\s')", ""),
        (r"tokenize('a', '\s*')", "FORX0003"),
    ]);
}

/// Saxon gives an integer for `6 div 2`. The value is the same.
#[test]
fn generated_amounts_agree_with_saxon() {
    let rows = include_str!("amounts.tsv").lines();
    let rows = rows.filter_map(|row| row.split_once('\t'));
    let mut count = 0;
    for (source, expected) in rows {
        let result = evaluate(source);
        let as_integer = result.replace("decimal", "integer");
        assert!(
            result == expected || as_integer == expected,
            "{source}: {result}, {expected}"
        );
        count += 1;
    }
    assert_eq!(count, 1000);
}

#[test]
fn limits_stop_an_evaluation() {
    let limited = |source, budget| {
        evaluate_with(source, budget, |result| match result {
            Err(EvaluationError::LimitReached(limit)) => limit,
            other => panic!("{other:?}"),
        })
    };
    assert_eq!(limited(".//h", 20), "evaluation steps");
    let product =
        "some $a in .//*, $b in .//*, $c in .//*, $d in .//*, $e in .//* satisfies false()";
    assert_eq!(limited(product, 100_000), "evaluation steps");
    let digits = "9".repeat(2001);
    let long = format!("xs:decimal('{digits}')");
    assert_eq!(limited(&long, u64::MAX), "digits of a number");
    let product = format!("{0} * {0}", &digits[..1500]);
    assert_eq!(limited(&product, u64::MAX), "digits of a number");
}

/// The deepest accepted expression needs little enough stack.
#[test]
fn deep_expressions_are_evaluated() {
    let nested = "not(".repeat(63) + "1" + &")".repeat(63);
    assert_eq!(evaluate(&nested), "boolean false");
    let nested = "../r[".repeat(62) + "true()" + &"]".repeat(62);
    assert_eq!(evaluate(&nested), "r@0");
}

/// Parts that do not depend on the context item are kept in a cache, and
/// comparisons with them use an index. `evaluate` checks that the results are
/// the same with and without the cache. Errors and values that are not text
/// are taken as without an index.
#[test]
fn kept_parts_and_indexes_give_the_same_results() {
    check(&[
        ("document('codes.xml')/codes/cl[@id = '1']", "cl@7"),
        ("document('codes.xml')/codes/cl[@id = 1]", "cl@7"),
        (
            "document('codes.xml')/codes/cl[@id = (1, '2')]",
            "cl@7, cl@39",
        ),
        ("document('codes.xml')/codes/cl[@id = $x]", ""),
        // `2` is not a boolean.
        ("document('codes.xml')/codes/cl[@id = true()]", "FORG0001"),
        ("document('codes.xml')/codes/cl[@id = false()]", "FORG0001"),
        ("document('codes.xml')/codes/cl[@id = 'zz']", ""),
        (
            "document('codes.xml')/codes/cl[@id = ('2', '1')]/v",
            "v@18, v@26, v@50",
        ),
        ("document('codes.xml')/codes/cl[v = 'B'][@id = '2']", ""),
        ("document('codes.xml')/codes/cl[v = 'B'][@id = '1']", "cl@7"),
        (
            "some $v in document('codes.xml')//v satisfies normalize-space($v) = 'B'",
            "boolean true",
        ),
        (
            "some $v in document('codes.xml')//v satisfies $v = 1",
            "FORG0001",
        ),
        (
            "some $v in document('codes.xml')//v satisfies number($v) = 1",
            "boolean false",
        ),
        ("some $v in //h satisfies $v = n/@b", "boolean true"),
        ("some $v in //h satisfies n/@a = $v", "boolean false"),
        ("some $v in //zz satisfies $v = 1 div 0", "boolean false"),
        ("some $v in //h satisfies $v = 1 div 0", "FOAR0001"),
        ("some $v in //h satisfies 1 div 0 = $v", "FOAR0001"),
        ("some $v in //h satisfies $v = (n/@b, 2)", "boolean true"),
        ("count(//h) + count(//h)", "integer 8"),
        ("//g[h = '3']", "g@145"),
        ("//g[h = $x]", ""),
        ("//g[h = (3, 1)]", "g@122, g@145"),
        ("//g[h = '1'][h = '2']", "g@122"),
        ("//g[h = '1'][h = '3']", ""),
        ("(//g)[h = '3']", "g@145"),
        ("(//h)[1] + (//t)[1]", "FORG0001"),
        ("//g[h = 1 div 0]", "FOAR0001"),
        ("//zz[h = 1 div 0]", ""),
        // A kept sequence as a condition, counted, or tested for items: the
        // same results as with a copy of it.
        ("(//h) or c", "boolean true"),
        ("(//zz) or string(c[1]) = 'x'", "boolean false"),
        ("not(//h) or c", "boolean true"),
        ("(//zz, 'a', 'b') or c", "FORG0006"),
        ("(//zz, '') and c", "boolean false"),
        ("(//zz, 'a') and c", "boolean true"),
        ("(//zz, 0) or string(c[1]) = 'x'", "boolean false"),
        ("count(//h) + count(c)", "integer 6"),
        ("exists(//zz) or exists(c)", "boolean true"),
        ("exists(//zz) and exists(c)", "boolean false"),
    ]);
}

#[test]
fn conditional_expressions_evaluate_one_branch() {
    check(&[
        ("if (c) then 1 else 1 div 0", "integer 1"),
        ("if (zz) then 1 div 0 else 'b'", "string \"b\""),
        ("if (e) then 'node' else 'none'", "string \"node\""),
        ("if ('') then 1 else 2", "integer 2"),
        ("if ((1, 2)) then 1 else 2", "FORG0006"),
    ]);
}

#[test]
fn more_axes_and_node_tests() {
    check(&[
        ("g/h/preceding-sibling::*", "h@125"),
        ("g[1]/h[2]/preceding-sibling::h[1]", "h@125"),
        ("count(n/@b/preceding-sibling::*)", "integer 0"),
        ("self::r", "r@0"),
        ("c/self::c", "c@15, c@25"),
        ("c/self::b", ""),
        ("n/text()", "text@87"),
        ("count(text())", "integer 0"),
        ("p:*", "q@110"),
        ("count(*/p:*)", "integer 0"),
    ]);
}

#[test]
fn computed_predicates_are_positions_or_conditions() {
    check(&[
        ("c[number('2')]", "c@25"),
        ("c[1 + 1]", "c@25"),
        ("c[1.5]", ""),
        ("c[string-length(.) - 2]", "c@15"),
        ("c[$x]", "c@15, c@25"),
        ("c[(zz, 1)[1]]", "c@15"),
        ("c[(., 1)[1]]", "c@15, c@25"),
        ("g/h[last()]", "h@133, h@148"),
        ("(.//h)[last()]", "h@159"),
        ("(.//h)[zz][last()]", ""),
    ]);
}

#[test]
fn functions_the_official_rules_use() {
    check(&[
        ("boolean(zz)", "boolean false"),
        ("boolean(c)", "boolean true"),
        ("boolean('')", "boolean false"),
        ("string(b)", "string \"119.1\""),
        ("string(zz)", "string \"\""),
        ("string(1.50)", "string \"1.5\""),
        ("string(c)", "XPTY0004"),
        ("b/string()", "string \"119.1\""),
        ("name(p:q)", "string \"p:q\""),
        ("p:q/name()", "string \"p:q\""),
        ("name(n/@b)", "string \"b\""),
        ("name(n/text())", "string \"\""),
        ("name(zz)", "string \"\""),
        ("name(c)", "XPTY0004"),
        ("name(1)", "XPTY0004"),
        ("ends-with('abc', 'bc')", "boolean true"),
        ("starts-with('abc', 'bc')", "boolean false"),
        ("starts-with(zz, '')", "boolean true"),
        ("count(distinct-values((c, c, '0.1')))", "integer 2"),
        (
            "count(distinct-values((1, 1.0, number('1'), 'a', true())))",
            "integer 3",
        ),
        (
            "count(distinct-values((number('x'), number('y'))))",
            "integer 1",
        ),
        (
            "distinct-values((c, '0.1'))",
            "untyped \"0.1\", untyped \"0.2\"",
        ),
        ("xs:integer('12')", "integer 12"),
        ("xs:integer(' -0012 ')", "integer -12"),
        ("xs:integer('1.5')", "FORG0001"),
        ("xs:integer(2.9)", "integer 2"),
        ("xs:integer(0 - 2.9)", "integer -2"),
        ("xs:integer(number('x'))", "FOCA0002"),
        ("xs:integer(zz)", ""),
        ("10 mod 3", "integer 1"),
        ("(0 - 10) mod 3", "integer -1"),
        ("10 mod (0 - 3)", "integer 1"),
        ("5.5 mod 2", "decimal 1.5"),
        ("1 mod 0", "FOAR0001"),
        ("number('5.5') mod 2", "double 1.5"),
        (
            "xs:integer('123456789012345678901234567890123456') mod 97",
            "integer 21",
        ),
        ("2 lt 3", "boolean true"),
        ("2 gt 3", "boolean false"),
        ("3 ge 3", "boolean true"),
        ("replace('a b\tc', '\\s', '')", "string \"abc\""),
        ("replace('aaa', 'a*', 'x')", "FORX0003"),
        ("string-join(('a', 'b', c), '-')", "string \"a-b-0.1-0.2\""),
        ("string-join((), '-')", "string \"\""),
        ("string-join((1, 2), '')", "XPTY0004"),
        (
            "string-to-codepoints('A\u{20ac}')",
            "integer 65, integer 8364",
        ),
        ("string-to-codepoints('')", ""),
        ("substring('12345', 2)", "string \"2345\""),
        ("substring('12345', number('x'))", "string \"\""),
    ]);
}

#[test]
fn computed_regular_expressions() {
    check(&[
        ("matches('a1', concat('^a', '\\d$'))", "boolean true"),
        ("matches('a1', string(zz))", "boolean true"),
        ("matches('a', concat('(', ''))", "FORX0002"),
        (
            "matches('a', concat('\\p', '{L}'))",
            "regular expression: the escape \\p",
        ),
    ]);
}
