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

There is **no validator**. The five library crates contain no code, only their
names, purposes and documented dependencies.

| Area | Status |
|---|---|
| Workspace and tooling (M1) | Implemented, awaiting review |
| XML core (M2) | Not yet implemented |
| XPath compilation (M3) | Not yet implemented |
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
| Workspace | Five crates with the seven documented edges, and two tools. No external crate is used by a library crate |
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
