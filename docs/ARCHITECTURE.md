# StrictInvoice architecture

**Status:** of 2026-12-16, after two reviews. What exists is recorded in
IMPLEMENTATION_STATUS.md. Companion documents: [API_DESIGN.md](API_DESIGN.md),
[VALIDATION_REQUIREMENTS.md](VALIDATION_REQUIREMENTS.md),
[IMPLEMENTATION_ROADMAP.md](IMPLEMENTATION_ROADMAP.md) and
[IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md).

## 1. Purpose

StrictInvoice decides whether an invoice in CII XML conforms to a profile of an
official validation package that the user supplies. The first target is the five
Factur-X profiles of ZUGFeRD 2.5.2. XRechnung follows later and needs other
packages (section 11).

## 2. Principles

1. **Official files are data.** Rules, schemas and code lists come from the
   user's package. None is copied into this repository.
2. **Nothing is skipped silently.** Every check is passed, failed or a gap, and
   the totals must add up (section 8).
3. **`Valid` is earned.** It needs a fully compiled profile, a successful XSD
   stage and a Schematron stage without gaps or error-level failures.
4. **A known failure is never hidden** by something that could not be checked.
5. **Unsupported features are named.** They are found when the package is
   compiled, with file and position.
6. **Layers depend downwards only**, and tooling enforces it (section 4).
7. **Bounded by construction.** Work and memory are charged to explicit limits.
8. **No unsafe code, no panics on input, no network, no code from packages.**

## 3. Crates

| Crate | Responsibility |
|---|---|
| `strictinvoice-xml` | Parser adapter, node model, namespaces, positions, document order, limits and the shared work budget |
| `strictinvoice-xpath` | Lexer, parser, syntax tree, static checks, typed evaluator, regular expression translation |
| `strictinvoice-rules` | Two separate modules: `schematron` and `xsd`. Each compiles and runs its own language, from bytes it is given |
| `strictinvoice-package` | ZIP or folder input, archive safety, resource discovery, versions, hashes. It never compiles |
| `strictinvoice` | The only public crate: orchestrates loading, compilation and validation; profiles and report types |

Compilation and evaluation of one language share a syntax tree, so they are
modules in one crate. Inside `strictinvoice-rules`, `schematron` and `xsd` do
not call each other. The facade orders the two stages.

## 4. Allowed dependency graph

This edge list is exact. Any edge not listed is an error.

```text
strictinvoice          -> strictinvoice-package, strictinvoice-rules, strictinvoice-xml
strictinvoice-package  -> strictinvoice-xml
strictinvoice-rules    -> strictinvoice-xpath, strictinvoice-xml
strictinvoice-xpath    -> strictinvoice-xml
strictinvoice-xml      -> (no workspace crate)
```

```text
                    strictinvoice
                   /      |      \
                  v       |       v
 strictinvoice-package    |    strictinvoice-rules
                  |       |       |           |
                  |       |       v           |
                  |       | strictinvoice-xpath
                  |       |       |           |
                  v       v       v           v
                        strictinvoice-xml
```

- `strictinvoice-rules` uses `strictinvoice-xml` **directly**, because the XSD
  module walks the node model and needs no XPath.
- `strictinvoice` does not depend on `strictinvoice-xpath`. Expressions reach
  it only as text and positions from `strictinvoice-rules`.
- `strictinvoice-package` and `strictinvoice-rules` do not know each other. The
  facade hands over file names and bytes.

### External crates

| Crate | May be used only by |
|---|---|
| `roxmltree` | `strictinvoice-xml` |
| `bigdecimal`, `regex` | `strictinvoice-xpath` |
| `zip` (deflate only), `sha2` | `strictinvoice-package` |

No external type appears in a signature of another workspace crate.

### Development tools, never shipped

| Tool | Purpose | May depend on |
|---|---|---|
| `tools/layer-check` | Asserts the edge lists in this section | no workspace crate |
| `tools/oracle-compare` | Records the results of Saxon-HE and Xerces, and compares StrictInvoice with them | `strictinvoice` |
| `tools/test-package` | Builds small packages written for this project | no workspace crate |

