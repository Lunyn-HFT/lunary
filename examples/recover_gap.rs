//! Hold one MoldUDP64 packet while requesting the missing prefix.
//! Keep the feed stale until receive succeeds. Give fetch a transport deadline.
//! Persist each packet and its checkpoint in one transaction. On an ambiguous
//! commit, reload the durable checkpoint before retrying.
#![forbid(unsafe_code)]
use lunary::Validation;
use lunary::moldudp64::{Checkpoint, Packet, PacketError, Session};
use std::error::Error;
use std::io;

fn receive(
    session: &mut Session,
    held: &[u8],
    mut requests_left: usize,
    mut fetch: impl FnMut([u8; 20]) -> io::Result<Vec<u8>>,
    mut commit: impl FnMut(Packet<'_>, Checkpoint) -> io::Result<()>,
) -> Result<(), Box<dyn Error>> {
    // Stage cursor changes separately until the consumer confirms the write.
    let mut next = session.clone();
    loop {
        match next.accept(held) {
            Ok(packet) => {
                commit(packet, next.checkpoint())?;
                *session = next;
                return Ok(());
            }
            Err(PacketError::Gap { received, .. }) => {
                if requests_left == 0 {
                    return Err("gap remains after request limit".into());
                }
                requests_left -= 1;
                let request = next.request_until(received).ok_or("no pending gap")?;
                let reply = fetch(request)?;
                let packet = next.accept(&reply)?;
                if !matches!(packet, Packet::Data { .. }) || next.next_sequence() > received {
                    return Err("expected data within the requested range".into());
                }
                commit(packet, next.checkpoint())?;
                *session = next.clone();
            }
            Err(error) => return Err(error.into()),
        }
    }
}

// Synthetic downstream packets. Each body is an ITCH system event.
const ID: [u8; 10] = *b"EXAMPLE   ";
fn packet(first: u64, events: &[u8]) -> Vec<u8> {
    let mut bytes = ID.to_vec();
    bytes.extend(first.to_be_bytes());
    bytes.extend((events.len() as u16).to_be_bytes());
    for &event in events {
        bytes.extend(b"\x00\x0cS\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00");
        bytes.push(event);
    }
    bytes
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut live = Session::new(ID, 1).with_validation(Validation::Current);
    let mut replies = [packet(1, b"O"), packet(2, b"SQ")].into_iter();
    let mut stored = Vec::new();
    receive(
        &mut live,
        &packet(4, b"M"),
        2,
        |_| replies.next().ok_or(io::ErrorKind::TimedOut.into()),
        |data, checkpoint| {
            let frames = match data {
                Packet::Data { frames, .. } => frames.to_vec(),
                Packet::End | Packet::Heartbeat => Vec::new(),
            };
            stored.push((frames, checkpoint));
            Ok(())
        },
    )?;
    assert_eq!(stored.last().unwrap().1, live.checkpoint());
    println!(
        "Committed {} packets, next message {}",
        stored.len(),
        live.next_sequence()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_repair_commit_retries_only_the_missing_reply() {
        retry_failed_commit(2, 1);
    }

    #[test]
    fn failed_held_commit_retries_without_another_request() {
        retry_failed_commit(3, 0);
    }

    fn retry_failed_commit(failed_sequence: u64, retry_budget: usize) {
        let mut live = Session::new(ID, 1);
        let held = packet(3, b"Q");
        let mut replies = [packet(1, b"O"), packet(2, b"S")].into_iter();
        let mut output = vec![];
        let mut save = |packet: Packet<'_>, checkpoint: Checkpoint| {
            if let Packet::Data { first, .. } = packet {
                output.push(first);
            }
            assert_eq!(checkpoint.next_sequence, output.len() as u64 + 1);
            Ok(())
        };
        let failure = receive(
            &mut live,
            &held,
            2,
            |_| Ok(replies.next().unwrap()),
            |packet, checkpoint| {
                if checkpoint.next_sequence == failed_sequence + 1 {
                    return Err(io::Error::other("write failed"));
                }
                save(packet, checkpoint)
            },
        );
        assert_eq!(failure.unwrap_err().to_string(), "write failed");
        assert_eq!(live.next_sequence(), failed_sequence);
        let mut restart = Session::from_checkpoint(live.checkpoint());
        receive(
            &mut restart,
            &held,
            retry_budget,
            |_| Ok(packet(2, b"S")),
            save,
        )
        .unwrap();
        assert_eq!(output, [1, 2, 3]);
        assert_eq!(restart.next_sequence(), 4);
    }

    #[test]
    fn stop_on_exhaustion_control_or_excess_data() {
        for (budget, reply) in [
            (0, packet(1, b"O")),
            (1, packet(1, b"")),
            (1, packet(1, b"OS")),
        ] {
            let mut live = Session::new(ID, 1);
            let before = live.checkpoint();
            assert!(
                receive(
                    &mut live,
                    &packet(2, b"S"),
                    budget,
                    |_| {
                        assert_ne!(budget, 0);
                        Ok(reply.clone())
                    },
                    |_, _| panic!("unexpected commit")
                )
                .is_err()
            );
            assert_eq!(live.checkpoint(), before);
        }
    }
}
