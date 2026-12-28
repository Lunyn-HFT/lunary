# Changes

## 1.0.0 candidate

### Validated scanning

- Added `scan(input, policy, callback)` for complete framed slices. Callbacks can retain views that borrow from the input. The `local_scan` example supports bounded reads and optional preloading.
- Streaming and complete slices share field checks and preserve prefix error ordering. MoldUDP64 packet staging uses the complete-slice decoder.

### Trusted archive scanning

- Added [`trusted::scan` and `trusted::scan_prefix`](docs/trusted.md) for zero-copy access to fields in known-good archives. Incorrect framing can cause panics or silent errors.
- Select `itch-bench --mode trusted --input DAY.itch` explicitly. Add `--selective` for timestamps only. The default and `all` still run only validated modes.

### Migrating from 0.3.1

- The `Replay` type, `replay()` function and worker pool have been removed. Use `LowLatency` for a reader or `scan` for a complete slice. Both deliver borrowed records in order. Use `to_owned()` to retain them. The CLI now accepts `--mode scan` and runs both validated paths by default.
- Use Rust 1.93 or newer. Add fallback arms to exhaustive matches on `ParseError` and `PacketError`. Both enums are now non-exhaustive.
- Existing constructors keep the compatible validation policy. Choose `Validation::Current` to reject retired participant state `E`.
- `Session::accept_with` now advances the checkpoint after callbacks return. Use `try_accept_with` for fallible writes and `request_until` to encode a gap request. Resume saved state with `Session::from_checkpoint`. See [retry behavior](docs/delivery.md).
- The [verification guide](docs/verification/README.md) covers reference decoders, archive reports and the capture checker. Throughput and push latency are measured separately.
