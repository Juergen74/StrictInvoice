# StrictInvoice implementation roadmap

**Status:** of 2026-12-17. M1 to M10 are approved; each later milestone needs its own
approval. What is actually done is recorded only in
[IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md).

## Rules for every milestone

- Public tests run without official files. Tests that need the official ZIP
  take its path from the environment and report themselves as skipped without it.
- No package content is committed, including copied expressions in fixtures.
- Formatting, Clippy with warnings denied, tests, the layer check and
  `cargo deny` pass.
- `IMPLEMENTATION_STATUS.md` is updated with what was shown to work.
- Each milestone ends with a review before the next one starts.

## Milestones

### M1. Workspace and oracle tools

- **Layer:** none; tooling only.
- **Scope:** five empty crates, `.gitignore` covering the official ZIP, CI,
  `tools/layer-check`, `deny.toml`, `tools/oracle-compare`.
- **Excludes:** any validation logic.
- **Done when:** the layer check rejects a forbidden workspace edge and a
  forbidden external edge. The oracle tool reproduces the results for the 57
  examples, and the six rows of firing counts in ARCHITECTURE.md, section 8.

### M2. XML core

- **Layer:** `strictinvoice-xml`. **Needs:** M1.
- **Scope:** parser adapter, node model, positions, document order, limits.
- **Excludes:** XPath and XSD knowledge.
- **Done when:** tests cover namespaces, joined text around comments and CDATA,
  white space, byte positions, DTD refusal, depth and node limits. The parser's
  behaviour on deep nesting is measured first, and the parser choice confirmed.

### M3. XPath compilation

- **Layer:** `strictinvoice-xpath`. **Needs:** M2.
- **Scope:** lexer, parser, syntax tree, static checks, regular expression
  dialect.
- **Excludes:** evaluation.
- **Done when:** all 5,153 expressions compile. Every construct listed as not
  used is refused by name and position.

### M4. XPath evaluation

- **Layer:** `strictinvoice-xpath`. **Needs:** M3.
- **Scope:** everything in VALIDATION_REQUIREMENTS.md, sections 4 and 5.
- **Done when:** every row of those sections has a test, including reverse-axis
  positions and the Rust `regex` differences. A generated set of amount
  calculations agrees with Saxon.

### M5. XSD

- **Layer:** `strictinvoice-rules`, module `xsd`. **Needs:** M2.
- **Scope:** the constructs, types and instance rules in section 6.
- **Excludes:** facets and every construct listed as not used.
- **Done when:** results agree with Xerces on all examples, on every lexical row
  in section 6.4, and on generated structural errors for each profile. XSD
  accounting adds up. Unsupported constructs are named.

### M6. Schematron

- **Layer:** `strictinvoice-rules`, module `schematron`. **Needs:** M4.
- **Scope:** compilation, node kinds of contexts, rule placement, code lists,
  generated IDs, guideline identifiers, accounting.
- **Excludes:** opening packages. Input is a map from file name to bytes.
- **Done when:** for EN 16931, fired rules, failures and check counts equal the
  oracle. Each accounting invariant is tested with a deliberate fault that
  breaks it, and each row of the gap table in ARCHITECTURE.md, section 8, has a
  test. A context that selects an attribute, text or comment is refused.

### M7. Package loader

- **Layer:** `strictinvoice-package`. **Needs:** M2.
- **Scope:** archive checks, discovery of resource groups, versions, the three
  fingerprints.
- **Excludes:** compiling or interpreting rules and schemas.
- **Done when:** hostile archives are refused. A renamed ZIP, an extra root
  folder and an extracted folder give the same resource-set hash. Missing or
  conflicting version evidence gives *unknown*.

### M8. Public API with EN 16931

- **Layer:** `strictinvoice`. **Needs:** M5, M6, M7.
- **Scope:** orchestration of loading, compilation and validation; profiles,
  stages, report, provenance.
- **Done when:** results match the oracles end to end for valid and generated
  invalid invoices. Tests show that:
  - a package with an extra, unknown profile works without a code change;
  - one broken profile leaves the others `Ready`;
  - a `Partial` profile never returns `Valid`, even if the unsupported rule does
    not match the invoice;
  - an XSD failure gives `Invalid`, not complete, Schematron not executed.

### M9. All five profiles

- **Needs:** M8.
- **Done when:** all 57 examples match, with generated invalid invoices for
  each profile. A coverage list names every assertion that no test has made
  fail.

### M10. Hardening and first release

- **Needs:** M9.
- **Scope:** fuzzing, benchmarks with large invoices, limit tuning, API review,
  README, and tests on Windows, in CI or at least documented.
- **Done when:** fuzzing finds no panic or hang in an agreed time, and limits
  are based on measurements.

### M11. XRechnung design review

- **Needs:** M10 and a separate approval.
- **Scope:** a report first, covering KoSIT and CEN packages, CII D16B, the IBAN
  function and more than one Schematron file per profile. UBL is a later
  decision.

M5 and M7 need only M2, so they can be done before M3 if that suits the work.
