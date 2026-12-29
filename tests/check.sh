#!/usr/bin/env bash
set -euo pipefail
cargo fmt --all --check
cargo fmt --manifest-path fuzz/Cargo.toml --check
for features in '' --no-default-features --all-features; do
    cargo clippy --locked --all-targets $features -- -D warnings
    cargo test --locked $features
done

# Run the documented examples with synthetic input.
sample=tests/data/mixed.itch
expected='messages=23 bytes=740 A_orders=1 A_shares=16909060'
cargo run --quiet --locked --example local_scan -- "$sample" | grep -Fx "$expected"
cargo run --quiet --locked --example local_scan -- "$sample" --preload | grep -Fx "$expected"
typed=$(cargo run --quiet --locked --example typed_orders)
[[ $typed == $'ABCD Halted\nABCD Sell 16909060 at 22.9893\nABCD Buy 16909060 at 22.9893' ]]
cargo run --quiet --locked --example recover_gap | grep -Fx 'Committed 3 packets, next message 5'
latency=$(cargo run --quiet --locked --example latency -- "$sample" 64)
grep -F 'borrowed whole push (chunk=64 bytes) n=12 messages=23 ' <<< "$latency"
grep -F 'owned whole push (chunk=64 bytes) n=12 messages=23 ' <<< "$latency"

cargo test --locked --all-features --release
RUSTDOCFLAGS="-D warnings" cargo doc --locked --all-features --no-deps
