# StrictInvoice implementation status

This file is the authoritative record of what actually exists.
Last updated: 2026-12-18.

## Completed work

| Work | Result |
|---|---|
| Requirements investigation of ZUGFeRD 2.5.2 | Recorded in [VALIDATION_REQUIREMENTS.md](VALIDATION_REQUIREMENTS.md) |
| Architecture and API proposal, refined after two reviews | [ARCHITECTURE.md](ARCHITECTURE.md), [API_DESIGN.md](API_DESIGN.md), [IMPLEMENTATION_ROADMAP.md](IMPLEMENTATION_ROADMAP.md) |

The measurements for these documents were made with temporary scripts. M1
repeats the example results and the six rows of counts with a tool in the
repository.

## Implementation

The crate `strictinvoice` loads a package and validates invoices. This is
checked against the official process for all five profiles of ZUGFeRD 2.5.2. The
limits are based on measurements, and four targets were fuzzed (M10).

| Area | Status |
|---|---|
| Workspace and tooling (M1) | Implemented |
| XML core (M2) | Implemented |
| XPath compilation (M3) | Implemented |
| XPath evaluation (M4) | Implemented |
| XSD (M5) | Implemented |
| Schematron (M6) | Implemented |
| Package loader (M7) | Implemented |
| Public API with EN 16931 (M8) | Implemented |
| All five profiles (M9) | Implemented |
| Hardening (M10) | Implemented |
| XRechnung design review (M11) | Report reviewed: [XRECHNUNG_REVIEW.md](XRECHNUNG_REVIEW.md) |
| Official KoSIT baseline (M12) | Implemented. A development oracle only |
| CII D16B schema (M13) | Implemented. The schema compiles and its results equal KoSIT's schema step |
| Schematron for CEN and XRechnung (M14) | Implemented |
| XPath additions and XSLT functions (M15) | Implemented. Both CII rule files compile without problems, every rule placement equals KoSIT, and the reached functions equal Saxon |
| KoSIT scenarios (M16) | Implemented. A KoSIT configuration loads with the releases it names, and for all 84 invoices of the M12 baseline the scenario, the findings with both levels and the acceptance equal KoSIT or are a listed known difference |
| Comparison and hardening for XRechnung (M17) | Implemented. On 60 official CII invoices and 32,172 altered copies, scenario, every rule message and acceptance equal KoSIT, apart from listed dynamic errors and the number of schema findings after an element the schema does not allow there. Work is linear in the lines again, and the limits are unchanged |
| UBL feasibility (M18) | Assessment only: [UBL_FEASIBILITY.md](UBL_FEASIBILITY.md). UBL is deferred; UBL invoices give `Incomplete` |

Status values: Implemented, Partial, Unsupported, Not yet implemented, Not
applicable.

## M1 in detail

| Part | What exists and was tested |
|---|---|
| Workspace | Five crates with the seven documented edges, and two tools |
| `tools/layer-check` | Ten tests: forbidden workspace, external, dev, build, target and renamed edges are rejected, as are missing edges, unknown members and another source for a permitted crate |
| `deny.toml` | `cargo deny check` passes. Five fixture cases run the real file: two permitted graphs are accepted, three forbidden edges are rejected |
| `tools/oracle-compare` | Runs Xerces and Saxon-HE on the local package and compares with a recorded baseline |
| CI | Formatting, Clippy, tests and the layer check on Rust 1.95.0 and stable; `cargo deny` with its fixture test |

### Reference baseline

[`zugferd-2.5.2.tsv`](../tools/oracle-compare/baseline/zugferd-2.5.2.tsv)
describes the **official** process. It says nothing about StrictInvoice.

- All 57 Factur-X examples are schema-valid with no error-level failure.
- X10_01 and X15_01 each raise the warning BR-FXEXT-E-08rev.
- The six rows of counts in ARCHITECTURE.md, section 8, are reproduced.
- Two altered copies of E05_01, made in memory, fail as expected: one in the
  Schematron rules and one in the XSD.

### Not covered

- The four XRechnung examples. Their rules are not in the package.
- libxml2 as a second opinion on XSD.
- `tools/test-package`. The tests of the package loader build their own packages.
- The official package in CI. `official_package` reports SKIPPED there.

## M2 in detail

`strictinvoice-xml` reads UTF-8 XML into a node model: document, elements,
attributes and text, with expanded names, prefixes in scope, joined text,
document order, and byte, line and column positions. It keeps three outcomes
apart: not well-formed, unsupported, and limit reached.

### Parser choice

`roxmltree` 0.21.3 was measured first, on an x86-64 Mac in a release build.

| Input | Parser alone | With the pass in front |
|---|---|---|
| 1 million nested elements, 128 KB stack | 0.1 s, no overflow | Refused: depth |
| One element with 65,000 attributes, 0.6 MB | 5.8 s | Refused: attributes |
| 4,000 declarations, 100,000 children, 1.7 MB | 1.6 s, 812 MB | Refused: namespaces |
| Worst input found within the default limits | | 0.7 s; 307 MB |

It stays the parser, behind the pass described in ARCHITECTURE.md, section 10.

### Tests in the repository

17 tests cover names, text around comments and CDATA, white space, spans and
positions, document order, refusals and the exact value of each limit. One test
damages a document in several thousand ways and expects a result without a panic.

### Comparison with Xerces

Made once with temporary programs that are not part of the repository:

- All 166 XML, XSD, Schematron and XSLT files of the official package give the
  same tree, including all 61 examples.
- 1,200,000 randomly damaged small documents give the same tree or the same
  refusal, apart from the constructs refused as unsupported and the known
  differences in VALIDATION_REQUIREMENTS.md, section 8.

