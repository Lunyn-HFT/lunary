#!/usr/bin/env bash
# Run from the repository root on Linux. The input must fit comfortably in memory.
set -euo pipefail
[[ $# == 3 && -f $2 ]] || { echo 'usage: bash tools/perf/throughput.sh BASE SAMPLE.itch NEW_OUTPUT_DIR' >&2; exit 2; }
rev=$(git rev-parse --verify "$1^{commit}")
input=$(realpath "$2")
rounds=${ROUNDS:-20}
chunk=${CHUNK:-1024}
[[ $rounds =~ ^[1-9][0-9]*$ && $chunk =~ ^[1-9][0-9]*$ ]] && (( rounds>=6 && rounds%2==0 )) || { echo 'Use an even number of pairs >=6 and a positive chunk' >&2; exit 2; }
mkdir -- "$3"
out=$(realpath "$3")
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
git archive "$rev" src | tar xf - -C "$tmp"
sources() {
    { find src -type f -name '*.rs' -print0
      printf '%s\0' tools/perf/{throughput.rs,throughput.sh,summary.rs}
    } | LC_ALL=C sort -z | xargs -0 sha256sum
}
sources > "$out/sources.sha256"
{
    printf 'base=%s\ncandidate_parent=%s\nrounds=%s\nchunk=%s\nwarmups=2\n' "$rev" "$(git rev-parse HEAD)" "$rounds" "$chunk"
    git status --short -- src tools/perf
    echo 'rustc --edition 2024 -O (default CPU target, default library features)'
    rustc -Vv
    date -u +%FT%TZ
    uname -srmo
    grep Cpus_allowed_list /proc/self/status
    lscpu
    cat /sys/devices/system/cpu/cpu0/cpufreq/scaling_governor 2>/dev/null || echo 'governor unavailable'
    grep -m1 '^microcode' /proc/cpuinfo || echo 'microcode unavailable'
} > "$out/host.txt"
sha256sum < "$input" > "$out/input.sha256"
for name in baseline candidate; do
    src=src
    if [[ $name == baseline ]]; then src="$tmp/src"; fi
    rustc --edition 2024 -O --crate-name lunary --crate-type rlib "$src/lib.rs" -o "$tmp/liblunary.rlib"
    rustc --edition 2024 -O tools/perf/throughput.rs --extern "lunary=$tmp/liblunary.rlib" -o "$tmp/$name"
done
rustc --edition 2024 -O tools/perf/summary.rs -o "$tmp/summary"
(cd "$tmp" && sha256sum baseline candidate summary) > "$out/binaries.sha256"
echo 'mode,round,build,bytes,messages,elapsed_ns' > "$out/passes.csv"
for mode in borrowed owned replay; do
    for ((i=1;i<=rounds;i++)); do
        order=(baseline candidate)
        if ((i%2==0)); then order=(candidate baseline); fi
        for name in "${order[@]}"; do
            row=$("$tmp/$name" "$input" "$mode" "$chunk")
            printf '%s,%s,%s,%s\n' "$mode" "$i" "$name" "$row" >> "$out/passes.csv"
        done
    done
done
sources | cmp - "$out/sources.sha256"
sha256sum < "$input" | cmp - "$out/input.sha256"
"$tmp/summary" "$out/passes.csv" "$rounds" | tee "$out/summary.csv"
(cd "$out" && sha256sum binaries.sha256 host.txt input.sha256 passes.csv sources.sha256 summary.csv > SHA256SUMS)
