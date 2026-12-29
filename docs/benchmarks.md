# Benchmark protocol

Compare the same validated output on the same host with identical compiler flags, input and harness. From a Linux checkout choose a baseline commit (`BASE` defaults to `origin/main`), a fresh output directory and a sample of complete uncompressed frames that fits in memory. [Check full sessions](verification/README.md) before sampling. Record dates, digests and the frame selection rule. Cover multiple market periods before generalizing.

## Full-pass throughput

```bash
(
  set -euo pipefail
  bash tools/perf/throughput.sh "${BASE:-origin/main}" sample.itch rates
  (cd rates && sha256sum -c SHA256SUMS)
  sha256sum -c rates/sources.sha256
)
```

Both builds use `rustc --edition 2024 -O` and default features. Each process preloads the sample, checks typed fields against wire offsets outside timing, warms twice and times one complete pass. The default is 20 alternating pairs. Streaming uses 1,024-byte pushes and consumes borrowed or owned messages. The [session benchmark](https://github.com/Lunyn-HFT/lunary/blob/27540d04ce77344da9f4472340925146fb59d4cd/tools/perf/session/src/main.rs#L103-L200) measures LowLatency, scan and Trusted on the same data, both sequentially and across independent ranges.

Keep `passes.csv`. The summary reports rates, paired wins and the median percentage change across pairs. That change can differ from the ratio of the two medians. The 95% interval uses 10,000 resamples of whole pairs. A result spanning zero is inconclusive. Check run order, drift and outliers before claiming a gain.

## Push latency

Choose an available logical CPU. Each observation times one `LowLatency::push` including callbacks. A push can emit zero or many messages. The rate here includes measurement overhead.

```bash
(
  set -euo pipefail
  bash tools/perf/build.sh "${BASE:-origin/main}" latency
  for chunk in 64 1024; do
    bash tools/perf/check.sh latency sample.itch --cpu 3 --rounds 12 \
      --samples 1000000 --chunk "$chunk" --gate-tail --output "latency/$chunk.json"
  done
)
```

Keep the raw runs, nearest-rank percentiles, maximum and count of pushes at or above 1 ms. CI flags a median paired rate loss over 15% or p99 increase over 25% when at least 80% of pairs worsen. The optional tail gate uses a 50% p99.99 increase and requires a million pushes per run. Smaller regressions can pass.

Record commit IDs, CPU, affinity, compiler, OS and power settings. These measurements exclude disk reads, decompression, network queuing and application work. A latency guarantee requires an isolated host and a receiver test that measures backlog under an external arrival schedule.
