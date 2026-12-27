# Lunary

<a href="https://lunyn.com"><img src="https://lunyn.com/lunarybench.png?" alt="Lunyn Banner" width="1280"></a>

Lunary is a safe (`#![forbid(unsafe_code)]`), zero-dependency Rust parser for all 23 message types in the [Nasdaq TotalView-ITCH 5.0 specification (September 14, 2026)](https://assets.ctfassets.net/mx0rke14e5yt/5Uz6MGJxbo4wRPou8KveFs/0c3143e52b4e9e586db7d9194c444326/9-14-26_TVITCH_5.0.pdf).

Both modes deliver the same records in order and report the same parsing errors.

- Use `LowLatency` for live input. It delivers borrowed messages synchronously and uses a 52-byte scratch buffer for split frames.
- Use `Replay` / `replay` for files and other finite readers. Workers decode in parallel. The calling thread delivers owned messages in input order.

Replay can read 128 KiB per worker before the first callback (384 KiB with three workers), or wait for EOF on shorter inputs. Use `LowLatency` for sockets or pipes whose writers may wait for a response. Input buffers and decoded messages together reserve about 0.84 MiB per worker on targets where `Message` is 80 bytes, excluding stacks and queues.

## Quickstart

```rust
use lunary::{LowLatency, StreamResult, replay};

fn main() -> StreamResult<()> {
    let frame = b"\0\x0cS\0\0\0\x01\0\0\0\0\0\x01O";
    let mut live = LowLatency::new();
    live.push(frame, |_msg| Ok(()))?;
    live.finish()?;

    replay(&frame[..], |_msg| Ok(()))?;
    Ok(())
}
```

```bash
cargo build --release
./target/release/itch-bench tests/data/mixed.itch all -i 5 -w 1
```

`itch-bench` times file I/O and owned message delivery in both modes, including `to_owned()` in `low-latency`. To compare borrowed and owned callbacks without file I/O in the timed interval, run `cargo run --release --example latency -- tests/data/mixed.itch 64`.

## Migrating from 0.2.x

| Previous API | Replacement |
| --- | --- |
| `Parser`, `ParserBuilder`, `ZeroCopyParser` | Pass length-prefixed chunks to `LowLatency::push` and call `finish` at EOF. Use `MessageRef::to_owned` to retain a record. |
| Mmap, batch and parallel parsers | Use `replay(reader, callback)` for up to three workers. To choose 1–32 workers, construct a `Replay` with `Replay::new` and call `run`. |
| `Config::strict_validation` | Both modes validate each frame and stop at the first error. `StreamError` carries the byte offset and underlying `ParseError`. |
| `simd`, `avx512`, `pinning`, `full`, `full-avx512` | Remove these Cargo features. The optional `allocator` feature selects mimalloc for `itch-bench`. |

For a single body without its two-byte length prefix, `MessageRef::decode` applies field validation. `MessageRef::decode_raw` checks only the type and layout.

Market Participant Position (`L`) accepts the [legacy state `E` (Excused/Withdrawn)](https://www.nasdaqtrader.com/content/technicalsupport/specifications/dataproducts/NQTVITCHspecification.pdf#page=10) alongside `A`, `W`, `S` and `D`. Stock Trading Action (`H`) preserves the reserved ASCII byte. Operational Halt (`h`) and Direct Listing (`O`) now use 21- and 48-byte bodies respectively.

## License

AGPL-3.0-or-later - GNU Affero General Public License
