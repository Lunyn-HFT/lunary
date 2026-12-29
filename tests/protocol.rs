//! Wire-length table, split invariance, and field validation checks across all 23 types.
use lunary::*;

const LAYOUTS: &[(u8, u16)] = &[
    (b'S', 12),
    (b'R', 39),
    (b'H', 25),
    (b'Y', 20),
    (b'L', 26),
    (b'V', 35),
    (b'W', 12),
    (b'K', 28),
    (b'J', 35),
    (b'h', 21),
    (b'A', 36),
    (b'F', 40),
    (b'E', 31),
    (b'C', 36),
    (b'X', 23),
    (b'D', 19),
    (b'U', 35),
    (b'P', 44),
    (b'Q', 40),
    (b'B', 19),
    (b'I', 50),
    (b'N', 20),
    (b'O', 48),
];

fn frame_for(kind: u8) -> Vec<u8> {
    let &(_, len) = LAYOUTS.iter().find(|&&(k, _)| k == kind).unwrap();
    fixture(kind, len)
}

fn fixture(kind: u8, n: u16) -> Vec<u8> {
    let mut b = vec![0; n as usize];
    b[0] = kind;
    if !b"SVWK".contains(&kind) {
        b[1..3].copy_from_slice(&0x1234u16.to_be_bytes());
    }
    b[3..5].copy_from_slice(&0x5678u16.to_be_bytes());
    b[5..11].copy_from_slice(&[1, 2, 3, 4, 5, 6]);
    if b"RHYKJhNO".contains(&kind) {
        b[11..19].copy_from_slice(b"TEST    ");
    }
    match kind {
        b'S' => b[11] = b'O',
        b'R' => {
            b[19..21].copy_from_slice(b"F ");
            b[21..25].copy_from_slice(&100u32.to_be_bytes());
            b[25..34].copy_from_slice(b"NCC PN 1N");
            b[38] = b'N';
        }
        b'H' => b[19..25].copy_from_slice(b"T     "),
        b'Y' => b[19] = b'2',
        b'L' => b[11..].copy_from_slice(b"NSDQTEST    YNA"),
        b'W' => b[11] = b'3',
        b'K' => b[23] = b'A',
        b'h' => b[19..].copy_from_slice(b"XT"),
        b'A' | b'F' | b'P' => {
            b[19] = b'B';
            b[24..32].copy_from_slice(b"TEST    ");
            b[32..36].copy_from_slice(&2_000_000_000u32.to_be_bytes());
            if kind == b'F' {
                b[36..40].copy_from_slice(b"NSDQ");
            }
        }
        b'C' => b[31] = b'Y',
        b'Q' => {
            b[19..27].copy_from_slice(b"TEST    ");
            b[39] = b'H';
        }
        b'I' => {
            b[27..36].copy_from_slice(b"PTEST    ");
            b[48..50].copy_from_slice(b"A ");
        }
        b'N' => b[19] = b'A',
        b'O' => b[19] = b'N',
        _ => {}
    }
    [n.to_be_bytes().as_slice(), &b].concat()
}

#[test]
fn validation_policy_applies_throughout_a_large_slice() {
    let mut data = frame_for(b'L').repeat(10_000);
    let offset = data.len() as u64;
    let mut legacy = frame_for(b'L');
    *legacy.last_mut().unwrap() = b'E';
    data.extend(legacy);
    data.extend(frame_for(b'S'));

    let mut scanned = 0;
    let failure = scan(&data, Validation::Current, |_| {
        scanned += 1;
        Ok(())
    })
    .unwrap_err();
    assert_eq!(scanned, 10_000);
    assert_eq!(failure.offset, offset);
    assert_eq!(
        failure.error,
        ParseError::InvalidField {
            field: "market participant state"
        }
    );
    assert_eq!(
        scan(&data, Validation::Compatible, |_| Ok(()))
            .unwrap()
            .messages,
        10_002
    );
}

