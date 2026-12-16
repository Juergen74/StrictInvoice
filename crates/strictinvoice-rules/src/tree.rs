//! What both rule languages need from an XML file.

use strictinvoice_xml::{Node, NodeKind};

/// Size of a rule, schema or code-list file, as in `docs/ARCHITECTURE.md`,
/// section 10. The package loader has the same limit.
pub(crate) const MAX_FILE_BYTES: usize = 16_000_000;

/// The child elements.
pub(crate) fn elements<'a>(node: &Node<'a, 'a>) -> impl Iterator<Item = Node<'a, 'a>> + use<'a> {
    let children = node.children();
    children.filter(|child| child.kind() == NodeKind::Element)
}

/// White space of XML. Other white space is an ordinary character.
pub(crate) fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n')
}

/// Whether text other than white space stands directly in the element.
pub(crate) fn has_text(node: &Node<'_, '_>) -> bool {
    let mut texts = node.children().filter(|it| it.kind() == NodeKind::Text);
    texts.any(|text| !text.string_value().chars().all(is_space))
}

/// The value of an attribute without a namespace.
pub(crate) fn attribute(node: &Node<'_, '_>, local: &str) -> Option<String> {
    let mut attributes = node.attributes();
    let found = attributes.find(|attribute| {
        let name = attribute.name();
        name.is_some_and(|name| name.namespace.is_none() && name.local == local)
    })?;
    Some(found.string_value().into_owned())
}

/// The local names of all attributes that are not in the list.
pub(crate) fn unknown_attributes<'a>(node: &Node<'a, 'a>, known: &[&str]) -> Vec<&'a str> {
    let names = node.attributes().filter_map(|attribute| attribute.name());
    let unknown = names.filter(|name| name.namespace.is_some() || !known.contains(&name.local));
    unknown.map(|name| name.local).collect()
}
