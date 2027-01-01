#![no_main]
//! Each byte drives one step of a session, including retries and restarts.
//! Use valid events so mutations reach sequencing and commit logic.
use libfuzzer_sys::fuzz_target;
use lunary::moldudp64::{DeliveryError, Packet, PacketError, Session};

const ID: [u8; 10] = *b"SESSION001";
const EVENT: &[u8] = b"\0\x0cS\0\0\0\0\0\0\0\0\0\0O";

fuzz_target!(|steps: &[u8]| {
    let mut session = Session::new(ID, 1);
    let mut next = 1u64;
    let mut closed = false;
    let mut last = None;
    for &step in steps {
        let before = session.checkpoint();
        let size = 1 + u16::from(step >> 5);
        let (first, count) = match step & 7 {
            0 => {
                session = Session::from_checkpoint(before);
                assert_eq!(session.checkpoint(), before);
                continue;
            }
            1 => (next + u64::from(size), 1),  // future packet
            2 => (next - 1, size),             // stale or overlapping
            3 => last.unwrap_or((next, size)), // replay, possibly different bytes
            4 => (next, 0),
            5 => (next, u16::MAX),
            _ => (next, size),
        };
        let mut bytes = [ID.as_slice(), &first.to_be_bytes(), &count.to_be_bytes()].concat();
        let data = count != 0 && count != u16::MAX;
        if data {
            for _ in 0..count {
                bytes.extend_from_slice(EVENT);
            }
            if step & 8 != 0 {
                *bytes.last_mut().unwrap() = b'Q';
            }
        }
        let fail = step & 16 != 0;
        let mut calls = 0;
        let result = session.try_accept_with(&bytes, |seq, _| {
            assert_eq!(seq, next + calls);
            calls += 1;
            if fail && calls == u64::from(count) {
                Err(())
            } else {
                Ok(())
            }
        });
        if closed && (first != next || count != u16::MAX) {
            assert_eq!(result, Err(DeliveryError::Packet(PacketError::Closed)));
        } else if first > next {
            assert_eq!(
                result,
                Err(DeliveryError::Packet(PacketError::Gap {
                    expected: next,
                    received: first
                }))
            );
            let request = session.request_until(first).unwrap();
            assert_eq!(&request[10..18], &next.to_be_bytes());
            assert_eq!(&request[18..], &size.to_be_bytes());
        } else if first < next {
            let e = if last == Some((first, count)) {
                PacketError::Duplicate { first, count }
            } else if first + u64::from(count) > next {
                PacketError::Overlap {
                    expected: next,
                    received: first,
                }
            } else {
                PacketError::OutOfOrder {
                    expected: next,
                    received: first,
                }
            };
            assert_eq!(result, Err(DeliveryError::Packet(e)));
        } else if !data {
            closed = count == u16::MAX;
            assert_eq!(
                result,
                Ok(if closed {
                    Packet::End
                } else {
                    Packet::Heartbeat
                })
            );
        } else {
            assert_eq!(calls, u64::from(count));
            if fail {
                assert_eq!(
                    result,
                    Err(DeliveryError::Consumer {
                        sequence: next + calls - 1,
                        error: ()
                    })
                );
            } else {
                assert!(matches!(result, Ok(Packet::Data { .. })));
                last = Some((first, count));
                next += u64::from(count);
            }
        }
        if matches!(result, Err(DeliveryError::Packet(_))) || !data {
            assert_eq!(calls, 0);
        }
        if result.is_err() {
            assert_eq!(session.checkpoint(), before);
        }
        assert_eq!(session.next_sequence(), next);
        assert_eq!(session.is_closed(), closed);
        assert_eq!(session.checkpoint().last_data, last);
    }
});