### Not covered

- Encodings other than UTF-8, and XML 1.1.
- A repeatable comparison of the node model with Xerces on official files.

## M3 in detail

`strictinvoice-xpath` turns the text of an expression into a syntax tree. It
checks functions and their argument counts, variables in scope, namespace
prefixes, predicates that could be positions, and literal arguments of
`document`, `matches` and `tokenize`. Regular expressions are translated for the
`regex` crate. Errors have a byte offset and are one of three kinds: invalid,
unsupported by name, and limit reached.

**All 5,153 expressions of the official package compile.**

### Tests in the repository

17 tests use expressions written for this project. They cover precedence, paths,
predicates, scope, the refusal of each unused construct by name and position,
the exact limits, and the translated regular expressions. One test damages an
expression in several thousand ways and expects a result without a panic.

`official_expressions` compiles the official expressions. It needs the variable
`STRICTINVOICE_ZUGFERD_FOLDER`, the path of the extracted package, because this
crate must not read ZIP files. Without it, it prints SKIPPED, as in CI.

### Comparison with Saxon

Made once with temporary programs that are not part of the repository:

- The 5,153 expressions are 1,472 different ones, counting the variables in
  scope. Written out with all grouping, each is read by Saxon exactly like the
  original.
- 300,000 randomly damaged expressions: whatever is accepted here is accepted by
  Saxon, apart from type errors that Saxon reports early.
- 300,000 random regular expressions with 15 texts each: the same matches, apart
  from 27 patterns with `*^`, such as `a*^`, where Saxon misses an empty match.

### Not covered

- The node kinds that a rule context can select (M6).
- A repeatable comparison with Saxon in the repository.

## M4 in detail

`strictinvoice-xpath` evaluates compiled expressions on a node, with variables
and named documents. Results are typed sequences. An error has the code of the
standard, or names a limit. Many evaluations share one budget of steps.

### Tests in the repository

18 more tests cover the rows of VALIDATION_REQUIREMENTS.md, sections 4 and 5, and
3 check the limit of items and the steps that `tokenize` pays for its tokens.
One of them repeats 1,000 generated amount calculations with results recorded
from Saxon, in `tests/amounts.tsv`.

### Comparison with Saxon

Made once with temporary programs that are not part of the repository. They
applied the rules in file order, with the first matching rule of a pattern.

| Input | Result |
|---|---|
| All rules on the 57 Factur-X examples: 9,403 firings, 21,321 checks | Every check equal, no error. Firings and checks per example equal the recorded official baseline |
| All rules on 1,200 randomly damaged examples: 453,199 checks | Equal, with the same error codes, apart from 8 checks |
| 300,000 generated amount calculations | Equal, apart from 136 in the last digits of a division or the text of a double |
| 400,000 random expressions on a small document | Equal values, apart from `substring` with a fractional start. Expressions with an error can differ in the code, or in whether the error is reached, also because Saxon reports some type errors before the run |

The 8 checks compare a list that contains an invalid number. This and the other
differences are explained in VALIDATION_REQUIREMENTS.md, sections 4.6 to 4.10.

### Speed

Release build on an x86-64 Mac, all rules of the profile, one thread:

| Invoice | Time | Steps |
|---|---|---|
| Slowest of the 57 examples | 0.05 s | 2 million |
| EN 16931, 1,000 lines | 2 s | 51 million |
| EXTENDED, 1,000 lines | 9 s; Saxon 33 s | 255 million |
| EXTENDED, 5,000 lines | 23 s | Stops at the limit of 500 million |

Some official rules visit all lines again for every line. **With the present
limit, a very large EXTENDED invoice is therefore reported as incomplete.** Not
evaluating the same path again would help, and belongs to hardening (M10).
M10 did this; its section has the new times.

### Not covered

- Reports (M8).
- A repeatable comparison with Saxon on official files in the repository.

## M5 in detail

The module `xsd` in `strictinvoice-rules` compiles the schema files of a profile,
given as bytes by name, and validates a document against them.

- A construct that is not in VALIDATION_REQUIREMENTS.md, section 6.1, is named
  with file, line and column. Only the elements that depend on it are undecided,
  but no document can then be valid.
- A violation names the node and the schema component with its file and line.
  Validation continues after it.
- Every element and attribute is counted once as valid, violating or undecided.
  The total comes from a separate walk over the document.

**The schemas of all five profiles compile without a problem.**

### Tests in the repository

26 tests use schemas and documents written for this project. They cover each
supported construct, each unused construct by name, every row of sections 6.4
and 6.5, the accounting, imports and wrong schemas. One test damages a document
and a schema in several thousand ways and expects a result without a panic.

`official_schemas` compiles the five official schemas and validates the 57
Factur-X examples: 11,366 elements and attributes, all valid. It needs
`STRICTINVOICE_ZUGFERD_FOLDER`, and prints SKIPPED without it, as in CI.

### Comparison with Xerces

Made once with temporary programs that are not part of the repository. They
compared the verdict, and the kind and element of each violation. A wrong
structure counts for the parent, because Xerces reports it only once for each.

| Input | Result |
|---|---|
| The 57 Factur-X examples | All valid in both |
| 63 values, among them every row of section 6.4, in each of the 190 kinds of leaf elements of the five profiles: 11,970 documents | Equal |
| 20,000 randomly damaged examples, 4,000 for each profile | Equal, apart from 135 documents that are undecided because of `xsi:type`, and from known differences in place |
| 4,000 random schemas with 8 documents each | Same verdict wherever Xerces accepts the schema. It refuses 1,903 of them. All but 9 are refused here too |

