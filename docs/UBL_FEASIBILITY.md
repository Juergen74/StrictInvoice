# UBL feasibility and architecture assessment (M18)

This is an assessment only. No production code, public API, dependency,
baseline or oracle result was changed for it. All tests ran in scratch
programs outside the repository, against the unchanged crates. No official
schema, Schematron file, code list or invoice example is part of this
document or of the repository; the files were read from local folders whose
provenance is recorded in section 2.

Every finding carries one label:

| Label | Meaning |
|---|---|
| **Verified** | Measured with the unchanged StrictInvoice crates, Xerces, Saxon or KoSIT on the official files, or checked byte by byte |
| **Observed** | Seen in the files or in a run, but not checked completely or by a second method |
| **Estimated** | A judgement from the measurements and from the size of comparable work in M1 to M17 |
| **Unknown** | Not determined; section 9 lists what would determine it |

## 1. Executive summary

- **UBL is not needed for the existing work to be complete.** InvoiceTool
  contains no reference to UBL (Verified: no match for the word in its sources
  and documents). Factur-X and ZUGFeRD embed CII; the local FeRD package holds
  no UBL schema (Verified for the package; Observed for the specification,
  from secondary sources).
- **The facade already selects UBL scenarios and reports them honestly.** All
  39 UBL invoices tried (the 38 of the XRechnung test suite and one CEN credit
  note) give `Incomplete` with a scenario gap naming the UBL scenario
  (Verified). Nothing about UBL can produce a false `Valid` today.
- **The schema side is the large gap.** The OASIS UBL 2.1 Invoice schema is
  refused as published (16 problems). After four neutral adaptations in a
  scratch copy, it still has about 3,160 unsupported constructs, and none of
  67 official UBL examples is decided; Xerces finds all 67 valid (Verified).
  UBL needs global element references, extensions of complex types,
  `xsd:include`, relative schema locations and a lax wildcard. The wildcard
  makes the XML Signature and XAdES schemas reachable.
- **The rules side is close.** The CEN EN 16931 UBL rules 1.3.16 compile with
  838 of 979 checks. The 104 rules fire on exactly the same elements as in
  KoSIT for all 53 invoices that KoSIT accepts as EN 16931 or XRechnung UBL
  (5,141 pairs of rule and invoice, Verified). Almost all of the
  141 missing checks need one feature: the union operator `|` inside an
  expression. The XRechnung UBL rules 2.6.0 compile with 17 problems, which on
  the test suite leave 26 of 77 checks undecided.
- **Peppol is a separate rule family.** It adds 165 checks of its own and
  needs further XPath features (`castable`, `to`, `reverse`, …). It also has
  its own CII rules. It is not covered by XRechnung UBL and stays out of a
  first UBL scope.
- **Effort.** XRechnung UBL with its CEN rules, done to the M12 to M17
  standard, is about four milestones of M14 to M17 size; with Peppol, about six
  (Estimated, section 7).
- **Recommendation: C, later and optional.** If a real need appears, do it in
  the shape of B: XRechnung UBL only, Invoice and CreditNote, Peppol excluded.
  The first milestone would be the XSD features (section 10).

## 2. Resource inventory

All downloads are in the scratch folder
`/private/tmp/claude-501/s/855378003892/scratchpad/m18/dl`, extracted next to
it in `x/`. The KoSIT files are those used since M11, listed in
`provenance.tsv` next to `STRICTINVOICE_CEN_CII`. Nothing was added to the
repository.

### 2.1 Archives

