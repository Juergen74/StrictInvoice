# StrictInvoice public API design

**Status:** implemented with M8 on 2026-12-16. The signatures are shortened; the
documentation in the code is complete.
Only the crate `strictinvoice` is public. No inner or external type appears here.

## 1. Ordinary use

```rust
let validator = StrictInvoice::load_package("ZUGFeRD_2.5.2_DE.zip")?;
let report = validator.validate(xml.as_bytes(), &ProfileId::EN16931)?;

match report.status() {
    ValidationStatus::Valid => {}
    ValidationStatus::Invalid => {}     // failures(); gaps() may also be filled
    ValidationStatus::Incomplete => {}  // gaps() says why
}
```

## 2. Profiles

`ProfileId` replaces the earlier `Profile` enum. An enum would need a source
change for each new profile.

```rust
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProfileId(/* private */);

impl ProfileId {
    pub const MINIMUM: ProfileId;
    pub const BASIC_WL: ProfileId;
    pub const BASIC: ProfileId;
    pub const EN16931: ProfileId;
    pub const EXTENDED: ProfileId;

    pub fn new(identifier: impl Into<String>) -> Result<Self, InvalidProfileId>;
    pub fn as_str(&self) -> &str;
}
```

- The value is the **guideline identifier** that the invoice itself carries.
- Constants are only convenient names. They do not mean that the loaded package
  has that profile.
- There is no list of known profiles inside the validator.

| Constant | Identifier |
|---|---|
| `MINIMUM` | `urn:factur-x.eu:1p0:minimum` |
| `BASIC_WL` | `urn:factur-x.eu:1p0:basicwl` |
| `BASIC` | `urn:cen.eu:en16931:2017#compliant#urn:factur-x.eu:1p0:basic` |
| `EN16931` | `urn:cen.eu:en16931:2017` |
| `EXTENDED` | `urn:cen.eu:en16931:2017#conformant#urn:factur-x.eu:1p0:extended` |

Every profile except EN 16931 also accepts a `zugferd.de:2p0` form. The package
lists both, so both find the same `ProfileInfo`. The first one listed is the
canonical ID, and the others are aliases.

```rust
impl StrictInvoice {
    pub fn profiles(&self) -> &[ProfileInfo];
    pub fn profile(&self, id: &ProfileId) -> Option<&ProfileInfo>;
}

pub struct ProfileInfo { /* private */ }

impl ProfileInfo {
    pub fn id(&self) -> &ProfileId;
    pub fn aliases(&self) -> &[ProfileId];
    pub fn is_identified(&self) -> bool;         // the IDs come from the rules
    pub fn title(&self) -> Option<&str>;         // as written in the package
    pub fn availability(&self) -> Availability;
    pub fn problems(&self) -> &[ProfileProblem]; // empty only for Ready
    pub fn provenance(&self) -> &ProfileProvenance;
}

#[non_exhaustive]
pub enum Availability { Ready, Partial, Unavailable }
```

A `ProfileProblem` is a compilation problem of the package. It gives the kind, a
message that names the feature, file, position, and up to 200 characters of the
line. It is not a gap. A gap with the reason `Unsupported` can refer to it.
`availability()` is derived from the problems and the compiled files, so they
cannot disagree.

- `Unavailable` means that the rules or the schema could not be compiled at all.
  It also holds for a profile with more than one Schematron file, because it is
  not known which one applies, and for one with too many assertions. In the last
  case nothing is compiled, so its ID is the path of its folder.
- `profile()` gives `None` for an ID that two profiles claim. `profiles()` still
  shows both.
- An ID in the package that is empty, or has control characters or outer white
  space, is a problem of the profile.

## 3. Loading

```rust
impl StrictInvoice {
    pub fn load_package(path: impl AsRef<Path>) -> Result<Self, LoadError>;
    pub fn load_package_bytes(zip: &[u8]) -> Result<Self, LoadError>;
    pub fn load_package_with_limits(path: impl AsRef<Path>, limits: Limits) -> Result<Self, LoadError>;
    pub fn load_package_bytes_with_limits(zip: &[u8], limits: Limits) -> Result<Self, LoadError>;
    pub fn package(&self) -> &PackageProvenance;
}
```

- `load_package` accepts a ZIP or an extracted folder.
- `StrictInvoice` is immutable, `Send + Sync`, and cheap to clone.
- `LoadError` covers I/O, not a ZIP, unsafe archive, load limit, and no usable
  resources. **An unsupported construct is not a `LoadError`**: it makes one
  profile `Partial`.

