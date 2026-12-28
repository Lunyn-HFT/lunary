# Reproduce a Lunary check

Use the **full commit SHA** from the pull request or release being evaluated. Start from a clean checkout on Linux with stable Rust, a linker, Git, Bash and GNU coreutils.

```bash
git clone https://github.com/Lunyn-HFT/lunary.git
cd lunary
git checkout --detach "${REVISION:?set REVISION to the full commit SHA}"
test "$(git rev-parse HEAD)" = "$REVISION"
bash tools/verify.sh
```

The command records the commit, tree and toolchain. It runs the wire, framing, delivery, retry and packet tests, checks the reference decoders and exercises the report and capture tools with synthetic data. The fixture contains all 23 supported types. Cargo may download its locked dependencies. No exchange data, credentials or cloud service are needed for these checks.

A successful run covers these finite cases.

| Check | Evidence |
|---|---|
| Field mapping | Independently constructed records and explicit byte offsets. Each single-byte field position is exercised with all 256 values, including values rejected by policy. |
| Delivery | All 741 splits and prefixes of the mixed fixture, 5,920 one-bit changes, ordered replay, fragmented streams and first errors. Some changes remain valid. |
| Recovery | Reader failures at all 741 byte boundaries, callback failure at each record and lost acknowledgements at all 23 packet positions. |
| Transport | All 5,040 permutations of six synthetic packets and an end marker, ordered retries, gaps, duplicate ranges, overlaps, malformed packets and recovery requests. |

[Delivery and recovery](../delivery.md) defines what to persist. [Coverage](../coverage.md) describes the independent checks and limitations. Use [the benchmark protocol](../benchmarks.md) for timings. An identical throughput or tail latency on a different machine is not a correctness requirement.

## Optional historical verification

The two checks below used public files from [Nasdaq's archive](https://emi.nasdaq.com/ITCH/Nasdaq%20ITCH/). Obtain them only if permitted. Keep the inputs outside Git. The recorded summaries contain aggregate counts and a SHA-256 digest of the uncompressed input. The digest is an input identifier. It cannot establish exchange authenticity.

| Session | Expected file | All records vs itch5 | Common orders and trades vs itchy |
|---|---|---:|---:|
| [2019-10-30](10302019.txt) | `10302019.NASDAQ_ITCH50.gz` | 293,989,079 | 290,007,256 |
| [2020-01-30](01302020.txt) | `01302020.NASDAQ_ITCH50.gz` | 423,285,709 | 419,016,796 |

Use an existing directory containing the original archives. The temporary directory holds one full decompressed session at a time. Allow at least 13 GB free for the larger file plus build space.

```bash
set -euo pipefail
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
for day in 10302019 01302020; do
  gzip -dc -- "${ITCH_DIR:?set ITCH_DIR to the archive directory}/$day.NASDAQ_ITCH50.gz" > "$scratch/day.itch"
  bash tools/verify.sh --archive "$day" "$scratch/day.itch"
done
```

The optional run checks the input digest, regular-day system events, typed messages, wire fields, framed bytes, counts by tag and historical participant state counts. The second decoder covers ten shared types. A zero means the tag was absent. `N/A` marks an unsupported comparison. Across these days 19 distinct types occurred. `N`, `O`, `W` and `h` have synthetic coverage here. Neither archive tests a production capture or verifies every historical revision.

For a new session use [the day report command](../../tools/README.md) and preserve the resulting manifests separately. A mismatch calls for investigation against the dated specification. Keep previous results intact.