| Resource | Version, date | URL | Bytes | SHA-256 |
|---|---|---|---|---|
| OASIS UBL 2.1 | OS, 2013-11-04 | https://docs.oasis-open.org/ubl/os-UBL-2.1/UBL-2.1.zip | 57,926,016 | `60b80d76394a8a2add90723ecb8e0e2e9d826775de9749df37a72d60703f86ed` |
| CEN EN 16931 UBL rules | 1.3.16 | https://github.com/ConnectingEurope/eInvoicing-EN16931/releases/download/validation-1.3.16/en16931-ubl-1.3.16.zip | 2,650,024 | `bafada015efbc5248bf5e05ad2191e1d9833ef96e9dd5f4bce420a747342da85` |
| Peppol BIS Billing 3.0 sources | tag 3.0.22, published 2026-11-04 | https://codeload.github.com/OpenPEPPOL/peppol-bis-invoice-3/zip/refs/tags/3.0.22 | 2,418,776 | `c95e22fdf511fd908617568326f7b024f435f08510d953ee4ede4f1aef5be216` |
| Peppol BIS Billing 3.0 sources | tag 3.1.0, published 2026-12-02 (not extracted) | https://codeload.github.com/OpenPEPPOL/peppol-bis-invoice-3/zip/refs/tags/3.1.0 | 2,421,432 | `388d42c936c3d03361670410d76ce4b15790c8c69859f28de7b2250733724835` |
| KoSIT configuration XRechnung | 2026-08-31 (already pinned) | https://github.com/itplr-kosit/validator-configuration-xrechnung/releases/download/v2026-08-31/xrechnung-3.0.2-validator-configuration-2026-08-31.zip | | `2530cd107c414511c5d0462ec10f886910395abfca820db82e83d70bf01221a8` |
| XRechnung Schematron | 2.6.0 (already pinned) | https://github.com/itplr-kosit/xrechnung-schematron/releases/download/v2.6.0/xrechnung-3.0.2-schematron-2.6.0.zip | | `ca5e07afd04e72cd283d581590ffff3a15f4aac9d2f40c993345d78e67ea22b4` |
| XRechnung test suite | 2026-08-31 (already pinned) | https://github.com/itplr-kosit/xrechnung-testsuite/releases/download/v2026-08-31/xrechnung-3.0.2-testsuite-2026-08-31.zip | | `1e81ef7563e0fa04c0e0b0631318a7e0843a3c0beb57d83ef95ac0c4a095e3d7` |
| KoSIT validator | 1.6.3 (oracle only) | https://github.com/itplr-kosit/validator/releases/download/v1.6.3/validator-1.6.3-standalone.jar | 10,648,594 | `799e64befca97d4080e03608c80b85dd5a5ecc5f4ae4f35d1116ec2855b9a7c9` |

The Peppol releases on GitHub have no assets; the tag archive holds the
sources, including `rules/sch` and `rules/examples`. Peppol does not publish a
separate signed validation package there (Observed).

### 2.2 Files inside

