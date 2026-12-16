//! Tests with schemas and documents written for this project.
#![allow(clippy::panic, clippy::expect_used)]

use std::collections::BTreeMap;

use strictinvoice_rules::ProblemKind;
use strictinvoice_rules::xsd::{Outcome, Schema, UndecidedReason, ViolationKind};
use strictinvoice_xml::{Document, Limits, Node, NodeKind};

const HEAD: &str = r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"
    xmlns:s="urn:ship" xmlns:p="urn:parts" targetNamespace="urn:ship"
    elementFormDefault="qualified">"#;

/// A ship's log: every supported construct in two files.
const SHIP: &str = r#"
  <xs:import namespace="urn:parts" schemaLocation="parts.xsd"/>
  <xs:element name="Ship" type="s:Ship"/>
  <xs:complexType name="Ship">
    <xs:sequence>
      <xs:element name="Name" type="p:Label"/>
      <xs:element name="Length" type="p:Measure" minOccurs="0"/>
      <xs:element name="Mast" type="xs:token" minOccurs="0" maxOccurs="2"/>
      <xs:element name="Sail" type="p:Sail" minOccurs="0" maxOccurs="unbounded"/>
      <xs:element name="Hold" type="s:Hold" minOccurs="0"/>
      <xs:element name="Departure">
        <xs:complexType>
          <xs:choice><xs:element name="Day" type="xs:string"/></xs:choice>
        </xs:complexType>
      </xs:element>
    </xs:sequence>
  </xs:complexType>
  <xs:complexType name="Hold"/>"#;

const PARTS: &str = r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"
    xmlns="urn:parts" targetNamespace="urn:parts" elementFormDefault="qualified">
  <xs:simpleType name="Label"><xs:restriction base="xs:token"/></xs:simpleType>
  <xs:simpleType name="Number"><xs:restriction base="Amount"/></xs:simpleType>
  <xs:simpleType name="Amount"><xs:restriction base="xs:decimal"/></xs:simpleType>
  <xs:complexType name="Measure">
    <xs:simpleContent>
      <xs:extension base="Number">
        <xs:attribute name="unit" type="Label" use="required"/>
        <xs:attribute name="exact" type="xs:boolean" default="true"/>
        <xs:attribute name="note" type="xs:string" use="optional"/>
      </xs:extension>
    </xs:simpleContent>
  </xs:complexType>
  <xs:complexType name="Sail">
    <xs:sequence>
      <xs:element name="Area" type="xs:decimal"/>
      <xs:element name="Set" type="xs:boolean"/>
      <xs:element name="Plan" type="xs:base64Binary" minOccurs="0"/>
    </xs:sequence>
  </xs:complexType>
</xs:schema>"#;

fn files(list: &[(&str, &str)]) -> BTreeMap<String, Vec<u8>> {
    let files = list.iter();
    files
        .map(|(name, text)| ((*name).into(), text.as_bytes().to_vec()))
        .collect()
}

fn ship() -> Schema {
    let main = format!("{HEAD}{SHIP}</xs:schema>");
    let schema = Schema::compile(&files(&[("ship.xsd", &main), ("parts.xsd", PARTS)]));
    let schema = schema.expect("a main file");
    assert_eq!(schema.problems(), []);
    schema
}

/// A schema of one file with this content.
fn compile(content: &str) -> Schema {
    let main = format!("{HEAD}{content}</xs:schema>");
    Schema::compile(&files(&[("main.xsd", &main)])).expect("a main file")
}

fn problems(content: &str) -> Vec<String> {
    let schema = compile(content);
    schema.problems().iter().map(ToString::to_string).collect()
}

fn parse(text: &str) -> Document<'_> {
    Document::parse(text.as_bytes(), &Limits::default()).expect("well-formed XML")
}

/// The violations as text, after a check that every node is counted once.
fn check(schema: &Schema, text: &str) -> Vec<String> {
    let document = parse(text);
    let outcome = schema.validate(&document);
    assert_accounts(&outcome, &document, text);
    let decided = outcome.violations.is_empty() && outcome.undecided.is_empty();
    assert_eq!(outcome.is_valid(), decided && schema.problems().is_empty());
    outcome.violations.iter().map(ToString::to_string).collect()
}

fn assert_accounts(outcome: &Outcome<'_>, document: &Document<'_>, text: &str) {
    let elements = document.root().descendants_or_self();
    let elements = elements.filter(|node| node.kind() == NodeKind::Element);
    let nodes: usize = elements.map(|node| 1 + node.attributes().count()).sum();
    let counted = outcome.valid_count + outcome.violating_count + outcome.undecided_count;
    assert_eq!((outcome.nodes, counted), (nodes, nodes), "{text}");
    assert_eq!(outcome.violations.is_empty(), outcome.violating_count == 0);
}

