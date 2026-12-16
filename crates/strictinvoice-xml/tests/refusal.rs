//! What is refused, why and where.

// Clippy exempts only `#[test]` functions, not their helpers.
#![allow(clippy::panic, clippy::expect_used)]

use strictinvoice_xml::{Document, LimitKind, Limits, ParseError, Unsupported};

fn error(input: &[u8], limits: &Limits) -> ParseError {
    match Document::parse(input, limits) {
        Err(error) => error,
        Ok(_) => panic!("accepted: {}", input[..input.len().min(200)].escape_ascii()),
    }
}

fn malformed(xml: &str) -> usize {
    match error(xml.as_bytes(), &Limits::default()) {
        ParseError::NotWellFormed { position, .. } => position.byte,
        other => panic!("{xml:?}: {other:?}"),
    }
}

fn unsupported(input: &[u8]) -> Unsupported {
    match error(input, &Limits::default()) {
        ParseError::Unsupported { feature, .. } => feature,
        other => panic!("{other:?}"),
    }
}

fn limit(xml: &str, limits: Limits) -> LimitKind {
    match error(xml.as_bytes(), &limits) {
        ParseError::LimitReached { limit, .. } => limit,
        other => panic!("{other:?}"),
    }
}

fn accepted(xml: &str) {
    let result = Document::parse(xml.as_bytes(), &Limits::default());
    assert!(result.is_ok(), "{xml:?}: {result:?}");
}

#[test]
fn malformed_xml_is_refused() {
    for xml in [
        "",
        " ",
        "text",
        "<a>",
        "<a",
        "<a></b>",
        "<a/><b/>",
        "<a/>x",
        "<a x=1/>",
        "<a x='1' x='2'/>",
        "<a x='1'y='2'/>",
        "<a x='<'/>",
        "<a>&b;</a>",
        "<a>&</a>",
        "<a>&#0;</a>",
        "<a>]]></a>",
        "<a>\u{1}</a>",
        "<a><!-- -- --></a>",
        "<a><![CDATA[</a>",
        "<a><!x></a>",
        "<1/>",
        "<a/><!DOCTYPE a>",
        "x<!DOCTYPE a><a/>",
    ] {
        malformed(xml);
    }
}

#[test]
fn namespace_errors_are_refused() {
    for xml in [
        "<p:a/>",
        "<a p:x=''/>",
        "<a xmlns:p='u' xmlns:q='u' p:x='' q:x=''/>",
        "<a xmlns:p='u' xmlns:p='v'/>",
        "<a xmlns:p=''/>",
        "<a xmlns:p = \"\" />",
        "<a xmlns:xmlns='u'/>",
        "<a xmlns:xml='u'/>",
        "<a xmlns:p='http://www.w3.org/XML/1998/namespace'/>",
        "<xmlns:a/>",
        "<a:b:c/>",
        "<:a/>",
        "<a :x=''/>",
        "<?a:b?><a/>",
        "<?a+b?><a/>",
    ] {
        malformed(xml);
    }
    accepted("<a xmlns='' xmlns:xml='http://www.w3.org/XML/1998/namespace' xml:lang='de'/>");
}

#[test]
fn the_xml_declaration_is_checked() {
    for xml in [
        "<?xml version='1.0'?><a/>",
        "<?xml\n\tversion = \"1.0\"\r\nencoding='utf-8' standalone='yes' ?>\n<a/>",
        "<?xml version='1.0' standalone='no'?><a/>",
        "<?xml version='1.0' encoding='UTF8'?><a/>",
        "\u{feff}<?xml version='1.0' encoding='UTF-8'?><a/>",
        "<?xml-stylesheet href='x'?><a/>",
    ] {
        accepted(xml);
    }
    for xml in [
        "<?xml?><a/>",
        "<?xml ?><a/>",
        "<?xml version='1'?><a/>",
        "<?xml version='foo'?><a/>",
        "<?xml encoding='UTF-8'?><a/>",
        "<?xml version='1.0'encoding='UTF-8'?><a/>",
        "<?xml version='1.0' encoding='-'?><a/>",
        "<?xml version='1.0' standalone='maybe'?><a/>",
        "<?xml version='1.0' standalone='yes' encoding='UTF-8'?><a/>",
        "<?xml version='1.0'><a/>",
        "<?xml version='1.0'?><?xml version='1.0'?><a/>",
        "<?xml version='1.0'?>\u{feff}<a/>",
        "\u{feff}\u{feff}<a/>",
        " <?xml version='1.0'?><a/>",
        "<?xml version='1.0",
        "<?XML version='1.0'?><a/>",
    ] {
        malformed(xml);
    }
}