| Item | Where | Facts |
|---|---|---|
| UBL 2.1 schemas | KoSIT configuration, `resources/ubl/2.1/xsd` | 79 files: 65 main documents, 14 common. **Byte-identical, 79 of 79, to the `xsdrt` (runtime, annotations removed) folder of OASIS UBL-2.1.zip, not to its `xsd` folder** (Verified) |
| Invoice schema closure | `maindoc/UBL-Invoice-2.1.xsd` | 14 files, 31 import or include references, depth 5, 625,162 bytes in total (Verified). CreditNote: the same 13 common files (Verified) |
| Invoice and CreditNote main schemas | | SHA-256 `3a5aacd8…ca2b2b0c` and `1e117b6c…cda7454` |
| CEN UBL rules | release 1.3.16, `schematron/EN16931-UBL-validation.sch` with `abstract/`, `UBL/`, `codelist/` | Main file SHA-256 `210bcd85…ab541f75a`. Abstract patterns with parameters: the UBL syntax file binds 777 parameters, the model file 269 |
| CEN UBL rules as KoSIT runs them | configuration, `resources/ubl/2.1/xsl/EN16931-UBL-validation.xsl` | SHA-256 `759f2d2e…adde698`. Not byte-identical to the release's XSLT. It has 979 assertions, as many as StrictInvoice compiles from the release's Schematron (Observed: equal count, IDs not compared one by one). The configuration's description names CEN UBL 1.3.16 (Verified) |
| XRechnung UBL rules | Schematron 2.6.0, `schematron/ubl/XRechnung-UBL-validation.sch` | SHA-256 `e143facb…a524f35ee6`. Its XSLT has the same 77 assertion IDs as the configuration's `XRechnung-UBL-validation.xsl` (Verified) |
| Peppol rules | 3.0.22, `rules/sch/PEPPOL-EN16931-UBL.sch` and `CEN-EN16931-UBL.sch` | The CEN file states version 1.3.16 and compiles to the same 104 rules and 979 checks as the CEN release (Observed). Peppol also ships `PEPPOL-EN16931-CII.sch` and `CEN-EN16931-CII.sch` |
| KoSIT UBL scenarios | `scenarios.xml` | 7 of 11: XRechnung, XRechnung Extension and XRechnung CVD for UBL Invoice; XRechnung and CVD for UBL CreditNote; EN 16931 for UBL Invoice and CreditNote. There is no Extension scenario for CreditNote (Verified). Each runs the UBL schema, the CEN UBL XSL and, for XRechnung, the XRechnung UBL XSL |
| Examples | test suite `instances/*/*_ubl.xml` | 38 UBL invoices: 33 select XRechnung, 5 XRechnung Extension (Verified with KoSIT) |
| | CEN release `examples/` | 19 files: 14 select EN 16931 UBL Invoice, 1 EN 16931 UBL CreditNote; 4 select no scenario (Verified with KoSIT) |
| | Peppol `rules/examples` | 10 files, all Peppol BIS; KoSIT selects no scenario for them (Verified). `rules/national-examples` and `snippets` hold about 245 more XML files (Observed) |

### 2.3 Scratch tools

Kept outside the repository, under
`/private/tmp/claude-501/s/855378003892/scratchpad/m18`:

- `probe/`: a Rust program depending on `strictinvoice-rules` and
  `strictinvoice-xml` by path. It compiles schemas and Schematron and runs
  them. Outputs: `xsd-invoice.txt`, `xsd-invoice-all.txt`, `xsd-creditnote.txt`,
  `sch-cen.txt`, `sch-cen-problems.txt`, `sch-xr.txt`, `sch-peppol.txt`.
- `facade/`: calls the unchanged public API with the pinned KoSIT
  configuration (`facade.txt`).
- `java/Xsd.java`: Xerces as in the JDK 17 used by KoSIT (`xerces.txt`).
- `java/UblKosit.java`: KoSIT 1.6.3 with the pinned configuration; prints the
  scenario, acceptance, messages and fired rules (`kosit-ubl.txt`).

## 3. Compatibility test results

### 3.1 XSD: StrictInvoice compiler

The Invoice closure was compiled with `xsd::Schema::compile` in five steps.
Each step changes a scratch copy only; none is a proposal to change official
files.

| Step | Change to the scratch copy | Result (Verified) |
|---|---|---|
| 0 | none | refused: 16 problems |
| 1 | `schemaLocation="../common/X.xsd"` reduced to `X.xsd` | refused: 13 problems |
| 2 | `attributeFormDefault="unqualified"`, the default, removed | refused: 1 problem |
| 3 | the internal DTD subset of the XML Signature schema removed | refused: "not exactly one main schema file" |
| 4 | the one `xsd:include` written as an import | compiles with 3,167 problems (CreditNote: 3,164) |

The refusals of steps 0 to 3:

| Problem | Count | Cause |
|---|---|---|
| `schemaLocation` that is not a file name | 3 | UBL main documents import `../common/…`. The compiler accepts only plain file names, and the KoSIT loader (`kosit.rs`, `schema()`) passes only the files of the main schema's own folder |
| `attributeFormDefault` on `xs:schema` | 12 | an unknown root attribute makes the file unusable |
| document type declaration | 1 | `UBL-xmldsig-core-schema-2.1.xsd` has an internal DTD subset that declares an entity and a fixed attribute. The XML layer refuses every DTD |
| no single main file | 1 | `UBL-ExtensionContentDataType-2.1.xsd` is included, not imported, so it looked like a second main file |

