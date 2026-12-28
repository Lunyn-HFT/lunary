//! Check restart from the last committed boundary independently of read-ahead.
#![forbid(unsafe_code)]
use lunary::moldudp64::{DeliveryError, PacketError, Session};
use lunary::{LowLatency, Message, MessageRef, ParseError, Replay};
use std::io::{self, Read};

const DATA: &[u8] = include_bytes!("data/mixed.itch");
const ID: [u8; 10] = *b"CHECKPOINT";

fn expected() -> Vec<Message> {
    let mut input = DATA;
    let mut messages = vec![];
    while !input.is_empty() {
        let size = usize::from(u16::from_be_bytes([input[0], input[1]]));
        let (frame, rest) = input.split_at(size + 2);
        messages.push(MessageRef::decode(&frame[2..]).unwrap().to_owned());
        input = rest;
    }
    assert_eq!(messages.len(), 23);
    messages
}

struct Fault;
impl Read for Fault {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::other("injected read error"))
    }
}

#[test]
fn reader_failure_at_every_byte_restarts_from_the_committed_frame() {
    let good = expected();
    let replay = Replay::new(2).unwrap();
    for cut in 0..=DATA.len() {
        let mut output = Vec::new();
        let mut checkpoint = 0;
        let error = replay
            .run(DATA[..cut].chain(Fault), |record| {
                checkpoint += record.frame_len();
                output.push(record);
                Ok(())
            })
            .unwrap_err();
        assert_eq!(error.offset, cut as u64);
        assert!(matches!(error.error, ParseError::Io(_)));
        let mut end = 0;
        let count = good
            .iter()
            .take_while(|m| {
                end += m.frame_len();
                end <= cut
            })
            .count();
        assert_eq!(output, good[..count]);
        assert!(checkpoint <= cut);
        let rest = replay
            .run(&DATA[checkpoint..], |record| {
                output.push(record);
                Ok(())
            })
            .unwrap();
        assert_eq!(checkpoint as u64 + rest.bytes, DATA.len() as u64);
        assert_eq!(output, good, "read failure after {cut} bytes");
    }
    println!(
        "{} reader failures recovered from committed frame boundaries",
        DATA.len() + 1
    );
}

#[test]
fn consumer_failure_at_every_record_preserves_the_restart_boundary() {
    let good = expected();
    let replay = Replay::new(3).unwrap();
    let mut start = 0;
    for index in 0..good.len() {
        let mut stream = LowLatency::new();
        let mut prefix = Vec::new();
        let mut save = |record: Message| {
            if prefix.len() == index {
                return Err(ParseError::Io("injected write error".into()));
            }
            prefix.push(record);
            Ok(())
        };
        let mut reader = DATA;
        let failed = replay.run(&mut reader, &mut save).unwrap_err();
        assert_eq!(failed.offset, start as u64);
        assert!(reader.is_empty(), "short input was read ahead");
        assert_eq!(prefix, good[..index]);
        let mut pushed = vec![];
        let error = stream
            .push(DATA, |record| {
                if pushed.len() == index {
                    return Err(ParseError::Io("injected write error".into()));
                }
                pushed.push(record.to_owned());
                Ok(())
            })
            .unwrap_err();
        assert_eq!(error, failed);
        assert_eq!(stream.progress().bytes, start as u64);
        assert_eq!(
            stream.push(&DATA[start..], |_| panic!()).unwrap_err(),
            error
        );
        assert_eq!(stream.finish().unwrap_err(), error);
        assert_eq!(pushed, prefix);
        let mut retry = LowLatency::new();
        retry
            .push(&DATA[start..], |record| {
                pushed.push(record.to_owned());
                Ok(())
            })
            .unwrap();
        retry.finish().unwrap();
        replay
            .run(&DATA[start..], |record| {
                prefix.push(record);
                Ok(())
            })
            .unwrap();
        assert_eq!(prefix, good);
        assert_eq!(pushed, good);
        start += good[index].frame_len();
    }
    println!("23 callback failures recovered in both stream and replay");
}

#[test]
fn every_packet_callback_can_fail_and_retry_with_idempotent_writes() {
    let good = expected();
    let start = u64::MAX - good.len() as u64;
    let packet = [
        &ID[..],
        &start.to_be_bytes(),
        &(good.len() as u16).to_be_bytes(),
        DATA,
    ]
    .concat();
    for index in 0..good.len() {
        let mut session = Session::new(ID, start);
        let mut writes = std::collections::BTreeMap::new();
        let mut first = true;
        let failed = start + index as u64;
        let mut store = |seq, message: MessageRef<'_>| {
            // Fail *after* the external write. A retry can repeat that write.
            let record = message.to_owned();
            if let Some(previous) = writes.insert((ID, seq), record.clone()) {
                assert_eq!(previous, record);
            }
            if first && seq == failed {
                first = false;
                return Err("acknowledgement lost");
            }
            Ok(())
        };
        assert_eq!(
            session.try_accept_with(&packet, &mut store),
            Err(DeliveryError::Consumer {
                sequence: failed,
                error: "acknowledgement lost"
            })
        );
        assert_eq!(session.next_sequence(), start);
        let _ = session.try_accept_with(&packet, store).unwrap();
        assert_eq!(session.next_sequence(), u64::MAX);
        assert_eq!(writes.into_values().collect::<Vec<_>>(), good);
        assert!(matches!(
            session.accept_with(&packet, |_| panic!()),
            Err(PacketError::Duplicate { .. })
        ));
    }
    println!("23 lost acknowledgements retried without duplicate stored records");
}

#[test]
fn callback_error_precedes_a_later_decode_error_after_slot_reuse() {
    // More than two windows with three workers. Fail near the end of a
    // mixed-length batch, before a bad frame that the worker has already seen.
    let prior = DATA.repeat(1200);
    let mut input = prior.clone();
    input.extend_from_slice(DATA);
    input.extend_from_slice(&[0, 12, b'?']);
    let messages = expected();
    let prefix_count = 1200 * messages.len();
    for stop in [0, 1, 11, messages.len() - 1, messages.len()] {
        let mut calls = 0;
        let failed = Replay::new(3)
            .unwrap()
            .run(input.as_slice(), |message| {
                assert_eq!(message, messages[calls % messages.len()]);
                if calls == prefix_count + stop {
                    return Err(ParseError::Io("consumer".into()));
                }
                calls += 1;
                Ok(())
            })
            .unwrap_err();
        let offset = prior.len()
            + messages[..stop]
                .iter()
                .map(Message::frame_len)
                .sum::<usize>();
        assert_eq!(calls, prefix_count + stop);
        assert_eq!(failed.offset, offset as u64);
        if stop == messages.len() {
            assert_eq!(failed.error, ParseError::InvalidMessageType(b'?'));
        } else {
            assert_eq!(failed.error, ParseError::Io("consumer".into()));
        }
    }
}
