# Changelog

All notable changes to the public crate `strictinvoice`. The version follows
[Semantic Versioning](https://semver.org/). Only `strictinvoice` is public API;
the other crates of the workspace are internal.

## 1.0.0 – 2026-12-18

The first release. It is published on GitHub only, not on crates.io.

### Validation

- ZUGFeRD 2.5.2 and Factur-X with the profiles MINIMUM, BASIC WL, BASIC,
  EN 16931 and EXTENDED, from the official FeRD package that the caller loads
  as a ZIP file or folder (`StrictInvoice::load_package`).
- XRechnung 3.0.2 and EN 16931 in the CII syntax, from the KoSIT validator
  configuration of 2026-08-31, the CEN CII Schematron release 1.3.16 and the
  XRechnung Schematron release 2.6.0 that the caller loads
  (`StrictInvoice::load_kosit`). The scenario is selected as KoSIT does
  (`validate_scenario`), with its custom levels and acceptance.
- Native Rust only: an XML core, an XPath 2.0 subset with the XSLT functions the
  official rules use, an XSD validator and a Schematron engine. No Java, no
  Python, no external Schematron tool, no network and no unsafe code.

### Results

- Three outcomes: `Valid`, `Invalid` and `Incomplete`. An invoice is `Valid`
  only if every check has an answer; an unsupported construct, a rule that
  cannot be evaluated or a reached limit gives `Incomplete` with a gap that
  names the rule, the place and the reason.
- Findings with rule IDs, severities (including `Information`), locations and
  messages; an accounting of every rule file, rule placement and check; the
  provenance and SHA-256 of every loaded file.
- Explicit limits for package size, invoice size, number of nodes and the work
  of the rules (`Limits`), based on measurements.

### Verification

- ZUGFeRD: equal to the official process (Xerces and Saxon-HE running the
  official files) for all 57 examples and about 65,800 altered copies in all
  five profiles, apart from three documented places where the XPath standard
  allows either answer.
- XRechnung: equal to the KoSIT validator 1.6.3 for 60 official CII invoices
  and about 32,000 altered copies, apart from the known differences in
  `docs/VALIDATION_REQUIREMENTS.md`, section 9.2, which give `Incomplete`.
- Fuzzed: XML, XPath, package loading, validation and KoSIT validation.

### Not included

- UBL. UBL invoices give `Incomplete`; see `docs/UBL_FEASIBILITY.md`.
- Other versions of the official packages than those named above.
- Reading the XML out of a PDF, creating or repairing invoices, and downloading
  packages.
- No official schema, Schematron file, code list or example invoice is
  contained or distributed.