#[test]
fn unsupported_input_is_not_called_malformed() {
    let dtd =
        "<?xml version='1.0'?>\n<!-- <!DOCTYPE x> -->\n<!DOCTYPE a [<!ENTITY b 'c'>]><a>&b;</a>";
    match error(dtd.as_bytes(), &Limits::default()) {
        ParseError::Unsupported { feature, position } => {
            assert_eq!(feature, Unsupported::Dtd);
            assert_eq!((position.line, position.column), (3, 1));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        unsupported(b"<?xml version='1.0' encoding='ISO-8859-1'?><a>\xE4</a>"),
        Unsupported::Encoding("ISO-8859-1".into())
    );
    // Plain text with a single CR is fine, and so is CR LF with a reference.
    accepted("<a x='\r&amp;'>1\r2<b/>&amp;\r\n</a>");
    for xml in ["<a>\r&amp;</a>", "<a>&amp;\r</a>", "<a>&amp;\r\r\n</a>"] {
        assert!(matches!(
            unsupported(xml.as_bytes()),
            Unsupported::Construct(_)
        ));
    }
    for xml in [
        "<a xmlns:p='u' p:xmlns='v'/>",
        "<a xmlns='d' xmlns:p='u' p:xmlns='v'/>",
        "<xml:a/>",
    ] {
        assert!(matches!(
            unsupported(xml.as_bytes()),
            Unsupported::Construct(_)
        ));
    }
    assert_eq!(
        unsupported(b"<?xml version='1.1'?><a/>"),
        Unsupported::Version("1.1".into())
    );
    for input in [
        &b"\xFF\xFE<\0a\0/\0>\0"[..],
        b"\xFE\xFF\0<\0a",
        b"<\0a\0",
        b"\0<\0a",
    ] {
        assert!(matches!(unsupported(input), Unsupported::Encoding(_)));
    }
}

#[test]
fn errors_point_into_the_original_input() {
    assert_eq!(
        malformed("\u{feff}<?xml version='1.0'?>\n<a>\nä&b;</a>"),
        31
    );
    assert_eq!(malformed("<a>\n<b></c></a>"), 7);
    assert_eq!(malformed("<a>"), 3);
    let invalid = error(b"<a>\xC3\xA4\xFF</a>", &Limits::default());
    assert_eq!(invalid.position().byte, 5);
    assert_eq!(invalid.position().column, 5);
    let shown = error(
        "<?xml version='1.0'?>\n<a></b>".as_bytes(),
        &Limits::default(),
    );
    assert_eq!(
        shown.to_string(),
        "2:4: not well-formed: expected 'a' tag, not 'b'"
    );
}

#[test]
fn every_limit_is_exact() {
    let depth = |n: usize| "<a>".repeat(n - 1) + "<a/>" + &"</a>".repeat(n - 1);
    accepted(&depth(64));
    assert_eq!(limit(&depth(65), Limits::default()), LimitKind::Depth);

    let attributes = |n: usize| {
        let all: String = (0..n).map(|i| format!(" x{i}='>'")).collect();
        format!("<a{all}/>")
    };
    accepted(&attributes(256));
    assert_eq!(
        limit(&attributes(257), Limits::default()),
        LimitKind::Attributes
    );

    // Declarations count along the path, and not beside it.
    let namespaces = |n: usize| {
        let all: String = (0..n).map(|i| format!(" xmlns:x{i}='u'")).collect();
        format!("<a{all}><b xmlns='v'/><b xmlns='v'></b><b xmlns='v'/></a>")
    };
    accepted(&namespaces(255));
    assert_eq!(
        limit(&namespaces(256), Limits::default()),
        LimitKind::Namespaces
    );

    // a, x, text, comment, text, CDATA, instruction.
    let xml = "<a x='1'>t<!--c-->t<![CDATA[d]]><?p?></a>";
    let with_nodes = |max_nodes| Limits {
        max_nodes,
        ..Limits::default()
    };
    assert!(Document::parse(xml.as_bytes(), &with_nodes(7)).is_ok());
    assert_eq!(limit(xml, with_nodes(6)), LimitKind::Nodes);

    let with_bytes = |max_bytes| Limits {
        max_bytes,
        ..Limits::default()
    };
    assert!(Document::parse(b"<a/>", &with_bytes(4)).is_ok());
    assert_eq!(limit("<a/>", with_bytes(3)), LimitKind::Bytes);
}

/// Without the pass before the parser, each of these takes the parser many
/// seconds or gigabytes. Here they end at once.
#[test]
fn hostile_input_is_stopped_early() {
    let started = std::time::Instant::now();
    let deep = "<a>".repeat(1_000_000);
    assert_eq!(limit(&deep, Limits::default()), LimitKind::Depth);
    let many: String = (0..200_000).map(|i| format!(" x{i}=''")).collect();
    let many = format!("<a{many}/>");
    assert_eq!(limit(&many, Limits::default()), LimitKind::Attributes);
    let declared: String = (0..20_000).map(|i| format!(" xmlns:x{i}='u'")).collect();
    let copied = format!("<a{declared}>{}</a>", "<b xmlns:c='u'/>".repeat(100_000));
    let generous = Limits {
        max_attributes: usize::MAX,
        ..Limits::default()
    };
    assert_eq!(limit(&copied, generous), LimitKind::Namespaces);
    let wide = format!("<a>{}</a>", "<b/>".repeat(1_000_000));
    assert_eq!(limit(&wide, Limits::default()), LimitKind::Nodes);
    assert!(started.elapsed().as_secs() < 10);
}

/// Damaged input must give a result, never a panic, and accepted input must
/// have consistent spans.
#[test]
fn damaged_input_never_panics() {
    let xml = "\u{feff}<?xml version='1.0' encoding='UTF-8'?>\r\n<!--c--><p:a xmlns:p='u' x='ä&lt;'>\n\
               t&#228;<![CDATA[<]]>]<?p i?><b xmlns=''>ü</b><p:c/></p:a>\n";
    let pieces: [&[u8]; 14] = [
        b"",
        b"<",
        b">",
        b"'",
        b"=",
        b"&",
        b"/",
        b":",
        b"\r",
        b"\0",
        b"\xC3",
        b"<!DOCTYPE a>",
        b"]]>",
        b"--",
    ];
    let mut accepted = 0;
    for start in 0..=xml.len() {
        for removed in 0..3 {
            for piece in pieces {
                let mut input = xml.as_bytes()[..start].to_vec();
                input.extend_from_slice(piece);
                input.extend_from_slice(&xml.as_bytes()[(start + removed).min(xml.len())..]);
                match Document::parse(&input, &Limits::default()) {
                    Ok(document) => {
                        accepted += 1;
                        let text = std::str::from_utf8(&input).expect("UTF-8");
                        for node in document.root().descendants_or_self().skip(1) {
                            let parent = node.parent().expect("parent").span();
                            let span = node.span();
                            assert!(parent.start <= span.start && span.end <= parent.end);
                            assert!(text.get(span).is_some_and(|text| !text.is_empty()));
                        }
                    }
                    Err(error) => {
                        assert!(error.position().byte <= input.len());
                        assert!(!error.to_string().is_empty());
                    }
                }
            }
        }
    }
    assert!(accepted > 100);
}