#[test]
fn all_wire_types_and_every_split() {
    let mut data = Vec::new();
    let mut expected = Vec::new();
    for &(kind, n) in LAYOUTS {
        assert_eq!(expected_length(kind), Some(n as usize));
        let frame = fixture(kind, n);
        let view = MessageRef::decode(&frame[2..]).unwrap();
        assert_eq!(view.timestamp(), 0x0102_0304_0506);
        assert_eq!(view.to_owned().msg_type(), kind);
        view.validate().unwrap();
        expected.push(view.to_owned());
        data.extend(frame);

        for invalid in [n - 1, n + 1] {
            let mut bad = vec![0; invalid as usize + 2];
            bad[..2].copy_from_slice(&invalid.to_be_bytes());
            bad[2] = kind;
            let error = if LAYOUTS.iter().any(|&(_, len)| len == invalid) {
                ParseError::LengthMismatch {
                    msg_type: kind,
                    declared: invalid as usize,
                    expected: n as usize,
                }
            } else {
                ParseError::InvalidLength {
                    declared: invalid as usize,
                }
            };
            let mut ll = LowLatency::new();
            assert_eq!(
                ll.push(&bad, |_| Ok(())).unwrap_err(),
                StreamError {
                    offset: 0,
                    error: error.clone(),
                }
            );
            assert_eq!(
                scan(&bad, Validation::Compatible, |_| Ok(())).unwrap_err(),
                StreamError { offset: 0, error }
            );
            assert!(matches!(
                MessageRef::decode(&bad[2..]),
                Err(ParseError::LengthMismatch { expected, .. }) if expected == n as usize
            ));
        }
    }
    assert_eq!(data.len(), 740);
    assert_eq!(
        (0..=255u8)
            .filter(|&c| expected_length(c).is_some())
            .count(),
        23
    );

    for split in 0..=data.len() {
        let mut parser = LowLatency::new();
        let mut actual = Vec::new();
        for part in [&data[..split], &data[split..]] {
            parser
                .push(part, |m| {
                    actual.push(m.to_owned());
                    Ok(())
                })
                .unwrap();
        }
        parser.finish().unwrap();
        assert_eq!(actual, expected, "split {split}");
    }

    let mut scanned = Vec::new();
    scan(&data, Validation::Compatible, |m| {
        scanned.push(m.to_owned());
        Ok(())
    })
    .unwrap();
    assert_eq!(scanned, expected);
}

#[test]
fn strict_validation_is_separate_from_framing() {
    for (kind, n, pos, bad) in [
        (b'h', 21, 19, b'!'),
        (b'h', 21, 20, b'?'),
        (b'O', 48, 19, b'0'),
        (b'S', 12, 11, b'X'),
        (b'S', 12, 1, 1),
        (b'A', 36, 19, b'X'),
        (b'A', 36, 35, 1),
        (b'H', 25, 20, 0xff),
        (b'R', 39, 19, b'?'),
        (b'I', 50, 27, b'Z'),
        (b'F', 40, 36, 0xff),
    ] {
        let mut data = fixture(kind, n);
        data[pos + 2] = bad;
        // Raw framing/layout inspection still decodes, while validate() and both modes reject it.
        let raw = MessageRef::decode_raw(&data[2..]).unwrap();
        assert!(matches!(
            raw.validate(),
            Err(ParseError::InvalidField { .. })
        ));
        let mut ll = LowLatency::new();
        assert!(matches!(
            ll.push(&data, |_| Ok(())),
            Err(StreamError {
                offset: 0,
                error: ParseError::InvalidField { .. },
            })
        ));
        assert!(matches!(
            scan(&data, Validation::Compatible, |_| Ok(())),
            Err(StreamError {
                offset: 0,
                error: ParseError::InvalidField { .. },
            })
        ));
    }

    for v in [86_399_999_999_999u64, 86_400_000_000_000] {
        let mut data = fixture(b'S', 12);
        data[7..13].copy_from_slice(&v.to_be_bytes()[2..]);
        let mut ll = LowLatency::new();
        let ok = ll
            .push(&data, |_| Ok(()))
            .and_then(|()| ll.finish())
            .is_ok();
        assert_eq!(ok, v < 86_400_000_000_000);
        assert_eq!(scan(&data, Validation::Compatible, |_| Ok(())).is_ok(), ok);
    }
}

