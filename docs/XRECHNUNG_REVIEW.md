# XRechnung design review (M11)

**Status:** report of 2026-12-17, for review. It changes no code and no
behaviour. Its recommendations become work only through a later, separately
approved milestone.

**Scope:** the CII syntax of XRechnung, as the official KoSIT configuration
validates it. UBL appears only where the architecture is affected.

How to read the labels, as in [VALIDATION_REQUIREMENTS.md](VALIDATION_REQUIREMENTS.md):

- **Verified:** counted or compared in the downloaded files, or observed with
  Saxon-HE 12.9.
- **Read:** taken from the configuration or the report transform, but not
  observed in a run of the KoSIT validator.
- **Recommendation:** what this review proposes, for decision.

Every verdict uses one of three terms:

| Verdict | Meaning |
|---|---|
| Compatible | Works with the current architecture, with the same kinds of work as before |
| Bounded extension | New support inside the existing crates and their boundaries, with no change to the layers or the meaning of the statuses |
| Architectural decision | Changes what a package or profile is, what the report means, or which languages StrictInvoice runs |

## 1. Summary

| Topic | Verdict |
|---|---|
| KoSIT configuration and its link to the CEN rules (section 3) | Architectural decision |
| CEN EN 16931 artefacts for CII (section 4) | Bounded extension, with one decision on a duplicated parameter |
| CII D16B schema (section 5) | Bounded extension |
| IBAN function (section 6) | Bounded extension for its semantics; how XSLT functions are run is an architectural decision |
| Several Schematron files per profile (section 7) | Architectural decision |
| Severities and what `Valid` means (section 8) | Architectural decision, with a small additive API change |

In short: none of the XRechnung material compiles today, and **every
unsupported part is reported by name**, so nothing would be skipped silently.
StrictInvoice's compilers were run on all of it (section 2). The single largest
change is not a language feature: XRechnung is a **scenario** that combines an
XSD and two Schematron files from three separate releases, with severities set
by the scenario. The present model of one folder, one Schematron file and one
profile cannot hold that without ambiguity.

## 2. Sources and how they were checked

### 2.1 Downloads

All downloads were made on 2026-12-17 from the official release pages, and are
kept outside the repository. Nothing from them is in this report except names,
counts and rule IDs.

| Release | URL | SHA-256 |
|---|---|---|
| KoSIT validator configuration XRechnung 3.0.2, release 2026-08-31 | `https://github.com/itplr-kosit/validator-configuration-xrechnung/releases/download/v2026-08-31/xrechnung-3.0.2-validator-configuration-2026-08-31.zip` | `2530cd107c414511c5d0462ec10f886910395abfca820db82e83d70bf01221a8` |
| XRechnung Schematron 2.6.0 for XRechnung 3.0.2 | `https://github.com/itplr-kosit/xrechnung-schematron/releases/download/v2.6.0/xrechnung-3.0.2-schematron-2.6.0.zip` | `ca5e07afd04e72cd283d581590ffff3a15f4aac9d2f40c993345d78e67ea22b4` |
| CEN EN 16931 validation artefacts 1.3.16, CII | `https://github.com/ConnectingEurope/eInvoicing-EN16931/releases/download/validation-1.3.16/en16931-cii-1.3.16.zip` | `1cd53cb8a84d38aedc82c0caede217da983a7934dd663f793a092fd66443c561` |
| CEN EN 16931 validation artefacts 1.3.17, CII, the latest | `https://github.com/ConnectingEurope/eInvoicing-EN16931/releases/download/validation-1.3.17/en16931-cii-1.3.17.zip` | `e5f3235824b6b38454b1d54cf3f14e01efb5b33971fbefc4e64997d0ef619e89` |
| KoSIT validator 1.6.3, standalone JAR | `https://github.com/itplr-kosit/validator/releases/download/v1.6.3/validator-1.6.3-standalone.jar` | `799e64befca97d4080e03608c80b85dd5a5ecc5f4ae4f35d1116ec2855b9a7c9` |

The validator JAR was downloaded to observe the official process, but it was
**not run** (section 10). The configuration names `projekte.kosit.org` as the
source of the XRechnung Schematron; the GitHub release above has the same
version, and its rules are identical to those compiled into the configuration
(section 3.3). The D16B schema was not downloaded separately: the copy inside
the configuration is the one the official process uses.

Files inside the archives, by SHA-256:

