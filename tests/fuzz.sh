#!/usr/bin/env bash
# Run from the repository root. Keep all generated corpora under fuzz/target.
set -euo pipefail
case "${1:-smoke}" in
  smoke) small=-runs=10000; large=-runs=500; udp=-runs=10000 ;;
  extended)
    seconds=${FUZZ_SECONDS:-900}
    [[ $seconds =~ ^[1-9][0-9]*$ ]] || exit 2
    small="-max_total_time=$seconds"; large=$small; udp=$small ;;
  *) echo "usage: bash tests/fuzz.sh [smoke|extended]" >&2; exit 2 ;;
esac
export RUSTFLAGS="-Zsanitizer=address -Cpasses=sancov-module -Cllvm-args=-sanitizer-coverage-level=3 -Cllvm-args=-sanitizer-coverage-inline-8bit-counters -Cllvm-args=-sanitizer-coverage-pc-table -Cllvm-args=-sanitizer-coverage-trace-compares"
target=x86_64-unknown-linux-gnu
cargo +nightly build --manifest-path fuzz/Cargo.toml --locked --release --target "$target"
root=${CARGO_TARGET_DIR:-fuzz/target}
bin="$root/$target/release"
seeds=$(mktemp -d "$root/corpus.XXXXXXXX")
trap 'rm -rf -- "$seeds"' EXIT
mkdir -p "$seeds"/{small,multi,udp,session} fuzz/artifacts
rustc --edition 2024 tools/fixtures.rs -o "$seeds/fixtures"
"$seeds/fixtures" fuzz "$seeds"
common=(-artifact_prefix=fuzz/artifacts/ -timeout=30)
if [[ ${1:-smoke} == smoke ]]; then common+=(-seed=276); fi
"$bin/parse_itch" "${common[@]}" "$small" -max_len=2048 "$seeds/small"
"$bin/parse_itch" "${common[@]}" "$large" -max_len=262144 "$seeds/multi"
"$bin/moldudp64" "${common[@]}" "$udp" -max_len=65535 "$seeds/udp"
# Gap, partial repairs, restart, failed commit, retry, conflicting replay, overlap and end.
printf '\x41\x06\x00\x06\x06\x16\x06\x0b\x22\x05\x00\x05' > "$seeds/session/recovery"
"$bin/session" "${common[@]}" "$udp" -max_len=256 "$seeds/session"
