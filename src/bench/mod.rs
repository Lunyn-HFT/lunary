//! File open, reads, decoding, owned delivery and worker joins are timed.
//! A separate, bounded pass verifies order and compares fields against wire offsets.
pub mod config;
mod driver;
#[cfg(test)]
mod tests;
mod trusted;
mod utils;

use config::{CliArgs, Mode, OutputFormat};
use driver::{FileIdentity, HashingReader, compare_next, digest_raw, open_regular};
use lunary::{Message, Progress, Replay, expected_length};
use std::fs::File;
use std::hint::black_box;
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::time::Instant;

type BenchResult<T> = Result<T, String>;
type Row<'a> = (&'a str, u64, f64, f64, f64);

/// Confirm that a truncation at `offset` is caused solely by `limit < size`,
/// not by physical truncation of the underlying file.
pub(crate) fn physical_frame_fits(file: &mut File, offset: u64, size: u64) -> BenchResult<bool> {
    if size.saturating_sub(offset) < 3 {
        return Ok(false);
    }
    file.seek(SeekFrom::Start(offset))
        .map_err(|e| e.to_string())?;
    let mut head = [0u8; 3];
    file.read_exact(&mut head).map_err(|e| e.to_string())?;
    if head[0] != 0 {
        return Ok(false);
    }
    let body_len = usize::from(u16::from_be_bytes([head[0], head[1]]));
    if expected_length(head[2]) != Some(body_len) {
        return Ok(false);
    }
    let frame_len = (body_len + 2) as u64;
    Ok(offset.checked_add(frame_len).is_some_and(|end| end <= size))
}

fn pass(
    args: &CliArgs,
    mode: &str,
    expected_identity: FileIdentity,
    mut consume: impl FnMut(Message) -> lunary::Result<()>,
) -> BenchResult<Progress> {
    let (file, id) = open_regular(&args.path)?;
    if id != expected_identity {
        return Err("input file changed between passes".into());
    }
    let size = id.size;
    if size == 0 {
        return Err("empty ITCH input".into());
    }
    let limit = args.limit.unwrap_or(u64::MAX);
    let mut source = file.take(limit);
    let mut seen = Progress::default();
    let emit = |m: Message| {
        let n = m.frame_len();
        consume(m)?;
        seen.messages += 1;
        seen.bytes += n as u64;
        Ok(())
    };
    let replay = (mode == "replay").then(Replay::default);
    let result = driver::decode(&mut source, replay, emit);
    let consumed_bytes = limit - source.limit();
    let mut inner = source.into_inner();
    match result {
        Err(e)
            if e.error.is_truncated()
                && limit < size
                && consumed_bytes == limit
                && physical_frame_fits(&mut inner, e.offset, size)? => {}
        Ok(progress) if progress == seen => (),
        Ok(_) => return Err("delivery count differs".into()),
        Err(e) => return Err(e.to_string()),
    }
    let end_meta = inner.metadata().map_err(|e| e.to_string())?;
    if consumed_bytes != size.min(limit) || FileIdentity::from_metadata(&end_meta) != id {
        return Err("input file changed during run".into());
    }
    if seen.messages == 0 {
        return Err("no complete messages".into());
    }
    Ok(seen)
}

/// Stream-hash the selected prefix while validating frames so malformed inputs
/// fail on the first bad chunk instead of scanning the entire file first.
pub(crate) fn digest_validated(mut file: File, size: u64, limit: u64) -> BenchResult<u64> {
    let mut reader = HashingReader::new(io::Read::by_ref(&mut file).take(limit));
    let mut parser = lunary::LowLatency::new();
    let mut buf = [0u8; 64 * 1024];
    let mut consumed = 0u64;
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        consumed += n as u64;
        parser
            .push(&buf[..n], |_| Ok(()))
            .map_err(|e| e.to_string())?;
    }
    let hash = reader.hash;
    match parser.finish() {
        Ok(progress) if progress.messages > 0 => Ok(hash),
        Ok(_) => Err("no complete messages".into()),
        Err(e)
            if e.error.is_truncated()
                && limit < size
                && consumed == limit
                && physical_frame_fits(&mut file, e.offset, size)? =>
        {
            Ok(hash)
        }
        Err(e) => Err(e.to_string()),
    }
}

