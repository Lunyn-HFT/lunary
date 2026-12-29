# Lunary

Lunary is a safe Rust parser for all 23 Nasdaq TotalView-ITCH 5.0 message types. It requires Rust 1.93 or newer and has no runtime dependencies by default.

- **LowLatency** validates incoming bytes and delivers each message as soon as it is complete.
- **[`scan`](examples/local_scan.rs)** validates a complete slice in order. Records borrow directly from the input.
- **[Trusted](docs/trusted.md)** skips validation for previously verified archives. Malformed input can panic or produce incorrect results.

## Quickstart

Run the [Lunary CLI](https://github.com/Lunyn-HFT/lunary/releases/latest) on an uncompressed file. Choose `low-latency`, `scan` or `trusted`.

```sh
lunary --mode scan --input day.itch
lunary --mode low-latency --input - --jsonl < day.itch
```

The default output shows message count, bytes and elapsed time. `--jsonl` writes one record per line, preserving wire units and text padding. Only the validated modes accept standard input. See [delivery and recovery](docs/delivery.md) for handling errors.

From a source checkout, count `AddOrder` messages and sum their shares in the bundled sample.

```sh
cargo run --release --example local_scan -- tests/data/mixed.itch
```

Pass an uncompressed ITCH file in place of the sample. Add `--preload` to load the file once and use `scan`.

## Throughput

![Full decode in millions of messages per second. With eight independent ranges, Trusted peaked at 571.90 and LowLatency at 271.63. On one thread, Trusted reached 96.52, scan 68.15 and LowLatency 55.69.](docs/lunarybench.png)

Each pass decoded every field in the [same Nasdaq session](docs/verification/10302019.txt) from memory. The [eight-thread runs](https://github.com/Lunyn-HFT/lunary/blob/27540d04ce77344da9f4472340925146fb59d4cd/tools/perf/session/src/main.rs#L103-L200) processed independent ranges. The separate `scan` benchmark converted each record to an owned message. LowLatency and Trusted used borrowed records.

## License

Licensed under either [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