| File | SHA-256 |
|---|---|
| `scenarios.xml` (configuration) | `3e8161a39dfaa6aea4d990b279aab848be4f4c6169e820f354a159bda7693fb0` |
| `CrossIndustryInvoice_100pD16B.xsd` | `3baf143b90f289d62c5dfb086aa51fa183490a2d0b38a40c6b31dcae0760f2ba` |
| `CrossIndustryInvoice_QualifiedDataType_100pD16B.xsd` | `6649215914728652e883662bec1d3eab008c215e86a59f3bb417db9723ee8c5c` |
| `CrossIndustryInvoice_ReusableAggregateBusinessInformationEntity_100pD16B.xsd` | `1c42244298a863bcc0b5196983ff0a5d084fcabe58aea77ef82b242e7cd0ddfd` |
| `CrossIndustryInvoice_UnqualifiedDataType_100pD16B.xsd` | `04fce6f6f28521886731294be18a4e6bb5cb3003456457d99ad5c4d3e652f497` |
| `resources/cii/16b/xsl/EN16931-CII-validation.xsl` (configuration) | `0911e927f13f9ae2cdc7f973643f27bf0ad3c5da02483c04a5b8a47eb4822199` |
| `resources/xrechnung/3.0.2/xsl/XRechnung-CII-validation.xsl` (configuration) | `ec54f662803a87f527ec606d1320bc404f1657a848af6a76f37f32905e4aac40` |
| `schematron/cii/XRechnung-CII-validation.sch` (XRechnung 2.6.0) | `53bb5c0664fc603bbaaddeed26eb59525a05d3359d1a63f148876b2f2eedde1d` |
| `schematron/common.sch` (XRechnung 2.6.0) | `7443d2f4c12d3e1ffa6b38f7f83cea89a9b03343f31f726083018d8985492a12` |
| `schematron/EN16931-CII-validation.sch` (CEN 1.3.16) | `7f3dc5e824cb945f4d630f4b93915166eb61b2bc5fd358f7bd0e5c2f22cd0741` |
| `schematron/preprocessed/EN16931-CII-validation-preprocessed.sch` (CEN 1.3.16) | `54e0dc6d06cd7f17d268bb9696ff56f58d386ee28961c9bbef0a56718c400c89` |

### 2.2 Methods

- **Rule comparison.** A script read every `assert` and `report` from each
  Schematron source and from each compiled XSLT, and compared ID, flag, kind,
  rule context and test, with white space collapsed. Message texts and `let`
  values were not compared.
- **Compilation.** A scratch program, outside the repository, called
  StrictInvoice's own `Schema::compile`, `Schematron::compile` and
  `Expression::compile` on the D16B schema, the CEN file and the XRechnung file.
  For the expressions, every variable an expression names was declared, so that
  only missing features show.
- **IBAN function.** The function was called in Saxon-HE 12.9 through the
  configuration's compiled XSLT, on 13 chosen values and 4,000 generated ones,
  all my own, and the generated ones were compared with my own model of it
  (section 6).

The scripts are not committed. They are small, and can be added under a
development tool if wanted.

## 3. The KoSIT configuration and the CEN rules

### 3.1 What the configuration is

Verified. The configuration is data for the KoSIT validator, not Schematron:

- `scenarios.xml` lists the scenarios. Each has a `match` expression on the
  invoice, one XSD, one or more **compiled XSLT** files from Schematron, a report
  transform, and severity overrides (`customLevel`).
- It contains **no `.sch` file**. Its Schematron exists only as XSLT, compiled
  with SchXslt 1.10.1 and Saxon-HE 12.8 on 2026-09-02.
- It contains the D16B schema for CII and the UBL 2.1 schemas.

StrictInvoice does not run XSLT (ARCHITECTURE.md, section 12). So the
configuration alone cannot be the rule source. The Schematron sources come
from the two other releases, and the configuration says which versions:

| CII scenario | Selected when the guideline ID is | XSD | Schematron, in order | Severity overrides |
|---|---|---|---|---|
| XRechnung (CIUS) | the XRechnung 3.0 CIUS ID | D16B | CEN 1.3.16, XRechnung 2.6.0 | 9 |
| XRechnung Extension | the XRechnung 3.0 Extension ID | D16B | CEN 1.3.16, XRechnung 2.6.0 | 14 |
| XRechnung CVD | the XRechnung 3.0 CVD 0.9 ID | D16B | CEN 1.3.16, XRechnung 2.6.0 | 10 |
| EN 16931 (CII) | `urn:cen.eu:en16931:2017` | D16B | CEN 1.3.16 | 0 |

