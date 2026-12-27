//! Session and sequence checks for [Nasdaq MoldUDP64] downstream UDP payloads.
//!
//! Pass one whole datagram per call, without Ethernet, IP or UDP headers.
//! Initialize the session and next message number from a trusted checkpoint.
//! The sequence counts messages, not packets. A gap can indicate loss or
//! reordering. Request the missing range, then retry the held packet.
//! No packets are queued or retransmitted here.
//!
//! [Nasdaq MoldUDP64]: https://nasdaqtrader.com/content/technicalsupport/specifications/dataproducts/moldudp64.pdf
use crate::{MessageRef, StreamError, frame};
use std::fmt;

const HEADER: usize = 20;

/// A packet accepted in sequence. The data slice contains complete, validated
/// length-prefixed ITCH frames. Use [Session::accept_with] for decoded messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum Packet<'a> {
    Data {
        first: u64,
        count: u16,
        frames: &'a [u8],
    },
    Heartbeat,
    End,
}

/// Errors leave the session, next sequence and closed state unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PacketError {
    ShortHeader {
        actual: usize,
    },
    WrongSession {
        received: [u8; 10],
    },
    ControlPayload,
    SequenceOverflow,
    /// Missing sequence range is expected..received, excluding received.
    Gap {
        expected: u64,
        received: u64,
    },
    /// Same sequence range as the most recent accepted data packet.
    /// This checks sequence numbers, not payload identity.
    Duplicate {
        first: u64,
        count: u16,
    },
    /// An older range or a stale control packet.
    OutOfOrder {
        expected: u64,
        received: u64,
    },
    /// Contains both previously accepted and new messages.
    Overlap {
        expected: u64,
        received: u64,
    },
    CountMismatch {
        declared: u16,
        actual: u64,
    },
    /// Offset is relative to the first length byte after the packet header.
    InvalidFrame(StreamError),
    Closed,
}

impl fmt::Display for PacketError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ShortHeader { actual } => {
                write!(f, "MoldUDP64 header needs {HEADER} bytes, got {actual}")
            }
            Self::WrongSession { received } => write!(f, "unexpected session {received:?}"),
            Self::ControlPayload => f.write_str("unexpected data after control header"),
            Self::SequenceOverflow => f.write_str("message sequence overflow"),
            Self::Gap { expected, received } => {
                write!(f, "missing messages {expected}..{received}")
            }
            Self::Duplicate { first, count } => {
                write!(f, "repeated range of {count} messages starting at {first}")
            }
            Self::OutOfOrder { expected, received } => {
                write!(f, "stale sequence {received}, expected {expected}")
            }
            Self::Overlap { expected, received } => write!(
                f,
                "packet starting at {received} overlaps sequence {expected}"
            ),
            Self::CountMismatch { declared, actual } => {
                write!(f, "expected {declared} messages, got {actual}")
            }
            Self::InvalidFrame(err) => write!(f, "invalid ITCH payload {err}"),
            Self::Closed => f.write_str("session has ended"),
        }
    }
}

impl std::error::Error for PacketError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        if let Self::InvalidFrame(err) = self {
            Some(err)
        } else {
            None
        }
    }
}

/// Tracks a single session. Create a new tracker to switch sessions explicitly.
#[derive(Debug, Clone)]
pub struct Session {
    id: [u8; 10],
    next: u64,
    last: Option<(u64, u16)>,
    closed: bool,
}

impl Session {
    pub const fn new(id: [u8; 10], next: u64) -> Self {
        Self {
            id,
            next,
            last: None,
            closed: false,
        }
    }

    pub const fn next_sequence(&self) -> u64 {
        self.next
    }
    pub const fn is_closed(&self) -> bool {
        self.closed
    }

