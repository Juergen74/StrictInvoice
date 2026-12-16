# StrictInvoice architecture

**Status:** proposal of 2026-12-16, refined after the architecture review. No
code exists. Companion documents: [API_DESIGN.md](API_DESIGN.md),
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
| `strictinvoice-rules` | Two separate modules: `schematron` and `xsd`. Each compiles and runs its own language |
| `strictinvoice-package` | ZIP or folder input, archive safety, resource discovery, versions, hashes |
| `strictinvoice` | The only public crate: profiles, orchestration, accounting, report types |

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
| `tools/oracle-compare` | Compares results with Saxon-HE and Xerces | `strictinvoice` |
| `tools/test-package` | Builds small packages written for this project | no workspace crate |

### Enforcement

1. `tools/layer-check` reads `cargo metadata` and compares workspace **and**
   external edges with the exact lists above. Dev-dependencies are checked too.
2. `deny.toml` lists each inner crate and each external crate above with its
   permitted `wrappers`, as in StrictPDF.
3. CI runs both, with formatting, Clippy and tests. Each check gets a test that
   adds a forbidden edge and expects a failure.

## 5. Package loading

1. Check the archive before reading entries: size, count, depth, names, links,
   encryption, duplicate names, declared and actual expanded size.
2. Read only the needed files into memory, about 2 MB for ZUGFeRD 2.5.2.
   Nothing is written to disk. An already extracted folder is also accepted.
3. Group resources by content: a Schematron root, the code list it names, and
   one XSD root whose imports all resolve in the same folder.
4. Compile every group on its own (section 6).
5. Record versions and hashes (section 9).

The compiled XSLT files in the package are ignored. Loading fails as a whole
only if the archive is unsafe or unreadable, a load limit is reached, or no
resource group is found.

## 6. Independent profile compilation

Each resource group becomes one profile entry. A problem in one entry never
affects another.

| Availability | Meaning | `validate` |
|---|---|---|
| `Ready` | Every schema construct, rule and assertion compiled | Can return any status |
| `Partial` | Usable, but at least one construct is unsupported or one resource is missing | `Invalid` or `Incomplete`, never `Valid` |
| `Unavailable` | No XSD root or no Schematron root could be read | Returns an error naming the reason |

- All three kinds are listed by the loaded validator with their problems.
- `Partial` blocks `Valid` for **every** invoice, even if the unsupported rule
  would not have matched. The facade adds a profile-level gap for it.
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
If no identifier can be read, the profile gets an ID made from its file path and
is marked as unidentified.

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

### Units

A **check instance** is one assertion or report, evaluated for one node by the
rule that fired for that node in one pattern. A node can be handled once in each
pattern.

| Outcome | Meaning |
|---|---|
| Passed | The `assert` test is true, or the `report` test is false |
| Failed | The `assert` test is false, or the `report` test is true |
| Gap | No reliable answer: unsupported, dynamic error, missing resource or limit |

What does not apply is also counted:

| Record | Meaning |
|---|---|
| Not matched | A rule whose context matched no node in this invoice |
| Shadowed | A node that also matches a later rule, after an earlier one fired in the same pattern |
| Undecided placement | A node for which an earlier context could not be evaluated, so the firing rule is unknown |
| Not executed | A whole stage that did not run, with its reason and assertion count |

Undecided placement is a gap. The remaining rules of that pattern are not run
for that node, because any of them might be wrong.

### Invariants

The engine checks these on every run. A violation is an internal error gap.

1. **Source:** assertions and reports counted in the raw file = compiled +
   unsupported.
2. **Placement:** for each pattern, candidate nodes = fired + no match +
   undecided. Candidates are the document node, elements and attributes.
3. **Checks:** for each fired rule and node, passed + failed + gap = number of
   assertions and reports in that rule.
4. **Rules:** every rule is fired at least once, not matched, only shadowed,
   affected by an undecided placement, or in a stage not executed.
5. **Valid:** no unsupported item, undecided placement, gap, error-level
   failure or stage not executed.

The raw count in invariant 1 comes from a separate walk over the XML, not from
the compiler, so a rule lost in compilation is detected.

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

StrictInvoice must reproduce these numbers. A test also removes a compiled rule
on purpose and expects invariant 1 to fail.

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
| Resource-set SHA-256 | Sorted list of relative path and SHA-256 of every used file | Same value for a ZIP and its extracted folder |
| Resource SHA-256 | Each `.sch`, code list and XSD of the profile | Shows which file changed |

Relative paths start at the folder that holds the schema tree, so an extra root
folder does not change the resource-set value. The inspected ZIP has SHA-256
`4d35c28b486de495b9db58581b1e5b5e38eeaf83b409e813bd8fe1ace7f7d72e`.

## 10. Limits

| Limit | Start value |
|---|---|
| ZIP size; total expanded size | 100 MB; 500 MB |
| ZIP entries; path depth | 5,000; 16 |
| One rule, schema or code-list file | 16 MB |
| Invoice size; nodes; depth | 50 MB; 1 million; 64 |
| Assertions per profile | 20,000 |
| Tokens; nesting per expression | 10,000; 64 |
| Evaluation steps per invoice | 500 million |

These are assumptions to be tuned by measurement. A load limit is a loading
error. A limit reached during validation is a gap.

## 11. Later: XRechnung

The inspected package has XRechnung examples but no XRechnung rules. Those need
the KoSIT and CEN packages, CII D16B schemas, and Schematron features absent
here (`phase`, `include`, `value-of`, an XSLT function). It starts with its own
design review. Nothing in the crates above may assume one rule file per profile
in a way that blocks it: a profile holds a **list** of Schematron resources,
which has one entry today.

## 12. Out of scope

Reading XML out of PDF files, UBL, creating or repairing invoices, executing
XSLT, downloading packages, and a disk cache.