The 3,167 problems of step 4, by construct and file (Verified):

| Construct | Count | Files |
|---|---|---|
| `xs:element` without name (a reference to a global element, `ref=`) | 2,198 | CommonAggregateComponents 2,135, Invoice 54, signature and XAdES files 9 |
| complex type as base of `xs:extension` (simple content extending a complex type) | 881 | CommonBasicComponents 873, CommonExtensionComponents 7, SignatureBasicComponents 1 |
| `xs:annotation` in `xs:complexType` or `xs:element` | 34 | UnqualifiedDataTypes 20, CCTS 10, CommonExtensionComponents 4 |
| `xs:attribute` in `xs:complexType` | 25 | XAdES 19, XML Signature 6 |
| `xs:any` in `xs:sequence` | 1 | ExtensionContentDataType |
| `mixed`, `abstract`, `maxOccurs` on `xs:sequence`, nested `xs:sequence`/`xs:choice`, `xs:complexContent`, types `integer` and `ID`, facet `xs:enumeration`, element without content | 28 | XML Signature and XAdES only |

### 3.2 XSD: outcomes against Xerces

| Corpus | Files | Xerces (JDK 17) | StrictInvoice, step 4 |
|---|---|---|---|
| XRechnung test suite UBL | 38 | 38 valid | 38 undecided |
| CEN UBL 1.3.16 examples | 19 | 19 valid | 19 undecided |
| Peppol 3.0.22 examples | 10 | 10 valid | not run |

All Verified. Every StrictInvoice outcome is undecided at the root, because
the root element's own declaration uses unsupported constructs. No invoice was
wrongly decided. Agreement with Xerces on invalid invoices could not be
tested, as no schema-invalid UBL example exists and no element was decided.

### 3.3 Which XSD constructs are needed

| Construct | Used by Invoice/CreditNote | Required |
|---|---|---|
| element references, complex-type extension, include, relative locations, `attributeFormDefault`, annotations in complex types | yes, on every path from the root | **Required** (Verified: they sit in the root type and in every CAC and CBC type) |
| `xs:any namespace="##other" processContents="lax"` in `ext:ExtensionContent` | yes, under the optional `ext:UBLExtensions` | **Required**: a lax wildcard must validate any element for which a global declaration exists |
| XML Signature and XAdES schemas | reachable through the lax wildcard and through `cac:Signature`'s optional content | **Required for Xerces equality on invoices with extensions.** They cannot be classified unreachable: an `ext:ExtensionContent` holding `sig:UBLDocumentSignatures` or `ds:Signature` must be validated against them. Of the 67 examples, one (an Italian CEN example) uses `UBLExtensions` (Verified); none of the XRechnung test suite does |
| the internal DTD subset of the XML Signature schema | parsing only | Required to read the file as published. It declares only an entity for the namespace and a fixed `xmlns:ds`; the schema also declares `xmlns:ds` itself (Observed) |

A smaller first step is possible without hiding anything: compile the UBL
schemas without the signature schemas, and report `Incomplete` for any element
inside `ext:ExtensionContent` or `cac:Signature` whose namespace has a global
declaration there. That keeps "undecided, never Valid" and covers all 38
XRechnung test-suite invoices (Estimated).

### 3.4 Resource limits

The compiled closure is 625 KB, about 2,200 global elements in
CommonAggregate and 873 types in CommonBasic (Verified counts). The D16B CII
schema used since M13 is of the same order. Compile time and memory with the
missing features are Unknown; the scratch compile of step 4 finished at once,
but most declarations were rejected and so not built.

### 3.5 Schematron and XPath

Compiled with `schematron::Schematron::compile` from the release sources and
run with a step limit of 200 million (Verified unless stated).

