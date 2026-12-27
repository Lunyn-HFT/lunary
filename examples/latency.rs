//! Time whole LowLatency::push calls including every callback and split frame.
//! Reader I/O and histogram updates are outside the measured interval.
#[path = "../src/bench/driver.rs"]
mod driver;

use lunary::{LowLatency, MessageRef, Progress};
use std::error::Error;
use std::hint::black_box;
use std::io::{BufReader, Read};
use std::path::PathBuf;
use std::time::Instant;

// Use one-nanosecond buckets with a final overflow bucket at one millisecond.
// Keep the exact maximum even if it lands in the overflow bucket.
const OVERFLOW: usize = 1_000_000;
struct Samples {
    bins: Vec<u64>,
    pushes: u64,
    max_ns: u128,
}

impl Samples {
    fn percentile(&self, basis_points: u64) -> String {
        let mut rank = (u128::from(self.pushes) * u128::from(basis_points)).div_ceil(10_000);
        for (ns, &count) in self.bins[..OVERFLOW].iter().enumerate() {
            if rank <= u128::from(count) {
                return format!("{ns}ns");
            }
            rank -= u128::from(count);
        }
        format!(">={OVERFLOW}ns")
    }

    fn report(&self, label: &str, chunk: usize, progress: Progress) {
        println!(
            "{label} whole push (chunk={chunk} bytes) n={} messages={} p50={} p95={} p99={} p99.9={} p99.99={} max={}ns",
            self.pushes,
            progress.messages,
            self.percentile(5_000),
            self.percentile(9_500),
            self.percentile(9_900),
            self.percentile(9_990),
            self.percentile(9_999),
            self.max_ns
        );
    }
}

fn measure(
    input: impl Read,
    chunk: usize,
    mut consume: impl FnMut(MessageRef<'_>),
) -> Result<(Samples, Progress, u64), Box<dyn Error>> {
    if !(1..=1_048_576).contains(&chunk) {
        return Err("chunk must be 1..=1048576 bytes".into());
    }
    let mut reader = driver::HashingReader::new(input);
    let mut buf = Vec::with_capacity(chunk + 1);
    let mut samples = Samples {
        bins: vec![0; OVERFLOW + 1],
        pushes: 0,
        max_ns: 0,
    };
    let mut parser = LowLatency::new();
    loop {
        buf.clear();
        if reader.by_ref().take(chunk as u64).read_to_end(&mut buf)? == 0 {
            break;
        }
        let start = Instant::now();
        parser.push(&buf, |msg| {
            consume(msg);
            Ok(())
        })?;
        let ns = start.elapsed().as_nanos();
        samples.bins[ns.min(OVERFLOW as u128) as usize] += 1;
        samples.pushes += 1;
        samples.max_ns = samples.max_ns.max(ns);
    }
    let progress = parser.finish()?;
    if samples.pushes == 0 {
        return Err("empty ITCH input, no pushes to measure".into());
    }
    Ok((samples, progress, reader.hash))
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let path = PathBuf::from(
        args.next()
            .ok_or_else(|| -> Box<dyn Error> { "usage: latency FILE [CHUNK_BYTES]".into() })?,
    );
    let chunk = match args.next() {
        Some(raw) => raw
            .to_str()
            .ok_or("non-UTF-8 CHUNK_BYTES argument")?
            .parse()?,
        None => 1024,
    };

    let (first_file, identity) = driver::open_regular(&path)?;
    let (borrowed, progress, digest_a) = measure(BufReader::new(first_file), chunk, |m| {
        black_box(m);
    })?;
    let (second_file, id_b) = driver::open_regular(&path)?;
    if id_b != identity {
        return Err("input file changed between passes".into());
    }
    let (owned, other, digest_b) = measure(BufReader::new(second_file), chunk, |m| {
        black_box(m.to_owned());
    })?;
    if progress != other || borrowed.pushes != owned.pushes || digest_a != digest_b {
        return Err("input changed between passes".into());
    }
    borrowed.report("borrowed", chunk, progress);
    owned.report("owned", chunk, other);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const EVENT: &[u8] = b"\0\x0cS\0\0\0\x01\0\0\0\0\0\x01O";

    #[test]
    fn every_push_has_one_sample_including_incomplete_pushes() {
        let data = EVENT.repeat(2);
        for chunk in [1, 13, 14, 15, 28, 64] {
            let (samples, progress, _) = measure(&data[..], chunk, |_| {}).unwrap();
            assert_eq!(samples.pushes, data.len().div_ceil(chunk) as u64);
            assert_eq!(samples.bins.iter().sum::<u64>(), samples.pushes);
            assert_eq!(progress.messages, 2);
        }
    }

    #[test]
    fn tail_percentiles_use_nearest_rank() {
        let mut samples = Samples {
            bins: vec![0; OVERFLOW + 1],
            pushes: 10_000,
            max_ns: 300,
        };
        samples.bins[100] = 9_990;
        samples.bins[200] = 9;
        samples.bins[300] = 1;
        assert_eq!(samples.percentile(9_990), "100ns");
        assert_eq!(samples.percentile(9_999), "200ns");
    }

    #[test]
    fn empty_input_and_bad_sizes_are_errors() {
        assert!(measure(&[][..], 1, |_| {}).is_err());
        assert!(measure(EVENT, 0, |_| {}).is_err());
        assert!(measure(EVENT, usize::MAX, |_| {}).is_err());
        assert!(measure(&EVENT[..13], 1, |_| {}).is_err());
    }
}
