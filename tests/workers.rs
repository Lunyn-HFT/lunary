use lunary::*;
use std::io::{self, Read};

fn event(id: u16) -> Vec<u8> {
    let mut data = b"\0\x0cS\0\0\0\0\0\0\0\0\0\x01O".to_vec();
    data[5..7].copy_from_slice(&id.to_be_bytes());
    data
}

fn ids(messages: Vec<Message>) -> Vec<u16> {
    messages
        .into_iter()
        .map(|item| match item {
            Message::SystemEvent(msg) => msg.tracking_number,
            _ => panic!("unexpected record"),
        })
        .collect()
}

struct StepReader<'a> {
    data: &'a [u8],
    step: usize,
}

impl Read for StepReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.data.len().min(buf.len()).min(self.step);
        buf[..n].copy_from_slice(&self.data[..n]);
        self.data = &self.data[n..];
        Ok(n)
    }
}

#[test]
fn all_read_steps_and_worker_counts_preserve_messages_and_order() {
    let bytes: Vec<u8> = (1..=40).flat_map(event).collect();
    for workers in [1, 2, 3, 4] {
        for step in (1..=60).chain([usize::MAX]) {
            let mut got = Vec::new();
            Replay::new(workers)
                .unwrap()
                .run(StepReader { data: &bytes, step }, |m| {
                    got.push(m);
                    Ok(())
                })
                .unwrap();
            assert_eq!(ids(got), (1..=40).collect::<Vec<_>>());
        }
    }
    let mut truncated = bytes;
    truncated.pop();
    let mut got = Vec::new();
    let err = Replay::new(2)
        .unwrap()
        .run(
            StepReader {
                data: &truncated,
                step: 15,
            },
            |m| {
                got.push(m);
                Ok(())
            },
        )
        .unwrap_err();
    assert_eq!(ids(got), (1..=39).collect::<Vec<_>>());
    assert_eq!(err.offset, 39 * 14);
    assert!(err.error.is_truncated());
}

#[test]
fn slow_consumer_delivers_thousands_of_messages_in_exact_order() {
    let bytes: Vec<u8> = (0..4100u16).flat_map(event).collect();
    for workers in [1, 3] {
        let mut expected_id = 0u16;
        let progress = Replay::new(workers)
            .unwrap()
            .run(bytes.as_slice(), |m| {
                let Message::SystemEvent(ev) = m else {
                    panic!("unexpected record");
                };
                assert_eq!(ev.tracking_number, expected_id);
                expected_id += 1;
                Ok(())
            })
            .unwrap();
        assert_eq!(expected_id, 4100);
        assert_eq!(
            progress,
            Progress {
                messages: 4100,
                bytes: 4100 * 14,
            }
        );
    }
}

#[test]
fn callback_panic_in_replay_unwinds_and_joins_workers_cleanly() {
    let bytes: Vec<u8> = (0..10_000u16).flat_map(event).collect();
    let caught = std::panic::catch_unwind(|| {
        let mut count = 0usize;
        let _ = Replay::new(4).unwrap().run(bytes.as_slice(), |_| {
            count += 1;
            if count == 50 {
                panic!("user callback panic");
            }
            Ok(())
        });
    });
    assert!(caught.is_err());
}

#[test]
fn oversized_read_counts_cannot_expose_unwritten_bytes_or_hide_earlier_errors() {
    struct Overreport(usize);
    impl Read for Overreport {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            Ok(buf.len().saturating_add(self.0))
        }
    }

    for extra in [1, usize::MAX] {
        // The final partial frame counts toward the reader offset, not delivery.
        let data = [event(1), event(2)[..7].to_vec()].concat();
        let mut seen = Vec::new();
        let err = replay(data.as_slice().chain(Overreport(extra)), |m| {
            seen.push(m);
            Ok(())
        })
        .unwrap_err();
        assert_eq!(ids(seen), [1]);
        assert_eq!(err.offset, 21);
        assert!(matches!(err.error, ParseError::Io(_)));

        let mut bad = event(1);
        bad[13] = b'?';
        let err = replay(bad.as_slice().chain(Overreport(extra)), |_| unreachable!()).unwrap_err();
        assert_eq!(err.offset, 0);
        assert_eq!(
            err.error,
            ParseError::InvalidField {
                field: "event code"
            }
        );
    }
}