No document was valid here and invalid in Xerces, or the other way round. The
differences are explained in VALIDATION_REQUIREMENTS.md, section 8.

### Speed

An EXTENDED invoice with 5,000 lines (8.9 MB) is read and checked in 0.1 s, in a
release build on an x86-64 Mac.

### Not covered

- `xsi:type`, facets and every construct listed as not used.
- A second opinion from libxml2.
- A repeatable comparison with Xerces in the repository.

## M6 in detail

The module `schematron` in `strictinvoice-rules` compiles a rule file with its
code lists, given as bytes by name, and runs the rules on a document. A new type
in `strictinvoice-xpath`, `Selector`, tests a rule context for one element.

- A context that can select anything but elements is refused. So is every
  construct that VALIDATION_REQUIREMENTS.md, section 2, does not list, each with
  file, line and column. With any problem, no document can be valid.
- Placements, checks and gaps are counted as ARCHITECTURE.md, section 8,
  describes. The invariants are checked after every run, and a fault prevents
  success.
- The guideline identifiers of a profile are read from its rules and code list.
  If that fails, the reason is a problem of the profile.

**The rules of all five profiles compile without a problem**, and a guideline
identifier is found in each.

### Tests in the repository

- 23 tests use rules and documents written for this project. They cover the first
  match in a pattern, variables, warnings, generated IDs, identifiers, each row
  of the gap table that concerns Schematron, and every unsupported construct.
- 9 tests break an invariant on purpose, check the limit of findings with a small
  value, or make the reading of the guideline identifiers fail.
- 7 tests cover `Selector`. One compares it with the path evaluation of M4.
- `official_rules` runs the official rules on the 57 Factur-X examples. Rules
  fired, 21,321 checks and failures **equal the recorded official baseline**. It
  needs `STRICTINVOICE_ZUGFERD_FOLDER` and prints SKIPPED without it, as in CI.

### Comparison with Saxon

Made once with temporary programs that are not part of the repository. They
compared, for every rule, the firings, each failure and each gap.

| Input | Result |
|---|---|
| The 57 Factur-X examples | Equal |
| 1,200 randomly damaged examples | Equal, apart from the 8 checks known from M4 and 5 contexts with an XPath error. There Saxon loses the whole rule, and StrictInvoice one element |

### Not covered

- The profile and stage gaps that depend on other stages, and reports (M8).
- Limits for hostile rule files. Since M10, the work of finding rules is part
  of the step limit.
- Speed. It is that of M4.

## M7 in detail

`strictinvoice-package` reads a ZIP file or an extracted folder into memory and
writes nothing to disk. It groups the files of each profile, gives each a role
and a SHA-256, and records versions with their evidence. It compiles nothing.

- Every entry is checked before any is read, also those that are not needed. The
  size of a file is checked while it is read, and its checksum after that.
- Versions come only from names, comments and titles in the package. Evidence
  that disagrees gives *unknown* with the values found.
- The limit for one rule, schema or code-list file is now 16 MB everywhere. The
  Schematron engine had 64 MB before.

`zip` 9.9.0 reads only deflated and stored files, with `zlib-rs`, which is
written in Rust. Its licence, Zlib, is new in the list of `deny.toml`.

### Tests in the repository

21 tests use packages written for this project. They cover discovery, versions,
the hashes, each limit with its exact value for a ZIP and a folder, and each kind
of refusal: unsafe paths, equal paths, links, encryption, contradicting headers,
hidden entries, wrong sizes, wrong checksums and ZIP64. One test damages a
package 20,000 times and expects a refusal or correct content, without a panic.

`official_archive` loads the official package in four forms: the ZIP, a renamed
one, one with another root folder, and the extracted folder. All give the same
five profiles, versions and resource-set hashes. The expected hashes were made
with `shasum`. It needs `STRICTINVOICE_ZUGFERD_PACKAGE` and prints SKIPPED
without it, as in CI.

### Checked once by hand

- The official files packed again with Info-ZIP, also as a stream, and with
  `ditto`, `bsdtar`, `jar` and Python give the same hashes.
- Release build on an x86-64 Mac: the official ZIP loads in 0.13 s. The worst
  archive tried, 496 MB of markup in 31 files, takes 5.5 s and 670 MB of memory.

### Not covered

- Names that are not ASCII can be stored in two ways in Unicode. If a tool
  changes that, the hash changes. No official file that is read has such a name.
- Windows. Nothing was run there. Testing it is part of M10.
- Profiles and their availability, which need the compiled rules (M8).

## M8 in detail

`strictinvoice` has the API of [API_DESIGN.md](API_DESIGN.md). It loads a package,
compiles every profile, runs XML, XSD and Schematron in this order, and makes a
report with failures, warnings, gaps, stages, numbers and provenance.

- Profiles come only from the package. A fault in one does not affect another.
- `Valid` needs a profile that is ready, all three stages succeeded, and no gap.
  Status and completeness are calculated from these and not stored.
- A result that cannot be shown in the report, or numbers that do not add up,
  give a gap with the reason `Internal`.
- The limit of 20,000 assertions for each profile is now enforced. They are
  counted before any expression is compiled, and the profile is `Unavailable`.

### Tests in the repository

23 tests use packages and invoices written for this project. They cover:

- an additional, unknown profile, without a change in the code
- broken profiles beside one that stays ready
- a partial profile, which never gives `Valid`, also if the unsupported rule does
  not match the invoice
- a schema violation, which gives `Invalid`, not complete, rules not executed
- each row of the table in ARCHITECTURE.md, section 8, the limits, the order and
  the places of findings, and 5,000 damaged invoices with consistent reports

