# Trusted mode for local ITCH archives

Choose Trusted for repeated analytics on a stable, uncompressed archive whose framing you already trust. Use LowLatency for live data or `scan` to validate a complete slice. To establish trust in an unfamiliar archive, run a validated scan first and retain the same bytes.

## Input contract

Each two-byte big-endian prefix must describe the exact body size of one of Lunary’s 23 supported ITCH 5.0 layouts. The length includes the tag. Start and end on frame boundaries. Never pass a network packet, compressed file or changing file directly to this path.

The scanner assumes the high length byte is zero. It skips tag/length agreement, timestamp, price, symbol and code validation. There are no error offsets, checkpoints or retry guarantees. A bad length can desynchronize the scan. Malformed data may panic or produce plausible wrong results. Rust’s memory safety still holds.

## Read only the required fields

The sample in the source tree contains one add order of each type. Sum shares from both `AddOrder` (`A`) and `AddOrderWithMpid` (`F`).

```rust
use lunary::trusted::{Message, scan};

fn added_shares(data: &[u8]) -> u64 {
    let mut total = 0;
    scan(data, |frame| {
        let shares = match frame.message() {
            Message::AddOrder(m) => m.shares(),
            Message::AddOrderWithMpid(m) => m.shares(),
            _ => return,
        };
        total += u64::from(shares);
    });
    total
}

let sample = include_bytes!("../tests/data/mixed.itch");
assert_eq!(added_shares(sample), 33_818_120);
```

Use `frame.timestamp()`, `frame.stock_locate()`, `frame.tracking_number()` or `frame.msg_type()` directly for common fields. Call `frame.message()` once for a typed view. Strings borrow padded bytes, single-byte codes remain bytes and prices retain the original scale. Views can live as long as the input slice.

The same loop powers `scan_prefix` for callers reading blocks. Keep its returned suffix and append the next read before resuming. At EOF the suffix must be empty. Both commands reuse a 1 MiB buffer, copy only the unfinished tail and reject empty files and incomplete tails.

- `lunary --mode trusted --input DAY.itch` counts frames. Use `--jsonl` to decode and write every field.
- `itch-bench --mode trusted --input DAY.itch` counts and checksums every field in wire order. Use `--selective` for timestamps alone. Trusted benchmarking rejects size caps.

## How to use the wire format efficiently

The [Nasdaq specification, pages 4–5 and Appendix A](https://assets.ctfassets.net/mx0rke14e5yt/5Uz6MGJxbo4wRPou8KveFs/0c3143e52b4e9e586db7d9194c444326/9-14-26_TVITCH_5.0.pdf) separates ITCH bodies from the transport that sequences them. The two-byte prefix here belongs to Lunary’s archive input. A live SoupBinTCP session or MoldUDP64 datagram needs its own handling.

| Consumer | Cheapest applicable operation | Important boundary |
|---|---|---|
| Time bucket | Read `timestamp()` | Nanoseconds since midnight. Retain the session date separately. |
| Single instrument | Compare `stock_locate()` before calling `message()` | Rebuild the symbol mapping each session. Locate zero can appear on system messages. |
| One event type | Filter by `msg_type()`, then request typed fields | Decide explicitly which related tags to include, such as both A and F for adds. |
| All fields | Match `message()` once | Consume codes as bytes and fixed text with its padding. |
| Retained data | Keep a view while the original bytes live or copy the selected values | Finish work on a file buffer before refilling it. |

## Verification

Run `cargo test --locked --test trusted --test cli --test allocations`. The tests exercise every field, misaligned starts, arbitrary field bytes, retained borrows, each possible read split in the mixed fixture and explicit CLI opt-in. The tests check all 23 distinct tags against a separately maintained wire-offset table and move a split length prefix across a 1 MiB file read. The counting allocator checks that 11,500 typed callbacks allocate nothing in the scan. The validated driver and its ordered comparison remain separate. The legacy `--no-validate` option never selects Trusted.