// Each header must fail at the first decisive byte, even before the body arrives.
// LAYOUTS is independent of the length table generated by the parser.
#[test]
fn every_length_and_type_prefix_reports_the_first_error() {
    for byte in 1..=u8::MAX {
        let mut parser = LowLatency::new();
        let err = parser.push(&[byte], |_| unreachable!()).unwrap_err();
        assert!(matches!(err.error, ParseError::InvalidHeader { .. }));
    }
    for len in 0..=u8::MAX {
        let declared = usize::from(len);
        let valid_length = LAYOUTS.iter().any(|&(_, n)| usize::from(n) == declared);
        let mut prefix = LowLatency::new();
        let result = prefix.push(&[0, len], |_| unreachable!());
        if valid_length {
            result.unwrap();
        } else {
            assert_eq!(
                result.unwrap_err().error,
                ParseError::InvalidLength { declared }
            );
        }
        for kind in 0..=u8::MAX {
            let mut parser = LowLatency::new();
            let result = parser.push(&[0, len, kind], |_| unreachable!());
            let error = if !valid_length {
                ParseError::InvalidLength { declared }
            } else if let Some(&(_, n)) = LAYOUTS.iter().find(|&&(k, _)| k == kind) {
                let expected = usize::from(n);
                if declared == expected {
                    result.unwrap();
                    assert_eq!(
                        parser.finish().unwrap_err().error,
                        ParseError::TruncatedMessage {
                            expected: expected + 2,
                            actual: 3,
                        }
                    );
                    continue;
                }
                ParseError::LengthMismatch {
                    msg_type: kind,
                    declared,
                    expected,
                }
            } else {
                ParseError::InvalidMessageType(kind)
            };
            assert_eq!(result, Err(StreamError { offset: 0, error }));
        }
    }
}

// ITCH 5.0 body offsets. A canceled IPO quote requires a zero time and price,
// both supplied by fixture(). The L state set includes the legacy E exception.
#[test]
fn single_byte_codes_match_the_wire_policy() {
    let codes: &[(u8, usize, &[u8])] = &[
        (b'S', 11, b"OSQMEC"),
        (b'R', 19, b"QGSNAPMZVF "),
        (b'R', 20, b"DEQSGHJKCN"),
        (b'R', 25, b"YN"),
        (b'R', 26, b"ABCFILNOPQRSTUVW"),
        (b'R', 29, b"PT"),
        (b'R', 30, b"YN "),
        (b'R', 31, b"YNZ"),
        (b'R', 32, b"12 "),
        (b'R', 33, b"YN "),
        (b'R', 38, b"YN"),
        (b'H', 19, b"HPQT"),
        (b'Y', 19, b"012"),
        (b'L', 23, b"YN"),
        (b'L', 24, b"NPSRL"),
        (b'L', 25, b"AWSDE"),
        (b'W', 11, b"123"),
        (b'K', 23, b"AC"),
        (b'h', 19, b"QBX"),
        (b'h', 20, b"HT"),
        (b'A', 19, b"BS"),
        (b'F', 19, b"BS"),
        (b'C', 31, b"YN"),
        (b'P', 19, b"B"),
        (b'Q', 39, b"OCH"),
        (b'I', 27, b"BSNOP"),
        (b'I', 48, b"OCHA"),
        (b'I', 49, b"L123456789ABC "),
        (b'N', 19, b"BSAN"),
        (b'O', 19, b"YN"),
    ];
    for &(kind, offset, allowed) in codes {
        let mut frame = frame_for(kind);
        let body = &mut frame[2..];
        for byte in 0..=u8::MAX {
            if kind == b'R' {
                // Use matching status and IPO values for the listing category.
                let category = if offset == 19 { byte } else { b'Q' };
                body[19] = category;
                (body[20], body[31]) = if b"QGS".contains(&category) {
                    (b'N', b'Y')
                } else {
                    (b' ', b' ')
                };
            }
            body[offset] = byte;
            assert_eq!(
                MessageRef::decode(body).is_ok(),
                allowed.contains(&byte),
                "type {}, offset {offset}, value {byte:#04x}",
                kind as char
            );
        }
    }
}

// All Price (4) fields have the same upper bound, regardless of message type.
#[test]
fn price_limits_apply_at_every_wire_offset() {
    let prices: &[(u8, &[usize])] = &[
        (b'K', &[24]),
        (b'J', &[19, 23, 27]),
        (b'A', &[32]),
        (b'F', &[32]),
        (b'C', &[32]),
        (b'U', &[31]),
        (b'P', &[32]),
        (b'Q', &[27]),
        (b'I', &[36, 40, 44]),
        (b'O', &[20, 24, 28, 40, 44]),
    ];
    for &(kind, offsets) in prices {
        for &offset in offsets {
            let mut frame = frame_for(kind);
            let body = &mut frame[2..];
            for price in [0u32, 2_000_000_000, 2_000_000_001, u32::MAX] {
                body[offset..offset + 4].copy_from_slice(&price.to_be_bytes());
                let result = MessageRef::decode(body);
                if price <= 2_000_000_000 {
                    result.unwrap();
                } else {
                    assert_eq!(
                        result.unwrap_err(),
                        ParseError::InvalidField { field: "price (4)" }
                    );
                }
            }
        }
    }
}