- The three XRechnung scenarios run **the same two rule files**. Which rules
  apply is decided inside the XRechnung file, by variables that test the
  guideline ID. The scenarios differ only in their match and their overrides.
- Overrides go both ways. Five CEN warnings become errors (CII-SR-452 to 454,
  465, 466). CEN errors become warnings or information, for example BR-CL-21
  and BR-CL-23, and in the Extension scenario six code-list rules (BR-CL-10, 11,
  21, 24, 25, 26) become information.
- An invoice that matches no scenario is rejected by a fallback report.
- The configuration text still contains an unreplaced build placeholder for the
  CVD version. The rule file itself says 0.9.

### 3.2 Which CEN version is used

Verified. The configuration uses CEN **1.3.16**, although **1.3.17** is the
latest CEN release. They differ in 79 assertions: 21 IDs exist only in 1.3.16,
25 only in 1.3.17, and 33 have a changed test or flag. Examples: the tax
categories of the Canary Islands and Ceuta and Melilla have new IDs in 1.3.17
(BR-AF and BR-AG become BR-IG and BR-IP), CII-SR-475 and 476 have a corrected
context in 1.3.17, and 1.3.17 adds CII-SR-495 to 497 and CII-DT-105, 106.

The configuration works around the faulty CII-SR-475 and 476 of 1.3.16 by
lowering them to information and adding replacement rules (BR-TMP-4 and 5) in
the XRechnung file. **Mixing 1.3.17 into this configuration would therefore
both change rules and double some checks.** The versions must stay as the
configuration lists them.

### 3.3 Are the compiled rules the same as the sources?

Verified, rule by rule:

| Compared | Result |
|---|---|
| XRechnung XSLT in the configuration and XRechnung 2.6.0 `.sch` | All 74 assertions equal |
| XRechnung XSLT in the configuration and the XSLT in the XRechnung 2.6.0 release | All 74 equal |
| CEN XSLT in the configuration and CEN 1.3.16 preprocessed `.sch` | 805 of 806 equal. **CII-SR-282 differs** |
| CEN 1.3.16 preprocessed `.sch` and CEN's own 1.3.16 XSLT | All 806 equal |

