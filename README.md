# Lunary

<a href="https://lunyn.com"><img src="https://lunyn.com/lunarybench.png?" alt="Lunyn Banner" width="1280"></a>

Lunary is a safe (`#![forbid(unsafe_code)]`), zero-dependency Rust parser for all 23 message types in the Nasdaq TotalView-ITCH 5.0 specification (September 14, 2026).

It provides two modes that produce the same records, order, and errors:

- `LowLatency`: synchronous incremental parsing over borrowed slices with a 52-byte scratch buffer for split frames.
- `Replay` / `replay`: bounded-memory parallel file and reader replay delivering owned messages in input order.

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

## License

AGPL-3.0-or-later - GNU Affero General Public License
