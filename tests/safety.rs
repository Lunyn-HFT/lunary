//! Targeted memory-safety and boundary tests exercised under Miri as well as normal CI.
use lunary::*;

const EVENT: [u8; 14] = *b"\0\x0cS\0\0\0\x01\0\0\0\0\0\x01O";

#[test]
fn all_truncated_tails_fail_at_eof_and_streaming_can_resume() {
    for n in 1..EVENT.len() {
        let data = [&EVENT[..], &EVENT[..n]].concat();
        let mut parser = LowLatency::new();
        let mut count = 0usize;
        parser
            .push(&data, |_| {
                count += 1;
                Ok(())
            })
            .unwrap();
        assert_eq!(count, 1);
        assert_eq!(parser.pending_bytes(), n);
        assert_eq!(
            parser.progress(),
            Progress {
                messages: 1,
                bytes: 14,
            }
        );

        // Finishing on the truncated tail reports TruncatedMessage at byte 14.
        let mut truncated = LowLatency::new();
        truncated.push(&data, |_| Ok(())).unwrap();
        let err = truncated.finish().unwrap_err();
        assert_eq!(err.offset, 14);
        assert!(err.error.is_truncated());

        // Resuming with the remaining bytes completes cleanly.
        parser
            .push(&EVENT[n..], |_| {
                count += 1;
                Ok(())
            })
            .unwrap();
        assert_eq!(
            parser.finish().unwrap(),
            Progress {
                messages: 2,
                bytes: 28,
            }
        );
        assert_eq!(count, 2);
    }
}

#[test]
fn invalid_types_lengths_and_headers_are_terminal_and_sticky() {
    let mut unknown = EVENT;
    unknown[2] = 0;
    let mut short = EVENT;
    short[2] = b'A';
    for bad in [
        &unknown[..],
        &short,
        &[0, 1, b'S'],
        &[0, 0],
        &[0xFF, 0xFF, b'S'],
        &[0, 13, b'S'],
        &[0, 12, b'?'],
    ] {
        let data = [bad, &EVENT].concat();
        let mut parser = LowLatency::new();
        let err = parser.push(&data, |_| Ok(())).unwrap_err();
        assert_eq!(err.offset, 0);
        assert!(err.error.is_corrupt());
        assert_eq!(parser.pending_bytes(), 0);
        assert_eq!(parser.push(&EVENT, |_| Ok(())).unwrap_err(), err);
        assert_eq!(parser.finish().unwrap_err(), err);
    }

    // Split malformed frame must also leave pending_bytes() == 0 on terminal error.
    let mut bad_event = EVENT;
    bad_event[13] = b'X';
    for split in [1, 8, 13] {
        let mut parser = LowLatency::new();
        parser.push(&bad_event[..split], |_| Ok(())).unwrap();
        let err = parser.push(&bad_event[split..], |_| Ok(())).unwrap_err();
        assert_eq!(err.offset, 0);
        assert_eq!(parser.pending_bytes(), 0);
        assert_eq!(parser.finish().unwrap_err(), err);
    }

    // Decode raw body edge cases: empty body, short header, unknown type, wrong length.
    assert!(matches!(
        MessageRef::decode(&[]),
        Err(ParseError::InvalidHeader { .. })
    ));
    assert!(matches!(
        MessageRef::decode(b"S"),
        Err(ParseError::LengthMismatch {
            msg_type: b'S',
            declared: 1,
            expected: 12,
        })
    ));
    assert!(matches!(
        MessageRef::decode(&[0xFF; 12]),
        Err(ParseError::InvalidMessageType(0xFF))
    ));
}

#[test]
fn padding_does_not_hide_invalid_text_and_valid_embedded_spaces_pass() {
    let mut add = [0u8; 36];
    add[0] = b'A';
    add[1..3].copy_from_slice(&1u16.to_be_bytes());
    add[19] = b'B';
    add[24..32].copy_from_slice(b"A B     ");
    let MessageRef::AddOrder(ok) = MessageRef::decode(&add).unwrap() else {
        panic!("expected AddOrder");
    };
    assert_eq!(ok.stock_str().unwrap(), "A B");
    assert_eq!(ok.to_owned().stock_str().unwrap(), "A B");

    add[24..32].copy_from_slice(b"A \xff     ");
    assert!(MessageRef::decode(&add).is_err());
    let MessageRef::AddOrder(raw) = MessageRef::decode_raw(&add).unwrap() else {
        panic!("expected AddOrder");
    };
    assert!(raw.stock_str().is_err());
}

#[test]
fn low_latency_borrows_contiguous_slices_and_handles_callback_panic() {
    let mut add_frame = Vec::with_capacity(38);
    add_frame.extend_from_slice(&36u16.to_be_bytes());
    add_frame.push(b'A');
    add_frame.extend_from_slice(&1u16.to_be_bytes());
    add_frame.extend_from_slice(&2u16.to_be_bytes());
    add_frame.extend_from_slice(&[0, 0, 0, 0, 0, 1]);
    add_frame.extend_from_slice(&99u64.to_be_bytes());
    add_frame.push(b'B');
    add_frame.extend_from_slice(&100u32.to_be_bytes());
    add_frame.extend_from_slice(b"AAPL    ");
    add_frame.extend_from_slice(&10_000u32.to_be_bytes());

    let mut parser = LowLatency::new();
    let mut ptr = None;
    parser
        .push(&add_frame, |m| {
            let MessageRef::AddOrder(a) = m else {
                panic!("expected AddOrder");
            };
            ptr = Some(a.stock.as_ptr());
            Ok(())
        })
        .unwrap();
    parser.finish().unwrap();
    assert_eq!(ptr, Some(add_frame[2 + 24..].as_ptr()));

    // Callback panic poisons LowLatency cleanly (including when triggered on a split frame).
    let mut parser = LowLatency::new();
    parser.push(&EVENT[..5], |_| Ok(())).unwrap();
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = parser.push(&EVENT[5..], |_| panic!("boom"));
    }));
    assert!(caught.is_err());
    assert_eq!(parser.pending_bytes(), 0);
    let expected_err = StreamError {
        offset: 0,
        error: ParseError::StateError {
            reason: "callback panicked",
        },
    };
    assert_eq!(parser.push(&EVENT, |_| Ok(())).unwrap_err(), expected_err);
    assert_eq!(parser.finish().unwrap_err(), expected_err);
}

#[test]
fn unaligned_slices_and_empty_pushes_are_safe() {
    let mut padded = vec![0xAA];
    padded.extend_from_slice(&EVENT);
    padded.extend_from_slice(&EVENT);
    let unaligned = &padded[1..];
    let mut parser = LowLatency::new();
    parser.push(&[], |_| Ok(())).unwrap();
    let mut count = 0;
    parser
        .push(unaligned, |m| {
            assert_eq!(m.msg_type(), b'S');
            count += 1;
            Ok(())
        })
        .unwrap();
    parser.push(&[], |_| Ok(())).unwrap();
    assert_eq!(
        parser.finish().unwrap(),
        Progress {
            messages: 2,
            bytes: 28,
        }
    );
    assert_eq!(count, 2);
}

#[test]
fn invalid_type_diagnostics_escape_control_bytes() {
    let text = ParseError::InvalidMessageType(b'\n').to_string();
    assert!(text.contains("0x0A"));
    assert!(!text.contains('\n'));
}
