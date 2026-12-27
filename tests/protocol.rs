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
                replay(bad.as_slice(), |_| Ok(())).unwrap_err(),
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

    let mut replayed = Vec::new();
    Replay::new(3)
        .unwrap()
        .run(data.as_slice(), |m| {
            replayed.push(m);
            Ok(())
        })
        .unwrap();
    assert_eq!(replayed, expected);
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
            replay(data.as_slice(), |_| Ok(())),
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
        assert_eq!(replay(data.as_slice(), |_| Ok(())).is_ok(), ok);
    }
}