pub fn run(args: CliArgs) -> BenchResult<()> {
    if !args.validate && args.mode == Mode::All {
        return Err("comparisons require ordered validation".into());
    }
    // Check even dangling symlinks before scanning the input. create_new below
    // still protects files created while the benchmark is running.
    if let Some(output) = args.output_format.filename() {
        match std::fs::symlink_metadata(output) {
            Ok(_) => return Err(format!("{output} already exists")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{output}: {e}")),
        }
    }
    let modes: &[&str] = match args.mode {
        Mode::LowLatency => &["low-latency"],
        Mode::Replay => &["replay"],
        Mode::Trusted => return trusted::run(&args),
        Mode::All => &["low-latency", "replay"],
    };
    let (probe, identity) = open_regular(&args.path)?;
    if identity.size == 0 {
        return Err("empty ITCH input".into());
    }
    let limit = args.limit.unwrap_or(u64::MAX);
    let selected_cap = identity.size.min(limit);
    let initial_digest = if args.validate {
        Some(digest_validated(probe, identity.size, limit)?)
    } else {
        None
    };

    let mut rows = Vec::new();
    let mut progress = None;
    let mut reference_digest = None;
    for &name in modes {
        let mut times = Vec::new();
        for i in 0..args.warmup_iterations + args.iterations {
            let start = Instant::now();
            let result = pass(&args, name, identity, |msg| {
                black_box(msg);
                Ok(())
            })?;
            let ms = start.elapsed().as_secs_f64() * 1000.0;
            if *progress.get_or_insert(result) != result {
                return Err("input or record count changed".into());
            }
            if i >= args.warmup_iterations {
                times.push(ms);
            }
        }
        let result = progress.unwrap();
        if args.validate {
            let (ref_file, ref_id) = open_regular(&args.path)?;
            if ref_id != identity {
                return Err("input file changed before verification".into());
            }
            let mut expected = BufReader::new(HashingReader::new(ref_file.take(result.bytes)));
            let verified = pass(&args, name, identity, |m| compare_next(&mut expected, m))?;
            if verified != result || expected.read(&mut [0]).map_err(|e| e.to_string())? != 0 {
                return Err("incomplete comparison".into());
            }
            let digest = expected.into_inner().hash;
            if *reference_digest.get_or_insert(digest) != digest {
                return Err("input content changed between modes".into());
            }
            let (post_file, post_id) = open_regular(&args.path)?;
            if post_id != identity
                || digest_raw(post_file, selected_cap)? != initial_digest.unwrap()
            {
                return Err("input content changed during benchmark".into());
            }
        }
        rows.push(summarize(name, result.messages, &mut times));
    }
    let bytes = progress.unwrap().bytes;
    let size = identity.size;
    if bytes < size {
        eprintln!("Size limit selected {bytes} complete bytes of {size}");
    }
    print_results(&rows, &args, bytes)
}

// Both throughput statistics use per-run millions of messages per second,
// with warmups already excluded.
fn summarize<'a>(name: &'a str, messages: u64, times_ms: &mut [f64]) -> Row<'a> {
    let median_ms = utils::median_f64(times_ms);
    for ms in &mut *times_ms {
        *ms = messages as f64 / (ms.max(1e-6) * 1000.0);
    }
    let median_mps = utils::median_f64(times_ms);
    let variance = utils::variance_f64(times_ms);
    (name, messages, median_ms, median_mps, variance)
}

fn print_results(rows: &[Row<'_>], config: &CliArgs, bytes: u64) -> BenchResult<()> {
    let Some(output) = config.output_format.filename() else {
        let delivery = if config.mode == Mode::Trusted {
            "borrowed, trusted archive, validation off, file I/O included"
        } else {
            "owned message delivery"
        };
        println!(
            "{} iterations, {} warmup, {bytes} bytes, {delivery}",
            config.iterations, config.warmup_iterations
        );
        for (name, n, ms, mps, _) in rows {
            println!("[{name}] Parsed {n} messages in {ms:.3} ms ({mps:.3} M msg/s)");
        }
        return Ok(());
    };
    let mut file =
        std::io::BufWriter::new(File::create_new(output).map_err(|e| format!("{output}: {e}"))?);
    if config.output_format == OutputFormat::Json {
        writeln!(
            file,
            r#"{{"bytes":{bytes},"iterations":{},"warmup_iterations":{},"results":["#,
            config.iterations, config.warmup_iterations
        )
        .map_err(|e| e.to_string())?;
        for (i, (name, n, ms, mps, var)) in rows.iter().enumerate() {
            if i > 0 {
                writeln!(file, ",").map_err(|e| e.to_string())?;
            }
            write!(
                file,
                r#"{{"name":"{name}","messages":{n},"time_ms":{ms},"mps":{mps},"variance":{var}}}"#
            )
            .map_err(|e| e.to_string())?;
        }
        writeln!(file, "]}}").map_err(|e| e.to_string())?;
    } else {
        writeln!(
            file,
            "name,messages,time_ms,mps,variance,iterations,warmup_iterations"
        )
        .map_err(|e| e.to_string())?;
        for (name, n, ms, mps, var) in rows {
            writeln!(
                file,
                "{name},{n},{ms},{mps},{var},{},{}",
                config.iterations, config.warmup_iterations
            )
            .map_err(|e| e.to_string())?;
        }
    }
    file.flush().map_err(|e| e.to_string())?;
    Ok(())
}
