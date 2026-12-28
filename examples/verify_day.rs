//! Check one regular trading day's length-prefixed ITCH stream from stdin.
//! Event order is an archive policy, independent of per-message validation.
//! This cannot detect missing ordinary messages between two system events.
#[path = "../src/bench/driver.rs"]
mod driver;
use lunary::{Message, ParseError, Progress, StreamError, StreamResult};
use std::io::{self, Read};
use std::process::ExitCode;

fn verify_day(input: impl Read) -> StreamResult<Progress> {
    let mut remaining = &b"OSQMEC"[..];
    let progress = driver::decode(input, |message| {
        let Some(&next) = remaining.first() else {
            return Err(ParseError::StateError {
                reason: "message after End of Messages (C)",
            });
        };
        if let Message::SystemEvent(event) = message {
            if event.event_code != char::from(next) {
                return Err(ParseError::InvalidArgument(format!(
                    "expected system event {}, got {}",
                    char::from(next),
                    event.event_code
                )));
            }
            remaining = &remaining[1..];
        } else if next == b'O' {
            return Err(ParseError::StateError {
                reason: "expected Start of Messages (O) first",
            });
        }
        Ok(())
    })?;
    if let Some(&next) = remaining.first() {
        return Err(StreamError {
            offset: progress.bytes,
            error: ParseError::InvalidArgument(format!(
                "input ended before system event {}",
                char::from(next)
            )),
        });
    }
    Ok(progress)
}

fn main() -> ExitCode {
    if std::env::args_os().len() != 1 {
        eprintln!("usage: verify_day < uncompressed.itch");
        return ExitCode::FAILURE;
    }
    match verify_day(io::stdin().lock()) {
        Ok(p) => {
            println!("Validated {} messages in {} bytes", p.messages, p.bytes);
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("{err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn events(codes: &[u8]) -> Vec<u8> {
        codes
            .iter()
            .flat_map(|&code| {
                let mut frame = [0; 14];
                frame[1] = 12;
                frame[2] = b'S';
                frame[13] = code;
                frame
            })
            .collect()
    }

    #[test]
    fn accepts_data_between_events_but_requires_day_boundaries() {
        let data = &include_bytes!("../tests/data/mixed.itch")[14..];
        let day = [events(b"OSQM").as_slice(), data, &events(b"EC")].concat();
        let p = verify_day(day.as_slice()).unwrap();
        assert_eq!(p.messages, 28);
        assert_eq!(p.bytes, day.len() as u64);
        assert_eq!(verify_day(data).unwrap_err().offset, 0);
        let extra = [day.as_slice(), data].concat();
        assert_eq!(verify_day(extra.as_slice()).unwrap_err().offset, p.bytes);
    }

    #[test]
    fn rejects_missing_duplicate_and_reordered_events_at_first_error() {
        let day = events(b"OSQMEC");
        for n in 0..day.len() {
            let err = verify_day(&day[..n]).unwrap_err();
            assert_eq!(err.offset, (n / 14 * 14) as u64);
            assert_eq!(err.error.is_truncated(), n % 14 != 0);
        }
        for codes in [b"OSSQMEC".as_slice(), b"OSMQEC", b"OSMEC"] {
            assert_eq!(verify_day(events(codes).as_slice()).unwrap_err().offset, 28);
        }
    }
}
