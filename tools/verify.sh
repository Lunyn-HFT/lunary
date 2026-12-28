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
echo "Lunary $revision"
git -C "$root" rev-parse HEAD^{tree}
rustc -Vv
cargo -V

if [[ $# == 0 ]]; then
    cd "$root"
    cargo test --locked --release --test modes --test protocol --test moldudp64 \
        --test agreement --test recovery -- --show-output
    cargo test --locked --manifest-path tools/reference/Cargo.toml
    bash tools/reference/check.sh tests/data/mixed.itch
    bash tests/evidence.sh
elif [[ $# == 3 && $1 == --archive && $2 =~ ^[0-9]{8}$ && -f $3 ]]; then
    input=$(realpath "$3")
    cd "$root"
    expected="docs/verification/$2.txt"
    [[ -f "$expected" ]] || { echo "No reference results for $2" >&2; exit 2; }
    # Reject a different input before spending a full run comparing it.
    sha256sum < "$input" | diff -u <(head -1 "$expected") -
    tmp=$(mktemp -d)
    trap 'rm -rf -- "$tmp"' EXIT
    bash tools/reference/day.sh "$input" "$tmp/report"
    (cd "$tmp/report" && sha256sum --quiet -c SHA256SUMS)
    sha256sum --quiet -c "$tmp/report/sources.sha256"
    cat "$tmp/report"/{input.sha256,archive.txt,reference.txt} | diff -u "$expected" -
else
    echo 'usage: bash tools/verify.sh [--archive MMDDYYYY DAY.itch]' >&2
    exit 2
fi
clean
echo "Verification passed for $revision"