### Enforcement

1. `tools/layer-check` reads `cargo metadata` and compares workspace **and**
   external edges with the exact lists above. Dev-dependencies are checked too.
   Workspace edges must all exist. An external crate is added by the milestone
   that first uses it; until then the check names it as not used yet.
2. `deny.toml` lists each inner crate and each external crate above with its
   permitted `wrappers`, as in StrictPDF.
3. CI runs both, with formatting, Clippy and tests. Each check gets a test that
   adds a forbidden edge and expects a failure.

## 5. Lifecycle: loading, compilation, validation

Three crates take part, and each step has one owner. `strictinvoice-package`
and `strictinvoice-rules` never call each other: only the facade sees both.

```text
 ZIP or folder
      |
      v
 [package]  open and check the archive        -> LoadError if unsafe
 [package]  discover, read, hash resources    -> PackageContents
      |
      v
 [facade]   for each resource group:
 [rules]       compile XSD                    -> schema or problems
 [rules]       compile Schematron             -> rules or problems
 [facade]      build one profile entry        -> Ready, Partial, Unavailable
      |
      v
 StrictInvoice  (immutable, reusable)
      |
      v   validate(xml, profile)
 [xml]      parse the invoice
 [rules]    run XSD, then Schematron if XSD succeeded
 [facade]   combine the stages into the report
```

| Step | Owner | Does | Does not |
|---|---|---|---|
| Open | `package` | Checks size, count, depth, names, links, encryption, duplicates and real expanded size | Write to disk |
| Discover | `package` | Finds resource groups, reads their files into memory, records versions and hashes | Interpret rules, XPath or schema components |
| Compile | `rules` | Turns the bytes of one group into a compiled schema and rule set, with a list of problems | Open files or know about ZIPs |
| Assemble | `strictinvoice` | Calls `rules` for each group, reads the guideline identifiers, sets the availability | Parse rule languages |
| Validate | `strictinvoice` | Runs the stages in order and derives the status | Change the loaded state |

**Discovery.** A resource group is one folder with a Schematron file. `package`
takes the role of a `.sch` or `.xsd` file from its name, and that of an `.xml`
file from its root element: Schematron, XSD or code list. A `.sch` file that is
not well-formed still makes a group, so that its profile stays visible. A folder
with schemas but without a Schematron file, such as the CII D22B one, is listed
as unused. Files whose name starts with `._` are ignored, also as evidence for a
version: macOS keeps attributes of other files in them.

**One reading only.** An archive is refused if tools could read it differently:
the headers of an entry disagree, entries overlap, an entry is missing in the
list, or two paths differ only in letter case. ZIP64 is refused too, because no
package within the limits needs it.

**References between files.** `package` hands over each group as a map from file
name to bytes. `rules` resolves `schemaLocation` and `document()` against that
map while compiling. A missing name is therefore a compilation problem of one
profile, not a package error.

Only the needed files are read, about 2 MB for ZUGFeRD 2.5.2. The compiled XSLT
files are ignored. Loading fails as a whole only if the archive is unsafe or
unreadable, a load limit is reached, or no resource group is found.

## 6. Independent profile compilation

Each resource group becomes one profile entry. A problem in one entry never
affects another.

| Availability | Meaning | `validate` |
|---|---|---|
| `Ready` | Every schema construct, rule and assertion compiled | Can return any status |
| `Partial` | Usable, but with at least one compilation problem | `Invalid` or `Incomplete`, never `Valid` |
| `Unavailable` | The group has no readable Schematron root or no readable XSD root | Returns an error naming the reason |

- All three kinds are listed by the loaded validator with their problems.
- `Partial` blocks `Valid` for **every** invoice, even if the unsupported rule
  would not have matched. The report then has one profile-level gap (section 8).
- A missing code list makes the profile `Partial`: assertions using it are
  gaps, and the others still run.
- If the XSD is only partly supported, its stage can report violations but can
  never succeed. Schematron is then not executed.