    /// Validate the entire packet before advancing. Controls must announce the
    /// expected next number. Repeated matching end markers are idempotent.
    ///
    /// Acceptance advances the tracker even if the caller later drops the
    /// frames. Persist a recovery checkpoint only after processing them.
    pub fn accept<'a>(&mut self, packet: &'a [u8]) -> Result<Packet<'a>, PacketError> {
        self.inspect(packet, |_| {})
    }

    /// Decode once and deliver borrowed messages in order after the *entire*
    /// datagram passes validation. Errors deliver nothing. The tracker advances
    /// before callbacks run, so persist a checkpoint only after they complete.
    ///
    /// Up to 104 messages fit on the stack (a 1,472-byte UDP payload holds at
    /// most 103 minimum-size ITCH frames). Larger batches can spill to the heap.
    pub fn accept_with<'a>(
        &mut self,
        packet: &'a [u8],
        mut emit: impl FnMut(MessageRef<'a>),
    ) -> Result<Packet<'a>, PacketError> {
        let mut batch = [None; 104];
        let mut used = 0;
        let mut extra = Vec::new();
        let accepted = self.inspect(packet, |msg| {
            if used < batch.len() {
                batch[used] = Some(msg);
                used += 1;
            } else {
                extra.push(msg);
            }
        })?;
        for &msg in batch[..used].iter().flatten() {
            emit(msg);
        }
        for msg in extra {
            emit(msg);
        }
        Ok(accepted)
    }

    fn inspect<'a>(
        &mut self,
        packet: &'a [u8],
        mut stage: impl FnMut(MessageRef<'a>),
    ) -> Result<Packet<'a>, PacketError> {
        use PacketError::*;
        let (id, rest) = packet.split_first_chunk::<10>().ok_or(ShortHeader {
            actual: packet.len(),
        })?;
        let (seq, rest) = rest.split_first_chunk::<8>().ok_or(ShortHeader {
            actual: packet.len(),
        })?;
        let (count, frames) = rest.split_first_chunk::<2>().ok_or(ShortHeader {
            actual: packet.len(),
        })?;
        if id != &self.id {
            return Err(WrongSession { received: *id });
        }
        let first = u64::from_be_bytes(*seq);
        let count = u16::from_be_bytes(*count);
        let control = matches!(count, 0 | u16::MAX);
        if control && !frames.is_empty() {
            return Err(ControlPayload);
        }
        if self.closed && (count != u16::MAX || first != self.next) {
            return Err(Closed);
        }
        let expected = self.next;
        let end = if control {
            first
        } else {
            first
                .checked_add(u64::from(count))
                .ok_or(SequenceOverflow)?
        };
        if first > expected {
            return Err(Gap {
                expected,
                received: first,
            });
        }
        if first < expected {
            return Err(if self.last == Some((first, count)) {
                Duplicate { first, count }
            } else if end > expected {
                Overlap {
                    expected,
                    received: first,
                }
            } else {
                OutOfOrder {
                    expected,
                    received: first,
                }
            });
        }
        match count {
            0 => Ok(Packet::Heartbeat),
            u16::MAX => {
                self.closed = true;
                Ok(Packet::End)
            }
            _ => {
                // Each datagram is self-contained. Never carry a partial frame.
                let mut rest = frames;
                let mut actual = 0u64;
                while !rest.is_empty() {
                    let invalid = |error| {
                        InvalidFrame(StreamError {
                            offset: (frames.len() - rest.len()) as u64,
                            error,
                        })
                    };
                    let body = frame::first(rest).map_err(invalid)?;
                    let msg = MessageRef::decode_frame_body(body).map_err(invalid)?;
                    if actual < u64::from(count) {
                        stage(msg);
                    }
                    actual += 1;
                    rest = &rest[2 + body.len()..];
                }
                if actual != u64::from(count) {
                    return Err(CountMismatch {
                        declared: count,
                        actual,
                    });
                }
                self.next = end;
                self.last = Some((first, count));
                Ok(Packet::Data {
                    first,
                    count,
                    frames,
                })
            }
        }
    }
}
