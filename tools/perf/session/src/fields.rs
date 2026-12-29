//! Include every field, in wire order, even for lazy Trusted views.
//! Each consumer uses the same mixing function without copying borrowed records.
use lunary::{Message, MessageRef, trusted};

macro_rules! value {
    ($v:expr, bytes($n:literal)) => {
        $v.iter().fold(0u64, |acc, &b| acc << 8 | u64::from(b))
    };
    ($v:expr, $t:ident) => {
        u64::from($v)
    };
}

macro_rules! mix {
    ($($v:expr),+) => {{
        let mut h = 0u64;
        $(h = h.rotate_left(7) ^ u64::from($v);)+
        h
    }};
}

macro_rules! layouts {
    ($($tag:literal, $len:literal, $variant:ident, $owned:ident, $view:ident {
        $($name:ident: $ty:ident $(($n:literal))?),* $(,)?
    })+) => {
        #[inline(always)]
        pub fn borrowed(x: MessageRef<'_>) -> u64 {
            match x {
                $(MessageRef::$variant(m) => mix!(
                    $tag, m.stock_locate, m.tracking_number, m.timestamp,
                    $(value!(m.$name, $ty $(($n))?)),+
                ),)+
            }
        }
        #[inline(always)]
        pub fn owned(x: Message) -> u64 {
            match x {
                $(Message::$variant(m) => mix!(
                    $tag, m.stock_locate, m.tracking_number, m.timestamp,
                    $(value!(m.$name, $ty $(($n))?)),+
                ),)+
            }
        }
        #[inline(always)]
        pub fn lazy(x: trusted::Frame<'_>) -> u64 {
            match x.message() {
                $(trusted::Message::$variant(m) => mix!(
                    $tag, m.stock_locate(), m.tracking_number(), m.timestamp(),
                    $(value!(m.$name(), $ty $(($n))?)),+
                ),)+
            }
        }
    }
}
include!("../../../../src/layouts.rs");
