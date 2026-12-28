# Lunary

Lunary decodes all 23 Nasdaq TotalView-ITCH 5.0 message types in safe Rust. Field validation is on by default. The default library has no third-party runtime dependencies and requires Rust 1.93 or newer.

| Input | API |
|---|---|
| One body starting at its type byte | `MessageRef::decode` |
| Arbitrary chunks of length-prefixed frames | `LowLatency::push` and `finish` |
| A finite reader, with ordered delivery from parallel workers | `Replay::run` |
| One downstream MoldUDP64 payload per call | `moldudp64::Session` |

## Read a stream

Each decompressed frame starts with a two-byte big-endian body length. Callbacks borrow records. Use `to_owned()` to keep a record and `finish()` to detect a truncated tail.

```rust
use lunary::{LowLatency, MessageRef, StreamError};

fn count_adds(input: &[u8]) -> Result<u64, StreamError> {
    let mut parser = LowLatency::new();
    let mut adds = 0;
    for part in input.chunks(4096) {
        parser.push(part, |message| {
            if matches!(message, MessageRef::AddOrder(_) | MessageRef::AddOrderWithMpid(_)) {
                adds += 1;
            }
            Ok(())
        })?;
    }
    parser.finish()?;
    Ok(adds)
}
```

A failed stream can already have delivered earlier records. A rejected packet delivers none. A failed packet callback can leave external writes behind. Read [delivery and recovery](docs/delivery.md) before choosing a validation policy or retrying.

## Verify a revision

Run `bash tools/verify.sh` from a clean Linux checkout. The [verification guide](docs/verification/README.md) covers synthetic tests and optional historical comparisons. See [migration notes](CHANGELOG.md) for changes since 0.3.1 and [benchmark methodology](docs/benchmarks.md) for performance comparisons.

## Historical benchmark

The original [benchmark study](https://lunyn.com/benchmarks/) measured one memory-mapped 2019 session. The chart predates this candidate. Its timings cannot establish live feed latency or serve as a matched comparison with a new harness.

<a href="https://lunyn.com/benchmarks/"><img src="https://lunyn.com/lunarybench.png?" alt="Historical Lunary benchmark on October 2019 data" width="1280"></a>

## License

AGPL-3.0-or-later. See [LICENSE](LICENSE).