### Profile identity

The package decides which profiles exist. The identifiers come from its own
data: the code list that the Schematron applies to the invoice's guideline ID
(`GuidelineSpecifiedDocumentContextParameter/ram:ID`). This rule exists in all
five profiles of 2.5.2.

`strictinvoice-rules` reads the identifiers from the compiled rule, and the
facade builds the profile list. A new profile therefore needs no source change.
If no rule has such a code list, the profile gets an ID made from its file path
and is marked as unidentified. If there is one but it cannot be read, or it is
empty, that is also a compilation problem, and the profile is `Partial`.

## 7. Execution policy

```text
parse XML --not well-formed--> Invalid; XSD and Schematron not executed
   |     \--DTD, encoding or limit--> Incomplete; XSD and Schematron not executed
   |
   v
XSD stage --violations--> Invalid; Schematron not executed
   |     \--undecided---> Incomplete; Schematron not executed
   v
Schematron stage -------> Valid, Invalid or Incomplete
```

- **Schematron runs only after the XSD stage has succeeded.** On schema-invalid
  amounts the official transform aborts, so rule results there are not reliable.
- When XSD fails, all violations found are reported, and the Schematron stage is
  recorded as *not executed* with the reason.
- The XSD stage continues after a violation where it can resynchronise safely.
- The report keeps both facts: the status is `Invalid` and the result is marked
  incomplete.

**Consequence:** business-rule failures appear only once the schema violations
are fixed. A missing invoice currency is first reported by the XSD alone.

### Status

| Error-level failure | Gap or stage not executed | Status | Complete |
|---|---|---|---|
| yes | no | `Invalid` | yes |
| yes | yes | `Invalid` | no |
| no | yes | `Incomplete` | no |
| no | no | `Valid` | yes |

Warnings are reported and do not change the status.

## 8. Validation accounting

### Four separate categories

They answer different questions, use different units and are never added
together.

| Category | Question | Unit | Found | In the report |
|---|---|---|---|---|
| Compilation problem | What in the package is not supported? | Source construct | When loading | No; it belongs to the profile |
| Profile gap | Is this profile fully usable? | At most one per report | Derived from the problems | Yes |
| Stage gap | Did this stage run to its end? | At most one per stage | When validating | Yes |
| Check gap and placement gap | Which check on which node has no answer? | One check, or one node in one pattern | When validating | Yes |

- **No category is converted into another.** A compilation problem does not
  create check gaps by itself. One appears only when an unsupported assertion
  belongs to a rule that fires.
- Only check gaps take part in the check invariant, and only placement gaps in
  the placement invariant. Profile and stage gaps take part in neither.
- Each category alone is enough to prevent `Valid`.

| Case | Problem | Profile gap | Stage gap | Check or placement gap |
|---|---|---|---|---|
| Unsupported assertion, its rule fires twice | 1 | 1 | 0 | 2 checks |
| Unsupported assertion, its rule never fires | 1 | 1 | 0 | 0 |
| Unsupported context | 1 | 1 | 0 | 1 placement for each element that reaches it |
| Missing code list, one assertion uses it, fires once | 1 | 1 | 0 | 1 check |
| XSD violations found | 0 | 0 | 1 for Schematron | 0 |
| Dynamic error in one check | 0 | 0 | 0 | 1 check |
| Step limit reached during Schematron | 0 | 0 | 1 | The unfinished checks of the current rule |

### Candidate nodes

**The candidates of every pattern are the elements of the invoice.** This was
verified for all 1,821 context expressions in the five files: 1,818 end in an
element name, and 3 end in `*`, which selects elements only. None contains a
kind test, an attribute step at its end, or the document node.

The official transforms walk the document node, elements and attributes, and
never offer text nodes, comments or processing instructions to a rule. So a context for
those kinds would never fire in the official run either.

A later package could differ. The compiler therefore works out which node kinds
a context can select. **A context that can select anything but elements is
unsupported**, which makes the profile `Partial`. The universe is widened only
together with an engine change and its tests.

