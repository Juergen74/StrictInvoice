//! One linear pass over the markup before the parser runs.
//!
//! The parser does not limit nesting. Its work grows with the square of the
//! attributes of an element, and its memory with the namespace declarations in
//! scope of each element that adds one. This pass bounds all three.
//!
//! It does not decide whether the markup is well-formed. Where it cannot go on,
//! it stops, because the parser fails at the same place. The exceptions are a
//! few namespace errors that the parser accepts, reported as `defect`.

use crate::{LimitKind, Limits};

#[derive(Default)]
pub(crate) struct Scan {
    /// Start of a document type declaration.
    pub(crate) dtd: Option<usize>,
    /// First error that the parser does not report.
    pub(crate) defect: Option<(&'static str, usize)>,
    /// First correct name that the parser misunderstands. It may then report an
    /// error that is not there.
    pub(crate) misread_name: Option<(&'static str, usize)>,
    /// First correct text that the parser accepts but reads wrongly.
    pub(crate) misread_text: Option<(&'static str, usize)>,
}

pub(crate) fn scan(text: &str, limits: &Limits) -> Result<Scan, (LimitKind, usize)> {
    let mut scanner = Scanner {
        text,
        limits,
        result: Scan::default(),
        nodes: 0,
        open: Vec::new(),
        namespaces: 0,
    };
    let mut at = 0;
    while at < text.len() {
        match scanner.next(at)? {
            Some(end) => at = end,
            None => break,
        }
    }
    Ok(scanner.result)
}

struct Scanner<'a> {
    text: &'a str,
    limits: &'a Limits,
    result: Scan,
    nodes: usize,
    /// Number of namespace declarations of each open element.
    open: Vec<usize>,
    /// Sum of `open`.
    namespaces: usize,
}

impl Scanner<'_> {
    /// Reads the piece at `at` and returns its end, or `None` to stop.
    fn next(&mut self, at: usize) -> Result<Option<usize>, (LimitKind, usize)> {
        let rest = &self.text[at..];
        if let Some(name) = rest.strip_prefix("</") {
            if name.starts_with(':') {
                self.defect("a name starts with a colon", at);
            }
            let Some(namespaces) = self.open.pop() else {
                return Ok(None);
            };
            self.namespaces -= namespaces;
            return Ok(self.end_of(">", at + 2));
        }
        self.count(at)?;
        if rest.starts_with("<!--") {
            Ok(self.end_of("-->", at + 4))
        } else if rest.starts_with("<![CDATA[") {
            Ok(self.end_of("]]>", at + 9))
        } else if rest.starts_with("<?") {
            Ok(self.end_of("?>", at + 2))
        } else if rest.starts_with("<!") {
            if rest.starts_with("<!DOCTYPE") {
                self.result.dtd = Some(at);
            }
            Ok(None)
        } else if rest.starts_with('<') {
            self.start_tag(at)
        } else {
            let text = &rest[..rest.find('<').unwrap_or(rest.len())];
            if self.result.misread_text.is_none() && text.contains('&') {
                let mut returns = text.match_indices('\r');
                let bare = returns.find(|(cr, _)| !text[cr + 1..].starts_with('\n'));
                // The parser keeps such a CR instead of turning it into LF.
                let message = "a single CR in text with a reference";
                self.result.misread_text = bare.map(|(cr, _)| (message, at + cr));
            }
            Ok(Some(at + text.len()))
        }
    }

    fn start_tag(&mut self, at: usize) -> Result<Option<usize>, (LimitKind, usize)> {
        if self.open.len() >= self.limits.max_depth {
            return Err((LimitKind::Depth, at));
        }
        let bytes = self.text.as_bytes();
        let find = |from: usize, wanted: &[u8]| {
            let found = bytes[from..].iter().position(|b| wanted.contains(b));
            found.map(|length| from + length)
        };
        if bytes[at + 1..].starts_with(b":") {
            self.defect("a name starts with a colon", at);
        }
        // The parser knows the prefix `xml` on attributes only.
        if bytes[at + 1..].starts_with(b"xml:") {
            let message = "an element with the prefix xml";
            self.result.misread_name.get_or_insert((message, at));
        }
        let mut attributes = 0;
        let mut own_namespaces = 0;
        let mut from = at + 1;
        loop {
            let Some(next) = find(from, b"<>\"'") else {
                return Ok(None);
            };
            let quote = match bytes[next] {
                b'<' => return Ok(None),
                b'>' => {
                    if bytes[from..next].ends_with(b"/") {
                        self.namespaces -= own_namespaces;
                    } else {
                        self.open.push(own_namespaces);
                    }
                    return Ok(Some(next + 1));
                }
                quote => quote,
            };
            let Some(end) = find(next + 1, &[quote, b'<']).filter(|end| bytes[*end] == quote)
            else {
                return Ok(None);
            };
            self.count(next)?;
            attributes += 1;
            if attributes > self.limits.max_attributes {
                return Err((LimitKind::Attributes, next));
            }
            let name = self.text[from..next]
                .trim_end()
                .trim_end_matches('=')
                .trim_end()
                .rsplit([' ', '\t', '\r', '\n'])
                .next()
                .unwrap_or_default();
            if name.starts_with(':') {
                self.defect("a name starts with a colon", next);
            }
            let prefix = name.strip_prefix("xmlns:");
            // The parser takes `p:xmlns` for a declaration as well.
            let mistaken = name.ends_with(":xmlns") && prefix.is_none();
            if mistaken {
                let message = "an attribute named xmlns with a prefix";
                self.result.misread_name.get_or_insert((message, next));
            }
            if prefix.is_some() || name == "xmlns" || mistaken {
                own_namespaces += 1;
                self.namespaces += 1;
                if self.namespaces > self.limits.max_namespaces {
                    return Err((LimitKind::Namespaces, next));
                }
            }
            if prefix.is_some() && end == next + 1 {
                self.defect("a namespace prefix is declared without a name", next);
            }
            if prefix == Some("xmlns") {
                self.defect("the prefix xmlns must not be declared", next);
            }
            from = end + 1;
        }
    }

    fn count(&mut self, at: usize) -> Result<(), (LimitKind, usize)> {
        self.nodes += 1;
        if self.nodes > self.limits.max_nodes {
            return Err((LimitKind::Nodes, at));
        }
        Ok(())
    }

    fn defect(&mut self, message: &'static str, at: usize) {
        self.result.defect.get_or_insert((message, at));
    }

    fn end_of(&self, end: &str, from: usize) -> Option<usize> {
        let length = self.text.get(from..)?.find(end)?;
        Some(from + length + end.len())
    }
}
