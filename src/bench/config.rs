use std::ffi::OsString;
use std::path::PathBuf;

pub const USAGE: &str = "\
Time Nasdaq TotalView-ITCH 5.0 decoding. The default modes validate every frame.
Use low-latency for streams or scan for blocks of file data.

Usage: itch-bench [OPTIONS] <file> [mode] [max_size_mb]
       itch-bench --mode <mode> --input <file> [max_size_mb]
       itch-bench --mode trusted --input <file> [--selective]

Arguments:
  <file>         Path to uncompressed ITCH 5.0 file
  [mode]         low-latency, scan, trusted, or all [default: all]
  [max_size_mb]  Explicit sample limit in MiB (default reads to EOF)

Options:
      --input <file>    File path instead of a positional argument
      --mode <mode>     Select a mode explicitly. Trusted assumes complete local
                        archives, skips validation and may panic on malformed data.
                        Trusted rejects size limits. The default (all) runs
                        low-latency and scan.
      --selective       Trusted only. Read just timestamps instead of all fields
  -i, --iterations <N>  Timed iterations (1..=100000) [default: 1]
  -w, --warmup <N>      Warmup iterations (0..=100000) [default: 0]
      --json            Create a new results.json
      --csv             Create a new results.csv
      --no-validate     Omit the extra ordered comparison in single-mode runs
  -h, --help            Print help
  -V, --version         Print version
";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    Human,
    Json,
    Csv,
}

impl OutputFormat {
    pub fn filename(self) -> Option<&'static str> {
        match self {
            Self::Human => None,
            Self::Json => Some("results.json"),
            Self::Csv => Some("results.csv"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    LowLatency,
    Scan,
    Trusted,
    All,
}

pub struct CliArgs {
    pub path: PathBuf,
    pub mode: Mode,
    pub iterations: usize,
    pub warmup_iterations: usize,
    pub output_format: OutputFormat,
    pub selective: bool,
    pub validate: bool,
    pub limit: Option<u64>,
}

pub enum Action {
    Help,
    Version,
    Run(CliArgs),
}

pub fn parse_cli_args() -> Result<Action, String> {
    parse_from(std::env::args_os().skip(1))
}

fn require_utf8(arg: &OsString, name: &str) -> Result<String, String> {
    arg.to_str()
        .map(ToOwned::to_owned)
        .ok_or_else(|| format!("non-UTF-8 value for {name}"))
}

pub fn parse_from<I: IntoIterator<Item = OsString>>(args: I) -> Result<Action, String> {
    let mut positional: Vec<OsString> = Vec::new();
    let mut input = None;
    let mut mode = None;
    let mut selective = false;
    let mut iterations: u32 = 1;
    let mut warmup: u32 = 0;
    let mut json = false;
    let mut csv = false;
    let mut validate = true;
    let mut end_opts = false;

    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        if !end_opts && let Some(flag) = arg.to_str() {
            match flag {
                "-h" | "--help" => return Ok(Action::Help),
                "-V" | "--version" => return Ok(Action::Version),
                "--" => {
                    end_opts = true;
                    continue;
                }
                "--input" | "--mode" => {
                    let slot = if flag == "--input" {
                        &mut input
                    } else {
                        &mut mode
                    };
                    if slot.is_some() {
                        return Err(format!("duplicate {flag}"));
                    }
                    *slot = Some(
                        iter.next()
                            .ok_or_else(|| format!("missing value for {flag}"))?,
                    );
                    continue;
                }
                "--selective" => {
                    selective = true;
                    continue;
                }
                "-i" | "--iterations" => {
                    let raw = iter
                        .next()
                        .ok_or_else(|| "missing value for --iterations".to_string())?;
                    let val = require_utf8(&raw, "--iterations")?;
                    iterations = val
                        .parse::<u32>()
                        .map_err(|_| format!("invalid --iterations value: {val}"))?;
                    if !(1..=100_000).contains(&iterations) {
                        return Err("iterations must be in 1..=100000".into());
                    }
                    continue;
                }
                "-w" | "--warmup" => {
                    let raw = iter
                        .next()
                        .ok_or_else(|| "missing value for --warmup".to_string())?;
                    let val = require_utf8(&raw, "--warmup")?;
                    warmup = val
                        .parse::<u32>()
                        .map_err(|_| format!("invalid --warmup value: {val}"))?;
                    if warmup > 100_000 {
                        return Err("warmup must be in 0..=100000".into());
                    }
                    continue;
                }
                "--json" => {
                    json = true;
                    continue;
                }
                "--csv" => {
                    csv = true;
                    continue;
                }
                "--no-validate" => {
                    validate = false;
                    continue;
                }
                other if other.starts_with('-') => {
                    return Err(format!("unknown option: {other}"));
                }
                _ => {}
            }
        }
        positional.push(arg);
    }

    if json && csv {
        return Err("--json and --csv cannot be combined".into());
    }
    if let Some(path) = input {
        positional.insert(0, path);
    }
    if let Some(name) = mode {
        if positional.is_empty() {
            return Err("--mode requires an input file".into());
        }
        positional.insert(1, name);
    }
    if positional.is_empty() || positional.len() > 3 {
        return Err("expected <file> [mode] [max_size_mb]".into());
    }

    let path = PathBuf::from(&positional[0]);
    let mode_str = match positional.get(1) {
        Some(raw) => require_utf8(raw, "mode")?,
        None => "all".to_string(),
    };
    let mode = match mode_str.as_str() {
        "low-latency" => Mode::LowLatency,
        "scan" => Mode::Scan,
        "all" => Mode::All,
        "trusted" => Mode::Trusted,
        other => {
            return Err(format!(
                "invalid mode '{other}'; expected low-latency, scan, trusted, or all"
            ));
        }
    };
    let limit = match positional.get(2) {
        Some(raw) => {
            let val = require_utf8(raw, "max_size_mb")?;
            let mb = val
                .parse::<u64>()
                .map_err(|_| format!("invalid max_size_mb value: {val}"))?;
            if mb == 0 {
                return Err("size limit must be positive".into());
            }
            Some(
                mb.checked_mul(1 << 20)
                    .ok_or_else(|| "size limit overflow".to_string())?,
            )
        }
        None => None,
    };

    if selective && mode != Mode::Trusted {
        return Err("--selective requires trusted mode".into());
    }
    if mode == Mode::Trusted && limit.is_some() {
        return Err("trusted requires a complete archive".into());
    }
    Ok(Action::Run(CliArgs {
        selective,
        path,
        mode,
        iterations: iterations as usize,
        warmup_iterations: warmup as usize,
        output_format: if json {
            OutputFormat::Json
        } else if csv {
            OutputFormat::Csv
        } else {
            OutputFormat::Human
        },
        validate,
        limit,
    }))
}
