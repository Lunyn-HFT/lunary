//! Incremental and complete-slice decoding of length-prefixed frames.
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

/// An error while reading, validating or delivering a frame.
///
/// Parser and consumer errors report the first length byte of the failing frame.
/// A reader error from [`try_read`] reports the number of bytes received, which
/// can fall inside a frame. Resume from the last committed frame boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TryStreamError<E> {
    Stream(StreamError),
    Consumer { offset: u64, error: E },
}

impl<E> From<StreamError> for TryStreamError<E> {
    fn from(error: StreamError) -> Self {
        Self::Stream(error)
    }
}

impl<E: fmt::Display> fmt::Display for TryStreamError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stream(e) => e.fmt(f),
            Self::Consumer { offset, error } => {
                write!(f, "consumer failed at byte {offset}: {error}")
            }
        }
    }
}

impl<E: std::error::Error + 'static> std::error::Error for TryStreamError<E> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Stream(e) => Some(e),
            Self::Consumer { error, .. } => Some(error),
        }
    }
}

// Keep E local to one call. The existing parser supplies the offset and
// remembers the terminal failure without having to clone or store E.
struct ConsumerFailure<E>(Option<E>);

impl<E> ConsumerFailure<E> {
    fn capture(&mut self, result: std::result::Result<(), E>) -> Result<()> {
        result.map_err(|error| {
            self.0 = Some(error);
            ParseError::StateError {
                reason: "consumer failed",
            }
        })
    }

    fn resolve(self, failure: StreamError) -> TryStreamError<E> {
        match self.0 {
            Some(error) => TryStreamError::Consumer {
                offset: failure.offset,
                error,
            },
            None => TryStreamError::Stream(failure),
        }
    }
}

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

    /// Like [Self::push], but return the original consumer error with its offset.
    /// On failure the stream stops. Subsequent calls and [Self::finish] report
    /// a terminal state error for a failed consumer, without replaying it.
    pub fn try_push<E>(
        &mut self,
        data: &[u8],
        mut emit: impl FnMut(MessageRef<'_>) -> std::result::Result<(), E>,
    ) -> std::result::Result<(), TryStreamError<E>> {
        let mut failure = ConsumerFailure(None);
        self.push(data, |record| failure.capture(emit(record)))
            .map_err(|error| failure.resolve(error))
    }

    fn consume(
        &mut self,
        mut data: &[u8],
        emit: &mut impl FnMut(MessageRef<'_>) -> Result<()>,
    ) -> Result<()> {
        while !data.is_empty() {
            let body = if self.used == 0 {
                match frame::split_for_decode(data) {
                    Ok((body, rest)) => {
                        data = rest;
                        body
                    }
                    Err(ParseError::TruncatedMessage { .. }) => {
                        self.scratch[..data.len()].copy_from_slice(data);
                        self.used = data.len();
                        break;
                    }
                    Err(error) => return Err(error),
                }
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
                let input = &self.scratch[..self.used];
                match frame::first(input) {
                    Ok(body) => {
                        self.used = 0;
                        body
                    }
                    Err(ParseError::TruncatedMessage { .. }) => continue,
                    Err(error) => return Err(error),
                }
            };
            let len = body.len() + 2;
            let Some(bytes) = self.progress.bytes.checked_add(len as u64) else {
                // Preserve prefix errors even at the stream offset limit.
                frame::check_prefix(body.len(), body.first().copied())?;
                return Err(ParseError::StateError {
                    reason: "stream offset overflow",
                });
            };
            emit(MessageRef::decode_frame_body(body, self.policy)?)?;
            self.progress.bytes = bytes;
            self.progress.messages += 1;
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

/// Validate and deliver all frames in a complete slice in order.
/// Each record borrows from the input and can be retained while the input lives.
/// On error, the offset points to the first byte of the failing frame.
/// A partial final frame is an error. For fragmented input use [LowLatency].
///
/// ```
/// use lunary::{scan, Validation};
/// let frame = b"\x00\x0cS\x00\x00\x00\x01\x00\x00\x00\x00\x00\x01O";
/// let mut records = Vec::new();
/// let progress = scan(frame, Validation::Current, |record| {
///     records.push(record);
///     Ok(())
/// })?;
/// assert_eq!(progress.messages, 1);
/// assert_eq!(records[0].timestamp(), 1);
/// # Ok::<(), lunary::StreamError>(())
/// ```
pub fn scan<'a>(
    mut input: &'a [u8],
    policy: Validation,
    mut emit: impl FnMut(MessageRef<'a>) -> Result<()>,
) -> StreamResult<Progress> {
    let total = input.len();
    let mut messages = 0;
    while !input.is_empty() {
        let offset = (total - input.len()) as u64;
        let (body, rest) =
            frame::split_for_decode(input).map_err(|error| StreamError { offset, error })?;
        MessageRef::decode_frame_body(body, policy)
            .and_then(&mut emit)
            .map_err(|error| StreamError { offset, error })?;
        input = rest;
        messages += 1;
    }
    Ok(Progress {
        messages,
        bytes: total as u64,
    })
}

/// Like [scan], but preserve the consumer's error type. The first failure
/// stops delivery. Earlier successful callbacks are not rolled back.
pub fn try_scan<'a, E>(
    input: &'a [u8],
    policy: Validation,
    mut emit: impl FnMut(MessageRef<'a>) -> std::result::Result<(), E>,
) -> std::result::Result<Progress, TryStreamError<E>> {
    let mut failure = ConsumerFailure(None);
    scan(input, policy, |record| failure.capture(emit(record)))
        .map_err(|error| failure.resolve(error))
}

/// Decode uncompressed, length-prefixed frames from a blocking reader through EOF.
///
/// Uses one 64 KiB buffer, retries interrupted reads and calls [LowLatency::finish]
/// on EOF. Empty input succeeds with zero records. A missing whole frame cannot
/// be detected from framing alone. Use [LowLatency] for caller-managed chunks.
///
/// A reader failure reports bytes received. A parser or consumer error reports
/// the failing frame's start. Earlier callbacks may have succeeded and the
/// reader may be ahead. Resume from the last committed frame boundary.
///
/// ```
/// use lunary::{Validation, try_read};
/// let data = b"\0\x0cS\0\0\0\x01\0\0\0\0\0\x01O";
/// let mut tags = Vec::new();
/// let progress = try_read(&data[..], Validation::default(), |record| {
///     tags.push(record.msg_type());
///     Ok::<_, std::io::Error>(())
/// })?;
/// assert_eq!(tags, b"S");
/// assert_eq!(progress.bytes, 14);
/// # Ok::<(), lunary::TryStreamError<std::io::Error>>(())
/// ```
pub fn try_read<E>(
    mut input: impl std::io::Read,
    policy: Validation,
    mut emit: impl FnMut(MessageRef<'_>) -> std::result::Result<(), E>,
) -> std::result::Result<Progress, TryStreamError<E>> {
    let mut parser = LowLatency::with_validation(policy);
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let offset = parser
            .progress()
            .bytes
            .saturating_add(parser.pending_bytes() as u64);
        let n = crate::read_at::read_at(&mut input, &mut buffer, offset)?;
        if n == 0 {
            return Ok(parser.finish()?);
        }
        parser.try_push(&buffer[..n], &mut emit)?;
    }
}
