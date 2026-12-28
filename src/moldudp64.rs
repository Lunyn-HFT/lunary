//! Session and sequence checks for [Nasdaq MoldUDP64] downstream UDP payloads.
//!
//! Pass one whole datagram per call, without Ethernet, IP or UDP headers.
//! Resume a trusted checkpoint with [Session::from_checkpoint].
//! The sequence counts messages, not packets. A gap can indicate loss or
//! reordering. Request the missing range, then retry the held packet.
//! No packets are queued or retransmitted here.
//!
//! [Nasdaq MoldUDP64]: https://nasdaqtrader.com/content/technicalsupport/specifications/dataproducts/moldudp64.pdf
use crate::{MessageRef, StreamError, Validation, frame};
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
#[non_exhaustive]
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

/// A packet failed validation or its consumer failed during delivery.
/// Only a consumer failure can have delivered a prefix of the packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeliveryError<E> {
    /// No callback ran.
    Packet(PacketError),
    /// The callback failed at this absolute message sequence number.
    Consumer { sequence: u64, error: E },
}

impl<E: fmt::Display> fmt::Display for DeliveryError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Packet(e) => e.fmt(f),
            Self::Consumer { sequence, error } => {
                write!(f, "consumer failed at sequence {sequence}: {error}")
            }
        }
    }
}

impl<E: std::error::Error + 'static> std::error::Error for DeliveryError<E> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Packet(e) => Some(e),
            Self::Consumer { error, .. } => Some(error),
        }
    }
}

/// State to persist with successfully delivered output. Save the fields together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Checkpoint {
    pub session_id: [u8; 10],
    pub next_sequence: u64,
    pub validation: Validation,
    pub closed: bool,
    /// First sequence and count of the last data packet, for duplicate detection.
    pub last_data: Option<(u64, u16)>,
}

/// Tracks a single session. Create a new tracker to switch sessions explicitly.
#[derive(Debug, Clone)]
pub struct Session {
    policy: Validation,
    id: [u8; 10],
    next: u64,
    last: Option<(u64, u16)>,
    closed: bool,
}

impl Session {
    /// Start an open session with compatible validation. Use [Self::from_checkpoint]
    /// to resume a previously saved session.
    pub const fn new(id: [u8; 10], next: u64) -> Self {
        Self {
            policy: Validation::Compatible,
            id,
            next,
            last: None,
            closed: false,
        }
    }

    /// Choose field rules when initializing a session.
    #[must_use]
    pub const fn with_validation(mut self, policy: Validation) -> Self {
        self.policy = policy;
        self
    }

    /// Snapshot the session after processing succeeds, including an end marker.
    pub const fn checkpoint(&self) -> Checkpoint {
        Checkpoint {
            session_id: self.id,
            next_sequence: self.next,
            validation: self.policy,
            closed: self.closed,
            last_data: self.last,
        }
    }

    /// Resume a trusted, unmodified snapshot from [Self::checkpoint].
    pub const fn from_checkpoint(saved: Checkpoint) -> Self {
        Self {
            id: saved.session_id,
            next: saved.next_sequence,
            policy: saved.validation,
            closed: saved.closed,
            last: saved.last_data,
        }
    }

    /// Session identifier, including any padding.
    pub const fn session_id(&self) -> [u8; 10] {
        self.id
    }

    /// Encode a MoldUDP64 retransmission request up to (excluding) the
    /// sequence observed beyond a gap. Returns None for a closed session
    /// or an empty range. A request is capped at 65,534 data messages.
    ///
    /// Send the request to the configured re-request server. Validate its
    /// response through this session and call this again with the same
    /// upper bound until caught up. A response may contain only a prefix.
    /// The caller controls network I/O, retry limits and the held datagram.
    pub fn request_until(&self, received: u64) -> Option<[u8; 20]> {
        if self.closed || received <= self.next {
            return None;
        }
        let count = (received - self.next).min(u64::from(u16::MAX - 1)) as u16;
        let mut request = [0; HEADER];
        request[..10].copy_from_slice(&self.id);
        request[10..18].copy_from_slice(&self.next.to_be_bytes());
        request[18..].copy_from_slice(&count.to_be_bytes());
        Some(request)
    }