| Rule file | Patterns with rules | Rules | Checks in source | Compiled without problem | Problems | Unused functions |
|---|---|---|---|---|---|---|
| CEN EN 16931 UBL 1.3.16 | 3 | 104 | 979 | 838 | 141, all in assertion tests | 0 |
| XRechnung UBL 2.6.0 | 5 | 39 | 77 | see below | 17: 8 tests, 4 rule contexts, 5 variables | 12 |
| Peppol EN 16931 UBL 3.0.22 | 13 | 99 | 165 | see below | 28: 7 tests, 11 rule contexts, 10 variables and function bodies | 2 |

Problems by construct:

| Construct | CEN | XRechnung | Peppol | Supported today |
|---|---|---|---|---|
| union `\|` inside an expression or in a parenthesised context | 134 | 9 | 12 | no. `\|` is accepted only at the top level of a rule context (`selector.rs`) |
| explicit axes `child::`, `parent::`, `preceding::`, `following-sibling::` | 3 | 3 | 1 | no; `..`, `ancestor::`, `self::`, `preceding-sibling::` are |
| `xs:date#1` | 2 | 2 | 2 | no |
| `xs:string#1` as a constructor | 0 | 4 | 1 | no |
| `local-name#1`, `substring-before#2` | 2 | 0 | 0 | no |
| `translate#3`, `reverse#1`, `codepoints-to-string#1` | 0 | 0 | 5 | no |
| operators `castable`, `to` | 0 | 0 | 5 | no |
| XSLT functions in the rule file | 0 | in use | in use | yes, bounded subset |

No construct needs a general XSLT engine, an extension function or a new
query binding (Observed: all three files declare `xslt2`).

Effect on the corpus:

- CEN: the 141 checks are the only undecided ones on any of the 53 invoices
  (Verified). Each has a check gap; none is silently skipped.
- XRechnung: the variables `isExtension` and `isCVD` use a union, so the 13
  rules of the Extension and CVD patterns are undecided on every invoice. On
  the 38 test-suite invoices, 26 of 77 checks are undecided at least once
  (Verified).
- Peppol: on its 10 examples, 15 of 165 checks are undecided at least once;
  11 rule contexts do not compile (Verified).

### 3.6 Placement and findings against KoSIT

KoSIT 1.6.3 with the pinned configuration was run on the 38 test-suite and 19
CEN examples, and the fired rules were compared by their context and count.

| Rule file | Invoices with a KoSIT scenario | Pairs of rule and invoice equal to KoSIT | Different | Undecided here |
|---|---|---|---|---|
| CEN UBL | 53 | 5,141 | 0 | 0 |
| XRechnung UBL | 38 | 1,014 | 0 | 468 |

All Verified. KoSIT reported only 23 Schematron messages on these unaltered
invoices: 6 from the CEN step (StrictInvoice: 2 as failures, 4 as check gaps)
and 17 from the XRechnung step, all of them BR-DE-TMP-32 (StrictInvoice: all
check gaps). StrictInvoice reported no failure that KoSIT did not report, and
missed none without a gap. **These invoices are nearly all clean, so this
shows correct placement, not correct evaluation.** As for CII in M14, an
altered corpus is needed before any claim about failures.

### 3.7 Today's facade with UBL invoices

`StrictInvoice::load_kosit` with the pinned configuration loads 4 profiles
(the CII scenarios). `validate_scenario` on the 38 test-suite UBL invoices and
the CEN credit note gives `Incomplete` with a scenario gap "the scenario …
(UBL …), which is not for CII invoices" (Verified, 39 of 39). All UBL scenario
matches compile and evaluate; none was undecided.

## 4. Feature matrix

**Supported** means it works today for these files. **Unused** means
unsupported, and shown not to affect the selected path. **Required** means
unsupported, and needed.

