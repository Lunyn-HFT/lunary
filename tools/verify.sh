#!/usr/bin/env bash
# Reproduce the public checks from a clean checkout. Never fetch market data.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
revision=$(git -C "$root" rev-parse --verify HEAD)
clean() {
    local head status
    head=$(git -C "$root" rev-parse --verify HEAD) || exit 1
    status=$(git -C "$root" status --porcelain --untracked-files=normal) || exit 1
    [[ "$head" == "$revision" && -z "$status" ]] ||
        { echo 'Use a clean, unchanged checkout for a commit-specific result.' >&2; exit 1; }
}
clean
version=$(awk -F'"' '/^version = /{print $2; exit}' "$root/Cargo.toml")
echo "Lunary $version verification"
echo "Commit $revision"
echo "Tree $(git -C "$root" rev-parse HEAD^{tree})"
echo 'Nasdaq TotalView-ITCH 5.0 (September 14, 2026)'
rustc -Vv
cargo -V

if [[ $# == 0 ]]; then
    cd "$root"
    echo 'Synthetic inputs only. No historical archive or live feed was replayed.'
    echo 'Field tests cover Compatible, Current and AllowUnknownReasons.'
    echo 'Reference comparisons use Compatible. Counts below are per message type.'
    sha256sum tests/data/mixed.itch
    cargo test --locked --release --test modes --test protocol --test moldudp64 \
        --test agreement --test recovery --test typed --test allocations --test parser_cli \
        --test safety -- --show-output
    cargo test --locked --manifest-path tools/reference/Cargo.toml
    bash tools/reference/check.sh tests/data/mixed.itch
    bash tests/evidence.sh
elif [[ $# == 3 && $1 == --archive && $2 =~ ^[0-9]{8}$ && -f $3 ]]; then
    input=$(realpath "$3")
    cd "$root"
    expected="docs/verification/$2.txt"
    [[ -f "$expected" ]] || { echo "No reference results for $2" >&2; exit 2; }
    read -r digest _ < "$expected"
    tmp=$(mktemp -d)
    trap 'rm -rf -- "$tmp"' EXIT
    bash tools/reference/day.sh "$input" "$tmp/report" "$digest"
    (cd "$tmp/report" && sha256sum --quiet -c SHA256SUMS)
    sha256sum --quiet -c "$tmp/report/sources.sha256"
    cat "$tmp/report"/{input.sha256,archive.txt,reference.txt} | diff -u "$expected" -
else
    echo 'usage: bash tools/verify.sh [--archive MMDDYYYY DAY.itch]' >&2
    exit 2
fi
clean
echo "Verification passed for $revision"
