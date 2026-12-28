use std::process::{Command, Output};

fn bench(dir: &std::path::Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_itch-bench"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn modes_reject_malformed_empty_and_unknown_modes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    assert!(bench(path, &["--help"]).status.success());
    assert!(bench(path, &["--version"]).status.success());
    let event = b"\0\x0cS\0\0\0\x01\0\0\0\0\0\x01O";
    for data in [&[][..], &[0, 1, b'S'], &[&event[..], &event[..2]].concat()] {
        std::fs::write(path.join("feed"), data).unwrap();
        for mode in ["low-latency", "scan", "all"] {
            let out = bench(path, &["feed", mode]);
            assert_eq!(out.status.code(), Some(1), "{mode} {data:?}");
        }
    }
    // Misleading legacy aliases must be rejected explicitly.
    std::fs::write(path.join("feed"), event).unwrap();
    for legacy in [
        "replay",
        "simple",
        "adaptive",
        "worksteal",
        "simd",
        "spsc",
        "fuzzing",
    ] {
        let out = bench(path, &["feed", legacy]);
        assert_eq!(out.status.code(), Some(1), "legacy alias {legacy}");
    }
}

#[test]
fn one_output_document_per_invocation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    std::fs::write(path.join("feed"), b"\0\x0cS\0\0\0\x01\0\0\0\0\0\x01O").unwrap();
    for mode in ["low-latency", "scan", "all"] {
        let out = bench(path, &["feed", mode, "--json", "-i", "2", "-w", "1"]);
        assert!(out.status.success(), "{out:?}");
        let content = std::fs::read(path.join("results.json")).unwrap();
        let doc: serde_json::Value = serde_json::from_slice(&content).unwrap();
        assert_eq!(doc["iterations"], 2);
        assert_eq!(doc["warmup_iterations"], 1);
        let rows = doc["results"].as_array().unwrap();
        let names: Vec<_> = rows
            .iter()
            .map(|row| row["name"].as_str().unwrap())
            .collect();
        if mode == "all" {
            assert_eq!(names, ["low-latency", "scan"]);
        } else {
            assert_eq!(names, [mode]);
        }
        assert!(rows.iter().all(|row| row["messages"] == 1));
        assert!(!bench(path, &["feed", mode, "--json"]).status.success());
        assert_eq!(std::fs::read(path.join("results.json")).unwrap(), content);
        std::fs::remove_file(path.join("results.json")).unwrap();
    }
    assert!(
        bench(path, &["feed", "low-latency", "--csv"])
            .status
            .success()
    );
    let csv = std::fs::read_to_string(path.join("results.csv")).unwrap();
    assert_eq!(csv.lines().count(), 2);
    assert!(csv.contains("low-latency,1,"));
    assert!(!bench(path, &["feed", "all", "-i", "0"]).status.success());
    assert!(
        !bench(path, &["feed", "all", "--no-validate"])
            .status
            .success()
    );
    assert!(
        !bench(path, &["feed", "all", "--json", "--csv"])
            .status
            .success()
    );
}

#[test]
fn cap_ends_on_a_frame_boundary_but_physical_truncation_fails() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let event = b"\0\x0cS\0\0\0\x01\0\0\0\0\0\x01O";
    let data = event.repeat(75_000);
    std::fs::write(path.join("feed"), &data).unwrap();
    let out = bench(path, &["feed", "low-latency", "1"]);
    assert!(out.status.success());
    assert!(
        String::from_utf8(out.stdout)
            .unwrap()
            .contains(&format!("{} messages", (1 << 20) / event.len()))
    );
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("Size limit")
    );
    std::fs::write(path.join("feed"), &data[..1 << 20]).unwrap();
    assert!(!bench(path, &["feed", "low-latency", "1"]).status.success());
    // File extends 1 byte past 1 MiB cap (5 of 14 bytes present), still physically truncated.
    std::fs::write(path.join("feed"), &data[..(1 << 20) + 1]).unwrap();
    assert_eq!(
        bench(path, &["feed", "low-latency", "1"]).status.code(),
        Some(1)
    );
    assert_eq!(bench(path, &["feed", "scan", "1"]).status.code(), Some(1));
    let mut bad_at_cap = event.repeat((1 << 20) / event.len());
    bad_at_cap.extend_from_slice(b"\0\rS");
    bad_at_cap.extend_from_slice(&[0; 12]);
    std::fs::write(path.join("feed"), &bad_at_cap).unwrap();
    assert!(!bench(path, &["feed", "low-latency", "1"]).status.success());
    assert!(!bench(path, &["feed", "scan", "1"]).status.success());
}

#[test]
fn explicit_mode_preserves_the_sample_limit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let event = b"\0\x0cS\0\0\0\x01\0\0\0\0\0\x01O";
    std::fs::write(path.join("feed"), event.repeat(75_000)).unwrap();
    let expected = format!("Parsed {} messages", (1 << 20) / event.len());
    for args in [
        &["--mode", "scan", "feed", "1"][..],
        &["--input", "feed", "--mode", "low-latency", "1"],
        &["feed", "--mode", "all", "1"],
    ] {
        let out = bench(path, args);
        assert!(out.status.success(), "{args:?} {out:?}");
        assert!(String::from_utf8_lossy(&out.stdout).contains(&expected));
    }
    let out = bench(path, &["--mode", "trusted", "feed", "1"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("complete archive"));
}

