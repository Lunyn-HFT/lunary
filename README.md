# Lunary

<a href="https://lunyn.com"><img src="https://lunyn.com/lunarybench.png?" alt="Lunyn Banner" width="1280"></a>

Lunary is a safe, zero-dependency Rust parser for all 23 [Nasdaq TotalView-ITCH 5.0](https://assets.ctfassets.net/mx0rke14e5yt/5Uz6MGJxbo4wRPou8KveFs/0c3143e52b4e9e586db7d9194c444326/9-14-26_TVITCH_5.0.pdf) message types. Use `LowLatency` for framed byte streams, `moldudp64::Session` for live MoldUDP64 payloads, and `Replay` for parallel file processing.

`LowLatency` and `Replay` validate each message against the September 2026 specification and stop at the first error. They also accept legacy participant state `E` for older files.

## Quickstart

```bash
cargo build --release
./target/release/itch-bench tests/data/mixed.itch
```

## Reading a feed

`LowLatency` and `Replay` expect a two-byte big-endian length before each body. Use `LowLatency::push` for arbitrary chunks and call `finish()` at EOF to catch a partial frame. Callbacks borrow the input when a frame is contiguous. Call `to_owned()` to keep a message. For a single body without a length prefix, use `MessageRef::decode`. Only `decode_raw` skips field validation.

`Replay` reads ahead from finite sources and delivers owned messages in order. Both modes stop at the first error. A parse error gives the byte offset of the failing frame. Earlier callbacks have already run.

## Checking a MoldUDP64 feed

Initialize `moldudp64::Session::new(session_id, next_sequence)` from a trusted checkpoint. Pass one complete downstream UDP payload per call. The tracker validates the session, message range, count and ITCH frames before advancing. Use `accept_with(payload, callback)` to receive borrowed messages in one pass. A malformed packet triggers no callbacks. Use `accept(payload)` when you only need the validated packet bytes. Save a checkpoint after processing succeeds.

A gap identifies the missing message range. Recover it before retrying the held packet. An immediate repeat of the last data range returns `Duplicate`, older packets return `OutOfOrder`, and partial repeats return `Overlap`. These checks require transport headers. Archive files alone cannot establish sequence continuity.

## Checking a daily archive

For a regular trading day, stream the decompressed file into the checker. In Bash, `pipefail` also surfaces decompression and gzip checksum failures.

```bash
set -o pipefail
cargo build --release --example verify_day
gzip -dc -- feed.txt.gz | ./target/release/examples/verify_day
```

The checker requires the six system events in order (`O S Q M E C`), with `O` first and `C` last. It catches a missing close even when the last frame is complete. Missing ordinary messages between events require separate sequence or gap checks.

## Measuring latency

Run `cargo run --release --example latency -- feed.itch 1024` on an uncompressed file. Each sample times one 1,024-byte push (or the final short chunk), including callbacks. The report separates borrowed and owned delivery. Input reads and decompression are outside the timer.

See the [verification guide](tools/README.md) for independent decoder comparisons, paired p99.99 measurements, regression checks and sustained fuzzing.

## License

AGPL-3.0-or-later - GNU Affero General Public License