### Comparison with the official process

This was the state of M8. M9 replaced the test. `end_to_end` in
`tools/oracle-compare` ran Xerces and Saxon-HE on the 25 EN 16931
examples and on altered copies, made in memory. Each element is removed once, and
its value is changed or the element is repeated once.

| Official result | Invoices | StrictInvoice |
|---|---|---|
| Valid XML that fits the schema | 3,946, of them 1,582 with errors or warnings of the rules | Equal status, rules fired, firings, checks, and ID and place of each error and warning |
| Schema violations | 4,113 | Equal verdict, rules not executed |
| Not well-formed | 75 | Equal verdict |

No invoice made Saxon stop with an error. If that happens, for example with
another package, the test compares only the category: StrictInvoice must have a
gap for an error and must not give `Valid`. The error code and place are not
compared. One-off comparisons in M4 and M6 did compare error codes.

It needs the official ZIP, Saxon-HE and Java, takes about two and a half minutes,
and prints SKIPPED without the ZIP, as in CI.

### Speed

Release build on an x86-64 Mac: the official package loads and compiles in 0.2 s,
and E05_01 is validated in 0.01 s. An invoice with 400,000 schema violations takes
1.6 s. One made to be slow, with 150,000 notes, stops at the step limit after 33 s.
M10 changed this: it is now valid after 2.2 s.

### Not covered

- The other four profiles from loading to the report, which M9 added.
- The place of schema violations in this comparison. It was compared in M5.
- `xsi:type`, which makes a report incomplete.

## M9 in detail

All 57 official examples and 65,794 altered copies of them were validated by
StrictInvoice and by the official process, with their own profile. The libraries
needed no change. What is new is the comparison in `tools/oracle-compare`.

| Profile | Fits the schema | Schema violations | Not well-formed | Saxon error | Rules made to fail |
|---|---|---|---|---|---|
| MINIMUM | 6,478 | 618 | 6 | 0 | 39 of 66 |
| BASIC WL | 7,525 | 1,231 | 6 | 0 | 235 of 337 |
| BASIC | 8,600 | 2,042 | 7 | 0 | 337 of 472 |
| EN 16931 | 11,826 | 3,632 | 29 | 0 | 478 of 627 |
| EXTENDED | 17,694 | 6,106 | 29 | 22 | 1,149 of 1,464 |

"Rules" are the assertions and reports, also those that are warnings.

### Altered copies

They are made in memory, always in the same way. Elements and attributes are
removed, repeated, changed and added. What is added follows the official schema,
and many values are those that the official rules mention, both read when the
tool runs. Tax categories are exchanged in the whole invoice. 6,000 copies for
each profile combine several changes and still fit the schema.

### What is compared

- The verdict of each stage, and the status.
- For an invoice that fits the schema: rules fired, firings, checks, and for each
  error and warning the line in the rule file, the ID and the place.
- If Saxon stops with an error, StrictInvoice must have a gap with the same error
  code, and must not give `Valid`. The place of the error is not compared.

One altered EXTENDED invoice differs, in three rules (BR-FXEXT-S-09b,
BR-FXEXT-S08b, BR-FXEXT-S-08rev). A condition joins several parts with `and`. In a
line with two tax entries, the exemption code occurs twice, which is an error, and
the exemption reason once, with a value that makes the condition false. The XPath
standard allows both results. Saxon chooses another order and finds an answer.
StrictInvoice goes from left to right and reports a gap, so the result is not
complete. The XPath engine was not changed.

[known-differences.tsv](../tools/oracle-compare/baseline/known-differences.tsv),
written by hand, names this invoice, each of the three rules with its line and ID,
the place and the error code. The test accepts exactly these gaps. Any other gap,
another place, rule or error code, and a recorded line that is no longer found
make it fail. This was tried both ways. Everything else about the invoice must be
equal, as for any other.

### Rules that did not fail

[coverage.tsv](../tools/oracle-compare/baseline/coverage.tsv) names the 728 rules
that did not fail in any invoice for which both processes have a complete result.
This is what was observed, not proof that no invoice can make them fail. The test
fails if the list changes.

In 22 EXTENDED invoices, Saxon stopped with an error, so the outcome of their
rules is not known. They are not counted, and the list records their number for
each profile. StrictInvoice completed them with a gap for the error. One rule of
the list, FX-SCH-A-000042, failed in StrictInvoice only in such invoices. The list
marks it, because the official process does not confirm it.

| Reason in the list | Rules | Meaning |
|---|---|---|
| `schema` | 598 | The schema already guarantees it, so the rules do not run otherwise |
| `always-true` | 20 | The test is `true()` |
| `-` | 110 | The tool does not know a reason |

The tool finds the first two reasons with simple checks, and the test fails if a
rule with such a reason fails. Reading the 110 others shows that many cannot fail
either, for example because the condition of the rule already demands what it
tests. Others can fail, but would need an invoice made for them, such as a second
tax total in the same currency. **For these 110, only the result "passed" or "not
applicable" was compared.**

### Deliberate faults

Five faults were put into a copy of StrictInvoice, one at a time:

| Fault | Found by `end_to_end` |
|---|---|
| One occurrence more than the schema allows | Yes |
| Warnings as errors | Yes |
| The checks of a few rules left out | Yes |
| An error in `and` taken as false | Yes |
| Negative halves rounded away from zero | No, only by the unit tests of `strictinvoice-xpath` |

### Running it

It needs the official ZIP, Saxon-HE and Java, takes about six minutes on all cores,
and prints SKIPPED without the ZIP, as in CI. For this, debug builds now use
`opt-level = 1`. This is a workspace setting in `Cargo.toml`, so it applies to
every crate and test, not only to the comparison. Debug assertions and overflow
checks stay on.

