# Changes

## 1.2.0

- New `try_read` validates a blocking reader through EOF with a single 64 KiB buffer. It preserves consumer errors and detects a partial last frame. See [the file example](examples/local_scan.rs).
- `lunary --input FILE` and `lunary --input -` now default to validated `scan`. Scripts that relied on an omitted mode failing should specify the mode explicitly. Trusted still requires a local file and explicit selection.
- Message validation shares the checked side, trading state and Price4 rules with typed accessors. Existing validation policies are unchanged.
- Fuzzing covers all three policies and multi-packet recovery. The release workflow records a [verification report](docs/verification/README.md) before crate publication. Each CLI archive still requires its own native tests.

## 1.1.0

### Checked fields

- Read order sides, trading states and all 18 Price (4) fields on borrowed and owned records with checked accessors such as `side()?`, `state()?` and `price4()?`. The [typed orders example](examples/typed_orders.rs) shows how to keep prices distinct from share counts. `Price4::raw()` returns the exact integer in ten-thousandths.
- Existing fields remain public. If an extension trait already defines a method with the same name and receiver, Rust prefers the inherent method. For an `AddOrderRef` value named `order`, call `MyOrderExt::side(&order)` to keep using your trait.

### Feed delivery

- `try_scan` and `LowLatency::try_push` preserve the original callback error and the byte offset of the failing frame. Match `TryStreamError::Consumer` to distinguish it from a parser error. Earlier successful callbacks are not rolled back.
- Opt into `Validation::AllowUnknownReasons` or use `--validation allow-unknown-reasons` in the CLI's `scan` and `low-latency` modes to preserve unlisted Stock Trading Action reasons. Use `is_known_trading_reason` to flag them. The default still rejects unlisted reasons, and every validation policy rejects unknown trading states. See [delivery and recovery](docs/delivery.md).

## 1.0.1

- Starting with 1.0.1, you can use Lunary under either [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE). Earlier releases retain their original licenses.
- Both validated CLI modes accept `--validation compatible|current`. The default remains compatible. Use `--jsonl --string-u64` in any mode to quote eight-byte integers for readers with limited numeric precision.
- The [archive and capture checks](docs/verification/README.md) can require an expected SHA-256 or a MoldUDP64 end marker. The [recovery example](examples/recover_gap.rs) demonstrates bounded requests and saving a packet with its checkpoint.
- The optional `allocator` feature now uses `mimalloc` 3.7. If your project links `mimalloc` 0.1.x, upgrade it or leave Lunary’s `allocator` feature disabled.

## 1.0.0

### Command line

- Run `lunary --mode scan --input DAY.itch` for a summary. Add `--jsonl` for one decoded record per line. Both validated modes accept standard input with `--input -`. Trusted requires a verified local file.
- The latency tools calculate percentile ranks with widened integers, including on 32-bit targets. The packaged README now includes the benchmark chart.

### Validated scanning

- Added `scan(input, policy, callback)` for complete framed slices. Callbacks can retain views that borrow from the input. The `local_scan` example supports bounded reads and optional preloading.
- Streaming and complete slices share field checks and preserve prefix error ordering. MoldUDP64 packet staging uses the complete-slice decoder.

### Trusted archive scanning

- Added [`trusted::scan` and `trusted::scan_prefix`](docs/trusted.md) for zero-copy access to fields in known-good archives. Incorrect framing can cause panics or silent errors.
- Select `itch-bench --mode trusted --input DAY.itch` explicitly. Add `--selective` for timestamps only. The default and `all` still run only validated modes.

### Migrating from 0.3.1

- The `Replay` type, `replay()` function and worker pool have been removed. Use `LowLatency` for a reader or `scan` for a complete slice. Both deliver borrowed records in order. Use `to_owned()` to retain them. `itch-bench` now accepts `--mode scan` and runs both validated paths by default. The new `lunary` CLI requires an explicit mode. Use `cargo run --bin itch-bench -- …` to run the benchmark from source.
- Use Rust 1.93 or newer. Add fallback arms to exhaustive matches on `ParseError` and `PacketError`. Both enums are now non-exhaustive.
- Existing constructors keep the compatible validation policy. Choose `Validation::Current` to reject retired participant state `E`.
- `Session::accept_with` now advances the checkpoint after callbacks return. Use `try_accept_with` for fallible writes and `request_until` to encode a gap request. Resume saved state with `Session::from_checkpoint`. See [retry behavior](docs/delivery.md).
- The [verification guide](docs/verification/README.md) covers reference decoders, archive reports and the capture checker. Throughput and push latency are measured separately.