fn log(content: &str) -> String {
    format!(
        r#"<Ship xmlns="urn:ship" xmlns:p="urn:parts"
        xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">{content}</Ship>"#
    )
}

const DEPARTURE: &str = "<Departure><Day>Monday</Day></Departure>";

#[track_caller]
fn assert_log(content: &str, expected: &[&str]) {
    assert_eq!(check(&ship(), &log(content)), expected, "{content}");
}

#[test]
fn accepts_a_document_with_everything() {
    assert_log(
        "<!-- c --><Name>Anna</Name><?p i?>
        <Length unit='m' exact='0' note=''>40.5</Length><Mast/><Mast>x</Mast>
        <Sail><p:Area>1</p:Area><p:Set>true</p:Set></Sail>
        <Sail><p:Area>2</p:Area><p:Set>0</p:Set><p:Plan>AAAA</p:Plan></Sail>
        <Hold/><Departure><Day>Monday</Day></Departure>",
        &[],
    );
}

#[test]
fn counts_nodes_and_never_adds_defaults() {
    let text = log(&format!(
        "<Name>A</Name><Length unit='m'>1</Length>{DEPARTURE}"
    ));
    let schema = ship();
    let document = parse(&text);
    let outcome = schema.validate(&document);
    assert!(outcome.is_valid());
    // Five elements and one attribute, not the default of the second one.
    assert_eq!((outcome.nodes, outcome.valid_count), (6, 6));
}

#[test]
fn reports_wrong_structure_and_continues() {
    let name = "<Name>A</Name>";
    let cases: &[(String, &[&str])] = &[
        (String::new(), &["Ship lacks Name, Departure"]),
        (DEPARTURE.into(), &["Ship lacks Name"]),
        (name.into(), &["Ship lacks Departure"]),
        (
            format!("{name}<Rudder><Day/></Rudder>{DEPARTURE}"),
            &["Rudder is not allowed here"],
        ),
        (
            format!("{name}<Mast/><Mast/><Mast/>{DEPARTURE}"),
            &["Mast is not allowed here"],
        ),
        (
            format!("{name}{name}{DEPARTURE}"),
            &["Name is not allowed here"],
        ),
        (
            format!("{DEPARTURE}{name}"),
            &["Ship lacks Name", "Name is not allowed here"],
        ),
        // The right name in another namespace, or in none.
        (
            format!("<p:Name>A</p:Name>{DEPARTURE}"),
            &["Name is not allowed here", "Ship lacks Name"],
        ),
        (
            format!("<Name xmlns=''>A</Name>{DEPARTURE}"),
            &["Name is not allowed here", "Ship lacks Name"],
        ),
        // Both sails are checked, and the departure behind them.
        (
            format!("{name}<Sail/><Sail><p:Area>x</p:Area><p:Set>1</p:Set></Sail><Departure/>"),
            &[
                "Sail lacks Area, Set",
                "the value of Area is not an xs:decimal",
                "Departure lacks one of Day",
            ],
        ),
        (
            format!("{name}<Departure><Day/><Day/></Departure>"),
            &["Day is not allowed here"],
        ),
        (
            format!("{name}<Departure><Night/></Departure>"),
            &["Night is not allowed here", "Departure lacks one of Day"],
        ),
    ];
    for (content, expected) in cases {
        // The order of the messages about one parent has no meaning.
        let mut found = check(&ship(), &log(content));
        let mut expected: Vec<_> = expected.iter().map(ToString::to_string).collect();
        found.sort();
        expected.sort();
        assert_eq!(found, expected, "{content}");
    }
}

#[test]
fn leaves_the_inside_of_unexpected_elements_undecided() {
    let text = log(&format!(
        "<Name>A</Name><Rudder a='1'><Day b='2'/></Rudder>{DEPARTURE}"
    ));
    let schema = ship();
    let document = parse(&text);
    let outcome = schema.validate(&document);
    // Ship and Rudder violate. `a`, Day and `b` are undecided.
    let counts = (
        outcome.valid_count,
        outcome.violating_count,
        outcome.undecided_count,
    );
    assert_eq!(counts, (3, 2, 3));
}

