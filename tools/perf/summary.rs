//! Median paired rate change with a deterministic percentile bootstrap over whole pairs.
#![forbid(unsafe_code)]
fn median(a: &mut [f64]) -> f64 {
    a.sort_unstable_by(f64::total_cmp);
    (a[a.len() / 2] + a[(a.len() - 1) / 2]) / 2.
}
fn interval(changes: &[f64]) -> (f64, f64) {
    let mut state = 0x71cd_29ed_9afa_0b51u64;
    let mut estimates = Vec::with_capacity(10000);
    let mut sample = vec![0.; changes.len()];
    for _ in 0..10000 {
        for item in &mut sample {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            *item = changes[(state % changes.len() as u64) as usize];
        }
        estimates.push(median(&mut sample));
    }
    estimates.sort_unstable_by(f64::total_cmp);
    (estimates[249], estimates[9749])
}
fn report(csv: &str, n: usize) -> String {
    use std::fmt::Write;
    assert!(n >= 6 && n.is_multiple_of(2));
    let mut lines = csv.lines();
    assert_eq!(
        lines.next(),
        Some("mode,round,build,bytes,messages,elapsed_ns")
    );
    let mut result = String::from(
        "mode,pairs,base_million_s,candidate_million_s,candidate_min,candidate_max,median_change_pct,lower95_pct,upper95_pct,wins\n",
    );
    let mut input = None;
    for mode in ["borrowed", "owned", "replay"] {
        let mut base = vec![];
        let mut candidate = vec![];
        let mut deltas = vec![];
        for round in 1..=n {
            for j in 0..2 {
                let f: Vec<_> = lines.next().expect("incomplete pair").split(',').collect();
                assert_eq!(f.len(), 6);
                assert_eq!(f[0], mode);
                assert_eq!(f[1], round.to_string());
                let baseline = (round + j) % 2 == 1;
                assert_eq!(f[2], if baseline { "baseline" } else { "candidate" });
                let parse = |s: &str| {
                    let x = s.parse::<u64>().unwrap();
                    assert!(x > 0);
                    x
                };
                let counts = (parse(f[3]), parse(f[4]));
                assert_eq!(*input.get_or_insert(counts), counts);
                let rate = counts.1 as f64 * 1000. / parse(f[5]) as f64;
                if baseline {
                    base.push(rate)
                } else {
                    candidate.push(rate)
                }
            }
            deltas.push(100. * (candidate[round - 1] / base[round - 1] - 1.));
        }
        let wins = deltas.iter().filter(|x| **x > 0.).count();
        let (lo, hi) = interval(&deltas);
        let a = median(&mut base);
        let b = median(&mut candidate);
        let change = median(&mut deltas);
        writeln!(
            result,
            "{mode},{n},{a:.4},{b:.4},{:.4},{:.4},{change:.3},{lo:.3},{hi:.3},{wins}",
            candidate[0],
            candidate[n - 1]
        )
        .unwrap();
    }
    assert!(lines.next().is_none(), "unexpected additional measurements");
    result
}
fn main() {
    let args: Vec<_> = std::env::args_os().collect();
    print!(
        "{}",
        report(
            &std::fs::read_to_string(&args[1]).unwrap(),
            args[2].to_str().unwrap().parse().unwrap()
        )
    );
}
#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> String {
        let mut csv = String::from("mode,round,build,bytes,messages,elapsed_ns\n");
        for m in ["borrowed", "owned", "replay"] {
            for r in 1..=6 {
                let mut rows = [("baseline", 2000), ("candidate", 1000)];
                if r % 2 == 0 {
                    rows.reverse();
                }
                for (build, ns) in rows {
                    csv.push_str(&format!("{m},{r},{build},140,10,{ns}\n"))
                }
            }
        }
        csv
    }
    #[test]
    fn doubled_rate() {
        let x = report(&sample(), 6);
        assert_eq!(
            x.matches("5.0000,10.0000,10.0000,10.0000,100.000,100.000,100.000,6")
                .count(),
            3
        );
    }
    #[test]
    #[should_panic]
    fn inconsistent_input() {
        report(&sample().replacen(",140,", ",142,", 1), 6);
    }
    #[test]
    #[should_panic]
    fn incomplete_pair() {
        let x = sample();
        report(&x[..x.rfind("baseline").unwrap()], 6);
    }
}
