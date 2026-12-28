//! Incremental decoding and bounded file replay share one state machine.
use crate::{MessageRef, ParseError, Result, Validation, frame, messages::MAX_FRAME};
use std::fmt;

/// The offset is the start of the failing frame (first length byte).
/// For a reader error it is the number of bytes received before that error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamError {
    pub offset: u64,
    pub error: ParseError,
}

impl fmt::Display for StreamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "at byte {}: {}", self.offset, self.error)
    }
}

impl std::error::Error for StreamError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.error)
    }
}

pub type StreamResult<T> = std::result::Result<T, StreamError>;

#[derive(Debug, Default, Copy, Clone, PartialEq, Eq)]
/// Cumulative successfully delivered input, including frame length prefixes.
pub struct Progress {
    pub messages: u64,
    /// Bytes in complete frames successfully delivered to the callback.
    pub bytes: u64,
}

/// Borrow contiguous frames directly and keep only the unfinished frame.
/// Call [finish](Self::finish) at EOF. A failed or panicked callback or parse is terminal.
#[must_use = "call finish at EOF to detect an incomplete frame"]
pub struct LowLatency {
    policy: Validation,
    scratch: [u8; MAX_FRAME],
    used: usize,
    progress: Progress,
    failure: Option<StreamError>,
}

impl Default for LowLatency {
    fn default() -> Self {
        Self::new()
    }
}

struct PoisonOnUnwind<'a> {
    parser: &'a mut LowLatency,
    armed: bool,
}

impl Drop for PoisonOnUnwind<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.parser.used = 0;
            self.parser.failure = Some(StreamError {
                offset: self.parser.progress.bytes,
                error: ParseError::StateError {
                    reason: "callback panicked",
                },
            });
        }
    }
}

impl LowLatency {
    pub const fn new() -> Self {
        Self::with_validation(Validation::Compatible)
    }

    /// Fix the field policy for the lifetime of this stream.
    pub const fn with_validation(policy: Validation) -> Self {
        Self {
            policy,
            scratch: [0; MAX_FRAME],
            used: 0,
            progress: Progress {
                messages: 0,
                bytes: 0,
            },
            failure: None,
        }
    }

    /// Successfully delivered complete frames, excluding any pending fragment.
    pub fn progress(&self) -> Progress {
        self.progress
    }

    /// Number of bytes retained for the unfinished frame.
    pub fn pending_bytes(&self) -> usize {
        self.used
    }

    /// Deliver each validated frame synchronously. Return an error from the
    /// callback to stop. Use `MessageRef::to_owned` to retain an individual record.
    #[inline]
    pub fn push(
        &mut self,
        data: &[u8],
        mut emit: impl FnMut(MessageRef<'_>) -> Result<()>,
    ) -> StreamResult<()> {
        if let Some(err) = &self.failure {
            return Err(err.clone());
        }
        // After the type byte, no further check or callback is due until
        // the entire body arrives. Buffer a short continuation directly.
        if self.used >= 3 && data.len() < usize::from(self.scratch[1]) + 2 - self.used {
            self.scratch[self.used..self.used + data.len()].copy_from_slice(data);
            self.used += data.len();
            return Ok(());
        }
        let mut guard = PoisonOnUnwind {
            parser: self,
            armed: true,
        };
        let result = guard.parser.consume(data, &mut emit);
        guard.armed = false;
        drop(guard);
        result.map_err(|error| {
            self.used = 0;
            let err = StreamError {
                offset: self.progress.bytes,
                error,
            };
            self.failure = Some(err.clone());
            err
        })
    }

    fn consume(
        &mut self,
        mut data: &[u8],
        emit: &mut impl FnMut(MessageRef<'_>) -> Result<()>,
    ) -> Result<()> {
        while !data.is_empty() {
            let input = if self.used == 0 {
                data
            } else {
                // Complete the prefix first, then copy at most the missing body.
                let end = if self.used < 2 {
                    2
                } else {
                    frame::size(&self.scratch[..self.used])?
                };
                let take = (end - self.used).min(data.len());
                self.scratch[self.used..self.used + take].copy_from_slice(&data[..take]);
                self.used += take;
                data = &data[take..];
                &self.scratch[..self.used]
            };
            let body = match frame::first(input) {
                Ok(body) => body,
                Err(ParseError::TruncatedMessage { .. }) => {
                    if self.used == 0 {
                        self.scratch[..data.len()].copy_from_slice(data);
                        self.used = data.len();
                        break;
                    }
                    continue;
                }
                Err(e) => return Err(e),
            };
            let len = body.len() + 2;
            let bytes =
                self.progress
                    .bytes
                    .checked_add(len as u64)
                    .ok_or(ParseError::StateError {
                        reason: "stream offset overflow",
                    })?;
            emit(MessageRef::decode_frame_body(body, self.policy)?)?;
            self.progress.bytes = bytes;
            self.progress.messages += 1;
            if self.used == 0 {
                data = &data[len..];
            } else {
                self.used = 0;
            }
        }
        Ok(())
    }

    /// Check the last fragment even if the last push delivered records.
    pub fn finish(self) -> StreamResult<Progress> {
        if let Some(err) = self.failure {
            return Err(err);
        }
        if self.used != 0 {
            frame::first(&self.scratch[..self.used]).map_err(|error| StreamError {
                offset: self.progress.bytes,
                error,
            })?;
        }
        Ok(self.progress)
    }
}