#[test]
fn refuses_another_root() {
    let schema = ship();
    let message = ["the schema has no root element Boat"];
    assert_eq!(
        check(&schema, "<Boat xmlns='urn:ship'><a/></Boat>"),
        message
    );
    let message = ["the schema has no root element Ship"];
    assert_eq!(check(&schema, "<Ship/>"), message);
    assert_eq!(check(&schema, "<Ship xmlns='urn:parts'/>"), message);
}

#[test]
fn refuses_text_between_elements() {
    let message = ["Ship must not contain text"];
    assert_log(&format!("<Name/>x{DEPARTURE}"), &message);
    assert_log(&format!("<Name/>\u{a0}{DEPARTURE}"), &message);
    assert_log(&format!("<Name/><![CDATA[ ]]>\t\r\n{DEPARTURE}"), &[]);
}

#[test]
fn keeps_an_empty_type_empty() {
    let hold = |content: &str| format!("<Name/><Hold>{content}</Hold>{DEPARTURE}");
    assert_log(&hold(""), &[]);
    assert_log(&hold("<!-- c --><?p i?>"), &[]);
    assert_log(&hold(" "), &["Hold must not contain text"]);
    assert_log(&hold("<Box/>"), &["Box is not allowed here"]);
}

#[test]
fn checks_attributes() {
    let length = |attributes: &str| format!("<Name/><Length {attributes}>1</Length>{DEPARTURE}");
    let unexpected = |name: &str| format!("the attribute {name} is not allowed here");
    assert_log(&length("unit=''"), &[]);
    assert_log(&length(""), &["Length lacks the attribute unit"]);
    assert_log(
        &length("unit='m' exact='yes'"),
        &["the value of exact is not an xs:boolean"],
    );
    assert_log(
        &length("p:unit='m'"),
        &[&unexpected("unit"), "Length lacks the attribute unit"],
    );
    for (attribute, name) in [
        ("colour='red'", "colour"),
        ("xml:lang='en'", "lang"),
        ("xsi:nil='false'", "nil"),
        ("xsi:nil='true'", "nil"),
        ("xsi:other='x'", "other"),
    ] {
        assert_log(
            &length(&format!("unit='m' {attribute}")),
            &[&unexpected(name)],
        );
    }
    // Accepted at any place, and never followed.
    assert_log(
        &length("unit='m' xsi:schemaLocation='urn:ship http://127.0.0.1/a.xsd'"),
        &[],
    );
    assert_log(&length("unit='m' xsi:noNamespaceSchemaLocation='b'"), &[]);
    assert_log(&format!("<Name a='1'/>{DEPARTURE}"), &[&unexpected("a")]);
    assert_log(
        &format!("<Name/><Hold a='1'/>{DEPARTURE}"),
        &[&unexpected("a")],
    );
}

#[test]
fn leaves_elements_with_an_instance_type_undecided() {
    let text = log(&format!(
        "<Name xsi:type='p:Label'>A</Name><Length>1</Length>{DEPARTURE}"
    ));
    let schema = ship();
    let document = parse(&text);
    let outcome = schema.validate(&document);
    assert_accounts(&outcome, &document, &text);
    assert!(!outcome.is_valid());
    assert_eq!(outcome.undecided_count, 2);
    let reasons: Vec<_> = outcome
        .undecided
        .iter()
        .map(|(_, reason)| *reason)
        .collect();
    assert_eq!(reasons, [UndecidedReason::InstanceType]);
    // The rest is still checked.
    assert_eq!(outcome.violations.len(), 1);
}

#[test]
fn names_the_schema_component() {
    let text = log("<Name a='1'/><Length unit='m'>x</Length>");
    let schema = ship();
    let document = parse(&text);
    let outcome = schema.validate(&document);
    let components: Vec<_> = outcome
        .violations
        .iter()
        .map(|violation| {
            let component = violation.component.expect("a component");
            let line = component.position.line;
            format!("{}:{line} {}", component.file, component.name)
        })
        .collect();
    assert_eq!(
        components,
        [
            "ship.xsd:6 complexType Ship",
            "ship.xsd:8 element Name",
            "parts.xsd:6 complexType Measure",
        ]
    );
    let kinds: Vec<_> = outcome.violations.iter().map(|it| &it.kind).collect();
    assert!(matches!(
        kinds.as_slice(),
        [
            ViolationKind::MissingElements(_),
            ViolationKind::UnexpectedAttribute,
            ViolationKind::InvalidValue(_)
        ]
    ));
}

const FORTY_DIGITS: &str = "1234567890123456789012345678901234567890";

