use serde_json::Value;
use std::io::Write;
use std::process::{Command, Output, Stdio};

const MIXED: &[u8] = include_bytes!("data/mixed.itch");
const MODES: [&str; 3] = ["low-latency", "scan", "trusted"];

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_lunary"))
}

fn file(mode: &str, data: &[u8], args: &[&str]) -> Output {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("input file.itch");
    std::fs::write(&path, data).unwrap();
    cli()
        .args(["--mode", mode, "--input"])
        .arg(path)
        .args(args)
        .output()
        .unwrap()
}

fn records(output: &Output) -> Vec<Value> {
    std::str::from_utf8(&output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn summary_and_json_cover_all_tags_in_order() {
    let mut reference = None;
    for mode in MODES {
        let out = file(mode, MIXED, &[]);
        assert!(out.status.success(), "{out:?}");
        assert!(out.stdout.starts_with(b"messages=23 bytes=740 elapsed_ms="));
        let out = file(mode, MIXED, &["--jsonl"]);
        assert!(out.status.success(), "{out:?}");
        assert!(out.stderr.is_empty());
        let rows = records(&out);
        assert_eq!(rows.len(), 23);
        let mut data = MIXED;
        for row in &rows {
            let tag = row["type"].as_str().unwrap().as_bytes();
            assert_eq!(tag, &[data[2]]);
            assert_eq!(row["timestamp"], 0x010203040506u64);
            if tag == b"A" {
                assert_eq!(row["stock"], "ABCD    ");
                assert_eq!(row["order_reference_number"], 0x1122334455667788u64);
                assert_eq!(row["price"], 0x0003_8205u32);
            }
            data = &data[2 + usize::from(data[1])..];
        }
        assert!(data.is_empty());
        assert_eq!(
            reference.get_or_insert_with(|| out.stdout.clone()),
            &out.stdout
        );
    }
}

#[test]
fn validated_json_preserves_borrowed_fields_across_buffer_refills() {
    let args = ["--jsonl", "--string-u64"];
    let sample = file("scan", MIXED, &args);
    assert!(sample.status.success());
    let input = MIXED.repeat(90); // The 64 KiB boundary splits a frame.
    let expected = sample.stdout.repeat(90);
    for mode in ["scan", "low-latency"] {
        let out = file(mode, &input, &args);
        assert!(out.status.success());
        assert!(out.stdout == expected, "{mode} changed JSON across reads");
    }
}

#[test]
fn validated_pipes_report_first_error_after_valid_prefix() {
    let mut data = MIXED[..14].repeat(2);
    data[27] = b'?';
    for mode in ["low-latency", "scan"] {
        let mut child = cli()
            .args(["--input", "-", "--jsonl", "--mode", mode])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(&data).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("at byte 14"));
        assert_eq!(records(&out).len(), 1);
    }
    let out = file("trusted", &data, &["--jsonl"]);
    assert!(out.status.success());
    assert_eq!(records(&out)[1]["event_code"], "?");
}

#[test]
fn json_escapes_text_without_losing_bytes() {
    let mut data = MIXED[..55].to_vec();
    data[27..35].copy_from_slice(b"X\"\\Y    ");
    for mode in MODES {
        let out = file(mode, &data, &["--jsonl"]);
        assert!(out.status.success(), "{out:?}");
        assert_eq!(records(&out)[1]["stock"], "X\"\\Y    ");
    }
    data[27..30].copy_from_slice(&[0, b'\n', 255]);
    let out = file("trusted", &data, &["--jsonl"]);
    assert_eq!(records(&out)[1]["stock"], "\0\n\u{ff}Y    ");
}

#[test]
fn trusted_is_explicit_and_partial_archives_fail() {
    assert!(cli().arg("--help").output().unwrap().status.success());
    assert_eq!(
        cli().arg("--version").output().unwrap().stdout,
        concat!("lunary ", env!("CARGO_PKG_VERSION"), "\n").as_bytes()
    );
    for args in [
        &["--mode", "trusted", "--input", "-"][..],
        &["--mode", "scan", "--mode", "trusted", "--input", "-"],
        &["--mode", "replay", "--input", "-"],
    ] {
        let out = cli().args(args).output().unwrap();
        assert!(!out.status.success(), "{args:?}");
        assert!(out.stdout.is_empty());
    }
    for mode in MODES {
        for data in [&[][..], &MIXED[..MIXED.len() - 1]] {
            let out = file(mode, data, &[]);
            assert!(!out.status.success(), "{out:?}");
            assert!(out.stdout.is_empty());
        }
    }
}

#[test]
fn current_policy_rejects_only_the_legacy_state_even_across_reads() {
    // Split the participant frame after its length at the 64 KiB read boundary.
    let mut input = MIXED[..14].repeat(4681);
    let offset = input.len();
    input.extend_from_slice(b"\0\x1aL\0\x01\0\0\0\0\0\0\0\0NSDQABCD    YNE");
    for mode in ["scan", "low-latency"] {
        for args in [
            &[][..],
            &["--validation", "compatible"],
            &["--validation", "allow-unknown-reasons"],
        ] {
            assert!(file(mode, &input, args).status.success());
        }
        let current = ["--validation", "current"];
        let out = file(mode, &input, &current);
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(error.contains(&format!("at byte {offset}")), "{error}");
        assert!(error.contains("market participant state"));
        // The execution tag E remains valid.
        assert!(file(mode, MIXED, &current).status.success());
    }
}

#[test]
fn decimal_strings_preserve_every_eight_byte_field_and_only_those_fields() {
    let mut data = MIXED.to_vec();
    data.extend_from_slice(b"\0\x13D\0\x01\0\0\0\0\0\0\0\0");
    data.extend_from_slice(&u64::MAX.to_be_bytes());
    let mut expected = records(&file("scan", &data, &["--jsonl"]));
    for row in &mut expected {
        let cross = row["type"] == "Q";
        for (field, value) in row.as_object_mut().unwrap() {
            if matches!(
                field.as_str(),
                "order_reference_number"
                    | "original_order_reference_number"
                    | "new_order_reference_number"
                    | "match_number"
                    | "level1"
                    | "level2"
                    | "level3"
                    | "paired_shares"
                    | "imbalance_shares"
                    | "near_execution_time"
            ) || (cross && field == "shares")
            {
                *value = Value::String(value.as_u64().unwrap().to_string());
            }
        }
    }
    assert_eq!(
        expected[23]["order_reference_number"],
        "18446744073709551615"
    );
    for mode in MODES {
        let out = file(mode, &data, &["--jsonl", "--string-u64"]);
        assert!(out.status.success(), "{out:?}");
        assert_eq!(records(&out), expected);
    }
}

#[test]
fn incompatible_or_repeated_options_fail_before_output() {
    for (mode, args) in [
        ("trusted", &["--validation", "current"][..]),
        ("trusted", &["--validation", "compatible"]),
        ("trusted", &["--validation", "allow-unknown-reasons"]),
        ("scan", &["--validation", "unknown"]),
        ("scan", &["--validation"]),
        (
            "scan",
            &["--validation", "current", "--validation", "compatible"],
        ),
        ("low-latency", &["--string-u64"]),
        ("low-latency", &["--jsonl", "--string-u64", "--string-u64"]),
    ] {
        let out = file(mode, MIXED, args);
        assert!(!out.status.success(), "{args:?}");
        assert!(out.stdout.is_empty());
    }
}

#[test]
fn unknown_reason_requires_opt_in_and_survives_json() {
    let halt = &b"\0\x19H\0\x01\0\x01\0\0\0\0\0\x01AAPL    H "[..];
    let data = [halt, b"T1  ", halt, b"N1  ", halt, b"NEW1"].concat();
    for mode in ["scan", "low-latency"] {
        assert!(!file(mode, &data, &[]).status.success());
        let out = file(
            mode,
            &data,
            &["--validation", "allow-unknown-reasons", "--jsonl"],
        );
        assert!(out.status.success(), "{out:?}");
        let rows = records(&out);
        let warnings = std::str::from_utf8(&out.stderr).unwrap();
        assert_eq!(warnings.lines().count(), 1);
        assert!(warnings.contains("N1  "));
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0]["reason"], "T1  ");
        assert_eq!(rows[1]["trading_state"], "H");
        assert_eq!(rows[1]["reason"], "N1  ");
        assert_eq!(rows[2]["reason"], "NEW1");
    }
}

#[test]
fn omitted_mode_matches_validated_scan_for_files_and_pipes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("day.itch");
    for data in [MIXED, &MIXED[..MIXED.len() - 1], &MIXED[..0]] {
        std::fs::write(&path, data).unwrap();
        let explicit = file("scan", data, &["--jsonl"]);
        let default = cli()
            .arg("--input")
            .arg(&path)
            .arg("--jsonl")
            .output()
            .unwrap();
        assert_eq!(default, explicit);
    }
    let mut child = cli()
        .args(["--input", "-", "--jsonl"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut invalid = MIXED[..14].to_vec();
    invalid[13] = b'?';
    child.stdin.take().unwrap().write_all(&invalid).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("at byte 0"));
}
