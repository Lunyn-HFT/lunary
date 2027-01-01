//! Check restart from the last committed boundary independently of read-ahead.
#![forbid(unsafe_code)]
use lunary::moldudp64::{DeliveryError, PacketError, Session};
#[path = "../src/bench/driver.rs"]
mod driver;
use lunary::{LowLatency, Message, MessageRef, ParseError, Validation, scan};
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
    for cut in 0..=DATA.len() {
        let mut output = Vec::new();
        let mut checkpoint = 0;
        let error = driver::decode(DATA[..cut].chain(Fault), |record| {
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
        let rest = driver::decode(&DATA[checkpoint..], |record| {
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
        let failed = scan(DATA, Validation::Compatible, |m| save(m.to_owned())).unwrap_err();
        assert_eq!(failed.offset, start as u64);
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
        scan(&DATA[start..], Validation::Compatible, |record| {
            prefix.push(record.to_owned());
            Ok(())
        })
        .unwrap();
        assert_eq!(prefix, good);
        assert_eq!(pushed, good);
        start += good[index].frame_len();
    }
    println!("23 callback failures recovered in both streaming and scan");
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
fn callback_error_precedes_a_later_decode_error_across_blocks() {
    // Fail near the end of a mixed-length stream just before a bad header.
    let prior = DATA.repeat(1200);
    let mut input = prior.clone();
    input.extend_from_slice(DATA);
    input.extend_from_slice(&[0, 12, b'?']);
    let messages = expected();
    let prefix_count = 1200 * messages.len();
    for stop in [0, 1, 11, messages.len() - 1, messages.len()] {
        let mut calls = 0;
        let failed = driver::scan_blocks(input.as_slice(), |message| {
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

#[test]
fn block_scans_handle_every_split_and_partial_tail() {
    let good = expected();
    for cut in 0..=DATA.len() {
        let mut output = Vec::new();
        let progress = driver::scan_blocks(DATA[..cut].chain(&DATA[cut..]), |record| {
            output.push(record);
            Ok(())
        })
        .unwrap();
        assert_eq!(output, good, "split {cut}");
        assert_eq!(progress.bytes, DATA.len() as u64);
        assert_eq!(progress.messages, good.len() as u64);
        let prefix = &DATA[..cut];
        assert_eq!(
            driver::scan_blocks(prefix, |_| Ok(())),
            scan(prefix, Validation::Compatible, |_| Ok(())),
            "EOF after {cut} bytes"
        );
        let err = driver::scan_blocks(prefix.chain(Fault), |_| Ok(())).unwrap_err();
        assert_eq!(err.offset, cut as u64);
        assert!(matches!(err.error, ParseError::Io(_)));
    }
}

#[test]
fn block_scans_propagate_consumer_truncation_without_retrying() {
    let mut calls = 0;
    let consumer_error = ParseError::TruncatedMessage {
        expected: 10,
        actual: 1,
    };
    let err = driver::scan_blocks(DATA.chain(Fault), |_| {
        calls += 1;
        Err(consumer_error.clone())
    })
    .unwrap_err();
    assert_eq!(calls, 1);
    assert_eq!(err.offset, 0);
    assert_eq!(err.error, consumer_error);
}

#[test]
fn readers_retry_interruptions_and_reject_impossible_byte_counts() {
    struct Broken(bool);
    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            if std::mem::take(&mut self.0) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            Ok(usize::MAX)
        }
    }
    for blocks in [false, true] {
        let mut source = DATA[..21].chain(Broken(true));
        let mut delivered = 0;
        let emit = |_| {
            delivered += 1;
            Ok(())
        };
        let err = if blocks {
            driver::scan_blocks(&mut source, emit)
        } else {
            driver::decode(&mut source, emit)
        }
        .unwrap_err();
        assert_eq!(delivered, 1);
        assert_eq!(err.offset, 21);
        assert!(matches!(err.error,ParseError::Io(ref message) if message.contains("more bytes")));
    }
}

#[test]
fn custom_errors_keep_the_failed_frame_offset_and_stop_delivery() {
    use lunary::{StreamError, TryStreamError, try_scan};

    #[derive(Debug, PartialEq)]
    struct StorageError(u32);

    let frames = DATA[..14].repeat(3);
    let mut calls = 0;
    let err = try_scan(&frames, Validation::Compatible, |_| {
        calls += 1;
        if calls == 2 {
            Err(StorageError(42))
        } else {
            Ok(())
        }
    })
    .unwrap_err();
    assert_eq!(calls, 2);
    assert_eq!(
        err,
        TryStreamError::Consumer {
            offset: 14,
            error: StorageError(42)
        }
    );

    let mut live = LowLatency::new();
    live.try_push(&frames[..15], |_| Ok::<_, StorageError>(()))
        .unwrap();
    assert_eq!(
        live.try_push(&frames[15..], |_| Err(StorageError(42))),
        Err(err)
    );
    assert_eq!(live.progress().bytes, 14);
    assert_eq!(live.pending_bytes(), 0);
    let terminal = live
        .try_push::<StorageError>(&frames, |_| panic!("replayed"))
        .unwrap_err();
    assert!(matches!(
        terminal,
        TryStreamError::Stream(StreamError {
            offset: 14,
            error: ParseError::StateError { .. }
        })
    ));
    assert_eq!(terminal, TryStreamError::Stream(live.finish().unwrap_err()));

    let truncated = &frames[..15];
    assert_eq!(
        try_scan(
            truncated,
            Validation::Compatible,
            |_| Ok::<_, StorageError>(())
        ),
        Err(TryStreamError::Stream(
            scan(truncated, Validation::Compatible, |_| Ok(())).unwrap_err()
        ))
    );
}

#[test]
fn finite_reader_checks_eof_and_preserves_the_valid_prefix() {
    for cut in 0..=DATA.len() {
        let prefix = &DATA[..cut];
        let mut expected = Vec::new();
        let result = lunary::try_scan(prefix, Validation::Compatible, |m| {
            expected.push(m.to_owned());
            Ok::<_, ()>(())
        });
        let mut actual = Vec::new();
        let read = lunary::try_read(prefix, Validation::Compatible, |m| {
            actual.push(m.to_owned());
            Ok::<_, ()>(())
        });
        assert_eq!((actual, read), (expected, result), "EOF at {cut}");
    }
}

#[test]
fn finite_reader_preserves_policy_and_consumer_failure_across_reads() {
    use lunary::{TryStreamError, try_read};
    let input = DATA[..14].repeat(4682);
    let offset = 4681 * 14; // next frame spans the 64 KiB boundary
    let mut count = 0;
    let error = try_read(input.as_slice(), Validation::Current, |_| {
        count += 1;
        if count == 4682 { Err("sink") } else { Ok(()) }
    });
    assert_eq!(
        error,
        Err(TryStreamError::Consumer {
            offset,
            error: "sink"
        })
    );

    let legacy = b"\0\x1aL\0\x01\0\0\0\0\0\0\0\0NSDQABCD    YNE";
    let read = |policy| try_read(legacy[..1].chain(&legacy[1..]), policy, |_| Ok::<_, ()>(()));
    assert_eq!(read(Validation::Compatible).unwrap().messages, 1);
    assert!(
        matches!(read(Validation::Current), Err(TryStreamError::Stream(e))
        if e.offset == 0 && matches!(e.error, ParseError::InvalidField {field: "market participant state"}))
    );
}
