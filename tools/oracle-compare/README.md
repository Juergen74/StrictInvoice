# oracle-compare

Runs the official validation files on the official examples, and compares the
results with a recorded baseline. The baseline describes the official process
alone. The test `end_to_end` compares StrictInvoice with that process, for the
examples of all five profiles and about 65,800 altered copies of them. If Saxon
stops with an error, it compares the error code and not the place. Development
only.

| Variable | Meaning |
|---|---|
| `STRICTINVOICE_ZUGFERD_PACKAGE` | Path of the official ZUGFeRD 2.5.2 ZIP |
| `STRICTINVOICE_SAXON_DIR` | Folder with `Saxon-HE-12.9.jar`, `xmlresolver-5.3.3.jar` and `xmlresolver-5.3.3-data.jar` |
| `STRICTINVOICE_JAVA` | Optional path of `java`, version 17 or later |

```bash
cargo run -p oracle-compare -- check
cargo run -p oracle-compare -- record
cargo run -p oracle-compare -- coverage
cargo test -p oracle-compare
```

`check` fails on any difference. `record` writes the baseline again, but only if
the 57 examples and the documented counts still hold. The test `official_package`
does the check twice.

`coverage` does the same comparison as `end_to_end`. It shows every difference, or
writes `baseline/coverage.tsv` if all results are equal. This is the list of rules
that did not fail in any invoice for which both processes have a complete result.
Invoices where Saxon stopped with an error are counted separately, because the
outcome of their rules is not known.

`baseline/known-differences.tsv` is written by hand. It names each gap that the
XPath standard allows where Saxon has a result: invoice, rule, place and error
code. Both commands fail if one of them is missing or another one is found. `end_to_end` fails if the list changes. Both take about six
minutes.

Without the first variable the tests print `SKIPPED`; with it, a missing Saxon or
Java is a failure.

The ZIP is read in memory, and altered copies are never written to disk. The files
in `baseline` hold names, hashes, counts, line numbers, rule IDs, element paths
and error codes, never package content.

## XRechnung: the KoSIT validator

`KositRun.java` runs the KoSIT validator, with the official XRechnung
configuration, as a comparison oracle. It is never part of StrictInvoice.

| Variable | Meaning |
|---|---|
| `STRICTINVOICE_KOSIT_VALIDATOR` | Path of `validator-1.6.3-standalone.jar` |
| `STRICTINVOICE_KOSIT_CONFIGURATION` | Path of `xrechnung-3.0.2-validator-configuration-2026-08-31.zip` |
| `STRICTINVOICE_XRECHNUNG_TESTSUITE` | Path of `xrechnung-3.0.2-testsuite-2026-08-31.zip` |
| `STRICTINVOICE_CEN_CII` | Path of the CEN CII release 1.3.16 ZIP |
| `STRICTINVOICE_ZUGFERD_PACKAGE` | As above, for its four XRechnung examples |
| `STRICTINVOICE_XRECHNUNG_SCHEMATRON` | Path of the XRechnung Schematron release 2.6.0 ZIP, for `kosit-altered` |

```bash
cargo run -p oracle-compare -- kosit-check
cargo run -p oracle-compare -- kosit-record
cargo run -p oracle-compare -- kosit-reports /some/local/folder
cargo run --release -p oracle-compare -- kosit-altered
cargo test --release -p oracle-compare --test kosit_end_to_end
```

The sources and hashes of these files are in `docs/XRECHNUNG_REVIEW.md`,
section 2, and `docs/VALIDATION_REQUIREMENTS.md`, section 9. The configuration
is unpacked into a temporary folder, because the validator loads it from files,
and deleted afterwards. The invoices and their altered copies stay in memory.

`kosit-record` writes `baseline/kosit-xrechnung-2026-08-31.tsv`, but only if the
claims K0 to K9 of `VALIDATION_REQUIREMENTS.md`, section 9, hold. `kosit-check`
and the test `kosit_baseline` fail on any difference. `kosit-reports` also
writes each complete report to the folder given, for inspection; never put that
folder in the repository. Without the first variable the test prints `SKIPPED`;
with it, a missing file is a failure.

`kosit-altered` and the test `kosit_end_to_end` compare StrictInvoice, loaded
with `load_kosit`, with KoSIT on the 60 official CII invoices and about 32,000
altered copies of them, made in memory as for `end_to_end`
(`VALIDATION_REQUIREMENTS.md`, section 9.2). KoSIT runs once, in one Java
process, and prints each copy as a difference to its invoice, with KoSIT's
matches, scenario, messages and acceptance; nothing is written to disk. The
command prints every difference, or, if there is none, writes
`baseline/kosit-coverage.tsv`: the checks that failed in no copy, and lists the
copies whose schema step was compared by its outcome only and whose numbers of
schema findings differ, with both numbers.
`baseline/kosit-known-differences.tsv` is written by hand and names each check
with a dynamic error, by step, error code and number of copies. The test fails
on any other difference, or if either file would change. It takes about three
minutes with a release build. Without the KoSIT variable it prints `SKIPPED`.

## XRechnung: the XSLT functions

`functions-record` runs the three XSLT functions of the XRechnung rules that a
rule reaches, `xr:checkIBAN`, `u:slack` and `u:decimalOrZero`, in Saxon on 1,100
values made by a fixed generator: valid and broken IBANs of twelve countries
with spaces, tabs, line feeds and lower case, decimals at and beyond the bounds
of the slack, and values that cannot be cast. Saxon runs the compiled XSLT of
the release as the release ships it, through a small stylesheet written by
this tool that imports it; both it and the values are written to a temporary
folder that is deleted afterwards.

| Variable | Meaning |
|---|---|
| `STRICTINVOICE_XRECHNUNG_SCHEMATRON_FOLDER` | The extracted XRechnung Schematron release 2.6.0 |
| `STRICTINVOICE_SAXON_DIR`, `STRICTINVOICE_JAVA` | As above |

```bash
cargo run -p oracle-compare -- functions-check
cargo run -p oracle-compare -- functions-record
```

`baseline/xrechnung-functions-2.6.0.tsv` holds the three calling expressions,
and for each case the generated values and Saxon's result or error code. It
holds no official content. The test `official_functions` of
`strictinvoice-rules` compares StrictInvoice with it.
