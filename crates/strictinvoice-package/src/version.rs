/// A version or date that the package states about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VersionInfo {
    /// All evidence agrees. Each entry says where the value was found.
    Known {
        value: String,
        evidence: Vec<String>,
    },
    /// There is no evidence, or it disagrees. Then these are the values.
    Unknown { candidates: Vec<String> },
}

/// Values with the place where each was found.
#[derive(Debug, Default)]
pub(crate) struct Evidence(Vec<(String, String)>);

impl Evidence {
    pub(crate) fn add(&mut self, value: &str, place: impl Into<String>) {
        self.0.push((value.to_owned(), place.into()));
    }

    pub(crate) fn conclude(self) -> VersionInfo {
        let (mut values, evidence): (Vec<String>, Vec<String>) = self.0.into_iter().unzip();
        values.sort();
        values.dedup();
        match <[String; 1]>::try_from(values) {
            Ok([value]) => VersionInfo::Known { value, evidence },
            Err(candidates) => VersionInfo::Unknown { candidates },
        }
    }
}

/// The versions that directly follow the name of a product, such as `1.09.2` in
/// `Factur-X_1.09.2_BASIC.xsd`. The product is given in lower case.
pub(crate) fn versions_after<'a>(text: &'a str, product: &str) -> Vec<&'a str> {
    let lower = text.to_ascii_lowercase();
    let ends = lower
        .match_indices(product)
        .map(|(at, _)| at + product.len());
    let versions = ends.filter_map(|end| {
        let rest = text[end..].trim_start_matches([' ', '_', '-', ';', ':']);
        (rest.len() < text.len() - end).then(|| version(rest))?
    });
    versions.collect()
}

/// Numbers with points between them at the start of the text.
fn version(text: &str) -> Option<&str> {
    let digits = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    let mut end = digits(text);
    let mut points = 0;
    while end > 0 && text[end..].starts_with('.') {
        let more = digits(&text[end + 1..]);
        if more == 0 {
            break;
        }
        end += 1 + more;
        points += 1;
    }
    let ends_here = !text[end..].starts_with(char::is_alphanumeric);
    (points > 0 && ends_here).then(|| &text[..end])
}

/// The values of all lines `label: value` in the comments before the root
/// element of a file.
pub(crate) fn labelled<'a>(before_root: &'a str, label: &str) -> Vec<&'a str> {
    let comments = before_root.split("<!--").skip(1);
    let comments = comments.filter_map(|text| Some(text.split_once("-->")?.0));
    let lines = comments.flat_map(str::lines);
    let values = lines.filter_map(|line| line.trim().strip_prefix(label)?.strip_prefix(':'));
    let values = values.map(str::trim);
    values.filter(|value| !value.is_empty()).collect()
}