#[test]
fn checks_simple_values() {
    let accepted: &[(&str, &[&str])] = &[
        (
            "xs:decimal",
            &[
                "0",
                "5.",
                ".5",
                "+5",
                "-5",
                "005",
                "-0",
                " 5\n",
                "\t5 ",
                "<![CDATA[5]]>",
                "1<!-- c -->2",
                "<![CDATA[-]]>5",
                "<?p i?>5",
                FORTY_DIGITS,
            ],
        ),
        (
            "xs:boolean",
            &["true", "false", "1", "0", " true ", "t<!-- c -->rue"],
        ),
        (
            "xs:base64Binary",
            &[
                "", " ", "AAAA", "AA==", "AAA=", "A A\nA A", " AA = = ", "+/09azAZ",
            ],
        ),
        ("xs:token", &["", "  a  b  ", "\u{a0}"]),
        ("xs:string", &["", "  a  b  ", "\n"]),
    ];
    let rejected: &[(&str, &[&str])] = &[
        (
            "xs:decimal",
            &[
                "", " ", ".", "+", "-", "+.", "+-5", "--5", "5-", "1e3", "INF", "NaN", "5,5",
                "5 5", "1.2.3", "0x1", "\u{a0}5", "\u{665}",
            ],
        ),
        (
            "xs:boolean",
            &["", "TRUE", "True", "yes", "01", "tr ue", "\u{a0}true"],
        ),
        (
            "xs:base64Binary",
            &[
                "A",
                "AA",
                "AAA",
                "AAAAA",
                "AA=",
                "A===",
                "====",
                "=",
                "AA=A",
                "AA==AA==",
                "AAA*",
                "AAA-",
                "AAA\u{a0}",
                "AB==",
                "AAB=",
                "AAC=",
            ],
        ),
    ];
    for (list, valid) in [(accepted, true), (rejected, false)] {
        for (name, values) in list {
            let schema = compile(&format!("<xs:element name='V' type='{name}'/>"));
            assert_eq!(schema.problems(), []);
            for value in *values {
                let found = check(&schema, &format!("<V xmlns='urn:ship'>{value}</V>"));
                assert_eq!(found.is_empty(), valid, "{name} {value:?}");
            }
            let found = check(&schema, "<V xmlns='urn:ship'>1<x/></V>");
            assert_eq!(found, ["x is not allowed here"]);
        }
    }
}

/// A schema whose root element has this type.
fn with_type(definition: &str) -> String {
    format!("<xs:element name='R' type='s:T'/>{definition}")
}