## 4. Validation

```rust
pub fn validate(&self, xml: &[u8], profile: &ProfileId) -> Result<ValidationReport, ValidateError>;
```

| Situation | Outcome |
|---|---|
| The package has no such profile | `ValidateError::UnknownProfile`, with the available IDs |
| Two profiles claim the same ID | `ValidateError::AmbiguousProfile` |
| The profile is `Unavailable` | `ValidateError::ProfileUnavailable`, with the reason |
| XML is not well-formed | `Ok`, status `Invalid` |
| XML has a DTD, an unsupported encoding, version or construct, or reaches a limit | `Ok`, status `Incomplete`: StrictInvoice refuses to read it, which proves nothing about the invoice |
| Anything else | `Ok` with a report |

The caller selects the profile. The invoice's own identifier is checked by the
package's rules and is never used to switch profile. A KoSIT configuration is
the one exception, because selecting by the invoice is what KoSIT itself does;
it has its own method (section 7).

## 5. Report

```rust
impl ValidationReport {
    pub fn status(&self) -> ValidationStatus;     // Valid, Invalid, Incomplete
    pub fn is_complete(&self) -> bool;            // independent of status
    pub fn failures(&self) -> &[Finding];         // error level
    pub fn warnings(&self) -> &[Finding];
    pub fn gaps(&self) -> &[Gap];
    pub fn stages(&self) -> &Stages;
    pub fn accounting(&self) -> &Accounting;
    pub fn provenance(&self) -> &Provenance;
}
```

Status and completeness are derived from the other fields, so they cannot
contradict them. An invoice with schema violations has status `Invalid`,
`is_complete()` false, and a Schematron stage marked as not executed.

```rust
pub struct Stages { /* private; accessors xml(), xsd(), schematron() */ }

#[non_exhaustive]
pub enum StageOutcome {
    Succeeded,
    Failed,                       // ran to the end and found failures
    Incomplete,                   // ran, with gaps; may also have failures
    NotExecuted(NotExecutedReason),
}

#[non_exhaustive]
pub enum NotExecutedReason {
    XmlNotParsed, XsdFailed, XsdIncomplete,
    // Only for a KoSIT configuration (section 7):
    NoScenario, OtherScenario, ScenarioUndecided, ScenarioUnsupported,
}
```

### Finding

| Accessor | Content |
|---|---|
| `kind` | XML, XSD or Schematron; `Scenario` for a KoSIT selection that fails |
| `rule_id` | The package's ID, or a generated one |
| `rule_id_is_generated` | True for the 872 reports without an ID and for XSD findings |
| `severity` | The effective level: error, warning or information, after the overrides of a KoSIT scenario |
| `original_severity` | The level in the rule file. It differs from `severity` only where a KoSIT scenario overrides it |
| `message` | Text from the package, or StrictInvoice's own for XML and XSD |
| `location` | Byte span, line, column, and node path with namespaces |
| `source` | File, position, and original expression or schema component |

The node path is an XPath such as `/Q{urn:a}Invoice[1]/Q{urn:a}Line[2]/@unit`.
XML and XSD findings have fixed IDs such as `SI-XML-NOT-WELL-FORMED` and
`SI-XSD-UNEXPECTED-ELEMENT`.

A generated rule ID is `SI-` and a 64-bit hash of the context and test text, so
reordering the file does not change it. It is different for each of the 872
reports within its profile. The only known `flag` value is `warning`. Any other
value is a profile problem, and its findings count as errors.

### Gap

A gap says **where** an answer is missing and **why**. The two are separate.

```rust
impl Gap {
    pub fn scope(&self) -> &GapScope;
    pub fn reason(&self) -> &GapReason;
}

#[non_exhaustive]
pub enum GapScope {
    Profile,                   // at most one; the profile is Partial
    Stage(Stage),              // at most one per stage
    Placement(PlacementRef),   // pattern, rule where it stopped, element
    Check(CheckRef, Location), // rule, assertion, element
    XsdNode(Location),         // element or attribute the XSD could not decide
}

#[non_exhaustive]
pub enum GapReason {
    ProfilePartial,
    NotExecuted(NotExecutedReason),
    Unsupported(UnsupportedFeature),   // name, and the ProfileProblem if known
    MissingResource(String),           // name of the code list
    DynamicError(DynamicError),        // code and message
    LimitReached(&'static str),        // names the limit
    Internal(String),
}
```