| Area | Supported | Unused | Required |
|---|---|---|---|
| XML | namespaces, positions, limits | | the internal DTD subset of one schema file, or a pinned and documented equivalent (3.3) |
| XSD files | targetNamespace, `elementFormDefault`, imports by file name | | relative `schemaLocation` across folders; `xsd:include`; `attributeFormDefault` |
| XSD structure | named elements, named complex and simple types, sequences, simple content from simple types | | element references; extension of complex types; annotations in complex types; `xs:any` lax |
| XSD for signatures | | for invoices without `UBLExtensions` and `cac:Signature` content (all XRechnung test-suite UBL invoices) | for Xerces equality on all others: mixed content, nested groups, attributes in complex types, `integer`, `ID`, enumerations, `abstract` |
| XPath | everything the CII rules use | | union `\|` in expressions; explicit `child::`, `parent::`, `preceding::`, `following-sibling::`; `xs:date`, `xs:string`, `local-name`, `substring-before` |
| XPath for Peppol only | | for CEN and XRechnung UBL | `castable`, `to`, `translate`, `reverse`, `codepoints-to-string` |
| Schematron | abstract patterns, parameters, `let`, functions, phases as used | | none new (Observed) |
| KoSIT | scenario matching for all 11 scenarios | | UBL scenarios as profiles; the schema folder logic; the CEN release lookup for `en16931-ubl-` |

## 5. Reuse analysis

### 5.1 Syntax-independent today (Observed from the code)

- `strictinvoice-xml`: no syntax knowledge.
- `strictinvoice-xpath`: no syntax knowledge. The missing features are
  general XPath, not UBL specific.
- `strictinvoice-rules::schematron`: no syntax knowledge apart from one
  constant, `KNOWN_DUPLICATE`, for the CII rule `CII-SR-282`.
- `strictinvoice-rules::xsd`: no syntax knowledge; its limits are those of the
  constructs CII needs.
- The result model: `Finding`, `Gap`, `Accounting`, `ValidationStatus`,
  severities and the provenance types say nothing about CII. A UBL finding
  fits them as they are.
- Scenario selection: generic, already tried for UBL.
- The oracle comparison of rule placements, findings and acceptance compares
  by rule context, ID and level, not by syntax.

### 5.2 CII-specific assumptions (Verified in the code)

| Where | Assumption |
|---|---|
| `strictinvoice/src/kosit.rs`, `is_cii_schema` | a scenario becomes a profile only if its schema's targetNamespace is the CII one |
| `kosit.rs`, `schema()` | the schema files are those in the main schema's folder only |
| `kosit.rs`, release lookup | the CEN release is found by the name `en16931-cii-` |
| `kosit.rs`, load | a configuration without CII scenarios is refused |
| `validate.rs` | other scenarios give `ScenarioUnsupported` with the text "not for CII invoices" |
| `strictinvoice-package` | discovery of FeRD packages, which hold CII only |
| `strictinvoice-rules::xsd` | plain file names in imports; three known root attributes |
| `tools/oracle-compare` | the altered corpus is built from CII copies; mutations name CII elements |
| tests and fixtures | public CII fixtures only |

None of these needs a refactoring to stay correct for CII. Each becomes a
change only when UBL is implemented.

## 6. Proposed architecture

Answers to the eight questions:

1. **Separate adapter or path?** No separate path. UBL goes through the same
   stages: parse, scenario, XSD, Schematron. Validation never maps UBL to CII;
   the rules are written for UBL.
2. **Reuse of CII parts.** Everything below the facade is reused. The new work
   is in XSD features, XPath features and the KoSIT loader.
3. **Where syntax mapping lives.** Nowhere. No mapping between syntaxes is
   needed for validation. If a later API wants one data model for both syntaxes,
   that is a separate product decision outside this assessment.
4. **Shared profile abstraction.** The existing profile (schema, rule files,
   custom levels, provenance) fits a UBL scenario unchanged. The only new
   profile data is which document type it is for, and that comes from the
   scenario's schema.
5. **XRechnung UBL in the configuration model.** The KoSIT loader makes
   profiles from scenarios whose schema is CII *or* UBL Invoice/CreditNote 2.1,
   with the CEN release for each syntax (`en16931-cii-…` and
   `en16931-ubl-…`). `load_kosit` would need the CEN UBL release as one more
   input, since the configuration's XSL is data only and the rules come from the
   releases.
6. **Peppol.** A separate family, with its own configuration source (Peppol
   publishes no KoSIT-style scenario file), its own versions and its own
   oracle. It must not ride on XRechnung UBL.