### Not covered

- The place of schema violations in this comparison. It was compared in M5.
- `xsi:type`, which makes a report incomplete.
- Hostile input, Windows and time limits. See M10.

## M10 in detail

| Part | What exists and was tested |
|---|---|
| Work done once | Parts of expressions that depend neither on the element nor on a variable are kept for the invoice. Comparisons with them use an index of the text, and fall back to the expression where the result could differ. ARCHITECTURE.md, section 10 |
| Rule contexts | The conditions of the last step are evaluated for the element only, and the work of following the steps counts as steps |
| Limits | Measured, and unchanged. ARCHITECTURE.md, section 10 |
| API | `load_package_bytes_with_limits`, because loading from memory had no way to set limits |
| Fuzzing | Four cargo-fuzz targets in `fuzz/`, outside the workspace, with a campaign script. Saved failing inputs are replayed on stable in CI |
| Windows | A CI job runs the tests and the layer check on `windows-latest`. Its first run found one test that cannot work there: a file name with a backslash is a folder on Windows. That case now runs on other systems only |
| README | What the crate does, the statuses, the limits, and how it was checked |

### Speed

Release build on an x86-64 Mac, one thread. Lines of an official example were
repeated, as in M4.

| Invoice | Before M10 | After |
|---|---|---|
| EXTENDED, 1,000 lines | 11.6 s, Incomplete at the step limit | 0.47 s |
| EXTENDED, 5,000 lines | 12.2 s, Incomplete at the step limit | 2.7 s |
| EN 16931, 5,000 lines | 12.2 s, Incomplete at the step limit | 1.4 s |
| BASIC, 5,000 lines | 12.1 s, Incomplete at the step limit | 1.1 s |
| EN 16931, 150,000 notes | 33 s, Incomplete at the step limit | 2.2 s |
| EXTENDED, 13,000 lines, close to the node limit | | 7.2 s, 350 MB |

Most of the gain came from three places, found by counting the steps of each
check: code-list lookups for every line (FX-SCH-A-000613), rules that compare
every line with all lines (BR-FXEXT-08 and BR-FXEXT-11), and the rule context
`//*[not(*) and not(normalize-space())]`, whose condition was evaluated for each
ancestor of every element. The work now grows linearly with the lines.

### Tests in the repository

- Every expression of the evaluation tests runs without a cache and twice with
  one, and must give the same result. 29 more rows cover kept parts, indexes,
  numbers and booleans compared with text, errors, and empty values.
- Two tests show which parts are kept and indexed, and which are not.
- A rule context whose condition fails on an ancestor still matches the element.
- A deliberate fault, an index that compared numbers as text, made the new rows
  fail.

### Comparison with the official process

The M4, M5, M6 and M8 tests with the official package, and the M9 comparison of
the 57 examples and about 65,800 altered copies, give the same results as
before, with the same three known differences.

### Fuzzing

`fuzz/README.md` describes the targets and how to run a campaign. The agreed
campaign: one hour for each target, at most 10 seconds and 4 GB for one input,
all four targets at once in their own processes, AddressSanitizer, nightly
1.102.0 of 2026-12-16 and cargo-fuzz 0.13.2. The seed corpora come from the
official package and stay local.

| Target | Inputs run | Crashes, timeouts, memory |
|---|---|---|
| `xml` | 19.2 million | 0 |
| `xpath` | 4.4 million | 0 |
| `package` | 14.1 million | 0 |
| `validate` | 3.9 million | 0 |

The same deliberate index fault was not found by the `xpath` target in five
minutes, because the official expressions did not compile without their
variables and namespaces. The target now declares every variable an expression
names, knows the namespaces of the rules, evaluates against a small invoice of
its own, and has twelve seeds of its own, in `fuzz/seeds`. With them it finds
the fault at once. A second hour of the improved
target, on commit a5ff666, ran 2.1 million inputs, reached about a quarter more
code (18,526 against 14,736 edges), and found nothing either.

No input failed, so `fuzz/regressions` holds none yet. A campaign of one hour
for each target is a bounded test, not a proof that there is no panic or hang.

### Not covered

- Inputs larger than the fuzzing limits: 1 MB for XML and packages, 256 KB for
  invoices, 4 KB for expressions. Large invoices were measured instead.
- The `validate` target with altered official rules. Rule files come from the
  package that the caller chooses.
- Windows is tested in CI only. It was not run on a Windows machine here.

## M12 in detail

| Part | What exists and was tested |
|---|---|
| `tools/oracle-compare/java/KositRun.java` | Runs the KoSIT validator 1.6.3 through its Java API with the XRechnung configuration of 2026-08-31 on 60 official invoices and 24 altered copies made in memory, 84 in all |
| `kosit-check`, `kosit-record`, `kosit-reports` | Compare with, write, or inspect the baseline; one command each |
| [`kosit-xrechnung-2026-08-31.tsv`](../tools/oracle-compare/baseline/kosit-xrechnung-2026-08-31.tsv) | Hashes of the five supplied files, the 11 scenarios with their overrides, and for each invoice the guideline IDs, matches (true, or `error` if not evaluable), selected scenario, steps, processing errors, counts after the overrides, each step's counts before them from the report's overview table, assessment and recommendation, with each message's code and its level before and after the overrides |
| Claims K0 to K9 | K0 checks the corpus: 41, 15, 4 and 24 invoices, 84 in all, unique labels. Checked on every run and, by unit tests, on the recorded file and on altered copies of it. Documented in [VALIDATION_REQUIREMENTS.md](VALIDATION_REQUIREMENTS.md), section 9 |
| `kosit_baseline` | Runs the validator twice and compares both runs with the baseline. Without `STRICTINVOICE_KOSIT_VALIDATOR` it reports SKIPPED |

