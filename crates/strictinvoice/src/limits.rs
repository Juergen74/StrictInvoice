/// Bounds for loading a package and for validating one invoice. Start from
/// `Limits::default()` and change single values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    pub(crate) package: strictinvoice_package::Limits,
    pub(crate) xml: strictinvoice_xml::Limits,
    pub(crate) steps: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            package: strictinvoice_package::Limits::default(),
            xml: strictinvoice_xml::Limits::default(),
            steps: 500_000_000,
        }
    }
}

impl Limits {
    /// Size of the ZIP file in bytes. The default is 100 million.
    #[must_use]
    pub fn with_max_archive_bytes(mut self, max: u64) -> Self {
        self.package.max_archive_bytes = max;
        self
    }

    /// Size of all files of the package together. The default is 500 million.
    #[must_use]
    pub fn with_max_total_bytes(mut self, max: u64) -> Self {
        self.package.max_total_bytes = max;
        self
    }

    /// Files and folders of the package. The default is 5,000.
    #[must_use]
    pub fn with_max_entries(mut self, max: u64) -> Self {
        self.package.max_entries = max;
        self
    }

    /// Size of an invoice in bytes. The default is 50 million.
    #[must_use]
    pub fn with_max_xml_bytes(mut self, max: usize) -> Self {
        self.xml.max_bytes = max;
        self
    }

    /// Elements, attributes, pieces of text and other parts of an invoice. The
    /// default is 1 million.
    #[must_use]
    pub fn with_max_xml_nodes(mut self, max: usize) -> Self {
        self.xml.max_nodes = max;
        self
    }

    /// Work for the rules on one invoice. A step is about one node, one item or
    /// one byte of text. The default is 500 million.
    #[must_use]
    pub fn with_max_steps(mut self, max: u64) -> Self {
        self.steps = max;
        self
    }
}
