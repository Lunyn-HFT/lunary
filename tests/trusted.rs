use lunary::{
    MessageRef,
    trusted::{Message, scan, scan_prefix},
};

// This table is maintained independently from the shared decoder schema.
#[path = "../src/bench/wire.rs"]
mod wire;

const MIXED: &[u8] = include_bytes!("data/mixed.itch");

macro_rules! compare {
    ($got:expr, $want:expr, code) => {
        assert_eq!(char::from($got), $want)
    };
    ($got:expr, $want:expr, $other:ident) => {
        assert_eq!($got, $want)
    };
}
macro_rules! layouts {
    ($($tag:literal, $len:literal, $variant:ident, $owned:ident, $view:ident {
        $($name:ident: $ty:ident $(($n:literal))?),* $(,)?
    })+) => {
        fn check(message: Message<'_>) {
            let frame = message.frame();
            let reference = MessageRef::decode_raw(frame.body()).unwrap();
            assert_eq!(wire::mismatch(&reference.to_owned(), frame.body()), None);
            assert_eq!(frame.stock_locate(),reference.stock_locate());
            assert_eq!(frame.timestamp(),reference.timestamp());
            match (message,reference) {
                $((Message::$variant(m),MessageRef::$variant(r)) => {
                    assert_eq!(frame.msg_type(),$tag);
                    assert_eq!(m.stock_locate(),r.stock_locate);
                    assert_eq!(frame.tracking_number(),r.tracking_number);
                    assert_eq!(m.tracking_number(),r.tracking_number);
                    assert_eq!(m.timestamp(),r.timestamp);
                    $(compare!(m.$name(),r.$name,$ty);)*
                }),+
                _ => panic!("wrong variant"),
            }
        }
    }
}
include!("../src/layouts.rs");

#[test]
fn all_fields_borrow_original_unaligned_input() {
    let mut data = vec![0];
    data.extend_from_slice(MIXED);
    let mut records = Vec::new();
    scan(&data[1..], |frame| records.push(frame));
    let mut offset = 1;
    assert_eq!(records.len(), 23);
    let mut seen = [false; 256];
    for frame in records {
        let index = usize::from(frame.msg_type());
        assert!(!seen[index]);
        seen[index] = true;
        assert_eq!(frame.body().as_ptr(), data[offset + 2..].as_ptr());
        assert_eq!(frame.message().frame(), frame);
        check(frame.message());
        offset += frame.body().len() + 2;
    }
    assert_eq!(offset, data.len());
    for kind in 0..=u8::MAX {
        assert_eq!(
            seen[usize::from(kind)],
            lunary::expected_length(kind).is_some()
        );
    }
}

#[test]
fn arbitrary_field_bytes_pass_through() {
    let mut data = MIXED.to_vec();
    let mut rest = &mut data[..];
    while !rest.is_empty() {
        let end = rest[1] as usize + 2;
        for (i, byte) in rest[3..end].iter_mut().enumerate() {
            *byte = (i as u8).wrapping_mul(47).wrapping_add(241);
        }
        rest = &mut rest[end..];
    }
    assert!(lunary::scan(&data, lunary::Validation::Compatible, |_| Ok(())).is_err());
    scan(&data, |frame| check(frame.message()));
}

#[test]
fn every_split_returns_only_the_incomplete_suffix() {
    scan(&[], |_| panic!());
    let mut expected = Vec::new();
    scan(MIXED, |frame| expected.push(frame));
    for split in 0..=MIXED.len() {
        let mut got = Vec::new();
        let tail = scan_prefix(&MIXED[..split], |frame| got.push(frame));
        scan(&MIXED[split - tail.len()..], |frame| got.push(frame));
        assert_eq!(got, expected);
    }
}
