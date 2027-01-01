#![forbid(unsafe_code)]

#[cfg(feature = "allocator")]
#[path = "../../allocator.rs"]
mod allocator;
#[path = "../../bench/driver.rs"]
mod driver;
mod json;

use lunary::{MessageRef, Progress, Validation, is_known_trading_reason};
use std::io::{self, BufWriter, Read, Write};
use std::process::ExitCode;
use std::time::Instant;

const USAGE: &str = "\
Usage: lunary [--mode <low-latency|scan|trusted>] --input <FILE|->
              [--validation <compatible|current|allow-unknown-reasons>] [--jsonl [--string-u64]]

Read uncompressed Nasdaq TotalView-ITCH 5.0 frames with two-byte lengths.
Use - for standard input in either validated mode.

  low-latency  Validate a stream and deliver each complete message immediately
  scan         Validate a file or stream in bounded blocks (default)
  trusted      Skip validation for a verified, unchanged local archive only.
               Invalid input may panic or produce incorrect results.

Validation for low-latency and scan defaults to compatible (accepts historical
participant state E). Use current to reject that state. With allow-unknown-reasons,
compatible rules apply and unlisted trading action reasons are preserved with
one warning on stderr. Trading states are still checked.
No mode detects missing whole frames or authenticates a file.

Print message count, bytes and elapsed time. With --jsonl, write one JSON
object per message instead. Errors go to stderr and earlier records may
already have been written. Add --string-u64 to quote eight-byte integers
for readers that lose precision above 2^53 - 1. Timestamps stay numeric.
";

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    LowLatency,
    Scan,
    Trusted,
}

fn parse(
    mode: Mode,
    policy: Validation,
    input: impl Read,
    mut output: Option<&mut dyn Write>,
    string_u64: bool,
) -> Result<Progress, String> {
    let mut warn = policy == Validation::AllowUnknownReasons;
    let emit = |message: MessageRef<'_>| {
        if warn
            && let MessageRef::StockTradingAction(action) = message
            && !is_known_trading_reason(action.reason)
        {
            let _ = writeln!(
                io::stderr(),
                "Warning: first unlisted trading action reason {:?}",
                String::from_utf8_lossy(action.reason)
            );
            warn = false;
        }
        if let Some(writer) = output.as_deref_mut() {
            json::validated(writer, message, string_u64)?;
        }
        Ok(())
    };
    match mode {
        Mode::LowLatency => driver::decode_with(input, policy, emit).map_err(|e| e.to_string()),
        Mode::Scan => driver::scan_blocks_with(input, policy, emit).map_err(|e| e.to_string()),
        Mode::Trusted => driver::trusted_blocks(input, &mut vec![0; 1024 * 1024], |frame| {
            if let Some(writer) = output.as_deref_mut() {
                json::trusted(writer, frame.message(), string_u64)?;
            }
            Ok(())
        }),
    }
}

fn run() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    let mut mode = None;
    let mut input = None;
    let mut validation = None;
    let mut jsonl = false;
    let mut string_u64 = false;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("-h" | "--help") => {
                print!("{USAGE}");
                return Ok(());
            }
            Some("-V" | "--version") => {
                println!("lunary {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            Some("--mode") if mode.is_none() => {
                mode = Some(match args.next().as_deref().and_then(|s| s.to_str()) {
                    Some("low-latency") => Mode::LowLatency,
                    Some("scan") => Mode::Scan,
                    Some("trusted") => Mode::Trusted,
                    _ => return Err("expected --mode low-latency, scan or trusted".into()),
                });
            }
            Some("--input") if input.is_none() => {
                input = Some(args.next().ok_or("missing --input path")?);
            }
            Some("--validation") if validation.is_none() => {
                validation = Some(match args.next().as_deref().and_then(|s| s.to_str()) {
                    Some("compatible") => Validation::Compatible,
                    Some("current") => Validation::Current,
                    Some("allow-unknown-reasons") => Validation::AllowUnknownReasons,
                    _ => return Err(format!("invalid --validation option\n{USAGE}")),
                });
            }
            Some("--jsonl") if !jsonl => jsonl = true,
            Some("--string-u64") if !string_u64 => string_u64 = true,
            _ => return Err(format!("unknown or repeated argument {arg:?}\n{USAGE}")),
        }
    }
    let mode = mode.unwrap_or(Mode::Scan);
    let path = input.ok_or(USAGE)?;
    if mode == Mode::Trusted && validation.is_some() {
        return Err("trusted mode skips validation and cannot use --validation".into());
    }
    if string_u64 && !jsonl {
        return Err("--string-u64 requires --jsonl".into());
    }
    let policy = validation.unwrap_or_default();
    let input: Box<dyn Read> = if path == "-" {
        if mode == Mode::Trusted {
            return Err("trusted mode requires a verified local archive".into());
        }
        Box::new(io::stdin().lock())
    } else {
        Box::new(driver::open_regular(path.as_ref())?.0)
    };

    let start = Instant::now();
    let mut stdout = io::stdout().lock();
    let progress = if jsonl && mode != Mode::LowLatency {
        let mut writer = BufWriter::with_capacity(64 * 1024, &mut stdout);
        let result = parse(mode, policy, input, Some(&mut writer), string_u64);
        writer.flush().map_err(|e| e.to_string())?;
        result?
    } else {
        parse(
            mode,
            policy,
            input,
            jsonl.then_some(&mut stdout),
            string_u64,
        )?
    };
    if progress.messages == 0 {
        return Err("empty ITCH input".into());
    }
    if !jsonl {
        writeln!(
            stdout,
            "messages={} bytes={} elapsed_ms={:.3}",
            progress.messages,
            progress.bytes,
            start.elapsed().as_secs_f64() * 1000.0
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Error: {error}");
            ExitCode::FAILURE
        }
    }
}