#[test]
fn names_every_unsupported_construct() {
    let in_sequence = |content: &str| {
        with_type(&format!(
            "<xs:complexType name='T'><xs:sequence>{content}</xs:sequence></xs:complexType>"
        ))
    };
    let in_type = |content: &str| {
        with_type(&format!(
            "<xs:complexType name='T'>{content}</xs:complexType>"
        ))
    };
    let in_extension = |content: &str| {
        in_type(&format!(
            "<xs:simpleContent><xs:extension base='xs:token'>{content}</xs:extension></xs:simpleContent>"
        ))
    };
    let in_simple = |content: &str| {
        with_type(&format!(
            "<xs:simpleType name='T'>{content}</xs:simpleType>"
        ))
    };
    let mut cases = vec![
        (
            "<xs:include schemaLocation='a.xsd'/>".to_owned(),
            "xs:include in xs:schema",
        ),
        (
            "<xs:redefine schemaLocation='a.xsd'/>".into(),
            "xs:redefine in xs:schema",
        ),
        ("<xs:annotation/>".into(), "xs:annotation in xs:schema"),
        ("<xs:notation/>".into(), "xs:notation in xs:schema"),
        ("<xs:group name='g'/>".into(), "xs:group in xs:schema"),
        (
            "<xs:attribute name='a'/>".into(),
            "xs:attribute in xs:schema",
        ),
        (
            "<xs:attributeGroup name='g'/>".into(),
            "xs:attributeGroup in xs:schema",
        ),
        ("<other/>".into(), "other in xs:schema"),
        (in_type("<xs:all/>"), "xs:all in xs:complexType"),
        (
            in_type("<xs:complexContent/>"),
            "xs:complexContent in xs:complexType",
        ),
        (in_type("<xs:group ref='g'/>"), "xs:group in xs:complexType"),
        (
            in_type("<xs:attribute name='a'/>"),
            "xs:attribute in xs:complexType",
        ),
        (in_type("<xs:sequence/>"), "xs:sequence without content"),
        (in_type("<xs:choice/>"), "xs:choice without content"),
        (
            in_type(
                "<xs:sequence minOccurs='0'><xs:element name='a' type='xs:token'/></xs:sequence>",
            ),
            "attribute minOccurs of xs:sequence",
        ),
        (
            in_type("<xs:choice maxOccurs='2'><xs:element name='a' type='xs:token'/></xs:choice>"),
            "attribute maxOccurs of xs:choice",
        ),
        (
            in_type(
                "<xs:sequence><xs:element name='a' type='xs:token'/></xs:sequence><xs:attribute name='a'/>",
            ),
            "xs:attribute in xs:complexType",
        ),
        (
            in_type("<xs:simpleContent><xs:restriction base='xs:token'/></xs:simpleContent>"),
            "xs:restriction in xs:simpleContent",
        ),
        (in_sequence("<xs:any/>"), "xs:any in xs:sequence"),
        (in_sequence("<xs:choice/>"), "xs:choice in xs:sequence"),
        (in_sequence("<xs:sequence/>"), "xs:sequence in xs:sequence"),
        (
            in_sequence("<xs:element ref='s:R'/>"),
            "xs:element without name",
        ),
        (
            in_sequence("<xs:element name='a'/>"),
            "xs:element without content",
        ),
        (
            in_sequence("<xs:element name='a' type='xs:token' maxOccurs='0' minOccurs='0'/>"),
            "maxOccurs=\"0\"",
        ),
        (
            in_sequence("<xs:element name='a'><xs:simpleType/></xs:element>"),
            "xs:simpleType in xs:element",
        ),
        (
            in_sequence(
                "<xs:element name='a' type='xs:token' minOccurs='0'/><xs:element name='a' type='xs:token'/>",
            ),
            "ambiguous content model",
        ),
        (
            in_extension("<xs:anyAttribute/>"),
            "xs:anyAttribute in xs:extension",
        ),
        (
            in_extension("<xs:attribute ref='xml:lang'/>"),
            "attribute ref of xs:attribute",
        ),
        (
            in_extension("<xs:attribute name='a'/>"),
            "xs:attribute without type",
        ),
        (
            in_extension("<xs:attribute name='a' type='xs:token' use='prohibited'/>"),
            "use=\"prohibited\" of an attribute",
        ),
        (
            in_extension("<xs:attribute name='a' type='xs:date'/>"),
            "type xs:date",
        ),
        (
            in_extension("<xs:attribute name='a' type='xs:token' fixed='1'/>"),
            "attribute fixed of xs:attribute",
        ),
        (
            in_simple("<xs:list itemType='xs:token'/>"),
            "xs:list in xs:simpleType",
        ),
        (
            in_simple("<xs:union memberTypes='xs:token'/>"),
            "xs:union in xs:simpleType",
        ),
        (
            in_simple("<xs:restriction/>"),
            "xs:restriction without base",
        ),
    ];
    for attribute in [
        "fixed",
        "default",
        "nillable",
        "abstract",
        "substitutionGroup",
        "block",
        "form",
        "id",
    ] {
        let element = format!("<xs:element name='a' type='xs:token' {attribute}='1'/>");
        let text = Box::leak(format!("attribute {attribute} of xs:element").into_boxed_str());
        cases.push((in_sequence(&element), text));
    }
    for identity in ["key", "keyref", "unique"] {
        let element = format!("<xs:element name='a' type='xs:token'><xs:{identity}/></xs:element>");
        let text = Box::leak(format!("xs:{identity} in xs:element").into_boxed_str());
        cases.push((in_sequence(&element), text));
    }
    for attribute in ["mixed", "abstract", "final"] {
        let definition = format!("<xs:complexType name='T' {attribute}='true'/>");
        let text = Box::leak(format!("attribute {attribute} of xs:complexType").into_boxed_str());
        cases.push((with_type(&definition), text));
    }
    for facet in [
        "enumeration",
        "pattern",
        "length",
        "minLength",
        "maxLength",
        "whiteSpace",
        "totalDigits",
        "fractionDigits",
        "minInclusive",
        "maxInclusive",
        "minExclusive",
        "maxExclusive",
    ] {
        let restriction =
            format!("<xs:restriction base='xs:decimal'><xs:{facet} value='1'/></xs:restriction>");
        let text = Box::leak(format!("facet xs:{facet}").into_boxed_str());
        cases.push((in_simple(&restriction), text));
    }

    for (content, construct) in cases {
        let schema = compile(&content);
        let named = schema.problems().iter().any(|problem| {
            assert!(problem.position.is_some());
            problem.file == "main.xsd" && problem.kind == ProblemKind::Unsupported(construct.into())
        });
        assert!(named, "{content}: {:?}", schema.problems());
        let document = parse("<R xmlns='urn:ship'/>");
        assert!(!schema.validate(&document).is_valid(), "{content}");
    }
}

