//! The library and the two CLI block readers share the same I/O error policy.
use super::{StreamError, StreamResult};
use std::io::{self, Read};

pub(super) fn read_at(source: &mut impl Read, buf: &mut [u8], offset: u64) -> StreamResult<usize> {
    loop {
        let error = match source.read(buf) {
            Ok(n) if n <= buf.len() => return Ok(n),
            Ok(_) => io::Error::new(
                io::ErrorKind::InvalidData,
                "reader returned more bytes than requested",
            ),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => e,
        };
        return Err(StreamError {
            offset,
            error: error.into(),
        });
    }
}
