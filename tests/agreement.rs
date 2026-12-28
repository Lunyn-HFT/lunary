//! Finite cross-mode checks. Agreement cannot rule out a bug in common code.
#![forbid(unsafe_code)]
use lunary::{LowLatency, Message, Progress, Replay, StreamResult};
type Observation = (Vec<Message>, StreamResult<Progress>);

fn streaming(parts: impl IntoIterator<Item = impl AsRef<[u8]>>) -> Observation {
    let mut messages = Vec::new();
    let mut parser = LowLatency::new();
    for part in parts {
        if let Err(err) = parser.push(part.as_ref(), |m| {
            messages.push(m.to_owned());
            Ok(())
        }) {
            return (messages, Err(err));
        }
    }
    (messages, parser.finish())
}
fn replay(data: &[u8]) -> Observation {
    let mut messages = Vec::new();
    let result = Replay::new(3).unwrap().run(data, |m| {
        messages.push(m);
        Ok(())
    });
    (messages, result)
}
fn compare(data: &[u8], label: &str, index: usize) -> Observation {
    let first = streaming([data]);
    assert_eq!(
        first,
        streaming(data.chunks(1)),
        "{label} {index}, one byte pushes"
    );
    let mut scanned = Vec::new();
    let result = lunary::scan(data, lunary::Validation::Compatible, |m| {
        scanned.push(m.to_owned());
        Ok(())
    });
    assert_eq!(first, (scanned, result), "{label} {index}, scan");
    assert_eq!(first, replay(data), "{label} {index}, replay");
    first
}
#[test]
fn every_split_prefix_and_one_bit_mutation() {
    let mut bytes = include_bytes!("data/mixed.itch").to_vec();
    let good = compare(&bytes, "original", 0);
    assert_eq!(good.1.as_ref().unwrap().messages, 23);
    let mut ends = vec![0];
    for msg in &good.0 {
        ends.push(ends.last().unwrap() + msg.frame_len());
    }
    assert_eq!(*ends.last().unwrap(), bytes.len());
    for i in 0..=bytes.len() {
        assert_eq!(streaming([&bytes[..i], &bytes[i..]]), good, "split {i}");
        let (prefix, result) = compare(&bytes[..i], "prefix", i);
        let complete = ends.partition_point(|&p| p <= i) - 1;
        assert_eq!(prefix, good.0[..complete]);
        if i == ends[complete] {
            assert_eq!(result.unwrap().bytes, i as u64);
        } else {
            let err = result.unwrap_err();
            assert_eq!(err.offset, ends[complete] as u64);
            assert!(err.error.is_truncated());
        }
    }
    println!(
        "{} splits and {} prefixes matched, including frame boundaries and EOF",
        bytes.len() + 1,
        bytes.len() + 1
    );
    let mut valid = 0;
    for i in 0..bytes.len() * 8 {
        bytes[i / 8] ^= 1 << (i % 8);
        let (_, result) = compare(&bytes, "bit", i);
        valid += usize::from(result.is_ok());
        bytes[i / 8] ^= 1 << (i % 8);
    }
    println!(
        "{} one-bit mutations matched: {valid} accepted, {} rejected",
        bytes.len() * 8,
        bytes.len() * 8 - valid
    );
    assert!(valid > 0 && valid < bytes.len() * 8);
}

#[test]
fn every_arrival_order_delivers_only_a_contiguous_prefix() {
    use lunary::moldudp64::Session;
    // Six differently sized data packets followed by the session end. Revisit
    // a packet only if the caller submits it again. No implicit buffering.
    let id = *b"0123456789";
    let fixture = include_bytes!("data/mixed.itch");
    let expected = streaming([fixture.as_slice()]).0;
    let mut input = fixture.as_slice();
    let mut packets = Vec::new();
    let mut next = 0;
    for count in [2u16, 1, 8, 5, 3, 4, u16::MAX] {
        let mut data = id.to_vec();
        data.extend_from_slice(&(1 + next as u64).to_be_bytes());
        data.extend_from_slice(&count.to_be_bytes());
        if count != u16::MAX {
            for _ in 0..count {
                let (frame, rest) = input.split_at(expected[next].frame_len());
                data.extend_from_slice(frame);
                input = rest;
                next += 1;
            }
        }
        packets.push((next, data));
    }
    assert!(input.is_empty());
    let mut permutations = 0;
    for mut order in 0..5040 {
        let mut remaining: Vec<_> = (0..packets.len()).collect();
        let mut session = Session::new(id, 1);
        let mut delivered = Vec::new();
        let mut wanted = 0;
        // First submit a permutation, then replay the original ordered
        // packets. Prefixes of each permutation model dropped suffixes.
        while !remaining.is_empty() {
            let radix = remaining.len();
            let i = remaining.remove(order % radix);
            order /= radix;
            let result = session.accept_with(&packets[i].1, |m| delivered.push(m.to_owned()));
            assert_eq!(result.is_ok(), i == wanted);
            if i == wanted {
                wanted += 1;
            }
            let n = if wanted == 0 {
                0
            } else {
                packets[wanted - 1].0
            };
            assert_eq!(delivered, expected[..n]);
            assert_eq!(session.next_sequence(), 1 + n as u64);
            assert_eq!(session.is_closed(), wanted == packets.len());
        }
        for (i, (_, packet)) in packets.iter().enumerate() {
            let result = session.accept_with(packet, |m| delivered.push(m.to_owned()));
            assert_eq!(result.is_ok(), i >= wanted || i == packets.len() - 1);
        }
        assert_eq!(delivered, expected);
        assert!(session.is_closed());
        assert_eq!(session.next_sequence(), 24);
        permutations += 1;
    }
    println!("{permutations} packet permutations and ordered retries matched");
}
