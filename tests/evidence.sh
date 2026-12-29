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
digest=$(sha256sum < "$tmp/day.itch" | cut -d' ' -f1)
bash tools/reference/day.sh "$tmp/day.itch" "$tmp/report" "$digest"
# Dropping an entire directory frame preserves both framing and day events.
{ head -c 42 "$tmp/day.itch"; tail -c +84 "$tmp/day.itch"; } > "$tmp/missing.itch"
if bash tools/reference/day.sh "$tmp/missing.itch" "$tmp/missing" "$digest" 2> "$tmp/error"; then
    echo 'Changed archive passed its original digest' >&2
    exit 1
fi
grep -F 'Archive SHA-256 does not match' "$tmp/error"
test ! -e "$tmp/missing/SHA256SUMS"
(cd "$tmp/report" && sha256sum -c SHA256SUMS)
sha256sum -c "$tmp/report/sources.sha256" >/dev/null
grep -Fx 'Validated 28 messages in 810 bytes' "$tmp/report/archive.txt"
# Check the report directly. The fixture has one of every tag plus five extra events.
awk -F, 'NR > 1 {
    if ($3 != ($1 == "S" ? 6 : 1)) exit 1
    if ($4 != ($1 ~ /^[ABCDEFPQUX]$/ ? $3 : "N/A")) exit 1
} END { if (NR != 24) exit 1 }' "$tmp/report/coverage.csv"
if bash tools/reference/day.sh tests/data/mixed.itch "$tmp/partial" >/dev/null 2>&1; then
    echo 'Incomplete session passed' >&2
    exit 1
fi
test ! -e "$tmp/partial/SHA256SUMS"

capture() {
    cargo run --quiet --release --locked --example verify_capture -- "$@"
}
session=0123456789
header=30313233343536373839
printf '1\t42\t%s00000000000000010001000c53000000000000000000004f\n' "$header" > "$tmp/packet"
printf '3\t28\t%s0000000000000002ffff\n' "$header" >> "$tmp/packet"
capture "$session" 1 --require-end < "$tmp/packet" |
    grep -Fx 'packets=2 messages=1 heartbeats=0 next=2 end_marker=true'
if capture "$session" 2 < "$tmp/packet" >/dev/null 2>&1; then
    echo 'Wrong starting sequence passed' >&2
    exit 1
fi
head -1 "$tmp/packet" | capture "$session" 1 | grep -F 'end_marker=false'
if head -1 "$tmp/packet" | capture "$session" 1 --require-end > "$tmp/summary" 2> "$tmp/error"; then
    echo 'Prefix passed without the required end marker' >&2
    exit 1
fi
test ! -s "$tmp/summary"
grep -F 'missing end of session at sequence 2' "$tmp/error"
