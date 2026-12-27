//! Matched replay experiment. Use 0 for serial, 1..=32 for a worker pool.
//! Verify every message in order in a separate untimed pass.
#[path = "../src/bench/driver.rs"]
mod driver;

use lunary::Replay;
use std::error::Error;
use std::hint::black_box;
use std::io::{BufReader, Read};
use std::path::PathBuf;
use std::time::Instant;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let usage = || -> Box<dyn Error> { "usage: compare FILE WORKERS".into() };
    let path = PathBuf::from(args.next().ok_or_else(usage)?);
    let workers_raw = args.next().ok_or_else(usage)?;
    let workers: usize = workers_raw
        .to_str()
        .ok_or("non-UTF-8 WORKERS argument")?
        .parse()?;
    let replay = if workers == 0 {
        None
    } else {
        Some(Replay::new(workers)?)
    };

    let (ref_file, identity) = driver::open_regular(&path)?;
    if identity.size == 0 {
        return Err("empty ITCH input".into());
    }
    let mut expected = BufReader::new(driver::HashingReader::new(ref_file));
    let (src_file, src_id) = driver::open_regular(&path)?;
    if src_id != identity {
        return Err("input file changed before verification".into());
    }
    let verified = driver::decode(src_file, replay, |m| driver::compare_next(&mut expected, m))?;
    if verified.messages == 0 {
        return Err("empty ITCH input".into());
    }
    if expected.read(&mut [0])? != 0 {
        return Err("incomplete comparison".into());
    }
    let expected_digest = expected.into_inner().hash;

    let mut times = Vec::new();
    for run in 0..=7 {
        let start = Instant::now();
        let (file, id) = driver::open_regular(&path)?;
        if id != identity {
            return Err("input file changed between runs".into());
        }
        let result = driver::decode(file, replay, |m| {
            black_box(m);
            Ok(())
        })?;
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        if result != verified {
            return Err("input or record count changed".into());
        }
        if run > 0 {
            times.push(ms);
        }
    }
    let (post_file, post_id) = driver::open_regular(&path)?;
    if post_id != identity || driver::digest_raw(post_file, identity.size)? != expected_digest {
        return Err("input content changed during benchmark".into());
    }

    times.sort_by(f64::total_cmp);
    println!(
        "workers={workers} {verified:?} median_ms={:.3} ms={times:.3?}",
        times[3]
    );
    Ok(())
}
