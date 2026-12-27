#!/usr/bin/env bash
# Compile the same probe against the specified Git tree and the working tree.
set -euo pipefail
rev=$(git rev-parse --verify "${1:?supply baseline revision}^{commit}")
out=${2:-target/perf}
mkdir -p "$out"
tmp=$(mktemp -d "$out/source.XXXXXXXX")
trap 'rm -rf -- "$tmp"' EXIT
git archive "$rev" src | tar -x -C "$tmp"
for name in baseline candidate; do
    src=src
    if [[ $name == baseline ]]; then src="$tmp/src"; fi
    rustc --edition 2024 -O --crate-name lunary --crate-type rlib "$src/lib.rs" -o "$tmp/liblunary.rlib"
    rustc --edition 2024 -O tools/perf/probe.rs --extern "lunary=$tmp/liblunary.rlib" -o "$out/$name"
done
rustc --edition 2024 -O tools/perf/check.rs -o "$out/check"
echo "$rev" > "$out/baseline.txt"
rustc -Vv > "$out/compiler.txt"
sha256sum "$out/baseline" "$out/candidate" | tee "$out/binaries.txt"
lscpu > "$out/cpu.txt"
