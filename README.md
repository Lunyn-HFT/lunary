# Lunary

Lunary is a safe Rust parser for all 23 Nasdaq TotalView-ITCH 5.0 message types. It requires Rust 1.93 or newer and has no runtime dependencies by default.

Read uncompressed ITCH 5.0 frames with two-byte, big-endian lengths. Lunary validates each frame and stops at the first error. It can detect a partial final frame. Detecting a missing whole frame requires additional evidence, such as a trusted archive digest or transport sequence numbers.

## Quickstart

Download the [CLI](https://github.com/Lunyn-HFT/lunary/releases/latest) or install it with `cargo install lunary --locked --bin lunary`.

```sh
lunary --input day.itch
lunary --input - --jsonl --string-u64 < day.itch
```

The default `scan` mode uses bounded memory and prints message count, bytes and elapsed time. JSON Lines preserves wire units and padding. `--string-u64` quotes eight-byte integers to avoid precision loss. Check the exit status before using the output. A failed run may have written a valid prefix.

## Rust library

Run `cargo add lunary`. For a file or blocking reader, [`try_read`](https://docs.rs/lunary/latest/lunary/fn.try_read.html) handles buffering, retries interrupted reads and checks the final frame at EOF. It preserves callback errors. The [file example](examples/local_scan.rs) counts only type `A` Add Orders and sums their shares. It excludes type `F` orders with MPID attribution. Run it from a checkout with the bundled sample.

```sh
cargo run --example local_scan -- tests/data/mixed.itch
```

| Input | Entry point |
|---|---|
| File or blocking reader | `try_read` |
| Complete framed slice | `scan` or `try_scan` |
| Chunks supplied by your application | `LowLatency::try_push` and `finish()` at EOF |
| One MoldUDP64 datagram | `moldudp64::Session::try_accept_with` |
| Single unframed body | `MessageRef::decode` |

Use [typed accessors](examples/typed_orders.rs) to distinguish sides, trading states and prices. See [delivery and recovery](docs/delivery.md) for validation policies, callback failures and checkpoints. [Trusted](docs/trusted.md) is an explicit optimization for verified, unchanged archives. It skips validation and can panic or silently misread invalid input.

## Verification

From a clean checkout, run `bash tools/verify.sh` to compare all 23 types against independent byte offsets and reference decoders using synthetic data. The [verification guide](docs/verification/README.md) explains release reports, historical coverage and packet captures.

## Throughput

![Full decode in millions of messages per second. With eight independent ranges, Trusted peaked at 571.90 and LowLatency at 271.63. On one thread, Trusted reached 96.52, scan 68.15 and LowLatency 55.69.](docs/lunarybench.png)

Each pass decoded every field in the [same Nasdaq session](docs/verification/10302019.txt) from memory. The [eight-thread runs](https://github.com/Lunyn-HFT/lunary/blob/27540d04ce77344da9f4472340925146fb59d4cd/tools/perf/session/src/main.rs#L103-L200) processed independent ranges. The separate `scan` benchmark converted each record to an owned message. LowLatency and Trusted used borrowed records.

## License

Licensed under either [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
