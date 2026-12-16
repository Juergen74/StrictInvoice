# StrictInvoice public API design

**Status:** proposal of 2026-12-16. Illustrative signatures, not existing code.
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

#[non_exhaustive]
pub struct ProfileInfo {
    pub id: ProfileId,
    pub aliases: Vec<ProfileId>,
    pub title: Option<String>,        // as written in the package
    pub availability: Availability,
    pub problems: Vec<ProfileProblem>,
    pub provenance: ProfileProvenance,
}

#[non_exhaustive]
pub enum Availability { Ready, Partial, Unavailable }
```

A `ProfileProblem` names the feature, file, line and original text.

## 3. Loading

```rust
impl StrictInvoice {
    pub fn load_package(path: impl AsRef<Path>) -> Result<Self, LoadError>;
    pub fn load_package_bytes(zip: &[u8]) -> Result<Self, LoadError>;
    pub fn load_package_with_limits(path: impl AsRef<Path>, limits: Limits) -> Result<Self, LoadError>;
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
| XML has a DTD, an unsupported encoding, or reaches a limit | `Ok`, status `Incomplete`: StrictInvoice refuses to read it, which proves nothing about the invoice |
| Anything else | `Ok` with a report |

The caller selects the profile. The invoice's own identifier is checked by the
package's rules and is never used to switch profile.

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
pub struct Stages { pub xml: StageOutcome, pub xsd: StageOutcome, pub schematron: StageOutcome }

#[non_exhaustive]
pub enum StageOutcome {
    Succeeded,
    Failed,                       // ran to the end and found failures
    Incomplete,                   // ran, with gaps; may also have failures
    NotExecuted(NotExecutedReason),
}

#[non_exhaustive]
pub enum NotExecutedReason { XmlNotParsed, XsdFailed, XsdIncomplete }
```

### Finding

| Field | Content |
|---|---|
| `kind` | XML, XSD or Schematron |
| `rule_id` | The package's ID, or a generated one |
| `rule_id_is_generated` | True for the 872 reports without an ID and for XSD findings |
| `severity` | Error, or warning when the package says `warning` |
| `message` | Text from the package, or StrictInvoice's own for XML and XSD |
| `location` | Byte span, line, column, and node path with namespaces |
| `source` | File, line, and original expression or schema component |

A generated rule ID is built from the context and test text, so reordering the
file does not change it. An unknown `flag` value is treated as an error and
noted as a profile problem.

### Gap

```rust
#[non_exhaustive]
pub enum GapReason {
    ProfilePartial,
    StageNotExecuted(NotExecutedReason),
    UnsupportedXml { feature: String },
    UnsupportedXPath { feature: String },
    UnsupportedSchematron { feature: String },
    UnsupportedXsd { feature: String },
    MissingResource { name: String },
    DynamicError { code: String, detail: String },
    UndecidedPlacement,
    LimitReached { limit: LimitKind },
    Internal { detail: String },
}
```

### Accounting

| Field | Content |
|---|---|
| `assertions_in_source` | Assertions and reports in the profile |
| `passed`, `failed`, `gaps` | Check instances |
| `rules_fired`, `rules_not_matched`, `rules_shadowed` | Rule counts |
| `undecided_placements` | Nodes without a reliable rule |
| `assertions_not_executed` | Filled when the stage did not run |

`rules()` gives the same numbers for each rule. Definitions and invariants are
in [ARCHITECTURE.md](ARCHITECTURE.md), section 8.

### Provenance

| Field | Content |
|---|---|
| `package_release` | ZUGFeRD release, known with evidence, or unknown |
| `schema_version` | Factur-X version, known with evidence, or unknown |
| `release_date`, `effective_date` | When the package states them |
| `archive_sha256` | Absent for a folder |
| `resource_set_sha256` | Always present |
| `resources` | Path, role and SHA-256 of each file used by the profile |
| `engine_version` | Version of StrictInvoice |

```rust
#[non_exhaustive]
pub enum VersionInfo {
    Known { value: String, evidence: Vec<String> },
    Unknown { candidates: Vec<String> },
}
```

## 6. Stability

- Public enums are non-exhaustive, and report structs cannot be built outside.
- `Display` text may change. Programs use types, IDs and reasons.
- Order of findings is fixed: stage, then document order, then rule order.
