use super::driver::compare_next;
use super::utils::{median_f64, variance_f64};
use super::{FileIdentity, digest_validated, open_regular, physical_frame_fits};
use lunary::{LowLatency, ParseError};
use std::io::{Seek, Write};

#[test]
fn equal_counts_in_the_wrong_order_fail_comparison() {
    let data = b"\0\x0cS\0\0\0\x01\0\0\0\0\0\x01O\0\x0cS\0\0\0\x02\0\0\0\0\0\x02Q";
    let mut parser = LowLatency::new();
    let mut messages = Vec::new();
    parser
        .push(data, |m| {
            messages.push(m.to_owned());
            Ok(())
        })
        .unwrap();
    parser.finish().unwrap();
    assert_eq!(messages.len(), 2);
    messages.reverse();
    let mut reference = data.as_slice();
    let wrong_order = messages
        .into_iter()
        .try_for_each(|m| compare_next(&mut reference, m));
    assert!(matches!(
        wrong_order,
        Err(ParseError::StateError {
            reason: "content or order differs"
        })
    ));
}

#[test]
fn median_and_variance_handle_even_odd_and_single_samples() {
    assert_eq!(median_f64(&mut []), 0.0);
    assert_eq!(median_f64(&mut [3.0, 1.0, 2.0]), 2.0);
    assert_eq!(median_f64(&mut [4.0, 1.0, 3.0, 2.0]), 2.5);
    assert_eq!(variance_f64(&[1.0]), 0.0);
    assert!((variance_f64(&[2.0, 4.0, 6.0]) - 4.0).abs() < 1e-12);
}

#[test]
fn physical_frame_fits_rejects_short_physical_tail() {
    let event = b"\0\x0cS\0\0\0\x01\0\0\0\0\0\x01O";
    let mut file = tempfile::NamedTempFile::new().unwrap();
    file.write_all(event).unwrap();
    file.write_all(&event[..5]).unwrap();
    file.flush().unwrap();
    let (mut f, id) = open_regular(file.path()).unwrap();
    assert_eq!(id.size, 19);
    assert!(!physical_frame_fits(&mut f, 14, id.size).unwrap());

    file.write_all(&event[5..]).unwrap();
    file.flush().unwrap();
    let (mut f, id) = open_regular(file.path()).unwrap();
    assert_eq!(id.size, 28);
    assert!(physical_frame_fits(&mut f, 14, id.size).unwrap());
}

#[test]
fn open_regular_detects_replaced_file_identity() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("feed");
    let alt = dir.path().join("alt");
    std::fs::write(&path, b"\0\x0cS\0\0\0\x01\0\0\0\0\0\x01O").unwrap();
    let (_f1, id1) = open_regular(&path).unwrap();
    std::fs::write(&alt, b"\0\x0cW\0\0\0\x01\0\0\0\0\0\x011").unwrap();
    std::fs::rename(&alt, &path).unwrap();
    let (_f2, id2) = open_regular(&path).unwrap();
    assert_eq!(id1.size, id2.size);
    #[cfg(unix)]
    assert_ne!(id1, id2);
    let _ = FileIdentity::from_metadata(&std::fs::metadata(&path).unwrap());
}

#[test]
fn digest_validated_fails_on_first_chunk_for_malformed_file() {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    file.write_all(&vec![0xFF; 512 * 1024]).unwrap();
    file.flush().unwrap();
    let (probe, id) = open_regular(file.path()).unwrap();
    let check_pos = probe.try_clone().unwrap();
    assert!(digest_validated(probe, id.size, u64::MAX).is_err());
    let mut pos_file = check_pos;
    assert_eq!(pos_file.stream_position().unwrap(), 64 * 1024);
}

#[test]
fn reference_checks_every_wire_byte_of_all_message_types() {
    let mut input = &include_bytes!("../../tests/data/mixed.itch")[..];
    let mut types = std::collections::BTreeSet::new();
    while !input.is_empty() {
        let size = u16::from_be_bytes([input[0], input[1]]) as usize;
        let body = &input[2..2 + size];
        let message = lunary::MessageRef::decode(body).unwrap().to_owned();
        types.insert(body[0]);
        assert!(super::driver::wire::mismatch(&message, body).is_none());
        assert!(super::driver::wire::mismatch(&message, &body[..size - 1]).is_some());

        // Mutate the reference only. Do not decode it again for the comparison.
        let mut changed = body.to_vec();
        for pos in 0..size {
            changed[pos] ^= 1;
            assert!(
                super::driver::wire::mismatch(&message, &changed).is_some(),
                "unchecked byte {pos} in message {}",
                body[0] as char
            );
            changed[pos] ^= 1;
        }
        input = &input[2 + size..];
    }
    assert_eq!(types.len(), 23);
}
