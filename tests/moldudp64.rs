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

#[test]
fn request_recovery_handles_partial_replies_and_restarts() {
    let mut live = Session::new(ID, 7);
    let held = packet(12, 1, ONE);
    assert_eq!(
        live.accept(&held),
        Err(Gap {
            expected: 7,
            received: 12
        })
    );
    assert_eq!(live.request_until(7), None);
    assert_eq!(live.request_until(6), None);
    assert_eq!(
        live.request_until(u64::MAX).unwrap().as_slice(),
        packet(7, 65534, &[])
    );
    let mut delivered = vec![];
    for (start, count) in [(7, 2u16), (9, 3u16)] {
        assert_eq!(
            live.request_until(12).unwrap().as_slice(),
            packet(start, (12 - start) as u16, &[])
        );
        let data = packet(start, count, &ONE.repeat(count as usize));
        let _ = live
            .try_accept_with(&data, |seq, _| {
                delivered.push(seq);
                Ok::<_, ()>(())
            })
            .unwrap();
        // Simulate a process restart from a successful checkpoint.
        live = Session::from_checkpoint(live.checkpoint());
        assert!(matches!(live.accept(&data), Err(Duplicate { .. })));
    }
    assert!(live.request_until(12).is_none());
    let _ = live
        .try_accept_with(&held, |seq, _| {
            delivered.push(seq);
            Ok::<_, ()>(())
        })
        .unwrap();
    assert_eq!(delivered, [7, 8, 9, 10, 11, 12]);
    let end = packet(13, u16::MAX, &[]);
    assert_eq!(live.accept(&end), Ok(Packet::End));
    let mut closed = Session::from_checkpoint(live.checkpoint());
    assert!(closed.is_closed());
    assert_eq!(closed.request_until(14), None);
    assert_eq!(closed.accept(&packet(13, 1, ONE)), Err(Closed));
    assert_eq!(closed.accept(&end), Ok(Packet::End));
}

#[test]
fn failed_delivery_preserves_cursor_and_duplicate_history() {
    use lunary::moldudp64::DeliveryError;
    let mut s = Session::new(ID, 40);
    let first = packet(40, 1, ONE);
    let _ = s.accept(&first).unwrap();
    let data = packet(41, 105, &ONE.repeat(105));
    for fail in [41, 72, 144, 145] {
        let mut side_effects = vec![];
        let result = s.try_accept_with(&data, |seq, _| {
            if seq == fail {
                return Err("write failed");
            }
            side_effects.push(seq);
            Ok(())
        });
        assert_eq!(
            result,
            Err(DeliveryError::Consumer {
                sequence: fail,
                error: "write failed"
            })
        );
        assert_eq!(side_effects, (41..fail).collect::<Vec<_>>());
        assert_eq!(s.next_sequence(), 41);
        assert_eq!(
            s.accept(&first),
            Err(Duplicate {
                first: 40,
                count: 1
            })
        );
    }
    assert!(matches!(
        s.try_accept_with(&data[..data.len() - 1], |_, _| -> Result<(), ()> {
            panic!("partial packet")
        }),
        Err(DeliveryError::Packet(InvalidFrame(_)))
    ));
    let _ = s.accept_with(&data, |_| {}).unwrap();
    assert_eq!(s.next_sequence(), 146);
}

#[test]
fn consumer_unwind_does_not_commit_a_partial_packet() {
    let mut s = Session::new(ID, 9);
    let data = packet(9, 2, &ONE.repeat(2));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = s.accept_with(&data, |_| panic!("consumer abort"));
    }));
    assert!(result.is_err());
    assert_eq!(s.next_sequence(), 9);
    assert!(s.accept(&data).is_ok());
}

