#!/usr/bin/env bash
# Check a complete uncompressed regular-day archive. Never overwrite a run.
set -euo pipefail
if [[ ($# != 2 && $# != 3) || ! -f $1 || ($# == 3 && ! $3 =~ ^[[:xdigit:]]{64}$) ]]; then
  echo 'usage: bash tools/reference/day.sh DAY.itch NEW_REPORT_DIR [EXPECTED_SHA256]' >&2
  exit 2
fi
umask 077
input=$(realpath "$1")
mkdir -- "$2"
out=$(realpath "$2")
sha256sum < "$input" > "$out/input.sha256"
if [[ $# == 3 ]] && ! grep -Fxq "${3,,}  -" "$out/input.sha256"; then
  echo 'Archive SHA-256 does not match the expected uncompressed input' >&2
  exit 1
fi
cd "$(dirname "$0")/../.."
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}/day-proof"
{
  echo "base $(git rev-parse HEAD)"
  echo 'validation compatible'
  echo "expected_sha256 ${3:-unspecified}"
  git status --porcelain -- Cargo.toml Cargo.lock src examples/verify_day.rs tools/reference
  rustc -Vv
  cargo -V
  date -u '+%FT%TZ'
} > "$out/build.txt"
sources() {
  { printf '%s\0' Cargo.toml Cargo.lock examples/verify_day.rs tools/reference/{Cargo.toml,Cargo.lock,day.sh}
    find src tools/reference/src -type f -name '*.rs' -print0
  } | LC_ALL=C sort -z | xargs -0 sha256sum
}
sources > "$out/sources.sha256"
# Pin both builds to the host so the paths below match Cargo's output.
host=$(rustc --print host-tuple)
cargo build --locked --release --target "$host" --example verify_day
cargo build --locked --release --target "$host" --manifest-path tools/reference/Cargo.toml
bin="$CARGO_TARGET_DIR/$host/release"
sha256sum "$bin/examples/verify_day" "$bin/lunary-reference" | sed 's!  .*/!  !' > "$out/binaries.sha256"
"$bin/examples/verify_day" < "$input" > "$out/archive.txt" 2>&1 || { cat "$out/archive.txt" >&2; exit 1; }
"$bin/lunary-reference" "$input" > "$out/reference.txt" 2>&1 || { cat "$out/reference.txt" >&2; exit 1; }
sha256sum < "$input" | cmp - "$out/input.sha256"
sources | cmp - "$out/sources.sha256"
awk -F, 'NR==1 || NF==4' "$out/reference.txt" > "$out/coverage.csv"
awk -F, 'NR>1{if (seen[$1]++ || $2 !~ /^[0-9]+$/ || $3 !~ /^[0-9]+$/ || ($4!="N/A" && $4!=$3)) exit 1
  n+=$3; bytes+=($2+2)*$3} END{if (NR!=24) exit 1;printf "Validated %.0f messages in %.0f bytes\n", n,bytes}' "$out/coverage.csv" | cmp - "$out/archive.txt"
cat "$out/archive.txt"
tail -2 "$out/reference.txt"
(cd "$out" && sha256sum archive.txt binaries.sha256 build.txt coverage.csv input.sha256 reference.txt sources.sha256 > SHA256SUMS)
