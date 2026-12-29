//! Shared by itch-bench and the benchmark examples.
#![allow(dead_code)]

#[path = "wire.rs"]
pub(super) mod wire;

use lunary::{
    LowLatency, Message, MessageRef, ParseError, Progress, StreamError, StreamResult, Validation,
};
use std::fs::{self, File, Metadata};
use std::io::{self, Read};
use std::path::Path;
use std::time::SystemTime;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FileIdentity {
    pub size: u64,
    pub modified: Option<SystemTime>,
    #[cfg(unix)]
    pub dev_ino: (u64, u64),
}

impl FileIdentity {
    pub fn from_metadata(meta: &Metadata) -> Self {
        #[cfg(unix)]
        let dev_ino = {
            use std::os::unix::fs::MetadataExt;
            (meta.dev(), meta.ino())
        };
        Self {
            size: meta.len(),
            modified: meta.modified().ok(),
            #[cfg(unix)]
            dev_ino,
        }
    }
}

pub struct HashingReader<R> {
    pub inner: R,
    pub hash: u64,
}

impl<R> HashingReader<R> {
    pub fn new(inner: R) -> Self {
        Self {
            inner,
            hash: 0xcbf2_9ce4_8422_2325,
        }
    }
}

impl<R: Read> Read for HashingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        for &b in &buf[..n] {
            self.hash ^= u64::from(b);
            self.hash = self.hash.wrapping_mul(0x0000_0100_0000_01B3);
        }
        Ok(n)
    }
}

pub fn open_regular(path: &Path) -> Result<(File, FileIdentity), String> {
    // Check file type before opening so Unix FIFOs/devices cannot block open(2).
    let pre = fs::metadata(path).map_err(|e| e.to_string())?;
    if !pre.is_file() {
        return Err("input path must be a regular file".into());
    }
    let file = File::open(path).map_err(|e| e.to_string())?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("input path must be a regular file".into());
    }
    Ok((file, FileIdentity::from_metadata(&meta)))
}

pub fn digest_raw(file: File, len: u64) -> Result<u64, String> {
    let mut reader = HashingReader::new(file.take(len));
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
    }
    Ok(reader.hash)
}

pub fn compare_next(mut expected: impl Read, actual: Message) -> lunary::Result<()> {
    let mut prefix = [0; 2];
    expected.read_exact(&mut prefix)?;
    let mut buf = [0; 50];
    let body =
        buf.get_mut(..u16::from_be_bytes(prefix) as usize)
            .ok_or(ParseError::StateError {
                reason: "invalid reference length",
            })?;
    expected.read_exact(body)?;
    if MessageRef::decode(body)?.to_owned() != actual || wire::mismatch(&actual, body).is_some() {
        return Err(ParseError::StateError {
            reason: "content or order differs",
        });
    }
    Ok(())
}

fn read_at(source: &mut impl Read, buf: &mut [u8], offset: u64) -> StreamResult<usize> {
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

pub fn decode(
    source: impl Read,
    emit: impl FnMut(Message) -> lunary::Result<()>,
) -> StreamResult<Progress> {
    decode_with(source, Validation::Compatible, emit)
}

pub fn decode_with(
    mut source: impl Read,
    policy: Validation,
    mut emit: impl FnMut(Message) -> lunary::Result<()>,
) -> StreamResult<Progress> {
    let mut parser = LowLatency::with_validation(policy);
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let offset = parser
            .progress()
            .bytes
            .saturating_add(parser.pending_bytes() as u64);
        let n = read_at(&mut source, &mut buffer, offset)?;
        if n == 0 {
            return parser.finish();
        }
        parser.push(&buffer[..n], |m| emit(m.to_owned()))?;
    }
}

/// Run the slice decoder with bounded memory. Only an incomplete final frame
/// can span reads. All offsets returned to the caller are file-relative.
pub fn scan_blocks(
    source: impl Read,
    emit: impl FnMut(Message) -> lunary::Result<()>,
) -> StreamResult<Progress> {
    scan_blocks_with(source, Validation::Compatible, emit)
}

pub fn scan_blocks_with(
    mut source: impl Read,
    policy: Validation,
    mut emit: impl FnMut(Message) -> lunary::Result<()>,
) -> StreamResult<Progress> {
    let mut buf = vec![0; 64 * 1024];
    let mut done = Progress::default();
    let mut pending = 0;
    loop {
        let n = read_at(
            &mut source,
            &mut buf[pending..],
            done.bytes + pending as u64,
        )?;
        if n == 0 && pending == 0 {
            return Ok(done);
        }
        let end = pending + n;
        let mut callback_failed = false;
        let result = lunary::scan(&buf[..end], policy, |msg| {
            emit(msg.to_owned()).inspect_err(|_| callback_failed = true)?;
            done.messages += 1;
            Ok(())
        });
        match result {
            Ok(progress) => {
                done.bytes += progress.bytes;
                pending = 0;
            }
            Err(err) if n != 0 && !callback_failed && err.error.is_truncated() => {
                let start = err.offset as usize;
                buf.copy_within(start..end, 0);
                pending = end - start;
                done.bytes += err.offset;
            }
            Err(mut err) => {
                err.offset += done.bytes;
                return Err(err);
            }
        }
    }
}

/// Read a trusted archive in bounded blocks, carrying only a split frame.
/// A consumer failure stops delivery even though scan_prefix visits the rest
/// of the current buffer before it returns.
pub fn trusted_blocks(
    mut source: impl Read,
    buf: &mut [u8],
    mut emit: impl FnMut(lunary::trusted::Frame<'_>) -> lunary::Result<()>,
) -> Result<Progress, String> {
    let mut progress = Progress::default();
    let mut left = 0;
    loop {
        let n =
            read_at(&mut source, &mut buf[left..], progress.bytes).map_err(|e| e.to_string())?;
        if n == 0 {
            if left != 0 || progress.messages == 0 {
                return Err("expected a nonempty complete archive".into());
            }
            return Ok(progress);
        }
        progress.bytes += n as u64;
        let used = left + n;
        let mut result = Ok(());
        left = lunary::trusted::scan_prefix(&buf[..used], |frame| {
            if result.is_ok() {
                result = emit(frame);
                progress.messages += 1;
            }
        })
        .len();
        result.map_err(|e| e.to_string())?;
        buf.copy_within(used - left..used, 0);
    }
}
