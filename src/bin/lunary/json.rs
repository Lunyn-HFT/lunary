//! Render both representations from the same wire schema. Keep padding and
//! numeric wire units intact. A code byte maps to the same Unicode scalar.
use lunary::{MessageRef, trusted};
use std::io::{self, Write};

fn string(out: &mut dyn Write, bytes: &[u8]) -> io::Result<()> {
    out.write_all(b"\"")?;
    // Write each run of plain text in one call, including wire padding.
    let mut start = 0;
    for (i, &b) in bytes.iter().enumerate() {
        if (b' '..=b'~').contains(&b) && !matches!(b, b'"' | b'\\') {
            continue;
        }
        out.write_all(&bytes[start..i])?;
        match b {
            b'"' | b'\\' => out.write_all(&[b'\\', b])?,
            _ => write!(out, "\\u{b:04x}")?,
        }
        start = i + 1;
    }
    out.write_all(&bytes[start..])?;
    out.write_all(b"\"")
}

macro_rules! value {
    ($out:expr, $strings:expr, $v:expr, code) => {
        string($out, &[$v as u8])
    };
    ($out:expr, $strings:expr, $v:expr, bytes) => {
        string($out, $v.as_slice())
    };
    ($out:expr, $strings:expr, $v:expr, u64) => {
        if $strings {
            write!($out, "\"{}\"", $v)
        } else {
            write!($out, "{}", $v)
        }
    };
    ($out:expr, $strings:expr, $v:expr, $number:ident) => {
        write!($out, "{}", $v)
    };
}

macro_rules! record {
    ($out:expr, $strings:expr, $tag:expr, $loc:expr, $track:expr, $time:expr,
        $($field:ident: $kind:ident = $v:expr),+) => {{
        write!($out, "{{\"type\":\"{}\",\"stock_locate\":{},\"tracking_number\":{},\"timestamp\":{}",
            char::from($tag), $loc, $track, $time)?;
        $(
            $out.write_all(concat!(",\"", stringify!($field), "\":").as_bytes())?;
            value!($out, $strings, $v, $kind)?;
        )+
        $out.write_all(b"}\n")
    }};
}

macro_rules! layouts {
    ($($tag:literal, $len:literal, $variant:ident, $owned:ident, $view:ident {
        $($name:ident: $kind:ident $(($n:literal))?),+ $(,)?
    })+) => {
        pub fn validated(out: &mut dyn Write, message: MessageRef<'_>, string_u64: bool) -> io::Result<()> {
            match message {
                $(MessageRef::$variant(m) => record!(out, string_u64, $tag,
                    m.stock_locate, m.tracking_number, m.timestamp, $($name: $kind = m.$name),+),)+
            }
        }

        pub fn trusted(out: &mut dyn Write, message: trusted::Message<'_>, string_u64: bool) -> io::Result<()> {
            match message {
                $(trusted::Message::$variant(m) => record!(out, string_u64, $tag,
                    m.stock_locate(), m.tracking_number(), m.timestamp(), $($name: $kind = m.$name()),+),)+
            }
        }
    }
}
include!("../../layouts.rs");
