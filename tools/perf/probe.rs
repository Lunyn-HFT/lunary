//! Same harness for both revisions. All allocation and file reads precede timing.
#![forbid(unsafe_code)]
mod percentile;
use lunary::{LowLatency, MessageRef, Progress};
use std::{hint::black_box, time::Instant};

const OVERFLOW: usize = 1_000_000;

fn pass(
    input: &[u8],
    chunk: usize,
    mut callback: impl FnMut(MessageRef<'_>),
    mut sample: impl FnMut(usize),
) -> Progress {
    let mut parser = LowLatency::new();
    for part in input.chunks(chunk) {
        let start = Instant::now();
        parser
            .push(part, |m| {
                callback(m);
                Ok(())
            })
            .unwrap();
        sample(start.elapsed().as_nanos() as usize);
    }
    parser.finish().unwrap()
}

fn measure(input: &[u8], chunk: usize, target: usize, callback: impl FnMut(MessageRef<'_>) + Copy) {
    let mut bins = vec![0usize; OVERFLOW + 1];
    let expected = pass(input, chunk, callback, |_| {});
    assert_eq!(expected.bytes as usize, input.len());
    let per_pass = input.len().div_ceil(chunk);
    let repeats = target.div_ceil(per_pass);
    let n = per_pass * repeats;
    let mut maximum = 0;
    let start = Instant::now();
    for _ in 0..repeats {
        let progress = pass(input, chunk, callback, |ns| {
            maximum = maximum.max(ns);
            bins[ns.min(OVERFLOW)] += 1;
        });
        assert_eq!(progress, expected);
    }
    let elapsed = start.elapsed();
    // The rate includes timing and histogram collection overhead.
    let rate = (expected.messages as f64 * repeats as f64) / elapsed.as_secs_f64() / 1e6;
    let percentile = |bp| {
        let mut rank = percentile::nearest_rank(n, bp);
        for (ns, &count) in bins.iter().enumerate() {
            if count >= rank {
                return ns;
            }
            rank -= count;
        }
        unreachable!()
    };
    assert_eq!(bins.iter().sum::<usize>(), n);
    println!(
        "{n} {} {rate:.6} {} {} {} {} {maximum} {}",
        expected.messages,
        percentile(5000),
        percentile(9900),
        percentile(9990),
        percentile(9999),
        bins[OVERFLOW]
    );
}

fn main() {
    let args: Vec<_> = std::env::args_os().collect();
    let input = std::fs::read(&args[1]).unwrap();
    let chunk = args[2].to_str().unwrap().parse().unwrap();
    let target = args[3].to_str().unwrap().parse().unwrap();
    assert!(!input.is_empty() && chunk > 0 && target > 0);
    match args[4].to_str().unwrap() {
        "borrowed" => measure(&input, chunk, target, |m| {
            black_box(m);
        }),
        "owned" => measure(&input, chunk, target, |m| {
            black_box(m.to_owned());
        }),
        _ => panic!("expected borrowed or owned"),
    }
}
