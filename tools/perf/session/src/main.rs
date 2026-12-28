//! Linux full-session benchmark. Use a complete uncompressed archive that fits
//! in memory and allow one file-sized temporary copy in TMPDIR.
//! RUSTFLAGS="-C target-cpu=native" cargo run --release --locked --manifest-path tools/perf/session/Cargo.toml -- DAY.itch
//! Append --latency to measure 1 KiB pushes separately. Use taskset to restrict CPUs.
mod fields;
#[path = "../../../../src/bench/wire.rs"]
mod wire;

use lunary::{LowLatency, MessageRef, Replay, trusted};
use std::{fs::File, io, sync::Barrier, thread, time::Instant};

const ROUNDS: usize = 10;
const CHUNK: usize = 64 * 1024;
#[derive(Debug, Default, Clone, Copy, Eq, PartialEq)]
struct Digest {
    n: u64,
    h: u64,
}
impl Digest {
    #[inline(always)]
    fn add(&mut self, x: u64) {
        self.n += 1;
        self.h = self.h.rotate_left(11).wrapping_add(x)
    }
}

#[derive(Clone, Copy)]
enum Mode {
    LowLatency,
    Replay(Option<usize>),
    Trusted,
}

fn pass(data: &[u8], mode: Mode) -> Digest {
    let mut d = Digest::default();
    match mode {
        Mode::LowLatency => {
            let mut p = LowLatency::new();
            for part in data.chunks(CHUNK) {
                p.push(part, |m| {
                    d.add(fields::borrowed(m));
                    Ok(())
                })
                .unwrap();
            }
            let a = p.finish().unwrap();
            assert_eq!((a.messages, a.bytes), (d.n, data.len() as u64));
        }
        Mode::Replay(workers) => {
            let p = workers.map_or_else(Replay::default, |n| Replay::new(n).unwrap());
            let a = p
                .run(data, |m| {
                    d.add(fields::owned(m));
                    Ok(())
                })
                .unwrap();
            assert_eq!((a.messages, a.bytes), (d.n, data.len() as u64));
        }
        Mode::Trusted => trusted::scan(data, |f| d.add(fields::lazy(f))),
    }
    d
}

type Part<'a> = (&'a [u8], Digest);

// Read every page before timing. Check explicit offsets independently of the
// shared layout and establish a separate ordered digest for each byte range.
fn prepare(data: &[u8], workers: usize) -> Result<(Digest, Vec<Part<'_>>), String> {
    let mut all = Digest::default();
    let mut split = Vec::new();
    let mut piece = Digest::default();
    let mut start = 0;
    let mut pos = 0;
    let boundary = |index: usize| (data.len() as u128 * index as u128 / workers as u128) as usize;
    let mut next = boundary(1);
    while pos < data.len() {
        let bad = || format!("incomplete frame at byte {pos}");
        let prefix = data[pos..].first_chunk().ok_or_else(bad)?;
        let len = u16::from_be_bytes(*prefix) as usize;
        let end = pos + 2 + len;
        let body = data.get(pos + 2..end).ok_or_else(bad)?;
        let m = MessageRef::decode(body)
            .map_err(|e| format!("byte {pos}: {e}"))?
            .to_owned();
        if let Some(field) = wire::mismatch(&m, body) {
            return Err(format!("wire mismatch at byte {pos} in {field}"));
        }
        let x = fields::owned(m);
        all.add(x);
        piece.add(x);
        pos = end;
        if pos >= next || pos == data.len() {
            split.push((&data[start..pos], piece));
            start = pos;
            next = boundary(split.len() + 1);
            piece = Digest::default();
        }
    }
    if all.n == 0 {
        return Err("empty archive".into());
    }
    Ok((all, split))
}

