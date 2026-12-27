//! Paired timing comparison. Run through check.sh to pin both probes to one CPU.
#![forbid(unsafe_code)]
use std::{env, fmt::Write, fs, path::Path, process::Command};

const FIELDS: [&str; 9] = [
    "pushes", "messages", "mps", "p50", "p99", "p999", "p9999", "max", "overflow",
];
type Row = [f64; FIELDS.len()];
type Pair = [Row; 2];

fn measure(binary: &Path, input: &str, chunk: &str, samples: &str, mode: &str) -> Row {
    let output = Command::new(binary)
        .args([input, chunk, samples, mode])
        .output()
        .expect("start probe");
    assert!(
        output.status.success(),
        "probe failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = std::str::from_utf8(&output.stdout).expect("probe output");
    let mut fields = text.split_whitespace();
    let row: Row = std::array::from_fn(|i| {
        let s = fields.next().expect("missing measurement");
        if FIELDS[i] == "mps" {
            s.parse().expect("rate")
        } else {
            s.parse::<u64>().expect("count or time") as f64
        }
    });
    assert!(fields.next().is_none() && row[2].is_finite() && row[2] > 0.0);
    assert!(
        row[0] >= samples.parse().unwrap() && row[1] > 0.0,
        "insufficient observations"
    );
    assert!(row[6] < 1_000_000.0, "p99.99 outside histogram");
    row
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_unstable_by(f64::total_cmp);
    let n = values.len();
    (values[n / 2] + values[(n - 1) / 2]) / 2.0
}

fn evaluate(pairs: &[Pair], tail: bool) -> Vec<&'static str> {
    let mut failures = Vec::new();
    for (i, sign, limit) in [(2, -1.0, 0.15), (4, 1.0, 0.25), (6, 1.0, 0.50)] {
        if i == 6 && !tail {
            continue;
        }
        let slower: Vec<_> = pairs
            .iter()
            .map(|[base, candidate]| sign * (candidate[i] - base[i]) / base[i].max(1e-9))
            .collect();
        if slower.iter().filter(|&&x| x > 0.0).count() * 5 >= 4 * pairs.len()
            && median(slower) > limit
        {
            failures.push(FIELDS[i]);
        }
    }
    failures
}

fn json(row: &Row) -> String {
    // Only static keys and finite numbers are emitted.
    let fields: Vec<_> = FIELDS
        .iter()
        .zip(row)
        .map(|(key, value)| format!(r#""{key}":{value}"#))
        .collect();
    format!("{{{}}}", fields.join(","))
}

fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    let [
        dir,
        input,
        cpu,
        rounds,
        samples,
        chunk,
        tail,
        digest,
        output,
    ] = args.as_slice()
    else {
        panic!("use tools/perf/check.sh")
    };
    let rounds: usize = rounds.parse().unwrap();
    let tail: bool = tail.parse().unwrap();
    let mut report =
        format!(r#"{{"cpu":{cpu},"chunk":{chunk},"tail_gate":{tail},"input_sha256":"{digest}""#);
    let mut failures = Vec::new();
    for mode in ["borrowed", "owned"] {
        let run = |name: &str| measure(&Path::new(dir).join(name), input, chunk, samples, mode);
        let mut pairs = Vec::new();
        write!(report, ",\n\"{mode}\":[").unwrap();
        for i in 0..rounds {
            let [base, candidate] = if i % 2 == 0 {
                [run("baseline"), run("candidate")]
            } else {
                let candidate = run("candidate");
                [run("baseline"), candidate]
            };
            assert_eq!(base[..2], candidate[..2], "mismatched pushes or messages");
            if i > 0 {
                report.push(',');
            }
            writeln!(
                report,
                r#"{{"baseline":{},"candidate":{}}}"#,
                json(&base),
                json(&candidate)
            )
            .unwrap();
            pairs.push([base, candidate]);
        }
        report.push(']');
        for (idx, name) in ["baseline", "candidate"].iter().enumerate() {
            let row = std::array::from_fn(|i| median(pairs.iter().map(|p| p[idx][i]).collect()));
            println!("{mode} {name} median {}", json(&row));
        }
        for key in evaluate(&pairs, tail) {
            failures.push(format!("{mode}.{key}"));
        }
    }
    writeln!(report, ",\n\"regressions\":{failures:?}}}").unwrap();
    fs::write(output, report).expect("write timing report");
    if !failures.is_empty() {
        eprintln!("regressions: {}", failures.join(", "));
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(mps: f64, p99: f64, tail: f64) -> Pair {
        let mut base = [0.; 9];
        base[2] = 30.;
        base[4] = 1000.;
        base[6] = 12000.;
        let mut candidate = base;
        candidate[2] = mps;
        candidate[4] = p99;
        candidate[6] = tail;
        [base, candidate]
    }
    #[test]
    fn isolated_pause_is_tolerated() {
        let mut pairs = [sample(30., 1000., 12000.); 9];
        pairs[0] = sample(1., 100000., 50000.);
        assert!(evaluate(&pairs, true).is_empty());
    }
    #[test]
    fn sustained_slowdown_fails() {
        let mut pairs = [sample(24., 1500., 20000.); 9];
        pairs[8] = sample(30., 1000., 12000.);
        assert_eq!(evaluate(&pairs, false), ["mps", "p99"]);
        assert_eq!(evaluate(&pairs, true), ["mps", "p99", "p9999"]);
    }
    #[test]
    fn noisy_direction_is_inconclusive() {
        let mut pairs = [sample(20., 1000., 12000.); 9];
        pairs[..3].fill(sample(40., 1000., 12000.));
        assert!(evaluate(&pairs, false).is_empty());
    }
}
