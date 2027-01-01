#![no_main]
use libfuzzer_sys::fuzz_target;
use lunary::moldudp64::{Packet, PacketError, Session};
use lunary::{MessageRef, Validation};

fuzz_target!(|packet: &[u8]| {
    let Some((header, mut bytes)) = packet.split_first_chunk::<20>() else {
        assert!(matches!(
            Session::new([0; 10], 1).accept(packet),
            Err(PacketError::ShortHeader { .. })
        ));
        return;
    };
    let id = header[..10].try_into().unwrap();
    let policy = match header[0] % 3 {
        0 => Validation::Current,
        1 => Validation::AllowUnknownReasons,
        _ => Validation::Compatible,
    };
    let session_at = |seq| Session::new(id, seq).with_validation(policy);
    let first = u64::from_be_bytes(header[10..18].try_into().unwrap());
    let count = u16::from_be_bytes(header[18..].try_into().unwrap());

    // Independent framing and body validation, without the stream decoder.
    let mut n = 0usize;
    while let Some((prefix, rest)) = bytes.split_first_chunk::<2>() {
        let Some((body, tail)) = rest.split_at_checked(usize::from(u16::from_be_bytes(*prefix)))
        else {
            break;
        };
        if MessageRef::decode_raw(body)
            .and_then(|m| m.validate_with(policy))
            .is_err()
        {
            break;
        }
        bytes = tail;
        n += 1;
    }
    let valid = match count {
        0 | u16::MAX => packet.len() == 20,
        _ => bytes.is_empty() && n == usize::from(count) && first.checked_add(n as u64).is_some(),
    };
    let mut session = session_at(first);
    let result = session.accept(packet);
    let mut decoded = session_at(first);
    let mut delivered = 0usize;
    let mut pending = &packet[20..];
    let with_messages = decoded.accept_with(packet, |msg| {
        let end = 2 + usize::from(pending[1]);
        assert_eq!(
            MessageRef::decode_with(&pending[2..end], policy).unwrap(),
            msg
        );
        pending = &pending[end..];
        delivered += 1;
    });
    assert_eq!(result, with_messages);
    // Consumer failures at packet boundaries or mid-batch leave the cursor unchanged.
    if valid && !matches!(count, 0 | u16::MAX) {
        let mut retry = session_at(first);
        let fail = first + u64::from(id[0]) % u64::from(count);
        assert_eq!(
            retry.try_accept_with(packet, |seq, _| if seq == fail { Err(()) } else { Ok(()) }),
            Err(lunary::moldudp64::DeliveryError::Consumer {
                sequence: fail,
                error: ()
            })
        );
        assert_eq!(retry.next_sequence(), first);
        assert_eq!(retry.accept(packet), result);
    }
    assert_eq!(delivered, if valid { n } else { 0 });
    assert_eq!(decoded.next_sequence(), session.next_sequence());
    assert_eq!(decoded.is_closed(), session.is_closed());
    assert_eq!(result.is_ok(), valid);
    assert_eq!(session.is_closed(), valid && count == u16::MAX);
    match result {
        Ok(Packet::Data {
            first: start,
            count: actual,
            frames,
        }) => {
            assert_eq!((start, actual, frames), (first, count, &packet[20..]));
            assert_eq!(session.next_sequence(), first + n as u64);
            assert_eq!(
                session.accept(packet),
                Err(PacketError::Duplicate { first, count })
            );
        }
        Ok(control) => {
            assert_eq!(
                control,
                if count == 0 {
                    Packet::Heartbeat
                } else {
                    Packet::End
                }
            );
            assert_eq!(session.accept(packet), Ok(control));
            assert_eq!(session.next_sequence(), first);
        }
        Err(_) => assert_eq!(session.next_sequence(), first),
    }
    if valid && first > 0 {
        let mut behind = session_at(first - 1);
        assert_eq!(
            behind.accept(packet),
            Err(PacketError::Gap {
                expected: first - 1,
                received: first
            })
        );
        assert_eq!(behind.next_sequence(), first - 1);
        assert!(!behind.is_closed());
    }
});