// Independent ranges have no global ordering step. Start after all workers
// are ready. If spawning fails, dropping the senders releases waiting threads.
fn parallel(parts: &[Part<'_>], mode: Mode) -> u128 {
    let ready = Barrier::new(parts.len() + 1);
    let launch = Barrier::new(parts.len() + 1);
    thread::scope(|scope| {
        let mut handles = Vec::new();
        let mut senders = Vec::new();
        for &(data, _) in parts {
            let (tx, rx) = std::sync::mpsc::channel();
            let (ready, launch) = (&ready, &launch);
            handles.push(scope.spawn(move || {
                rx.recv().ok()?;
                ready.wait();
                launch.wait();
                Some(pass(data, mode))
            }));
            senders.push(tx);
        }
        for tx in senders {
            tx.send(()).unwrap();
        }
        ready.wait();
        let t = Instant::now();
        launch.wait();
        let out: Vec<_> = handles
            .into_iter()
            .map(|h| h.join().unwrap().unwrap())
            .collect();
        let ns = t.elapsed().as_nanos();
        for (got, (_, expected)) in out.iter().zip(parts) {
            assert_eq!(got, expected);
        }
        ns
    })
}

fn throughput(data: &[u8], expected: Digest, parts: &[Part<'_>], cpus: usize) {
    let workers = cpus.saturating_sub(1).clamp(1, 32);
    let mut modes = vec![
        ("LowLatency", Mode::LowLatency, 1),
        ("Replay", Mode::Replay(None), 1),
        ("Trusted", Mode::Trusted, 1),
    ];
    if parts.len() > 1 {
        modes.extend([
            ("LowLatency-sharded", Mode::LowLatency, parts.len()),
            ("Replay-scaled", Mode::Replay(Some(workers)), 1),
            ("Trusted-sharded", Mode::Trusted, parts.len()),
        ]);
    }
    eprintln!(
        "available CPUs={cpus}, default replay workers={}, scaled replay workers={workers}",
        cpus.min(3)
    );
    for (i, (b, d)) in parts.iter().enumerate() {
        eprintln!(
            "range {i}: {} bytes, {} messages, checksum {:016x}",
            b.len(),
            d.n,
            d.h
        );
    }
    println!("round,position,mode,ranges,bytes,messages,elapsed_ns,million_messages_s,GB_s");
    let mut rates = vec![Vec::new(); modes.len()];
    for round in 0..ROUNDS {
        for j in 0..modes.len() {
            let k = if round % 2 == 0 {
                j
            } else {
                modes.len() - 1 - j
            };
            let idx = (k + round / 2) % modes.len();
            let (name, mode, ranges) = modes[idx];
            let ns = if ranges > 1 {
                parallel(parts, mode)
            } else {
                let start = Instant::now();
                let d = pass(data, mode);
                let ns = start.elapsed().as_nanos();
                assert_eq!(d, expected);
                ns
            };
            assert!(ns > 0);
            let rate = expected.n as f64 * 1000. / ns as f64;
            let gb = data.len() as f64 / ns as f64;
            rates[idx].push(rate);
            println!(
                "{},{},{name},{ranges},{},{},{ns},{rate:.6},{gb:.6}",
                round + 1,
                j + 1,
                data.len(),
                expected.n
            );
        }
    }
    for ((name, _, _), values) in modes.iter().zip(rates) {
        let best = values.iter().copied().reduce(f64::max).unwrap();
        let mean = values.iter().sum::<f64>() / ROUNDS as f64;
        eprintln!("{name}: peak {best:.3}, mean {mean:.3} million messages/s over {ROUNDS} passes");
    }
}

fn latency(data: &[u8], expected: Digest) {
    assert_eq!(pass(data, Mode::LowLatency), expected);
    println!("round,pushes,p50_ns,p99_ns,p999_ns,p9999_ns,max_ns,at_least_1ms");
    for i in 1..=ROUNDS {
        let mut lat = vec![0u64; data.len().div_ceil(1024)];
        let mut p = LowLatency::new();
        let mut d = Digest::default();
        for (dst, part) in lat.iter_mut().zip(data.chunks(1024)) {
            let t = Instant::now();
            p.push(part, |m| {
                d.add(fields::borrowed(m));
                Ok(())
            })
            .unwrap();
            *dst = t.elapsed().as_nanos() as u64;
        }
        assert_eq!(p.finish().unwrap().bytes, data.len() as u64);
        assert_eq!(d, expected);
        lat.sort_unstable();
        let q = |bp: usize| lat[(lat.len() * bp).div_ceil(10000) - 1];
        println!(
            "{i},{},{},{},{},{},{},{}",
            lat.len(),
            q(5000),
            q(9900),
            q(9990),
            q(9999),
            q(10000),
            lat.len() - lat.partition_point(|&x| x < 1000000)
        );
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let usage = "usage: lunary-session FILE [--latency]";
    let mut args = std::env::args_os().skip(1);
    let path = args.next().ok_or(usage)?;
    let timing = match (args.next(), args.next()) {
        (None, None) => false,
        (Some(x), None) if x == "--latency" => true,
        _ => return Err(usage.into()),
    };
    if !std::fs::metadata(&path)?.is_file() {
        return Err("expected a regular archive file".into());
    }
    let mut input = File::open(path)?;
    let size = input.metadata()?.len();
    let mut private = tempfile::tempfile()?;
    if size == 0 || io::copy(&mut input, &mut private)? != size {
        return Err("empty archive or size changed during copy".into());
    }
    // SAFETY: the temporary file has no persistent name. Its only writable
    // handle is private to this function and is dropped before any access.
    let data = unsafe { memmap2::Mmap::map(&private)? };
    drop(private);
    let cpus = thread::available_parallelism()?.get();
    let (expected, parts) = prepare(&data, if timing { 1 } else { cpus })?;
    eprintln!(
        "{} bytes, {} messages, checksum {:016x}",
        data.len(),
        expected.n,
        expected.h
    );
    if timing {
        latency(&data, expected)
    } else {
        throughput(&data, expected, &parts, cpus)
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const MIXED: &[u8] = include_bytes!("../../../../tests/data/mixed.itch");

    #[test]
    fn every_mode_and_range_matches_checked_fields() {
        let data = MIXED.repeat(100);
        let (expected, parts) = prepare(&data, 8).unwrap();
        assert_eq!(parts.len(), 8);
        assert_eq!(expected.n, 2300);
        parallel(&parts, Mode::LowLatency);
        parallel(&parts, Mode::Trusted);
        assert_eq!(
            parts.iter().map(|(b, _)| b.len()).sum::<usize>(),
            data.len()
        );
        for mode in [
            Mode::LowLatency,
            Mode::Trusted,
            Mode::Replay(Some(3)),
            Mode::Replay(Some(7)),
        ] {
            assert_eq!(pass(&data, mode), expected);
            for &(bytes, digest) in &parts {
                assert_eq!(pass(bytes, mode), digest);
            }
        }
    }

    #[test]
    fn rejects_incomplete_or_invalid_data_before_trusted_scans() {
        assert!(prepare(&[], 8).is_err());
        assert!(prepare(&MIXED[..MIXED.len() - 1], 8).is_err());
        let mut invalid = MIXED.to_vec();
        invalid[13] = b'?';
        assert!(prepare(&invalid, 8).is_err());
    }
}
