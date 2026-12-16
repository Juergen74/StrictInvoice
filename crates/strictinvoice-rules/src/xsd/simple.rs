use std::fmt;

/// The built-in types in use. Named types of the schemas only rename them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimpleType {
    Token,
    String,
    Decimal,
    Boolean,
    Base64Binary,
}

impl SimpleType {
    pub(super) fn from_name(local: &str) -> Option<Self> {
        Some(match local {
            "token" => Self::Token,
            "string" => Self::String,
            "decimal" => Self::Decimal,
            "boolean" => Self::Boolean,
            "base64Binary" => Self::Base64Binary,
            _ => return None,
        })
    }

    /// Whether the text is correct for the type. White space around it has no
    /// meaning for the types that can reject a text.
    pub(super) fn accepts(self, text: &str) -> bool {
        match self {
            Self::Token | Self::String => true,
            Self::Decimal => is_decimal(text.trim_matches(is_space)),
            Self::Boolean => {
                matches!(text.trim_matches(is_space), "true" | "false" | "1" | "0")
            }
            Self::Base64Binary => is_base64(text),
        }
    }
}

impl fmt::Display for SimpleType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Token => "xs:token",
            Self::String => "xs:string",
            Self::Decimal => "xs:decimal",
            Self::Boolean => "xs:boolean",
            Self::Base64Binary => "xs:base64Binary",
        })
    }
}

/// White space of XML. Other white space is an ordinary character.
pub(super) fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n')
}

/// A sign, digits, and a point before, between or behind them.
fn is_decimal(text: &str) -> bool {
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let is_digits = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
    is_digits(whole) && is_digits(fraction) && !(whole.is_empty() && fraction.is_empty())
}

/// Groups of four characters, with white space anywhere. The last group can
/// end in one or two `=`, and the bits that are then unused must be zero.
fn is_base64(text: &str) -> bool {
    let mut length = 0_usize;
    let mut padding = 0;
    let mut last = 0;
    for c in text.chars().filter(|c| !is_space(*c)) {
        length += 1;
        let value = match c {
            'A'..='Z' => c as u32 - 'A' as u32,
            'a'..='z' => c as u32 - 'a' as u32 + 26,
            '0'..='9' => c as u32 - '0' as u32 + 52,
            '+' => 62,
            '/' => 63,
            '=' => {
                padding += 1;
                continue;
            }
            _ => return false,
        };
        if padding > 0 {
            return false;
        }
        last = value;
    }
    let unused = match padding {
        0 => 0,
        1 => last & 0b11,
        2 => last & 0b1111,
        _ => return false,
    };
    length.is_multiple_of(4) && unused == 0
}