#[test]
fn gives_the_position_of_a_problem() {
    assert_eq!(
        problems("\n  <xs:element name='R' type='xs:token'/>\n  <xs:group name='g'/>"),
        ["main.xsd:5:3: xs:group in xs:schema is not supported"]
    );
}

#[test]
fn reports_wrong_schemas() {
    let element = |attributes: &str| {
        with_type(&format!(
            "<xs:complexType name='T'><xs:sequence>
            <xs:element name='a' {attributes}/></xs:sequence></xs:complexType>"
        ))
    };
    let simple = "<xs:simpleType name='T'><xs:restriction base='xs:token'/></xs:simpleType>";
    for (content, message) in [
        (
            element("type='q:T'"),
            "the prefix of \"q:T\" is not declared",
        ),
        (element("type='T'"), "the prefix of \"T\" is not declared"),
        (element("type='s:U'"), "the type s:U is not defined"),
        (
            element("type='p:U'"),
            "the namespace of p:U is not imported",
        ),
        (
            element("type='xs:token' minOccurs='2'"),
            "minOccurs is larger than maxOccurs",
        ),
        (
            element("type='xs:token' minOccurs='-1'"),
            "minOccurs=\"-1\" is not a number",
        ),
        (
            element("type='xs:token' maxOccurs='+1'"),
            "maxOccurs=\"+1\" is not a number",
        ),
        (
            element("type='xs:token' minOccurs='unbounded'"),
            "minOccurs=\"unbounded\" is not a number",
        ),
        (
            with_type(&format!("{simple}{simple}")),
            "the type is defined twice",
        ),
        (
            "<xs:element name='R' type='xs:token'/><xs:element name='R' type='xs:token'/>".into(),
            "the element is declared twice",
        ),
        (
            format!("{}text", with_type(simple)),
            "xs:schema contains text",
        ),
        (
            with_type("<xs:simpleType name='T'><xs:restriction base='s:T'/></xs:simpleType>"),
            "the base of the type cannot be resolved",
        ),
        (
            with_type(
                "<xs:complexType name='T'><xs:simpleContent><xs:extension base='xs:boolean'>
                <xs:attribute name='a' type='xs:boolean' default='x'/>
                </xs:extension></xs:simpleContent></xs:complexType>",
            ),
            "the default does not fit the type",
        ),
        (
            with_type(
                "<xs:complexType name='T'><xs:sequence><xs:element name='a' type='xs:token'/>
                <xs:element name='a' type='xs:decimal'/></xs:sequence></xs:complexType>",
            ),
            "an element has two types in one content model",
        ),
    ] {
        let found = problems(&content);
        assert!(
            found.iter().any(|it| it.ends_with(message)),
            "{content}: {found:?}"
        );
    }
}

#[test]
fn a_long_chain_of_types_is_refused() {
    let chain = |length: usize| {
        let types: String = (0..length)
            .map(|index| {
                let base = index + 1;
                format!(
                    "<xs:simpleType name='T{index:06}'>
                    <xs:restriction base='s:T{base:06}'/></xs:simpleType>"
                )
            })
            .collect();
        problems(&format!(
            "<xs:element name='R' type='s:T000000'/>{types}
            <xs:simpleType name='T{length:06}'><xs:restriction base='xs:token'/></xs:simpleType>"
        ))
    };
    assert_eq!(chain(63), Vec::<String>::new());
    let found = chain(20_000);
    let message = "chain of more than 64 simple types is not supported";
    assert!(found.iter().any(|it| it.ends_with(message)));
}

#[test]
fn finds_ambiguous_models() {
    let model = |particles: &str| {
        let particles: String = particles
            .split(' ')
            .map(|particle| {
                let (name, occurs) = particle.split_at(1);
                let occurs = match occurs {
                    "?" => "minOccurs='0'",
                    "*" => "minOccurs='0' maxOccurs='unbounded'",
                    "+" => "maxOccurs='unbounded'",
                    "2" => "minOccurs='2' maxOccurs='2'",
                    _ => "",
                };
                format!("<xs:element name='{name}' type='xs:token' {occurs}/>")
            })
            .collect();
        problems(&with_type(&format!(
            "<xs:complexType name='T'><xs:sequence>{particles}</xs:sequence></xs:complexType>"
        )))
    };
    for clear in ["a a", "a b a", "a? b a", "a b? c a", "a2 a", "a* b a*"] {
        assert_eq!(model(clear), Vec::<String>::new(), "{clear}");
    }
    for ambiguous in ["a? a", "a+ a", "a? b? a", "a* b* a", "b a* c? a"] {
        assert_eq!(model(ambiguous).len(), 1, "{ambiguous}");
    }
}