7. **API changes.** Small and additive: a way to pass the CEN UBL release to
   `load_kosit` (for example a new loader function), and profile IDs for the
   UBL scenarios. The current CII-only loader stays as it is. Existing results
   do not change.
8. **Result model.** No change. A UBL invoice that cannot be checked stays
   `Incomplete` with a gap, as now.

No new crate is needed. Dependency graph, unchanged edges, with the new work
marked:

```text
                         strictinvoice
         (kosit.rs: UBL scenarios as profiles, CEN UBL release)
            /                   |                    \
           v                    v                     v
 strictinvoice-package   strictinvoice-rules    strictinvoice-xml
     (unchanged)          xsd: element refs,     (a pinned answer for the
           |              complex extension,      one DTD subset, or none)
           |              include, wildcard
           |              schematron: unchanged
           |                    |
           |                    v
           |            strictinvoice-xpath
           |            (union, explicit axes,
           |             xs:date, xs:string, …)
           |                    |
           +--------------------+-----> strictinvoice-xml
```

## 7. Scope and effort

One unit is a milestone of the size of M14 to M17: code, tests, oracle work
and documents, reviewed as one PR. All estimates are **Estimated**, from the
counts in section 3 and the size of the existing modules (xsd 1,776 lines,
schematron 2,934, xpath 5,200, facade 3,708, oracle tool 5,380 lines of Rust
and Java).

| Scope | Engine features | Syntax code | Test and oracle work | Docs | External resources | Effort | Main risks |
|---|---|---|---|---|---|---|---|
| **UBL XSD** (Invoice, CreditNote) | element references, complex extension, include, relative locations, `attributeFormDefault`, lax wildcard with `Incomplete` for signature content | KoSIT loader: schema closure across folders | Xerces on all UBL examples and on altered copies; new public fixtures written by hand | ARCHITECTURE, VALIDATION_REQUIREMENTS | UBL xsdrt from the configuration (already present) | 1.5 units; plus 1 for the signature schemas | wildcard semantics; 2,200 global elements and limits |
| **EN 16931 UBL** | union in expressions, explicit axes, `xs:date`, `local-name`, `substring-before` | CEN UBL release lookup; profiles for the two EN 16931 UBL scenarios | expression comparison with Saxon for the new features; altered UBL corpus; placement and findings against KoSIT | as above, STATUS | CEN UBL 1.3.16 (downloaded, not committed) | 1.5 units | union semantics and document order; regressions in CII expressions that today stay `Unsupported` |
| **XRechnung UBL** | `xs:string` constructor, `following-sibling::` | five XRechnung UBL profiles, CreditNote without Extension | KoSIT baseline for UBL as in M12; altered copies as in M17 | README | none new | 1 unit | the 13 Extension and CVD rules; acceptance with custom levels |
| **XRechnung Extension UBL** | none beyond XRechnung UBL | one profile | 5 test-suite invoices only; altered copies needed | | none | included above | very small official corpus |
| **Peppol BIS 3.0** | `castable`, `to`, `translate`, `reverse`, `codepoints-to-string` | a new loader for Peppol sources, its own versions; probably CII too | no KoSIT scenario: a Peppol oracle (the Peppol Schematron run in Saxon) must be built and pinned | new section or document | Peppol 3.0.22 or 3.1.0, quarterly releases | 2 units | release cadence; national rules (3.1.0 adds Slovak rules); a second oracle |

Totals: XRechnung UBL including its EN 16931 rules and the XSD without
signatures, about 4 units; with the signature schemas, about 5; with Peppol,
about 7.

Order: XSD features → XPath features for CEN UBL → EN 16931 UBL profiles with
KoSIT comparison → XRechnung UBL with altered corpus → (optional) signature
schemas → (separately) Peppol.

## 8. Oracle and corpus strategy