The categories are defined in [ARCHITECTURE.md](ARCHITECTURE.md), section 8.
Programs must not add up gaps of different scopes.

### Accounting

Schematron numbers. Each group has its own unit.

| Accessor | Unit | Content |
|---|---|---|
| `source_assertions` | Assertion or report | Total in all rule files of the profile |
| `assertions_not_executed` | Assertion or report | Those of the rule files that did not run: the total if the stage did not run |
| `checks()` | Check instance | Passed, failed, gap |
| `placements()` | Rule and element | Fired, no match, preempted, undecided, not reached |
| `rules()` | One entry per rule | The same checks and placements for that rule; by rule file, then in file order. `rule().rule_file()` names the file |
| `xsd()` | Element or attribute | Valid, violating, undecided |

`checks().gap` equals the number of gaps with scope `Check`. Profile, stage and
placement gaps are not part of it.

### Provenance

| Accessor | Content |
|---|---|
| `package().release` | ZUGFeRD release, known with evidence, or unknown |
| `package().archive_sha256` | Absent for a folder |
| `package().unused_folders` | Folders with schemas, but without rules |
| `package().kosit()` | For a KoSIT configuration: name, version, archive and file-set SHA-256 of the configuration and of both releases (section 7) |
| `profile().schema_version` | Factur-X version, known with evidence, or unknown |
| `profile().release_date`, `effective_date` | When the package states them |
| `profile().resource_set_sha256` | Always present |
| `profile().resources` | Path, role and SHA-256 of each file of the profile |
| `engine_version` | Version of StrictInvoice |

```rust
#[non_exhaustive]
pub enum VersionInfo {
    #[non_exhaustive]
    Known { value: String, evidence: Vec<String> },
    #[non_exhaustive]
    Unknown { candidates: Vec<String> },
}
```

## 7. KoSIT configurations

Added in M16 and up for review in that milestone. Nothing above changes for a
ZUGFeRD or Factur-X package.

```rust
impl StrictInvoice {
    pub fn load_kosit(
        configuration: impl AsRef<Path>,
        cen: impl AsRef<Path>,
        xrechnung: impl AsRef<Path>,
    ) -> Result<Self, LoadError>;
    pub fn load_kosit_with_limits(/* the same */, limits: Limits) -> Result<Self, LoadError>;
    pub fn validate_scenario(&self, xml: &[u8]) -> Result<ValidationReport, ValidateError>;
}

impl ValidationReport {
    pub fn scenario(&self) -> Option<&ScenarioSelection>;
}

impl ScenarioSelection {
    pub fn matched(&self) -> &[String];                // names of the true matches
    pub fn errors(&self) -> &[(String, String)];      // match with a dynamic error
    pub fn undecided(&self) -> &[(String, String)];   // match without an answer
    pub fn selected(&self) -> Option<&str>;
}

impl PackageProvenance {
    pub fn kosit(&self) -> Option<&KositProvenance>;
}

impl KositProvenance {
    pub fn configuration(&self) -> &SourceProvenance;  // version: the date, 2026-08-31
    pub fn cen(&self) -> &SourceProvenance;            // 1.3.16
    pub fn xrechnung(&self) -> &SourceProvenance;      // 2.6.0
    pub fn xrechnung_specification(&self) -> &VersionInfo; // 3.0.2
}

impl SourceProvenance {
    pub fn name(&self) -> Option<&str>;
    pub fn version(&self) -> &VersionInfo;
    pub fn archive_sha256(&self) -> Option<&str>;
    pub fn files_sha256(&self) -> &str;   // the same for a ZIP file and its folder
}
```

Further additions: `Finding::original_severity` and `CheckRef::original_severity`,
`RuleRef::rule_file`, `Stage::Scenario`, `FindingKind::Scenario`, the four
reasons above, `LoadErrorKind::KositMismatch` and `ValidateError::NoScenarios`.

**Loading.** Each of the three is a ZIP file or an extracted folder, read with
the same checks and limits as a package. The configuration is a value of its
own; it is never mixed with a package. Loading is refused with
`KositMismatch`:

- without exactly one `scenarios.xml` of the KoSIT namespace;
- if the CEN or the XRechnung release, or the XRechnung specification, is not
  exactly the version that the configuration's descriptions name, or its
  version is not known. The release states its version in its names, in a
  comment before the root element or in the rule file's title;