#[test]
fn current_feed_policy_rejects_legacy_state_before_delivery() {
    use lunary::{LowLatency, MessageRef, Validation};
    let mut last = FEED;
    while last[2] != b'L' {
        last = &last[2 + last[1] as usize..];
    }
    let mut historical = last[..28].to_vec();
    historical[27] = b'E';
    let expected = ParseError::InvalidField {
        field: "market participant state",
    };
    assert_eq!(
        MessageRef::decode_with(&historical[2..], Validation::Current),
        Err(expected.clone())
    );
    assert_eq!(
        MessageRef::decode(&historical[2..])
            .unwrap()
            .validate_with(Validation::Current),
        Err(expected.clone())
    );
    let frames = [ONE, &historical].concat();
    for split in 0..=frames.len() {
        let mut p = LowLatency::with_validation(Validation::Current);
        let mut count = 0;
        let result = [&frames[..split], &frames[split..]]
            .into_iter()
            .try_for_each(|part| {
                p.push(part, |_| {
                    count += 1;
                    Ok(())
                })
            });
        assert_eq!(
            result.unwrap_err(),
            StreamError {
                offset: 14,
                error: expected.clone()
            }
        );
        assert_eq!(count, 1);
    }
    let result = lunary::scan(&frames, Validation::Current, |_| Ok(()));
    assert_eq!(
        result.unwrap_err(),
        StreamError {
            offset: 14,
            error: expected.clone()
        }
    );
    let data = packet(1, 2, &frames);
    let live = Session::new(ID, 1).with_validation(Validation::Current);
    let mut s = Session::from_checkpoint(live.checkpoint());
    assert_eq!(
        s.accept_with(&data, |_| panic!("partial packet")),
        Err(InvalidFrame(StreamError {
            offset: 14,
            error: expected
        }))
    );
    assert_eq!(s.next_sequence(), 1);
    assert!(Session::new(ID, 1).accept(&data).is_ok());
    for code in b"AWSD" {
        historical[27] = *code;
        assert!(MessageRef::decode_with(&historical[2..], Validation::Current).is_ok());
    }
}

#[test]
fn sequence_continues_across_midnight() {
    let mut session = Session::new(ID, 40);
    let mut frame = ONE.to_vec();
    for (seq, nanos) in [(40, 86_399_999_999_999u64), (41, 0)] {
        frame[7..13].copy_from_slice(&nanos.to_be_bytes()[2..]);
        let _ = session.accept(&packet(seq, 1, &frame)).unwrap();
    }
    assert_eq!(session.next_sequence(), 42);
}

#[test]
fn unknown_halt_reason_is_delivered_only_by_opt_in() {
    use lunary::{LowLatency, MessageRef, Validation, is_known_trading_reason};

    let halt = b"\0\x19H\0\x01\0\x01\0\0\0\0\0\x01AAPL    H NEW1";
    let frames = [ONE, halt, ONE].concat();
    let datagram = packet(7, 3, &frames);
    let mut strict = Session::new(ID, 7);
    for _ in 0..2 {
        assert_eq!(
            strict.accept_with(&datagram, |_| panic!("partial delivery")),
            Err(InvalidFrame(StreamError {
                offset: 14,
                error: ParseError::InvalidField { field: "reason" },
            }))
        );
        assert_eq!(strict.next_sequence(), 7);
    }

    let policy = Validation::AllowUnknownReasons;
    let mut stream = LowLatency::with_validation(policy);
    let mut delivered = Vec::new();
    for byte in frames.chunks(1) {
        stream
            .push(byte, |m| {
                delivered.push(m.to_owned());
                Ok(())
            })
            .unwrap();
    }
    assert_eq!(stream.finish().unwrap().messages, 3);
    let saved = strict.with_validation(policy).checkpoint();
    let mut session = Session::from_checkpoint(saved);
    let mut packet_messages = Vec::new();
    let _ = session
        .accept_with(&datagram, |m| packet_messages.push(m))
        .unwrap();
    assert_eq!(session.next_sequence(), 10);
    let MessageRef::StockTradingAction(action) = packet_messages[1] else {
        panic!()
    };
    assert_eq!(action.trading_state, 'H');
    assert_eq!(action.reason, b"NEW1");
    assert!(!is_known_trading_reason(action.reason));
    assert!(
        packet_messages
            .into_iter()
            .map(|m| m.to_owned())
            .eq(delivered)
    );
}
