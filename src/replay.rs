use crate::{
    Message, ParseError, Progress, Result, StreamError, StreamResult,
    concurrent::{Batch, MAX_WORKERS, Pool, Slot},
    frame,
    messages::MAX_FRAME,
};
use std::io::{self, Read};

const BLOCK: usize = 64 * 1024;

/// Replay finite input in order. The callback runs on the calling thread.
///
/// Replay can read two 64 KiB blocks per worker before the first callback
/// (384 KiB with three workers). A shorter stream may wait for EOF. Use
/// [`crate::LowLatency`] if a producer waits for callbacks before sending more.
///
/// Each worker has up to two reusable slots. Each slot reserves 64 KiB plus
/// 52 bytes for input and space for 4,684 owned [`Message`] values. With
/// 80-byte messages, this is about 0.84 MiB per worker excluding thread
/// stacks and queue overhead.
#[derive(Debug, Clone, Copy)]
pub struct Replay {
    policy: crate::Validation,
    workers: usize,
}

impl Default for Replay {
    fn default() -> Self {
        Self {
            policy: crate::Validation::Compatible,
            workers: std::thread::available_parallelism()
                .map_or(1, usize::from)
                .min(3),
        }
    }
}

impl Replay {
    /// Use one to 32 worker threads. The calling thread performs ordered delivery.
    pub fn new(workers: usize) -> Result<Self> {
        if !(1..=MAX_WORKERS).contains(&workers) {
            return Err(ParseError::InvalidArgument(format!(
                "expected 1..={MAX_WORKERS} workers"
            )));
        }
        Ok(Self {
            workers,
            policy: crate::Validation::Compatible,
        })
    }

    /// Set the policy for every worker before starting replay.
    #[must_use]
    pub const fn with_validation(mut self, policy: crate::Validation) -> Self {
        self.policy = policy;
        self
    }

    /// A callback error stops delivery. Reads may be ahead by the fixed window.
    /// Every return, including failure or callback panic, closes the work queue and joins workers.
    pub fn run(
        self,
        mut reader: impl Read,
        mut emit: impl FnMut(Message) -> Result<()>,
    ) -> StreamResult<Progress> {
        let width = self.workers * 2;
        let mut progress = Progress::default();
        let mut pool =
            Pool::new(self.workers, width).map_err(|error| StreamError { offset: 0, error })?;
        let mut tail = [0; MAX_FRAME];
        let mut used = 0;
        let mut eof = false;
        let mut failure = None;
        let mut free = Vec::new();
        while !eof || pool.outstanding() != 0 {
            if eof || pool.outstanding() == width {
                let mut slot = pool.receive().map_err(|error| StreamError {
                    offset: progress.bytes,
                    error,
                })?;
                let start = progress.bytes;
                for msg in slot.batch.messages.drain(..) {
                    let len = msg.frame_len();
                    let offset = progress.bytes;
                    let bytes = offset
                        .checked_add(len as u64)
                        .ok_or_else(|| overflow(offset))?;
                    emit(msg).map_err(|error| StreamError { offset, error })?;
                    progress.bytes = bytes;
                    progress.messages += 1;
                }
                if let Some(mut e) = slot.batch.error {
                    e.offset += start;
                    return Err(e);
                }
                free.push(slot);
                continue;
            }

            let mut slot = free.pop().unwrap_or_else(|| Slot {
                policy: self.policy,
                input: vec![0; BLOCK + MAX_FRAME],
                len: 0,
                batch: Batch {
                    messages: Vec::with_capacity((BLOCK + MAX_FRAME) / 14),
                    error: None,
                },
            });
            let input = &mut slot.input;
            input[..used].copy_from_slice(&tail[..used]);
            let mut filled = used;
            let mut end = 0;
            // Accumulate short reads into one bounded block while checking
            // framing incrementally so invalid headers fail on the first bad read.
            while filled < BLOCK {
                let buf = &mut input[filled..used + BLOCK];
                match reader.read(buf) {
                    // A buggy Read implementation must never let unused slot bytes
                    // reach the decoder. Drain earlier frames before reporting I/O.
                    Ok(n) if n > buf.len() => {
                        failure = Some(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "reader returned more bytes than requested",
                        ));
                        eof = true;
                        break;
                    }
                    Ok(0) => {
                        eof = true;
                        break;
                    }
                    Ok(n) => {
                        filled += n;
                        while end < filled {
                            match frame::first(&input[end..filled]) {
                                Ok(body) => end += body.len() + 2,
                                Err(ParseError::TruncatedMessage { .. }) => break,
                                Err(_) => {
                                    eof = true;
                                    end = filled;
                                    break;
                                }
                            }
                        }
                        if eof {
                            break;
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => {
                        failure = Some(e);
                        eof = true;
                        break;
                    }
                }
            }
            if filled == 0 {
                free.push(slot);
                continue;
            }
            // The splitter never reports a later error ahead of a worker.
            // Put a clean-EOF partial fragment in the last job; on reader
            // failure, keep any trailing partial fragment for the I/O offset.
            if eof && failure.is_none() && end < filled {
                end = filled;
            }
            used = filled - end;
            tail[..used].copy_from_slice(&input[end..filled]);
            slot.len = end;
            if end == 0 {
                free.push(slot);
            } else {
                pool.enqueue(slot).map_err(|error| StreamError {
                    offset: progress.bytes,
                    error,
                })?;
            }
        }
        pool.join().map_err(|error| StreamError {
            offset: progress.bytes,
            error,
        })?;
        if let Some(e) = failure {
            return Err(StreamError {
                offset: progress
                    .bytes
                    .checked_add(used as u64)
                    .ok_or_else(|| overflow(progress.bytes))?,
                error: e.into(),
            });
        }
        Ok(progress)
    }
}

fn overflow(offset: u64) -> StreamError {
    StreamError {
        offset,
        error: ParseError::StateError {
            reason: "stream offset overflow",
        },
    }
}

/// Replay using up to three workers. See [`Replay::run`].
pub fn replay(
    reader: impl Read,
    emit: impl FnMut(Message) -> Result<()>,
) -> StreamResult<Progress> {
    Replay::default().run(reader, emit)
}