**CII-SR-282.** In CEN's source, the abstract syntax pattern is instantiated
with parameters, and the parameter for CII-SR-282 is declared **twice**, with
two different tests (one about the buyer's tax representative, one about the
seller's). CEN's own preprocessing uses the second declaration. SchXslt, which
KoSIT uses, uses the first. The same source thus gives a different rule
depending on the processor, and KoSIT's result is not the one in CEN's
preprocessed file. Both copies of the duplicate are also in 1.3.17. The message
text speaks of the buyer, which fits the first declaration.

**Recommendation:** a duplicated parameter is a compilation problem by default.
Whether StrictInvoice should instead resolve it as KoSIT does, to match the
official result, is question 2 in section 9.

### 3.4 Verdict

**Architectural decision.** Reading the scenarios, combining three releases,
checking their versions against each other, and applying severity overrides
are new kinds of package handling. Section 7 describes what it touches.

## 4. CEN EN 16931 artefacts for CII

### 4.1 Structure

Verified, CEN 1.3.16:

- `EN16931-CII-validation.sch` has no rules. It includes five files: two
  **abstract patterns** (model and syntax), two patterns that instantiate them
  with 259 and 615 parameters, and one code-list pattern.
- It defines three phases, one per pattern, and no default phase. Without a
  phase, all three patterns are active, and the compiled XSLT has all 806
  assertions, so KoSIT runs all of them.
- A preprocessed single file is included in the release, with 3 patterns, 113
  rules and 806 assertions (335 `fatal`, 471 `warning`). Its 23 code-list
  rules also carry `flag` on the rule.

### 4.2 What StrictInvoice reports today

Verified, by compiling the preprocessed file. Every problem is named; the
counts are of problems, not of rules:

| Problem | Count |
|---|---|
| `flag="fatal"` | 335 |
| `flag` on `rule` | 23 |
| Relative rule context, such as a context without a leading `/` | 21 |
| Prefixed wildcard `ram:*` in a context | 5 |
| `phase` | 3 |
| `id` on `pattern` | 3 |
| Union of paths in a context | 2 |
| `self::` axis in a test | 8 |
| `name()` in a context | 1 |
| `distinct-values` | 1 |

A test names only the first unsupported feature of an expression. A token
count over all expressions also finds `ends-with` and one more `self::`.

The unpreprocessed source would add `include`, abstract patterns and `param`.

### 4.3 Verdict

**Bounded extension.** All of these are XPath or Schematron features of the
kind M3 to M6 added. Two need care:

- **Relative and union contexts** change rule placement, which ARCHITECTURE.md
  section 8 counts. An XSLT pattern `a/b` matches every `b` with a parent `a`,
  wherever it is. The selector already implements pattern semantics for
  absolute paths, so this widens it rather than replacing it.
- **Abstract patterns** are text substitution. Using CEN's preprocessed file
  would avoid it, but gives the CEN result for CII-SR-282, not KoSIT's.

## 5. The CII D16B schema

### 5.1 Compared with the Factur-X schemas

Verified:

| | Factur-X 1.09.2 EN 16931 | D16B in the configuration |
|---|---|---|
| Namespaces | The four CII 100 namespaces | The same |
| Element declarations | 160 | 959 |
| Named complex types | 60 | 159 |
| Required attributes | 5 | 0 |
| Facets | None | `minLength` and `maxLength`, 3 each |
| `fixed` attribute values | None | 87 |
| Built-in types | token, string, decimal, boolean, base64Binary | Also anyURI, date, dateTime |
| Choices | One branch each | Three with two branches |

**Factur-X EN 16931 is not a strict subset of D16B.** Every type name and child
element name of it exists in D16B, but one content model is looser: in the
header trade settlement, Factur-X EN 16931 allows `InvoiceReferencedDocument`
any number of times, and D16B at most once. An invoice with two such references
can therefore be valid against Factur-X EN 16931 and invalid against D16B.

This was checked type by type, for all 60 named complex types, the 10 simple
types and the anonymous ones: particle kind, order of the children, their
occurrence limits, their type names, the base of simple content, and the
attributes with their `use` and `fixed` values. Apart from the one difference
above, each Factur-X type allows only what the D16B type of the same name
allows: Factur-X requires five attributes that D16B leaves optional, and its
`format` attributes are `xs:string` where D16B has a type derived from
`xs:string` without facets. Types are compared by name, not by expanding
references, so this is a check of these two schema sets, not a general proof.

The same check for Factur-X EXTENDED finds seven differences: the same looser
`InvoiceReferencedDocument`, five elements that D16B does not have (for example
`BatchID` in a trade product), and one attribute, `listID` of the allowance
reason code, that D16B fixes to one value and Factur-X leaves free.

Consequences:

- XRechnung and the Factur-X profiles cannot share a schema. Each keeps its own.
- XRechnung relies on Schematron, not on the schema, to forbid most of the
  extra D16B elements (the CEN syntax rules CII-SR-*, mostly warnings).

### 5.2 What StrictInvoice reports today

Verified. The schema compiles, with one problem per file: the `version`
attribute of `xs:schema`. That problem stops each file early, so a scratch
copy without it was compiled too:

| Problem | Count |
|---|---|
| `fixed` on `xs:attribute` | 87 |
| Type `xsd:anyURI` | 20 |
| Facets `minLength`, `maxLength` | 3 each |
| Types `xsd:date`, `xsd:dateTime` | 1 each |

The two-branch choices compile: the content model supports them, and the
existing check for ambiguous models applies.

### 5.3 Verdict

**Bounded extension.** The `version` attribute only needs to be accepted.
`fixed` needs the value compared after the type's white-space handling; the
three types need their lexical rules, measured against Xerces and libxml2 as in
M5. `date` and `dateTime` occur only in alternatives that the CEN rules do not
allow in an invoice, but the XSD stage must still decide them, or the stage
cannot succeed.

## 6. The IBAN function

### 6.1 Where and how it is used

Verified. The XRechnung file defines `xr:checkIBAN` as an XSLT function. Two
assertions call it: BR-DE-19 (credit transfer, payment means code 58, the
payee's IBAN) and BR-DE-20 (direct debit, code 59, the payer's IBAN). Each
passes the text of at most one `IBANID`: D16B allows at most one account per
payment means and one IBAN per account, so the call cannot get two items after
a successful XSD stage.

### 6.2 What it does

Verified, by reading the definition and by comparing my model with Saxon on
4,000 generated values (575 accepted), with **no difference**:

1. Remove space, tab, CR and LF anywhere in the text. A no-break space is
   **not** removed, so it makes the IBAN invalid.
2. The rest must be two capital ASCII letters, two ASCII digits, then 0 to 30
   ASCII letters or digits. Lower-case letters are allowed after the check
   digits.
3. Move the first four characters to the end, upper-casing only the two country
   letters.
4. Replace each character by its code point minus 48 if it is a digit, or minus
   55 if it is a letter. This gives 10 to 35 for capitals, but **42 to 67 for
   lower-case letters**.
5. Join the numbers as decimal text, read that as one integer, and accept if it
   is 1 modulo 97.

Consequences, observed in Saxon on chosen values:

| Value | Result |
|---|---|
| A correct German IBAN, with or without spaces, tabs or line feeds | Accepted |
| The same with a no-break space or hyphens | Rejected |
| Lower-case country code | Rejected |
| Lower-case bank code in a correct British IBAN | Rejected, because of step 4 |
| `DE` followed only by two fitting check digits | **Accepted**: there is no length per country |
| Empty | Rejected |

So the function is a checksum test, not a full IBAN validation, and
StrictInvoice must reproduce exactly this, including its gaps. The integer can
have about 70 digits; an implementation must use the remainder step by step or
big integers, never a 64-bit number.

### 6.3 Evaluation order

The function combines the pattern test of step 2 and the checksum of step 5
with `and`. If the checksum were evaluated first on a value with, for example,
a hyphen, the integer conversion would raise an error. The XPath standard allows
either order. StrictInvoice evaluates `and` from left to right and stops early
(VALIDATION_REQUIREMENTS.md, section 4.9), so it never reaches the checksum for
such a value. Saxon gave `false`, not an error, for every such value tested.

### 6.4 What our engine lacks for it

Verified by compilation. The function and its callers need: calling a function
defined in the rule file, `replace`, `string-to-codepoints`, `string-join`,
`for … return` over a sequence of numbers, `xs:integer` on long digit strings,
`mod`, `if … then … else`, `string`, and `matches` whose pattern comes from a
variable. The pattern variable is a constant string from `common.sch`, so it
can be resolved when compiling.

### 6.5 Verdict

**Bounded extension** for the semantics: they are pinned down and safe to
implement within the step and item limits. **How** a function defined in XSLT is
run is an architectural decision, because the file defines 14 such functions
(section 7.4), not only this one.

## 7. Several Schematron files per profile

### 7.1 What KoSIT does

Read from the configuration and its report transform:

- **Selection.** The first scenario in file order whose `match` holds for the
  invoice. The guideline element may occur several times in D16B, so one
  invoice could match more than one scenario; file order then decides.
- **Order.** The XSD first, then each Schematron file in the listed order.
- **Combination.** Each file runs on its own, as a separate transform. Patterns
  in different files never pre-empt each other. The messages are joined, and
  each is given its level from its `flag`, then from the scenario's override for
  its ID.
- **Assessment.** Reject if a message has level error after overrides, if
  processing failed, or if no scenario matched. Otherwise accept. A message
  without a flag counts as an error.

Two facts that would need a run of the validator to confirm (section 10):
whether Schematron runs after an XSD error, and how a dynamic XPath error is
reported.

### 7.2 What the XRechnung file contains

Verified: 7 patterns (one of them only variables, from `common.sch`), 43 rules,
74 assertions (61 `fatal`, 12 `warning`, 1 `information`), 17 `let`s in the file
and 20 in `common.sch`, one phase with all patterns, 14 XSLT functions, and
`value-of` and `name` inside messages. `common.sch` is included from the parent
folder.

StrictInvoice reports 187 problems for it, every one named. By kind: flags
(62), unknown variables, because `include` and schema and pattern `let`s are
unsupported (27), message elements `name` and `value-of` (23), XSLT functions
(14), `boolean()` (13), relative contexts (13), `if` (7), `let` in the schema or
a pattern (7), `id` on a pattern (6), `text()` (4), unions in contexts (3),
`string()` (2), and single cases of `preceding-sibling::`, `name()`, `include`,
`phase`, a regular expression with `\r`, and a call of `u:decimalOrZero`. Expressions behind the first error each were not inspected by
the compiler. A token count adds `translate`, `starts-with`, `last()`,
`castable as`, `idiv`, `to`, `reverse` and regular expressions with `+`, `{3,}`
and negated classes.

Variables are used inside rule contexts (13 of 43), for example to switch the
Extension rules on. In XSLT those are global variables, evaluated once for the
document.

### 7.3 What the current architecture holds

Verified in the code:

- A profile holds **one** `Schematron` (`crates/strictinvoice/src/profile.rs`).
  ARCHITECTURE.md, section 11 says that a profile holds a list. **That sentence
  does not match the code.** This review does not change either; it should be
  corrected with the decision below.
- Discovery treats a folder with a `.sch` file as one resource group and one
  profile. The configuration has no `.sch` files, and its two Schematron
  sources are in two other archives.
- Profile identity comes from the code list in the Schematron. In XRechnung it
  comes from the scenario's `match`, and the same rule files serve three
  scenarios.
- Accounting (ARCHITECTURE.md, section 8) counts patterns, rules, placements and
  checks for one file. Rule IDs are unique within one file.
- `Finding` has no field that says which rule file a finding came from.

### 7.4 Points that need a decision

1. **One profile, several rule files.** Recommended: a profile is a list of
   Schematron files with their order. Each file keeps its own patterns, its own
   placement and check invariants and its own source count, and the report
   lists the files. Findings carry the file. Patterns never pre-empt across
   files, as in KoSIT.
2. **Severity overrides by ID.** Today the 74 XRechnung IDs and the 806 CEN IDs
   do not overlap (verified). An override that matches IDs in two files, or none,
   is ambiguous and should be a profile problem, not a guess.
3. **Partial applies to the whole scenario.** If any file has a problem, the
   scenario is `Partial`, as today for one file.
4. **XSLT functions.** 3 of the 14 are called by assertions
   (`xr:checkIBAN`, `u:slack`, `u:decimalOrZero`). The other 11 come from PEPPOL
   (for example Italian and Swedish identifiers), and no CII assertion calls
   them, directly or through another function. Under the current rule that
   every problem makes a profile `Partial`, an unsupported but uncalled
   function would prevent `Valid` for every XRechnung invoice. Options:
   - (a) Support the small subset these 14 use: `xsl:function` with typed
     parameters, `xsl:variable`, `xsl:sequence`, `xsl:choose`, and recursion
     within the step limit. One of the uncalled functions is recursive.
   - (b) Implement the needed functions in Rust, bound to the SHA-256 of their
     source text, and refuse any other text.
   - (c) Support only called functions, and record uncalled ones as unused,
     with the call graph as evidence, rather than as a problem.

   Recommended: (a). It keeps the rules data, needs no list of known functions,
   and the subset is small. (b) breaks with the next harmless edit. (c) needs a
   change to the meaning of `Partial`.
5. **Three archives as one package.** The caller would pass the configuration
   and the two Schematron releases. StrictInvoice should check that their
   versions are the ones the configuration names (CEN 1.3.16, XRechnung 2.6.0),
   record all three archive hashes, and refuse other combinations.

### 7.5 Verdict

**Architectural decision.** It changes the package, profile, accounting and
finding model, though each change is contained in the facade and the package
crate.

## 8. Severities and what `Valid` means

Read from the report transform, and verified in the rule files:

| Level in the files | KoSIT level | Today in StrictInvoice |
|---|---|---|
| `fatal` | error | Unsupported |
| `warning` | warning | Warning |
| `information` | information | Unsupported |
| None | error | Error |

- KoSIT reports two different things: each step has a `valid` flag, which is
  false for **any** warning or error, and the assessment accepts unless there
  is an **error after overrides**.
- StrictInvoice's statuses ignore warnings. That matches the assessment, not the
  `valid` flag.

**Recommendation:** `Valid` keeps its meaning and corresponds to KoSIT's accept.
`Severity` gets an `Information` variant; it is `non_exhaustive`, so this is
additive. A finding should show both the level in the file and the level after
the scenario's override, so a downgrade is visible.

**Profile identity.** The KoSIT EN 16931 CII scenario uses the guideline ID
`urn:cen.eu:en16931:2017`, which is also `ProfileId::EN16931` of the Factur-X
package, with other rules and another schema. Within one loaded validator the
ID must stay unique. Recommended: a KoSIT configuration is a separate package
and a separate `StrictInvoice` value, so the IDs never meet.

**Verdict: architectural decision** on the meaning of `Valid` and on identity;
the API change itself is small and additive.

## 9. Questions for your decision

1. **Rule sources.** Read the Schematron sources from the CEN and XRechnung
   releases, and the scenarios and overrides from the KoSIT configuration, all
   supplied by the user and never distributed? Recommended: yes.
2. **CII-SR-282.** Treat the duplicated parameter as a problem, follow KoSIT's
   processor (the first declaration), or follow CEN's preprocessed file (the
   second)? Recommended: follow KoSIT, record it as a known deviation from the
   CEN file, and treat any other duplicate as a problem.
