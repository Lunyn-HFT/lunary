# Benchmark protocol

State the question before running. Use the same machine, input, build flags, toolchain, output contract and harness for each pair. Compare a specific Git revision to an identified candidate. Keep the raw observations even on failure. Preserve older reports with their original methodology.

## 1. Select and validate the work

Choose whole, uncompressed, length-prefixed frames. Use [the day checker](../tools/README.md) first on full archives. Record trading dates, supplied file digests, decompressed digest, the selection rule, the final sample digest and counts by tag. A reproducible window includes frames whose **start** lies in a specified half-open byte range. Read the last frame completely. Do not scan for plausible type bytes to resynchronize.

Use the synthetic fixture for CI, then predeclare several periods including the open, midday and close for a release study. Ensure each in-memory sample fits without swapping. Retain separate results for each sample. Repeating a window does not add independent days.

## 2. Measure full-pass throughput

Run from the checkout on Linux with a stable Rust compiler, Git, GNU coreutils and Bash. Supply a **new** report directory. Choose an affinity mask allowing the replay workers to run.

```bash
BASE=$(git rev-parse origin/main)
ROUNDS=20 CHUNK=1024 bash tools/perf/throughput.sh "$BASE" sample.itch rates
(cd rates && sha256sum -c SHA256SUMS)
sha256sum -c rates/sources.sha256
```

Both revisions use `rustc --edition 2024 -O`, the same local harness, default CPU target and default features. Each process preloads the file, compares decoded fields in order against wire offsets outside timing, warms twice and times one complete pass including setup and completion. Timed counts must match. The modes have distinct costs.

| Mode | Work in the timed pass |
|---|---|
| borrowed | Push chunks, validate and pass borrowed messages to `black_box` |
| owned | Push chunks, validate, convert each message to owned and consume it |
| replay | Read from memory through `Replay::new(3)`, including worker lifecycle, batching and ordered owned delivery. The push chunk setting does not apply. |

Alternate baseline-first and candidate-first. Keep all pairs in `passes.csv`. The summary reports median rates in millions of messages per second, candidate range, wins and the median of the individual paired percentage changes. The latter can differ from the ratio of medians. A deterministic 10,000-resample percentile bootstrap draws complete pairs with replacement. The interval describes the observed pairs under an independence assumption. It cannot correct scheduling bias or represent unseen workloads. Treat a result spanning zero as inconclusive. Inspect drift, order effects and slow runs before claiming any gain.

## 3. Measure push latency separately

```bash
bash tools/perf/build.sh "$BASE" latency
for chunk in 64 1024; do
  bash tools/perf/check.sh latency sample.itch --cpu 3 --rounds 12 \
    --samples 1000000 --chunk "$chunk" --gate-tail --output "latency/$chunk.json"
done
```

Choose an allowed CPU. Each subprocess warms once, then measures complete passes until reaching at least the requested number of pushes. Each observation times one `LowLatency::push` including its callback. A push can emit zero, one or many messages. Nearest-rank p50, p99, p99.9 and p99.99 use nanosecond bins with an overflow bucket at 1 ms. Keep the maximum and overflow count. The reported rate here includes probe overhead. Per-run percentiles must not be combined into a claimed population percentile.

CI flags a median paired rate loss over 15% or p99 increase over 25% with at least 80% of pairs slower on that metric. The optional tail gate uses a 50% increase and requires at least one million pushes per process. These thresholds catch large regressions. A passing gate can conceal a smaller consistent slowdown. Report that separately and investigate before publishing.

## 4. Qualify the claim

File I/O, decompression, network receive, queuing before the call, loss recovery and application work are excluded. This closed-loop probe cannot estimate end-to-end latency under an external arrival process. A latency commitment needs a specified workload and budget, isolated physical cores, controlled interrupts and power settings, a quiet SMT sibling, repeated runs and an arrival-driven receiver test that accounts for pauses and backlog.

Save command lines, raw files, compiler, CPU, affinity, OS, governor and microcode where available, run order, source hashes, candidate patch and binary digests. Record unavailable controls. Shared CI or a guest CPU can identify regressions but cannot establish an isolated physical-host guarantee. Never extrapolate a microbenchmark into exchange-to-application latency or compare against archived charts produced with a different harness.
