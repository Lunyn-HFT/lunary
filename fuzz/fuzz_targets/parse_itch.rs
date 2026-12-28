#![no_main]

#[path = "../../src/bench/wire.rs"]
mod wire;

use libfuzzer_sys::fuzz_target;
use lunary::{LowLatency, Message, MessageRef, ParseError, Progress, Replay, StreamResult};
use std::io::{self, Read};

struct FragmentReader<'a> {
    data: &'a [u8],
    step: usize,
    interrupt_every: usize,
    calls: usize,
}

impl Read for FragmentReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.calls += 1;
        if self.interrupt_every != 0 && self.calls.is_multiple_of(self.interrupt_every) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "fuzz retry"));
        }
        let n = self.data.len().min(buf.len()).min(self.step);
        buf[..n].copy_from_slice(&self.data[..n]);
        self.data = &self.data[n..];
        Ok(n)
    }
}

fn parse_low_latency(
    data: &[u8],
    chunk: usize,
    stop_at: Option<usize>,
) -> (Vec<Message>, StreamResult<Progress>) {
    let mut parser = LowLatency::new();
    let mut records = Vec::new();
    let result = if data.is_empty() {
        parser.push(data, |_| Ok(())).and_then(|()| parser.finish())
    } else {
        data.chunks(chunk)
            .try_for_each(|part| {
                parser.push(part, |m| {
                    if stop_at == Some(records.len()) {
                        return Err(ParseError::InvalidArgument("fuzz cancel".into()));
                    }
                    records.push(m.to_owned());
                    Ok(())
                })
            })
            .and_then(|()| parser.finish())
    };
    (records, result)
}

fuzz_target!(|raw: &[u8]| {
    let (&selector, data) = raw.split_first().unwrap_or((&0, &[]));
    let chunk_a = 1 + usize::from(selector & 0x3F);
    let chunk_b = 1 + data.len() % 53;

    // 1. LowLatency must be invariant across contiguous and fragmented delivery.
    let (records, result) = parse_low_latency(data, data.len().max(1), None);
    assert_eq!(
        parse_low_latency(data, 1, None),
        (records.clone(), result.clone())
    );
    assert_eq!(
        parse_low_latency(data, chunk_a, None),
        (records.clone(), result.clone())
    );
    assert_eq!(
        parse_low_latency(data, chunk_b, None),
        (records.clone(), result.clone())
    );

    let mut scanned = Vec::new();
    let scan_result = lunary::scan(data, lunary::Validation::Compatible, |m| {
        scanned.push(m.to_owned());
        Ok(())
    });
    assert_eq!(scanned, records);
    assert_eq!(scan_result, result);

    // 2. Check every delivered body, including the prefix before an error.
    // Keep field validation separate from the fused streaming decoder here.
    let mut off = 0;
    for expected in &records {
        let len = u16::from_be_bytes([data[off], data[off + 1]]) as usize;
        let body = &data[off + 2..off + 2 + len];
        let raw = MessageRef::decode_raw(body).unwrap();
        raw.validate().unwrap();
        assert_eq!(MessageRef::decode(body).unwrap(), raw);
        assert_eq!(&raw.to_owned(), expected);
        assert!(wire::mismatch(expected, body).is_none());
        assert_eq!(expected.frame_len(), len + 2);
        off += len + 2;
    }
    match &result {
        Ok(progress) => {
            assert_eq!(progress.messages, records.len() as u64);
            assert_eq!(progress.bytes, off as u64);
            assert_eq!(off, data.len());
        }
        Err(err) => {
            assert_eq!(err.offset, off as u64);
            // A complete, correctly framed body must fail the same field check.
            if let [0, len, kind, ..] = &data[off..] {
                let len = usize::from(*len);
                if lunary::expected_length(*kind) == Some(len)
                    && let Some(body) = data.get(off + 2..off + 2 + len)
                {
                    let raw = MessageRef::decode_raw(body).unwrap();
                    assert!(wire::mismatch(&raw.to_owned(), body).is_none());
                    assert_eq!(raw.validate().unwrap_err(), err.error);
                    assert_eq!(MessageRef::decode(body).unwrap_err(), err.error);
                }
            }
        }
    }

    // 3. Differential check against Replay (arbitrary workers, short reads, EINTR).
    let workers = 1 + usize::from((selector >> 6) % 3);
    let reader = FragmentReader {
        data,
        step: chunk_a,
        interrupt_every: if selector & 1 == 0 { 0 } else { 5 },
        calls: 0,
    };
    let mut replayed = Vec::new();
    let replay_res = Replay::new(workers).unwrap().run(reader, |m| {
        replayed.push(m);
        Ok(())
    });
    assert_eq!((replayed, replay_res), (records.clone(), result.clone()));

    // 4. Differential early callback cancellation when at least one record exists.
    if !records.is_empty() {
        let stop_at = usize::from(selector) % records.len();
        let ll_cancel = parse_low_latency(data, chunk_a, Some(stop_at));
        let mut rp_records = Vec::new();
        let rp_cancel = Replay::new(workers).unwrap().run(data, |m| {
            if rp_records.len() == stop_at {
                return Err(ParseError::InvalidArgument("fuzz cancel".into()));
            }
            rp_records.push(m);
            Ok(())
        });
        assert_eq!((rp_records, rp_cancel), ll_cancel);
    }
});
