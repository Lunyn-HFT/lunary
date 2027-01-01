//! Generate reproducible benchmark input or libFuzzer seeds from complete frames.
#![forbid(unsafe_code)]
use std::{
    fs,
    io::{self, BufWriter, Write},
    path::Path,
};

const MIXED: &[u8] = include_bytes!("../tests/data/mixed.itch");

fn frames() -> Vec<&'static [u8]> {
    let mut data = MIXED;
    let mut result = Vec::new();
    while !data.is_empty() {
        let len = 2 + usize::from(u16::from_be_bytes([data[0], data[1]]));
        assert!((14..=52).contains(&len) && len <= data.len());
        result.push(&data[..len]);
        data = &data[len..];
    }
    assert_eq!(result.len(), 23);
    result
}

fn benchmark(path: &Path) -> io::Result<()> {
    let mut out = BufWriter::new(fs::File::create(path)?);
    let mut frames = frames();
    let mut seed = 26u32;
    for _ in 0..16384 {
        // Deterministic Fisher-Yates shuffle with xorshift32.
        for i in (1..frames.len()).rev() {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            frames.swap(i, seed as usize % (i + 1));
        }
        for frame in &frames {
            out.write_all(frame)?;
        }
    }
    out.flush()
}

fn packet(count: u16, frames: &[u8]) -> Vec<u8> {
    [
        &b"SESSION001"[..],
        &1u64.to_be_bytes(),
        &count.to_be_bytes(),
        frames,
    ]
    .concat()
}

fn fuzz(root: &Path) -> io::Result<()> {
    fs::write(root.join("small/mixed"), [&[0][..], MIXED].concat())?;
    for count in [0, u16::MAX, 23] {
        fs::write(
            root.join(format!("udp/count_{count}")),
            packet(count, if count == 23 { MIXED } else { &[] }),
        )?;
    }
    for frame in frames() {
        let tag = frame[2];
        fs::write(
            root.join(format!("small/type_{tag}")),
            [&[1][..], frame].concat(),
        )?;
        fs::write(root.join(format!("udp/type_{tag}")), packet(1, frame))?;
    }
    // Each policy sees the same unlisted reason and retired participant state.
    for (i, &selector) in [0u8, 64, 128].iter().enumerate() {
        for frame in frames().into_iter().filter(|f| matches!(f[2], b'H' | b'L')) {
            let mut body = frame.to_vec();
            let n = body.len();
            if body[2] == b'H' {
                body[n - 4..].copy_from_slice(b"Z9  ");
            } else {
                body[n - 1] = b'E';
            }
            let name = format!("policy_{i}_{}", body[2]);
            fs::write(
                root.join("small").join(&name),
                [&[selector][..], &body].concat(),
            )?;
            let mut udp = packet(1, &body);
            udp[0] = [2, 0, 1][i];
            fs::write(root.join("udp").join(name), udp)?;
        }
    }
    // Exercise one-byte and multi-frame pushes over a long mixed stream.
    for selector in [0u8, 63] {
        let mut seed = vec![selector];
        seed.extend(MIXED.repeat(270));
        fs::write(root.join(format!("multi/chunks_{selector}")), seed)?;
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args_os().collect();
    match args[1].to_str() {
        Some("benchmark") => benchmark(Path::new(&args[2])),
        Some("fuzz") => fuzz(Path::new(&args[2])),
        _ => panic!("expected benchmark or fuzz"),
    }
}