| Corpus | Source | Size | Use |
|---|---|---|---|
| XRechnung test suite | pinned 2026-08-31 | 38 UBL | scenario selection, KoSIT baseline, placements |
| CEN UBL examples | release 1.3.16 | 19 (15 with a scenario) | EN 16931 scenarios, Xerces |
| Peppol examples | 3.0.22 | 10 + about 245 national and snippets | Xerces only, until Peppol is in scope |
| Altered UBL copies | built at test time from the above, as in M14 and M17 | thousands | findings and acceptance against KoSIT |
| Public fixtures | written by hand in the repository | small | public tests without official files |

- **Xerces**: as in M13, on originals and altered copies; the M16
  count exemption stays limited to its two codes and is reassessed for UBL.
- **Saxon**: for every new XPath feature, as in M15.
- **KoSIT**: scenario, findings and acceptance, as in M12 and M17, with the
  same pinned versions.
- **Scenario selection**: all 11 scenarios against all corpora, including
  copies with changed `CustomizationID` and root element.
- **Incomplete tests**: for each unsupported XSD and XPath construct that
  remains, a test that it gives a gap and never `Valid`.
- **CII regression**: the M12 to M17 baselines and the FeRD results must stay
  byte-identical, as the done criterion of every UBL milestone.
- **Peppol, later**: Saxon running the Peppol Schematron as its own oracle.

## 9. Risks and unresolved questions

| # | Question | Label | How to settle it |
|---|---|---|---|
| 1 | Is UBL needed at all? InvoiceTool produces CII only. A validator of *received* German invoices may meet XRechnung UBL, since recipients must accept EN 16931 e-invoices since 2025-01-01; whether every recipient must accept both syntaxes was not settled from the BMF letters | Unknown | Jonny's use cases |
| 2 | Is the configuration's CEN UBL XSL the same rule set as release 1.3.16, assertion by assertion? | Observed (equal count, equal placement) | the check the loader already does for CII, run for UBL |
| 3 | Does a lax wildcard with `Incomplete` for signature content cover real XRechnung UBL invoices? | Unknown | invoices from real senders |
| 4 | Compile time and memory of the full UBL schema | Unknown | measure after the XSD features |
| 5 | Can the union operator be added without changing any CII result? | Estimated yes; CII expressions with a union are `Unsupported` today, so they can only become decided | the CII baselines |
| 6 | How to read the DTD subset of the XML Signature schema without a general DTD reader | Unknown | a decision: a pinned exception for that file, or `Incomplete` for signature content |
| 7 | Peppol's cadence and national rules | Observed: 3.0.22 on 2026-11-04, 3.1.0 on 2026-12-02 | only if Peppol is taken on |
| 8 | Failures on altered UBL invoices | Unknown: the clean examples give only 23 KoSIT messages | the altered corpus |

## 10. Final recommendation

| Option | For | Against |
|---|---|---|
| A. Full second syntax, with Peppol | broadest coverage | about 7 units; a second oracle; quarterly Peppol releases; no known consumer |
| B. XRechnung UBL only | uses the pinned KoSIT configuration and oracle; the rules already place exactly like KoSIT | about 4 to 5 units; no known consumer today |
| **C. Later and optional** | nothing is incomplete without it; today's `Incomplete` for UBL is honest; effort stays on CII | receivers of XRechnung UBL cannot use StrictInvoice yet |
| D. No | smallest product | closes the door although the rules side is near |

**Recommendation: C.** Keep UBL out of scope until a concrete need exists,
and keep reporting UBL invoices as `Incomplete`. When the need comes, take the
shape of B: XRechnung UBL and EN 16931 UBL, Invoice and CreditNote, signature
content `Incomplete`, Peppol as a separate later decision.

**First milestone, if approved:** "UBL XSD": element references, extension of
complex types, `xsd:include`, relative locations within a pinned folder,
`attributeFormDefault`, and a lax wildcard whose signature content is
`Incomplete`. Done when the 67 UBL examples get the same schema outcome as
Xerces (or a gap where signature content appears), altered copies agree with
Xerces, and every CII and FeRD baseline is unchanged. It changes no public API.
