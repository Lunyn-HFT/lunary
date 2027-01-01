# Delivery and recovery

## Choose a feed revision

All policies check framing, timestamps and supported [ITCH 5.0](https://assets.ctfassets.net/mx0rke14e5yt/5Uz6MGJxbo4wRPou8KveFs/0c3143e52b4e9e586db7d9194c444326/9-14-26_TVITCH_5.0.pdf) fields. Prices keep their wire scales and fixed-width fields retain padding. `MessageRef::decode_raw` explicitly bypasses field checks on a single body. It still checks type and length.

- `Validation::Compatible` is the default. It accepts historical state `E` in participant messages (`L`). `Validation::Current` rejects that [retired state](https://www.nasdaqtrader.com/TraderNews.aspx?id=DTN2026-20). Both policies reject unlisted trading action reasons.
- `Validation::AllowUnknownReasons` uses compatible rules and preserves the entire trading action (`H`), including its four reason bytes. Appendix C describes the reason as informational. Lunary accepts new codes made of uppercase ASCII letters or digits with optional right padding using spaces. Call `is_known_trading_reason(action.reason)` to flag an unlisted code. An unknown trading state still fails validation.
- All policies accept the execution tag `E` and require `B` in non-cross trades (`P`). [Older files](https://www.nasdaqtrader.com/TraderNews.aspx?id=dtn2014-26) from before the [July 2014 change](https://www.nasdaqtrader.com/TraderNews.aspx?id=dtn2014-17) can contain `S` and fail validation. Choose the revision from feed provenance. Timestamps do not identify the date.

The CLI defaults to `scan`. With `scan` and `low-latency`, choose `--validation compatible` (default), `current` or `allow-unknown-reasons`. The last option warns once on stderr for the first unlisted reason. Trusted skips these checks. For JSON readers using binary64 numbers, add `--string-u64` to `--jsonl`. All eight-byte integers become decimal strings, including small values. Six-byte timestamps and smaller fields remain numeric.

## File and stream retries

`try_read(reader, policy, callback)` handles a blocking reader through EOF with one 64 KiB buffer. It retries interrupted reads, checks the final fragment and stops on the first error. Empty input returns zero messages in the library. The CLI rejects empty files. Use `LowLatency` when your application controls the read loop.

`LowLatency` stops on the first error. Earlier callbacks may have succeeded. Discard the failed stream. Call `finish()` at clean EOF to check the final fragment. Use `to_owned()` if you need to keep a record after the callback returns.

`scan` starts at byte zero of the supplied slice. A partial tail is an error even if earlier records were delivered. When scanning a slice taken from the middle of an archive, start at a known frame boundary and add its file offset to any reported offset. Use `LowLatency` across arbitrary read boundaries.

Use `try_read`, `try_scan` or `LowLatency::try_push` to return your own error type. `TryStreamError::Consumer` carries that error and the frame offset. Later calls on a failed stream report a terminal error. `TryStreamError::Stream` carries a parser or reader error.

Persist each successful write with the **next frame boundary** in decompressed bytes. Include the two-byte length prefix when counting. Use `Message::frame_len()` for owned records. Restart a fresh decoder at the saved boundary, using the same input and policy.

A frame or callback error reports the start of that frame. A reader error reports bytes received, possibly inside a frame. For example, if 17 bytes arrived and a 14-byte frame was committed, restart at **14**. Neither the reader position nor the diagnostic offset alone is a safe checkpoint. Check decompression errors separately.

## Packet retries

Start a new session with a trusted ten-byte session ID and next **message** number. For restarts, persist `session.checkpoint()` with the output, including at session end. Use `Session::from_checkpoint(saved)` to retain validation rules, duplicate history and closed state.

Scope saved state to the venue, product, feed, trading date and session. [Nasdaq’s overnight feed](https://www.nasdaq.com/docs/nasdaq-global-trading-hours-faqs#page=5) crosses midnight. Keep the sequence through midnight and rebuild symbol mappings on session change. A stock locate can be reassigned.

Supply one complete [MoldUDP64](https://nasdaqtrader.com/content/technicalsupport/specifications/dataproducts/moldudp64.pdf) downstream payload per call. An invalid packet emits nothing and preserves the cursor. Frame offsets start after the 20-byte header.

| API | When the cursor advances |
|---|---|
| `accept` | On successful validation. Restore your earlier checkpoint if subsequent processing fails. |
| `accept_with` | After every callback returns normally. Unwinding preserves the cursor. |
| `try_accept_with` | After every callback succeeds. A consumer error identifies the failing sequence. |

A retry after callback failure delivers the **whole packet** again. Earlier writes can survive. Commit output and checkpoint together or deduplicate by feed, session and sequence, checking for conflicting payloads.

- On `Gap`, hold the packet. Send `request_until(received)` to a trusted recovery server. Validate partial replies through the same session and repeat until caught up. Retry the held packet. Bound retries and resynchronize if recovery stalls.
- `Duplicate` matches the most recently accepted data range by start and count. An older copy may be `OutOfOrder`. Neither verifies byte equality. An `Overlap` can include unseen records. Recover from the trusted next number.
- Heartbeats and end markers do not consume numbers. A matching end closes the session and can be repeated. Investigate invalid bytes, a wrong session or overflow before continuing.

Run `cargo run --example recover_gap` to see [bounded recovery](../examples/recover_gap.rs) with synthetic replies. The example stages a copy of the cursor until the packet and checkpoint are saved together. A real receiver must also set a request deadline, stop reporting current data while a gap remains, and reload durable state after an uncertain write.

Lunary cannot authenticate the sender, detect every missing frame or identify a plausible but incorrect price. The caller owns input integrity, sockets, A/B arbitration, recovery and book state. See the [recovery tests](../tests/recovery.rs) and [packet tests](../tests/moldudp64.rs).
