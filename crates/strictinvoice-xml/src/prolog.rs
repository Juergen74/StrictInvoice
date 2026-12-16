//! Encoding and XML declaration. The parser behind this crate takes text only,
//! and neither checks the declaration nor accepts every correct one.

use crate::Unsupported;

pub(crate) enum PrologError {
    Malformed(&'static str, usize),
    Unsupported(Unsupported, usize),
}

/// Returns the offset behind the byte order mark and the XML declaration.
pub(crate) fn read(input: &[u8]) -> Result<usize, PrologError> {
    let unsupported = |name: &str| {
        Err(PrologError::Unsupported(
            Unsupported::Encoding(name.into()),
            0,
        ))
    };
    match input {
        [0xFF, 0xFE, ..] | [0xFE, 0xFF, ..] | [0, ..] | [_, 0, ..] => {
            return unsupported("UTF-16 or UTF-32");
        }
        // "<?xm" in EBCDIC.
        [0x4C, 0x6F, 0xA7, 0x94, ..] => return unsupported("EBCDIC"),
        _ => {}
    }
    let mut reader = Reader { input, at: 0 };
    reader.skip(b"\xEF\xBB\xBF");
    let start = reader.at;
    // Another name, such as `xml-stylesheet`, is a processing instruction.
    if reader.skip(b"<?xml") && reader.spaces() {
        declaration(&mut reader)?;
    } else {
        reader.at = start;
    }
    // The parser would accept these once more.
    let at = reader.at;
    if reader.skip(b"\xEF\xBB\xBF") || reader.skip(b"<?xml ") {
        let message = "a second byte order mark or XML declaration";
        return Err(PrologError::Malformed(message, at));
    }
    Ok(at)
}

/// Reads the rest of the declaration, behind `<?xml` and white space.
fn declaration(reader: &mut Reader<'_>) -> Result<(), PrologError> {
    let at = reader.at;
    let version = reader
        .value(b"version")?
        .ok_or(PrologError::Malformed("the XML version is missing", at))?;
    if version != "1.0" {
        let minor = version.strip_prefix("1.").unwrap_or_default();
        if minor.is_empty() || !minor.bytes().all(|b| b.is_ascii_digit()) {
            return Err(PrologError::Malformed("invalid XML version", at));
        }
        let version = Unsupported::Version(version.into());
        return Err(PrologError::Unsupported(version, at));
    }

    let mut spaces = reader.spaces();
    let at = reader.at;
    if let Some(name) = spaces
        .then(|| reader.value(b"encoding"))
        .transpose()?
        .flatten()
    {
        let valid = name.starts_with(|c: char| c.is_ascii_alphabetic())
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
        if !valid {
            return Err(PrologError::Malformed("invalid encoding name", at));
        }
        // The second spelling is common, and the bytes are checked anyway.
        if !["UTF-8", "UTF8"]
            .iter()
            .any(|utf8| name.eq_ignore_ascii_case(utf8))
        {
            let encoding = Unsupported::Encoding(name.into());
            return Err(PrologError::Unsupported(encoding, at));
        }
        spaces = reader.spaces();
    }

    let at = reader.at;
    if let Some(value) = spaces
        .then(|| reader.value(b"standalone"))
        .transpose()?
        .flatten()
    {
        if value != "yes" && value != "no" {
            return Err(PrologError::Malformed("standalone must be yes or no", at));
        }
        reader.spaces();
    }
    if !reader.skip(b"?>") {
        let message = "invalid XML declaration";
        return Err(PrologError::Malformed(message, reader.at));
    }
    Ok(())
}

struct Reader<'a> {
    input: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn skip(&mut self, expected: &[u8]) -> bool {
        let found = self.input[self.at..].starts_with(expected);
        if found {
            self.at += expected.len();
        }
        found
    }

    fn spaces(&mut self) -> bool {
        let start = self.at;
        while matches!(self.input.get(self.at), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.at += 1;
        }
        self.at > start
    }

    /// Reads `name = "value"` if the name comes next.
    fn value(&mut self, name: &[u8]) -> Result<Option<&'a str>, PrologError> {
        if !self.skip(name) {
            return Ok(None);
        }
        self.spaces();
        let equals = self.skip(b"=");
        self.spaces();
        let start = self.at + 1;
        let value = match self.input.get(self.at) {
            Some(quote @ (b'"' | b'\'')) if equals => self.input[start..]
                .iter()
                .position(|b| b == quote)
                .and_then(|length| std::str::from_utf8(&self.input[start..start + length]).ok()),
            _ => None,
        };
        let value = value.ok_or(PrologError::Malformed("invalid XML declaration", self.at))?;
        self.at = start + value.len() + 1;
        Ok(Some(value))
    }
}
