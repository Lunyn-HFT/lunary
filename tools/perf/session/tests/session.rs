//! Check both output formats against synthetic frames, without speed thresholds.
use std::process::Command;

#[test]
fn full_fixture_matches_the_independent_wire_checksum() {
    for latency in [false, true] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_lunary-session"));
        cmd.arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../tests/data/mixed.itch"
        ));
        if latency {
            cmd.arg("--latency");
        }
        let out = cmd.output().unwrap();
        let log = String::from_utf8(out.stderr).unwrap();
        assert!(out.status.success(), "{log}");
        assert!(log.contains("740 bytes, 23 messages, checksum 01ddfc0e3cf606b1"));
        let csv = String::from_utf8(out.stdout).unwrap();
        let mut lines = csv.lines();
        if latency {
            assert!(lines.next().unwrap().starts_with("round,pushes,"));
            assert_eq!(lines.count(), 10);
        } else {
            assert!(lines.next().unwrap().starts_with("round,position,mode,"));
            let mut counts = std::collections::BTreeMap::new();
            for row in lines {
                let fields: Vec<_> = row.split(',').collect();
                assert_eq!(fields.len(), 9);
                assert_eq!(&fields[4..6], ["740", "23"]);
                *counts.entry(fields[2]).or_insert(0) += 1;
            }
            for mode in ["LowLatency", "Trusted", "Replay"] {
                assert_eq!(counts[mode], 10);
            }
            assert!(counts.values().all(|&n| n == 10));
        }
    }
}
