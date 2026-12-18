# StrictInvoice

Strict validation of electronic invoices in Rust: ZUGFeRD and Factur-X with the
profiles MINIMUM, BASIC WL, BASIC, EN 16931 and EXTENDED, and XRechnung and
EN 16931 in the CII syntax with the KoSIT configuration. It needs no Java, no
Python and no external Schematron tool.

**Strict** means: an invoice is `Valid` only if every check of the official rules
has an answer. A rule that cannot be evaluated, a construct that is not
supported, or a limit that is reached never gives `Valid`. It gives `Incomplete`,
and the report says which rule, where, and why.

## Install

Version 1.0.0 is released on GitHub only, not on crates.io. Add it as a Git
dependency with its tag:

```toml
[dependencies]
strictinvoice = { git = "https://github.com/Juergen74/StrictInvoice", tag = "v1.0.0" }
```

Only the crate `strictinvoice` is public API. The other crates of the workspace
are internal and may change in any release. Changes are listed in
[CHANGELOG.md](CHANGELOG.md).

## What you need

StrictInvoice does not contain or distribute the official schemas, Schematron
files or code lists. You load the official validation package yourself, for
example the ZUGFeRD 2.5.2 ZIP from FeRD, as a ZIP file or an extracted folder.

## Use

```rust
use strictinvoice::{ProfileId, StrictInvoice, ValidationStatus};

let validator = StrictInvoice::load_package("ZUGFeRD_2.5.2_DE.zip")?;
let xml = std::fs::read("invoice.xml")?;
let report = validator.validate(&xml, &ProfileId::EN16931)?;
match report.status() {
    ValidationStatus::Valid => println!("valid"),
    ValidationStatus::Invalid => {
        report.failures().iter().for_each(|failure| println!("{failure}"));
    }
    _ => report.gaps().iter().for_each(|gap| println!("{gap}")),
}
```

The caller chooses the profile. The profile named in the invoice is checked by
the rules, and never used to pick other rules. A loaded `StrictInvoice` can be
shared between threads.

### XRechnung

XRechnung rules are not in the ZUGFeRD package. They come from three files that
you load yourself: the KoSIT validator configuration for XRechnung 3.0.2 of
2026-08-31, the CEN CII Schematron release 1.3.16 and the XRechnung Schematron
release 2.6.0, each a ZIP file or a folder. Only exactly these versions load;
another combination is refused, never replaced by newer rules.

```rust
use strictinvoice::StrictInvoice;

let validator = StrictInvoice::load_kosit(
    "xrechnung-3.0.2-validator-configuration-2026-08-31.zip",
    "en16931-cii-1.3.16.zip",
    "xrechnung-3.0.2-schematron-2.6.0.zip",
)?;
let report = validator.validate_scenario(&std::fs::read("invoice.xml")?)?;
```

The scenario is chosen from the invoice as KoSIT chooses it: EN 16931,
XRechnung, XRechnung Extension or XRechnung CVD, in CII. `Valid` means that
KoSIT accepts the invoice. UBL invoices are not supported and give
`Incomplete`.

| Status | Meaning |
|---|---|
| `Valid` | Well-formed, schema-valid, and no rule failed with an error. Every check has an answer |
| `Invalid` | At least one error: not well-formed, a schema violation, or a failed rule |
| `Incomplete` | No error was found, but some check has no answer |

Warnings are reported and do not change the status. The rules run only after the
schema validation has passed, as in the official process. The report counts
every rule: how often it was placed, passed, failed or left without an answer.

## Limits

Each invoice is validated within limits, so that hostile input cannot take
unbounded time or memory. Reaching a limit gives `Incomplete`, never `Valid`.
`Limits` changes them, for loading and for every validation:

```rust
use strictinvoice::{Limits, StrictInvoice};

let limits = Limits::default().with_max_xml_bytes(5_000_000).with_max_steps(50_000_000);
let validator = StrictInvoice::load_package_with_limits("ZUGFeRD_2.5.2_DE.zip", limits)?;
```

The defaults and the measurements behind them are in
[ARCHITECTURE.md, section 10](docs/ARCHITECTURE.md#10-limits).

## How it was checked

The results are compared with the official process (Xerces and Saxon-HE running
the official files) for all 57 examples of the package and about 65,800 altered
copies of them, in all five profiles. Every result is the same, except three
documented places where the XPath standard allows either answer.

For XRechnung, the results are compared with the KoSIT validator 1.6.3 for 60
official CII invoices and about 32,000 altered copies of them. Scenario, every
rule message and the acceptance are the same. The known differences are listed
in [VALIDATION_REQUIREMENTS.md, section 9.2](docs/VALIDATION_REQUIREMENTS.md#92-strictinvoice-against-kosit-on-altered-copies-m17):
where Saxon stops a step on a type error, StrictInvoice reports the one check as
a gap and is never `Valid`. These comparisons
run locally, because the official files may not be put in the repository.
[IMPLEMENTATION_STATUS.md](docs/IMPLEMENTATION_STATUS.md) records what exists
and how each part was tested.

## Not supported

- XRechnung and EN 16931 in UBL (see
  [UBL_FEASIBILITY.md](docs/UBL_FEASIBILITY.md)), and other versions of the KoSIT configuration
  or the releases than those above.
- `xsi:type` in an invoice gives `Incomplete`.
- Out of scope: reading the XML out of a PDF file (pass the XML itself),
  creating or repairing invoices, and downloading packages.

## Development

Rust 1.95 or later. CI runs formatting, Clippy and the tests on Linux with Rust
1.95.0 and stable, the tests on Windows, `cargo deny`, and a check of the
allowed dependencies between the crates.

```bash
cargo test --workspace
```

Tests that need the official package print `SKIPPED` without it. To run them,
set `STRICTINVOICE_ZUGFERD_FOLDER` to the extracted package and
`STRICTINVOICE_ZUGFERD_PACKAGE` to the ZIP. The comparison with the official
process is described in [tools/oracle-compare](tools/oracle-compare/README.md).

| Document | Content |
|---|---|
| [ARCHITECTURE.md](docs/ARCHITECTURE.md) | Crates, execution policy, accounting, limits |
| [API_DESIGN.md](docs/API_DESIGN.md) | The public API |
| [VALIDATION_REQUIREMENTS.md](docs/VALIDATION_REQUIREMENTS.md) | What the official package needs, and the supported XPath |
| [IMPLEMENTATION_ROADMAP.md](docs/IMPLEMENTATION_ROADMAP.md) | Milestones |
| [IMPLEMENTATION_STATUS.md](docs/IMPLEMENTATION_STATUS.md) | What exists and how it was tested |
| [XRECHNUNG_REVIEW.md](docs/XRECHNUNG_REVIEW.md) | What XRechnung support would require, for decision |

## Licence

MIT, see [LICENSE](LICENSE).
