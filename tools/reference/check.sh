#!/usr/bin/env bash
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
cargo build --release --locked --manifest-path "$here/Cargo.toml"
for input in "${@:?provide at least one complete framed ITCH file}"; do
  echo "Checking $input"
  "${CARGO_TARGET_DIR:-$here/target}/release/lunary-reference" "$input"
done
