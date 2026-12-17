# Fuzzing

Coverage-guided fuzzing with [cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz)
and libFuzzer. It needs a nightly toolchain, so it is a separate Cargo workspace
outside the main one: the libraries, the normal workflow and CI stay on stable.

| Target | Input | Accepted results |
|---|---|---|
| `xml` | Any bytes, read as XML | Any document or error. The tree is walked and its text read |
| `xpath` | An expression, then a zero byte and an optional document | Any compile or evaluation error. Evaluated for up to 50 elements without a cache and twice with one, which must give the same result unless a limit is reached |
| `package` | Any bytes, loaded as a ZIP package | Any load error. A package that loads validates a small invoice with each profile |
| `validate` | Any bytes, validated as an invoice of the official package | `Valid`, `Invalid` or `Incomplete`, but `Valid` only with an answer for everything, and each status consistent with failures, gaps and stages |

A failure is a panic, including the assertions above, an input that takes more
than 10 seconds, or more than 4 GB of memory. `Invalid` or `Incomplete` for
malformed input is never a failure. The checks are in `checks/`, which builds on
stable.

## Running a campaign

```bash
rustup toolchain install nightly --profile minimal
cargo install cargo-fuzz --locked
STRICTINVOICE_ZUGFERD_PACKAGE=/path/ZUGFeRD_2.5.2_DE.zip ./campaign.sh 3600
```

`campaign.sh` runs the four targets at the same time, each in its own processes,
so that one failing target does not stop the others. libFuzzer goes on after a
failure (`-ignore_crashes`, `-ignore_timeouts`, `-ignore_ooms`) and keeps each
failing input in `artifacts/<target>/`. `campaign/info.txt` records the commit,
the toolchain, the cargo-fuzz version and all libFuzzer options; the logs are
next to it.

The corpora in `corpus/<target>/` are local and never committed, because the
seeds come from the official package: its examples for `xml` and `validate`, the
expressions of its Schematron files for `xpath`, and two of its profile folders
as ZIP files for `package`.

## Findings

Each failing input is minimised (`cargo +nightly fuzz tmin <target> <input>`),
checked to contain no content of the official package, and committed in
`regressions/<target>/`. CI replays all of them on stable:

```bash
cargo test --manifest-path fuzz/Cargo.toml -p checks --locked
```

Inputs of `validate` need `STRICTINVOICE_ZUGFERD_PACKAGE` and are skipped
without it, with a message.

A campaign of one hour per target is a bounded test. It finds some defects, and
does not show that there are no others.
