#!/usr/bin/env bash
# Exercise the report and capture tools on synthetic data only.
set -euo pipefail
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT

event() {
    printf '\x00\x0cS\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00%s' "$1"
}
{
    event O
    event S
    event Q
    tail -c +15 tests/data/mixed.itch
    event M
    event E
    event C
} > "$tmp/day.itch"
bash tools/reference/day.sh "$tmp/day.itch" "$tmp/report"
(cd "$tmp/report" && sha256sum -c SHA256SUMS)
sha256sum -c "$tmp/report/sources.sha256" >/dev/null
grep -Fx 'Validated 28 messages in 810 bytes' "$tmp/report/archive.txt"
awk -F'|' '/^\| [A-Za-z] \|/ {print $2, $3, ($5 ~ /yes/ ? "yes" : "no")}' docs/coverage.md |
    awk '{print $1,$2,$3}' > "$tmp/table"
awk -F, 'NR>1 {print $1,$2,($4=="N/A" ? "no" : "yes")}' "$tmp/report/coverage.csv" |
    diff -u "$tmp/table" -
if bash tools/reference/day.sh tests/data/mixed.itch "$tmp/partial" >/dev/null 2>&1; then
    echo 'Incomplete session passed' >&2
    exit 1
fi
test ! -e "$tmp/partial/SHA256SUMS"

cargo build --release --locked --example verify_capture
capture="${CARGO_TARGET_DIR:-target}/release/examples/verify_capture"
session=0123456789
header=30313233343536373839
printf '1\t42\t%s00000000000000010001000c53000000000000000000004f\n' "$header" > "$tmp/packet"
printf '3\t28\t%s0000000000000002ffff\n' "$header" >> "$tmp/packet"
"$capture" "$session" 1 < "$tmp/packet" |
    grep -Fx 'packets=2 messages=1 heartbeats=0 next=2 end_marker=true'
if "$capture" "$session" 2 < "$tmp/packet" >/dev/null 2>&1; then
    echo 'Wrong starting sequence passed' >&2
    exit 1
fi