### Placement

For each rule and each element, exactly one of these is recorded. Contexts are
tested in file order within a pattern.

| Placement | Meaning |
|---|---|
| Fired | The context matches, and no earlier rule fired |
| No match | The context was tested and does not match |
| Preempted | Not tested, because an earlier rule of the pattern fired |
| Undecided | This context could not be evaluated, or an earlier one could not |
| Not reached | A limit stopped the stage before this test |

After an undecided context, the remaining rules of that pattern are undecided
for that element, because any of them might wrongly fire. This is **one**
placement gap for the element and pattern, however many rules follow.

A rule that never fires is not applicable. Its placements show why: no match,
preempted, undecided or not reached.

### Checks

A check instance is one assertion or report of a rule that fired for one
element.

| Outcome | Meaning |
|---|---|
| Passed | The `assert` test is true, or the `report` test is false |
| Failed | The `assert` test is false, or the `report` test is true |
| Gap | Unsupported, dynamic error, missing resource, or limit reached |

### Invariants

Checked on every run. A violation is an internal error: it is reported as a
stage gap and prevents `Valid`. A fault in the first one is also a problem of the profile.

1. **Source** (at loading): assertions and reports counted in the raw file =
   compiled + unsupported. The same holds for rules and patterns.
2. **Placement**, for each rule: fired + no match + preempted + undecided + not
   reached = number of elements.
3. **Checks**, for each rule: passed + failed + gap = times fired x assertions
   and reports **in the source** of that rule. Unsupported ones are included.
4. **Stage:** if the Schematron stage did not run, all placements and checks are
   zero, and the number of source assertions not executed is recorded. If it ran
   without a stage gap, nothing is *not reached*.
5. **Valid** requires: availability `Ready`, XSD and Schematron stages
   succeeded, and no profile, stage, placement or check gap, and no error-level
   failure.

The raw count in invariant 1 comes from a separate walk over the XML, not from
the compiler, so a rule lost in compilation is detected. `Valid` needs `Ready`
directly, so it does not depend on the profile gap being recorded.

### Evidence that nothing was skipped

Counts for official examples, from the oracle's list of fired rules and the
number of assertions in each:

| Example | Rules in profile | Distinct rules fired | Rule firings | Check instances |
|---|---|---|---|---|
| MINIMUM_Rechnung | 39 | 27 | 27 | 54 |
| BASIC-WL_Einfach | 179 | 45 | 47 | 129 |
| B01 Einfach (BASIC) | 248 | 70 | 71 | 187 |
| E05 Einfach (EN 16931) | 373 | 75 | 108 | 279 |
| E19 Rabatte (EN 16931) | 373 | 97 | 185 | 444 |
| X19 Warenrechnung (EXTENDED) | 982 | 127 | 306 | 679 |

StrictInvoice must reproduce these numbers. In E05, 114 elements in 66 patterns
give 7,524 pairs: 108 fire a rule, and 7,416 match none. A test also removes a
compiled rule on purpose and expects invariant 1 to fail.

### XSD accounting

Every element and attribute is counted as valid, violating or undecided. The
total must equal the number of elements and attributes in the document. Elements
below an unexpected element are undecided.

## 9. Versions and provenance

Two versions are separate facts and are never merged:

| Fact | In this package | Evidence |
|---|---|---|
| ZUGFeRD package release | 2.5.2 | Only names: the ZIP and the documentation files |
| Factur-X schema version | 1.09.2 | Comment and title in each `.sch`, comment in each code list, file names |
| Release and effective date | 2026-08-04 and 2026-09-01 | Comment in each `.sch` |

- A version is either *known*, with its evidence, or *unknown*. Conflicting
  evidence gives *unknown* and lists the candidates.
- A version is never derived from the other one, and never from a hash table
  inside StrictInvoice.

**Fingerprints**

