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
pub struct Stages { /* private; accessors xml(), xsd(), schematron() */ }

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

| Accessor | Content |
|---|---|
| `kind` | XML, XSD or Schematron |
| `rule_id` | The package's ID, or a generated one |
| `rule_id_is_generated` | True for the 872 reports without an ID and for XSD findings |
| `severity` | Error, or warning when the package says `warning` |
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
| `source_assertions` | Assertion or report | Total in the profile |
| `assertions_not_executed` | Assertion or report | Equal to the total if the stage did not run, otherwise 0 |
| `checks()` | Check instance | Passed, failed, gap |
| `placements()` | Rule and element | Fired, no match, preempted, undecided, not reached |
| `rules()` | One entry per rule | The same checks and placements for that rule |
| `xsd()` | Element or attribute | Valid, violating, undecided |

`checks().gap` equals the number of gaps with scope `Check`. Profile, stage and
placement gaps are not part of it.

### Provenance

| Accessor | Content |
|---|---|
| `package().release` | ZUGFeRD release, known with evidence, or unknown |
| `package().archive_sha256` | Absent for a folder |
| `package().unused_folders` | Folders with schemas, but without rules |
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

## 6. Stability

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
