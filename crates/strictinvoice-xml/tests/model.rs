//! The node model: names, text, order and positions.

// Clippy exempts only `#[test]` functions, not their helpers.
#![allow(clippy::expect_used)]

use std::cmp::Ordering;

use strictinvoice_xml::{Document, Limits, Name, Node, NodeKind};

fn parse(xml: &str) -> Document<'_> {
    Document::parse(xml.as_bytes(), &Limits::default()).expect("well-formed")
}

fn name<'a>(namespace: Option<&'a str>, local: &'a str) -> Option<Name<'a>> {
    Some(Name { namespace, local })
}

fn source<'a>(xml: &'a str, node: &Node<'_, '_>) -> &'a str {
    &xml[node.span()]
}

#[test]
fn names_are_expanded_and_prefixes_do_not_matter() {
    let document =
        parse(r#"<p:a xmlns:p="u" xmlns="d" x="1" p:x="2"><b xmlns=""/><a xmlns="u"/></p:a>"#);
    let root = document.root_element();
    assert_eq!(root.name(), name(Some("u"), "a"));
    // An attribute without a prefix is in no namespace, whatever the default.
    let attributes: Vec<_> = root.attributes().map(|a| a.name()).collect();
    assert_eq!(attributes, [name(None, "x"), name(Some("u"), "x")]);
    let children: Vec<_> = root.children().map(|c| c.name()).collect();
    assert_eq!(children, [name(None, "b"), name(Some("u"), "a")]);
}

#[test]
fn prefixes_are_resolved_in_scope() {
    let document = parse(r#"<a xmlns="d" xmlns:p="1"><b xmlns:p="2" xmlns="" x=""/></a>"#);
    let root = document.root_element();
    assert_eq!(root.resolve_prefix(""), Some("d"));
    assert_eq!(root.resolve_prefix("p"), Some("1"));
    assert_eq!(root.resolve_prefix("q"), None);
    let inner = root.children().next().expect("child");
    let attribute = inner.attributes().next().expect("attribute");
    for node in [inner, attribute] {
        assert_eq!(node.resolve_prefix(""), None);
        assert_eq!(node.resolve_prefix("p"), Some("2"));
        assert_eq!(
            node.resolve_prefix("xml"),
            Some("http://www.w3.org/XML/1998/namespace")
        );
    }
}

#[test]
fn text_is_joined_around_comments_cdata_and_elements() {
    let xml = "<a>1<!--x-->2<![CDATA[<3>]]>&#52;<?p x?><b>5</b>6</a>";
    let document = parse(xml);
    let root = document.root_element();
    assert_eq!(root.string_value(), "12<3>456");
    assert_eq!(document.root().string_value(), "12<3>456");
    let pieces: Vec<_> = root
        .children()
        .map(|child| (child.kind(), source(xml, &child)))
        .collect();
    assert_eq!(
        pieces,
        [
            (NodeKind::Text, "1"),
            (NodeKind::Text, "2<![CDATA[<3>]]>&#52;"),
            (NodeKind::Element, "<b>5</b>"),
            (NodeKind::Text, "6"),
        ]
    );
}

#[test]
fn white_space_is_kept_and_line_ends_are_normalised() {
    let document = parse("<a x=' 1\t2\r\n3&#10;'> \t\r\n<b/>\r<c/>&#13;\u{a0}</a>");
    let root = document.root_element();
    let attribute = root.attributes().next().expect("attribute");
    // In attributes, white space becomes spaces, but references stay.
    assert_eq!(attribute.string_value(), " 1 2 3\n");
    assert_eq!(root.string_value(), " \t\n\n\r\u{a0}");
    assert_eq!(parse("<a/>").root_element().string_value(), "");
}

#[test]
fn spans_and_positions_refer_to_the_original_bytes() {
    let xml = "\u{feff}<?xml version='1.0'?>\r\n<a>\r\n ä<b x = 'ü' />\r<c>t</c></a>";
    let document = parse(xml);
    let all: Vec<_> = document.root_element().descendants_or_self().collect();
    let b = all
        .iter()
        .find(|node| node.name() == name(None, "b"))
        .expect("b");
    assert_eq!(source(xml, b), "<b x = 'ü' />");
    assert_eq!((b.position().line, b.position().column), (3, 3));
    let x = b.attributes().next().expect("x");
    assert_eq!(source(xml, &x), "x = 'ü'");
    assert_eq!(x.parent(), Some(*b));
    let c = all
        .iter()
        .find(|node| node.name() == name(None, "c"))
        .expect("c");
    assert_eq!((c.position().line, c.position().column), (4, 1));
    let first = document.root_element().position();
    assert_eq!((first.byte, first.line, first.column), (26, 2, 1));
    assert_eq!(document.root().span(), 0..xml.len());
}

#[test]
fn positions_are_right_far_into_long_and_short_lines() {
    for line in ["ä".repeat(7001), "ä\n".repeat(3001), "ab\r\n".repeat(2500)] {
        let xml = format!("<a>{line}<b/></a>");
        let document = parse(&xml);
        for (byte, _) in xml.char_indices().step_by(97).chain([(xml.len() - 8, 'x')]) {
            let before = &xml[..byte];
            let start = before.rfind('\n').map_or(0, |at| at + 1);
            let found = document.position(byte);
            assert_eq!(found.line, before.matches('\n').count() + 1);
            assert_eq!(found.column, before[start..].chars().count() + 1);
        }
    }
}

#[test]
fn document_order_puts_attributes_between_element_and_children() {
    let document = parse("<!--c--><a x='1' y='2'>t<b z='3'/><c/></a>");
    let mut expected = vec![document.root()];
    for node in document.root().descendants_or_self().skip(1) {
        expected.push(node);
        expected.extend(node.attributes());
    }
    assert_eq!(expected.len(), 8);
    for (i, left) in expected.iter().enumerate() {
        for (j, right) in expected.iter().enumerate() {
            assert_eq!(left.document_order(right), i.cmp(&j));
            assert_eq!(left == right, i.cmp(&j) == Ordering::Equal);
        }
    }
}

#[test]
fn parents_lead_to_the_document_node() {
    let document = parse("<?p?><a><b/></a><!--c-->");
    let b = document.root_element().children().next().expect("b");
    let a = b.parent().expect("a");
    assert_eq!(a, document.root_element());
    let root = a.parent().expect("document");
    assert_eq!((root.kind(), root.name()), (NodeKind::Document, None));
    assert_eq!(root.parent(), None);
    // The comment and the processing instruction are not nodes.
    assert_eq!(root.children().collect::<Vec<_>>(), [a]);
}

#[test]
fn nodes_of_two_documents_are_different() {
    let (one, two) = (parse("<a/>"), parse("<a/>"));
    assert_ne!(one.root_element(), two.root_element());
}

#[test]
fn elements_and_attributes_keep_the_name_as_written() {
    let document = parse(
        "<?xml version='1.0'?>\n<p:r xmlns:p='u' xmlns='v' k='1' p:m = '3'><a/><p:b\n/><c\tk='2'>t</c></p:r>",
    );
    let names: Vec<_> = document
        .root()
        .descendants_or_self()
        .map(|node| node.written_name())
        .collect();
    assert_eq!(
        names,
        [None, Some("p:r"), Some("a"), Some("p:b"), Some("c"), None]
    );
    let attributes = document.root_element().attributes();
    let names: Vec<_> = attributes.map(|it| it.written_name()).collect();
    assert_eq!(names, [Some("k"), Some("p:m")]);
}