3. **XSLT functions.** Option (a), (b) or (c) of section 7.4? Recommended: (a).
4. **Version combinations.** Accept only the CEN and XRechnung versions named by
   the configuration? Recommended: yes.
5. **`Valid` and severities.** `Valid` means KoSIT's accept, with an added
   `Information` level and visible overrides? Recommended: yes.
6. **Scenarios.** All four CII scenarios share their files. Support all four, or
   start with the XRechnung CIUS and Extension? Recommended: all four, because
   the extra work is the scenario table only.
7. **Comparison oracle.** Run the official KoSIT validator (Java) in
   development only, as Saxon was used for M4 to M9, to compare results on the
   XRechnung examples and generated variants? Recommended: yes. It was not run
   for this review.
8. **Order of work.** If XRechnung is approved, a possible split is: D16B schema
   features; Schematron features (include, phases, abstract patterns, lets,
   flags, messages, contexts); XPath additions and XSLT functions; scenarios,
   several rule files and severities; comparison with the KoSIT validator. Each
   would be its own milestone.

### Decisions of 2026-12-17

Answered in the review of this report:

1. Yes. The rules come from the official CEN and XRechnung releases and the
   KoSIT configuration, all supplied by the user and never distributed.
2. CII-SR-282 follows KoSIT, the first declaration, recorded as an explicit
   deviation. Any other duplicated declaration stays a compilation problem.