| Fingerprint | Covers | Use |
|---|---|---|
| Archive SHA-256 | The ZIP bytes; absent for a folder | Identifies the exact download |
| Resource-set SHA-256 | Sorted list of relative path and SHA-256 of every file in a resource group | Same value for a ZIP and its extracted folder |
| Resource SHA-256 | Each `.sch`, code list and XSD of the profile | Shows which file changed |

Relative paths start at the folder that holds the schema tree, so an extra root
folder does not change the resource-set value. That is the deepest folder above
the folders of all groups. The list has one line for each file in the order of
the paths, as `shasum -a 256` prints it, so the value can be checked by hand.

The inspected ZIP has SHA-256
`4d35c28b486de495b9db58581b1e5b5e38eeaf83b409e813bd8fe1ace7f7d72e`.

## 10. Limits

| Limit | Value |
|---|---|
| ZIP size; total expanded size | 100 MB; 500 MB |
| ZIP entries; path depth; path length | 5,000; 16; 1,000 bytes |
| One rule, schema or code-list file | 16 MB |
| Invoice size; nodes; depth | 50 MB; 1 million; 64 |
| Attributes of one element; namespace declarations in scope | 256; 256 |
| Assertions per profile | 20,000 |
| Included rule files; expanded elements of a rule file; their nesting | 64; 100,000; 64 |
| Tokens; nesting per expression | 10,000; 64 |
| Calls of XSLT functions inside each other | 32 |
| Weight of one regular expression | 20,000 |
| Evaluation steps per invoice | 500 million |

One sequence holds at most 2 million items, and one number at most about 2,000
digits. An evaluation step is about one node, one item or one byte of text.

The weight of a regular expression estimates the size of its automaton, which
its length does not show: `\d{800}` has seven characters and takes 30 ms to
build. A character or an ASCII class weighs 1; `\d`, `.`, a negated class or one
with a character beyond ASCII weighs 16; a repetition multiplies by its largest
count. The official patterns weigh at most 133. Building the automaton of a
pattern known only at evaluation costs 100 steps for each unit, charged before
it is built; matching costs, beyond the byte of text, one more step for each
byte and each 128 units. Found by fuzzing in M17.

A load limit is a loading error. The limits on entries, paths and sizes hold for
a folder too. A limit reached during validation is a gap.

### Measurements behind the limits

Measured in M10, release build on an x86-64 Mac, one thread, with official
examples whose lines were repeated:

| Invoice | Size | Time | Steps | Memory |
|---|---|---|---|---|
| EXTENDED, 13,000 lines, close to 1 million nodes | 20 MB | 7.2 s | 295 million | 350 MB |
| EN 16931, 15,000 lines | 20 MB | 4.4 s | 156 million | 324 MB |
| BASIC WL, 50,000 tax lines | 15 MB | 4.6 s | 161 million | 340 MB |
| EN 16931, 150,000 notes | 20 MB | 2.2 s | 58 million | 298 MB |

Memory includes the loaded package, about 80 MB. With the official rules the work
grows linearly with the lines, about 22,700 steps for each EXTENDED line, so the
node limit is reached before the step limit: no invoice of the official
profiles within 1 million nodes needs more than about 300 million steps. The step
limit of 500 million leaves room above that, and bounds the time for any other
invoice to roughly 12 seconds on this machine, at about 25 ns for each step.
These limits therefore stay as they were.

Measured again in M17 for a KoSIT configuration, with the XRechnung test-suite
invoice `01.01a-INVOICE_uncefact.xml` whose lines, notes or tax entries were
repeated. Each invoice selects the scenario EN16931 XRechnung (CII) and runs
the CEN and the XRechnung rules. Loading the configuration with both releases
takes about 130 ms. Memory is the largest resident size of the process, which
varied between runs by up to a factor of two for the notes.

| Invoice | Size | Time | Steps | Memory |
|---|---|---|---|---|
| 1 line, as published | 10 KB | 5 ms | 134,000 | 28 MB |
| 1,000 lines | 2.6 MB | 0.7 s | 29 million | 98 MB |
| 4,000 lines | 10 MB | 2.9 s | 115 million | 300 MB |
| 10,500 lines, close to 1 million nodes | 27 MB | 7.5 s | 302 million | 380 MB |
| 11,500 lines | 29 MB | 0.05 s, `Incomplete` (nodes) | | 55 MB |
| 120,000 notes | 26 MB | 5.4 s | 353 million | 370 to 730 MB |
| 30,000 tax entries | 7.8 MB | 3.5 s | 138 million | 170 MB |