The run takes about ten seconds. Complete reports are written only by
`kosit-reports`, to a local folder outside the repository.

### Not covered

- A match expression that raises an error, and a dynamic error in the
  XRechnung step. See VALIDATION_REQUIREMENTS.md, section 9.
- The UBL scenarios.
- The validator in CI. `kosit_baseline` reports SKIPPED there.

## M13 in detail

| Part | What exists and was tested |
|---|---|
| `version` on `xs:schema` | Accepted. Unit test |
| `fixed` on attributes | For `xs:token` and `xs:string` types, compared as values; any other type is unsupported by name. A wrong value gives `SI-XSD-NOT-FIXED-VALUE`. Unit tests with the measured cases, a fixed value with a default, and one that does not fit |
| `minLength`, `maxLength` | On `xs:token` and `xs:string`, in characters, narrowing only. The value is read as `xs:nonNegativeInteger` (`+`, leading zeros, `-0`); a value beyond `usize` is unsupported. Unit tests for the bounds, white space, characters outside the BMP, the value forms, and wrong facets |
| `xs:date`, `xs:dateTime` | Unit tests with 55 values measured with Xerces and libxml2 |
| `xs:anyURI` | Three outcomes: valid, invalid, or undecided where the oracles disagree. 42 unit-test values; checked offline on about 8,400 values against both oracles with no contradiction |
| `UndecidedReason::Value` | An undecided value counts its node as undecided, never as a violation. Unit test |
| `official_d16b` | Compiles the D16B schema of the configuration with no problem, and equals KoSIT's `val-xsd` on all 69 invoices of the M12 baseline that reached that step. Fails if any node of them is undecided, naming the nodes and reasons. Reports SKIPPED without `STRICTINVOICE_KOSIT_FOLDER` |

Details are in [VALIDATION_REQUIREMENTS.md](VALIDATION_REQUIREMENTS.md),
section 6.8, with two new known differences in section 8.

### Not covered

- The D16B schema is not loaded by the package loader or used by the public
  API. That needs the KoSIT scenarios (M15 and later).
- Other facets, `fixed` on elements or on other types, and `xs:time` stay
  unsupported by name.

## M14 in detail

| Part | What exists and was tested |
|---|---|
| Schematron constructs | `include`, ASCII-only ISO-8859-1 rule files, phases, abstract patterns with parameters, global `let`, the flags `fatal` and `information`, `flag` on rules, `value-of` and `name` in messages, relative and union contexts with variables. Unit tests with rules written for this project, also for each problem case. VALIDATION_REQUIREMENTS.md, section 2.2 |
| CII-SR-282 | Follows KoSIT and is reported by `Schematron::deviations()`; any other duplicated parameter is a problem. Unit test |
| Limits | The expansion is bounded by its total size, not only by the number of files and the depth: at most 100,000 elements and 64 levels, counted before anything is compiled, and the count stops at the first limit reached, the assertion limit included. Regression tests: 30 files that each include the next twice, and nesting across files |
| Accounting | Patterns, rules and checks are counted by a walk over the files that knows nothing of the compiler, with includes followed and each abstract pattern counted per instance; invariants 1 to 4 hold for both rule files |
| Public API | `Severity::Information`; information findings are listed with the warnings and do not change the status. A finding's message has the values computed for that failure |
| `KositRun.java`, `kosit-record` | Also record which rules fired, from the SVRL of each Schematron step, in [`kosit-fired-2026-08-31.tsv`](../tools/oracle-compare/baseline/kosit-fired-2026-08-31.tsv): per invoice and pattern, a 32-bit hash of each context and how often it fired. No rule or invoice text. The M12 baseline is unchanged. Claim K11 checks the lines |
| `official_cii_rules` | Compiles both rule files and fails on any problem that is not M15 XPath or `xsl:function`. Checks the 806 and 74 checks, the one deviation, and that no two contexts share a hash. On the 65 invoices where KoSIT ran Schematron without an error, every rule placement equals KoSIT's count where no rule up to it in its pattern is undecided (8,060), and lies within the bounds of the undecided nodes otherwise (1,521). Every context KoSIT fired is one of ours. Reports SKIPPED without `STRICTINVOICE_XRECHNUNG_SCHEMATRON_FOLDER` |

Running `official_cii_rules` needs the extracted XRechnung Schematron release
2.6.0 in `STRICTINVOICE_XRECHNUNG_SCHEMATRON_FOLDER`, and the folders of
`official_d16b` for the CEN release, the test suite and ZUGFeRD.

### Not covered

- 26 contexts have placement gaps in the corpus until M15, among them those
  after `//*[ends-with(name(), ...)]` in the CEN syntax pattern, those that use
  `$isExtension` or `$isCVD`, whose values need `if`, and one that uses
  `name()`. 15 CEN and 60 XRechnung problems need M15, 14 of them
  `xsl:function`.
- The checks are compiled but not compared with KoSIT's failed asserts; that
  needs M15 and the scenarios.
- The invoice where KoSIT stopped with an error is not compared.
- The rule files are not loaded by the package loader or used by the public API.

## M15 in detail