    /// First message sequence not yet accepted.
    pub const fn next_sequence(&self) -> u64 {
        self.next
    }
    /// True after accepting a matching end-of-session marker.
    pub const fn is_closed(&self) -> bool {
        self.closed
    }

    /// Validate the entire packet before advancing. Controls must announce the
    /// expected next number. Repeated matching end markers are idempotent.
    ///
    /// Acceptance advances the tracker even if the caller later drops the
    /// frames. Persist a recovery checkpoint only after processing them.
    pub fn accept<'a>(&mut self, packet: &'a [u8]) -> Result<Packet<'a>, PacketError> {
        let accepted = self.inspect(packet, |_| {})?;
        self.commit(accepted);
        Ok(accepted)
    }

    /// Decode once and deliver borrowed messages in order after the *entire*
    /// datagram passes validation. Packet errors deliver nothing.
    /// The tracker advances after all callbacks return successfully.
    ///
    /// Up to 104 messages fit on the stack (a 1,472-byte UDP payload holds at
    /// most 103 minimum-size ITCH frames). Larger batches can spill to the heap.
    pub fn accept_with<'a>(
        &mut self,
        packet: &'a [u8],
        mut emit: impl FnMut(MessageRef<'a>),
    ) -> Result<Packet<'a>, PacketError> {
        match self.try_accept_with(packet, |_, msg| {
            emit(msg);
            Ok::<_, std::convert::Infallible>(())
        }) {
            Ok(p) => Ok(p),
            Err(DeliveryError::Packet(e)) => Err(e),
            Err(DeliveryError::Consumer { error, .. }) => match error {},
        }
    }

    /// Deliver each message with its absolute sequence. The entire packet is
    /// validated once before the first callback. Only commit the new session
    /// cursor after every callback succeeds, including on a retransmission.
    ///
    /// A callback error or unwind leaves this tracker unchanged. Side effects
    /// from earlier callbacks are **not** rolled back. Use idempotent writes
    /// keyed by session and sequence, or commit a batch and checkpoint together.
    pub fn try_accept_with<'a, E>(
        &mut self,
        packet: &'a [u8],
        mut emit: impl FnMut(u64, MessageRef<'a>) -> Result<(), E>,
    ) -> Result<Packet<'a>, DeliveryError<E>> {
        let mut batch = [None; 104];
        let mut used = 0;
        let mut extra = Vec::new();
        let accepted = self
            .inspect(packet, |msg| {
                if used < batch.len() {
                    batch[used] = Some(msg);
                    used += 1;
                } else {
                    extra.push(msg);
                }
            })
            .map_err(DeliveryError::Packet)?;
        // inspect checked the exclusive end for overflow before any delivery.
        let mut sequence = self.next;
        let mut deliver = |msg| {
            emit(sequence, msg).map_err(|error| DeliveryError::Consumer { sequence, error })?;
            sequence += 1;
            Ok(())
        };
        for &msg in batch[..used].iter().flatten() {
            deliver(msg)?;
        }
        for msg in extra {
            deliver(msg)?;
        }
        self.commit(accepted);
        Ok(accepted)
    }

    fn commit(&mut self, accepted: Packet<'_>) {
        match accepted {
            Packet::Data { first, count, .. } => {
                self.next = first + u64::from(count);
                self.last = Some((first, count));
            }
            Packet::End => self.closed = true,
            Packet::Heartbeat => {}
        }
    }

    fn inspect<'a>(
        &self,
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
            u16::MAX => Ok(Packet::End),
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
                    let msg = MessageRef::decode_frame_body(body, self.policy).map_err(invalid)?;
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
                Ok(Packet::Data {
                    first,
                    count,
                    frames,
                })
            }
        }
    }
}