Before M17 the work grew with the square of the lines: 5,000 lines took 219
million steps, and about 9,000 lines would have reached the step limit within
the node limit. Two parts of the evaluation were the cause, described under
"Work done once". Since then it grows linearly, about 28,700 steps for each line
and 2,900 for each note, so again the node limit is reached before the step
limit, and no invoice within 1 million nodes needs more than about 360 million
steps. The limits therefore stay as they were.

### Work done once

Within one invoice, a part of an expression that depends neither on the
context element nor on a variable, such as `//ram:IncludedSupplyChainTradeLineItem`
or the list of a code list, is evaluated once and kept, also across rules with
the same expression. A filter of such a part by a comparison with a value from
outside, such as a code-list lookup, and `some $v in part satisfies key = value`
use an index of the text. Where text and the comparison could differ, because a
value is a number or a key has an error, the expression is evaluated without the
index. Kept parts and indexes count against the limit of 2 million items, and
using a kept part costs a step. A kept part used as a condition, counted or
tested with `exists` is not copied: CEN's CII-DT-033 tests a path to all
quantities of the invoice once for each quantity.

The conditions of a step of a rule context above its last step, such as
`rsm:SupplyChainTradeTransaction[ram:ApplicableHeaderTradeSettlement/...]`
above every line in two XRechnung contexts, are kept per element for the
invoice, if they use no variable and no function of the rules. Using a kept
answer costs a step.

The conditions of the last step of a rule context are evaluated for the element
only, as for an XSLT pattern, and not for each ancestor that the step would also
accept. The work of following the steps of a rule context counts as steps.

### Reading XML

`roxmltree` does not recurse on nested elements, but it has no limit on depth,
its work grows with the square of the attributes of an element, and it copies
the namespace declarations in scope. `strictinvoice-xml` therefore runs one
linear pass over the markup first, which enforces the limits above. Attributes,
namespace declarations, comments and processing instructions count as nodes.

- The XML declaration is read by this crate, because the parser does not check
  it and refuses some correct ones.
- Namespace errors that the parser accepts are reported as not well-formed.
- Three correct but very rare constructs are read wrongly by the parser and are
  refused as unsupported, which gives `Incomplete`: a single CR in a text that
  also has a reference, an attribute named `xmlns` with a prefix, and an element
  with the prefix `xml`.
- Comments and processing instructions are not nodes of the model.

## 11. XRechnung

The inspected package has XRechnung examples but no XRechnung rules. Those come
from the KoSIT configuration with the CEN and XRechnung releases that it names,
and the CII D16B schema in the configuration; see
[XRECHNUNG_REVIEW.md](XRECHNUNG_REVIEW.md).

Until M16 this section said that a profile held a list of Schematron resources.
It held one. Since M16 it does hold an ordered list of rule files:

- A ZUGFeRD or Factur-X profile has one rule file, and more than one is still a
  profile problem. Its results are unchanged.
- A profile of a KoSIT scenario has the rule files of its Schematron steps, in
  order. Each runs on its own, with its own accounting, and they share the step
  limit of the invoice.
- The facade loads a KoSIT configuration as a `StrictInvoice` value of its own
  (`load_kosit`). The package crate reads each of the three sources as a
  `Bundle`, with the same checks of its entries; the facade reads
  `scenarios.xml` and compares each step's compiled XSLT, as data, with the
  release's rule file. Scenario matches are compiled as XPath by the rules
  crate (`Condition`). See [API_DESIGN.md](API_DESIGN.md), section 7.

## 12. Out of scope

Reading XML out of PDF files, UBL, creating or repairing invoices, executing
XSLT, downloading packages, and a disk cache.
