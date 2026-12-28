#!/usr/bin/env bash
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
for input in "${@:?provide at least one complete framed ITCH file}"; do
  echo "Checking $input"
  cargo run --quiet --release --locked --manifest-path "$here/Cargo.toml" -- "$input"
done
