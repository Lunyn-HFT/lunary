//! Shared by itch-bench and the benchmark examples.
#![allow(dead_code)]

#[path = "wire.rs"]
pub(super) mod wire;

use lunary::{
    LowLatency, Message, MessageRef, ParseError, Progress, Replay, StreamError, StreamResult,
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

pub fn decode(
    mut source: impl Read,
    replay: Option<Replay>,
    mut emit: impl FnMut(Message) -> lunary::Result<()>,
) -> StreamResult<Progress> {
    if let Some(replay) = replay {
        return replay.run(source, emit);
    }
    let mut parser = LowLatency::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match source.read(&mut buffer) {
            Ok(0) => return parser.finish(),
            Ok(n) => parser.push(&buffer[..n], |m| emit(m.to_owned()))?,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => {
                return Err(StreamError {
                    offset: parser
                        .progress()
                        .bytes
                        .saturating_add(parser.pending_bytes() as u64),
                    error: e.into(),
                });
            }
        }
    }
}
