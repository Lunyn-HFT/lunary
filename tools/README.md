# Verifying Lunary

Run from the repository root on Linux. Reference parsers and benchmarking tools sit outside the library dependency tree. Keep licensed data outside the checkout. CI uses the 23-message fixture in `tests/data`.

## Compare independent decoders

Use a stable Rust toolchain and complete, uncompressed length-prefixed frames. The checker fails on the first disagreement, malformed frame, truncated input or missing reference output.

```bash
bash tools/reference/check.sh tests/data/mixed.itch /path/to/sample.itch
```

The Rust checker compares all 23 types with [itch5](https://docs.rs/itch5/0.1.5/itch5/) using typed callbacks, and verifies every Lunary field against explicit wire offsets. For `A F E C X D U P Q B`, it also compares typed order and trade values with [itchy](https://docs.rs/itchy/0.3.4/itchy/). Different decoders can disagree on enum policies and invalid input. Investigate differences against the specification before changing validation.

For a release, include complete trading days across years and market conditions where available. Record hashes, byte ranges, counts by parser and the first mismatch offset. A sample can miss rare events.

## Transport checks

`cargo test --locked --test moldudp64` exercises [MoldUDP64 downstream messages](https://nasdaqtrader.com/content/technicalsupport/specifications/dataproducts/moldudp64.pdf). Provide one payload per call. Sequences count messages and the first missing number is inclusive. A heartbeat or end marker ahead of the checkpoint also reports a gap. A repeated matching end marker is harmless. Errors preserve the last accepted sequence.

Use `session.accept_with(payload, |message| { /* consume message */ })` for typed delivery. Each frame is decoded and validated once. The decoder keeps up to 104 borrowed messages on the stack, spilling additional messages to a vector for larger batches. It advances the sequence and invokes callbacks only once the full datagram passes. Callback side effects cannot be rolled back. Save a recovery checkpoint after application processing completes. For a forwarding application, `accept` returns the validated packet without storing the decoded messages.

The session stores one previous data range. A repeated range may carry different bytes. Neither sequence numbers nor ITCH validation authenticate a sender. The caller handles timeouts, recovery, session transitions and durable application state. A dropped final packet needs a later sequence announcement or an external check to become visible.

Replaying archive frames with generated headers tests sequence handling. Use a capture with original packet boundaries and a known checkpoint to verify the production receiver, including truncation and gap recovery.

## Measure a change

```bash
bash tools/perf/ci.sh origin/main
# On a controlled machine with CPU 3 available
bash tools/perf/build.sh origin/main
bash tools/perf/check.sh target/perf /path/to/sample.itch \
    --cpu 3 --rounds 12 --samples 1000000 --chunk 1024 --gate-tail \
    --output target/perf/tail.json
```

The build uses the same Rust probe and optimization level for both revisions. Each subprocess warms the parser with one complete pass. The probe times each `LowLatency::push` including its callback, alternating which revision runs first between pairs. The file must fit in memory. File reads, decompression, UDP processing and application work are outside the timed section.

- Each JSON row records total pushes, messages per file pass, millions of messages per second including measurement overhead, nearest-rank latency in nanoseconds, the maximum and the number of pushes at or above 1 ms. The probe rejects a p99.99 outside its histogram.
- CI compares nine pairs per delivery mode against the PR base or previous main using deterministic permutations of the mixed fixture. It fails for a median paired throughput drop above 15% or p99 rise above 25% when at least 80% of pairs move in the slower direction for that metric.
- `--gate-tail` adds a 50% p99.99 threshold and requires at least one million pushes per run. Shared CI reports this percentile without gating on it. These limits flag large changes. Smaller changes and unstable runs still need review.
- For a dedicated baseline use a quiet physical host, isolate one physical core, keep its SMT sibling idle, move interrupts away and fix the power policy. Repeat with 64-byte chunks and different trading periods. Save the CPU model, kernel, microcode, affinity, compiler, baseline SHA, candidate patch, input digest and per-run outputs. Compare the spread and maxima as well as medians. Pinning to a guest CPU cannot guarantee physical isolation.

## Continuous checks

```bash
bash tests/check.sh
cargo +nightly miri test --locked --release --test safety
cargo +nightly miri test --locked --lib
cargo +nightly miri test --locked --test moldudp64
bash tests/fuzz.sh smoke
FUZZ_SECONDS=900 bash tests/fuzz.sh extended
for lock in Cargo.lock fuzz/Cargo.lock tools/reference/Cargo.lock; do
    cargo audit --deny warnings --file "$lock" || exit 1
done
```

Install nightly with Miri and rust-src, a C++ compiler for libFuzzer, and cargo-audit for the corresponding commands. The sanitizer script targets x86-64 Linux. It exercises small fragmented inputs, multi-block replay and MoldUDP64. Save any failing inputs from `fuzz/artifacts` and add a minimized regression test.

The extended workflow runs manually or daily at 03:23 UTC once on the default branch. It checks all three Rust lockfiles and runs 15 minutes per fuzz campaign. The PR workflow runs smoke tests, Miri, decoder comparisons and performance checks. Neither workflow needs private feed data.

## Independent review

Give an independent reviewer the exact tree or base SHA and patch, toolchain versions, run logs and synthetic reproductions. Agree on permitted feed access before sharing data. Ask the reviewer to trace framing and field checks against the Nasdaq specifications, exercise callback failure and replay cancellation, verify session recovery across packet faults, and repeat the timing protocol. Record the scope, reviewer, findings, corrective changes and retest results. Automated checks alone cannot establish independent sign-off.
