#!/usr/bin/env bash
set -euo pipefail
cargo fmt --all --check
cargo fmt --manifest-path fuzz/Cargo.toml --check
for features in '' --no-default-features --all-features; do
    cargo clippy --locked --all-targets $features -- -D warnings
    cargo test --locked $features
done
cargo test --locked --all-features --release
RUSTDOCFLAGS="-D warnings" cargo doc --locked --all-features --no-deps
