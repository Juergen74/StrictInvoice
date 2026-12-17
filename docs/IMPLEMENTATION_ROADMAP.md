# StrictInvoice implementation roadmap

**Status:** of 2026-12-17. M1 to M13 are approved; each later milestone needs its own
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

## XRechnung milestones

**Status:** the plan was reviewed, and M12 and M13 approved, on 2026-12-17. M14
to M17 each still need their own approval. The owner decided on
2026-12-17 to add XRechnung for CII as a validation target. The decisions on
the M11 report, in [XRECHNUNG_REVIEW.md](XRECHNUNG_REVIEW.md), section 9, apply
to all of these milestones.

Rules for every XRechnung milestone, in addition to those above:

- Factur-X and ZUGFeRD results stay exactly as they are. The M9 comparison runs
  unchanged at the end of each milestone.
- Only the versions the KoSIT configuration names are used: today CEN 1.3.16
  and XRechnung Schematron 2.6.0. Newer CEN rules are never substituted.
- Every newly supported construct is listed in VALIDATION_REQUIREMENTS.md with
  its tests. Anything else stays unsupported by name, and when reachable it
  prevents `Valid`.
- No change makes `Valid` easier to reach. UBL stays out of scope.

### M12. Official KoSIT baseline

- **Needs:** M11 and a separate approval.
- **Scope:** extend the development oracle to run the KoSIT validator 1.6.3
  with the configuration of 2026-08-31, never at runtime. Run it on the
  official examples and on generated variants, and record, as observed facts:
  scenario selection (including no match and several guideline IDs), what
  happens after an XSD error, how a dynamic error is reported, the level of
  each message before and after overrides, and the acceptance. Store a compact
  baseline, as for M1, with for each invoice: the selected scenario and the
  guideline ID, including the cases where none matches; the finding IDs with
  their levels before and after overrides; the counts; and the final
  acceptance. Complete reports are not stored.
- **Done when:** VALIDATION_REQUIREMENTS.md has a section on these semantics,
  each marked as verified with the validator, and the baseline can be
  regenerated with one command.

### M13. CII D16B schema

- **Needs:** M12.
- **Scope:** the constructs D16B needs: `version` on `xs:schema`, `fixed`
  attribute values, `minLength` and `maxLength`, and the types `anyURI`, `date`
  and `dateTime`, with lexical rules measured against Xerces and libxml2 as in
  M5.
- **Done when:** the D16B schema compiles without problems, and the XSD results
  for the baseline invoices equal KoSIT's schema step.

### M14. Schematron for CEN and XRechnung

- **Needs:** M12. Can run beside M13.
- **Scope:** `include` within one release, phases (only the case where all
  patterns are active), abstract patterns and their parameters, `let` in the
  schema and in patterns (global, in dependency order, cycles refused), the
  flags `fatal` and `information`, `flag` on rules, `value-of` and `name` in
  messages, relative and union rule contexts, and variables in contexts.
  CII-SR-282 follows KoSIT and is recorded as a deviation; any other duplicated
  parameter is a problem.
- **Done when:** both rule files compile with no Schematron-level problem left,
  and the accounting invariants hold for them. Rule placement equals the
  baseline's fired rules for every context that compiles; a context that
  still needs an XPath feature of M15 is a listed, counted placement gap, never
  a silent no-match.

### M15. XPath additions and XSLT functions

- **Needs:** M14.
- **Scope:** first a census of every expression of both files, as in M3. Then
  the XPath features it finds, and the static dependency graph of the XSLT
  functions and global variables. It starts from every rule context,
  assertion, report, message and `let`, and follows calls and variable
  references through functions and variables, so a function reached only
  through another function or a variable counts as reachable. Unreachable
  functions are recorded and do not make the profile `Partial`; every
  reachable dependency is compiled and accounted for, and runs in a documented
  subset (`xsl:function` with
  typed parameters, `xsl:variable`, `xsl:sequence`, `xsl:choose`), within the
  step and item limits, with recursion bounded by them.
- **Done when:** both files compile without problems, rule placement equals
  the baseline's fired rules for every context, a test shows that a
  function reachable only through another function or a variable is treated
  as reachable, and the IBAN function
  and the other reachable functions equal Saxon on generated values.

### M16. KoSIT scenarios

- **Needs:** M13, M14 and M15.
- **Scope:** loading the configuration together with the CEN and XRechnung
  releases, with their versions checked against the configuration and all
  fingerprints recorded. The four CII scenarios with their selection order and
  severity overrides. A profile with several Schematron files, each with its
  own accounting. `Severity::Information`, the original and effective severity
  of a finding, and `Valid` as KoSIT's acceptance. A KoSIT configuration is
  loaded as its own `StrictInvoice` value. The public API additions get their
  own review in this milestone, and ARCHITECTURE.md section 11 is corrected.
- **Done when:** for every baseline invoice, the selected scenario, the
  finding IDs with their levels and the acceptance equal the M12 baseline, or
  are a listed known difference.

### M17. Comparison and hardening for XRechnung

- **Needs:** M16.
- **Scope:** the comparison of M9 for the four CII scenarios with altered
  copies, measurements of time and memory, fuzzing of the new paths, the
  README and the status.
- **Done when:** all results equal KoSIT apart from listed known differences,
  and limits are based on measurements. A decision on UBL follows separately.

M5 and M7 need only M2, so they can be done before M3 if that suits the work.