3. A combination of (a) and (c): a static call graph of the functions.
   Provably unused functions do not make a profile `Partial`. Reachable
   functions run in a small, explicitly supported and resource-bounded subset
   of XSLT, and an unsupported construct in a reachable function still
   prevents a complete result. No general XSLT engine.
4. Yes. A configuration is accepted only with exactly the CEN and XRechnung
   versions it names. All source versions and fingerprints are recorded, and
   other combinations are refused.
5. Yes. `Valid` corresponds to KoSIT's acceptance, not its per-step `valid`
   flag. `Information` is added, and findings show the original and the
   effective severity. Unsupported or unexecuted validation never gives `Valid`.
6. All four CII scenarios, with their exact selection order and overrides. A
   scenario is never chosen from an assumption about the invoice.
7. Yes, as a development-only oracle, never a runtime dependency. It must run
   locally before any of its behaviour is relied on.
8. Bounded milestones, with an official KoSIT baseline first: the official
   examples, scenario selection, behaviour after an XSD failure and on runtime
   errors, all observed before implementation relies on them.

M11 stays a design report. The first implementation milestone is decided
separately.

## 10. Uncertainties

- **Not observed in the official validator.** Whether KoSIT runs Schematron
  after an XSD error, how it reports a dynamic error, and which scenario wins
  when several match were read from the configuration and its transforms, not
  observed. A run of the validator was not performed.
- **Duplicated parameters.** I did not establish whether the Schematron
  standard forbids a parameter declared twice. The two processors disagree, as
  shown.
- **Saxon versions.** KoSIT compiled with Saxon-HE 12.8; the IBAN comparison
  used 12.9.
- **Comparison scripts.** They compare ID, flag, kind, context and test text. A
  difference only in a message or a `let` value would not have been found.
- **Count of first errors.** The compiler reports the first unsupported feature
  of each expression. The full list of XPath features needs a census like the
  one of M3 when the work starts.
- **D16B lexical rules.** How Xerces and libxml2 treat `anyURI`, `date` and
  `dateTime` was not measured.

## 11. UBL, for later

UBL scenarios have the same shape: one XSD, the CEN and XRechnung rule files
for UBL, and overrides. A decision on several rule files and scenarios would
therefore apply to UBL unchanged. The UBL schemas themselves, and the UBL rule
files, were not examined.