#[test]
fn existing_output_is_reported_before_decoding() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    std::fs::write(path.join("feed"), [0xff]).unwrap();
    for (flag, name) in [("--json", "results.json"), ("--csv", "results.csv")] {
        std::fs::write(path.join(name), b"keep").unwrap();
        for args in [&["feed", flag][..], &["feed", "trusted", flag]] {
            let out = bench(path, args);
            assert_eq!(out.status.code(), Some(1));
            assert!(
                String::from_utf8_lossy(&out.stderr).contains(name),
                "{out:?}"
            );
            assert_eq!(std::fs::read(path.join(name)).unwrap(), b"keep");
        }
    }
}

#[test]
fn structured_output_refuses_to_overwrite_hard_linked_input() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let event = b"\0\x0cS\0\0\0\x01\0\0\0\0\0\x01O";
    for (flag, name) in [("--json", "results.json"), ("--csv", "results.csv")] {
        let feed = path.join("feed");
        let linked = path.join(name);
        std::fs::write(&feed, event).unwrap();
        std::fs::hard_link(&feed, &linked).unwrap();
        let out = bench(path, &["feed", "low-latency", flag]);
        assert!(!out.status.success(), "expected failure for {flag}");
        assert_eq!(std::fs::read(&feed).unwrap(), event);
        std::fs::remove_file(&linked).unwrap();
    }
}

#[test]
fn cli_rejects_invalid_field_values_in_all_modes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let bad_event = b"\0\x0cS\0\0\0\x01\0\0\0\0\0\x01X";
    std::fs::write(path.join("feed"), bad_event).unwrap();
    for mode in ["all", "low-latency", "scan"] {
        let out = bench(path, &["feed", mode]);
        assert_eq!(out.status.code(), Some(1), "{mode}");
    }
}

#[test]
fn cli_rejects_non_regular_files_without_blocking() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    // Directory must fail cleanly.
    let out = bench(path, &[".", "low-latency"]);
    assert_eq!(out.status.code(), Some(1));

    // Named FIFO without a writer must be rejected before open(2) so it never hangs.
    #[cfg(unix)]
    {
        let fifo = path.join("pipe.itch");
        let status = Command::new("mkfifo").arg(&fifo).status().unwrap();
        assert!(status.success());
        let mut child = Command::new(env!("CARGO_BIN_EXE_itch-bench"))
            .current_dir(path)
            .args(["pipe.itch", "low-latency"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if std::time::Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("itch-bench hung on writerless FIFO");
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert_eq!(status.code(), Some(1));
    }
}

#[cfg(unix)]
#[test]
fn cli_handles_non_utf8_filenames_without_panicking() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let missing = OsStr::from_bytes(b"missing-\xff.itch");
    let out = Command::new(env!("CARGO_BIN_EXE_itch-bench"))
        .current_dir(path)
        .arg(missing)
        .arg("low-latency")
        .output()
        .unwrap();
    // Must exit cleanly with code 1 (not panic with 101).
    assert_eq!(out.status.code(), Some(1));

    let valid_name = OsStr::from_bytes(b"valid-\xff.itch");
    std::fs::write(path.join(valid_name), b"\0\x0cS\0\0\0\x01\0\0\0\0\0\x01O").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_itch-bench"))
        .current_dir(path)
        .arg(valid_name)
        .arg("low-latency")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
}

#[test]
fn trusted_is_explicit_and_skips_invalid_fields() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let event = b"\0\x0cS\0\0\0\x01\xff\xff\xff\xff\xff\xff?";
    std::fs::write(path.join("feed"), event).unwrap();
    for args in [
        &["feed"][..],
        &["feed", "all"],
        &["feed", "low-latency", "--no-validate"],
        &["feed", "scan", "--no-validate"],
        &["feed", "--selective"],
        &["feed", "trusted", "1"],
    ] {
        assert!(!bench(path, args).status.success());
    }
    let out = bench(path, &["--mode", "trusted", "--input", "feed", "--json"]);
    assert!(out.status.success(), "{out:?}");
    let doc: serde_json::Value =
        serde_json::from_slice(&std::fs::read(path.join("results.json")).unwrap()).unwrap();
    assert_eq!(doc["results"][0]["name"], "trusted");
    assert_eq!(doc["results"][0]["messages"], 1);
    let out = bench(path, &["feed", "trusted", "--selective"]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("trusted-timestamp"));
    std::fs::write(path.join("feed"), &event[..13]).unwrap();
    assert!(!bench(path, &["feed", "trusted"]).status.success());
}

#[test]
fn trusted_carries_a_split_prefix_across_file_reads() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    // Put exactly one length byte at the end of the 1 MiB buffer.
    let mut cancel = [0u8; 25];
    cancel[1] = 23;
    cancel[2] = b'X';
    let mut data = cancel.repeat(13);
    let events = ((1 << 20) - 1 - data.len()) / 14;
    data.extend_from_slice(&b"\0\x0cS\0\0\0\x01\0\0\0\0\0\x01O".repeat(events));
    assert_eq!(data.len(), (1 << 20) - 1);
    data.extend_from_slice(include_bytes!("data/mixed.itch"));
    let mut expected = 0u64;
    let mut count = 0;
    lunary::trusted::scan(&data, |m| {
        expected = expected.rotate_left(11).wrapping_add(m.timestamp());
        count += 1;
    });
    std::fs::write(path.join("feed"), data).unwrap();
    let out = bench(
        path,
        &["feed", "trusted", "--selective", "--iterations", "2"],
    );
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains(&format!("Parsed {count} messages")));
    assert!(String::from_utf8_lossy(&out.stderr).contains(&format!("{expected:016x}")));
}
