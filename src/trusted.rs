//! Zero-copy decoding for trusted local archives only.
//!
//! [`scan`] skips structural and field validation. It has no
//! internal buffering, progress tracking or recovery. Use
//! [`crate::LowLatency`] to validate chunks or [`crate::scan`] to validate a complete slice.
//!
//! ```
//! use lunary::trusted::{Message, scan};
//! let data = b"\0\x0cS\0\0\0\x01\0\0\0\0\0\x01O";
//! let mut events = Vec::new();
//! scan(data, |frame| {
//!     if let Message::SystemEvent(event) = frame.message() {
//!         events.push((event.timestamp(), event.event_code()));
//!     }
//! });
//! assert_eq!(events, [(1, b'O')]);
//! ```
//!
// Benchmark baselines compile from an archive of src/ alone.
#![cfg_attr(doc, doc = include_str!("../docs/trusted.md"))]

/// A borrowed body, including its type byte. Header access does not dispatch
/// on the tag. Use [`Frame::message`] for layout-specific fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame<'a>(&'a [u8]);

macro_rules! header {
    () => {
        #[inline(always)]
        pub fn stock_locate(self) -> u16 {
            u16::from_be_bytes([self.0[1], self.0[2]])
        }
        #[inline(always)]
        pub fn tracking_number(self) -> u16 {
            u16::from_be_bytes([self.0[3], self.0[4]])
        }
        /// Nanoseconds since midnight, without range checking.
        #[inline(always)]
        pub fn timestamp(self) -> u64 {
            // One unaligned load including the preceding tracking number.
            u64::from_be_bytes(self.0[3..11].try_into().unwrap()) & 0xffff_ffff_ffff
        }
    };
}

impl<'a> Frame<'a> {
    header!();

    #[inline(always)]
    pub fn msg_type(self) -> u8 {
        self.0[0]
    }

    #[inline(always)]
    pub fn body(self) -> &'a [u8] {
        self.0
    }
}

/// Scan one immutable sequence of complete, supported ITCH 5.0 file frames.
/// Each prefix must be the exact two-byte big-endian body length. The caller
/// must establish these conditions before scanning, including for subslices.
/// No semantic checks, allocation, or per-record accounting are performed.
///
/// # Panics
/// Invalid framing or layout can panic or produce silently incorrect results.
/// All memory accesses remain bounds checked.
#[inline]
pub fn scan<'a>(data: &'a [u8], emit: impl FnMut(Frame<'a>)) {
    assert!(
        scan_prefix(data, emit).is_empty(),
        "incomplete ITCH archive"
    );
}

/// Scan the complete frames at the beginning of a read buffer. Returns the
/// unconsumed suffix so the caller can refill. The same trusted-input contract
/// as [`scan`] applies, except the last frame may be split across reads.
/// A nonempty suffix at EOF means the input was incomplete.
#[must_use = "preserve the suffix across reads and check it is empty at EOF"]
#[inline]
pub fn scan_prefix<'a>(mut data: &'a [u8], mut emit: impl FnMut(Frame<'a>)) -> &'a [u8] {
    // Every supported body fits in the low length byte. Compute the next
    // address independently of dispatch and field access.
    const { assert!(crate::messages::MAX_FRAME <= 257) };
    while let [_, len, rest @ ..] = data {
        let Some((body, next)) = rest.split_at_checked(*len as usize) else {
            break;
        };
        emit(Frame(body));
        data = next;
    }
    data
}

// Advance a compile-time offset through the shared layout. Fixed arrays prove
// that every field fits. No references to potentially misaligned integers.
macro_rules! fields {
    ($at:expr;) => {};
    ($at:expr; $name:ident: code, $($more:tt)*) => {
        #[inline(always)]
        pub fn $name(self) -> u8 { self.0[$at] }
        fields!($at + 1; $($more)*);
    };
    ($at:expr; $name:ident: bytes($n:literal), $($more:tt)*) => {
        #[inline(always)]
        pub fn $name(self) -> &'a [u8; $n] {
            self.0[$at..$at + $n].try_into().unwrap()
        }
        fields!($at + $n; $($more)*);
    };
    ($at:expr; $name:ident: $ty:ident, $($more:tt)*) => {
        #[inline(always)]
        pub fn $name(self) -> $ty {
            $ty::from_be_bytes(self.0[$at..$at + size_of::<$ty>()].try_into().unwrap())
        }
        fields!($at + size_of::<$ty>(); $($more)*);
    };
}

macro_rules! layouts {
    ($($tag:literal, $len:literal, $variant:ident, $owned:ident, $view:ident {
        $($name:ident: $ty:ident $(($n:literal))?),* $(,)?
    })+) => {
        /// Lazy typed body. Codes are bytes, strings retain padding, and
        /// prices are integers in wire units. No text conversion is implied.
        #[derive(Debug, Copy, Clone, PartialEq, Eq)]
        pub enum Message<'a> { $($variant($variant<'a>)),+ }
        $(
            #[doc = concat!("Borrowed ", stringify!($variant), " body.")]
            #[derive(Debug, Copy, Clone, PartialEq, Eq)]
            pub struct $variant<'a>(&'a [u8; $len]);
            impl<'a> $variant<'a> {
                header!();
                fields!(11; $($name: $ty $(($n))?,)*);
            }
        )+
        impl<'a> Message<'a> {
            #[inline(always)]
            pub fn frame(self) -> Frame<'a> {
                match self { $(Self::$variant(m) => Frame(m.0)),+ }
            }
        }
        impl<'a> Frame<'a> {
            /// Dispatch once to a typed view. Malformed input may panic.
            #[inline(always)]
            pub fn message(self) -> Message<'a> {
                match self.msg_type() {
                    $($tag => Message::$variant($variant(self.0.first_chunk().unwrap())),)+
                    _ => panic!("unsupported ITCH type"),
                }
            }
        }
    }
}
include!("layouts.rs");