| Part | What exists and was tested |
|---|---|
| Census | Every expression of both CII rule files, with the bodies of all 14 functions, compiled one by one. The features it found are in VALIDATION_REQUIREMENTS.md, section 3 |
| XPath | `if`, `mod`, `lt`, `gt`, `ge`, `self::`, `preceding-sibling::`, `text()`, `ram:*`, `[last()]`, computed predicates (in contexts too), and the functions of section 3. Unit tests in `strictinvoice-xpath` for each, also for what stays refused |
| Regular expressions | The XRechnung patterns, also patterns computed at run time, translated once per invoice. Unit tests. VALIDATION_REQUIREMENTS.md, section 5.1 |
| XSLT functions | `xsl:function` with typed parameters, `xsl:variable`, `xsl:sequence`, `xsl:choose`; the function conversion rules for arguments and results; global variables in bodies; at most 32 nested calls. Unit tests for types, bodies, references, recursion and refused content. VALIDATION_REQUIREMENTS.md, section 2.3 |
| Dependency graph | From every context, test, message and `let` through calls and variables. Reached functions are compiled; unreached ones are named by `Schematron::unused_functions()` and need no support. Tests: a function reached only through another function or a global variable is compiled and gives the right failures, and an unsupported function that is reached, directly or through a global variable, is one problem and leaves the checks that use it open, while the other checks answer and an unsupported function that is not reached is no problem. A local `let` that reaches such a function leaves all checks of its rule open |
| `official_cii_rules` | Now fails on any problem at all and on any undecided placement. Both files compile without problems; 0 CEN and 11 XRechnung functions are not reached. On the 65 invoices, all 9,581 rule placements equal KoSIT's counts exactly |
| `official_functions` | Compiles the XRechnung rule file with one more pattern, added in memory, that calls `xr:checkIBAN`, `u:slack` and `u:decimalOrZero` on the 1,100 generated values of [`xrechnung-functions-2.6.0.tsv`](../tools/oracle-compare/baseline/xrechnung-functions-2.6.0.tsv) and asserts Saxon's result. All equal, the 72 errors with the same code. A changed expected result is reported. Reports SKIPPED without `STRICTINVOICE_XRECHNUNG_SCHEMATRON_FOLDER` |
| `oracle-compare functions-record`, `functions-check` | Write and check that baseline with Saxon-HE 12.9 and the release's compiled XSLT. A second run gives the same lines |

The Factur-X and ZUGFeRD results are unchanged: `official_rules`,
`official_package` and `end_to_end` pass as before.

### Not covered

- The checks are compiled but not compared with KoSIT's failed asserts; that
  needs the scenarios (M16).
- The invoice where KoSIT stopped with an error is not compared.
- `to`, `idiv`, `castable`, `translate`, `reverse` and `xs:string` stay
  unsupported; only unreached functions use them.
- The rule files are not loaded by the package loader or used by the public API.

## M16 in detail

