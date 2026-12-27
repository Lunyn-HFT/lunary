# Lunary

<a href="https://lunyn.com"><img src="https://lunyn.com/lunarybench.png?" alt="Lunyn Banner" width="1280"></a>

Lunary is a safe, zero-dependency Rust parser for all 23 [Nasdaq TotalView-ITCH 5.0](https://assets.ctfassets.net/mx0rke14e5yt/5Uz6MGJxbo4wRPou8KveFs/0c3143e52b4e9e586db7d9194c444326/9-14-26_TVITCH_5.0.pdf) message types. Use `LowLatency` for live feeds and `Replay` for parallel file processing.

Both modes validate each message against the September 2026 specification and stop at the first error. They also accept legacy participant state `E` for older files.

## Quickstart

```bash
cargo build --release
./target/release/itch-bench tests/data/mixed.itch
```

## License

AGPL-3.0-or-later - GNU Affero General Public License
