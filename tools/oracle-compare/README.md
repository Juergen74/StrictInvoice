# oracle-compare

Runs the official validation files on the official examples, and compares the
results with a recorded baseline. Development only. There is no StrictInvoice
validator yet, so the baseline describes the official process alone.

| Variable | Meaning |
|---|---|
| `STRICTINVOICE_ZUGFERD_PACKAGE` | Path of the official ZUGFeRD 2.5.2 ZIP |
| `STRICTINVOICE_SAXON_DIR` | Folder with `Saxon-HE-12.9.jar`, `xmlresolver-5.3.3.jar` and `xmlresolver-5.3.3-data.jar` |
| `STRICTINVOICE_JAVA` | Optional path of `java`, version 17 or later |

```bash
cargo run -p oracle-compare -- check
cargo run -p oracle-compare -- record
cargo test -p oracle-compare
```

`check` fails on any difference. `record` writes the baseline again, but only if
the 57 examples and the documented counts still hold. The test does the check
twice. Without the first variable it prints `SKIPPED`; with it, a missing Saxon
or Java is a failure.

The ZIP is read in memory. The baseline holds names, hashes, counts and rule
IDs, never package content.
