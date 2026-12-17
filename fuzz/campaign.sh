#!/bin/sh
# Runs one bounded fuzzing campaign: each target in its own process, so that one
# failing target does not stop the others. Every crash, timeout and memory
# failure is kept in artifacts/<target>/, and the campaign goes on.
#
#   STRICTINVOICE_ZUGFERD_PACKAGE=/path/ZUGFeRD_2.5.2_DE.zip ./campaign.sh [seconds [target...]]
#
# The target kosit also needs STRICTINVOICE_KOSIT_CONFIGURATION,
# STRICTINVOICE_CEN_CII and STRICTINVOICE_XRECHNUNG_SCHEMATRON.
#
# Corpora in corpus/<target>/ and the results in campaign/ stay local.
set -eu
cd "$(dirname "$0")"

SECONDS_PER_TARGET=${1:-3600}
[ $# -gt 0 ] && shift
TARGETS=${*:-xml xpath package validate kosit}
TIMEOUT=10       # seconds for one input; more is a finding
MEMORY=4096      # MB for one process; more is a finding
FORKS=2          # processes for each target

case " $TARGETS " in
    *" validate "*) : "${STRICTINVOICE_ZUGFERD_PACKAGE:?the validate target needs the official package}" ;;
esac
case " $TARGETS " in
    *" kosit "*)
        : "${STRICTINVOICE_KOSIT_CONFIGURATION:?the kosit target needs the KoSIT configuration}"
        : "${STRICTINVOICE_CEN_CII:?the kosit target needs the CEN release}"
        : "${STRICTINVOICE_XRECHNUNG_SCHEMATRON:?the kosit target needs the XRechnung release}"
        ;;
esac

# The campaign itself: no core files, and no file over 2 GB.
ulimit -c 0
ulimit -f 4194304

mkdir -p campaign
{
    echo "targets: $TARGETS"
    echo "started: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
    echo "commit: $(git rev-parse HEAD) $(git diff --quiet HEAD -- .. && echo clean || echo modified)"
    echo "host: $(uname -sm)"
    echo "toolchain: $(rustc +nightly --version)"
    echo "cargo-fuzz: $(cargo fuzz --version)"
    echo "build: cargo +nightly fuzz build -O (release, debug assertions, AddressSanitizer)"
    echo "seconds per target: $SECONDS_PER_TARGET; forks: $FORKS"
    echo "libFuzzer: -timeout=$TIMEOUT -rss_limit_mb=$MEMORY -malloc_limit_mb=$MEMORY" \
        "-ignore_crashes=1 -ignore_timeouts=1 -ignore_ooms=1, -max_len per target"
} > campaign/info.txt

cargo +nightly fuzz build -O

run() {
    target=$1
    max_len=$2
    mkdir -p "corpus/$target" "artifacts/$target"
    echo "$target: -max_len=$max_len, corpus $(ls "corpus/$target" | wc -l) inputs" >> campaign/info.txt
    # Keeps going after a failure. Each failure is a file in artifacts/.
    status=0
    mkdir -p "seeds/$target"
    cargo +nightly fuzz run -O "$target" "corpus/$target" "seeds/$target" -- \
        -max_total_time="$SECONDS_PER_TARGET" -timeout="$TIMEOUT" \
        -rss_limit_mb="$MEMORY" -malloc_limit_mb="$MEMORY" -max_len="$max_len" \
        -fork="$FORKS" -ignore_crashes=1 -ignore_timeouts=1 -ignore_ooms=1 \
        -print_final_stats=1 -artifact_prefix="artifacts/$target/" \
        > "campaign/$target.log" 2>&1 || status=$?
    echo "$target: exit $status, $(ls "artifacts/$target" | wc -l) artifacts" >> campaign/info.txt
}

for target in $TARGETS; do
    case $target in
        xpath) run xpath 4096 & ;;
        validate | kosit) run "$target" 262144 & ;;
        xml | package) run "$target" 1048576 & ;;
        *) echo "unknown target $target" >&2; exit 1 ;;
    esac
done
wait
echo "finished: $(date -u +%Y-%m-%dT%H:%M:%SZ)" >> campaign/info.txt