#[test]
fn counts_repeated_names_in_a_sequence() {
    let schema = compile(&with_type(
        "<xs:complexType name='T'><xs:sequence>
        <xs:element name='a' type='xs:token' minOccurs='2' maxOccurs='2'/>
        <xs:element name='a' type='xs:token'/></xs:sequence></xs:complexType>",
    ));
    let root = |count: usize| format!("<R xmlns='urn:ship'>{}</R>", "<a/>".repeat(count));
    assert_eq!(check(&schema, &root(1)), ["R lacks a, a"]);
    assert_eq!(check(&schema, &root(2)), ["R lacks a"]);
    assert_eq!(check(&schema, &root(3)), Vec::<String>::new());
    assert_eq!(check(&schema, &root(4)), ["a is not allowed here"]);
}

#[test]
fn chooses_one_branch() {
    let schema = compile(&with_type(
        "<xs:complexType name='T'><xs:choice>
        <xs:element name='a' type='xs:token' minOccurs='2' maxOccurs='3'/>
        <xs:element name='b' type='xs:token'/></xs:choice></xs:complexType>",
    ));
    for (content, expected) in [
        ("<a/><a/>", &[][..]),
        ("<b/>", &[]),
        ("", &["R lacks one of a, b"]),
        ("<a/>", &["R lacks one of a"]),
        ("<b/><b/>", &["b is not allowed here"]),
        ("<a/><a/><b/>", &["b is not allowed here"]),
    ] {
        let text = format!("<R xmlns='urn:ship'>{content}</R>");
        assert_eq!(check(&schema, &text), expected, "{content}");
    }
}

#[test]
fn a_problem_leaves_only_its_own_elements_undecided() {
    let schema = compile(
        "<xs:element name='R' type='s:T'/>
        <xs:complexType name='T'><xs:sequence>
          <xs:element name='a' type='s:Code'/><xs:element name='b' type='xs:decimal'/>
        </xs:sequence></xs:complexType>
        <xs:simpleType name='Code'><xs:restriction base='xs:token'>
          <xs:maxLength value='3'/></xs:restriction></xs:simpleType>",
    );
    assert_eq!(schema.problems().len(), 1);
    let text = "<R xmlns='urn:ship'><a x='1'/><b>no</b></R>";
    let document = parse(text);
    let outcome = schema.validate(&document);
    assert_accounts(&outcome, &document, text);
    assert_eq!(outcome.undecided_count, 2);
    assert_eq!(outcome.undecided.len(), 1);
    assert_eq!(outcome.violations.len(), 1);
}

#[test]
fn a_type_with_a_problem_causes_no_violations() {
    let schema = compile(&with_type(
        "<xs:complexType name='T'><xs:sequence><xs:any/></xs:sequence></xs:complexType>",
    ));
    let document = parse("<R xmlns='urn:ship' a='1'><b/>text</R>");
    let outcome = schema.validate(&document);
    assert_eq!((outcome.violations.len(), outcome.undecided_count), (0, 3));
    let reasons: Vec<_> = outcome
        .undecided
        .iter()
        .map(|(_, reason)| *reason)
        .collect();
    assert_eq!(reasons, [UndecidedReason::SchemaProblem]);
}

#[test]
fn a_problem_elsewhere_still_prevents_success() {
    let schema = compile("<xs:element name='R' type='xs:token'/><xs:group name='g'/>");
    let document = parse("<R xmlns='urn:ship'/>");
    let outcome = schema.validate(&document);
    assert_eq!((outcome.valid_count, outcome.violations.len()), (1, 0));
    assert!(!outcome.is_valid());
}

#[test]
fn an_unknown_setting_of_a_file_makes_it_undecided() {
    // With this setting, the attribute would need a prefix.
    let main = HEAD.replace('>', " attributeFormDefault='qualified'>")
        + "<xs:element name='R'><xs:complexType><xs:simpleContent>
        <xs:extension base='xs:token'><xs:attribute name='a' type='xs:token'/></xs:extension>
        </xs:simpleContent></xs:complexType></xs:element></xs:schema>";
    let schema = Schema::compile(&files(&[("main.xsd", &main)])).expect("a main file");
    assert_eq!(schema.problems().len(), 1);
    let document = parse("<s:R xmlns:s='urn:ship' s:a='1'/>");
    let outcome = schema.validate(&document);
    assert_eq!((outcome.violations.len(), outcome.undecided_count), (0, 2));
}

