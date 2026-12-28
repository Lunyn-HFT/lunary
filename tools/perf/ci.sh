#!/usr/bin/env bash
set -euo pipefail
rustfmt --edition 2024 --check tools/fixtures.rs tools/perf/{probe,check,summary,throughput}.rs
bash tools/perf/build.sh "$1"
rustc --edition 2024 --test tools/perf/check.rs -o target/perf/test-gate
target/perf/test-gate
rustc --edition 2024 --test tools/perf/summary.rs -o target/perf/test-summary
target/perf/test-summary
smoke=$(mktemp -d)
trap 'rm -rf -- "$smoke"' EXIT
ROUNDS=6 bash tools/perf/throughput.sh "$1" tests/data/mixed.itch "$smoke/report" >/dev/null

rustc --edition 2024 -O tools/fixtures.rs -o target/perf/fixtures
target/perf/fixtures benchmark target/perf/mixed.itch
bash tools/perf/check.sh target/perf target/perf/mixed.itch --output target/perf/timings.json
