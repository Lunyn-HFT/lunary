//! Render both representations from the same wire schema. Keep padding and
//! numeric wire units intact. A code byte maps to the same Unicode scalar.
use lunary::{Message, trusted};
use std::io::{self, Write};

fn string(out: &mut dyn Write, bytes: &[u8]) -> io::Result<()> {
    out.write_all(b"\"")?;
    for &b in bytes {
        match b {
            b'"' | b'\\' => out.write_all(&[b'\\', b])?,
            b' '..=b'~' => out.write_all(&[b])?,
            _ => write!(out, "\\u{b:04x}")?,
        }
    }
    out.write_all(b"\"")
}

macro_rules! value {
    ($out:expr, $v:expr, code) => {
        string($out, &[$v as u8])
    };
    ($out:expr, $v:expr, bytes) => {
        string($out, $v.as_slice())
    };
    ($out:expr, $v:expr, $number:ident) => {
        write!($out, "{}", $v)
    };
}

macro_rules! record {
    ($out:expr, $tag:expr, $loc:expr, $track:expr, $time:expr,
        $($field:ident: $kind:ident = $v:expr),+) => {{
        write!($out, "{{\"type\":\"{}\",\"stock_locate\":{},\"tracking_number\":{},\"timestamp\":{}",
            char::from($tag), $loc, $track, $time)?;
        $(
            $out.write_all(concat!(",\"", stringify!($field), "\":").as_bytes())?;
            value!($out, $v, $kind)?;
        )+
        $out.write_all(b"}\n")
    }};
}

macro_rules! layouts {
    ($($tag:literal, $len:literal, $variant:ident, $owned:ident, $view:ident {
        $($name:ident: $kind:ident $(($n:literal))?),+ $(,)?
    })+) => {
        pub fn owned(out: &mut dyn Write, message: Message) -> io::Result<()> {
            match message {
                $(Message::$variant(m) => record!(out, $tag,
                    m.stock_locate, m.tracking_number, m.timestamp, $($name: $kind = m.$name),+),)+
            }
        }

        pub fn trusted(out: &mut dyn Write, message: trusted::Message<'_>) -> io::Result<()> {
            match message {
                $(trusted::Message::$variant(m) => record!(out, $tag,
                    m.stock_locate(), m.tracking_number(), m.timestamp(), $($name: $kind = m.$name()),+),)+
            }
        }
    }
}
include!("../../layouts.rs");