#[test]
fn reads_only_files_that_are_given() {
    for (location, message) in [
        ("missing.xsd", "the file missing.xsd is missing"),
        ("../parts.xsd", "which is not a file name, is not supported"),
        (
            "http://127.0.0.1/parts.xsd",
            "which is not a file name, is not supported",
        ),
        ("a\\parts.xsd", "which is not a file name, is not supported"),
        (
            "%2e%2e%2fparts.xsd",
            "which is not a file name, is not supported",
        ),
    ] {
        let content = format!(
            "<xs:import namespace='urn:parts' schemaLocation='{location}'/>
            <xs:element name='R' type='p:Label'/>"
        );
        let found = problems(&content);
        assert!(
            found.len() == 1 && found.iter().all(|it| it.ends_with(message)),
            "{found:?}"
        );
    }
}

#[test]
fn checks_the_files_against_each_other() {
    let main = format!("{HEAD}{SHIP}</xs:schema>");
    let compile = |list: &[(&str, &str)]| match Schema::compile(&files(list)) {
        Ok(schema) => (true, schema.problems().to_vec()),
        Err(problems) => (false, problems),
    };
    let kinds = |list: &[(&str, &str)]| {
        let (usable, problems) = compile(list);
        let kinds: Vec<_> = problems.iter().map(ToString::to_string).collect();
        (usable, kinds.join("\n"))
    };

    let (usable, text) = kinds(&[("ship.xsd", &main), ("parts.xsd", "<broken")]);
    assert!(
        usable && text.contains("parts.xsd:1:") && text.contains("cannot be read"),
        "{text}"
    );

    let other = PARTS.replace("\"urn:parts\"", "\"urn:other\"");
    let (usable, text) = kinds(&[("ship.xsd", &main), ("parts.xsd", &other)]);
    assert!(
        usable && text.contains("parts.xsd has another target namespace"),
        "{text}"
    );

    for list in [
        &[][..],
        &[("ship.xsd", "<broken")],
        &[("ship.xsd", "<Ship/>")],
        &[("a.xsd", PARTS), ("b.xsd", PARTS)],
    ] {
        let (usable, text) = kinds(list);
        assert!(
            !usable && text.contains("not exactly one main schema file"),
            "{text}"
        );
    }
}

#[test]
fn damaged_input_is_handled() {
    let main = format!("{HEAD}{SHIP}</xs:schema>");
    let text = log(&format!(
        "<Name>A</Name><Length unit='m'>1</Length><Sail><p:Area>1</p:Area><p:Set>1</p:Set></Sail>{DEPARTURE}"
    ));
    let schema = ship();
    for place in (0..text.len()).filter(|place| text.is_char_boundary(*place)) {
        for (length, new) in [(1, ""), (1, "x"), (0, "<a/>"), (4, ""), (9, " ")] {
            let end = (place + length).min(text.len());
            let damaged = format!("{}{new}{}", &text[..place], &text[end..]);
            if let Ok(document) = Document::parse(damaged.as_bytes(), &Limits::default()) {
                assert_accounts(&schema.validate(&document), &document, &damaged);
            }
        }
    }
    let document = parse(&text);
    for place in 0..main.len() {
        for (length, new) in [(1, ""), (1, "x"), (7, ""), (20, " ")] {
            let end = (place + length).min(main.len());
            let damaged = format!("{}{new}{}", &main[..place], &main[end..]);
            let list = files(&[("ship.xsd", &damaged), ("parts.xsd", PARTS)]);
            if let Ok(schema) = Schema::compile(&list) {
                assert_accounts(&schema.validate(&document), &document, &damaged);
            }
        }
    }
}

#[test]
fn findings_follow_the_document() {
    let text = log("<Name a='1'/><Length b='1'/><Sail c='1'/><Departure d='1'/>");
    let schema = ship();
    let document = parse(&text);
    let outcome = schema.validate(&document);
    let element = |node: Node<'_, '_>| match node.kind() {
        NodeKind::Attribute => node.parent().map(|it| it.span().start),
        _ => Some(node.span().start),
    };
    let order: Vec<_> = outcome
        .violations
        .iter()
        .map(|it| element(it.node))
        .collect();
    assert!(order.is_sorted(), "{order:?}");
}
