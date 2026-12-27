use lunary::moldudp64::{Packet, PacketError::*, Session};
use lunary::{ParseError, StreamError};

const ID: [u8; 10] = *b"TEST  0001";
const FEED: &[u8] = include_bytes!("data/mixed.itch");
const ONE: &[u8] = b"\0\x0cS\0\0\0\x01\0\0\0\0\0\x01O";

fn packet(seq: u64, count: u16, data: &[u8]) -> Vec<u8> {
    [&ID[..], &seq.to_be_bytes(), &count.to_be_bytes(), data].concat()
}

#[test]
fn gaps_retries_duplicates_late_packets_and_overlaps() {
    let mut s = Session::new(ID, 1);
    let a = packet(1, 2, &ONE.repeat(2));
    let b = packet(3, 23, FEED);
    assert_eq!(
        s.accept(&b),
        Err(Gap {
            expected: 1,
            received: 3
        })
    );
    assert_eq!(s.next_sequence(), 1);
    let Ok(Packet::Data {
        first: 1,
        count: 2,
        frames,
    }) = s.accept(&a)
    else {
        panic!()
    };
    assert_eq!(frames.as_ptr(), a[20..].as_ptr());
    assert_eq!(s.accept(&a), Err(Duplicate { first: 1, count: 2 }));
    assert_eq!(
        s.accept(&packet(2, 2, &ONE.repeat(2))),
        Err(Overlap {
            expected: 3,
            received: 2
        })
    );
    assert_eq!(
        s.accept(&b),
        Ok(Packet::Data {
            first: 3,
            count: 23,
            frames: FEED
        })
    );
    assert_eq!(
        s.accept(&a),
        Err(OutOfOrder {
            expected: 26,
            received: 1
        })
    );
    assert_eq!(s.next_sequence(), 26);
}

#[test]
fn controls_never_advance_or_close_a_gapped_session() {
    let mut s = Session::new(ID, 1);
    for count in [0, u16::MAX] {
        assert_eq!(
            s.accept(&packet(2, count, &[])),
            Err(Gap {
                expected: 1,
                received: 2
            })
        );
        assert_eq!(s.accept(&packet(1, count, ONE)), Err(ControlPayload));
        assert!(!s.is_closed());
    }
    assert_eq!(s.accept(&packet(1, 0, &[])), Ok(Packet::Heartbeat));
    assert!(s.accept(&packet(1, 1, ONE)).is_ok());
    assert_eq!(
        s.accept(&packet(1, 0, &[])),
        Err(OutOfOrder {
            expected: 2,
            received: 1
        })
    );
    for _ in 0..2 {
        assert_eq!(s.accept(&packet(2, u16::MAX, &[])), Ok(Packet::End));
    }
    assert!(s.is_closed());
    assert_eq!(s.accept(&packet(2, 1, ONE)), Err(Closed));
    assert_eq!(s.next_sequence(), 2);
}

#[test]
fn no_partial_acceptance_or_cross_datagram_carry() {
    let mut s = Session::new(ID, 42);
    let valid = packet(42, 23, FEED);
    for end in 0..valid.len() {
        let err = s.accept(&valid[..end]).unwrap_err();
        if end < 20 {
            assert_eq!(err, ShortHeader { actual: end });
        }
        assert_eq!(s.next_sequence(), 42);
        assert!(!s.is_closed());
    }
    for count in [1, 22, 24, 65534] {
        assert_eq!(
            s.accept(&packet(42, count, FEED)),
            Err(CountMismatch {
                declared: count,
                actual: 23
            })
        );
    }
    let mut bad = packet(42, 2, &ONE.repeat(2));
    *bad.last_mut().unwrap() = b'?';
    assert_eq!(
        s.accept(&bad),
        Err(InvalidFrame(StreamError {
            offset: 14,
            error: ParseError::InvalidField {
                field: "event code"
            }
        }))
    );
    let mut other = valid.clone();
    other[9] = b'2';
    assert_eq!(
        s.accept(&other),
        Err(WrongSession {
            received: *b"TEST  0002"
        })
    );
    assert!(s.accept(&valid).is_ok());
    assert_eq!(s.next_sequence(), 65);
}

#[test]
fn sequences_are_big_endian_and_cannot_wrap() {
    let mut s = Session::new(ID, u64::MAX - 1);
    assert_eq!(
        s.accept(&packet(u64::MAX - 1, 2, &ONE.repeat(2))),
        Err(SequenceOverflow)
    );
    assert!(s.accept(&packet(u64::MAX - 1, 1, ONE)).is_ok());
    assert_eq!(s.accept(&packet(u64::MAX, 1, ONE)), Err(SequenceOverflow));
    assert_eq!(s.next_sequence(), u64::MAX);
    assert_eq!(s.accept(&packet(u64::MAX, u16::MAX, &[])), Ok(Packet::End));
}

#[test]
fn decoded_delivery_is_atomic_and_borrows_the_packet() {
    let mut s = Session::new(ID, 1);
    let good = packet(1, 23, FEED);
    let mut bad = good.clone();
    bad.pop();
    for rejected in [
        &bad,
        &packet(1, 22, FEED),
        &packet(1, 24, FEED),
        &packet(2, 23, FEED),
    ] {
        assert!(
            s.accept_with(rejected, |_| panic!("partial delivery"))
                .is_err()
        );
        assert_eq!(s.next_sequence(), 1);
    }
    let mut messages = Vec::new();
    let result = s.accept_with(&good, |m| messages.push(m)).unwrap();
    assert!(matches!(result, Packet::Data { count: 23, .. }));
    let mut rest = &good[20..];
    for msg in messages {
        let len = 2 + usize::from(rest[1]);
        assert_eq!(msg, lunary::MessageRef::decode(&rest[2..len]).unwrap());
        if let lunary::MessageRef::StockDirectory(dir) = msg {
            assert_eq!(dir.stock.as_ptr(), rest[13..].as_ptr());
        }
        rest = &rest[len..];
    }
    assert!(rest.is_empty());
    assert!(matches!(
        s.accept_with(&good, |_| panic!()),
        Err(Duplicate { .. })
    ));
    assert_eq!(s.next_sequence(), 24);
}

#[test]
fn oversized_batches_and_controls_keep_atomic_delivery() {
    let mut s = Session::new(ID, 1);
    assert_eq!(
        s.accept_with(&packet(1, 0, &[]), |_| panic!()),
        Ok(Packet::Heartbeat)
    );
    for n in [1, 103, 104, 105, 250] {
        let start = s.next_sequence();
        let mut data = packet(start, n, &ONE.repeat(usize::from(n)));
        *data.last_mut().unwrap() = b'?';
        assert!(matches!(
            s.accept_with(&data, |_| panic!()),
            Err(InvalidFrame(_))
        ));
        assert_eq!(s.next_sequence(), start);
        *data.last_mut().unwrap() = b'O';
        let mut seen = 0;
        let _ = s
            .accept_with(&data, |m| {
                assert_eq!(m.msg_type(), b'S');
                seen += 1;
            })
            .unwrap();
        assert_eq!(seen, n);
        assert_eq!(s.next_sequence(), start + u64::from(n));
    }
    assert_eq!(
        s.accept_with(&packet(s.next_sequence(), u16::MAX, &[]), |_| panic!()),
        Ok(Packet::End)
    );
}
