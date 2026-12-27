//! Two-byte big-endian length followed by the ITCH body, starting at its type.
use crate::{ParseError, Result, expected_length, messages::possible_length};

#[inline]
pub(crate) fn check_length(kind: u8, declared: usize) -> Result<()> {
    let expected = expected_length(kind).ok_or(ParseError::InvalidMessageType(kind))?;
    if expected != declared {
        return Err(ParseError::LengthMismatch {
            msg_type: kind,
            declared,
            expected,
        });
    }
    Ok(())
}

/// Use only the earliest decisive bytes, even if later bytes are already here.
/// Otherwise the error would depend on where the caller split the stream.
#[inline]
pub(crate) fn size(data: &[u8]) -> Result<usize> {
    if data.first().is_some_and(|&b| b != 0) {
        return Err(ParseError::InvalidHeader {
            reason: "nonzero high byte of ITCH length",
        });
    }
    let prefix = data.first_chunk().ok_or(ParseError::TruncatedMessage {
        expected: 2,
        actual: data.len(),
    })?;
    let n = usize::from(u16::from_be_bytes(*prefix));
    if !possible_length(n) {
        return Err(ParseError::InvalidLength { declared: n });
    }
    if let Some(&kind) = data.get(2) {
        check_length(kind, n)?;
    }
    Ok(n + 2)
}

#[inline]
pub(crate) fn first(data: &[u8]) -> Result<&[u8]> {
    // An exact type/length match also proves that this length is possible.
    // Leave incomplete frames and first-error precedence to size().
    if let [0, len, kind, ..] = data {
        let n = usize::from(*len);
        if expected_length(*kind) == Some(n) && data.len() >= n + 2 {
            return Ok(&data[2..n + 2]);
        }
    }
    first_slow(data)
}

#[cold]
fn first_slow(data: &[u8]) -> Result<&[u8]> {
    let expected = size(data)?;
    data.get(2..expected).ok_or(ParseError::TruncatedMessage {
        expected,
        actual: data.len(),
    })
}