#[test]
fn complete_and_fragmented_inputs_preserve_the_first_prefix_error() {
    // A complete buffer takes a different path from an incremental header.
    // Make every declared length fit, even invalid ones.
    let mut data = [0; 2 + u8::MAX as usize];
    for len in 0..=u8::MAX {
        data[1] = len;
        for kind in 0..=u8::MAX {
            data[2] = kind;
            let header = LowLatency::new().push(&data[..3], |_| unreachable!());
            let mut split = LowLatency::new();
            let fragmented = data[..3]
                .chunks(1)
                .try_for_each(|byte| split.push(byte, |_| unreachable!()));
            assert_eq!(fragmented, header, "length {len}, type {kind}");
            if let Err(expected) = header {
                let mut whole = LowLatency::new();
                assert_eq!(
                    whole.push(&data, |_| unreachable!()),
                    Err(expected),
                    "length {len}, type {kind}"
                );
            }
        }
    }
    // A correct low byte and type must never mask a nonzero high byte.
    data[1..3].copy_from_slice(&[12, b'S']);
    data[13] = b'O';
    for high in 1..=u8::MAX {
        data[0] = high;
        let mut parser = LowLatency::new();
        let err = parser.push(&data, |_| unreachable!()).unwrap_err();
        assert!(matches!(err.error, ParseError::InvalidHeader { .. }));
        assert_eq!(err.offset, 0);
    }
}

#[test]
fn stock_validation_matches_scalar_for_all_adjacent_pairs() {
    let mut frame = frame_for(b'A');
    let body = &mut frame[2..];
    // Cover borrow and carry propagation into each adjacent lane.
    for i in 0..7 {
        body[24..32].fill(b'Z');
        for pair in 0..=u16::MAX {
            body[24 + i..26 + i].copy_from_slice(&pair.to_be_bytes());
            let expected = body[24].is_ascii_graphic()
                && body[24..32].iter().all(|v| (b' '..=b'~').contains(v));
            assert_eq!(
                MessageRef::decode(body).is_ok(),
                expected,
                "pair {pair} at {i}"
            );
        }
    }
}

#[test]
fn framed_prefix_errors_are_independent_of_body_availability() {
    let mut data = [0u8; 257];
    for len in 0..=u8::MAX {
        for kind in 0..=u8::MAX {
            data[1] = len;
            data[2] = kind;
            if expected_length(kind) == Some(usize::from(len)) {
                continue;
            }
            let mut stream = LowLatency::new();
            let prefix = stream
                .push(&data[..3], |_| panic!("invalid frame delivered"))
                .unwrap_err();
            let all = scan(&data, Validation::Compatible, |_| {
                panic!("invalid frame delivered")
            })
            .unwrap_err();
            assert_eq!(prefix, all, "type {kind}, length {len}");
        }
    }
}

#[test]
fn allowing_new_reasons_preserves_trading_state_and_wire_checks() {
    let mut frame = frame_for(b'H');
    let policy = Validation::AllowUnknownReasons;
    let check = |bytes: &[u8], policy| scan(bytes, policy, |_| Ok(()));
    for (code, listed) in [
        (b"    ", true),
        (b"T1  ", true),
        (b"MWC1", true),
        (b"N1  ", false),
        (b"NEW1", false),
    ] {
        frame[23..].copy_from_slice(code);
        assert!(check(&frame, policy).is_ok());
        assert_eq!(is_known_trading_reason(code), listed);
        for strict in [Validation::Compatible, Validation::Current] {
            assert_eq!(check(&frame, strict).is_ok(), listed);
        }
    }
    frame[21] = b'?';
    assert_eq!(
        check(&frame, policy).unwrap_err().error,
        ParseError::InvalidField {
            field: "trading state"
        }
    );
    frame[21] = b'H';
    for bad in [b" NEW", b"N W1", b"new1", b"NEW!", b"BAD\0", b"\xffEW1"] {
        frame[23..].copy_from_slice(bad);
        assert_eq!(
            check(&frame, policy).unwrap_err().error,
            ParseError::InvalidField { field: "reason" }
        );
    }
}
