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
that no invoice made fail. `end_to_end` fails if the list changes. Both take about six
minutes.

Without the first variable the tests print `SKIPPED`; with it, a missing Saxon or
Java is a failure.

The ZIP is read in memory, and altered copies are never written to disk. Both files
in `baseline` hold names, hashes, counts, line numbers and rule IDs, never package
content.
