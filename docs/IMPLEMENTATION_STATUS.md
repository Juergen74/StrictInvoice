# StrictInvoice implementation status

This file is the authoritative record of what actually exists.
Last updated: 2026-12-16.

## Completed work

| Work | Result |
|---|---|
| Requirements investigation of ZUGFeRD 2.5.2 | Recorded in [VALIDATION_REQUIREMENTS.md](VALIDATION_REQUIREMENTS.md) |
| Architecture and API proposal, refined after two reviews | [ARCHITECTURE.md](ARCHITECTURE.md), [API_DESIGN.md](API_DESIGN.md), [IMPLEMENTATION_ROADMAP.md](IMPLEMENTATION_ROADMAP.md) |

The measurements for these documents were made with temporary scripts. M1
repeats the example results and the six rows of counts with a tool in the
repository.

## Implementation

There is **no validator**. `strictinvoice-xml` can read XML, and
`strictinvoice-xpath` can compile expressions but not evaluate them. The other
three library crates contain no code, only their names, purposes and documented
dependencies.

| Area | Status |
|---|---|
| Workspace and tooling (M1) | Implemented |
| XML core (M2) | Implemented |
| XPath compilation (M3) | Implemented, awaiting review |
| XPath evaluation (M4) | Not yet implemented |
| XSD (M5) | Not yet implemented |
| Schematron (M6) | Not yet implemented |
| Package loader (M7) | Not yet implemented |
| Public API (M8) | Not yet implemented |
| Remaining profiles (M9) | Not yet implemented |
| Hardening (M10) | Not yet implemented |
| XRechnung (M11) | Not yet implemented |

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
- `tools/test-package`. Nothing needs it before the package loader.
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

- The shared work budget. Nothing uses it before XPath evaluation (M4).
- Encodings other than UTF-8, and XML 1.1.
- A repeatable comparison with Xerces on official files. `oracle-compare` may
  use only the public crate, which has no API yet.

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

- Evaluation (M4), and the node kinds that a rule context can select (M6).
- A repeatable comparison with Saxon in the repository.