| Part | What exists and was tested |
|---|---|
| Rule files | A profile holds an ordered list of rule files, each with its own accounting; they share the step limit of the invoice, and no pattern of one pre-empts another. Rules and checks are found by identity, not by position, because rules from included files can share positions. A ZUGFeRD or Factur-X profile still has one: `official_rules`, `official_package` and `end_to_end` pass as before |
| Levels | `Finding::severity` is the level after a scenario's overrides, `original_severity` the one in the rule file. A finding is a failure only if its effective level is error, so `Valid` is KoSIT's acceptance |
| `Bundle` | The package crate reads any ZIP file or folder with the checks of a package, and records the archive's SHA-256 and that of its file set, which is the same for both forms |
| `load_kosit` | Reads `scenarios.xml`; requires exactly the CEN release, XRechnung release and XRechnung specification that the configuration's descriptions name; maps each Schematron step to the release's rule file of the same name and refuses the load unless every rule equals the step's compiled XSLT, which is read as data and never run: the same number and order of rules, each in the same pattern, with the same effective context and the same checks in order (kind, ID, flag, test). An XSLT that is not in SchXslt's rule form is refused too. Scenarios for CII become profiles, with the guideline ID of the match as ID. An unknown element, level or acceptance is a profile problem |
| Selection | `validate_scenario` tries all scenario matches, compiled as XPath (`Condition` in the rules crate), and selects one only if exactly one is true; a match with a dynamic error is not true, one without an answer leaves the invoice incomplete. No or several matches are failures; a scenario not for CII is a gap. `validate(xml, id)` on a KoSIT value requires the invoice to select that scenario |
| `kosit` tests | Twelve tests with a configuration and releases written for this project: profiles and provenance, selection and overrides, both levels, accounting per rule file, no and several matches, a match with an error and one that reaches a limit, a scenario not for CII, another scenario than the one asked for, XML that is not well-formed, refusal of another version, of a changed test and of a changed kind of check; refusal of a release whose checks are all unchanged but whose rule has another or a narrower context, whose two patterns are merged or swapped; refusal of an XSLT whose rule lacks its context or that has a check outside a rule; and a package without scenarios |
| `official_kosit` | Loads the configuration of 2026-08-31 with CEN 1.3.16 and XRechnung 2.6.0 from the folders and, where the variables are set, from the three ZIP files, which must give the same file sets and the archive hashes of the M12 baseline. Rebuilds every invoice of the baseline byte for byte (checked by SHA-256), the 24 altered copies included. For all 84, the matched and selected scenario, the findings by step, ID and both levels, and the acceptance equal KoSIT for 80; the other 4 are the known differences of VALIDATION_REQUIREMENTS.md, section 9.1, which the test accepts only in their exact form: the number of schema findings must be equal (KoSIT's two messages for the one invalid value of `xsd-amount-with-comma` count as one, for that invoice and that exact pair only), and the K5 exception takes exactly one dynamic error, BR-01 with XPTY0004 in the CEN step. A self-check, run also without the official files, shows that the comparison refuses further or other dynamic errors, a further gap, a lost finding, another number of schema findings, and the pairing applied to another invoice or to messages whose totals merely match. Another CEN release is refused. Reports SKIPPED without `STRICTINVOICE_KOSIT_FOLDER` |

Running `official_kosit` needs the folders of `official_cii_rules`; the ZIP
files in `STRICTINVOICE_KOSIT_CONFIGURATION`, `STRICTINVOICE_CEN_CII` and
`STRICTINVOICE_XRECHNUNG_SCHEMATRON` are optional.

### Not covered

- The comparison at load time covers rules, patterns, contexts and checks, not
  the values of `let` variables, global or in a rule, nor the XSLT functions.
  For the pinned releases these rest on the comparisons of M13 to M15.
- The UBL scenarios are tried, but a UBL invoice is `Incomplete`.
- KoSIT's report and its `acceptMatch` are not run; only the report's own
  acceptance is supported, and K6 is the evidence for what it gives.

## M17 in detail

| Part | What exists and was tested |
|---|---|
| Altered copies | `KositRun.java --altered` makes 32,172 copies of the 60 official CII invoices of K0 in memory, in the way of M9, and runs KoSIT on each. Every one of the four CII scenarios is selected by thousands of them, and 4,436 select none |
| `kosit_end_to_end` | Validates every copy with `validate_scenario` and compares it with KoSIT as VALIDATION_REQUIREMENTS.md, section 9.2, describes: matches, scenario, XML and schema step, each Schematron message with both levels and its location, and acceptance. Fails on any difference that is not one of the listed known differences, and if the list of those or of the checks that never failed changes. Two unit tests check the pairing of Xerces's repeated messages and that a dynamic error hides nothing else |
| Known differences | 29 checks with `XPTY0004`, where KoSIT stops the whole step and StrictInvoice has a gap for the one check, never `Valid`, and every other step equal. And the number of schema findings in the 888 copies where KoSIT reports `cvc-complex-type.2.4.a` or `.d`, exactly these two codes: there the outcome and the acceptance are compared, and the 111 copies with another number are listed with both numbers. In the other 1,437 copies with schema findings the number is equal. Unit tests show that other codes, codes that only look alike, and a disagreement in outcome or acceptance are not exempted |
| Speed | Two parts of the XPath engine made the XRechnung work grow with the square of the lines, so that an invoice of some 9,000 lines within the node limit would have been `Incomplete` at the step limit: a kept sequence was copied each time it was used as a condition or counted (CII-DT-033), and the condition on the transaction above every line in two XRechnung contexts was evaluated again for each line. Both are fixed, with unit tests of the results with and without the cache and of the number of steps. ARCHITECTURE.md, section 10 |
| Limits | Measured for XRechnung, and unchanged: no invoice within 1 million nodes needs more than about 360 million of the 500 million steps. ARCHITECTURE.md, section 10 |
| Fuzzing | A fifth target, `kosit`, validates any input with the KoSIT configuration. The `xpath` target now also matches rule contexts with the cache. One timeout found and fixed: regular expressions are charged by the size of their automaton |
| Unchanged | `end_to_end` of M9 for Factur-X and ZUGFeRD, `official_package`, `official_rules`, `official_kosit`, `kosit_baseline` and the Factur-X measurements of M10 give the same results as before the changes to the engine |

Running `kosit_end_to_end` needs `STRICTINVOICE_KOSIT_VALIDATOR`,
`STRICTINVOICE_KOSIT_CONFIGURATION`, `STRICTINVOICE_XRECHNUNG_TESTSUITE`,
`STRICTINVOICE_CEN_CII`, `STRICTINVOICE_XRECHNUNG_SCHEMATRON`,
`STRICTINVOICE_ZUGFERD_PACKAGE` and Java 17 or later; see
`tools/oracle-compare/README.md`.

### Fuzzing

The campaign agreed in M10: one hour for each target, at most 10 seconds and
4 GB for one input, AddressSanitizer, nightly 1.102.0 of 2026-12-16 and
cargo-fuzz 0.13.2. The `kosit` corpus starts from the 49 CII invoices of the
test suite and of CEN, and stays local.

| Target | Inputs run | Crashes, timeouts, memory |
|---|---|---|
| `kosit` | 3.7 million | 0 |
| `validate` | 2.7 million | 0 |
| `xpath` | 0.87 million | 1 timeout |
| `xpath`, after the fix | 0.72 million | 0 |

The timeout was a regular expression known only at evaluation, `\d{829}` among
other text, which took 35 ms to build and was charged a few hundred steps, so
that the step limit did not bound the time. A pattern now has a weight, the
size of its automaton, which sets its cost and is limited (ARCHITECTURE.md,
section 10). The official patterns weigh at most 133 of the 20,000 allowed,
and all comparisons are unchanged. `fuzz/regressions/xpath` holds a short
hand-written input for the case, since the fuzzer's input carried pieces of
the seeds; the fuzz check also bounds the steps of one input now.

### Not covered

- 84 of the 880 check IDs never failed in a copy where both completed; they
  are listed in `kosit-coverage.tsv`. Many need an element in a place that the
  schema refuses, or a dynamic error stops their step first.
- The content of an element that the schema did not expect is not checked by
  StrictInvoice, so the number of schema findings may differ from Xerces after
  such an error; the outcome is the same.
- A dynamic error where KoSIT has a result was not seen. The comparison fails
  on it, rather than leave out the check, which could hide findings of that
  check at other elements and an acceptance by KoSIT.
- UBL is not supported. Whether it should be is a separate decision.