- if a Schematron step has no rule file of the same name in the releases, or
  more than one;
- if the step's compiled XSLT differs from that rule file in any rule: their
  number and order, each rule's pattern (patterns are numbered by their first
  rule, since the two forms name them differently), its effective context
  after the parameters of an abstract pattern, and its checks in order, each
  with `assert` or `report`, ID, flag and test. White space is collapsed and
  nothing else is normalised. The XSLT is read as XML data and never run; it
  must have SchXslt's form, in which each rule is a template with a fired and
  a suppressed branch and every check stands in a rule, or the load is
  refused. Rule and global `let` values and the XSLT functions are not
  compared.

**Profiles.** Each scenario whose schema is for CII invoices becomes a
profile: its ID is the only string in its match (the guideline ID), its title
the scenario's name, its schema the configuration's, and its rule files those
of the releases, in the order of the steps. A scenario's custom levels apply
by ID to every rule file, as in KoSIT. An unknown element in a scenario, an
unknown level, or another acceptance than the report's
(`/rep:report/rep:assessment[1]/rep:accept[1]`) is a profile problem. The other
scenarios, such as those for UBL, are no profiles but are still tried.

**Rule files.** A profile holds a list of rule files. Each runs on its own, as
a separate transform does in KoSIT: no pattern of one pre-empts a rule of
another. They run in order and share the step limit of the invoice. Each rule
of the accounting names its file. A path starts with `cen/`, `xrechnung/` or
`configuration/` for the source it is from.

**Selection.** `validate_scenario` tries every scenario's match in order, with
the document node as the context, and selects one only if it is the only true
one (claim K1). A match with a dynamic error is not true. Then:

| Situation | Outcome |
|---|---|
| Exactly one match, a CII scenario | Its profile runs: schema, then each rule file |
| No match | `Invalid`, `SI-KOSIT-NO-SCENARIO`; schema and rules not executed |
| Two or more matches | `Invalid`, `SI-KOSIT-SEVERAL-SCENARIOS` |
| A match has no answer (limit, unsupported construct) | `Incomplete`, a gap of `Stage::Scenario` |
| The selected scenario is not for CII | `Incomplete`, a gap that names the scenario |
| XML is not well-formed | `Invalid` as for a package; `scenario()` is `None` |

Without a selected scenario, the report's profile is the configuration's
fallback with the ID `no scenario`, which has no schema and no rules, as in
KoSIT. `validate(xml, id)` works on a KoSIT value too: it selects in the same
way, and if the invoice selects another scenario than `id`, the invoice is
`Invalid` with `SI-KOSIT-OTHER-SCENARIO`.

**Valid is KoSIT's acceptance.** A finding is a failure if its effective level
is error, so an invoice is `Valid` exactly when KoSIT would accept it and every
check has an answer. A lowered error is a warning or information that shows
both levels. An unsupported or unexecuted check never gives `Valid`.

## 8. Stability

**Decision: every public struct has private fields and read-only accessors.**

| Aspect | Public fields with `#[non_exhaustive]` | Private fields with accessors |
|---|---|---|
| Add information later | Yes | Yes |
| Change how it is stored | No, the type is fixed | Yes |
| Compute a value on request | No | Yes |
| Keep related values consistent | No, a caller can change its own copy | Yes |
| Cost | None | Short accessor methods |

Consistency decides it. Status, completeness, availability and the accounting
totals depend on other values, and a caller must not be able to hold a report
that contradicts itself. Pattern matching on struct fields is lost, which
matters little for output types.

This differs from StrictPDF 1.0, whose report structs have public fields with
`#[non_exhaustive]`. It does not need to change for this.

To keep it simple:

- Accessors return references, slices or small copied values. There are no
  getter traits, builders or setters on output types.
- Enums stay public and `#[non_exhaustive]`, so callers can match on them. Data
  that may grow sits in a struct with accessors, not in named variant fields.
  `VersionInfo` variants are marked `#[non_exhaustive]` as well.
- `Limits` is an input. It also has private fields: start from
  `Limits::default()` and change one value with a method such as
  `with_max_xml_bytes(n)`.

Further rules:

- `Display` text may change. Programs use types, IDs and reasons.
- Order of findings is fixed: stage, then document order, then rule order. Gaps of
  the profile and the stages come before gaps of single elements.
